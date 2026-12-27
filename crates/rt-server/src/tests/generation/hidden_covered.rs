// SPDX-License-Identifier: AGPL-3.0-or-later

//! A hidden message that is shown again marks what covers it out of date,
//! unless that text was written before it was hidden (#864).

use super::memory_drafts::{hide, ok, post, prompt, story};
use super::*;

async fn read(g: &Gen, path: &str) -> Value {
    let (s, _, j) = send(&g.h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn summarize(g: &Gen, op: &str, base: i64, last: i64) {
    let path = format!("/api/chats/{}/summary", g.chat);
    let body = json!({"op_id": op, "base_rev": base, "content": "Recap.", "last_message_id": last});
    ok(g, &path, body).await;
}

/// Writes a memory by hand that is always in the prompt.
async fn remember(g: &Gen, op: &str, book: i64, first: i64, last: i64) -> i64 {
    let path = format!("/api/memory/books/{book}/memories");
    let body = json!({"op_id": op, "title": "Gate", "content": "Rin came to the gate.",
        "ranges": [{"first": first, "last": last}]});
    ok(g, &path, body).await["id"].as_i64().unwrap()
}

async fn new_book(g: &Gen) -> i64 {
    let body =
        json!({"op_id": "op-hc-book1", "name": "Scenes", "scope": format!("chat:{}", g.chat)});
    ok(g, "/api/memory/books", body).await["id"]
        .as_i64()
        .unwrap()
}

async fn stale(g: &Gen, memory: i64) -> (bool, bool) {
    let sum = read(g, &format!("/api/chats/{}/summary", g.chat)).await;
    let mem = read(g, &format!("/api/memory/entries/{memory}")).await;
    let flag = |v: &Value| v["stale"].as_bool().unwrap();
    (flag(&sum["summary"]), flag(&mem))
}

#[tokio::test]
async fn showing_a_message_hidden_before_the_text_marks_it() {
    let g = setup(&["ok"], 1).await;
    let ids = story(&g).await;
    let book = new_book(&g).await;
    hide(&g, "op-hc-hide1", ids[1], true).await;
    summarize(&g, "op-hc-sum01", 0, ids[2]).await;
    let covers = remember(&g, "op-hc-mem01", book, ids[0], ids[2]).await;
    let beside = remember(&g, "op-hc-mem02", book, ids[2], ids[3]).await;
    assert_eq!(stale(&g, covers).await, (false, false));

    // A tab that is behind changes nothing.
    let path = format!("/api/messages/{}/edit", ids[1]);
    let old = json!({"op_id": "op-hc-old01", "base_rev": 1, "hidden": false});
    assert_eq!(post(&g, &path, old).await.0, StatusCode::CONFLICT);
    assert_eq!(stale(&g, covers).await, (false, false));

    let show = json!({"op_id": "op-hc-show1", "base_rev": 2, "hidden": false});
    let shown = ok(&g, &path, show.clone()).await;
    assert_eq!(stale(&g, covers).await, (true, true));
    assert_eq!(stale(&g, beside).await.1, false, "it does not cover it");
    assert!(
        !prompt(&g).await.contains("is shut"),
        "it is still left out, which is why the mark matters"
    );

    // Saved again, both are right, and the same request again does nothing.
    summarize(&g, "op-hc-sum02", 1, ids[2]).await;
    let body = json!({"op_id": "op-hc-mem03", "base_rev": 1, "content": "The gate was shut."});
    ok(&g, &format!("/api/memory/entries/{covers}/update"), body).await;
    assert_eq!(ok(&g, &path, show).await, shown);
    assert_eq!(stale(&g, covers).await, (false, false));
}

#[tokio::test]
async fn hiding_and_showing_a_message_the_text_tells_of_marks_nothing() {
    let g = setup(&["ok"], 1).await;
    let ids = story(&g).await;
    let book = new_book(&g).await;
    summarize(&g, "op-hc-sum01", 0, ids[2]).await;
    let m = remember(&g, "op-hc-mem01", book, ids[0], ids[2]).await;
    for round in 0..2 {
        hide(&g, &format!("op-hc-hide{round}"), ids[1], true).await;
        assert_eq!(stale(&g, m).await, (false, false), "hidden, round {round}");
        hide(&g, &format!("op-hc-show{round}"), ids[1], false).await;
        assert_eq!(stale(&g, m).await, (false, false), "shown, round {round}");
    }
    // Showing one that is not hidden is no change either.
    hide(&g, "op-hc-show9", ids[1], false).await;
    assert_eq!(stale(&g, m).await, (false, false));

    // New text while it is hidden: that one does not tell of it.
    hide(&g, "op-hc-hide9", ids[1], true).await;
    let body = json!({"op_id": "op-hc-mem02", "base_rev": 1, "content": "Rin arrived."});
    ok(&g, &format!("/api/memory/entries/{m}/update"), body).await;
    hide(&g, "op-hc-showa", ids[1], false).await;
    assert_eq!(stale(&g, m).await, (false, true), "only the new text");
}
