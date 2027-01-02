// SPDX-License-Identifier: AGPL-3.0-or-later

//! The character list, favorites and image URLs.

use rt_core::card::CardJson;
use serde_json::{Value, json};

use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

pub(super) async fn character(
    store: &Store,
    user: i64,
    name: &'static str,
    image: Option<Vec<u8>>,
) -> i64 {
    let hash = image.map(|bytes| {
        let put = store.blobs().put(&bytes).unwrap();
        (put.hash.to_hex(), put)
    });
    store
        .write(Durability::Full, move |tx| {
            if let Some((_, put)) = &hash {
                rt_store::blobs::record(tx, put)?;
            }
            let card =
                json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name}})
                    .to_string();
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v2",
                    name,
                    creator: Some("Kit"),
                    image_hash: hash.as_ref().map(|(h, _)| h.as_str()),
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

pub(super) async fn raw(
    app: &Router,
    req: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    (
        status,
        headers,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

#[tokio::test]
async fn character_list_filters_sorts_and_pages() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let ann = character(&h.store, me, "Ann Sailor", Some(png(600, 900))).await;
    let bo = character(&h.store, me, "Bo Baker", None).await;
    let tag = h
        .store
        .write(Durability::Full, move |tx| {
            let t = rt_store::library::ensure_tag(tx, me, "Sea", false, None, None)?;
            rt_store::library::tag_character(tx, ann, t)?;
            Ok(t)
        })
        .await
        .unwrap();

    let (s, _, j) = send(&h.app, get("/api/characters", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["total"], 2);
    assert_eq!(j["characters"][0]["id"], bo, "newest first");
    let a = &j["characters"][1];
    assert_eq!(a["name"], "Ann Sailor");
    assert_eq!(a["creator"], "Kit");
    assert_eq!(a["tags"], json!([tag]));
    assert!(a["image"].as_str().unwrap().len() == 64);
    assert_eq!(j["tags"][0]["name"], "Sea");

    let (_, _, j) = send(&h.app, get("/api/characters?q=sail%20ANN", None)).await;
    assert_eq!(j["total"], 1);
    let (_, _, j) = send(&h.app, get(&format!("/api/characters?tag={tag}"), None)).await;
    assert_eq!(j["characters"][0]["id"], ann);
    let (_, _, j) = send(
        &h.app,
        get("/api/characters?sort=name&limit=1&offset=1", None),
    )
    .await;
    assert_eq!(j["total"], 2);
    assert_eq!(j["characters"].as_array().unwrap().len(), 1);
    assert_eq!(j["characters"][0]["id"], bo);

    // Favorites check the revision.
    let rev = 1;
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{bo}/favorite"),
            json!({"op_id": "op-fav-0001", "base_rev": rev + 5, "favorite": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let (_, _, j) = send(&h.app, get("/api/characters", None)).await;
    let current = j["characters"][0]["rev"].as_i64().unwrap();
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{bo}/favorite"),
            json!({"op_id": "op-fav-0002", "base_rev": current, "favorite": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, j) = send(&h.app, get("/api/characters?favorite=true", None)).await;
    assert_eq!(j["total"], 1);
    assert_eq!(j["characters"][0]["id"], bo);

    // LIB-06: follow latest, then pin a chat back to a version.
    let (_, _, c) = send(&h.app, get(&format!("/api/characters/{bo}"), None)).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{bo}/follow"),
            json!({"op_id": "op-follow-01", "base_rev": c["rev"], "policy": "latest"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-pin1", "character_id": bo}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let (_, _, v) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    assert_eq!(v["members"][0]["card_version_id"], Value::Null, "{v}");
    assert_eq!(v["members"][0]["current_version_id"], c["version_id"]);
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/members/pin"),
            json!({"op_id": "op-pin-0001", "base_rev": v["rev"], "character_id": bo,
                   "version_id": c["version_id"]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, v) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    assert_eq!(v["members"][0]["card_version_id"], c["version_id"]);
}

#[tokio::test]
async fn images_are_immutable_and_thumbnails_are_small() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let original = png(600, 900);
    character(&h.store, me, "Ann", Some(original.clone())).await;
    let hash = blake3::hash(&original).to_hex().to_string();

    let (s, headers, body) = raw(&h.app, get(&format!("/api/images/{hash}"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body, original);
    assert_eq!(headers["content-type"], "image/png");
    assert!(
        headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );

    let (s, headers, small) = raw(&h.app, get(&format!("/api/images/{hash}/small"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    let img = image::load_from_memory(&small).unwrap();
    assert_eq!((img.width(), img.height()), (85, 128));
    assert!(small.len() < original.len());
    // The second request reads the stored thumbnail.
    let (_, _, again) = raw(&h.app, get(&format!("/api/images/{hash}/small"), None)).await;
    assert_eq!(again, small);
    let etag = headers["etag"].to_str().unwrap().to_string();
    let mut req = get(&format!("/api/images/{hash}/small"), None);
    req.headers_mut()
        .insert(header::IF_NONE_MATCH, etag.parse().unwrap());
    let (s, _, body) = raw(&h.app, req).await;
    assert_eq!(s, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());

    // The grid size is a small JPEG with the same long cache and ETag.
    let (s, headers, list) = raw(&h.app, get(&format!("/api/images/{hash}/list"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert!(
        headers["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert!(headers.contains_key("etag"));
    let img = image::load_from_memory(&list).unwrap();
    assert_eq!((img.width(), img.height()), (213, 320));
    assert!(list.len() < 16 * 1024);

    // Unknown sizes, unknown hashes and other people's images are 404.
    let (s, _, _) = raw(&h.app, get(&format!("/api/images/{hash}/huge"), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let other = blake3::hash(b"nope").to_hex().to_string();
    let (s, _, _) = raw(&h.app, get(&format!("/api/images/{other}"), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = raw(&h.app, get("/api/images/not-a-hash", None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

fn post_bytes(path: &str, body: Vec<u8>) -> Request<Body> {
    Request::post(path)
        .header(CSRF_HEADER, "1")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn export_keeps_non_ascii_name_in_content_disposition() {
    let h = harness(AuthMode::Local).await;
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": "Öst"}})
            .to_string()
            .into_bytes(),
    )
    .unwrap();
    let file = rt_core::card::export_png(&png(60, 90), &card, None).unwrap();
    let (s, _, j) = send(
        &h.app,
        post_bytes("/api/characters/import?op_id=op-imp-0900", file),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"]
        .as_i64()
        .or_else(|| j["character"]["id"].as_i64())
        .unwrap();
    let (s, headers, _) = raw(&h.app, get(&format!("/api/characters/{id}/export"), None)).await;
    assert_eq!(s, StatusCode::OK);
    let d = headers["content-disposition"].to_str().unwrap();
    assert!(d.contains("filename*=UTF-8''%C3%96st.png"), "{d}");
    assert!(d.contains("filename=\"_st.png\""), "{d}");
}

#[tokio::test]
async fn edit_import_export_and_restore_cards() {
    let h = harness(AuthMode::Local).await;
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
            "name": "Ann", "description": "A sailor.", "extensions": {"tool": {"x": 1}}
        }})
        .to_string()
        .into_bytes(),
    )
    .unwrap();
    let file = rt_core::card::export_png(&png(60, 90), &card, None).unwrap();
    let (s, _, j) = send(
        &h.app,
        post_bytes("/api/characters/import?op_id=op-imp-0001", file),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    // Other open apps learn of the import (#285).
    let (_, _, sync) = send(&h.app, get("/api/sync?since=0", None)).await;
    assert!(
        sync["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "character"
                && e["payload"]["op"] == "created"
                && e["payload"]["id"] == id),
        "{sync}"
    );

    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_eq!(view["fields"]["description"], "A sailor.");
    assert_eq!(view["spec"], "v2");
    assert_eq!(view["versions"].as_array().unwrap().len(), 1);
    let first_version = view["version_id"].clone();
    let rev = view["rev"].as_i64().unwrap();

    // Edit: set one field, remove another; unknown fields survive.
    let (s, _, j) = send(&h.app, post_local(&format!("/api/characters/{id}/update"), json!({"op_id": "op-edit-0001", "base_rev": rev, "fields": {"description": "A captain.", "scenario": "At sea."}}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/update"),
            json!({"op_id": "op-edit-0002", "base_rev": rev, "fields": {"description": "Lost."}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let rev = j["rev"].as_i64().unwrap();
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/update"),
            json!({"op_id": "op-edit-0003", "base_rev": rev, "fields": {"name": " "}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Export as PNG reads back with the edit and the unknown extension.
    let (s, headers, bytes) = raw(&h.app, get(&format!("/api/characters/{id}/export"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/png");
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("Ann.png")
    );
    let back = rt_core::card::import(&bytes).unwrap();
    assert_eq!(back.card.str_field("description"), Some("A captain."));
    assert_eq!(back.card.str_field("scenario"), Some("At sea."));
    assert_eq!(back.card.fields()["extensions"]["tool"]["x"], 1);
    // The first version is still exportable.
    let (_, _, old) = raw(
        &h.app,
        get(
            &format!("/api/characters/{id}/export?format=json&version={first_version}"),
            None,
        ),
    )
    .await;
    let old: serde_json::Value = serde_json::from_slice(&old).unwrap();
    assert_eq!(old["data"]["description"], "A sailor.");

    // A JPEG avatar is stored as PNG and becomes a new version.
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::new(30, 30))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let (s, _, j) = send(
        &h.app,
        post_bytes(
            &format!("/api/characters/{id}/image?op_id=op-img-0001&base_rev={rev}"),
            jpeg.into_inner(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    let (_, headers, _) = raw(
        &h.app,
        get(
            &format!("/api/images/{}", view["image"].as_str().unwrap()),
            None,
        ),
    )
    .await;
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(view["versions"].as_array().unwrap().len(), 3);

    // Restore the first version.
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/restore"),
            json!({"op_id": "op-rest-0001", "base_rev": view["rev"], "version_id": first_version}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_eq!(view["fields"]["description"], "A sailor.");
    assert!(view["fields"].get("scenario").is_none());
    assert_eq!(view["versions"].as_array().unwrap().len(), 4);

    // Not a card.
    let (s, _, j) = send(
        &h.app,
        post_bytes(
            "/api/characters/import?op_id=op-imp-0002",
            b"hello".to_vec(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn a_new_character_exports_as_a_v3_png() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters",
            json!({"op_id": "op-new-0001", "fields": {"name": "Cy", "first_mes": "Hi."}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    let (s, _, bytes) = raw(&h.app, get(&format!("/api/characters/{id}/export"), None)).await;
    assert_eq!(s, StatusCode::OK);
    let back = rt_core::card::import(&bytes).unwrap();
    assert_eq!(back.card.spec(), rt_core::card::Spec::V3);
    assert_eq!(back.card.name(), "Cy");
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/characters",
            json!({"op_id": "op-new-0002", "fields": {"first_mes": "Hi."}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn tags_create_assign_filter_recolor_and_trash() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let ann = character(&h.store, me, "Ann", None).await;
    let bo = character(&h.store, me, "Bo", None).await;
    let new_tag = |op: &'static str, body: serde_json::Value| {
        let mut b = body;
        b["op_id"] = json!(op);
        post_local("/api/tags", b)
    };
    let (s, _, sea) = send(
        &h.app,
        new_tag("op-tag-0001", json!({"name": "Sea", "color": "#0af"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{sea}");
    let (_, _, fav) = send(
        &h.app,
        new_tag("op-tag-0002", json!({"name": "Faves", "folder": true})),
    )
    .await;
    assert_eq!(fav["kind"], "folder");
    let (s, _, _) = send(&h.app, new_tag("op-tag-0003", json!({"name": "sea"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "names ignore case");
    let (s, _, _) = send(
        &h.app,
        new_tag("op-tag-0004", json!({"name": "Red", "color": "red"})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (sid, fid) = (sea["id"].as_i64().unwrap(), fav["id"].as_i64().unwrap());
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/tags/assign",
            json!({"op_id": "op-asg-0001", "tag_id": sid, "character_ids": [ann, bo]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["changed"], 2);
    send(
        &h.app,
        post_local(
            "/api/tags/assign",
            json!({"op_id": "op-asg-0002", "tag_id": fid, "character_ids": [ann]}),
        ),
    )
    .await;
    let (_, _, j) = send(
        &h.app,
        get(&format!("/api/characters?tags={sid},{fid}"), None),
    )
    .await;
    assert_eq!(j["total"], 1);
    assert_eq!(j["characters"][0]["id"], ann);
    let (_, _, j) = send(
        &h.app,
        get(&format!("/api/characters?tags={sid}&not_tags={fid}"), None),
    )
    .await;
    assert_eq!(j["characters"][0]["id"], bo);
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/tags/assign",
            json!({"op_id": "op-asg-0003", "tag_id": sid, "character_ids": [bo], "add": false}),
        ),
    )
    .await;
    assert_eq!(j["changed"], 1);

    // Recolor with the right rev; clear a color with null.
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/tags/{sid}/update"),
            json!({"op_id": "op-tup-0001", "base_rev": 1, "name": "Ocean", "color2": "#112233"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["color"], "#0af");
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/tags/{sid}/update"),
            json!({"op_id": "op-tup-0002", "base_rev": 2, "color": null}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["color"], serde_json::Value::Null);
    assert_eq!(j["name"], "Ocean");
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/tags/{sid}/update"),
            json!({"op_id": "op-tup-0003", "base_rev": 1, "name": "Late"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // A tag in the trash disappears from the list and from characters.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/trash/delete",
            json!({"op_id": "op-del-0001", "kind": "tag", "id": fid, "base_rev": 1}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, j) = send(&h.app, get("/api/characters", None)).await;
    assert_eq!(j["tags"].as_array().unwrap().len(), 1);
    let a = j["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == ann)
        .unwrap()
        .clone();
    assert_eq!(a["tags"], json!([sid]));
    let (s, _, j) = send(&h.app, new_tag("op-tag-0005", json!({"name": "Faves"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("trash"), "{j}");
}

/// The editor's Undo after a save (CHAT-21) sends the fields back as a
/// normal edit: a new version, with the saved one kept in the history.
#[tokio::test]
async fn undoing_a_save_adds_a_version_and_restores_the_fields() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let id = character(&h.store, me, "Ann", None).await;
    let url = format!("/api/characters/{id}/update");
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    let before = view["fields"].clone();
    let versions = view["versions"].as_array().unwrap().len();

    let (s, _, j) = send(&h.app, post_local(&url, json!({"op_id": "op-undo-0001", "base_rev": view["rev"], "fields": {"description": "Changed.", "scenario": "Added."}}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // Undo: each saved key back to its earlier value, null where it was unset.
    let undo = json!({
        "description": before.get("description").cloned().unwrap_or(Value::Null),
        "scenario": before.get("scenario").cloned().unwrap_or(Value::Null),
    });
    let (s, _, j) = send(
        &h.app,
        post_local(
            &url,
            json!({"op_id": "op-undo-0002", "base_rev": j["rev"], "fields": undo}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (_, _, after) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    let field = |v: &Value, k: &str| {
        v.get(k)
            .filter(|x| !x.is_null() && x != &&json!(""))
            .cloned()
    };
    assert_eq!(
        field(&after["fields"], "description"),
        field(&before, "description")
    );
    assert_eq!(
        field(&after["fields"], "scenario"),
        field(&before, "scenario")
    );
    assert_eq!(
        after["versions"].as_array().unwrap().len(),
        versions + 2,
        "both saves are versions"
    );
}
