// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a group member knows (GRP-07): a member limited to what they were
//! there for gets only those messages, the summary only when it tells them
//! nothing they missed, and the inspector says what was left out.

use super::memory_drafts::ok;
use super::*;

async fn rev(g: &Gen, chat: i64) -> i64 {
    chat_view(g, chat).await["rev"].as_i64().unwrap()
}

pub(super) async fn member(g: &Gen, chat: i64, path: &str, op: &str, body: Value) {
    let mut body = body;
    body["op_id"] = json!(op);
    body["base_rev"] = json!(rev(g, chat).await);
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{chat}/members{path}"), body),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

pub(super) async fn say_in(g: &Gen, chat: i64, op: &str, text: &str) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["message"]["id"].as_i64().unwrap()
}

pub(super) async fn preview_for(g: &Gen, chat: i64, who: i64) -> Value {
    let (s, _, p) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/prompt"),
            json!({"kind": "new", "target": who}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    p
}

pub(super) async fn save_summary(g: &Gen, op: &str, base: i64, text: &str, last: i64) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary", g.chat),
            json!({"op_id": op, "base_rev": base, "content": text, "last_message_id": last}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["rev"].as_i64().unwrap()
}

#[tokio::test]
async fn a_member_knows_only_what_they_were_there_for() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"]
        .as_i64()
        .unwrap();
    let before = say_in(&g, chat, "op-k-say0001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    member(&g, chat, "", "op-k-mem0001", json!({"character_id": ann})).await;

    // Until the setting changes, Ann knows everything, as before.
    let p = preview_for(&g, chat, ann).await;
    assert!(
        p["prompt"].as_str().unwrap().contains("under the floor"),
        "{p}"
    );
    assert!(p.get("left_out").is_none(), "{p}");

    member(
        &g,
        chat,
        "/update",
        "op-k-mem0002",
        json!({"character_id": ann, "history": "present"}),
    )
    .await;
    say_in(&g, chat, "op-k-say0002", "Ann, welcome aboard.").await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("under the floor"), "{prompt}");
    assert!(!prompt.contains("Welcome."), "the greeting came before Ann");
    assert!(prompt.contains("welcome aboard"), "{prompt}");
    assert_eq!(p["left_out"]["name"], "Ann");
    assert_eq!(p["left_out"]["history"], "present");
    assert_eq!(p["left_out"]["messages"], 2, "{p}");
    assert_eq!(p["left_out"]["summary"], false);
    // Seraphina was there for all of it.
    let p = preview_for(&g, chat, sera).await;
    assert!(p["prompt"].as_str().unwrap().contains("under the floor"));

    // Ann leaves and comes back: the gap stays out.
    member(
        &g,
        chat,
        "/remove",
        "op-k-mem0003",
        json!({"character_id": ann}),
    )
    .await;
    let gap = say_in(&g, chat, "op-k-say0003", "The key is in the bell.").await;
    member(&g, chat, "", "op-k-mem0004", json!({"character_id": ann})).await;
    say_in(&g, chat, "op-k-say0004", "Ann is back.").await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("in the bell"), "{prompt}");
    assert!(prompt.contains("welcome aboard") && prompt.contains("Ann is back"));

    // A real reply sends the same history and records what was left out.
    let (s, j) = g
        .generate("op-k-gen0001", json!({"kind": "new", "target": ann}))
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    g.finished(id).await;
    let sent = g.fake.requests().last().unwrap()["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!sent.contains("in the bell") && !sent.contains("under the floor"));
    let (s, _, r) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["request"]["left_out"]["messages"], 3, "{r}");

    // A copy of the chat keeps who was there.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/duplicate"),
            json!({"op_id": "op-k-dup0001"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let copy = j["chat_id"].as_i64().unwrap();
    let p = preview_for(&g, copy, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("in the bell") && !prompt.contains("under the floor"));
    assert_eq!(p["left_out"]["history"], "present");

    // Summaries: one that covers what Ann missed before joining stays out
    // in "present" and goes in with "summary"; one that covers the gap
    // stays out of both.
    let r1 = save_summary(&g, "op-k-sum0001", 0, "SUMMARY-ONE", before).await;
    let p = preview_for(&g, chat, ann).await;
    assert!(!p["prompt"].as_str().unwrap().contains("SUMMARY-ONE"));
    assert_eq!(p["left_out"]["summary"], true);
    member(
        &g,
        chat,
        "/update",
        "op-k-mem0005",
        json!({"character_id": ann, "history": "summary"}),
    )
    .await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("SUMMARY-ONE"), "{prompt}");
    assert!(!prompt.contains("under the floor") && !prompt.contains("in the bell"));
    assert_eq!(p["left_out"]["summary"], false);
    save_summary(&g, "op-k-sum0002", r1, "SUMMARY-TWO", gap).await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("SUMMARY-TWO"), "{prompt}");
    assert_eq!(p["left_out"]["summary"], true);
    // With the summary left out, what it covered that Ann saw comes back.
    assert!(prompt.contains("welcome aboard"), "{prompt}");
    // Seraphina gets the summary as before.
    let p = preview_for(&g, chat, sera).await;
    assert!(p["prompt"].as_str().unwrap().contains("SUMMARY-TWO"));
}

