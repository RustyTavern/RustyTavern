// SPDX-License-Identifier: AGPL-3.0-or-later

//! Entries about a topic (MEM-06): what a new one and an update read, and
//! saving one as a draft of its own.

use super::memory_combine::{
    arc_of, ask, change, combine_path, go_to, id, memory, new_book, scene, trash, two_scenes,
    undo_path, untrash,
};
use super::memory_drafts::{
    cancel, draft_ids, drafts, ok, post, prompt, refused, rewrite, scripted, sent, set,
};
use super::*;

const OATH: &[&str] = &["They swore ", "an oath.\n"];
const TEXT: &str = "They swore an oath.";
const NOTHING: &[&str] = &["NOTHING."];

fn topics(g: &Gen) -> String {
    format!("/api/chats/{}/memory/topics", g.chat)
}

fn about(op: &str, book: i64) -> Value {
    json!({"op_id": op, "book_id": book, "topic": " The\noath ", "keywords": ["oath", "swear "]})
}

/// Asks for a new entry and waits until it is written.
async fn new_topic(g: &Gen, op: &str, book: i64) -> i64 {
    let job = ok(g, &topics(g), about(op, book)).await;
    g.finished(id(&job)).await;
    id(&job)
}

/// Asks for an update: the job, or null.
async fn ask_update(g: &Gen, op: &str, entry: i64) -> Value {
    let path = format!("{}/{entry}/update", topics(g));
    ok(g, &path, json!({"op_id": op})).await
}

async fn updated(g: &Gen, op: &str, entry: i64) -> i64 {
    let job = ask_update(g, op, entry).await;
    g.finished(id(&job)).await;
    id(&job)
}

fn save_path(draft: i64) -> String {
    format!("/api/memory/drafts/{draft}/save")
}

/// Saves a new entry with the text the model wrote.
async fn saved(g: &Gen, op: &str, draft: i64) -> i64 {
    let body = json!({"op_id": op, "title": "The oath", "content": TEXT, "keywords": ["oath"]});
    id(&ok(g, &save_path(draft), body).await["memory"])
}

/// Saves an update over what the entry is now.
async fn save_update(g: &Gen, op: &str, draft: i64, entry: i64, text: &str) -> Value {
    let rev = memory(g, entry).await["rev"].clone();
    let body = json!({"op_id": op, "content": text, "base_rev": rev});
    ok(g, &save_path(draft), body).await["memory"].clone()
}

fn read_from(m: &Value) -> Vec<(i64, i64)> {
    let list = m["made_from"].as_array().unwrap().iter();
    list.map(|f| (id(f), f["rev"].as_i64().unwrap())).collect()
}

