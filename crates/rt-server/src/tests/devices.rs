// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pairing a phone by QR code (OPS-12): a code signs a second device in
//! once, a used or expired code is refused, and an unpaired device is
//! locked out on its next request.

use serde_json::json;

use super::*;

/// A remote-mode server with `rin` signed in by password.
async fn signed_in() -> (Harness, String) {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    (h, rin.unwrap())
}

async fn new_code(h: &Harness, cookie: &str) -> String {
    let (s, _, j) = send(
        &h.app,
        post_json("/api/devices/pair", json!({}), true, Some(cookie)),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["expires_in"], 300);
    j["code"].as_str().unwrap().to_string()
}

/// What the phone does when it opens the link: no cookie, only the code.
async fn claim(h: &Harness, code: &str) -> (StatusCode, Option<String>, serde_json::Value) {
    let (s, headers, j) = send(
        &h.app,
        post_json(
            "/api/auth/pair",
            json!({ "code": code, "name": "Android phone" }),
            true,
            None,
        ),
    )
    .await;
    let cookie = headers
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    (s, cookie, j)
}

async fn paired(h: &Harness, cookie: &str) -> String {
    let code = new_code(h, cookie).await;
    let (s, phone, j) = claim(h, &code).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    phone.unwrap()
}

async fn devices(h: &Harness, cookie: &str) -> Vec<serde_json::Value> {
    let (s, _, j) = send(&h.app, get("/api/devices", Some(cookie))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["devices"].as_array().unwrap().clone()
}

async fn sql(h: &Harness, statement: &'static str) {
    h.store
        .write(Durability::Full, move |tx| {
            tx.execute(statement, [])?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn me(h: &Harness, cookie: &str) -> (StatusCode, serde_json::Value) {
    let (s, _, j) = send(&h.app, get("/api/auth/me", Some(cookie))).await;
    (s, j)
}

#[tokio::test]
async fn a_code_signs_a_second_device_in_without_a_password() {
    let (h, rin) = signed_in().await;
    let code = new_code(&h, &rin).await;

    let (s, phone, j) = claim(&h, &code).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["handle"], "rin");
    let phone = phone.expect("pairing sets the cookie");

    let (s, j) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["handle"], "rin");

    let from_desktop = devices(&h, &rin).await;
    assert_eq!(from_desktop.len(), 1);
    assert_eq!(from_desktop[0]["name"], "Android phone");
    assert_eq!(from_desktop[0]["current"], false);
    let from_phone = devices(&h, &phone).await;
    assert_eq!(
        from_phone[0]["current"], true,
        "the phone sees which row is itself"
    );
}

#[tokio::test]
async fn pairing_needs_a_signed_in_user() {
    let h = harness(AuthMode::Required).await;
    let (s, _, j) = send(
        &h.app,
        post_json("/api/devices/pair", json!({}), true, None),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(j["error"], "auth_required");
}

#[tokio::test]
async fn a_code_works_once() {
    let (h, rin) = signed_in().await;
    let code = new_code(&h, &rin).await;
    let (s, _, _) = claim(&h, &code).await;
    assert_eq!(s, StatusCode::OK);

    let (s, cookie, j) = claim(&h, &code).await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(j["error"], "pair_code_used");
    assert!(
        j["message"].as_str().unwrap().contains("make a new code"),
        "the refusal says what to do: {j}"
    );
    assert!(cookie.is_none(), "a refused code signs nobody in");
    assert_eq!(devices(&h, &rin).await.len(), 1);
}

#[tokio::test]
async fn an_expired_code_is_refused() {
    let (h, rin) = signed_in().await;
    let code = new_code(&h, &rin).await;
    sql(&h, "UPDATE pairing_codes SET expires_at = expires_at - 301").await;

    let (s, cookie, j) = claim(&h, &code).await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(j["error"], "pair_code_expired");
    assert!(j["message"].as_str().unwrap().contains("make a new code"));
    assert!(cookie.is_none());
    assert!(devices(&h, &rin).await.is_empty());
}

#[tokio::test]
async fn a_made_up_code_is_refused() {
    let (h, _rin) = signed_in().await;
    let (s, cookie, j) = claim(&h, &"0".repeat(64)).await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(j["error"], "pair_code_invalid");
    assert!(cookie.is_none());
}

#[tokio::test]
async fn a_new_code_cancels_the_last_one() {
    let (h, rin) = signed_in().await;
    let first = new_code(&h, &rin).await;
    let second = new_code(&h, &rin).await;
    assert_ne!(first, second);
    let (s, _, j) = claim(&h, &first).await;
    assert_eq!(s, StatusCode::GONE, "{j}");
    let (s, _, _) = claim(&h, &second).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn codes_and_tokens_are_stored_as_hashes() {
    let (h, rin) = signed_in().await;
    let code = new_code(&h, &rin).await;
    let (_, phone, _) = claim(&h, &code).await;
    let token = phone.unwrap().split_once('=').unwrap().1.to_string();
    let stored: Vec<String> = h
        .store
        .read(|c| {
            let mut all = Vec::new();
            for q in [
                "SELECT code_hash FROM pairing_codes",
                "SELECT token_hash FROM devices",
                "SELECT coalesce(result, '') FROM ops",
            ] {
                let mut st = c.prepare(q)?;
                let rows = st.query_map([], |r| r.get::<_, String>(0))?;
                all.extend(rows.collect::<Result<Vec<_>, _>>()?);
            }
            Ok(all)
        })
        .await
        .unwrap();
    assert!(stored.len() >= 2);
    assert!(
        stored
            .iter()
            .all(|s| !s.contains(&code) && !s.contains(&token))
    );
}

#[tokio::test]
async fn a_revoked_device_is_refused_on_its_next_request() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    let id = devices(&h, &rin).await[0]["id"].as_i64().unwrap();

    let revoke = || {
        post_json(
            &format!("/api/devices/{id}/revoke"),
            json!({ "op_id": "revoke-0001" }),
            true,
            Some(&rin),
        )
    };
    let (s, _, j) = send(&h.app, revoke()).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (s, j) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(
        j["error"], "auth_required",
        "the app shows the login screen on this code"
    );
    assert!(devices(&h, &rin).await.is_empty());
    let (s, _) = me(&h, &rin).await;
    assert_eq!(s, StatusCode::OK, "the password session is untouched");

    let (s, _, again) = send(&h.app, revoke()).await;
    assert_eq!(s, StatusCode::OK, "a retry with the same op_id replays");
    assert_eq!(again, j_revoked(id));
}

fn j_revoked(id: i64) -> serde_json::Value {
    json!({ "revoked": id })
}

#[tokio::test]
async fn nobody_revokes_another_accounts_device() {
    let (h, rin) = signed_in().await;
    add_user(&h.store, "kai", "kai password").await;
    let (_, kai) = login(&h.app, "kai", "kai password").await;
    let phone = paired(&h, &rin).await;
    let id = devices(&h, &rin).await[0]["id"].as_i64().unwrap();

    let (s, _, j) = send(
        &h.app,
        post_json(
            &format!("/api/devices/{id}/revoke"),
            json!({ "op_id": "revoke-0002" }),
            true,
            Some(&kai.unwrap()),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let (s, _) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn logging_out_on_the_device_unpairs_it() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    let (s, _, _) = send(
        &h.app,
        post_json("/api/auth/logout", json!({}), true, Some(&phone)),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert!(devices(&h, &rin).await.is_empty());
}

#[tokio::test]
async fn a_password_change_unpairs_every_device() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    let code = new_code(&h, &rin).await;
    set_password(&h.store, "rin", "a new password").await;

    let (s, _) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = claim(&h, &code).await;
    assert_eq!(
        s,
        StatusCode::GONE,
        "a code made before the change is cancelled too"
    );
}

#[tokio::test]
async fn a_device_unused_for_90_days_must_pair_again() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    sql(
        &h,
        "UPDATE devices SET last_seen_at = last_seen_at - 90 * 86400",
    )
    .await;
    let (s, _) = me(&h, &phone).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    crate::maintain(&h.state).await;
    assert!(
        devices(&h, &rin).await.is_empty(),
        "cleanup removes it from the list"
    );
}

#[tokio::test]
async fn using_a_device_keeps_it_paired() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    let (_, headers, _) = send(&h.app, get("/api/auth/me", Some(&phone))).await;
    assert!(
        !headers.contains_key(header::SET_COOKIE),
        "a device seen moments ago costs no write"
    );

    sql(
        &h,
        "UPDATE devices SET last_seen_at = last_seen_at - 2 * 3600",
    )
    .await;
    let stale = devices(&h, &rin).await[0]["last_seen_at"].as_i64().unwrap();
    let (s, headers, _) = send(&h.app, get("/api/auth/me", Some(&phone))).await;
    assert_eq!(s, StatusCode::OK);
    let renewed = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(renewed.starts_with(&phone) && renewed.contains("HttpOnly"));
    let fresh = devices(&h, &rin).await[0]["last_seen_at"].as_i64().unwrap();
    assert!(fresh >= stale + 2 * 3600);
}

#[tokio::test]
async fn pairing_and_unpairing_reach_the_users_other_pages() {
    let (h, rin) = signed_in().await;
    paired(&h, &rin).await;
    let id = devices(&h, &rin).await[0]["id"].as_i64().unwrap();
    send(
        &h.app,
        post_json(
            &format!("/api/devices/{id}/revoke"),
            json!({ "op_id": "revoke-0003" }),
            true,
            Some(&rin),
        ),
    )
    .await;
    let (_, _, j) = send(&h.app, get("/api/sync?since=0", Some(&rin))).await;
    let ops: Vec<_> = j["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "device")
        .map(|e| e["payload"]["op"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ops, ["paired", "revoked"]);
}

#[tokio::test]
async fn an_unpaired_devices_event_stream_ends() {
    let (h, rin) = signed_in().await;
    let phone = paired(&h, &rin).await;
    let id = devices(&h, &rin).await[0]["id"].as_i64().unwrap();
    let res = h
        .app
        .clone()
        .oneshot(get("/api/events?since=999999", Some(&phone)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();

    let (s, _, _) = send(
        &h.app,
        post_json(
            &format!("/api/devices/{id}/revoke"),
            json!({ "op_id": "revoke-0004" }),
            true,
            Some(&rin),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Some(frame) = body.frame().await {
            let frame = frame.unwrap();
            let text = String::from_utf8_lossy(frame.data_ref().unwrap()).to_string();
            assert!(
                !text.contains("revoked"),
                "nothing is sent to a device after it is unpaired: {text}"
            );
        }
    })
    .await;
    assert!(ended.is_ok(), "the stream closes instead of staying open");
}

#[tokio::test]
async fn the_server_says_where_a_phone_can_reach_it() {
    let local = harness(AuthMode::Local).await;
    let (_, _, j) = send(&local.app, get("/api/devices", None)).await;
    assert_eq!(j["reach"]["loopback_only"], true);
    assert_eq!(j["reach"]["origins"], json!([]));

    let lan = harness_with(AuthMode::Required, |s| {
        s.listen = Some("10.0.0.5:8800".parse().unwrap())
    })
    .await;
    add_user(&lan.store, "rin", "rin password").await;
    let (_, rin) = login(&lan.app, "rin", "rin password").await;
    let (_, _, j) = send(
        &lan.app,
        post_json("/api/devices/pair", json!({}), true, rin.as_deref()),
    )
    .await;
    assert_eq!(j["reach"]["loopback_only"], false);
    assert_eq!(j["reach"]["origins"], json!(["http://10.0.0.5:8800"]));
    let first = &j["reach"]["addresses"][0];
    assert_eq!(first["url"], "http://10.0.0.5:8800");
    assert!(
        matches!(first["kind"].as_str(), Some("lan" | "vpn" | "virtual")),
        "{first}"
    );
}
