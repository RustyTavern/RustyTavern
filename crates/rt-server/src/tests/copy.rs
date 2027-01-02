// SPDX-License-Identifier: AGPL-3.0-or-later

//! Copying between two servers (OPS-14), as a file and straight over HTTP.

use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use rt_store::rusqlite::params;
use serde_json::{Value, json};

use super::sources::card_png;
use super::*;

const KEY: &str = "sk-very-secret-key";

/// A server with one character, two chats and a connection with a key.
struct Sender {
    h: Harness,
    origin: String,
    character: i64,
    chat: i64,
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (status, v) = post(h, path, body).await;
    assert_eq!(status, StatusCode::OK, "{path}: {v}");
    v
}

async fn sender() -> Sender {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let req = Request::post("/api/characters/import?op_id=import-card-1")
        .header(CSRF_HEADER, "1")
        .body(Body::from(card_png("Mira")))
        .unwrap();
    let (status, _, card) = send(&h.app, req).await;
    assert_eq!(status, StatusCode::OK, "{card}");
    let character = card["id"].as_i64().unwrap();
    let mut chats = Vec::new();
    for n in 0..2 {
        let v = ok(
            &h,
            "/api/chats",
            json!({"op_id": format!("new-chat-{n}"), "character_id": character}),
        )
        .await;
        chats.push(v["chat_id"].as_i64().unwrap());
    }
    h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "INSERT INTO api_servers (user_id, kind, base_url, facts, created_at, updated_at)
                 VALUES (?1, 'openai', 'http://10.0.0.1', '{}', 1, 1)",
                params![me],
            )?;
            let server = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO connections (user_id, server_id, name, caps, probed_at, created_at,
                    updated_at)
                 VALUES (?1, ?2, 'Mine', '{}', 1, 1, 1)",
                params![me, server],
            )?;
            tx.execute(
                "INSERT INTO api_server_keys (server_id, key, updated_at) VALUES (?1, ?2, 1)",
                params![server, KEY],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let origin = serve(h.app.clone()).await;
    Sender {
        h,
        origin,
        character,
        chat: chats[0],
    }
}

impl Sender {
    async fn say(&self, text: &str) {
        ok(
            &self.h,
            &format!("/api/chats/{}/messages", self.chat),
            json!({"op_id": format!("say-something-{text}"), "text": text}),
        )
        .await;
    }

    /// A new memory book of the first chat.
    async fn book(&self) -> i64 {
        let body = json!({"op_id": "new-memory-book", "name": "Scenes",
            "scope": format!("chat:{}", self.chat)});
        let v = ok(&self.h, "/api/memory/books", body).await;
        v["id"].as_i64().unwrap()
    }

    async fn remember(&self, book: i64, title: &str) {
        ok(
            &self.h,
            &format!("/api/memory/books/{book}/memories"),
            json!({"op_id": format!("remember-{title}"), "title": title,
                "content": "They talked."}),
        )
        .await;
    }

    async fn offer(&self) -> Value {
        ok(
            &self.h,
            "/api/copy/offers",
            json!({"characters": [self.character], "character_chats": true}),
        )
        .await
    }

    async fn link(&self) -> String {
        let code = self.offer().await["code"].as_str().unwrap().to_string();
        format!("{}/#/copy/{code}", self.origin)
    }

    async fn file(&self) -> Vec<u8> {
        let id = self.offer().await["id"].as_str().unwrap().to_string();
        let res = self
            .h
            .app
            .clone()
            .oneshot(get(&format!("/api/copy/offers/{id}/file"), None))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        res.into_body().collect().await.unwrap().to_bytes().to_vec()
    }
}

