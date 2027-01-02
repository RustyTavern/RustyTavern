// SPDX-License-Identifier: AGPL-3.0-or-later

//! The image archive (LIB-13): only images nothing uses are archived,
//! they still load from the archive, and they can be put back.

use serde_json::json;

use super::library::raw;
use super::*;

fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([shade, 40, 90, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// A character whose first version had `old` and whose current one has
/// `new`. Returns `(character, old hash, new hash)`.
async fn with_new_image(
    store: &Store,
    user: i64,
    old: Vec<u8>,
    new: Vec<u8>,
) -> (i64, String, String) {
    let (a, b) = (
        store.blobs().put(&old).unwrap(),
        store.blobs().put(&new).unwrap(),
    );
    store
        .write(Durability::Full, move |tx| {
            rt_store::blobs::record(tx, &a)?;
            rt_store::blobs::record(tx, &b)?;
            fn version(hash: &str) -> rt_store::library::NewVersion<'_> {
                rt_store::library::NewVersion {
                    spec: "v2",
                    name: "Iris",
                    creator: None,
                    image_hash: Some(hash),
                    image_animated: false,
                    card_json:
                        br#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Iris"}}"#,
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                }
            }
            let (old_hash, new_hash) = (a.hash.to_hex(), b.hash.to_hex());
            let (id, _) =
                rt_store::library::create_character(tx, user, false, &version(&old_hash))?;
            rt_store::library::add_version(tx, id, &version(&new_hash))?;
            Ok((id, old_hash, new_hash))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn old_images_are_archived_still_load_and_come_back() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let (character, old, new) = with_new_image(&h.store, me, png(10), png(200)).await;

    let (s, _, j) = send(&h.app, get("/api/archive", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["candidates"]["images"], 1, "only the old image: {j}");
    let (_, _, j) = send(&h.app, get("/api/archive?older_than_days=1", None)).await;
    assert_eq!(j["candidates"]["images"], 0, "too recent");

    let (_, _, before) = raw(&h.app, get(&format!("/api/images/{old}"), None)).await;
    let (s, _, j) = send(
        &h.app,
        post_local("/api/archive/run", json!({"op_id": "op-arch-0001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["images"], 1);
    let blobs = h.store.blobs();
    let old_hash: rt_store::blobs::BlobHash = old.parse().unwrap();
    assert!(!blobs.path(&old_hash).exists(), "original removed");
    assert!(blobs.archive_path(&old_hash).exists());
    assert!(
        blobs.path(&new.parse().unwrap()).exists(),
        "the current image stays"
    );

    // Still loads, byte for byte, from the archive.
    let (s, _, after) = raw(&h.app, get(&format!("/api/images/{old}"), None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(after, before);
    let (_, _, j) = send(&h.app, get("/api/archive", None)).await;
    assert_eq!(j["archived"]["images"], 1);
    assert_eq!(j["candidates"]["images"], 0);

    // A retry replays; nothing more to do anyway.
    let (_, _, again) = send(
        &h.app,
        post_local("/api/archive/run", json!({"op_id": "op-arch-0001"})),
    )
    .await;
    assert_eq!(again["images"], 1);

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/archive/restore",
            json!({"op_id": "op-arch-0002", "character_id": character}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["images"], 1);
    assert!(blobs.path(&old_hash).exists());
    assert!(!blobs.archive_path(&old_hash).exists());
    let (_, _, j) = send(&h.app, get("/api/archive", None)).await;
    assert_eq!(j["archived"]["images"], 0);
}