async fn hide(g: &Gen, id: i64) {
    let rev = g.message(id).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{id}/edit"),
            json!({"op_id": format!("op-kh-hide{id}"), "base_rev": rev, "hidden": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

pub(super) async fn memory_of(g: &Gen, book: i64, op: &str, text: &str, from: i64, to: i64) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/memory/books/{book}/memories"),
            json!({"op_id": op, "content": text,
                   "ranges": [{"first": from, "last": to}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Hiding the messages a summary or a memory tells of does not make them
/// something the member knows (#851).
#[tokio::test]
async fn hidden_messages_still_count_as_missed() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].as_i64().unwrap();
    let greeting = view["messages"][0]["id"].as_i64().unwrap();
    let before = say_in(&g, chat, "op-kh-say001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let set = |history| json!({"character_id": ann, "history": history});
    member(&g, chat, "", "op-kh-mem001", json!({"character_id": ann})).await;
    member(&g, chat, "/update", "op-kh-mem002", set("present")).await;
    let there = say_in(&g, chat, "op-kh-say002", "Ann, welcome aboard.").await;
    member(
        &g,
        chat,
        "/remove",
        "op-kh-mem003",
        json!({"character_id": ann}),
    )
    .await;
    let gap = say_in(&g, chat, "op-kh-say003", "The key is in the bell.").await;
    member(&g, chat, "", "op-kh-mem004", json!({"character_id": ann})).await;
    member(&g, chat, "/update", "op-kh-mem005", set("present")).await;
    say_in(&g, chat, "op-kh-say004", "Ann is back.").await;

    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/memory/books",
            json!({"op_id": "op-kh-book01", "name": "Scenes", "scope": format!("chat:{chat}")}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let book = j["id"].as_i64().unwrap();
    memory_of(&g, book, "op-kh-note01", "MAP-SCENE", greeting, before).await;
    memory_of(&g, book, "op-kh-note02", "BOARD-SCENE", there, there).await;
    memory_of(&g, book, "op-kh-note03", "BELL-SCENE", gap, gap).await;
    let r1 = save_summary(&g, "op-kh-sum001", 0, "MAP-SUMMARY", before).await;
    for id in [greeting, before, there] {
        hide(&g, id).await;
    }

    let words = [
        "MAP-SCENE",
        "BOARD-SCENE",
        "BELL-SCENE",
        "MAP-SUMMARY",
        "BELL-SUMMARY",
    ];
    let told = async |who: i64| -> (Vec<&str>, Value) {
        let p = preview_for(&g, chat, who).await;
        let prompt = p["prompt"].as_str().unwrap();
        let found = words.into_iter().filter(|w| prompt.contains(w)).collect();
        (found, p["left_out"].clone())
    };
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    // Hidden messages are in nobody's history, so only the gap was left out.
    assert_eq!(left_out["messages"], 1);

    // With "summary", what came before Ann joined may be told, the gap not.
    // It is a gap although the only message Ann saw before it is hidden.
    member(&g, chat, "/update", "op-kh-mem006", set("summary")).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE", "MAP-SUMMARY"]);
    assert_eq!(left_out["summary"], false);
    save_summary(&g, "op-kh-sum002", r1, "BELL-SUMMARY", gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    hide(&g, gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["MAP-SCENE", "BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 0);

    let (found, _) = told(sera).await;
    assert_eq!(
        found,
        ["MAP-SCENE", "BOARD-SCENE", "BELL-SCENE", "BELL-SUMMARY"]
    );
}

pub(super) async fn delete(g: &Gen, id: i64) {
    let rev = g.message(id).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/messages/delete", g.chat),
            json!({"op_id": format!("op-kd-del{id:04}"),
                   "items": [{"id": id, "base_rev": rev}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Deleting the messages a summary or a memory tells of does not make them
/// something the member knows either, nor does deleting the message that
/// made a gap a gap (#1029).
#[tokio::test]
async fn deleted_messages_still_count_as_missed() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].as_i64().unwrap();
    let greeting = view["messages"][0]["id"].as_i64().unwrap();
    let before = say_in(&g, chat, "op-kd-say001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let who = || json!({"character_id": ann});
    let set = |history| json!({"character_id": ann, "history": history});
    member(&g, chat, "", "op-kd-mem001", who()).await;
    let there = say_in(&g, chat, "op-kd-say002", "Ann, welcome aboard.").await;
    member(&g, chat, "/remove", "op-kd-mem002", who()).await;
    let gap = say_in(&g, chat, "op-kd-say003", "The key is in the bell.").await;
    member(&g, chat, "", "op-kd-mem003", who()).await;
    say_in(&g, chat, "op-kd-say004", "Ann is back.").await;

    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/memory/books",
            json!({"op_id": "op-kd-book01", "name": "Scenes", "scope": format!("chat:{chat}")}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let book = j["id"].as_i64().unwrap();
    memory_of(&g, book, "op-kd-note01", "MAP-SCENE", greeting, before).await;
    memory_of(&g, book, "op-kd-note02", "BOARD-SCENE", there, there).await;
    memory_of(&g, book, "op-kd-note03", "BELL-SCENE", gap, gap).await;
    save_summary(&g, "op-kd-sum001", 0, "BELL-SUMMARY", gap).await;

    let words = ["MAP-SCENE", "BOARD-SCENE", "BELL-SCENE", "BELL-SUMMARY"];
    let told = async |who: i64| -> (Vec<&str>, Value) {
        let p = preview_for(&g, chat, who).await;
        let prompt = p["prompt"].as_str().unwrap();
        // The texts of deleted messages are in nobody's history.
        let found = words.into_iter().filter(|w| prompt.contains(w)).collect();
        (found, p["left_out"].clone())
    };
    let summary = ["MAP-SCENE", "BOARD-SCENE"];
    member(&g, chat, "/update", "op-kd-mem004", set("summary")).await;
    assert_eq!(told(ann).await.0, summary);

    // The only message Ann saw before the gap: it still is a gap.
    delete(&g, there).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, summary);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 3);

    delete(&g, gap).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, summary);
    assert_eq!(left_out["summary"], true);
    // Deleted messages were in nobody's history, so they are not counted.
    assert_eq!(left_out["messages"], 2);
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("Ann is back"), "{prompt}");
    assert!(!prompt.contains("welcome aboard"), "{prompt}");

    member(&g, chat, "/update", "op-kd-mem005", set("present")).await;
    delete(&g, before).await;
    delete(&g, greeting).await;
    let (found, left_out) = told(ann).await;
    assert_eq!(found, ["BOARD-SCENE"]);
    assert_eq!(left_out["summary"], true);
    assert_eq!(left_out["messages"], 0);

    // Who was there, and who knows the whole chat, gets everything.
    assert_eq!(told(sera).await.0, words);
    member(&g, chat, "/update", "op-kd-mem006", set("all")).await;
    assert_eq!(told(ann).await.0, words);
}

/// A chat whose last message Ann missed: she left after `there` and is back.
struct Missed {
    g: Gen,
    sera: i64,
    ann: i64,
    there: i64,
    gap: i64,
}

impl Missed {
    async fn new() -> Missed {
        let g = setup(&["BELL-TEXT"], 1).await;
        let chat = g.chat;
        let sera = chat_view(&g, chat).await["members"][0]["character_id"]
            .as_i64()
            .unwrap();
        let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
        let who = || json!({"character_id": ann});
        member(&g, chat, "", "op-kc-mem001", who()).await;
        let there = say_in(&g, chat, "op-kc-say001", "Ann, welcome aboard.").await;
        member(&g, chat, "/remove", "op-kc-mem002", who()).await;
        let gap = say_in(&g, chat, "op-kc-say002", "The key is in the bell.").await;
        member(&g, chat, "", "op-kc-mem003", who()).await;
        let m = Missed {
            g,
            sera,
            ann,
            there,
            gap,
        };
        m.knows("op-kc-mem004", "summary").await;
        m
    }

    async fn knows(&self, op: &str, history: &str) {
        let set = json!({"character_id": self.ann, "history": history});
        member(&self.g, self.g.chat, "/update", op, set).await;
    }

    async fn told_in(&self, chat: i64, who: i64, text: &str) -> bool {
        let p = preview_for(&self.g, chat, who).await;
        p["prompt"].as_str().unwrap().contains(text)
    }

    /// Whether the prompts of Ann and of Seraphina have the text.
    async fn told(&self, text: &str) -> [bool; 2] {
        let chat = self.g.chat;
        [
            self.told_in(chat, self.ann, text).await,
            self.told_in(chat, self.sera, text).await,
        ]
    }

    async fn draft(&self, op: &str, base: i64) -> i64 {
        let path = format!("/api/chats/{}/summary/generate", self.g.chat);
        let job = ok(&self.g, &path, json!({"op_id": op, "base_rev": base})).await;
        let id = job["id"].as_i64().unwrap();
        assert_eq!(self.g.finished(id).await["draft"], "open");
        id
    }

    async fn accept(&self, op: &str, id: i64, base: i64) -> Value {
        let path = format!("/api/chats/{}/summary/draft/accept", self.g.chat);
        let body = json!({"op_id": op, "generation_id": id, "base_rev": base});
        ok(&self.g, &path, body).await
    }
}

const ONLY_SERA: [bool; 2] = [false, true];

/// A summary saved again covers less once its last messages are deleted, but
/// its text still tells of them (#1063).
#[tokio::test]
async fn a_summary_saved_after_a_delete_stays_from_who_missed_it() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let first = save_summary(g, "op-kc-sum001", 0, "BELL-SUMMARY", m.gap).await;
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);

    delete(g, m.gap).await;
    let rev = save_summary(g, "op-kc-sum002", first, "BELL-SUMMARY", m.gap).await;
    // At the end of the chat, and with another message in its place.
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);
    say_in(g, chat, "op-kc-say003", "Dawn.").await;
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);
    let p = preview_for(g, chat, m.ann).await;
    assert_eq!(p["left_out"]["summary"], true);
    // The message is beside the branch, so it is not one of those left out.
    assert_eq!(p["left_out"]["messages"], 1, "only the greeting: {p}");
    assert!(p["prompt"].as_str().unwrap().contains("welcome aboard"));

    // Another save, which has nothing left to cut off, and one with changes.
    let rev = save_summary(g, "op-kc-sum003", rev, "BELL-SUMMARY", m.there).await;
    let rev = save_summary(g, "op-kc-sum004", rev, "BELL-SUMMARY.", m.there).await;
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);
    m.knows("op-kc-mem005", "present").await;
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);
    m.knows("op-kc-mem006", "summary").await;

    // Cleared and restored.
    let path = format!("/api/chats/{chat}/summary");
    let clear = json!({"op_id": "op-kc-clear1", "base_rev": rev});
    ok(g, &format!("{path}/clear"), clear).await;
    let back = json!({"op_id": "op-kc-back01", "base_rev": rev + 1, "version": rev});
    ok(g, &format!("{path}/restore"), back).await;
    assert_eq!(m.told("BELL-SUMMARY").await, ONLY_SERA);

    // In a copy of the whole chat.
    let copy = json!({"op_id": "op-kc-dup001"});
    let copy = ok(g, &format!("/api/chats/{chat}/duplicate"), copy).await["chat_id"]
        .as_i64()
        .unwrap();
    assert!(!m.told_in(copy, m.ann, "BELL-SUMMARY").await);
    assert!(m.told_in(copy, m.sera, "BELL-SUMMARY").await);

    // An update builds on that text; a new start does not.
    let id = m.draft("op-kc-gen001", rev + 2).await;
    m.accept("op-kc-acc001", id, rev + 2).await;
    assert_eq!(m.told("BELL-TEXT").await, ONLY_SERA);
    let clear = json!({"op_id": "op-kc-clear2", "base_rev": rev + 3});
    ok(g, &format!("{path}/clear"), clear).await;
    let id = m.draft("op-kc-gen002", rev + 4).await;
    m.accept("op-kc-acc002", id, rev + 4).await;
    assert_eq!(m.told("BELL-TEXT").await, [true, true]);
}

#[tokio::test]
async fn a_memory_of_a_deleted_message_a_member_saw_is_still_theirs() {
    let m = Missed::new().await;
    let g = &m.g;
    m.knows("op-kc-mem005", "present").await;
    let seen = say_in(g, g.chat, "op-kc-say003", "Ann is back.").await;
    let body = json!({"op_id": "op-kc-scene1", "range": {"first": seen, "last": seen}});
    let job = ok(g, &format!("/api/chats/{}/memory/drafts", g.chat), body).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    delete(g, seen).await;
    let body = json!({"op_id": "op-kc-save01", "content": "BACK-SCENE", "changed_ok": true});
    ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
    say_in(g, g.chat, "op-kc-say004", "Dawn.").await;
    assert_eq!(m.told("BACK-SCENE").await, [true, true]);
}

#[tokio::test]
async fn a_draft_accepted_after_a_delete_stays_from_who_missed_it() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let id = m.draft("op-kc-gen001", 0).await;
    // Down to and including the one message Ann saw before the gap.
    delete(g, m.gap).await;
    delete(g, m.there).await;
    m.accept("op-kc-acc001", id, 0).await;
    say_in(g, chat, "op-kc-say003", "Dawn.").await;
    assert_eq!(m.told("BELL-TEXT").await, ONLY_SERA);
}

/// The same for a scene memory, also when none of its messages is left.
#[tokio::test]
async fn a_scene_memory_saved_after_a_delete_stays_from_who_missed_it() {
    for (all, from_first) in [(false, false), (true, false), (false, true)] {
        let m = Missed::new().await;
        let (g, chat) = (&m.g, m.g.chat);
        let last = if from_first {
            say_in(g, chat, "op-kc-say003", "Ann is back.").await
        } else {
            m.gap
        };
        let first = if from_first { m.gap } else { m.there };
        let body = json!({"op_id": "op-kc-scene1", "range": {"first": first, "last": last}});
        let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
        let id = job["id"].as_i64().unwrap();
        g.finished(id).await;
        delete(g, m.gap).await;
        if all {
            delete(g, m.there).await;
        }
        let body = json!({"op_id": "op-kc-save01", "content": "BELL-TEXT", "changed_ok": true});
        let saved = ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
        let left = match (all, from_first) {
            (true, _) => json!([]),
            (_, false) => json!([{"first": m.there, "last": m.there}]),
            (_, true) => json!([{"first": last, "last": last}]),
        };
        assert_eq!(saved["memory"]["ranges"], left);
        say_in(g, chat, "op-kc-say004", "Dawn.").await;
        assert_eq!(m.told("BELL-TEXT").await, ONLY_SERA, "{all} {from_first}");
        let copy = json!({"op_id": "op-kc-dup001"});
        let copy = ok(g, &format!("/api/chats/{chat}/duplicate"), copy).await["chat_id"]
            .as_i64()
            .unwrap();
        assert!(!m.told_in(copy, m.ann, "BELL-TEXT").await);
        assert!(m.told_in(copy, m.sera, "BELL-TEXT").await);
    }
}

/// A range cut after a delete leaves the text as it was, so it still tells of
/// the deleted message (#1085). Ann keeps it if she was there for that one.
#[tokio::test]
async fn a_memory_cut_short_after_a_delete_stays_from_who_missed_it() {
    for ann_was_there in [false, true] {
        let m = Missed::new().await;
        let (g, chat) = (&m.g, m.g.chat);
        let (first, last) = if ann_was_there {
            let back = say_in(g, chat, "op-ks-say003", "Ann is back.").await;
            (
                back,
                say_in(g, chat, "op-ks-say004", "Hoist the sail.").await,
            )
        } else {
            (m.there, m.gap)
        };
        m.knows("op-ks-mem005", "present").await;
        let body = json!({"op_id": "op-ks-scene1", "range": {"first": first, "last": last}});
        let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
        let id = job["id"].as_i64().unwrap();
        g.finished(id).await;
        let body = json!({"op_id": "op-ks-save01", "content": "THE-SCENE"});
        let saved = ok(g, &format!("/api/memory/drafts/{id}/save"), body).await["memory"].clone();
        let expected = [ann_was_there, true];
        assert_eq!(m.told("THE-SCENE").await, expected, "before the delete");
        delete(g, last).await;
        say_in(g, chat, "op-ks-say005", "Dawn.").await;

        let body = json!({"op_id": "op-ks-upd001", "base_rev": saved["rev"],
            "ranges": [{"first": first, "last": first}]});
        ok(
            g,
            &format!("/api/memory/entries/{}/update", saved["id"]),
            body,
        )
        .await;

        assert_eq!(m.told("THE-SCENE").await, expected, "after the cut");
    }
}

/// What one text tells of beside the branch says nothing about another: a
/// memory of a deleted message Ann saw does not take the summary from her.
#[tokio::test]
async fn a_memory_of_a_deleted_message_leaves_the_summary_alone() {
    let g = setup(&["TEXT"], 1).await;
    let chat = g.chat;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let who = || json!({"character_id": ann});
    member(&g, chat, "", "op-kn-mem001", who()).await;
    let seen = say_in(&g, chat, "op-kn-say001", "Hello Ann.").await;
    let body = json!({"op_id": "op-kn-scene1", "range": {"first": seen, "last": seen}});
    let job = ok(&g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    delete(&g, seen).await;
    member(&g, chat, "/remove", "op-kn-mem002", who()).await;
    let gap = say_in(&g, chat, "op-kn-say002", "While away.").await;
    member(&g, chat, "", "op-kn-mem003", who()).await;
    say_in(&g, chat, "op-kn-say003", "Ann is back.").await;
    let set = json!({"character_id": ann, "history": "summary"});
    member(&g, chat, "/update", "op-kn-mem004", set).await;
    save_summary(&g, "op-kn-sum001", 0, "THE-SUMMARY", gap).await;

    let body = json!({"op_id": "op-kn-save01", "content": "HELLO-SCENE", "changed_ok": true});
    ok(&g, &format!("/api/memory/drafts/{id}/save"), body).await;
    let p = preview_for(&g, chat, ann).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("HELLO-SCENE"), "{prompt}");
    assert!(prompt.contains("THE-SUMMARY"), "{prompt}");
}

/// Of two limited members, the one who saw the deleted message keeps the
/// summary that is saved again.
#[tokio::test]
async fn a_limited_member_who_saw_the_deleted_message_keeps_the_summary() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    say_in(g, chat, "op-kn-say001", "Ann is back.").await;
    let bo = named_character(&g.h.store, g.me, "Bo", "A cook.").await;
    member(g, chat, "", "op-kn-mem001", json!({"character_id": bo})).await;
    let set = json!({"character_id": bo, "history": "summary"});
    member(g, chat, "/update", "op-kn-mem002", set).await;
    let last = say_in(g, chat, "op-kn-say002", "Bo, the pot is hot.").await;
    let rev = save_summary(g, "op-kn-sum001", 0, "POT-SUMMARY", last).await;
    delete(g, last).await;
    save_summary(g, "op-kn-sum002", rev, "POT-SUMMARY", last).await;
    say_in(g, chat, "op-kn-say003", "Dawn.").await;
    assert!(m.told_in(chat, bo, "POT-SUMMARY").await);
    assert!(!m.told_in(chat, m.ann, "POT-SUMMARY").await);
}

/// A text saved by hand after Clear can be the old one with changes, so it
/// stays from who missed a deleted message, also when none of the messages it
/// covered is left (#1054).
#[tokio::test]
async fn a_summary_started_over_by_hand_stays_from_who_missed_a_deleted_message() {
    // The second has a note from an earlier save already.
    for saved_between in [false, true] {
        let m = Missed::new().await;
        let (g, chat) = (&m.g, m.g.chat);
        let greeting = chat_view(g, chat).await["messages"][0]["id"]
            .as_i64()
            .unwrap();
        let mut rev = save_summary(g, "op-kc-sum001", 0, "OLD-SUMMARY", m.gap).await;
        let mut end = m.gap;
        delete(g, m.gap).await;
        if saved_between {
            rev = save_summary(g, "op-kc-sum002", rev, "OLD-SUMMARY", m.gap).await;
            end = m.there;
        }
        delete(g, m.there).await;
        delete(g, greeting).await;
        say_in(g, chat, "op-kc-say003", "Dawn.").await;
        let clear = json!({"op_id": "op-kc-clear1", "base_rev": rev});
        ok(g, &format!("/api/chats/{chat}/summary/clear"), clear).await;
        save_summary(g, "op-kc-sum003", rev + 1, "NEW-SUMMARY", end).await;
        assert_eq!(m.told("NEW-SUMMARY").await, ONLY_SERA, "{saved_between}");
    }
}

pub(super) async fn copy_upto(g: &Gen, op: &str, upto: i64) -> i64 {
    let path = format!("/api/chats/{}/duplicate", g.chat);
    let copy = ok(g, &path, json!({"op_id": op, "upto": upto})).await;
    copy["chat_id"].as_i64().unwrap()
}

/// How many messages a chat shows, and whether any of it has the text.
async fn shows(g: &Gen, chat: i64, text: &str) -> (usize, bool) {
    let view = chat_view(g, chat).await;
    let messages = view["messages"].as_array().unwrap().len();
    (messages, view.to_string().contains(text))
}

/// A copy up to a message knows who missed a deleted one, as the chat does
/// (#1059).
#[tokio::test]
async fn copy_up_to_a_message_keeps_deleted_ones_from_who_missed_them() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].as_i64().unwrap();
    let greeting = view["messages"][0]["id"].as_i64().unwrap();
    let before = say_in(&g, chat, "op-kp-say001", "The map is under the floor.").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    member(&g, chat, "", "op-kp-mem001", json!({"character_id": ann})).await;
    let there = say_in(&g, chat, "op-kp-say002", "Welcome aboard.").await;
    let body = json!({"op_id": "op-kp-book01", "name": "Scenes", "scope": format!("chat:{chat}")});
    let book = ok(&g, "/api/memory/books", body).await["id"]
        .as_i64()
        .unwrap();
    memory_of(&g, book, "op-kp-note01", "MAP-SCENE", greeting, there).await;
    save_summary(&g, "op-kp-sum001", 0, "MAP-SUMMARY", there).await;
    delete(&g, greeting).await;
    delete(&g, before).await;
    for (n, (history, hers)) in [("present", false), ("all", true)].into_iter().enumerate() {
        let set = json!({"character_id": ann, "history": history});
        member(&g, chat, "/update", &format!("op-kp-set{n:03}"), set).await;
        let copy = copy_upto(&g, &format!("op-kp-copy{n:02}"), there).await;
        assert_eq!(shows(&g, copy, "under the floor").await, (1, false));
        for (place, c) in [("chat", chat), ("copy", copy)] {
            for (who, expected) in [(ann, hers), (sera, true)] {
                let p = preview_for(&g, c, who).await;
                let prompt = p["prompt"].as_str().unwrap();
                for text in ["MAP-SCENE", "MAP-SUMMARY"] {
                    let why = format!("{text} in the {place}, {history}, for {who}");
                    assert_eq!(prompt.contains(text), expected, "{why}");
                }
                assert!(!prompt.contains("under the floor"), "{place}");
            }
        }
    }
}

