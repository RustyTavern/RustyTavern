// SPDX-License-Identifier: AGPL-3.0-or-later

//! The admin page's API (OPS-07): admins only, accounts can be made,
//! promoted, disabled and given a new password, the server always keeps
//! one working admin, and a retried backup is taken once.

use serde_json::json;

use super::*;

/// A remote-mode server with a signed-in admin and a signed-in user.
async fn two_accounts() -> (Harness, String, String) {
    let h = harness(AuthMode::Required).await;
    set_password(&h.store, LOCAL_USER, "admin password").await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, admin) = login(&h.app, LOCAL_USER, "admin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    (h, admin.unwrap(), rin.unwrap())
}

fn post_as(path: &str, body: serde_json::Value, cookie: &str) -> Request<Body> {
    post_json(path, body, true, Some(cookie))
}

async fn account(h: &Harness, cookie: &str, handle: &str) -> serde_json::Value {
    let (s, _, j) = send(&h.app, get("/api/admin/users", Some(cookie))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["handle"] == handle)
        .cloned()
        .unwrap_or_else(|| panic!("no account {handle} in {j}"))
}

#[tokio::test]
async fn only_admins_reach_the_admin_api() {
    let (h, _, rin) = two_accounts().await;
    for path in [
        "/api/admin/users",
        "/api/admin/storage",
        "/api/admin/backups",
        "/api/admin/jobs",
    ] {
        let (s, _, j) = send(&h.app, get(path, Some(&rin))).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {j}");
        assert_eq!(j["error"], "admin_only");
        let (s, _, _) = send(&h.app, get(path, None)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path}");
    }
    for (path, body) in [
        (
            "/api/admin/users",
            json!({"op_id": "op-adm-0001", "handle": "mole", "password": "long enough", "admin": true}),
        ),
        (
            "/api/admin/users/1/update",
            json!({"op_id": "op-adm-0002", "base_rev": 1, "disabled": true}),
        ),
        (
            "/api/admin/users/1/password",
            json!({"op_id": "op-adm-0003", "password": "long enough"}),
        ),
        ("/api/admin/backups", json!({"op_id": "op-adm-0004"})),
        (
            "/api/admin/backups/settings",
            json!({"op_id": "op-adm-0005", "key": "backups.hourly", "value": 1, "base_rev": 0}),
        ),
    ] {
        let (s, _, j) = send(&h.app, post_as(path, body, &rin)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {j}");
    }
    assert!(h.store.snapshots().unwrap().is_empty());
}

#[tokio::test]
async fn an_admin_creates_accounts_once_per_op() {
    let (h, admin, _) = two_accounts().await;
    let new = |op: &str, handle: &str, password: &str| {
        post_as(
            "/api/admin/users",
            json!({"op_id": op, "handle": handle, "password": password}),
            &admin,
        )
    };
    let (s, _, first) = send(&h.app, new("op-new-0001", "Kai", "kai password")).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let (s, _, again) = send(&h.app, new("op-new-0001", "Kai", "kai password")).await;
    assert_eq!(
        s,
        StatusCode::OK,
        "a retry is answered from the first result"
    );
    assert_eq!(again["id"], first["id"]);

    let (s, _, j) = send(&h.app, new("op-new-0002", "kai", "kai password")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "the name is taken: {j}");
    let (s, _, _) = send(&h.app, new("op-new-0003", "bad name!", "long enough")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&h.app, new("op-new-0004", "mio", "short")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _, j) = send(&h.app, get("/api/admin/users", Some(&admin))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["users"].as_array().unwrap().len(), 3, "{j}");
    let kai = account(&h, &admin, "kai").await;
    assert_eq!(kai["admin"], false);
    assert_eq!(kai["has_password"], true);
    let (s, _) = login(&h.app, "kai", "kai password").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(account(&h, &admin, "kai").await["sessions"], 1);
}

#[tokio::test]
async fn role_and_disable_changes_keep_one_admin() {
    let (h, admin, rin) = two_accounts().await;
    let me = account(&h, &admin, LOCAL_USER).await;
    let (my_id, my_rev) = (me["id"].as_i64().unwrap(), me["rev"].as_i64().unwrap());
    let r = account(&h, &admin, "rin").await;
    let (rin_id, rin_rev) = (r["id"].as_i64().unwrap(), r["rev"].as_i64().unwrap());
    let update = |id: i64, body: serde_json::Value| {
        post_as(&format!("/api/admin/users/{id}/update"), body, &admin)
    };

    // The only admin can be neither demoted nor disabled.
    let (s, _, j) = send(
        &h.app,
        update(
            my_id,
            json!({"op_id": "op-upd-0001", "base_rev": my_rev, "admin": false}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, _, _) = send(
        &h.app,
        update(
            my_id,
            json!({"op_id": "op-upd-0002", "base_rev": my_rev, "disabled": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // A stale revision is a conflict, not an overwrite.
    let (s, _, _) = send(
        &h.app,
        update(
            rin_id,
            json!({"op_id": "op-upd-0003", "base_rev": rin_rev + 5, "admin": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(account(&h, &admin, "rin").await["admin"], false);

    // Disabling signs the account out and keeps it out.
    let (s, _, j) = send(
        &h.app,
        update(
            rin_id,
            json!({"op_id": "op-upd-0004", "base_rev": rin_rev, "disabled": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], rin_rev + 1);
    let (s, _, _) = send(&h.app, get("/api/auth/me", Some(&rin))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = login(&h.app, "rin", "rin password").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let r = account(&h, &admin, "rin").await;
    assert_eq!(r["disabled"], true);
    assert_eq!(r["sessions"], 0);

    // Enabled again and promoted, the first admin may step down.
    let (s, _, j) = send(
        &h.app,
        update(
            rin_id,
            json!({"op_id": "op-upd-0005", "base_rev": rin_rev + 1, "disabled": false, "admin": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _) = login(&h.app, "rin", "rin password").await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, j) = send(
        &h.app,
        update(
            my_id,
            json!({"op_id": "op-upd-0006", "base_rev": my_rev, "admin": false}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(&h.app, get("/api/admin/users", Some(&admin))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no longer an admin");

    let (s, _, _) = send(
        &h.app,
        update(
            9999,
            json!({"op_id": "op-upd-0007", "base_rev": 1, "admin": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_new_password_signs_the_account_out() {
    let (h, admin, rin) = two_accounts().await;
    let rin_id = account(&h, &admin, "rin").await["id"].as_i64().unwrap();
    let path = format!("/api/admin/users/{rin_id}/password");
    let (s, _, _) = send(
        &h.app,
        post_as(
            &path,
            json!({"op_id": "op-pwd-0001", "password": "short"}),
            &admin,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(&h.app, get("/api/auth/me", Some(&rin))).await;
    assert_eq!(s, StatusCode::OK);

    let (s, _, j) = send(
        &h.app,
        post_as(
            &path,
            json!({"op_id": "op-pwd-0002", "password": "a new password"}),
            &admin,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(&h.app, get("/api/auth/me", Some(&rin))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = login(&h.app, "rin", "rin password").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = login(&h.app, "rin", "a new password").await;
    assert_eq!(s, StatusCode::OK);

    let (s, _, _) = send(
        &h.app,
        post_as(
            "/api/admin/users/9999/password",
            json!({"op_id": "op-pwd-0003", "password": "a new password"}),
            &admin,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn storage_backups_and_jobs_report() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(&h.app, get("/api/admin/storage", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(j["database_bytes"].as_u64().unwrap() > 0, "{j}");
    assert_eq!(j["backups"]["files"], 0);

    let (s, _, first) = send(
        &h.app,
        post_local("/api/admin/backups", json!({"op_id": "op-bak-0001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert!(first["bytes"].as_u64().unwrap() > 0);
    let (s, _, again) = send(
        &h.app,
        post_local("/api/admin/backups", json!({"op_id": "op-bak-0001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, first, "a retry takes no second snapshot");

    let (s, _, j) = send(&h.app, get("/api/admin/backups", None)).await;
    assert_eq!(s, StatusCode::OK);
    let list = j["backups"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{j}");
    assert_eq!(list[0]["file"], first["file"]);
    assert_eq!(list[0]["label"], "manual");
    let (_, _, j) = send(&h.app, get("/api/admin/storage", None)).await;
    assert_eq!(j["backups"]["files"], 1);

    let (s, _, j) = send(&h.app, get("/api/admin/jobs", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["generating"], false);
    assert_eq!(j["generations_queued"], 0);
    assert_eq!(j["jsonl_unwritten_changes"], 0);
}

#[tokio::test]
async fn backup_retention_settings_are_saved_per_key() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(&h.app, get("/api/admin/backups", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        j["settings"]["backups.hourly"],
        json!({"value": 24, "rev": 0})
    );
    assert_eq!(j["settings"]["backups.weekly"]["value"], 4);
    assert_eq!(j["settings"]["backups.max_gb"]["value"], 2.0);
    assert_eq!(j["total_bytes"], 0);

    // Three old manual snapshots, 1 MiB each, then a cap below their total.
    let dir = h.store.data_dir().join(rt_store::BACKUP_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    for i in 1..=3 {
        std::fs::write(dir.join(format!("manual-{i}000.db")), vec![0u8; 1 << 20]).unwrap();
    }
    let set = |op: &str, value: serde_json::Value, base: i64| {
        post_local(
            "/api/admin/backups/settings",
            json!({"op_id": op, "key": "backups.max_gb", "value": value, "base_rev": base}),
        )
    };
    let (s, _, j) = send(&h.app, set("op-ret-0001", json!(0.0015), 0)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 1);
    assert_eq!(j["removed"], 2, "only the newest fits under the cap");
    let (_, _, again) = send(&h.app, set("op-ret-0001", json!(0.0015), 0)).await;
    assert_eq!(again["rev"], 1, "a retry applies once");

    let (s, _, j) = send(&h.app, set("op-ret-0002", json!(2), 0)).await;
    assert_eq!(s, StatusCode::CONFLICT, "stale base_rev: {j}");

    let (_, _, j) = send(&h.app, get("/api/admin/backups", None)).await;
    assert_eq!(
        j["settings"]["backups.max_gb"],
        json!({"value": 0.0015, "rev": 1})
    );
    assert_eq!(j["backups"].as_array().unwrap().len(), 1);
    assert_eq!(j["total_bytes"], 1 << 20);

    for (key, value) in [
        ("backups.hourly", json!(-1)),
        ("backups.daily", json!(1000)),
        ("backups.weekly", json!(1.5)),
        ("backups.max_gb", json!(-2)),
        ("backups.other", json!(1)),
    ] {
        let (s, _, j) = send(
            &h.app,
            post_local(
                "/api/admin/backups/settings",
                json!({"op_id": format!("op-bad-{key}"), "key": key, "value": value, "base_rev": 0}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{key}: {j}");
    }
}
