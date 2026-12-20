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

    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-j001", "changes": [{"scope": "user", "key": "chats.jsonl", "value": true, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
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

    set(&h, "op-set-j101", "chats.jsonl", json!(true), 0).await;
    assert_eq!(crate::jsonl::write_once(&h.state).await, 1);
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
    assert_eq!(st["written"], 1);
    let first = std::path::PathBuf::from(st["folder"].as_str().unwrap());
    assert_eq!(jsonl_files(&first).len(), 1);

    // A new folder: nothing is there yet, and the status says so.
    let moved = h.store.data_dir().join("elsewhere");
    set(
        &h,
        "op-set-j102",
        "chats.jsonl_folder",
        json!(moved.to_string_lossy()),
        0,
    )
    .await;
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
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
    set(&h, "op-set-j104", "chats.jsonl", json!(true), 2).await;
    let (_, _, st) = send(&h.app, get("/api/jsonl/status", None)).await;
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