/// The same when the deleted message was the last one, so that the next one
/// does not follow it, and when it is back since, on a branch of its own.
#[tokio::test]
async fn copy_up_to_a_message_keeps_those_deleted_from_the_end_from_who_missed_them() {
    for restored in [false, true] {
        let m = Missed::new().await;
        let (g, chat) = (&m.g, m.g.chat);
        let body = json!({"op_id": "op-kc-scene1", "range": {"first": m.there, "last": m.gap}});
        let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
        let id = job["id"].as_i64().unwrap();
        g.finished(id).await;
        let rev = save_summary(g, "op-kc-sum001", 0, "KEY-SUMMARY", m.gap).await;
        delete(g, m.gap).await;
        save_summary(g, "op-kc-sum002", rev, "KEY-SUMMARY", m.gap).await;
        let body = json!({"op_id": "op-kc-save01", "content": "KEY-SCENE", "changed_ok": true});
        ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
        let dawn = say_in(g, chat, "op-kc-say003", "Dawn.").await;
        if restored {
            let back = json!({"op_id": "op-kc-undel1", "ids": [m.gap]});
            ok(g, &format!("/api/chats/{chat}/messages/restore"), back).await;
        }
        for (op, upto, messages) in [("op-kc-copy01", dawn, 3), ("op-kc-copy02", m.there, 2)] {
            let copy = copy_upto(g, op, upto).await;
            assert_eq!(shows(g, copy, "in the bell").await, (messages, false));
            let view = chat_view(g, copy).await;
            for message in view["messages"].as_array().unwrap() {
                assert_eq!(message["siblings"], 1, "{message}");
            }
            for text in ["KEY-SUMMARY", "KEY-SCENE"] {
                assert_eq!(m.told(text).await, ONLY_SERA, "{text}: chat");
                let why = format!("{text}, {op}, restored: {restored}");
                assert!(!m.told_in(copy, m.ann, text).await, "{why}");
                assert!(m.told_in(copy, m.sera, text).await, "{why}");
            }
        }
    }
}

