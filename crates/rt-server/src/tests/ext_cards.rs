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
