// SPDX-License-Identifier: AGPL-3.0-or-later

//! The character list, favorites and image URLs.

use serde_json::json;

use super::*;

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

async fn character(store: &Store, user: i64, name: &'static str, image: Option<Vec<u8>>) -> i64 {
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
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

async fn raw(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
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

    // Unknown sizes, unknown hashes and other people's images are 404.
    let (s, _, _) = raw(&h.app, get(&format!("/api/images/{hash}/huge"), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let other = blake3::hash(b"nope").to_hex().to_string();
    let (s, _, _) = raw(&h.app, get(&format!("/api/images/{other}"), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = raw(&h.app, get("/api/images/not-a-hash", None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