/// A memory that ends at a message deleted from the end is not used in the
/// chat any more, and a copy must not cut it to what is left.
#[tokio::test]
async fn copy_leaves_a_memory_behind_that_ends_beside_the_branch() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let body = json!({"op_id": "op-kc-book01", "name": "Scenes", "scope": format!("chat:{chat}")});
    let book = ok(g, "/api/memory/books", body).await["id"]
        .as_i64()
        .unwrap();
    memory_of(g, book, "op-kc-note01", "BELL-SCENE", m.there, m.gap).await;
    delete(g, m.gap).await;
    let dawn = say_in(g, chat, "op-kc-say003", "Dawn.").await;
    assert_eq!(m.told("BELL-SCENE").await, [false, false]);
    for (op, upto) in [("op-kc-copy01", dawn), ("op-kc-copy02", m.there)] {
        let copy = copy_upto(g, op, upto).await;
        for who in [m.ann, m.sera] {
            assert!(!m.told_in(copy, who, "BELL-SCENE").await, "{op}");
        }
    }
}

/// The same for a scene memory with none of its messages left, in a copy up to
/// the last message that is left, and in one of another branch, which does not
/// get the messages between it and the deleted ones (#1165).
#[tokio::test]
async fn copy_keeps_a_memory_without_messages_from_who_missed_a_deleted_one() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let body = json!({"op_id": "op-kc-scene1", "range": {"first": m.gap, "last": m.gap}});
    let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    delete(g, m.gap).await;
    let body = json!({"op_id": "op-kc-save01", "content": "KEY-SCENE", "changed_ok": true});
    let saved = ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
    assert_eq!(saved["memory"]["ranges"], json!([]));
    assert_eq!(m.told("KEY-SCENE").await, ONLY_SERA);
    let greeting = chat_view(g, chat).await["messages"][0]["id"]
        .as_i64()
        .unwrap();
    let other = json!({"op_id": "op-kc-other1", "text": "Instead.", "parent_id": greeting});
    let other = ok(g, &format!("/api/chats/{chat}/messages"), other).await["message"]["id"]
        .as_i64()
        .unwrap();
    for (op, upto) in [("op-kc-copy01", m.there), ("op-kc-copy02", other)] {
        let copy = copy_upto(g, op, upto).await;
        assert!(!m.told_in(copy, m.ann, "KEY-SCENE").await, "{op}");
        assert!(m.told_in(copy, m.sera, "KEY-SCENE").await, "{op}");
    }
    let copy = copy_upto(g, "op-kc-copy03", greeting).await;
    for who in [m.ann, m.sera] {
        assert!(!m.told_in(copy, who, "KEY-SCENE").await);
    }
}

