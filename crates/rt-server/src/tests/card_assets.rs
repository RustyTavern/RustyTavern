// SPDX-License-Identifier: AGPL-3.0-or-later

//! The files of a CHARX card (#807): all of them are kept with the card
//! version they came with, whatever happens to the character later.

use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rt_store::{card_assets, library};
use serde_json::{Value, json};

use super::updates::{Remote, stand_in};
use super::*;

type Files = Vec<(String, Vec<u8>)>;

pub(super) fn picture(shade: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 20, 30, 255]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// An icon, two emotions, a background and a file that is no picture.
pub(super) fn files(happy: &[u8]) -> Files {
    let mut out: Files = vec![
        ("assets/background/image/inn.png".into(), picture(4)),
        ("assets/emotion/image/happy.png".into(), happy.to_vec()),
        ("assets/emotion/image/sad.png".into(), picture(3)),
        ("assets/icon/image/main.png".into(), picture(1)),
        ("module.risum".into(), b"\x00not a picture\xff".to_vec()),
    ];
    out.sort();
    out
}

pub(super) fn charx(description: &str, files: &Files) -> Vec<u8> {
    let card = json!({
        "spec": "chara_card_v3", "spec_version": "3.0",
        "data": {"name": "Aria", "creator": "someone", "description": description,
                 "first_mes": "Hello.",
                 "assets": [
            {"type": "icon", "name": "main", "ext": "png",
             "uri": "embeded://assets/icon/image/main.png"},
            {"type": "emotion", "name": "happy", "ext": "png",
             "uri": "embeded://assets/emotion/image/happy.png"}]}});
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("card.json", opts).unwrap();
    zip.write_all(card.to_string().as_bytes()).unwrap();
    for (path, bytes) in files {
        zip.start_file(path.as_str(), opts).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn json_card(description: &str) -> Vec<u8> {
    json!({"spec": "chara_card_v2", "spec_version": "2.0",
           "data": {"name": "Aria", "creator": "someone", "description": description}})
    .to_string()
    .into_bytes()
}

pub(super) async fn import(h: &Harness, op: &str, file: Vec<u8>) -> i64 {
    let req = Request::post(format!("/api/characters/import?op_id={op}"))
        .header(CSRF_HEADER, "1")
        .body(Body::from(file))
        .unwrap();
    let (s, _, j) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["id"].as_i64().unwrap()
}

/// The files of a version, read back from the image store.
async fn read_version(store: &Store, version: i64) -> Files {
    let found = store
        .read(move |c| card_assets::of_version(c, version))
        .await
        .unwrap();
    found
        .into_iter()
        .map(|a| {
            let bytes = store.blobs().get_verified(&a.hash.parse().unwrap());
            (a.path, bytes.unwrap().expect("the file is stored"))
        })
        .collect()
}

pub(super) async fn read_current(store: &Store, character: i64) -> Files {
    let version = store
        .read(move |c| Ok(library::current_version(c, character)?.unwrap().id))
        .await
        .unwrap();
    read_version(store, version).await
}

async fn character(h: &Harness, id: i64) -> Value {
    let (s, _, j) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn drop_file(h: &Harness, name: &str, bytes: Vec<u8>) {
    let me = local_user_id(&h.store).await;
    let handle = h
        .store
        .read(move |c| Ok(rt_store::users::by_id(c, me)?.unwrap().handle))
        .await
        .unwrap();
    let dir: PathBuf = crate::drop::folder(h.store.data_dir(), &handle).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
    assert_eq!(crate::drop::scan_once(&h.state, Duration::ZERO).await, 1);
    crate::inbox::drain(&h.state).await;
}

async fn waiting(h: &Harness, id: i64) -> Value {
    let (_, _, j) = send(
        &h.app,
        get(&format!("/api/characters/{id}/remote-update"), None),
    )
    .await;
    j["update"].clone()
}

async fn accept(h: &Harness, op: &str, id: i64, keep: Value) {
    let update = waiting(h, id).await;
    assert!(!update.is_null(), "no update waits");
    let rev = character(h, id).await["rev"].clone();
    ok(
        h,
        &format!("/api/characters/{id}/remote-update/accept"),
        json!({"op_id": op, "base_rev": rev, "update_id": update["id"], "keep": keep}),
    )
    .await;
}

fn stored_files(h: &Harness) -> usize {
    fn count(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |d| {
            d.map(|e| e.unwrap().path())
                .map(|p| if p.is_dir() { count(&p) } else { 1 })
                .sum()
        })
    }
    count(&h.store.data_dir().join("blobs"))
}

/// As an older RustyTavern left it, which dropped the files.
async fn forget_files(h: &Harness, id: i64) {
    h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE card_versions SET asset_list_id = NULL WHERE character_id = ?1",
                [id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn every_file_of_a_charx_can_be_read_back() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let id = import(&h, "import-charx-1", charx("A bard.", &files)).await;
    assert_eq!(read_current(&h.store, id).await, files);
}

#[tokio::test]
async fn importing_the_same_charx_again_stores_its_files_once() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let file = charx("A bard.", &files);
    let first = import(&h, "import-charx-1", file.clone()).await;
    let stored = stored_files(&h);
    let retried = import(&h, "import-charx-1", file.clone()).await;
    assert_eq!(retried, first, "a retry is the same character");
    let second = import(&h, "import-charx-2", file).await;
    assert_ne!(second, first);
    assert_eq!(stored_files(&h), stored);
    for id in [first, second] {
        assert_eq!(read_current(&h.store, id).await, files);
    }
}

#[tokio::test]
async fn edits_new_pictures_and_restored_versions_keep_the_files() {
    let h = harness(AuthMode::Local).await;
    let (old, new) = (files(&picture(2)), files(&picture(9)));
    let id = import(&h, "import-charx-1", charx("A bard.", &old)).await;
    let first = character(&h, id).await;

    let body =
        json!({"op_id": "edit-card-1", "base_rev": first["rev"], "fields": {"scenario": "An inn"}});
    ok(&h, &format!("/api/characters/{id}/update"), body).await;
    assert_eq!(read_current(&h.store, id).await, old, "after an edit");

    let rev = character(&h, id).await["rev"].clone();
    let req = Request::post(format!(
        "/api/characters/{id}/image?op_id=new-image-1&base_rev={rev}"
    ))
    .header(CSRF_HEADER, "1")
    .body(Body::from(picture(77)))
    .unwrap();
    assert_eq!(send(&h.app, req).await.0, StatusCode::OK);
    assert_eq!(read_current(&h.store, id).await, old, "after a new picture");

    drop_file(&h, "aria.charx", charx("A retired bard.", &new)).await;
    accept(&h, "accept-new-1", id, json!([])).await;
    assert_eq!(read_current(&h.store, id).await, new, "after an update");

    let now = character(&h, id).await;
    let body = json!({"op_id": "restore-old-1", "base_rev": now["rev"],
                      "version_id": first["version_id"]});
    ok(&h, &format!("/api/characters/{id}/restore"), body).await;
    assert_eq!(read_current(&h.store, id).await, old, "after going back");
    let updated = now["version_id"].as_i64().unwrap();
    assert_eq!(read_version(&h.store, updated).await, new);
}

#[tokio::test]
async fn dropping_the_charx_again_brings_files_lost_before() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let file = charx("A bard.", &files);
    let id = import(&h, "import-charx-1", file.clone()).await;
    forget_files(&h, id).await;

    drop_file(&h, "aria.charx", file.clone()).await;
    accept(&h, "accept-files-1", id, json!([])).await;
    assert_eq!(read_current(&h.store, id).await, files);

    // Now there is nothing new in it.
    drop_file(&h, "aria.charx", file).await;
    assert!(waiting(&h, id).await.is_null());
}

#[tokio::test]
async fn an_update_without_files_keeps_the_ones_there_are() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let id = import(&h, "import-charx-1", charx("A bard.", &files)).await;
    drop_file(&h, "aria.json", json_card("A retired bard.")).await;
    accept(&h, "accept-json-1", id, json!([])).await;
    assert_eq!(
        character(&h, id).await["fields"]["description"],
        "A retired bard."
    );
    assert_eq!(read_current(&h.store, id).await, files);
}

