// SPDX-License-Identifier: AGPL-3.0-or-later

//! Cards an extension hands over (EXT-15): what it may put in one, that the
//! file imports back unchanged, and that nothing happens without a grant.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::*;

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

/// Installs `writer` and turns it on.
async fn running(h: &Harness, permissions: Value) {
    let manifest = json!({"id": "writer", "name": "Writer", "version": "1.0.0", "sdk": "^0.1.2",
                          "main": "main.js", "permissions": permissions});
    let install = json!({"op_id": "op-card-install", "manifest": manifest,
                         "code": "export default () => {};", "base_rev": 0});
    ok(h, "/api/extensions", install).await;
    let on = json!({"op_id": "op-card-enable", "enabled": true, "granted": permissions,
                    "base_rev": 0});
    ok(h, "/api/extensions/writer/enabled", on).await;
}

fn card() -> Value {
    json!({"name": "Mara \"M\" Öst", "description": "Line one\n{{char}} 灯", "first_mes": "Halt.",
           "alternate_greetings": ["Hm?"], "tags": ["guard", "north"]})
}

/// The card's fields in the library, as they are stored.
async fn stored(h: &Harness, id: &Value) -> Value {
    let (s, _, j) = send(
        &h.app,
        get(&format!("/api/characters/{id}/export?format=json"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

async fn characters(h: &Harness) -> usize {
    let (_, _, j) = send(&h.app, get("/api/characters", None)).await;
    j["total"].as_u64().unwrap() as usize
}

const PNG: &str = "/api/ext/writer/cards/png";
const ADD: &str = "/api/ext/writer/cards/add";

#[tokio::test]
async fn a_card_file_imports_back_unchanged() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    let mut picture = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2)
        .write_to(&mut picture, image::ImageFormat::WebP)
        .unwrap();
    for image in [Value::Null, json!(STANDARD.encode(picture.into_inner()))] {
        let req = post_local(PNG, json!({"card": card(), "image": image}));
        let res = h.app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["content-type"], "image/png");
        let file = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let back = rt_core::card::import(&file).unwrap();
        let v: &Value = back.card.value();
        assert_eq!(
            (&v["spec"], &v["spec_version"]),
            (&json!("chara_card_v3"), &json!("3.0"))
        );
        for (k, want) in card().as_object().unwrap() {
            assert_eq!(&v["data"][k], want, "{k}");
        }
        assert_eq!(v["data"]["group_only_greetings"], json!([]));
        assert!(back.v2_companion.is_some(), "older frontends read it too");
    }
    assert_eq!(characters(&h).await, 0, "a file adds nothing");
}

#[tokio::test]
async fn adding_twice_with_one_op_id_makes_one_character() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    let body = json!({"op_id": "op-card-0001", "card": card(), "image": null});
    let first = ok(&h, ADD, body.clone()).await;
    assert_eq!(ok(&h, ADD, body).await, first);
    assert_eq!(characters(&h).await, 1);
    let v = stored(&h, &first["id"]).await;
    assert_eq!(v["data"]["alternate_greetings"], json!(["Hm?"]));
}