/// A memory it was made from can be gone for good before the draft is saved
/// (#1086).
#[tokio::test]
async fn a_combined_memory_stays_from_who_missed_what_a_purged_source_told_of() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let body = json!({"op_id": "op-kc-scene1", "range": {"first": m.there, "last": m.gap}});
    let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    delete(g, m.gap).await;
    let body = json!({"op_id": "op-kc-save01", "content": "KEY-SCENE", "changed_ok": true});
    let scene = &ok(g, &format!("/api/memory/drafts/{id}/save"), body).await["memory"];
    let (id, book) = (&scene["id"], scene["book_id"].as_i64().unwrap());
    let dawn = say_in(g, chat, "op-kc-say003", "Dawn.").await;
    let path = format!("/api/memory/books/{book}/memories");
    let body = json!({"op_id": "op-kc-note01", "content": "DAWN-SCENE",
                      "ranges": [{"first": dawn, "last": dawn}]});
    let second = ok(g, &path, body).await["id"].as_i64().unwrap();
    let both = [id.as_i64().unwrap(), second];
    let arc = super::memory_combine::combined(g, "op-kc-arc001", book, &both).await;

    let body = json!({"op_id": "op-kc-del001", "kind": "memory", "id": id,
                      "base_rev": scene["rev"]});
    ok(g, "/api/trash/delete", body).await;
    let body = json!({"op_id": "op-kc-pur001", "kind": "memory", "id": id});
    ok(g, "/api/trash/purge", body).await;
    let body = json!({"op_id": "op-kc-save02", "content": "KEY-ARC", "changed_ok": true});
    let saved = ok(g, &format!("/api/memory/drafts/{arc}/save"), body).await;
    assert_eq!(saved["memory"]["content"], "KEY-ARC");
    assert_eq!(m.told("KEY-ARC").await, ONLY_SERA);
}

