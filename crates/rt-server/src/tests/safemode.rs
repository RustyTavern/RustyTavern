// SPDX-License-Identifier: AGPL-3.0-or-later

//! Safe mode and settings snapshots over the API (SYS-11).

use serde_json::json;

use super::*;
use crate::safemode::{FILE, SafeMode};

fn unfinished(dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join(FILE)).unwrap()).unwrap()
}

#[tokio::test]
async fn safe_mode_is_reported_and_an_admin_can_leave_it() {
    let h = harness(AuthMode::Local).await;
    let (_, _, j) = send(&h.app, get("/api/safe-mode", None)).await;
    assert_eq!(j["active"], false);
    let (_, _, j) = send(&h.app, get("/api/health", None)).await;
    assert_eq!(j["safe_mode"], false);

    let starts = tempfile::tempdir().unwrap();
    let safe = SafeMode::begin(starts.path(), true);
    let h = harness_with(AuthMode::Required, |s| s.safe = safe).await;
    set_password(&h.store, LOCAL_USER, "admin password").await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, admin) = login(&h.app, LOCAL_USER, "admin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;

    // Health needs no login, so a client knows before it loads anything.
    let (_, _, j) = send(&h.app, get("/api/health", None)).await;
    assert_eq!(j["safe_mode"], true);
    let (s, _, j) = send(&h.app, get("/api/safe-mode", rin.as_deref())).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["active"], true);
    assert_eq!(j["reason"], "requested");

    let leave = |cookie: &Option<String>| {
        post_json("/api/safe-mode/leave", json!({}), true, cookie.as_deref())
    };
    let (s, _, j) = send(&h.app, leave(&rin)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    let (s, _, j) = send(&h.app, leave(&admin)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["active"], false);
    let (_, _, j) = send(&h.app, get("/api/health", None)).await;
    assert_eq!(j["safe_mode"], false);
}

#[tokio::test]
async fn a_start_is_good_once_a_client_opens_its_event_stream() {
    let starts = tempfile::tempdir().unwrap();
    let safe = SafeMode::begin(starts.path(), false);
    let h = harness_with(AuthMode::Local, |s| s.safe = safe.clone()).await;
    assert_eq!(unfinished(starts.path())["unfinished_starts"], 1);

    // The page alone proves nothing: it may never finish loading.
    let res = h.app.clone().oneshot(get("/", None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    safe.ran_cleanly();
    assert_eq!(unfinished(starts.path())["unfinished_starts"], 1);

    let res = h
        .app
        .clone()
        .oneshot(get("/api/events", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(unfinished(starts.path())["unfinished_starts"], 0);
}

#[tokio::test]
async fn settings_snapshots_restore_once_per_op() {
    let h = harness(AuthMode::Local).await;
    let set = |op: &str, value: &str, base: i64| {
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "user", "key": "ui.theme", "value": value, "base_rev": base}]}),
        )
    };
    let theme = || async {
        let (_, _, j) = send(&h.app, get("/api/settings?scope=user", None)).await;
        j["entries"]["ui.theme"].clone()
    };
    let (s, _, _) = send(&h.app, set("op-snap-0001", "dark", 0)).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, taken) = send(
        &h.app,
        post_local("/api/settings/snapshots", json!({"op_id": "op-snap-0002"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{taken}");
    let id = taken["id"].as_i64().unwrap();
    send(&h.app, set("op-snap-0003", "broken", 1)).await;

    let restore = |op: &str, id: i64| {
        post_local(
            &format!("/api/settings/snapshots/{id}/restore"),
            json!({"op_id": op}),
        )
    };
    let (s, _, first) = send(&h.app, restore("op-snap-0004", id)).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first["changed"], 1);
    assert_eq!(theme().await["value"], "dark");
    assert_eq!(theme().await["rev"], 3);

    // A retry after the user moved on does not undo their newer change.
    send(&h.app, set("op-snap-0005", "light", 3)).await;
    let (s, _, again) = send(&h.app, restore("op-snap-0004", id)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, first);
    assert_eq!(theme().await["value"], "light");

    let (_, _, j) = send(&h.app, get("/api/settings/snapshots", None)).await;
    let list = j["snapshots"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{j}");
    assert_eq!(list[0]["id"], first["kept"]);
    assert_eq!(list[0]["label"], "before_restore");
    assert_eq!(list[1]["label"], "manual");

    let (s, _, _) = send(&h.app, restore("op-snap-0006", 9999)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