/// The card's `assets` field names files by path, so the two go together.
#[tokio::test]
async fn keeping_your_list_of_files_keeps_the_files() {
    let h = harness(AuthMode::Local).await;
    let (old, new) = (files(&picture(2)), files(&picture(9)));
    let id = import(&h, "import-charx-1", charx("A bard.", &old)).await;
    drop_file(&h, "aria.charx", charx("A retired bard.", &new)).await;
    accept(&h, "accept-keep-1", id, json!(["assets"])).await;
    assert_eq!(read_current(&h.store, id).await, old);
}

#[tokio::test]
async fn a_source_that_only_changed_a_file_offers_an_update() {
    let (old, new) = (files(&picture(2)), files(&picture(9)));
    let remote: Remote = Arc::new(Mutex::new(Some(("\"e1\"".into(), charx("A bard.", &old)))));
    let sites = stand_in(remote.clone()).await;
    let h = harness_with(AuthMode::Local, move |s| {
        s.sites = Arc::new(sites);
        s.fetcher = Arc::new(rt_library::Fetcher::with_pacer(
            rt_library::pace::Pacer::with_policy(rt_library::pace::Policy {
                min_gap: Duration::ZERO,
                max_gap: Duration::ZERO,
                slow_gap: Duration::ZERO,
                slow_for: Duration::ZERO,
            }),
        ));
    })
    .await;
    let body = json!({"op_id": "op-link-0001", "url": "https://chub.ai/characters/ann/cat"});
    let id = ok(&h, "/api/characters/import-url", body).await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(read_current(&h.store, id).await, old);

    *remote.lock().unwrap() = Some(("\"e2\"".into(), charx("A bard.", &new)));
    let check = ok(&h, &format!("/api/characters/{id}/check"), json!({})).await;
    assert_eq!(check["status"], "update");
    accept(&h, "accept-remote-1", id, json!([])).await;
    assert_eq!(read_current(&h.store, id).await, new);
}