/// The same for a combined memory that covers an early message. Where the
/// member gets what it was made from instead, or the copy does, that goes by
/// its own rule (#1238).
#[tokio::test]
async fn copy_keeps_a_combined_memory_from_who_missed_a_deleted_one() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let greeting = chat_view(g, chat).await["messages"][0]["id"]
        .as_i64()
        .unwrap();
    let body = json!({"op_id": "op-kc-scene1", "range": {"first": m.gap, "last": m.gap}});
    let job = ok(g, &format!("/api/chats/{chat}/memory/drafts"), body).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    delete(g, m.gap).await;
    let body = json!({"op_id": "op-kc-save01", "content": "KEY-SCENE", "changed_ok": true});
    let saved = ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
    let (late, book) = (&saved["memory"]["id"], &saved["memory"]["book_id"]);
    let book = book.as_i64().unwrap();
    let path = format!("/api/memory/books/{book}/memories");
    let body = json!({"op_id": "op-kc-note01", "content": "HELLO-SCENE",
                      "ranges": [{"first": greeting, "last": greeting}]});
    let early = ok(g, &path, body).await["id"].as_i64().unwrap();
    let late = late.as_i64().unwrap();
    let arc = super::memory_combine::combined(g, "op-kc-arc001", book, &[early, late]).await;
    let body = json!({"op_id": "op-kc-save02", "content": "KEY-ARC"});
    ok(g, &format!("/api/memory/drafts/{arc}/save"), body).await;
    assert_eq!(m.told("KEY-ARC").await, ONLY_SERA);
    assert_eq!(m.told("HELLO-SCENE").await, [true, false]);

    let other = json!({"op_id": "op-kc-other1", "text": "Instead.", "parent_id": greeting});
    let other = ok(g, &format!("/api/chats/{chat}/messages"), other).await["message"]["id"]
        .as_i64()
        .unwrap();
    for (op, upto) in [("op-kc-copy01", m.there), ("op-kc-copy02", other)] {
        let copy = copy_upto(g, op, upto).await;
        for (text, ann, sera) in [("KEY-ARC", false, true), ("HELLO-SCENE", true, false)] {
            assert_eq!(m.told_in(copy, m.ann, text).await, ann, "{op}: {text}");
            assert_eq!(m.told_in(copy, m.sera, text).await, sera, "{op}: {text}");
        }
    }
    let copy = copy_upto(g, "op-kc-copy03", greeting).await;
    for who in [m.ann, m.sera] {
        assert!(!m.told_in(copy, who, "KEY-ARC").await);
        assert!(m.told_in(copy, who, "HELLO-SCENE").await);
    }
}

