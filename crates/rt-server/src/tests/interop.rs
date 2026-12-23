// SPDX-License-Identifier: AGPL-3.0-or-later

//! The SillyTavern module switch (OPS-13): on by default, off per user by
//! one settings key, every SillyTavern route refuses while off, PNG cards
//! and RustyTavern's own export keep working, and the JSONL destination
//! pauses and catches up.

use rt_core::card::CardJson;
use serde_json::{Value, json};

use super::library::raw;
use super::*;

const KEY: &str = "interop.sillytavern";

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn post_bytes(path: &str, body: Vec<u8>) -> Request<Body> {
    Request::post(path)
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(body))
        .unwrap()
}

async fn switch(h: &Harness, op: &str, value: Value, base: i64) -> i64 {
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "user", "key": KEY, "value": value, "base_rev": base}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["revs"][0].as_i64().unwrap()
}

/// Every SillyTavern route, as (what, request).
fn st_requests(chat: i64, book: i64, preset: i64) -> Vec<(&'static str, Request<Body>)> {
    vec![
        (
            "chat export",
            get(&format!("/api/chats/{chat}/export?format=st-jsonl"), None),
        ),
        (
            "lorebook import",
            post_bytes(
                "/api/lorebooks/import?op_id=op-st-off0001",
                br#"{"entries": {}}"#.to_vec(),
            ),
        ),
        (
            "lorebook export",
            get(&format!("/api/lorebooks/{book}/export"), None),
        ),
        (
            "preset import",
            post_bytes(
                "/api/presets/import?op_id=op-st-off0002&kind=text_completion",
                br#"{"temp": 0.7}"#.to_vec(),
            ),
        ),
        (
            "preset export",
            get(&format!("/api/presets/{preset}/export"), None),
        ),
        (
            "quick replies",
            post_local(
                "/api/quick-replies/import",
                json!({"op_id": "op-st-off0003", "scope": "user", "set": {"qrList": []}}),
            ),
        ),
        (
            "regex",
            post_local(
                "/api/regex/import",
                json!({"op_id": "op-st-off0004", "scope": "user", "scripts": []}),
            ),
        ),
        (
            "theme",
            post_local(
                "/api/themes/import",
                json!({"op_id": "op-st-off0006", "theme": {"main_text_color": "#fff"}}),
            ),
        ),
        ("jsonl status", get("/api/jsonl/status", None)),
        (
            "jsonl start",
            post_local(
                "/api/jsonl/start",
                json!({"op_id": "op-st-off0005", "folder": ""}),
            ),
        ),
    ]
}

#[tokio::test]
async fn switching_the_module_off_refuses_st_routes_and_keeps_core() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-st001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();

    // On by default: SillyTavern import works with no setting stored.
    let (s, _, book) = send(
        &h.app,
        post_bytes(
            "/api/lorebooks/import?op_id=op-st-on00001&name=Seas",
            br#"{"entries": {"0": {"key": ["sea"], "content": "Salt."}}}"#.to_vec(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{book}");
    let book = book["id"].as_i64().unwrap();
    let (s, _, preset) = send(
        &h.app,
        post_bytes(
            "/api/presets/import?op_id=op-st-on00002&kind=text_completion&name=Warm",
            br#"{"temp": 0.9}"#.to_vec(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{preset}");
    let preset = preset["id"].as_i64().unwrap();
    let (s, _, _) = raw(
        &h.app,
        get(&format!("/api/chats/{chat}/export?format=st-jsonl"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let rev = switch(&h, "op-st-sw00001", json!(false), 0).await;

    for (what, req) in st_requests(chat, book, preset) {
        let (s, _, j) = send(&h.app, req).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{what}: {j}");
        assert_eq!(j["error"], "module_off", "{what}");
        assert_eq!(j["details"]["module"], "sillytavern", "{what}");
        assert!(
            j["message"].as_str().unwrap().contains("Settings"),
            "{what}: the message says where to turn it on"
        );
    }
    // Nothing was stored by the refused imports.
    let (_, _, books) = send(&h.app, get("/api/lorebooks", None)).await;
    assert_eq!(books.as_array().map_or(0, Vec::len), 1, "{books}");

    // Core stays: PNG card import and export, RustyTavern's own chat JSON,
    // and the records the module brought in.
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Ann"}})
            .to_string()
            .into_bytes(),
    )
    .unwrap();
    let file = rt_core::card::export_png(&png(), &card, None).unwrap();
    let (s, _, j) = send(
        &h.app,
        post_bytes("/api/characters/import?op_id=op-st-png0001", file),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let ann = j["id"].as_i64().unwrap();
    let (s, headers, _) = raw(&h.app, get(&format!("/api/characters/{ann}/export"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/png");
    let (s, _, j) = send(
        &h.app,
        get(&format!("/api/chats/{chat}/export?format=json"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["format"], "rustytavern.chat");
    let (s, _, _) = send(&h.app, get(&format!("/api/lorebooks/{book}"), None)).await;
    assert_eq!(s, StatusCode::OK);

    // Back on (by removing the key): the routes answer again.
    switch(&h, "op-st-sw00002", Value::Null, rev).await;
    let (s, headers, _) = raw(&h.app, get(&format!("/api/lorebooks/{book}/export"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("Seas.json")
    );
}

#[tokio::test]
async fn the_jsonl_destination_pauses_while_the_module_is_off() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-st002", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let (s, _, st) = send(
        &h.app,
        post_local(
            "/api/jsonl/start",
            json!({"op_id": "op-st-js00001", "folder": ""}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);

    let rev = switch(&h, "op-st-sw00003", json!(false), 0).await;
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": "op-st-say0001", "text": "Written while off."}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
    // The destination's own setting is untouched.
    let on = h
        .store
        .read(move |c| {
            Ok(
                rt_store::settings::scope(c, me, rt_core::settings::Scope::User)?
                    [rt_store::jsonl::ENABLED_KEY]
                    .value
                    .clone(),
            )
        })
        .await
        .unwrap();
    assert_eq!(on, json!(true));

    // Back on: the chat changed while off is written again.
    switch(&h, "op-st-sw00004", json!(true), rev).await;
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    let root = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    let mut text = String::new();
    for dir in std::fs::read_dir(&root).unwrap().flatten() {
        for f in std::fs::read_dir(dir.path()).unwrap().flatten() {
            text.push_str(&std::fs::read_to_string(f.path()).unwrap());
        }
    }
    assert!(text.contains("Written while off."), "{text}");
}

#[test]
fn the_folder_scan_counts_without_writing() {
    use crate::interop::{Interop, SILLYTAVERN};
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("data").join("default-user");
    std::fs::create_dir_all(user.join("characters")).unwrap();
    std::fs::create_dir_all(user.join("chats").join("Ann")).unwrap();
    std::fs::create_dir_all(user.join("worlds")).unwrap();
    std::fs::write(user.join("characters").join("Ann.png"), png()).unwrap();
    std::fs::write(user.join("chats").join("Ann").join("one.jsonl"), "{}\n").unwrap();
    std::fs::write(user.join("worlds").join("Seas.json"), "{}").unwrap();
    let before = std::fs::read_dir(&user).unwrap().count();

    let p = SILLYTAVERN.import().scan(dir.path()).unwrap();
    assert_eq!(p.root, user);
    assert_eq!(
        p.counts,
        vec![
            ("characters", 1),
            ("chats", 1),
            ("group chats", 0),
            ("World Info books", 1)
        ]
    );
    assert_eq!(std::fs::read_dir(&user).unwrap().count(), before);
    assert!(SILLYTAVERN.import().scan(&user.join("chats")).is_err());
}