#[tokio::test]
async fn cleanup_tells_cards_with_other_files_apart() {
    let h = harness(AuthMode::Local).await;
    let long = "A bard who walks from inn to inn and sings of the sea.";
    let file = charx(long, &files(&picture(2)));
    let a = import(&h, "import-charx-1", file.clone()).await;
    let b = import(&h, "import-charx-2", file.clone()).await;
    let c = import(&h, "import-charx-3", file).await;
    forget_files(&h, a).await;
    let (_, _, j) = send(&h.app, get("/api/cleanup", None)).await;
    let reason = |id: i64| {
        let found = j["characters"].as_array().unwrap().iter();
        found
            .filter(|f| f["character_id"] == id)
            .map(|f| f["reason"].as_str().unwrap().to_string())
            .next()
    };
    assert_eq!(reason(c).as_deref(), Some("duplicate"), "{j}");
    assert_eq!(reason(a), None, "the oldest of the name stays: {j}");
    assert_eq!(reason(b).as_deref(), Some("same_name"), "{j}");
}

#[tokio::test]
async fn deleting_one_character_for_good_keeps_the_files_of_another() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let file = charx("A bard.", &files);
    let gone = import(&h, "import-charx-1", file.clone()).await;
    let stays = import(&h, "import-charx-2", file).await;
    let me = local_user_id(&h.store).await;
    let rev = character(&h, gone).await["rev"].as_i64().unwrap();
    let purge = |id: i64, rev: i64| {
        h.store.write(Durability::Full, move |tx| {
            use rt_store::trash::{self, Kind};
            trash::delete(tx, me, Kind::Character, id, rev)?;
            trash::purge(tx, me, Kind::Character, id)
        })
    };
    assert!(purge(gone, rev).await.unwrap());
    assert_eq!(read_current(&h.store, stays).await, files);

    let rev = character(&h, stays).await["rev"].as_i64().unwrap();
    assert!(purge(stays, rev).await.unwrap());
    let left: i64 = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT (SELECT count(*) FROM card_assets)
                      + (SELECT count(*) FROM card_asset_lists)",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(left, 0, "no list stays that no card uses");
}

/// An old avatar can be the same picture as a file still in use.
#[tokio::test]
async fn the_image_archive_leaves_files_in_use_alone() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let id = import(&h, "import-charx-1", charx("A bard.", &files)).await;
    let rev = character(&h, id).await["rev"].clone();
    let req = Request::post(format!(
        "/api/characters/{id}/image?op_id=new-image-1&base_rev={rev}"
    ))
    .header(CSRF_HEADER, "1")
    .body(Body::from(picture(77)))
    .unwrap();
    assert_eq!(send(&h.app, req).await.0, StatusCode::OK);
    let j = ok(&h, "/api/archive/run", json!({"op_id": "archive-run-1"})).await;
    assert_eq!(j["images"], 0, "{j}");
    assert_eq!(read_current(&h.store, id).await, files);
}

#[tokio::test]
async fn a_snapshot_names_every_file() {
    let h = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let id = import(&h, "import-charx-1", charx("A bard.", &files)).await;
    let snapshot = h.store.snapshot("test").await.unwrap();
    let conn = rt_store::rusqlite::Connection::open(&snapshot).unwrap();
    let version = library::current_version(&conn, id).unwrap().unwrap().id;
    let found = card_assets::of_version(&conn, version).unwrap();
    let read: Files = found
        .into_iter()
        .map(|a| {
            let bytes = h.store.blobs().get_verified(&a.hash.parse().unwrap());
            (a.path, bytes.unwrap().unwrap())
        })
        .collect();
    assert_eq!(read, files);
}