/// A tracker's state tells of everything up to its message.
#[tokio::test]
async fn copy_up_to_a_message_keeps_a_tracker_from_who_missed_a_deleted_one() {
    let m = Missed::new().await;
    let (g, chat) = (&m.g, m.g.chat);
    let dawn = say_in(g, chat, "op-kc-say003", "Dawn.").await;
    let fields = json!([{"name": "Key", "kind": "text"}]);
    let make = json!({"op_id": "op-kc-track1", "name": "Scene", "fields": fields});
    let id = ok(g, "/api/trackers", make).await["id"].as_i64().unwrap();
    let path = format!("/api/chats/{chat}/trackers/{id}");
    let turn = json!({"op_id": "op-kc-track2", "on": true, "base_rev": 0});
    ok(g, &format!("{path}/turn"), turn).await;
    let edit = json!({"op_id": "op-kc-track3", "values": {"1": "BELL-KEY"}});
    ok(g, &format!("{path}/state"), edit).await;
    assert_eq!(m.told("BELL-KEY").await, ONLY_SERA);
    delete(g, m.gap).await;
    assert_eq!(m.told("BELL-KEY").await, ONLY_SERA);
    let copy = copy_upto(g, "op-kc-copy01", dawn).await;
    assert!(!m.told_in(copy, m.ann, "BELL-KEY").await);
    assert!(m.told_in(copy, m.sera, "BELL-KEY").await);
}

