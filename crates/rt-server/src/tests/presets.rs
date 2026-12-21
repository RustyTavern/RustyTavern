// SPDX-License-Identifier: AGPL-3.0-or-later

//! Presets over HTTP (PRM-06): SillyTavern preset files imported from the
//! UI, edited one key at a time with revisions, put into sections and
//! exported back unchanged. The fixtures are written here in SillyTavern's
//! documented format; none is a copy of a bundled preset.

use serde_json::{Value, json};

use super::*;

/// A chat completion preset with fields RustyTavern has no control for
/// and a credential the import must leave out.
fn chat_completion() -> Value {
    json!({
        "chat_completion_source": "openai",
        "temperature": 0.9,
        "openai_max_context": 16384,
        "some_future_flag": {"nested": [1, 2, 3]},
        "reverse_proxy": "",
        "proxy_password": "hunter2",
        "prompts": [
            {"identifier": "main", "name": "Main", "role": "system", "content": "Write the next reply.", "system_prompt": true},
            {"identifier": "chatHistory", "name": "Chat History", "marker": true, "system_prompt": true},
            {"identifier": "style-note", "name": "Style", "role": "system", "content": "Keep it short."}
        ],
        "prompt_order": [
            {"character_id": 100001, "order": [
                {"identifier": "main", "enabled": true},
                {"identifier": "style-note", "enabled": false},
                {"identifier": "chatHistory", "enabled": true}
            ]}
        ]
    })
}

