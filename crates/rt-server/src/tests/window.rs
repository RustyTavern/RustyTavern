// SPDX-License-Identifier: AGPL-3.0-or-later

//! The desktop window's engine setting: one key with a revision, admins
//! only, and a start keeps reporting what it began with.

use serde_json::json;

use super::*;
use crate::window::{Engine, Override, Source, Start};

fn save(op: &str, engine: serde_json::Value, base: i64) -> Request<Body> {
    post_json(
        "/api/admin/window",
        json!({"op_id": op, "engine": engine, "base_rev": base}),
        true,
        None,
    )
}

#[tokio::test]
async fn engine_is_saved_with_a_revision_and_read_at_the_next_start() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(&h.app, get("/api/admin/window", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        j,
        json!({"engine": null, "rev": 0, "started_with": null, "override": null,
               "servo_installed": false})
    );

    let (s, _, j) = send(&h.app, save("op-win-0001", json!("system"), 0)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 1);
    let (_, _, j) = send(&h.app, save("op-win-0001", json!("system"), 0)).await;
    assert_eq!(j["rev"], 1, "a retry applies once");
    let (s, _, j) = send(&h.app, save("op-win-0002", json!("servo"), 0)).await;
    assert_eq!(s, StatusCode::CONFLICT, "stale base_rev: {j}");
    let unknown = save("op-win-0003", json!("chromium"), 1);
    let res = h.app.clone().oneshot(unknown).await.unwrap();
    assert!(res.status().is_client_error());

    let (_, _, j) = send(&h.app, get("/api/admin/window", None)).await;
    assert_eq!(j["engine"], "system");
    assert_eq!(j["started_with"], json!(null), "waits for a restart");

    let next = Start::default().with_setting(&h.store).await.unwrap();
    assert_eq!(next.setting, Some(Engine::System));

    let (_, _, j) = send(&h.app, save("op-win-0004", json!(null), 1)).await;
    assert_eq!(j["rev"], 0);
    let next = Start::default().with_setting(&h.store).await.unwrap();
    assert_eq!(next.setting, None);
}

#[tokio::test]
async fn an_override_is_reported_and_leaves_the_setting_alone() {
    let h = harness_with(AuthMode::Local, |state| {
        state.window.forced = Some(Override {
            engine: Engine::Servo,
            source: Source::Variable,
        });
    })
    .await;
    send(&h.app, save("op-win-0005", json!("system"), 0)).await;
    let (_, _, j) = send(&h.app, get("/api/admin/window", None)).await;
    assert_eq!(
        j["override"],
        json!({"engine": "servo", "source": "variable"})
    );
    assert_eq!(j["engine"], "system");
}

#[tokio::test]
async fn only_admins_choose_the_engine() {
    let h = harness(AuthMode::Required).await;
    set_password(&h.store, LOCAL_USER, "admin password").await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    let (s, _, _) = send(&h.app, get("/api/admin/window", rin.as_deref())).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let body = json!({"op_id": "op-win-0006", "engine": "system", "base_rev": 0});
    let req = post_json("/api/admin/window", body, true, rin.as_deref());
    let (s, _, _) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
