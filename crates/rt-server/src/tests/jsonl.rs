// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JSONL destination (SYS-08): off by default, mirrors chats once on,
//! follows new messages from the log, and never overwrites a file it did
//! not write.

use serde_json::json;

use super::*;

async fn say(h: &Harness, chat: i64, op: &str, text: &str) {
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

fn outbox_len(conn: &rt_store::rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT count(*) FROM outbox WHERE kind = 'jsonl'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn chats_are_mirrored_once_turned_on() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-j001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    say(&h, chat, "op-say-j0001", "First words.").await;

    // Off by default: nothing logged, nothing written.
    assert_eq!(h.store.read(|c| Ok(outbox_len(c))).await.unwrap(), 0);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["enabled"], false);

    let st = start(&h, "op-set-j001", "").await;
    assert_eq!(st["enabled"], true);
    let root = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    assert_eq!(st["written"], 0);

    // A file already there with the chat's name is someone else's.
    let title = h
        .store
        .read(move |c| Ok(rt_store::jsonl::chat_info(c, chat)?.unwrap().title))
        .await
        .unwrap();
    let dir = root.join("Seraphina");
    std::fs::create_dir_all(&dir).unwrap();
    let theirs = dir.join(format!("{}.jsonl", crate::jsonl::file_safe(&title)));
    std::fs::write(&theirs, "not ours\n").unwrap();

    // Backfill writes the chat that existed before.
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "not ours\n");
    let ours = dir.join(format!(
        "{} (RustyTavern).jsonl",
        crate::jsonl::file_safe(&title)
    ));
    let text = std::fs::read_to_string(&ours).unwrap();
    assert_eq!(text.lines().count(), 3, "header, greeting, message: {text}");
    assert!(text.contains("First words."));

    // New messages are logged with the change and written from the log.
    say(&h, chat, "op-say-j0002", "Second words.").await;
    assert!(h.store.read(|c| Ok(outbox_len(c))).await.unwrap() > 0);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    assert_eq!(
        h.store.read(|c| Ok(outbox_len(c))).await.unwrap(),
        0,
        "acknowledged"
    );
    let text = std::fs::read_to_string(&ours).unwrap();
    assert_eq!(text.lines().count(), 4);
    assert!(text.contains("Second words."));
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1);
    assert_eq!(st["total"], 1);

    // Nothing left to do.
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
}

#[test]
fn file_names_are_safe_everywhere() {
    assert_eq!(crate::jsonl::file_safe("a/b\\c:d*?"), "a_b_c_d__");
    assert_eq!(crate::jsonl::file_safe(" .. "), "chat");
    assert_eq!(crate::jsonl::file_safe("Ends with dot."), "Ends with dot");
}

#[test]
fn long_names_fit_a_file_name_in_bytes() {
    for ch in ['a', '日', '😀'] {
        let name = crate::jsonl::file_safe(&ch.to_string().repeat(300));
        assert!(name.len() <= 200, "{} bytes", name.len());
        assert!(name.chars().all(|c| c == ch), "cut inside a character");
        // Longest suffix and temp-file decoration still fits in 255 bytes.
        let full = format!(".{name} (RustyTavern 999).jsonl.{}.tmp", u32::MAX);
        assert!(full.len() <= 255, "{} bytes", full.len());
    }
}