fn import(query: &str, body: &Value) -> Request<Body> {
    Request::post(format!("/api/presets/import?{query}"))
        .header(CSRF_HEADER, "1")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn edit(id: i64, op: &str, changes: Value) -> Request<Body> {
    post_local(
        &format!("/api/presets/{id}/edit"),
        json!({"op_id": op, "changes": changes}),
    )
}

async fn export(app: &Router, id: i64) -> Value {
    let res = app
        .clone()
        .oneshot(get(&format!("/api/presets/{id}/export"), None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains(".json")
    );
    let body = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn files_import_by_kind_and_round_trip() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        import("op_id=op-pr-i0001&name=Story", &chat_completion()),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["kind"], "chat_completion");
    assert_eq!(j["name"], "Story");
    assert_eq!(j["removed"], json!(["proxy_password"]));
    let id = j["id"].as_i64().unwrap();

    // Every field comes back, in order, except the credential.
    let mut want = chat_completion();
    want.as_object_mut().unwrap().shift_remove("proxy_password");
    let got = export(&h.app, id).await;
    assert_eq!(got, want);
    assert_eq!(
        got.as_object().unwrap().keys().collect::<Vec<_>>(),
        want.as_object().unwrap().keys().collect::<Vec<_>>()
    );

    // Each other kind is found from its fields.
    for (body, kind) in [
        (
            json!({"temp": 0.7, "rep_pen": 1.1, "genamt": 200, "ui_only": true}),
            "text_completion",
        ),
        (
            json!({"name": "Plain", "input_sequence": "### In:", "output_sequence": "### Out:", "wrap": true}),
            "instruct",
        ),
        (
            json!({"name": "Ctx", "story_string": "{{description}}", "example_separator": "***"}),
            "context",
        ),
    ] {
        let (s, _, j) = send(&h.app, import(&format!("op_id=op-pr-k{kind}"), &body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["kind"], kind);
        assert_eq!(export(&h.app, j["id"].as_i64().unwrap()).await, body);
    }

    // A file that looks like no preset needs its kind picked.
    let odd = json!({"hello": "world"});
    let (s, _, j) = send(&h.app, import("op_id=op-pr-i0002", &odd)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, _, j) = send(&h.app, import("op_id=op-pr-i0003&kind=context", &odd)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(&h.app, import("op_id=op-pr-i0004&kind=nonsense", &odd)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = send(
        &h.app,
        Request::post("/api/presets/import?op_id=op-pr-i0005")
            .header(CSRF_HEADER, "1")
            .body(Body::from("not json"))
            .unwrap(),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // The same import retried with its op_id is not a second preset.
    let (_, _, again) = send(
        &h.app,
        import("op_id=op-pr-i0001&name=Story", &chat_completion()),
    )
    .await;
    assert_eq!(again["id"], id);
    let (_, _, list) = send(&h.app, get("/api/presets", None)).await;
    assert_eq!(list.as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn edits_are_per_key_and_stale_ones_conflict() {
    let h = harness(AuthMode::Local).await;
    let (_, _, j) = send(&h.app, import("op_id=op-pr-e0001", &chat_completion())).await;
    let id = j["id"].as_i64().unwrap();

    // Two tabs, both loaded at the start, change different keys: both win.
    let (s, _, a) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0002",
            json!([{"key": "temperature", "value": 1.1, "base_rev": 0}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{a}");
    assert_eq!(a["revs"], json!([1]));
    let style = json!({"identifier": "style-note", "name": "Style", "role": "system", "content": "Keep it very short."});
    let (s, _, b) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0003",
            json!([{"key": "prompts/style-note", "value": style, "base_rev": 0}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    // The second tab, still at revision 0 for temperature, gets a conflict
    // that carries the value now, so it can offer keep mine or take theirs.
    let (s, _, c) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0004",
            json!([{"key": "temperature", "value": 0.2, "base_rev": 0}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{c}");
    assert_eq!(c["current"]["value"], 1.1);
    assert_eq!(c["current"]["rev"], 1);
    // Keep mine: the same change sent again with the revision it saw.
    let (s, _, _) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0005",
            json!([{"key": "temperature", "value": 0.2, "base_rev": 1}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    // A retried op applies once.
    let (s, _, again) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0005",
            json!([{"key": "temperature", "value": 0.2, "base_rev": 1}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{again}");

    // A failed change in a batch applies none of it.
    let (s, _, _) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0006",
            json!([
                {"key": "openai_max_context", "value": 1, "base_rev": 0},
                {"key": "temperature", "value": 9, "base_rev": 0}
            ]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Sections of prompt entries are RustyTavern's layout and stay out of
    // the export; the reorder lands in SillyTavern's prompt_order.
    let order = json!([{"character_id": 100001, "order": [
        {"identifier": "style-note", "enabled": true},
        {"identifier": "main", "enabled": true},
        {"identifier": "chatHistory", "enabled": true}
    ]}]);
    let (s, _, j) = send(
        &h.app,
        edit(
            id,
            "op-pr-e0007",
            json!([
                {"key": "prompt_order", "value": order, "base_rev": 0},
                {"key": "layout/prompt_sections", "value": [{"id": "s1", "name": "Style", "at": "style-note"}], "base_rev": 0}
            ]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, d) = send(&h.app, get(&format!("/api/presets/{id}"), None)).await;
    assert_eq!(d["revs"]["temperature"], 2);
    assert_eq!(d["revs"]["openai_max_context"], Value::Null);
    assert_eq!(d["layout"]["prompt_sections"][0]["name"], "Style");
    let out = export(&h.app, id).await;
    assert_eq!(out["temperature"], 0.2);
    assert_eq!(out["openai_max_context"], 16384);
    assert_eq!(out["prompt_order"], order);
    assert_eq!(out["prompts"][2]["content"], "Keep it very short.");
    assert!(!out.to_string().contains("prompt_sections"));

    // Bad keys are refused.
    for (op, change) in [
        (
            "op-pr-e0008",
            json!({"key": "prompts", "value": [], "base_rev": 0}),
        ),
        (
            "op-pr-e0009",
            json!({"key": "prompts/main", "value": {"identifier": "other"}, "base_rev": 0}),
        ),
    ] {
        let (s, _, _) = send(&h.app, edit(id, op, json!([change]))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn presets_go_into_sections_and_to_the_trash() {
    let h = harness(AuthMode::Local).await;
    let (_, _, j) = send(&h.app, import("op_id=op-pr-s0001", &json!({"temp": 1}))).await;
    let id = j["id"].as_i64().unwrap();
    let rev = j["rev"].as_i64().unwrap();
    let section = |op: &str, base_rev: i64, name: &str| {
        post_local(
            &format!("/api/presets/{id}/section"),
            json!({"op_id": op, "base_rev": base_rev, "section": name}),
        )
    };
    let (s, _, p) = send(&h.app, section("op-pr-s0002", rev, "  Roleplay ")).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["section"], "Roleplay");
    let (s, _, _) = send(&h.app, section("op-pr-s0003", rev, "Stale")).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, _, list) = send(&h.app, get("/api/presets", None)).await;
    assert_eq!(list[0]["section"], "Roleplay");

    // A preset with edited keys can be purged.
    let (s, _, _) = send(
        &h.app,
        edit(
            id,
            "op-pr-s0004",
            json!([{"key": "temp", "value": 2, "base_rev": 0}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let rev = list[0]["rev"].as_i64().unwrap() + 1;
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/trash/delete",
            json!({"op_id": "op-pr-s0005", "kind": "preset", "id": id, "base_rev": rev}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/trash/purge",
            json!({"op_id": "op-pr-s0006", "kind": "preset", "id": id}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}