/// Waits until the copy coming in has ended.
async fn ended(h: &Harness) -> Value {
    for _ in 0..500 {
        let (_, _, v) = send(&h.app, get("/api/copy/status", None)).await;
        if matches!(v["phase"].as_str(), Some("done" | "failed" | "stopped")) {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the copy did not end");
}

async fn import(h: &Harness, op: &str, file: Vec<u8>) -> (StatusCode, Value) {
    let req = Request::post(format!("/api/copy/import?op_id={op}"))
        .header(CSRF_HEADER, "1")
        .body(Body::from(file))
        .unwrap();
    let (s, _, j) = send(&h.app, req).await;
    (s, j)
}

async fn approve(h: &Harness, origin: &str) {
    ok(
        h,
        "/api/endpoints/approve",
        json!({"op_id": "approve-the-server", "url": origin}),
    )
    .await;
}

async fn count(h: &Harness, table: &'static str) -> i64 {
    h.store
        .read(move |c| Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?))
        .await
        .unwrap()
}

fn copy_snapshots(h: &Harness) -> usize {
    h.store
        .snapshots()
        .unwrap()
        .iter()
        .filter(|s| s.path.to_string_lossy().contains("before-copy"))
        .count()
}

fn incoming(h: &Harness) -> usize {
    std::fs::read_dir(h.store.data_dir().join("incoming")).map_or(0, |d| d.count())
}

#[tokio::test]
async fn straight_from_one_server_to_another() {
    let a = sender().await;
    a.say("Hello").await;
    let b = harness(AuthMode::Local).await;
    let link = a.link().await;

    // The address needs the same approval as a connection.
    for path in ["/api/copy/check", "/api/copy/receive"] {
        let (status, v) = post(
            &b,
            path,
            json!({"op_id": "receive-copy-1", "link": link.clone()}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(v["error"], "endpoint_not_approved");
        assert_eq!(v["details"]["origin"], a.origin);
    }
    approve(&b, &a.origin).await;

    let v = ok(&b, "/api/copy/check", json!({"link": link.clone()})).await;
    assert_eq!(v["size"]["characters"], 1);
    assert_eq!(v["size"]["chats"], 2);
    assert_eq!(count(&b, "chats").await, 0, "checking copies nothing");

    let body = json!({"op_id": "receive-copy-1", "link": link.clone()});
    ok(&b, "/api/copy/receive", body.clone()).await;
    let v = ended(&b).await;
    assert_eq!(v["phase"], "done", "{v}");
    assert_eq!(v["report"]["chats"], 2);
    assert_eq!(v["report"]["missing_images"], 0);
    for table in ["characters", "chats", "messages", "message_parts", "blobs"] {
        assert_eq!(count(&b, table).await, count(&a.h, table).await, "{table}");
    }
    assert_eq!(copy_snapshots(&b), 1);
    assert_eq!(incoming(&b), 0);

    // The image itself came along.
    let image: String = b
        .store
        .read(|c| Ok(c.query_row("SELECT image_hash FROM card_versions", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(
        b.store
            .blobs()
            .get(&image.parse().unwrap())
            .unwrap()
            .is_some()
    );

    // The same request again is the same copy.
    let again = ok(&b, "/api/copy/receive", body).await;
    assert_eq!(again, v);
    // A new one adds only what is new, and without news takes no snapshot.
    let receive = |op: &'static str| json!({"op_id": op, "link": link.clone()});
    ok(&b, "/api/copy/receive", receive("receive-copy-2")).await;
    assert_eq!(ended(&b).await["report"]["messages"], 0);
    assert_eq!(copy_snapshots(&b), 1);
    a.say("More").await;
    ok(&b, "/api/copy/receive", receive("receive-copy-3")).await;
    let v = ended(&b).await;
    assert_eq!(v["report"]["messages"], 1);
    assert_eq!(v["report"]["extended"], 1);
    assert_eq!(count(&b, "chats").await, 2);
}

#[tokio::test]
async fn as_a_file_without_keys_or_accounts() {
    let a = sender().await;
    ok(&a.h, "/api/devices/pair", json!({})).await;
    let file = a.file().await;
    let mut zip = zip::ZipArchive::new(Cursor::new(file.clone())).unwrap();
    let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    names.sort();
    assert_eq!(names.len(), 3, "{names:?}");
    let mut text = String::new();
    zip.by_name("records.json")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    for secret in [KEY, "10.0.0.1", "connection", "password", "device"] {
        assert!(!text.contains(secret), "{secret}");
    }

    let b = harness(AuthMode::Local).await;
    let (status, v) = import(&b, "import-copy-1", file.clone()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let v = ended(&b).await;
    assert_eq!(v["phase"], "done", "{v}");
    assert_eq!(v["report"]["characters"], 1);
    assert_eq!(count(&b, "connections").await, 0);
    assert_eq!(count(&b, "api_servers").await, 0);
    assert_eq!(count(&b, "users").await, 1);
    // After a restart the job is gone, and a retry still gets the answer.
    let app = router(AppState::new(b.store.clone(), AuthMode::Local));
    let req = Request::post("/api/copy/import?op_id=import-copy-1")
        .header(CSRF_HEADER, "1")
        .body(Body::from(file))
        .unwrap();
    let (_, _, again) = send(&app, req).await;
    assert_eq!(again["report"], v["report"]);
    assert_eq!(count(&b, "characters").await, 1);
}

/// An older server would show everybody a message for some (#1155), so it has
/// to refuse the copy. It can still read all others.
#[tokio::test]
async fn a_copy_with_a_private_message_has_a_newer_version() {
    let version = |file: Vec<u8>| {
        let mut zip = zip::ZipArchive::new(Cursor::new(file)).unwrap();
        let v: Value = serde_json::from_reader(zip.by_name("bundle.json").unwrap()).unwrap();
        v["version"].as_i64().unwrap()
    };
    let a = sender().await;
    assert_eq!(version(a.file().await), 1);
    let (chat, who) = (a.chat, a.character);
    a.h.store
        .write(Durability::Full, move |tx| {
            // One member is enough of a group here.
            tx.execute("UPDATE chats SET kind = 'group' WHERE id = ?1", [chat])?;
            Ok(())
        })
        .await
        .unwrap();
    let body = json!({"op_id": "say-in-private", "text": "Only you.", "heard_by": [who]});
    ok(&a.h, &format!("/api/chats/{chat}/messages"), body).await;
    let file = a.file().await;
    assert_eq!(version(file.clone()), 2);
    let b = harness(AuthMode::Local).await;
    let (status, v) = import(&b, "import-private", file).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(ended(&b).await["phase"], "done");
    assert_eq!(count(&b, "message_listeners").await, 1);
}

/// Memory books and memories that a size or a report counts.
fn memory_counts(v: &Value) -> (Option<i64>, Option<i64>) {
    (v["memory_books"].as_i64(), v["memories"].as_i64())
}

#[tokio::test]
async fn memory_books_and_memories_are_counted() {
    let a = sender().await;
    let book = a.book().await;
    a.remember(book, "harbor").await;
    let pick = json!({"characters": [a.character], "chats": [], "character_chats": true});
    let size = ok(&a.h, "/api/copy/size", pick).await;
    assert_eq!(memory_counts(&size), (Some(1), Some(1)), "{size}");

    let b = harness(AuthMode::Local).await;
    import(&b, "import-copy-1", a.file().await).await;
    let first = ended(&b).await;
    assert_eq!(
        memory_counts(&first["report"]),
        (Some(1), Some(1)),
        "{first}"
    );

    // Only a memory is new, in a book that is there already.
    a.remember(book, "pier").await;
    let size = a.offer().await["size"].take();
    assert_eq!(memory_counts(&size), (Some(1), Some(2)), "{size}");
    import(&b, "import-copy-2", a.file().await).await;
    let v = ended(&b).await;
    assert_eq!(memory_counts(&v["report"]), (Some(0), Some(1)), "{v}");
    assert_eq!(v["report"]["messages"], 0);

    import(&b, "import-copy-3", a.file().await).await;
    let v = ended(&b).await;
    assert_eq!(memory_counts(&v["report"]), (Some(0), Some(0)), "{v}");
    assert_eq!(count(&b, "memory_entries").await, 2);
}

/// It stays in the trash, and one that is new beside it is counted alone.
#[tokio::test]
async fn a_memory_in_the_trash_there_is_not_counted_as_added() {
    let a = sender().await;
    let book = a.book().await;
    a.remember(book, "harbor").await;
    let b = harness(AuthMode::Local).await;
    import(&b, "import-copy-1", a.file().await).await;
    ended(&b).await;
    let (id, rev): (i64, i64) = b
        .store
        .read(|c| {
            Ok(c.query_row("SELECT id, rev FROM memory_entries", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .await
        .unwrap();
    let body = json!({"op_id": "trash-a-memory", "kind": "memory", "id": id, "base_rev": rev});
    ok(&b, "/api/trash/delete", body).await;
    a.remember(book, "pier").await;
    import(&b, "import-copy-2", a.file().await).await;
    let v = ended(&b).await;
    assert_eq!(memory_counts(&v["report"]), (Some(0), Some(1)), "{v}");
}

/// Stored before memory books were counted (#865). It must be found, or the
/// retry would run the copy again.
#[tokio::test]
async fn a_result_stored_by_an_older_version_answers_a_retry() {
    let a = sender().await;
    let file = a.file().await;
    let b = harness(AuthMode::Local).await;
    import(&b, "import-copy-1", file.clone()).await;
    let v = ended(&b).await;
    b.store
        .write(Durability::Full, |tx| {
            let n = tx.execute(
                "UPDATE ops SET result = json_remove(result, '$.memory_books', '$.memories')
                 WHERE op_id LIKE '%import-copy-1'",
                [],
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .await
        .unwrap();
    // After a restart.
    let app = router(AppState::new(b.store.clone(), AuthMode::Local));
    let req = Request::post("/api/copy/import?op_id=import-copy-1")
        .header(CSRF_HEADER, "1")
        .body(Body::from(file))
        .unwrap();
    let (_, _, again) = send(&app, req).await;
    assert_eq!(again["phase"], "done", "{again}");
    assert_eq!(again["report"]["chats"], v["report"]["chats"]);
}

/// A server from before memory books were counted (#865) leaves them out.
#[tokio::test]
async fn a_link_of_an_older_server_still_opens() {
    let a = sender().await;
    let origin = flaky(a.file().await).await;
    let b = harness(AuthMode::Local).await;
    approve(&b, &origin).await;
    let link = json!({"link": format!("{origin}/#/copy/ABCD-EFGH-JKMN")});
    let v = ok(&b, "/api/copy/check", link).await;
    assert_eq!(v["size"]["chats"], 2);
}

/// Changes a file of the zip, or leaves it out.
type Change<'a> = &'a dyn Fn(&str, Vec<u8>) -> Option<Vec<u8>>;

#[tokio::test]
async fn files_that_are_not_a_whole_copy() {
    let a = sender().await;
    let good = a.file().await;
    let b = harness(AuthMode::Local).await;

    let remake = |change: Change<'_>| {
        let mut from = zip::ZipArchive::new(Cursor::new(good.clone())).unwrap();
        let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..from.len() {
            let mut entry = from.by_index(i).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            let name = entry.name().unwrap().into_owned();
            if let Some(bytes) = change(&name, bytes) {
                to.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                to.write_all(&bytes).unwrap();
            }
        }
        to.finish().unwrap().into_inner()
    };
    let swapped = |from: &'static str, to: &'static str| {
        move |_: &str, bytes: Vec<u8>| match String::from_utf8(bytes) {
            Ok(text) => Some(text.replace(from, to).into_bytes()),
            Err(e) => Some(e.into_bytes()),
        }
    };
    let cases = [
        ("cut off", good[..good.len() / 2].to_vec(), "whole"),
        ("not a zip", b"hello".to_vec(), "whole"),
        (
            "another zip",
            remake(&|n, b| (n != "bundle.json").then_some(b)),
            "not a RustyTavern copy",
        ),
        (
            "from a newer version",
            remake(&swapped("\"version\":1", "\"version\":3")),
            "newer",
        ),
        (
            "an image with other bytes",
            remake(&|n, b| Some(if n.starts_with("blobs/") { vec![1] } else { b })),
            "damaged",
        ),
        (
            "no records",
            remake(&|n, b| (n != "records.json").then_some(b)),
            "damaged",
        ),
    ];
    for (i, (what, file, says)) in cases.into_iter().enumerate() {
        let (status, v) = import(&b, &format!("bad-import-{i}"), file).await;
        assert_eq!(status, StatusCode::OK, "{what}: {v}");
        let v = ended(&b).await;
        assert_eq!(v["phase"], "failed", "{what}");
        let message = v["error"]["message"].as_str().unwrap();
        assert!(message.contains(says), "{what}: {message}");
    }
    assert_eq!(count(&b, "characters").await, 0);
    assert_eq!(copy_snapshots(&b), 0);
    assert_eq!(incoming(&b), 0);
}

/// A server that sends the first half of the copy and hangs up, once, and
/// then all of it.
async fn flaky(file: Vec<u8>) -> String {
    let tries = Arc::new(AtomicUsize::new(0));
    let size = json!({"size": {"characters": 1, "chats": 2, "messages": 2, "images": 1,
        "lorebooks": 0, "personas": 0, "presets": 0, "bytes": file.len()}});
    let app = Router::new()
        .route(
            "/api/copy/offered",
            axum::routing::post(move || async move { Json(size) }),
        )
        .route(
            "/api/copy/offered/file",
            axum::routing::post(move || async move {
                let half = Bytes::copy_from_slice(&file[..file.len() / 2]);
                if tries.fetch_add(1, Ordering::Relaxed) > 0 {
                    return Body::from(file);
                }
                Body::from_stream(futures_util::stream::iter([
                    Ok(half),
                    Err(std::io::Error::other("the line dropped")),
                ]))
            }),
        );
    serve(app).await
}

#[tokio::test]
async fn an_interrupted_copy_can_be_run_again() {
    let a = sender().await;
    let origin = flaky(a.file().await).await;
    let b = harness(AuthMode::Local).await;
    approve(&b, &origin).await;
    let body =
        json!({"op_id": "receive-copy-1", "link": format!("{origin}/#/copy/ABCD-EFGH-JKMN")});
    ok(&b, "/api/copy/receive", body.clone()).await;
    let v = ended(&b).await;
    assert_eq!(v["phase"], "failed", "{v}");
    assert_eq!(v["error"]["error"], "copy_unreachable");
    for table in ["characters", "chats", "messages", "blobs", "copied_records"] {
        assert_eq!(count(&b, table).await, 0, "{table}");
    }
    assert_eq!(incoming(&b), 0);

    ok(&b, "/api/copy/receive", body).await;
    let v = ended(&b).await;
    assert_eq!(v["phase"], "done", "{v}");
    assert_eq!(count(&b, "chats").await, 2);
}

#[tokio::test]
async fn a_copy_can_be_stopped() {
    // Sends a little, then nothing.
    let size = json!({"size": {"characters": 1, "chats": 0, "messages": 0, "images": 0,
        "lorebooks": 0, "personas": 0, "presets": 0, "bytes": 10}});
    let app = Router::new()
        .route(
            "/api/copy/offered",
            axum::routing::post(move || async move { Json(size) }),
        )
        .route(
            "/api/copy/offered/file",
            axum::routing::post(|| async {
                Body::from_stream(futures_util::stream::unfold(0, |n| async move {
                    if n > 0 {
                        std::future::pending::<()>().await;
                    }
                    Some((Ok::<_, std::io::Error>(Bytes::from_static(b"PK")), n + 1))
                }))
            }),
        );
    let origin = serve(app).await;
    let b = harness(AuthMode::Local).await;
    approve(&b, &origin).await;
    let link = format!("{origin}/#/copy/ABCD-EFGH-JKMN");
    let v = ok(
        &b,
        "/api/copy/receive",
        json!({"op_id": "receive-copy-1", "link": link.clone()}),
    )
    .await;
    assert_eq!(v["phase"], "downloading");
    // One at a time.
    let (status, v) = post(
        &b,
        "/api/copy/receive",
        json!({"op_id": "receive-copy-2", "link": link}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    ok(&b, "/api/copy/stop", json!({})).await;
    assert_eq!(ended(&b).await["phase"], "stopped");
    assert_eq!(incoming(&b), 0);
}

#[tokio::test]
async fn a_code_opens_only_its_own_copy() {
    let a = sender().await;
    let offer = a.offer().await;
    let code = offer["code"].as_str().unwrap();
    // No login and no CSRF header: the code is what counts.
    let ask =
        |path: &'static str, code: String| post_json(path, json!({"code": code}), false, None);
    let (status, _, _) = send(&a.h.app, ask("/api/copy/offered", code.to_lowercase())).await;
    assert_eq!(status, StatusCode::OK);
    for path in ["/api/copy/offered", "/api/copy/offered/file"] {
        for wrong in ["ABCD-EFGH-JKMN", "", "ABCD"] {
            let (status, _, v) = send(&a.h.app, ask(path, wrong.into())).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(v["error"], "copy_code_invalid");
        }
    }
    // Another account can neither download nor cancel it.
    set_password(&a.h.store, LOCAL_USER, "pw").await;
    add_user(&a.h.store, "bob", "pw").await;
    let (_, bob) = login(&a.h.app, "bob", "pw").await;
    let id = offer["id"].as_str().unwrap();
    let (status, _, _) = send(
        &a.h.app,
        get(&format!("/api/copy/offers/{id}/file"), bob.as_deref()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let cancel = |cookie: Option<String>| {
        post_json(
            &format!("/api/copy/offers/{id}/cancel"),
            json!({}),
            true,
            cookie.as_deref(),
        )
    };
    send(&a.h.app, cancel(bob)).await;
    let (status, _, _) = send(&a.h.app, ask("/api/copy/offered", code.into())).await;
    assert_eq!(status, StatusCode::OK);
    let (_, me) = login(&a.h.app, LOCAL_USER, "pw").await;
    send(&a.h.app, cancel(me)).await;
    let (status, _, _) = send(&a.h.app, ask("/api/copy/offered", code.into())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn copy_routes_need_a_login() {
    let h = harness(AuthMode::Required).await;
    for path in [
        "/api/copy/size",
        "/api/copy/offers",
        "/api/copy/check",
        "/api/copy/receive",
        "/api/copy/import?op_id=import-copy-1",
        "/api/copy/stop",
    ] {
        let (status, _, _) = send(&h.app, post_json(path, json!({}), true, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn an_address_that_is_not_rustytavern() {
    let b = harness(AuthMode::Local).await;
    let origin = serve(Router::new()).await;
    approve(&b, &origin).await;
    let link = format!("{origin}/#/copy/ABCD-EFGH-JKMN");
    let (status, v) = post(&b, "/api/copy/check", json!({"link": link})).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(v["error"], "copy_unreachable");
    assert_eq!(v["details"]["origin"], origin);
}

#[tokio::test]
async fn a_restart_clears_half_a_download() {
    let h = harness(AuthMode::Local).await;
    let dir = h.store.data_dir().join("incoming");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("copy-abc.part"), b"half").unwrap();
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
    crate::copy::clear_leftovers(h.store.data_dir());
    assert!(!dir.join("copy-abc.part").exists());
    assert!(dir.join("notes.txt").exists());
}

async fn offered_file(h: &Harness, character: i64) -> Vec<u8> {
    let offer = ok(h, "/api/copy/offers", json!({"characters": [character]})).await;
    let path = format!("/api/copy/offers/{}/file", offer["id"].as_str().unwrap());
    let res = h.app.clone().oneshot(get(&path, None)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    res.into_body().collect().await.unwrap().to_bytes().to_vec()
}

async fn only_character(h: &Harness) -> i64 {
    h.store
        .read(|c| Ok(c.query_row("SELECT id FROM characters", [], |r| r.get(0))?))
        .await
        .unwrap()
}

/// #807. One of the files is larger than a card image may be.
#[tokio::test]
async fn a_copied_character_has_every_file_of_its_charx() {
    use super::card_assets::{charx, files, import as import_card, picture, read_current};
    let a = harness(AuthMode::Local).await;
    let mut files = files(&picture(2));
    files.push(("video.bin".into(), vec![7; (64 << 20) + 1]));
    let id = import_card(&a, "import-charx-1", charx("A bard.", &files)).await;
    let offer = ok(&a, "/api/copy/offers", json!({"characters": [id]})).await;
    // The icon is the character's image, so it is not counted again.
    assert_eq!(offer["size"]["images"], 1, "{offer}");
    assert_eq!(offer["size"]["card_files"], 5, "{offer}");
    let b = harness(AuthMode::Local).await;
    let (status, v) = import(&b, "import-copy-1", offered_file(&a, id).await).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let v = ended(&b).await;
    assert_eq!(v["phase"], "done", "{v}");
    assert_eq!(v["report"]["missing_files"], 0, "{v}");
    assert!(read_current(&b.store, only_character(&b).await).await == files);
}

#[tokio::test]
async fn a_card_file_that_is_gone_is_counted_and_the_others_arrive() {
    use super::card_assets::{charx, files, import as import_card, picture, read_current};
    let a = harness(AuthMode::Local).await;
    let mut files = files(&picture(2));
    let id = import_card(&a, "import-charx-1", charx("A bard.", &files)).await;
    let lost = rt_store::blobs::BlobHash::of(&files.pop().unwrap().1);
    let _ = std::fs::remove_file(a.store.blobs().path(&lost));
    let b = harness(AuthMode::Local).await;
    import(&b, "import-copy-1", offered_file(&a, id).await).await;
    let v = ended(&b).await;
    assert_eq!(v["report"]["missing_files"], 1, "{v}");
    assert_eq!(v["report"]["missing_images"], 0, "{v}");
    assert_eq!(
        read_current(&b.store, only_character(&b).await).await,
        files
    );
}

/// A server from before #807 took the card and left out its files.
#[tokio::test]
async fn copying_again_brings_files_an_older_version_left_out() {
    use super::card_assets::{charx, files, import as import_card, picture, read_current};
    let a = harness(AuthMode::Local).await;
    let files = files(&picture(2));
    let id = import_card(&a, "import-charx-1", charx("A bard.", &files)).await;
    let b = harness(AuthMode::Local).await;
    import(&b, "import-copy-1", offered_file(&a, id).await).await;
    assert_eq!(ended(&b).await["phase"], "done");
    b.store
        .write(Durability::Full, |tx| {
            tx.execute("UPDATE card_versions SET asset_list_id = NULL", [])?;
            Ok(())
        })
        .await
        .unwrap();
    import(&b, "import-copy-2", offered_file(&a, id).await).await;
    assert_eq!(ended(&b).await["phase"], "done");
    assert_eq!(
        read_current(&b.store, only_character(&b).await).await,
        files
    );
}