async fn set(h: &Harness, op: &str, key: &str, value: serde_json::Value, base_rev: i64) {
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": "user", "key": key, "value": value, "base_rev": base_rev}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Turns the destination on for a named folder ("" for the default one)
/// and returns the status.
async fn start(h: &Harness, op: &str, folder: &str) -> serde_json::Value {
    let (s, _, j) = send(
        &h.app,
        post_local("/api/jsonl/start", json!({"op_id": op, "folder": folder})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

fn jsonl_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            found.extend(jsonl_files(&p));
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            found.push(p);
        }
    }
    found
}

/// #324: a new folder, or off then on, writes every chat again, and the
/// status only counts files that are current in the folder in use.
#[tokio::test]
async fn a_folder_change_or_off_and_on_writes_chats_again() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-j002", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    say(&h, chat, "op-say-j0101", "First words.").await;

    start(&h, "op-set-j101", "").await;
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1);
    let first = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    assert_eq!(jsonl_files(&first).len(), 1);

    // A new folder: nothing is there yet, and the status says so.
    let moved = h.store.data_dir().join("elsewhere");
    let st = start(&h, "op-set-j102", &moved.to_string_lossy()).await;
    assert_eq!(st["folder"], json!(moved.to_string_lossy()));
    assert_eq!(st["written"], 0);
    assert_eq!(st["total"], 1);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    let there = jsonl_files(&moved);
    assert_eq!(there.len(), 1);
    assert!(
        std::fs::read_to_string(&there[0])
            .unwrap()
            .contains("First words.")
    );
    assert_eq!(jsonl_files(&first).len(), 1, "the old file is left alone");
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);

    // Off: changes are not logged, and nothing counts as written.
    set(&h, "op-set-j103", "chats.jsonl", json!(false), 1).await;
    say(&h, chat, "op-say-j0102", "Said while off.").await;
    assert_eq!(h.store.read(|c| Ok(outbox_len(c))).await.unwrap(), 0);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["enabled"], false);
    assert_eq!(st["written"], 0);

    // On again: the same file catches up.
    let st = start(&h, "op-set-j104", &moved.to_string_lossy()).await;
    assert_eq!(st["folder"], json!(moved.to_string_lossy()));
    assert_eq!(st["written"], 0);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    assert_eq!(jsonl_files(&moved), there);
    assert!(
        std::fs::read_to_string(&there[0])
            .unwrap()
            .contains("Said while off.")
    );
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
}

/// #364: saving the setting alone writes nothing. Writing starts only
/// through a request that names the folder, and the status says where the
/// files would go and how many there are before that.
#[tokio::test]
async fn nothing_is_written_until_a_folder_is_confirmed() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-chat-j003", "character_id": character}),
        ),
    )
    .await;
    assert!(j["chat_id"].is_i64());

    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["enabled"], false);
    assert_eq!(st["folder"], json!(null));
    assert_eq!(st["total"], 1);
    assert_eq!(st["can_choose_folder"], true);
    let default = std::path::PathBuf::from(st["default_folder"].as_str().unwrap());
    assert!(default.starts_with(h.store.data_dir()));

    // The settings endpoint cannot turn it on or move it.
    for (op, key, value) in [
        ("op-set-j201", "chats.jsonl", json!(true)),
        ("op-set-j202", "chats.jsonl_folder", json!("/somewhere")),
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
        assert!(j["message"].as_str().unwrap().contains("/api/jsonl/start"));
    }
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);
    assert!(jsonl_files(&default).is_empty());

    // Starting must name the folder: leaving it out is refused, and so is
    // a folder that is not a full path.
    let res = h
        .app
        .clone()
        .oneshot(post_local(
            "/api/jsonl/start",
            json!({"op_id": "op-set-j203"}),
        ))
        .await
        .unwrap();
    assert!(res.status().is_client_error(), "{}", res.status());
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/jsonl/start",
            json!({"op_id": "op-set-j204", "folder": "chats here"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["enabled"], false);
    assert_eq!(crate::jsonl::write_once(&h.state).await, 0);

    let chosen = h.store.data_dir().join("picked");
    let st = start(&h, "op-set-j205", &chosen.to_string_lossy()).await;
    assert_eq!(st["enabled"], true);
    assert_eq!(st["folder"], json!(chosen.to_string_lossy()));
    assert_eq!(st["written"], 0);
    assert_eq!(st["total"], 1);
    // A retry of the same request changes nothing.
    start(&h, "op-set-j205", &chosen.to_string_lossy()).await;
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    assert_eq!(jsonl_files(&chosen).len(), 1);
    assert!(
        jsonl_files(&default).is_empty(),
        "the default folder is untouched"
    );

    // Turning it off stays a plain setting.
    let rev = h
        .store
        .read(move |c| {
            Ok(
                rt_store::settings::scope(c, me, rt_core::settings::Scope::User)?["chats.jsonl"]
                    .rev,
            )
        })
        .await
        .unwrap();
    set(&h, "op-set-j206", "chats.jsonl", json!(null), rev).await;
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["enabled"], false);
}