#[tokio::test]
async fn a_topic_is_written_from_the_scenes_and_hides_nothing() {
    let g = setup(OATH, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let before = prompt(&g).await;
    let body = about("op-mt-start1", book);
    let job = ok(&g, &topics(&g), body.clone()).await;
    assert_eq!(
        (&job["owner"], &job["priority"], &job["label"]),
        (
            &json!("core:memory"),
            &json!(0),
            &json!("Writing about a topic from 2 memories")
        )
    );
    assert_eq!(ok(&g, &topics(&g), body).await["id"], job["id"], "a retry");
    let draft = id(&job);
    g.finished(draft).await;
    assert_eq!(g.fake.requests().len(), 1);
    let asked = sent(&g, 0);
    assert!(
        asked.contains("One: One text.\n\nTwo: Two text."),
        "{asked}"
    );
    assert!(asked.contains("between You and Seraphina"), "{asked}");
    assert!(asked.contains("about this topic: The oath\n"), "{asked}");
    assert!(!asked.contains("I am Rin."), "{asked}");

    let d = drafts(&g).await.remove(0);
    assert_eq!(
        (&d["title"], &d["content"], &d["keywords"], &d["range"]),
        (
            &json!("The oath"),
            &json!(TEXT),
            &json!(["oath", "swear"]),
            &Value::Null
        )
    );
    assert_eq!(
        d["topic"],
        json!({"name": "The oath", "entry_id": null, "left": 0, "nothing": false})
    );
    let body = json!({"op_id": "op-mt-save01", "title": " ", "content": TEXT});
    assert!(
        refused(&g, &save_path(draft), body)
            .await
            .contains("needs a title")
    );

    let body = json!({"op_id": "op-mt-save02", "title": "The oath", "content": TEXT,
                      "keywords": ["oath"]});
    let m = ok(&g, &save_path(draft), body.clone()).await;
    assert_eq!(ok(&g, &save_path(draft), body).await, m, "a retry");
    let m = &m["memory"];
    assert_eq!(
        (&m["kind"], &m["mode"], &m["source"], &m["book_id"]),
        (
            &json!("topic"),
            &json!("keyword"),
            &json!("generated"),
            &json!(book)
        )
    );
    assert_eq!(
        (&m["ranges"], &m["chat_id"], &m["stale"]),
        (&json!([]), &Value::Null, &json!(false))
    );
    assert_eq!(read_from(m), [(one, 1), (two, 1)]);
    assert!(drafts(&g).await.is_empty());

    assert_eq!(prompt(&g).await, before, "nobody spoke of it");
    g.say("op-mt-oath", "Remember the oath.").await;
    let p = prompt(&g).await;
    for text in [TEXT, "One text.", "Two text.", "The gate is shut."] {
        assert!(p.contains(text), "{text}: {p}");
    }
}

#[tokio::test]
async fn an_update_reads_the_entry_and_only_what_is_new() {
    let g = setup(OATH, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;

    // Switches, keywords and the order say nothing new.
    let more = json!({"keywords": ["x"], "order": 500});
    change(&g, "op-mt-edit01", one, more).await;
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    assert!(drafts(&g).await.is_empty());
    assert_eq!(g.fake.requests().len(), 1);

    let three = id(&scene(&g, book, "Three", Some((ids[1], ids[1]))).await);
    assert_eq!(memory(&g, entry).await["stale"], false);
    change(&g, "op-mt-edit02", two, json!({"content": "Two again."})).await;
    assert_eq!(memory(&g, entry).await["stale"], true);
    let draft = updated(&g, "op-mt-next01", entry).await;
    let asked = sent(&g, 1);
    assert!(
        asked.contains("The entry as it is now:\n\nThey swore an oath."),
        "{asked}"
    );
    assert!(
        asked.contains("Two: Two again.") && asked.contains("Three: Three text."),
        "{asked}"
    );
    assert!(!asked.contains("One text."), "read before: {asked}");
    assert_eq!(drafts(&g).await[0]["topic"]["entry_id"], entry);
    assert_eq!(memory(&g, entry).await["content"], TEXT, "a draft only");

    // Changed again before it is saved: that is left for the next update.
    change(&g, "op-mt-edit03", three, json!({"content": "Three B."})).await;
    let m = save_update(&g, "op-mt-save02", draft, entry, "Broken.").await;
    assert_eq!(
        (&m["content"], &m["title"], &m["keywords"], &m["source"]),
        (
            &json!("Broken."),
            &json!("The oath"),
            &json!(["oath"]),
            &json!("manual")
        )
    );
    assert_eq!(m["stale"], true);
    assert_eq!(read_from(&m), [(one, 1), (two, 2), (three, 1)]);
    let draft = updated(&g, "op-mt-next02", entry).await;
    let asked = sent(&g, 2);
    assert!(asked.contains("Three B.") && !asked.contains("Two again."));
    let m = save_update(&g, "op-mt-save03", draft, entry, TEXT).await;
    assert_eq!(
        (&m["stale"], &m["source"]),
        (&json!(false), &json!("generated"))
    );

    // Each update is a version. An older one knows only what it had read.
    let path = format!("/api/memory/entries/{entry}/versions");
    let (_, _, list) = send(&g.h.app, get(&path, None)).await;
    let texts: Vec<&Value> = list.as_array().unwrap().iter().collect();
    assert_eq!(texts.len(), 3);
    assert_eq!(texts[1]["content"], "Broken.");
    let first = texts[2]["rev"].clone();
    let body = json!({"op_id": "op-mt-rest01", "base_rev": m["rev"], "rev": first});
    let m = ok(&g, &format!("/api/memory/entries/{entry}/restore"), body).await;
    assert_eq!((&m["content"], &m["stale"]), (&json!(TEXT), &json!(true)));
    updated(&g, "op-mt-next03", entry).await;
    let asked = sent(&g, 3);
    assert!(asked.contains("Two again.") && asked.contains("Three B."));
    assert!(!asked.contains("One text."), "{asked}");
}

#[tokio::test]
async fn it_reads_the_scenes_in_use_on_this_branch() {
    let g = setup(OATH, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let off = id(&scene(&g, book, "Off", None).await);
    change(&g, "op-mt-off001", off, json!({"enabled": false})).await;
    let draft = new_topic(&g, "op-mt-start0", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    assert_eq!(read_from(&memory(&g, entry).await), [(one, 1), (two, 1)]);

    // Scenes an arc stands for are read as before; the arc and other
    // topics are not. A scene on another branch did not happen here.
    let arc = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    change(&g, "op-mt-edit01", two, json!({"content": "Two again."})).await;
    go_to(&g, "op-mt-go0001", ids[1]).await;
    assert_eq!(ask_update(&g, "op-mt-none02", entry).await, Value::Null);
    go_to(&g, "op-mt-go0002", ids[3]).await;
    updated(&g, "op-mt-next01", entry).await;
    let asked = sent(&g, 2);
    assert!(
        asked.contains("Two again.") && !asked.contains("ARC-1"),
        "{asked}"
    );

    // A topic is no part of the story, and stands for nothing.
    let said = refused(
        &g,
        &combine_path(&g),
        ask("op-mt-comb01", book, &[arc, entry]),
    )
    .await;
    assert!(said.contains("is about a topic"), "{said}");
    let body = json!({"op_id": "op-mt-undo01", "base_rev": memory(&g, entry).await["rev"]});
    let said = refused(&g, &undo_path(entry), body).await;
    assert!(said.contains("not made by combining"), "{said}");
    let body = json!({"op_id": "op-mt-rang01", "base_rev": memory(&g, entry).await["rev"],
                      "ranges": [{"first": ids[0], "last": ids[0]}]});
    let path = format!("/api/memory/entries/{entry}/update");
    assert!(refused(&g, &path, body).await.contains("covers no"));
    trash(&g, "op-mt-del001", entry).await;
    untrash(&g, "op-mt-back01", entry).await;
    let on = async |m| memory(&g, m).await["enabled"].clone();
    assert_eq!((on(entry).await, on(arc).await), (true.into(), true.into()));
    assert_eq!((on(one).await, on(two).await), (false.into(), false.into()));
}

#[tokio::test]
async fn an_entry_changed_since_is_not_written_over() {
    let g = setup(OATH, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    let three = id(&scene(&g, book, "Three", None).await);
    let first = updated(&g, "op-mt-next01", entry).await;
    let second = updated(&g, "op-mt-next02", entry).await;
    let four = id(&scene(&g, book, "Four", None).await);

    let path = save_path(first);
    let stale = json!({"op_id": "op-mt-save02", "content": "A.", "base_rev": 9});
    let (s, j) = post(&g, &path, stale).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["current"]["id"], entry, "{j}");
    let without = json!({"op_id": "op-mt-save03", "content": "A."});
    assert!(refused(&g, &path, without).await.contains("base_rev"));
    // A switch alone is no other text.
    change(&g, "op-mt-edit01", entry, json!({"mode": "always"})).await;
    let m = save_update(&g, "op-mt-save04", first, entry, "First.").await;
    assert_eq!(m["mode"], "always");

    // The second one was written from the text before that.
    let rev = m["rev"].clone();
    let body = json!({"op_id": "op-mt-save05", "content": "Second.", "base_rev": rev});
    let asked = ok(&g, &save_path(second), body).await;
    assert_eq!(
        (&asked["memory"], &asked["changed"]),
        (&Value::Null, &json!(true))
    );
    assert_eq!(memory(&g, entry).await["content"], "First.");
    // Seen and confirmed, but it changed once more.
    change(&g, "op-mt-edit02", entry, json!({"content": "Mine."})).await;
    let body = json!({"op_id": "op-mt-save06", "content": "Second.", "base_rev": rev,
                      "changed_ok": true});
    let (s, _) = post(&g, &save_path(second), body).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(memory(&g, entry).await["content"], "Mine.");
    // Written again it starts from what the entry says now.
    let next = rewrite(&g, "op-mt-again1", second).await;
    g.finished(next).await;
    let asked = sent(&g, 3);
    assert!(
        asked.contains("Mine.") && asked.contains("Four text."),
        "{asked}"
    );
    assert!(!asked.contains("Three text."), "{asked}");
    let m = save_update(&g, "op-mt-save07", next, entry, "Both.").await;
    assert_eq!(read_from(&m), [(one, 1), (two, 1), (three, 1), (four, 1)]);

    scene(&g, book, "Five", None).await;
    let last = updated(&g, "op-mt-next03", entry).await;
    trash(&g, "op-mt-del001", entry).await;
    let body = json!({"op_id": "op-mt-save08", "content": "x", "base_rev": 1});
    let said = refused(&g, &save_path(last), body).await;
    assert!(said.contains("restore it from the trash"), "{said}");
    assert_eq!(draft_ids(&g).await, [last]);
}

#[tokio::test]
async fn what_does_not_fit_is_left_for_the_next_update() {
    let g = setup(OATH, 1).await;
    let book = new_book(&g, "op-mt-book1", &format!("chat:{}", g.chat)).await;
    let said = refused(&g, &topics(&g), about("op-mt-start0", book)).await;
    assert!(said.contains("no scene memories"), "{said}");
    let mut long = Vec::new();
    for i in 0..5 {
        let m = id(&scene(&g, book, &format!("Long{i}"), None).await);
        let text = json!({"content": "many words ".repeat(120)});
        change(&g, &format!("op-mt-long{i}"), m, text).await;
        long.push(m);
    }
    set(&g, "op-mt-set01", "context_length", json!(2048)).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let d = drafts(&g).await.remove(0);
    let fit = d["sources"].as_array().unwrap().len();
    assert!((1..5).contains(&fit), "{d}");
    assert_eq!(d["topic"]["left"], 5 - fit);
    let asked = sent(&g, 0);
    assert!(
        asked.contains("Long0:") && !asked.contains("Long4:"),
        "{asked}"
    );
    let entry = saved(&g, "op-mt-save01", draft).await;
    let mut read = fit;
    for n in 0..5 {
        if read == 5 {
            break;
        }
        let draft = updated(&g, &format!("op-mt-next{n:02}"), entry).await;
        assert!(sent(&g, n + 1).contains(&format!("Long{read}:")));
        let d = drafts(&g).await.remove(0);
        read += d["sources"].as_array().unwrap().len();
        assert_eq!(d["topic"]["left"], 5 - read);
        save_update(&g, &format!("op-mt-more{n:02}"), draft, entry, TEXT).await;
    }
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    let all: Vec<i64> = read_from(&memory(&g, entry).await)
        .iter()
        .map(|f| f.0)
        .collect();
    assert_eq!(all, long);

    let text = json!({"content": "many words ".repeat(2000)});
    change(&g, "op-mt-huge01", long[0], text).await;
    let path = format!("{}/{entry}/update", topics(&g));
    let said = refused(&g, &path, json!({"op_id": "op-mt-huge02"})).await;
    assert!(said.contains("not even the first"), "{said}");
}

#[tokio::test]
async fn memories_without_the_topic_save_nothing_and_do_not_block_the_rest() {
    let g = scripted(&[NOTHING, NOTHING, OATH, NOTHING], 1).await;
    let book = new_book(&g, "op-mt-book1", &format!("chat:{}", g.chat)).await;
    for i in 0..3 {
        let m = id(&scene(&g, book, &format!("Long{i}"), None).await);
        let text = json!({"content": "many words ".repeat(300)});
        change(&g, &format!("op-mt-long{i}"), m, text).await;
    }
    set(&g, "op-mt-set01", "context_length", json!(2048)).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let d = drafts(&g).await.remove(0);
    assert_eq!(
        (&d["topic"]["nothing"], &d["topic"]["left"], &d["content"]),
        (&json!(true), &json!(2), &json!(""))
    );
    let body = json!({"op_id": "op-mt-save01", "title": "The oath", "content": "x"});
    let said = refused(&g, &save_path(draft), body).await;
    assert!(said.contains("nothing to save"), "{said}");

    let mut draft = draft;
    for n in 1..3 {
        let path = format!("/api/memory/drafts/{draft}/continue");
        let body = json!({"op_id": format!("op-mt-cont{n:02}")});
        let next = id(&ok(&g, &path, body.clone()).await);
        assert_eq!(id(&ok(&g, &path, body).await), next, "a retry");
        g.finished(next).await;
        assert!(sent(&g, n).contains(&format!("Long{n}:")));
        assert_eq!(draft_ids(&g).await, [next], "in place of the one before");
        draft = next;
    }
    let path = format!("/api/memory/drafts/{draft}/continue");
    let said = refused(&g, &path, json!({"op_id": "op-mt-cont09"})).await;
    assert!(said.contains("found nothing"), "{said}");
    let entry = saved(&g, "op-mt-save02", draft).await;
    assert_eq!(read_from(&memory(&g, entry).await).len(), 3);
    assert!(drafts(&g).await.is_empty(), "the empty ones are done with");
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);

    // An update that finds nothing leaves the entry as it is.
    scene(&g, book, "New", None).await;
    let before = memory(&g, entry).await;
    let draft = updated(&g, "op-mt-next01", entry).await;
    assert_eq!(drafts(&g).await[0]["topic"]["nothing"], true);
    let path = format!("/api/memory/drafts/{draft}/discard");
    ok(&g, &path, json!({"op_id": "op-mt-drop01"})).await;
    let after = memory(&g, entry).await;
    assert_eq!(after["content"], before["content"]);
    assert_eq!(read_from(&after).len(), 4, "it is known that it was read");
    let path = format!("/api/memory/entries/{entry}/versions");
    let (_, _, list) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "no new version");
    assert!(drafts(&g).await.is_empty());
}

#[tokio::test]
async fn a_stopped_update_changes_nothing() {
    let long: Vec<&str> = std::iter::once("Half").chain([" more"; 200]).collect();
    let g = scripted(&[OATH, &long], 20).await;
    let (_, book, ..) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    scene(&g, book, "Three", None).await;
    let before = memory(&g, entry).await;
    let job = id(&ask_update(&g, "op-mt-next01", entry).await);
    g.wait(job, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    cancel(&g, "op-mt-stop1", job).await;
    assert_eq!(memory(&g, entry).await, before);
    let d = drafts(&g).await.remove(0);
    assert!(d["content"].as_str().unwrap().starts_with("Half"), "{d}");
}

#[tokio::test]
async fn a_member_gets_no_topic_that_tells_of_what_they_missed() {
    let g = setup(OATH, 1).await;
    let (_, book, ..) = two_scenes(&g).await;
    let chat = g.chat;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"].clone();
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = async || chat_view(&g, chat).await["rev"].clone();
    let add = json!({"op_id": "op-mt-add001", "character_id": ann, "base_rev": rev().await});
    ok(&g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({"op_id": "op-mt-know01", "character_id": ann, "history": "present",
                       "base_rev": rev().await});
    ok(&g, &format!("/api/chats/{chat}/members/update"), knows).await;
    let after = id(&g.say("op-mt-say001", "Ann, welcome aboard.").await);
    g.say("op-mt-say002", "Remember the oath.").await;

    let draft = new_topic(&g, "op-mt-start1", book).await;
    let old = saved(&g, "op-mt-save01", draft).await;
    let own = new_book(&g, "op-mt-book2", &format!("chat:{chat}")).await;
    scene(&g, own, "Board", Some((after, after))).await;
    let draft = new_topic(&g, "op-mt-start2", own).await;
    let body = json!({"op_id": "op-mt-save02", "title": "Oath", "content": "ANN-KNOWS",
                      "keywords": ["oath"]});
    ok(&g, &save_path(draft), body).await;

    let for_whom = async |who: Value| {
        let body = json!({"kind": "new", "target": who});
        ok(&g, &format!("/api/chats/{chat}/prompt"), body).await
    };
    let p = for_whom(json!(ann)).await;
    let text = p["prompt"].as_str().unwrap();
    assert!(text.contains("ANN-KNOWS") && !text.contains(TEXT), "{p}");
    let out = p["memories_left_out"].as_array().unwrap();
    assert!(
        out.iter()
            .any(|m| m["memory_id"] == old && m["why"] == "not_there"),
        "{p}"
    );
    // Also once a scene it was written from is in the trash.
    let gone = read_from(&memory(&g, old).await)[1].0;
    trash(&g, "op-mt-del001", gone).await;
    let p = for_whom(json!(ann)).await;
    assert!(!p["prompt"].as_str().unwrap().contains(TEXT), "{p}");
    let p = for_whom(sera).await;
    let text = p["prompt"].as_str().unwrap();
    assert!(text.contains("ANN-KNOWS") && text.contains(TEXT), "{p}");
}

#[tokio::test]
async fn a_copy_of_the_chat_keeps_the_topic_and_what_it_read() {
    let g = setup(OATH, 1).await;
    let (_, book, one, _) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    saved(&g, "op-mt-save01", draft).await;
    // No other text, so the copy does not read it again.
    change(&g, "op-mt-edit01", one, json!({"keywords": ["x"]})).await;
    let path = format!("/api/chats/{}/duplicate", g.chat);
    let copy = ok(&g, &path, json!({"op_id": "op-mt-copy01"})).await["chat_id"].clone();
    let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{copy}/memory"), None)).await;
    let list = j[0]["memories"].as_array().unwrap();
    let topic = list.iter().find(|m| m["kind"] == "topic").unwrap();
    assert_eq!(read_from(topic), [(id(&list[0]), 1), (id(&list[1]), 1)]);
    let path = format!("/api/chats/{copy}/memory/topics/{}/update", id(topic));
    let none = ok(&g, &path, json!({"op_id": "op-mt-none01"})).await;
    assert_eq!(none, Value::Null);
}

#[tokio::test]
async fn one_user_cannot_reach_another_users_topic() {
    let g = setup(OATH, 1).await;
    let (_, book, ..) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    let body = json!({"op_id": "op-mt-chat2", "character_id": 1});
    let mine = ok(&g, "/api/chats", body).await["chat_id"].clone();
    g.h.store
        .write(Durability::Full, move |tx| {
            let bob = rt_store::users::create(tx, "bob", None, rt_store::users::Role::User)?
                .unwrap()
                .id;
            tx.execute("UPDATE memory_books SET user_id = ?1", [bob])?;
            tx.execute("UPDATE memory_entries SET user_id = ?1", [bob])?;
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    let path = format!("/api/chats/{mine}/memory/topics");
    for (path, body) in [
        (path.clone(), about("op-mt-spy01", book)),
        (
            format!("{path}/{entry}/update"),
            json!({"op_id": "op-mt-spy02"}),
        ),
    ] {
        let (s, j) = post(&g, &path, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
    }
}

/// Ann joined after the two scenes. The entry made of them is always on.
/// Returns her id, a message she was there for, the book, both scenes and the entry.
async fn late_ann(g: &Gen) -> (i64, i64, i64, i64, i64, i64) {
    let (_, book, one, two) = two_scenes(g).await;
    let chat = g.chat;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = async || chat_view(g, chat).await["rev"].clone();
    let add = json!({"op_id": "op-mt-add001", "character_id": ann, "base_rev": rev().await});
    ok(g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({"op_id": "op-mt-know01", "character_id": ann, "history": "present",
                       "base_rev": rev().await});
    ok(g, &format!("/api/chats/{chat}/members/update"), knows).await;
    let after = id(&g.say("op-mt-say001", "Ann, welcome aboard.").await);
    let draft = new_topic(g, "op-mt-start1", book).await;
    let entry = saved(g, "op-mt-save01", draft).await;
    change(g, "op-mt-always", entry, json!({"mode": "always"})).await;
    (ann, after, book, one, two, entry)
}

async fn tells(g: &Gen, chat: i64, who: i64, text: &str) -> bool {
    let body = json!({"kind": "new", "target": who});
    let p = ok(g, &format!("/api/chats/{chat}/prompt"), body).await;
    p["prompt"].as_str().unwrap().contains(text)
}

#[tokio::test]
async fn an_update_still_tells_of_what_a_scene_covered_before() {
    let g = setup(OATH, 1).await;
    let (ann, after, _, one, two, entry) = late_ann(&g).await;
    assert!(!tells(&g, g.chat, ann, TEXT).await, "control");
    for (n, m) in [one, two].into_iter().enumerate() {
        let more = json!({"content": format!("Now of the ship {n}."),
                          "ranges": [{"first": after, "last": after}]});
        change(&g, &format!("op-mt-narrow{n}"), m, more).await;
    }
    assert!(!tells(&g, g.chat, ann, TEXT).await, "control 2");
    let draft = updated(&g, "op-mt-next01", entry).await;
    let text = format!("{TEXT} And a ship.");
    save_update(&g, "op-mt-save02", draft, entry, &text).await;
    assert!(!tells(&g, g.chat, ann, TEXT).await);
}

#[tokio::test]
async fn an_entry_still_tells_of_a_scene_deleted_for_good() {
    let g = setup(OATH, 1).await;
    let (ann, _, _, one, two, _) = late_ann(&g).await;
    for m in [one, two] {
        trash(&g, &format!("op-mt-del{m:03}"), m).await;
    }
    assert!(!tells(&g, g.chat, ann, TEXT).await, "control");
    for m in [one, two] {
        let body = json!({"op_id": format!("op-mt-purge{m}"), "kind": "memory", "id": m});
        ok(&g, "/api/trash/purge", body).await;
    }
    assert!(!tells(&g, g.chat, ann, TEXT).await);
}

async fn copied(g: &Gen, op: &str, upto: Option<i64>) -> i64 {
    let body = json!({"op_id": op, "upto": upto});
    let path = format!("/api/chats/{}/duplicate", g.chat);
    ok(g, &path, body).await["chat_id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_copy_tells_of_a_scene_that_was_in_the_trash() {
    let g = setup(OATH, 1).await;
    let (ann, _, _, one, two, _) = late_ann(&g).await;
    let copy = copied(&g, "op-mt-copy01", None).await;
    assert!(!tells(&g, copy, ann, TEXT).await, "control");
    for m in [one, two] {
        trash(&g, &format!("op-mt-del{m:03}"), m).await;
    }
    assert!(!tells(&g, g.chat, ann, TEXT).await, "control 2");
    let copy = copied(&g, "op-mt-copy02", None).await;
    assert!(!tells(&g, copy, ann, TEXT).await);
}

#[tokio::test]
async fn a_copy_that_ends_inside_a_scene_tells_of_its_part() {
    let g = setup(OATH, 1).await;
    let (ann, after, ..) = late_ann(&g).await;
    let last = id(&g.say("op-mt-say002", "We sail.").await);
    let own = new_book(&g, "op-mt-book2", &format!("chat:{}", g.chat)).await;
    let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let first = j["messages"][0]["id"].as_i64().expect("first message");
    scene(&g, own, "Whole", Some((first, last))).await;
    let draft = new_topic(&g, "op-mt-start2", own).await;
    let body = json!({"op_id": "op-mt-save02", "title": "Whole", "content": "WHOLE-SECRET",
                      "mode": "always"});
    ok(&g, &save_path(draft), body).await;
    assert!(!tells(&g, g.chat, ann, "WHOLE-SECRET").await, "control");
    let copy = copied(&g, "op-mt-copy01", Some(after)).await;
    assert!(!tells(&g, copy, ann, "WHOLE-SECRET").await);
}

#[tokio::test]
async fn the_mark_goes_when_a_scene_is_changed_back() {
    let g = setup(OATH, 1).await;
    let (_, book, _, two) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    change(&g, "op-mt-edit01", two, json!({"content": "Typo."})).await;
    change(&g, "op-mt-edit02", two, json!({"content": "Two text."})).await;
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    assert_eq!(memory(&g, entry).await["stale"], false);
}

#[tokio::test]
async fn the_mark_stays_for_a_scene_on_another_branch() {
    let g = setup(OATH, 1).await;
    let (ids, book, _, two) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    go_to(&g, "op-mt-go0001", ids[1]).await;
    change(&g, "op-mt-edit01", two, json!({"content": "Else."})).await;
    assert_eq!(ask_update(&g, "op-mt-none01", entry).await, Value::Null);
    assert_eq!(memory(&g, entry).await["stale"], true);
    go_to(&g, "op-mt-go0002", ids[3]).await;
    assert_ne!(ask_update(&g, "op-mt-some01", entry).await, Value::Null);
}

#[tokio::test]
async fn a_scene_changed_while_off_marks_the_entry_once_it_is_on() {
    let g = setup(OATH, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    change(&g, "op-mt-edit01", two, json!({"enabled": false})).await;
    change(&g, "op-mt-edit02", two, json!({"content": "Else."})).await;
    change(&g, "op-mt-edit03", two, json!({"enabled": true})).await;
    assert_eq!(memory(&g, entry).await["stale"], true);
    // Out of use, and back in through an arc and the trash.
    trash(&g, "op-mt-del001", two).await;
    assert_eq!(memory(&g, entry).await["stale"], false);
    untrash(&g, "op-mt-back01", two).await;
    assert_eq!(memory(&g, entry).await["stale"], true);
    let arc = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    assert_eq!(memory(&g, entry).await["stale"], true);
    change(&g, "op-mt-edit04", arc, json!({"enabled": false})).await;
    assert_eq!(memory(&g, entry).await["stale"], false);
    change(&g, "op-mt-edit05", arc, json!({"enabled": true})).await;
    assert_ne!(ask_update(&g, "op-mt-some01", entry).await, Value::Null);
    assert_eq!(memory(&g, entry).await["stale"], true);
}

#[tokio::test]
async fn an_answer_stopped_after_nothing_is_no_verdict() {
    let long: Vec<&str> = std::iter::once("Nothing").chain([" came"; 200]).collect();
    let g = scripted(&[&long], 400).await;
    let (_, book, ..) = two_scenes(&g).await;
    let job = id(&ok(&g, &topics(&g), about("op-mt-start1", book)).await);
    g.wait(job, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    cancel(&g, "op-mt-stop1", job).await;
    let d = drafts(&g).await.remove(0);
    assert_eq!(d["topic"]["nothing"], false, "{d}");
}

#[tokio::test]
async fn what_an_update_found_nothing_in_is_not_read_again() {
    let g = scripted(&[OATH, NOTHING, NOTHING], 1).await;
    let (_, book, ..) = two_scenes(&g).await;
    let draft = new_topic(&g, "op-mt-start1", book).await;
    let entry = saved(&g, "op-mt-save01", draft).await;
    scene(&g, book, "Three", None).await;
    let draft = updated(&g, "op-mt-next01", entry).await;
    let path = format!("/api/memory/drafts/{draft}/discard");
    ok(&g, &path, json!({"op_id": "op-mt-drop01"})).await;
    assert_eq!(ask_update(&g, "op-mt-next02", entry).await, Value::Null);
}