#[tokio::test]
async fn only_text_fields_and_only_with_the_grant() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["storage"])).await;
    for (path, body) in [
        (PNG, json!({"card": card(), "image": null})),
        (
            ADD,
            json!({"op_id": "op-card-0001", "card": card(), "image": null}),
        ),
    ] {
        let (s, _, j) = send(&h.app, post_local(path, body)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
        assert_eq!(j["error"], "extension_refused");
    }

    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    let add = |change: Value, image: Value| {
        let mut card = card();
        for (k, v) in change.as_object().unwrap() {
            card[k] = v.clone();
        }
        post_local(
            ADD,
            json!({"op_id": "op-card-0002", "card": card, "image": image}),
        )
    };
    for (change, image) in [
        (json!({"name": " "}), Value::Null),
        (json!({}), json!("not base64!")),
        (json!({}), json!(STANDARD.encode("not a picture"))),
    ] {
        let (s, _, j) = send(&h.app, add(change, image)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    }
    // Regex scripts and lorebooks act on chats, so they cannot ride along.
    for hidden in [
        json!({"extensions": {"regex_scripts": []}}),
        json!({"character_book": {}}),
    ] {
        let res = h.app.clone().oneshot(add(hidden, Value::Null)).await;
        assert_eq!(res.unwrap().status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(characters(&h).await, 0);
}

const SAVED: &str = "/api/ext/writer/cards/saved?key=draft-1";

async fn saved(h: &Harness) -> Value {
    let (s, _, j) = send(&h.app, get(SAVED, None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["character"].clone()
}

fn save(op: &str, card: Value, base_rev: Value) -> Value {
    json!({"op_id": op, "card": card, "image": null, "key": "draft-1", "base_rev": base_rev})
}

async fn refused(h: &Harness, body: Value) -> StatusCode {
    let (s, _, j) = send(&h.app, post_local(ADD, body)).await;
    assert!(!s.is_success(), "{j}");
    s
}

fn picture(width: u32) -> String {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, 2)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

#[tokio::test]
async fn the_same_key_updates_the_character_it_made() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    assert_eq!(saved(&h).await, Value::Null);
    let mut first = save("op-save-0001", card(), Value::Null);
    first["image"] = json!(picture(3));
    let made = ok(&h, ADD, first.clone()).await;
    assert_eq!(made["existing"], false);
    let id = made["id"].clone();
    let path = format!("/api/characters/{id}");
    let (_, _, view) = send(&h.app, get(&path, None)).await;
    let now = saved(&h).await;
    assert_eq!(
        now,
        json!({"id": id, "rev": view["rev"], "name": card()["name"], "changed": false})
    );

    // What the user adds in the library is theirs.
    let theirs = json!({"op_id": "op-edit-0001", "base_rev": now["rev"], "fields": {
        "system_prompt": "Stay calm.", "description": "Mine",
        "character_book": {"entries": []}}});
    ok(&h, &format!("{path}/update"), theirs).await;
    // The dialog was opened before that edit.
    let body = |op: &str, rev: &Value| {
        let mut c = card();
        c["description"] = json!("Newer");
        c["scenario"] = json!("");
        save(op, c, rev.clone())
    };
    let stale = refused(&h, body("op-save-0002", &now["rev"])).await;
    assert_eq!(stale, StatusCode::CONFLICT);
    // A dialog that offered a new character does not update one.
    let unseen = refused(&h, body("op-save-0003", &Value::Null)).await;
    assert_eq!(unseen, StatusCode::CONFLICT);
    assert_eq!(
        stored(&h, &id).await["data"]["description"],
        "Mine",
        "a refused save changes nothing"
    );

    let now = saved(&h).await;
    assert_eq!(now["changed"], true);
    let again = body("op-save-0004", &now["rev"]);
    let updated = ok(&h, ADD, again.clone()).await;
    assert_eq!((&updated["id"], &updated["existing"]), (&id, &json!(true)));
    assert_eq!(ok(&h, ADD, again).await, updated, "a retry applies once");
    assert_eq!(characters(&h).await, 1);
    let v = stored(&h, &id).await;
    assert_eq!(v["data"]["description"], "Newer");
    assert_eq!(v["data"]["system_prompt"], "Stay calm.");
    assert_eq!(v["data"]["character_book"], json!({"entries": []}));
    let (_, _, after) = send(&h.app, get(&path, None)).await;
    assert_eq!(after["image"], view["image"], "the picture stays");
    assert_eq!(after["rev"], updated["rev"]);
    assert_eq!(after["versions"].as_array().unwrap().len(), 3);
    assert_eq!(saved(&h).await["changed"], false);

    // A new picture replaces the old one.
    let mut pictured = body("op-save-0005", &after["rev"]);
    pictured["image"] = json!(picture(5));
    ok(&h, ADD, pictured).await;
    let (_, _, last) = send(&h.app, get(&path, None)).await;
    assert_ne!(last["image"], view["image"]);

    // Another key is another character.
    let mut other = save("op-save-0006", card(), Value::Null);
    other["key"] = json!("draft-2");
    assert_ne!(ok(&h, ADD, other).await["id"], id);
    assert_eq!(characters(&h).await, 2);
}

#[tokio::test]
async fn a_deleted_character_is_made_anew() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    let made = ok(&h, ADD, save("op-save-0001", card(), Value::Null)).await;
    let rev = saved(&h).await["rev"].clone();
    let bin = json!({"op_id": "op-bin-00001", "kind": "character", "id": made["id"],
                     "base_rev": rev});
    ok(&h, "/api/trash/delete", bin).await;
    assert_eq!(saved(&h).await, Value::Null);
    let gone = refused(&h, save("op-save-0002", card(), rev)).await;
    assert_eq!(gone, StatusCode::NOT_FOUND);
    let next = ok(&h, ADD, save("op-save-0003", card(), Value::Null)).await;
    assert_ne!(next["id"], made["id"]);
    assert_eq!(saved(&h).await["id"], next["id"]);
}

#[tokio::test]
async fn a_key_belongs_to_one_extension_and_needs_the_grant() {
    let h = harness(AuthMode::Local).await;
    running(&h, json!(["characters:create"])).await;
    ok(&h, ADD, save("op-save-0001", card(), Value::Null)).await;
    let manifest = json!({"id": "other", "name": "Other", "version": "1.0.0", "sdk": "^0.1.2",
                          "main": "main.js", "permissions": ["characters:create"]});
    let install = json!({"op_id": "op-other-install", "manifest": manifest,
                         "code": "export default () => {};", "base_rev": 0});
    ok(&h, "/api/extensions", install).await;
    let on = json!({"op_id": "op-other-enable", "enabled": true,
                    "granted": ["characters:create"], "base_rev": 0});
    let path = "/api/ext/other/cards/saved?key=draft-1";
    let (s, _, j) = send(&h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    ok(&h, "/api/extensions/other/enabled", on).await;
    let (s, _, j) = send(&h.app, get(path, None)).await;
    assert_eq!((s, &j["character"]), (StatusCode::OK, &Value::Null));
    let made = ok(
        &h,
        "/api/ext/other/cards/add",
        save("op-save-0002", card(), Value::Null),
    )
    .await;
    assert_eq!(made["existing"], false);
    assert_eq!(characters(&h).await, 2);
    for key in [String::new(), "k".repeat(201)] {
        let mut body = save("op-save-0003", card(), Value::Null);
        body["key"] = json!(key);
        assert_eq!(refused(&h, body).await, StatusCode::BAD_REQUEST);
    }
}