/// #364: only an admin picks the folder; everyone else gets their own
/// folder under the data folder.
#[tokio::test]
async fn only_an_admin_chooses_the_folder() {
    let h = harness(AuthMode::Local).await;
    add_user(&h.store, "guest", "a long enough password").await;
    let (s, cookie) = login(&h.app, "guest", "a long enough password").await;
    assert_eq!(s, StatusCode::OK);
    let elsewhere = h.store.data_dir().join("elsewhere");
    let (s, _, j) = send(
        &h.app,
        post_json(
            "/api/jsonl/start",
            json!({"op_id": "op-set-j301", "folder": elsewhere.to_string_lossy()}),
            true,
            cookie.as_deref(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    let (s, _, st) = send(
        &h.app,
        post_json(
            "/api/jsonl/start",
            json!({"op_id": "op-set-j302", "folder": ""}),
            true,
            cookie.as_deref(),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(st["can_choose_folder"], false);
    assert_eq!(
        st["folder"],
        json!(
            h.store
                .data_dir()
                .join("guest")
                .join("chats")
                .to_string_lossy()
        )
    );
}

#[tokio::test]
async fn fields_of_an_imported_message_come_back_in_both_files() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let body = json!({"op_id": "op-chat-kept", "character_id": character});
    let (_, _, j) = send(&h.app, post_local("/api/chats", body)).await;
    let chat = j["chat_id"].as_i64().unwrap();
    let extra = json!({"memory": "They met.", "bias": "x", "display_text": "Hallo"});
    let line = json!({"name": "You", "is_user": true, "mes": "Hello", "extra": extra}).to_string();
    let stored = extra.to_string();
    let id = h
        .store
        .write(rt_store::Durability::Full, move |c| {
            use rt_store::chats::{AuthorKind, NewMessage, Part, PartKind, append_message};
            let message = NewMessage {
                author_kind: AuthorKind::User,
                author_id: None,
                author_name: "You",
                hidden: false,
                swipes: vec![vec![Part {
                    kind: PartKind::Text,
                    content: "Hello".into(),
                }]],
                active_swipe: 0,
                extra: Some(&stored),
                import_raw: Some(&line),
                created_at: 1_709_208_000,
            };
            append_message(c, chat, &message)
        })
        .await
        .unwrap();
    let st = start(&h, "op-set-kept", "").await;
    let root = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    let last = |text: &str| -> serde_json::Value {
        serde_json::from_str(text.lines().last().unwrap()).unwrap()
    };
    let both = async || {
        assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
        let file = std::fs::read_to_string(&jsonl_files(&root)[0]).unwrap();
        let path = format!("/api/chats/{chat}/export?format=st-jsonl");
        let res = h.app.clone().oneshot(get(&path, None)).await.unwrap();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await;
        let export = String::from_utf8(bytes.unwrap().to_vec()).unwrap();
        assert_eq!(file, export);
        last(&file)
    };
    assert_eq!(both().await["extra"], extra);

    // SillyTavern would show `display_text` instead of the edit.
    let edit = json!({"op_id": "op-edit-kept", "base_rev": 1, "text": "Hi"});
    let (s, _, j) = send(
        &h.app,
        post_local(&format!("/api/messages/{id}/edit"), edit),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let m = both().await;
    assert_eq!(m["mes"], "Hi");
    assert_eq!(m["extra"], json!({"memory": "They met.", "bias": "x"}));
}
