// SPDX-License-Identifier: AGPL-3.0-or-later

//! The PNG folder mirror (LIB-14): off by default, follows edits, renames
//! and the trash, catches up after a crash, and never touches a file it
//! did not write.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rt_core::card;
use rt_store::blobs::BlobHash;
use rt_store::{card_folder, trash};
use serde_json::{Value, json};

use super::*;
use crate::card_folder::{Pass, stem, write_once};

async fn start(h: &Harness, op: &str, folder: &str) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/card-folder/start",
            json!({"op_id": op, "folder": folder}),
        ),
    )
    .await;
    (s, j)
}

async fn status(h: &Harness) -> Value {
    send(&h.app, get("/api/card-folder/status", None)).await.2
}

async fn make(h: &Harness, op: &str, name: &str) -> i64 {
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters",
            json!({"op_id": op, "fields": {"name": name, "description": "First text."}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["id"].as_i64().unwrap()
}

async fn edit(h: &Harness, op: &str, id: i64, fields: Value) {
    let (_, _, c) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/update"),
            json!({"op_id": op, "base_rev": c["rev"], "fields": fields}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn trash_it(h: &Harness, id: i64) {
    let me = local_user_id(&h.store).await;
    h.store
        .write(Durability::Full, move |tx| {
            let rev = tx.query_row("SELECT rev FROM characters WHERE id = ?1", [id], |r| {
                r.get(0)
            })?;
            trash::delete(tx, me, trash::Kind::Character, id, rev)
        })
        .await
        .unwrap();
}

async fn sql(h: &Harness, sql: &'static str) {
    h.store
        .write(Durability::Full, move |tx| Ok(tx.execute_batch(sql)?))
        .await
        .unwrap();
}

async fn log_len(h: &Harness) -> i64 {
    h.store
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM outbox WHERE kind = 'card_folder'",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap()
}

/// A second account, not an admin. It never signs in, so it has no password.
async fn guest(h: &Harness) -> users::User {
    h.store
        .write(Durability::Full, |tx| {
            users::create(tx, "guest", None, users::Role::User)
        })
        .await
        .unwrap()
        .unwrap()
}

fn names(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn field(path: &Path, key: &str) -> String {
    let c = card::import(&std::fs::read(path).unwrap()).unwrap();
    c.card.fields()[key].as_str().unwrap().to_string()
}

fn wrote(n: usize) -> Pass {
    Pass {
        written: n,
        ..Pass::default()
    }
}

/// A harness with the mirror on in an empty folder.
async fn mirrored() -> (Harness, PathBuf) {
    let h = harness(AuthMode::Local).await;
    let dir = h.store.data_dir().join("cards");
    let (s, j) = start(&h, "op-cf-start", &dir.to_string_lossy()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(write_once(&h.state).await, wrote(0));
    (h, dir)
}

#[tokio::test]
async fn a_card_is_written_rewritten_renamed_and_removed() {
    let h = harness(AuthMode::Local).await;
    let id = make(&h, "op-cf-make1", "Aria").await;

    // Off by default: nothing logged or written, and the space is known.
    let st = status(&h).await;
    assert_eq!(st["enabled"], false);
    assert_eq!(st["folder"], json!(null));
    assert_eq!(st["total"], 1);
    assert_eq!(log_len(&h).await, 0);
    assert_eq!(write_once(&h.state).await, wrote(0));
    let dir = PathBuf::from(st["default_folder"].as_str().unwrap());
    assert!(!dir.exists());
    let (_, _, space) = send(&h.app, get("/api/card-folder/space", None)).await;

    let (s, st) = start(&h, "op-cf-on001", "").await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(st["folder"], st["default_folder"]);
    assert_eq!(st["written"], 0);
    assert_eq!(write_once(&h.state).await, wrote(1));
    let file = dir.join("Aria.png");
    assert_eq!(field(&file, "description"), "First text.");
    let size = std::fs::metadata(&file).unwrap().len() as i64;
    let guess = space["bytes"].as_i64().unwrap();
    assert!((size - guess).abs() < 100, "{guess} shown, {size} used");
    assert_eq!(status(&h).await["written"], 1);
    assert_eq!(log_len(&h).await, 0, "acknowledged");
    assert_eq!(write_once(&h.state).await, wrote(0));

    edit(&h, "op-cf-edit1", id, json!({"description": "Second."})).await;
    assert!(log_len(&h).await > 0);
    assert_eq!(status(&h).await["written"], 0);
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(field(&file, "description"), "Second.");
    assert_eq!(names(&dir), set(&["Aria.png"]));

    edit(&h, "op-cf-edit2", id, json!({"name": "Bela"})).await;
    write_once(&h.state).await;
    assert_eq!(names(&dir), set(&["Bela.png"]));
    // Only the case changes.
    edit(&h, "op-cf-edit3", id, json!({"name": "BELA"})).await;
    write_once(&h.state).await;
    assert_eq!(names(&dir), set(&["BELA.png"]));

    trash_it(&h, id).await;
    assert_eq!(write_once(&h.state).await.removed, 1);
    assert_eq!(names(&dir), set(&[]));
    assert_eq!(log_len(&h).await, 0);
}

#[tokio::test]
async fn files_from_elsewhere_are_never_overwritten_or_removed() {
    let (h, dir) = mirrored().await;
    std::fs::write(dir.join("Aria.png"), "not ours").unwrap();
    std::fs::create_dir(dir.join("Aria (2).png")).unwrap();
    let id = make(&h, "op-cf-make1", "Aria").await;
    write_once(&h.state).await;
    let ours = dir.join("Aria (3).png");
    assert_eq!(field(&ours, "name"), "Aria");
    // It keeps that name while the character keeps its own.
    edit(&h, "op-cf-edit1", id, json!({"description": "Second."})).await;
    write_once(&h.state).await;
    assert_eq!(field(&ours, "description"), "Second.");

    // Someone replaces the card: their file stays, through an edit and
    // the trash.
    std::fs::write(&ours, "edited by hand").unwrap();
    edit(&h, "op-cf-edit2", id, json!({"description": "Third."})).await;
    write_once(&h.state).await;
    assert_eq!(field(&dir.join("Aria (4).png"), "description"), "Third.");
    std::fs::write(dir.join("Aria (4).png"), "edited again").unwrap();
    trash_it(&h, id).await;
    assert_eq!(write_once(&h.state).await, wrote(0));
    assert_eq!(
        names(&dir),
        set(&["Aria.png", "Aria (2).png", "Aria (3).png", "Aria (4).png"])
    );
    assert_eq!(std::fs::read(dir.join("Aria.png")).unwrap(), b"not ours");
    assert_eq!(std::fs::read(&ours).unwrap(), b"edited by hand");
}

/// Two characters may share a name, and names that differ only by case
/// would be one file on some disks.
#[tokio::test]
async fn characters_with_the_same_name_get_their_own_files() {
    let (h, dir) = mirrored().await;
    let first = make(&h, "op-cf-make1", "Aria").await;
    make(&h, "op-cf-make2", "Aria").await;
    make(&h, "op-cf-make3", "ARIA").await;
    assert_eq!(write_once(&h.state).await, wrote(3));
    let all = set(&["Aria.png", "Aria (2).png", "ARIA (3).png"]);
    assert_eq!(names(&dir), all);
    trash_it(&h, first).await;
    write_once(&h.state).await;
    assert_eq!(names(&dir), set(&["Aria (2).png", "ARIA (3).png"]));
}

/// A stop at each step of a write: the next pass finishes it, with no half
/// file, no leftover temp file and no second copy.
#[tokio::test]
async fn a_crash_mid_write_is_finished_on_the_next_pass() {
    let (h, dir) = mirrored().await;
    let id = make(&h, "op-cf-make1", "Aria").await;
    write_once(&h.state).await;
    let file = dir.join("Aria.png");
    let first = std::fs::read(&file).unwrap();

    // A first write stopped with the name reserved and half a temp file.
    let next = BlobHash::of(&first).to_hex();
    let temp = dir.join(format!(".rustytavern-{next}.tmp"));
    sql(
        &h,
        "UPDATE card_files SET next_hash = hash, hash = NULL, version_id = NULL;
         INSERT INTO outbox (kind, target, payload, created_at) VALUES ('card_folder', '1', x'', 0)",
    )
    .await;
    std::fs::write(&file, "").unwrap();
    std::fs::write(&temp, &first[..first.len() / 2]).unwrap();
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(names(&dir), set(&["Aria.png"]));
    assert_eq!(std::fs::read(&file).unwrap(), first);

    // A rewrite stopped before the rename, then the card changed again:
    // the temp file belongs to contents that are no longer wanted.
    edit(&h, "op-cf-edit1", id, json!({"description": "Second."})).await;
    let stale = "0".repeat(64);
    let temp = dir.join(format!(".rustytavern-{stale}.tmp"));
    std::fs::write(&temp, "half").unwrap();
    h.store
        .write(Durability::Full, move |tx| {
            Ok(tx.execute("UPDATE card_files SET next_hash = ?1", [stale])?)
        })
        .await
        .unwrap();
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(names(&dir), set(&["Aria.png"]));
    assert_eq!(field(&file, "description"), "Second.");

    // Stopped after the rename, before it was recorded.
    let old = BlobHash::of(&first).to_hex();
    h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE card_files SET next_hash = hash, hash = ?1, version_id = NULL",
                [old],
            )?;
            rt_store::outbox::push(tx, card_folder::KIND, "1", b"")
        })
        .await
        .unwrap();
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(names(&dir), set(&["Aria.png"]));
    assert_eq!(status(&h).await["written"], 1);

    // A rename stopped before the old name was removed.
    edit(&h, "op-cf-edit2", id, json!({"name": "Bela"})).await;
    let before = std::fs::read(&file).unwrap();
    write_once(&h.state).await;
    std::fs::write(&file, &before).unwrap();
    let hash = BlobHash::of(&before).to_hex();
    let path = file.to_string_lossy().into_owned();
    let me = local_user_id(&h.store).await;
    h.store
        .write(Durability::Full, move |tx| {
            card_folder::claim(tx, me, id, &path, "Aria", None, &hash)?;
            card_folder::finish(tx, &path, 1, &hash)?;
            rt_store::outbox::push(tx, card_folder::KIND, "1", b"")
        })
        .await
        .unwrap();
    assert_eq!(write_once(&h.state).await.removed, 1);
    assert_eq!(names(&dir), set(&["Bela.png"]));
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = !out[4..].iter().fold(!0u32, |mut c, b| {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
        c
    });
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

#[tokio::test]
async fn an_animated_card_keeps_every_frame() {
    let (h, dir) = mirrored().await;
    let mut art = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0][..]),
        (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
        (b"fcTL", &[1; 26]),
        (b"IDAT", b"first frame"),
        (b"fcTL", &[2; 26]),
        (b"fdAT", b"second frame"),
        (b"IEND", b""),
    ] {
        art.extend(chunk(kind, data));
    }
    let id = make(&h, "op-cf-make1", "Aria").await;
    let me = local_user_id(&h.store).await;
    let put = h.store.blobs().put(&art).unwrap();
    h.store
        .write(Durability::Full, move |tx| {
            rt_store::blobs::record(tx, &put)?;
            let rev = tx.query_row("SELECT rev FROM characters WHERE id = ?1", [id], |r| {
                r.get(0)
            })?;
            rt_store::library::set_image(tx, me, id, rev, &put.hash.to_hex(), true)
        })
        .await
        .unwrap();
    assert_eq!(write_once(&h.state).await, wrote(1));
    let file = dir.join("Aria.png");
    let split = rt_core::png::split(&std::fs::read(&file).unwrap()).unwrap();
    assert!(split.animated);
    assert_eq!(split.image, art, "every frame, byte for byte");

    // An image that cannot be read keeps the file it had, says so, and
    // does not hold up the other cards.
    std::fs::remove_file(h.store.blobs().path(&put.hash)).unwrap();
    edit(&h, "op-cf-edit1", id, json!({"description": "Second."})).await;
    make(&h, "op-cf-make2", "Bela").await;
    let pass = write_once(&h.state).await;
    assert_eq!((pass.written, pass.failed), (1, true));
    assert_eq!(field(&file, "description"), "First text.");
    assert_eq!(status(&h).await["problem"], "some_cards");
    assert!(log_len(&h).await > 0, "still waiting");
    h.store.blobs().put(&art).unwrap();
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(field(&file, "description"), "Second.");
    assert_eq!(status(&h).await["problem"], json!(null));
}

#[tokio::test]
async fn the_drop_folder_is_refused() {
    let h = harness(AuthMode::Local).await;
    guest(&h).await;
    let data = h.store.data_dir().to_path_buf();
    let drop = crate::drop::folder(&data, LOCAL_USER).unwrap();
    std::fs::create_dir_all(&drop).unwrap();
    // Only the link test below adds to it.
    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut bad = vec![
        drop.clone(),
        drop.join("imported").join("deeper"),
        // Another account's, which does not exist yet.
        data.join("guest").join("drop"),
        data.join("GUEST").join("Drop"),
        data.join("x").join("..").join("cards"),
        PathBuf::from("cards"),
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&drop, data.join("link")).unwrap();
        bad.push(data.join("link").join("cards"));
    }
    for (i, folder) in bad.iter().enumerate() {
        let (s, j) = start(&h, &format!("op-cf-bad{i}"), &folder.to_string_lossy()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}: {j}", folder.display());
    }
    assert!(!drop.join("imported").exists(), "nothing was created");
    assert_eq!(status(&h).await["enabled"], false);

    // The plain settings endpoint cannot turn it on or move it.
    for (op, key, value) in [
        ("op-cf-set1", "library.folder", json!(true)),
        ("op-cf-set2", "library.folder_path", json!("/somewhere")),
    ] {
        let (s, _, j) = send(
            &h.app,
            post_local(
                "/api/settings",
                json!({"op_id": op, "changes": [{"scope": "user", "key": key, "value": value, "base_rev": 0}]}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    }

    // A folder that later turns into a way in is refused by the writer.
    #[cfg(unix)]
    {
        let dir = data.join("cards");
        let (s, _) = start(&h, "op-cf-good", &dir.to_string_lossy()).await;
        assert_eq!(s, StatusCode::OK);
        std::fs::remove_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&drop, &dir).unwrap();
        make(&h, "op-cf-make1", "Aria").await;
        assert!(write_once(&h.state).await.failed);
        assert_eq!(names(&drop), set(&[]));
        assert_eq!(status(&h).await["problem"], "in_drop_folder");
    }
}

/// A drive that is not there must not be replaced by a new folder on the
/// disk under it. Start again makes the folder and fills it.
#[tokio::test]
async fn a_missing_folder_waits_and_start_again_fills_it() {
    let (h, dir) = mirrored().await;
    make(&h, "op-cf-make1", "Aria").await;
    write_once(&h.state).await;
    std::fs::remove_dir_all(&dir).unwrap();
    make(&h, "op-cf-make2", "Bela").await;
    assert!(write_once(&h.state).await.failed);
    assert!(!dir.exists());
    assert_eq!(status(&h).await["problem"], "folder_missing");
    // Spelled with a trailing separator, it is the same folder.
    let (s, st) = start(&h, "op-cf-again", &crate::jsonl::prefix(&dir)).await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(st["problem"], json!(null));
    assert_eq!(write_once(&h.state).await, wrote(2));
    assert_eq!(names(&dir), set(&["Aria.png", "Bela.png"]));

    // Start pressed between a file's record and the file itself: the
    // record stays, so the file is still known as ours afterwards.
    let aria = dir.join("Aria.png");
    let bytes = std::fs::read(&aria).unwrap();
    std::fs::remove_file(&aria).unwrap();
    start(&h, "op-cf-during", &dir.to_string_lossy()).await;
    std::fs::write(&aria, bytes).unwrap();
    write_once(&h.state).await;
    assert_eq!(names(&dir), set(&["Aria.png", "Bela.png"]));
}

#[tokio::test]
async fn off_and_on_and_a_new_folder_catch_up() {
    let (h, dir) = mirrored().await;
    let gone = make(&h, "op-cf-make1", "Aria").await;
    let kept = make(&h, "op-cf-make2", "Bela").await;
    write_once(&h.state).await;

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-cf-off1", "changes": [{"scope": "user", "key": "library.folder", "value": null, "base_rev": 1}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    write_once(&h.state).await;
    assert_eq!(log_len(&h).await, 0);
    edit(&h, "op-cf-edit1", kept, json!({"description": "Second."})).await;
    trash_it(&h, gone).await;
    // Purged while off, and its id may be used again.
    let me = local_user_id(&h.store).await;
    h.store
        .write(Durability::Full, move |tx| {
            trash::purge(tx, me, trash::Kind::Character, gone)
        })
        .await
        .unwrap();
    assert_eq!(log_len(&h).await, 0);
    assert_eq!(write_once(&h.state).await, wrote(0));
    assert_eq!(names(&dir), set(&["Aria.png", "Bela.png"]));

    start(&h, "op-cf-on002", &dir.to_string_lossy()).await;
    let pass = write_once(&h.state).await;
    assert_eq!((pass.written, pass.removed), (1, 1));
    assert_eq!(names(&dir), set(&["Bela.png"]));
    assert_eq!(field(&dir.join("Bela.png"), "description"), "Second.");

    // A new folder is filled; the old one is left as it is, and still
    // known when going back.
    let second = h.store.data_dir().join("second");
    let (_, st) = start(&h, "op-cf-move", &second.to_string_lossy()).await;
    assert_eq!(st["written"], 0);
    assert_eq!(write_once(&h.state).await, wrote(1));
    assert_eq!(names(&second), set(&["Bela.png"]));
    edit(&h, "op-cf-edit2", kept, json!({"description": "Third."})).await;
    write_once(&h.state).await;
    assert_eq!(field(&dir.join("Bela.png"), "description"), "Second.");
    start(&h, "op-cf-back", &dir.to_string_lossy()).await;
    write_once(&h.state).await;
    assert_eq!(names(&dir), set(&["Bela.png"]));
    assert_eq!(field(&dir.join("Bela.png"), "description"), "Third.");

    // The folder itself was moved, files and all: they are still ours.
    let moved = h.store.data_dir().join("moved");
    std::fs::rename(&dir, &moved).unwrap();
    start(&h, "op-cf-moved", &moved.to_string_lossy()).await;
    write_once(&h.state).await;
    assert_eq!(names(&moved), set(&["Bela.png"]));
}

#[tokio::test]
async fn only_an_admin_chooses_the_folder() {
    let h = harness(AuthMode::Local).await;
    let guest = guest(&h).await;
    let go = |op: &str, folder: String| {
        crate::card_folder::start(
            axum::extract::State(h.state.clone()),
            axum::Extension(crate::auth::CurrentUser(guest.clone())),
            axum::http::HeaderMap::new(),
            axum::Json(crate::card_folder::StartBody {
                op_id: op.into(),
                folder,
            }),
        )
    };
    let elsewhere = h.store.data_dir().join("elsewhere");
    let refused = go("op-cf-gst1", elsewhere.to_string_lossy().into_owned())
        .await
        .unwrap_err();
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.details.unwrap()["variant"], "card_folder");
    assert!(!elsewhere.exists());
    let st = go("op-cf-gst2", String::new()).await.unwrap().0;
    let own = h.store.data_dir().join("guest").join("characters");
    assert_eq!(st["folder"], json!(own.to_string_lossy()));
    // Nobody else's cards are in it.
    make(&h, "op-cf-make1", "Aria").await;
    write_once(&h.state).await;
    assert_eq!(names(&own), set(&[]));
}

#[test]
fn file_names_work_on_every_platform() {
    assert_eq!(stem("a/b\\c:d*?"), "a_b_c_d__");
    assert_eq!(stem(" .. "), "character");
    assert_eq!(stem("Dr. Who."), "Dr. Who");
    assert_eq!(stem(".hidden"), "_.hidden");
    assert_eq!(stem("con"), "_con");
    assert_eq!(stem("LPT1.old"), "_LPT1.old");
    assert_eq!(stem("Conan"), "Conan");
    let long = stem(&"語".repeat(200));
    assert!(long.len() <= 200 && long.chars().all(|c| c == '語'));
}
