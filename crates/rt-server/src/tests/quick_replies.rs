// SPDX-License-Identifier: AGPL-3.0-or-later

//! Quick replies over HTTP (UI-07): saved one key at a time with revisions,
//! and SillyTavern sets imported without running anything.

use serde_json::{Value, json};

use super::*;

fn set() -> Value {
    json!({"version": 2, "name": "Scene tools", "qrList": [
        {"id": 1, "label": "Wave", "message": "*waves*"},
        {"id": 2, "label": "Dice", "message": "/setvar key=hp {{roll:d20}}", "executeOnChatChange": true},
        {"id": 3, "label": "", "message": ""}
    ]})
}

fn import(op: &str, scope: &str, set: Value) -> Request<Body> {
    post_local(
        "/api/quick-replies/import",
        json!({"op_id": op, "scope": scope, "set": set, "name": "file"}),
    )
}

#[tokio::test]
async fn a_set_imports_into_a_scope_once() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(&h.app, import("op-qr-i0001", "chat:7", set())).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["name"], "Scene tools");
    assert_eq!(j["imported"], 2);
    assert_eq!(j["commands"], 1);

    let (_, _, view) = send(&h.app, get("/api/settings?scope=chat:7", None)).await;
    let entries = view["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 2);
    let dice = entries
        .values()
        .find(|e| e["value"]["label"] == "Dice")
        .unwrap();
    assert_eq!(dice["rev"], 1);
    assert_eq!(dice["value"]["text"], "/setvar key=hp {{roll:d20}}");
    assert_eq!(dice["value"]["st"]["executeOnChatChange"], true);
    assert_eq!(dice["value"]["order"], 1);
    // Other scopes are untouched.
    let (_, _, user) = send(&h.app, get("/api/settings?scope=user", None)).await;
    assert!(
        user["entries"]
            .as_object()
            .unwrap()
            .keys()
            .all(|k| !k.starts_with("quick_reply."))
    );

    // A retry with the same op replays; a new import of the same set adds nothing.
    let (_, _, again) = send(&h.app, import("op-qr-i0001", "chat:7", set())).await;
    assert_eq!(again, j);
    let (s, _, second) = send(&h.app, import("op-qr-i0002", "chat:7", set())).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(second["imported"], 0);
    assert_eq!(second["unchanged"], 2);
}

#[tokio::test]
async fn import_refuses_other_files_and_scopes() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(&h.app, import("op-qr-b0001", "user", json!({"name": "x"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("Quick Reply set"));
    let (s, _, _) = send(&h.app, import("op-qr-b0002", "preset:1", set())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, _, user) = send(&h.app, get("/api/settings?scope=user", None)).await;
    assert_eq!(user["entries"], json!({}));
}

#[tokio::test]
async fn buttons_save_per_key_so_two_tabs_do_not_overwrite_each_other() {
    let h = harness(AuthMode::Local).await;
    let save = |op: &str, key: &str, value: Value, base: i64| {
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "character:3", "key": key, "value": value, "base_rev": base}]}),
        )
    };
    let wave = json!({"label": "Wave", "text": "*waves*", "order": 0, "send": true});
    let go = json!({"label": "Go on", "text": "/continue", "order": 1, "send": true});
    let (s, _, _) = send(
        &h.app,
        save("op-qr-s0001", "quick_reply.aaa", wave.clone(), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    // Another tab adds a different button without having seen the first.
    let (s, _, _) = send(
        &h.app,
        save("op-qr-s0002", "quick_reply.bbb", go.clone(), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    // A stale edit of the first button is a conflict that returns the stored one.
    let (s, _, _) = send(
        &h.app,
        save(
            "op-qr-s0003",
            "quick_reply.aaa",
            json!({"label": "Wave!", "text": "*waves*", "order": 0, "send": true}),
            1,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, j) = send(&h.app, save("op-qr-s0004", "quick_reply.aaa", wave, 1)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["current"]["label"], "Wave!");
    assert_eq!(j["current_rev"], 2);

    let (_, _, view) = send(&h.app, get("/api/settings?scope=character:3", None)).await;
    assert_eq!(
        view["entries"]["quick_reply.aaa"]["value"]["label"],
        "Wave!"
    );
    assert_eq!(view["entries"]["quick_reply.bbb"]["value"], go);
}