/// An entry about a topic tells of what its scenes covered, also once that is
/// deleted from the end of the chat or on another branch (#1060).
#[tokio::test]
async fn a_topic_stays_from_who_missed_a_message_off_the_branch() {
    for deleted in [true, false] {
        let m = Missed::new().await;
        let (g, chat) = (&m.g, m.g.chat);
        let scope = format!("chat:{chat}");
        for (n, (of, name)) in [(m.gap, "BELL-TOPIC"), (m.there, "ANN-TOPIC")]
            .into_iter()
            .enumerate()
        {
            let body =
                json!({"op_id": format!("op-kt-book{n:02}"), "name": "Scenes", "scope": scope});
            let book = ok(g, "/api/memory/books", body).await["id"]
                .as_i64()
                .unwrap();
            memory_of(g, book, &format!("op-kt-note{n:02}"), "A scene.", of, of).await;
            let body =
                json!({"op_id": format!("op-kt-topic{n}"), "book_id": book, "topic": "The bell"});
            let job = ok(g, &format!("/api/chats/{chat}/memory/topics"), body).await;
            let id = job["id"].as_i64().unwrap();
            g.finished(id).await;
            let body = json!({"op_id": format!("op-kt-save{n:02}"), "title": "The bell",
                              "content": name, "mode": "always"});
            ok(g, &format!("/api/memory/drafts/{id}/save"), body).await;
        }
        assert_eq!(m.told("BELL-TOPIC").await, ONLY_SERA, "control");
        if deleted {
            delete(g, m.gap).await;
        } else {
            super::memory_combine::go_to(g, "op-kt-go0001", m.there).await;
        }
        let dawn = say_in(g, chat, "op-kt-say003", "Dawn.").await;
        for (n, history) in ["present", "summary"].into_iter().enumerate() {
            m.knows(&format!("op-kt-set{n:03}"), history).await;
            let mut chats = vec![("chat", chat)];
            // One that ends before what was missed gets the topic as well.
            for (place, upto) in [("copy", dawn), ("early copy", m.there)] {
                let copy = copy_upto(g, &format!("op-kt-copy{n}{upto}"), upto).await;
                assert!(!shows(g, copy, "in the bell").await.1, "{place}");
                chats.push((place, copy));
            }
            for (place, c) in chats {
                for (who, bell) in [(m.ann, false), (m.sera, true)] {
                    let why = format!("{place}, {history}, deleted: {deleted}, for {who}");
                    assert_eq!(m.told_in(c, who, "BELL-TOPIC").await, bell, "{why}");
                    assert!(m.told_in(c, who, "ANN-TOPIC").await, "{why}");
                }
            }
        }
    }
}
