// SPDX-License-Identifier: AGPL-3.0-or-later

//! Combining memories into one of the next tier (MEM-07), and undoing it.

use super::memory_drafts::{
    TEXT, books, cancel, draft_ids, drafts, ok, post, prompt, refused, rewrite, save, scripted,
    sent, set, story,
};
use super::*;

const ARC: &[&str] = &[
    "Title: The way in\nKeywords: gate, key\n",
    "Memory: They got past the gate.",
];
const ARC_TEXT: &str = "They got past the gate.";

pub(super) async fn new_book(g: &Gen, op: &str, scope: &str) -> i64 {
    let body = json!({"op_id": op, "name": op, "scope": scope});
    ok(g, "/api/memory/books", body).await["id"]
        .as_i64()
        .unwrap()
}

/// A memory of the messages from `at.0` to `at.1`, by hand.
pub(super) async fn scene(g: &Gen, book: i64, title: &str, at: Option<(i64, i64)>) -> Value {
    let ranges: Vec<Value> = at
        .iter()
        .map(|(first, last)| json!({"first": first, "last": last}))
        .collect();
    let body = json!({
        "op_id": format!("op-mc-new-{title}"), "title": title,
        "content": format!("{title} text."), "ranges": ranges,
    });
    ok(g, &format!("/api/memory/books/{book}/memories"), body).await
}

pub(super) fn id(m: &Value) -> i64 {
    m["id"].as_i64().unwrap_or_else(|| panic!("no id: {m}"))
}

pub(super) fn combine_path(g: &Gen) -> String {
    format!("/api/chats/{}/memory/combine", g.chat)
}

pub(super) fn ask(op: &str, book: i64, memories: &[i64]) -> Value {
    json!({"op_id": op, "book_id": book, "memories": memories})
}

pub(super) async fn combined(g: &Gen, op: &str, book: i64, memories: &[i64]) -> i64 {
    let job = ok(g, &combine_path(g), ask(op, book, memories)).await;
    g.finished(id(&job)).await;
    id(&job)
}

pub(super) async fn memory(g: &Gen, id: i64) -> Value {
    let (s, _, j) = send(&g.h.app, get(&format!("/api/memory/entries/{id}"), None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

pub(super) async fn change(g: &Gen, op: &str, id: i64, more: Value) -> Value {
    let mut body = json!({"op_id": op, "base_rev": memory(g, id).await["rev"]});
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    ok(g, &format!("/api/memory/entries/{id}/update"), body).await
}

pub(super) async fn trash(g: &Gen, op: &str, id: i64) {
    let rev = memory(g, id).await["rev"].clone();
    let body = json!({"op_id": op, "kind": "memory", "id": id, "base_rev": rev});
    ok(g, "/api/trash/delete", body).await;
}

pub(super) fn undo_path(id: i64) -> String {
    format!("/api/memory/entries/{id}/uncombine")
}

/// The chat's own book with a memory of the first message and one of the
/// third, and the second between them covered by neither.
pub(super) async fn two_scenes(g: &Gen) -> (Vec<i64>, i64, i64, i64) {
    let ids = story(g).await;
    let book = new_book(g, "op-mc-book1", &format!("chat:{}", g.chat)).await;
    let one = id(&scene(g, book, "One", Some((ids[0], ids[0]))).await);
    let two = id(&scene(g, book, "Two", Some((ids[2], ids[2]))).await);
    (ids, book, one, two)
}

#[tokio::test]
async fn an_arc_stands_in_for_its_scenes_until_it_is_undone() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let off = id(&scene(&g, book, "Off", None).await);
    change(&g, "op-mc-off01", off, json!({"enabled": false})).await;

    // The order they are picked in does not matter.
    let body = ask("op-mc-start1", book, &[off, two, one]);
    let job = ok(&g, &combine_path(&g), body.clone()).await;
    assert_eq!(
        (&job["owner"], &job["priority"], &job["label"]),
        (
            &json!("core:memory"),
            &json!(0),
            &json!("Combining 3 memories")
        )
    );
    assert_eq!(ok(&g, &combine_path(&g), body).await["id"], job["id"]);
    let draft = id(&job);
    g.finished(draft).await;
    assert_eq!(g.fake.requests().len(), 1);
    let asked = sent(&g, 0);
    assert!(
        asked.contains("One: One text.\n\nTwo: Two text.\n\nOff: Off text."),
        "{asked}"
    );
    assert!(asked.contains("Above are memories of a story between You and Seraphina"));
    assert!(!asked.contains("I am Rin."), "{asked}");

    let d = drafts(&g).await.remove(0);
    assert_eq!(
        (&d["title"], &d["content"], &d["range"], &d["book_id"]),
        (
            &json!("The way in"),
            &json!(ARC_TEXT),
            &Value::Null,
            &json!(book)
        )
    );
    assert_eq!(d["sources"].as_array().unwrap().len(), 3);
    let before = prompt(&g).await;
    assert!(
        before.contains("One text.") && !before.contains(ARC_TEXT),
        "{before}"
    );

    let path = format!("/api/memory/drafts/{draft}/save");
    let body = json!({"op_id": "op-mc-save01", "title": "The way in", "content": ARC_TEXT});
    let answer = ok(&g, &path, body.clone()).await;
    assert_eq!(ok(&g, &path, body).await, answer, "a retry saves it once");
    let arc = &answer["memory"];
    assert_eq!(
        (&arc["tier"], &arc["source"], &arc["stale"], &arc["book_id"]),
        (&json!(2), &json!("generated"), &json!(false), &json!(book))
    );
    assert_eq!(
        arc["ranges"],
        json!([{"first": ids[0], "last": ids[0]}, {"first": ids[2], "last": ids[2]}])
    );
    assert_eq!(
        arc["made_from"],
        json!([
            {"id": one, "rev": 1, "turned_off": true},
            {"id": two, "rev": 1, "turned_off": true},
            {"id": off, "rev": 2, "turned_off": false},
        ])
    );
    let list = books(&g).await[0]["memories"].as_array().unwrap().clone();
    let on: Vec<(i64, bool)> = list
        .iter()
        .map(|m| (id(m), m["enabled"].as_bool().unwrap()))
        .collect();
    let arc = id(arc);
    assert_eq!(on, [(one, false), (two, false), (off, false), (arc, true)]);
    assert!(drafts(&g).await.is_empty());

    let p = prompt(&g).await;
    assert!(p.contains(ARC_TEXT) && !p.contains("One text."), "{p}");
    assert!(!p.contains("I am Rin.") && !p.contains("Use the key."));
    assert!(p.contains("The gate is shut."), "covered by neither: {p}");

    let stale = json!({"op_id": "op-mc-undo00", "base_rev": 9});
    assert_eq!(
        post(&g, &undo_path(arc), stale).await.0,
        StatusCode::CONFLICT
    );
    let body = json!({"op_id": "op-mc-undo01", "base_rev": 1});
    let back = ok(&g, &undo_path(arc), body.clone()).await;
    assert_eq!(ok(&g, &undo_path(arc), body).await, back, "a retry");
    let back: Vec<i64> = back.as_array().unwrap().iter().map(id).collect();
    assert_eq!(back, [one, two], "not the one that was off before");
    assert_eq!(memory(&g, off).await["enabled"], false);
    assert_eq!(prompt(&g).await, before);

    // Back from the trash it is off, so not both are in the prompt.
    let body = json!({"op_id": "op-mc-back01", "kind": "memory", "id": arc});
    ok(&g, "/api/trash/restore", body).await;
    assert_eq!(memory(&g, arc).await["enabled"], false);
    assert_eq!(prompt(&g).await, before);
}

#[tokio::test]
async fn arcs_combine_again_and_are_undone_from_the_top() {
    let g = scripted(&[ARC, &["Title: All\nMemory: All of it."]], 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let draft = combined(&g, "op-mc-start1", book, &[one, two]).await;
    // A second draft from the same memories, asked for before that is saved.
    let twin = combined(&g, "op-mc-start2", book, &[one, two]).await;
    let arc = id(&save(&g, "op-mc-save01", draft, json!({})).await["memory"]);
    let path = format!("/api/memory/drafts/{twin}/save");
    let body = json!({"op_id": "op-mc-save02", "content": "x"});
    let said = refused(&g, &path, body).await;
    assert!(said.contains("already part of"), "{said}");
    let again = ask("op-mc-start3", book, &[one, arc]);
    let said = refused(&g, &combine_path(&g), again).await;
    assert!(said.contains("already part of"), "{said}");

    let three = id(&scene(&g, book, "Three", Some((ids[1], ids[1]))).await);
    let draft = combined(&g, "op-mc-start4", book, &[arc, three]).await;
    let top = save(&g, "op-mc-save03", draft, json!({})).await["memory"].clone();
    assert_eq!(top["tier"], 3);
    assert_eq!(top["ranges"], json!([{"first": ids[0], "last": ids[2]}]));
    let body = json!({"op_id": "op-mc-undo01", "base_rev": memory(&g, arc).await["rev"]});
    let said = refused(&g, &undo_path(arc), body).await;
    assert!(said.contains("undo that one first"), "{said}");
    let body = json!({"op_id": "op-mc-undo02", "base_rev": memory(&g, one).await["rev"]});
    let said = refused(&g, &undo_path(one), body).await;
    assert!(said.contains("not made by combining"), "{said}");

    // An edit at the bottom marks everything above it, a switch does not.
    let stale = async |id| memory(&g, id).await["stale"].clone();
    change(&g, "op-mc-edit01", one, json!({"enabled": true})).await;
    change(&g, "op-mc-edit02", one, json!({"keywords": ["x"]})).await;
    assert_eq!(
        (stale(arc).await, stale(id(&top)).await),
        (false.into(), false.into())
    );
    change(&g, "op-mc-edit03", one, json!({"content": "Otherwise."})).await;
    assert_eq!(
        (stale(arc).await, stale(id(&top)).await),
        (true.into(), true.into())
    );
    assert_eq!(
        (stale(one).await, stale(three).await),
        (false.into(), false.into())
    );
    // So does bringing an earlier text back.
    change(&g, "op-mc-edit04", arc, json!({"content": "Checked."})).await;
    change(&g, "op-mc-edit05", id(&top), json!({"content": "Checked."})).await;
    assert_eq!(
        (stale(arc).await, stale(id(&top)).await),
        (false.into(), false.into())
    );
    let rev = memory(&g, one).await["rev"].clone();
    let body = json!({"op_id": "op-mc-rest01", "base_rev": rev, "rev": 1});
    ok(&g, &format!("/api/memory/entries/{one}/restore"), body).await;
    assert_eq!(
        (stale(arc).await, stale(id(&top)).await),
        (true.into(), true.into())
    );

    let body = json!({"op_id": "op-mc-undo03", "base_rev": memory(&g, id(&top)).await["rev"]});
    let back = ok(&g, &undo_path(id(&top)), body).await;
    let back: Vec<i64> = back.as_array().unwrap().iter().map(id).collect();
    assert_eq!(back, [arc, three]);
}

#[tokio::test]
async fn saving_asks_when_a_source_changed_and_marks_what_was_out_of_date() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let three = id(&scene(&g, book, "Three", None).await);
    let draft = combined(&g, "op-mc-start1", book, &[one, two, three]).await;
    // Switches and the order are no change to what the model read.
    change(
        &g,
        "op-mc-edit01",
        one,
        json!({"enabled": false, "order": 500}),
    )
    .await;
    let rev = g.message(ids[2]).await["rev"].clone();
    let body = json!({"op_id": "op-mc-msg01", "base_rev": rev, "text": "Break it."});
    ok(&g, &format!("/api/messages/{}/edit", ids[2]), body).await;
    trash(&g, "op-mc-del01", three).await;
    let asked = save(&g, "op-mc-save01", draft, json!({})).await;
    assert_eq!(
        (&asked["memory"], &asked["changed"]),
        (&Value::Null, &json!(true))
    );
    assert_eq!(memory(&g, two).await["enabled"], true, "nothing was saved");
    assert_eq!(draft_ids(&g).await, [draft]);

    // Written again it is about those that are left, and needs no question.
    let next = rewrite(&g, "op-mc-again1", draft).await;
    g.finished(next).await;
    assert_eq!(draft_ids(&g).await, [next]);
    assert!(!sent(&g, 1).contains("Three text."));
    let arc = save(&g, "op-mc-save02", next, json!({})).await["memory"].clone();
    assert_eq!(arc["stale"], true, "a source was out of date");
    assert_eq!(
        arc["made_from"],
        json!([
            {"id": two, "rev": 1, "turned_off": true},
            {"id": one, "rev": 2, "turned_off": false},
        ])
    );
}

#[tokio::test]
async fn a_changed_source_can_be_saved_anyway_but_not_none_at_all() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let draft = combined(&g, "op-mc-start1", book, &[one, two]).await;
    trash(&g, "op-mc-del01", one).await;
    let path = format!("/api/memory/drafts/{draft}/rewrite");
    let said = refused(&g, &path, json!({"op_id": "op-mc-again1"})).await;
    assert!(said.contains("fewer than two"), "{said}");
    trash(&g, "op-mc-del02", two).await;
    let path = format!("/api/memory/drafts/{draft}/save");
    let body = json!({"op_id": "op-mc-save01", "content": TEXT, "changed_ok": true});
    let said = refused(&g, &path, body).await;
    assert!(said.contains("discard this draft"), "{said}");
    let body = json!({"op_id": "op-mc-back01", "kind": "memory", "id": two});
    ok(&g, "/api/trash/restore", body).await;
    let anyway = json!({"changed_ok": true});
    let arc = save(&g, "op-mc-save02", draft, anyway).await["memory"].clone();
    // Its text tells of the one that is gone too, so it covers both.
    assert_eq!(
        arc["ranges"],
        json!([{"first": ids[0], "last": ids[0]}, {"first": ids[2], "last": ids[2]}])
    );
    assert_eq!(arc["stale"], true, "a source changed since it was read");
    assert_eq!(arc["source"], "manual", "the user's own text");
    assert_eq!(arc["made_from"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn memories_that_cannot_be_one_are_refused_before_anything_is_sent() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let path = combine_path(&g);
    let hers = new_book(&g, "op-mc-book2", "character:1").await;
    let far = id(&scene(&g, hers, "Far", None).await);
    // A chat beside this one, and a branch beside this one.
    let body = json!({"op_id": "op-mc-chat2", "character_id": 1});
    let other = ok(&g, "/api/chats", body).await["chat_id"].clone();
    let body = json!({"op_id": "op-mc-say02", "text": "Elsewhere."});
    let said = ok(&g, &format!("/api/chats/{other}/messages"), body).await;
    let there = id(&said["message"]);
    let away = id(&scene(&g, book, "Away", Some((there, there))).await);
    let path_head = format!("/api/chats/{}/head", g.chat);
    let body = json!({"op_id": "op-mc-head1", "message_id": ids[0], "exact": true});
    ok(&g, &path_head, body).await;
    let side = g.say("op-mc-side1", "Another way.").await["id"]
        .as_i64()
        .unwrap();
    let beside = id(&scene(&g, book, "Beside", Some((side, side))).await);
    for (n, (memories, why)) in [
        (vec![one], "at least two"),
        (vec![one, one], "at least two"),
        (vec![one, far], "pick memories of one book"),
        (vec![one, away], "different chats"),
        (vec![two, beside], "different branches"),
    ]
    .into_iter()
    .enumerate()
    {
        let said = refused(&g, &path, ask(&format!("op-mc-bad{n:03}"), book, &memories)).await;
        assert!(said.contains(why), "{why}: {said}");
    }

    // Too long together: says how many fit, and that many do.
    let mut long = Vec::new();
    for i in 0..5 {
        let m = scene(&g, hers, &format!("Long{i}"), None).await;
        let text = json!({"content": "many words ".repeat(120)});
        change(&g, &format!("op-mc-long{i}"), id(&m), text).await;
        long.push(id(&m));
    }
    set(&g, "op-mc-set01", "context_length", json!(2048)).await;
    let said = refused(&g, &path, ask("op-mc-long10", hers, &long)).await;
    assert!(said.contains("these 5 memories are too long"), "{said}");
    let fit: usize = said
        .split("only the first ")
        .nth(1)
        .and_then(|t| t.split(' ').next()?.parse().ok())
        .unwrap();
    assert!((2..5).contains(&fit), "{said}");
    refused(&g, &path, ask("op-mc-long11", hers, &long[..fit + 1])).await;
    assert!(g.fake.requests().is_empty());
    set(
        &g,
        "op-mc-set02",
        "memory_combine_prompt",
        json!("Only {{char}}'s side."),
    )
    .await;
    let draft = combined(&g, "op-mc-long12", hers, &long[..fit]).await;
    let asked = sent(&g, 0);
    assert!(asked.contains("Only Seraphina's side."), "{asked}");
    assert!(asked.contains("Title: a short name"), "{asked}");
    // It goes into the book of its sources, and covers what they do: nothing.
    let arc = save(&g, "op-mc-save01", draft, json!({})).await["memory"].clone();
    assert_eq!(
        (&arc["book_id"], &arc["ranges"], &arc["chat_id"]),
        (&json!(hers), &json!([]), &Value::Null)
    );
}

#[tokio::test]
async fn one_user_cannot_combine_or_undo_another_users_memories() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let draft = combined(&g, "op-mc-start1", book, &[one, two]).await;
    let arc = id(&save(&g, "op-mc-save01", draft, json!({})).await["memory"]);
    let body = json!({"op_id": "op-mc-chat2", "character_id": 1});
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
    let path = format!("/api/chats/{mine}/memory/combine");
    for (path, body) in [
        (path, ask("op-mc-spy01", book, &[one, two])),
        (
            undo_path(arc),
            json!({"op_id": "op-mc-spy02", "base_rev": 1}),
        ),
    ] {
        let (s, j) = post(&g, &path, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
    }
}

/// A combine that is stopped or cut off leaves the memories as they were.
#[tokio::test]
async fn a_stopped_combine_turns_nothing_off() {
    let long: Vec<&str> = std::iter::once("Half").chain([" more"; 200]).collect();
    let g = scripted(&[&long], 20).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let job = ok(
        &g,
        &combine_path(&g),
        ask("op-mc-start1", book, &[one, two]),
    )
    .await;
    g.wait(id(&job), |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    cancel(&g, "op-mc-stop1", id(&job)).await;
    assert_eq!(draft_ids(&g).await, [id(&job)]);
    for m in [one, two] {
        assert_eq!(memory(&g, m).await["enabled"], true);
    }
}

pub(super) async fn arc_of(g: &Gen, op: &str, book: i64, from: &[i64], text: &str) -> i64 {
    let draft = combined(g, &format!("op-mc-ask-{op}"), book, from).await;
    let body = json!({"content": text});
    id(&save(g, &format!("op-mc-arc-{op}"), draft, body).await["memory"])
}

pub(super) async fn undo(g: &Gen, op: &str, arc: i64) -> Vec<i64> {
    let body = json!({"op_id": op, "base_rev": memory(g, arc).await["rev"]});
    let on = ok(g, &undo_path(arc), body).await;
    on.as_array().unwrap().iter().map(id).collect()
}

pub(super) async fn untrash(g: &Gen, op: &str, id: i64) {
    let body = json!({"op_id": op, "kind": "memory", "id": id});
    ok(g, "/api/trash/restore", body).await;
}

/// Which of the texts these tests use are in the next prompt.
async fn has(g: &Gen) -> Vec<&'static str> {
    let p = prompt(g).await;
    let mut all = vec!["One text.", "Two text.", "Fact text.", "ARC-1", "ARC-2"];
    all.retain(|t| p.contains(t));
    all
}

pub(super) async fn go_to(g: &Gen, op: &str, message: i64) {
    let body = json!({"op_id": op, "message_id": message, "exact": true});
    ok(g, &format!("/api/chats/{}/head", g.chat), body).await;
}

/// Where an arc does not apply, what it was made from is used as if it had
/// not been combined, through every tier.
#[tokio::test]
async fn on_a_branch_without_its_end_an_arc_gives_way_to_its_sources() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    go_to(&g, "op-mc-go001", ids[1]).await;
    assert_eq!(has(&g).await, ["One text.", "Fact text."]);
    go_to(&g, "op-mc-go002", ids[3]).await;
    let low = arc_of(&g, "low", book, &[one, fact], "ARC-1").await;
    arc_of(&g, "top", book, &[low, two], "ARC-2").await;
    assert_eq!(has(&g).await, ["ARC-2"]);
    go_to(&g, "op-mc-go003", ids[1]).await;
    assert_eq!(has(&g).await, ["ARC-1"], "the lower one applies here");
    let p = prompt(&g).await;
    assert!(!p.contains("I am Rin.") && p.contains("The gate is shut."));

    // Before the first message none covers these any more; the fact stays.
    let greeting = g.message(ids[0]).await["parent_id"].as_i64().unwrap();
    go_to(&g, "op-mc-go004", greeting).await;
    assert_eq!(has(&g).await, ["Fact text."]);
}

#[tokio::test]
async fn deleting_the_last_covered_message_brings_the_other_sources_back() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    arc_of(&g, "one", book, &[one, two, fact], "ARC-1").await;
    let items: Vec<Value> = [
        json!({"id": ids[2], "base_rev": g.message(ids[2]).await["rev"]}),
        json!({"id": ids[3], "base_rev": g.message(ids[3]).await["rev"]}),
    ]
    .into();
    let body = json!({"op_id": "op-mc-del01", "items": items});
    ok(&g, &format!("/api/chats/{}/messages/delete", g.chat), body).await;
    g.say("op-mc-later", "Later.").await;
    assert_eq!(has(&g).await, ["One text.", "Fact text."]);
}

#[tokio::test]
async fn a_copy_without_the_arc_uses_its_sources() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    let low = arc_of(&g, "low", book, &[one, two], "ARC-1").await;
    arc_of(&g, "top", book, &[low, fact], "ARC-2").await;
    let mut n = 0;
    let mut copied = async |upto: i64| -> Vec<(String, bool)> {
        n += 1;
        let body = json!({"op_id": format!("op-mc-copy{n}"), "upto": upto});
        let path = format!("/api/chats/{}/duplicate", g.chat);
        let copy = ok(&g, &path, body).await["chat_id"].clone();
        let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{copy}/memory"), None)).await;
        let list = j[0]["memories"].as_array().unwrap().iter();
        list.map(|m| {
            let text = m["content"].as_str().unwrap().to_string();
            (text, m["enabled"].as_bool().unwrap())
        })
        .collect()
    };
    let on = |t: &str| (t.to_string(), true);
    let off = |t: &str| (t.to_string(), false);
    assert_eq!(copied(ids[1]).await, [on("One text."), on("Fact text.")]);
    assert_eq!(
        copied(ids[3]).await,
        [
            off("One text."),
            off("Two text."),
            off("ARC-1"),
            off("Fact text."),
            on("ARC-2")
        ]
    );
}

/// The trash never puts an arc and what it stands for in the prompt
/// together, and never leaves both out.
#[tokio::test]
async fn an_arc_in_and_out_of_the_trash_is_used_or_its_sources_are() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let first = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    trash(&g, "op-mc-del01", first).await;
    assert_eq!(has(&g).await, ["One text.", "Two text."], "as with undo");
    untrash(&g, "op-mc-back1", first).await;
    assert_eq!(has(&g).await, ["ARC-1"], "and the other way around");

    // Another arc of the same memories stands when the first comes back.
    trash(&g, "op-mc-del02", first).await;
    let second = arc_of(&g, "two", book, &[one, two], "ARC-2").await;
    untrash(&g, "op-mc-back2", first).await;
    assert_eq!(has(&g).await, ["ARC-2"]);
    assert_eq!(undo(&g, "op-mc-undo1", first).await, [0; 0]);
    assert_eq!(has(&g).await, ["ARC-2"]);

    // A source that is in the trash meanwhile comes back turned on.
    trash(&g, "op-mc-del03", one).await;
    assert_eq!(undo(&g, "op-mc-undo2", second).await, [two]);
    untrash(&g, "op-mc-back3", one).await;
    assert_eq!(has(&g).await, ["One text.", "Two text."]);

    // Part of another one, it cannot go alone.
    let low = arc_of(&g, "low", book, &[one, two], "ARC-1").await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    arc_of(&g, "top", book, &[low, fact], "ARC-2").await;
    let rev = memory(&g, low).await["rev"].clone();
    let body = json!({"op_id": "op-mc-del04", "kind": "memory", "id": low, "base_rev": rev});
    let said = refused(&g, "/api/trash/delete", body).await;
    assert!(said.contains("undo that one first"), "{said}");
    assert_eq!(has(&g).await, ["ARC-2"]);
}

/// An arc that is off stands for nothing, so it keeps no source off.
#[tokio::test]
async fn an_arc_that_is_off_does_not_hold_back_the_sources() {
    for undone in [true, false] {
        let g = setup(ARC, 1).await;
        let (_, book, one, two) = two_scenes(&g).await;
        let first = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
        trash(&g, "op-mc-del01", first).await;
        let second = arc_of(&g, "two", book, &[one, two], "ARC-2").await;
        untrash(&g, "op-mc-back1", first).await;
        assert_eq!(has(&g).await, ["ARC-2"]);
        if undone {
            assert_eq!(undo(&g, "op-mc-undo1", second).await, [one, two]);
            assert_eq!(has(&g).await, ["One text.", "Two text."]);
            continue;
        }
        trash(&g, "op-mc-del02", second).await;
        assert_eq!(has(&g).await, ["One text.", "Two text."]);
        untrash(&g, "op-mc-back2", second).await;
        assert_eq!(has(&g).await, ["ARC-2"], "as it was before the delete");
        // Off by hand, it goes without a change to what is in the prompt.
        change(&g, "op-mc-off01", second, json!({"enabled": false})).await;
        trash(&g, "op-mc-del03", second).await;
        assert_eq!(has(&g).await, [""; 0]);
    }
}

#[tokio::test]
async fn arcs_of_two_tiers_come_back_from_the_trash_in_any_order() {
    for top_first in [true, false] {
        let g = setup(ARC, 1).await;
        let (_, book, one, two) = two_scenes(&g).await;
        let fact = id(&scene(&g, book, "Fact", None).await);
        let low = arc_of(&g, "low", book, &[one, two], "ARC-1").await;
        let top = arc_of(&g, "top", book, &[low, fact], "ARC-2").await;
        trash(&g, "op-mc-del01", top).await;
        trash(&g, "op-mc-del02", low).await;
        let scenes = ["One text.", "Two text.", "Fact text."];
        assert_eq!(has(&g).await, scenes);
        if top_first {
            untrash(&g, "op-mc-back1", top).await;
            assert_eq!(has(&g).await, scenes, "it comes back turned off");
            untrash(&g, "op-mc-back2", low).await;
            assert_eq!(has(&g).await, ["Fact text.", "ARC-1"]);
        } else {
            untrash(&g, "op-mc-back1", low).await;
            assert_eq!(has(&g).await, ["Fact text.", "ARC-1"]);
            untrash(&g, "op-mc-back2", top).await;
            assert_eq!(has(&g).await, ["ARC-2"]);
        }
    }
}

/// The scenes under the lower arc can be in another arc by then.
#[tokio::test]
async fn a_top_arc_stays_off_when_another_arc_tells_of_its_scenes() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    let low = arc_of(&g, "low", book, &[one, two], "LOW").await;
    let top = arc_of(&g, "top", book, &[low, fact], "ARC-1").await;
    trash(&g, "op-mc-del01", top).await;
    trash(&g, "op-mc-del02", low).await;
    arc_of(&g, "new", book, &[one, two], "ARC-2").await;
    untrash(&g, "op-mc-back1", low).await;
    untrash(&g, "op-mc-back2", top).await;
    assert_eq!(has(&g).await, ["Fact text.", "ARC-2"]);
}

/// A deleted message a source ends at still decides on which branch the arc
/// applies.
#[tokio::test]
async fn an_arc_covers_a_deleted_last_message() {
    let g = setup(ARC, 1).await;
    let (ids, book, one, two) = two_scenes(&g).await;
    let rev = g.message(ids[2]).await["rev"].clone();
    let body = json!({"op_id": "op-mc-del01", "items": [{"id": ids[2], "base_rev": rev}]});
    ok(&g, &format!("/api/chats/{}/messages/delete", g.chat), body).await;
    assert_eq!(has(&g).await, ["One text.", "Two text."]);
    arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    assert_eq!(has(&g).await, ["ARC-1"]);
    go_to(&g, "op-mc-go001", ids[1]).await;
    assert_eq!(has(&g).await, ["One text."]);
}

async fn book_of(g: &Gen, id: i64) -> i64 {
    memory(g, id).await["book_id"].as_i64().unwrap()
}

async fn move_to(g: &Gen, op: &str, id: i64, book: i64) -> Value {
    change(g, op, id, json!({"book_id": book})).await
}

/// Two tiers in the chat's book: `[one, two, fact, low, top]`.
async fn two_tiers(g: &Gen) -> (Vec<i64>, i64, [i64; 5]) {
    let (ids, book, one, two) = two_scenes(g).await;
    let fact = id(&scene(g, book, "Fact", None).await);
    let low = arc_of(g, "low", book, &[one, two], "ARC-1").await;
    let top = arc_of(g, "top", book, &[low, fact], "ARC-2").await;
    (ids, book, [one, two, fact, low, top])
}

/// #869: what an arc stands for goes with it, or it could not give way.
#[tokio::test]
async fn an_arc_takes_its_sources_along_to_another_book() {
    let g = setup(ARC, 1).await;
    let (ids, book, all) = two_tiers(&g).await;
    let [one, two, fact, low, top] = all;
    // One in the trash goes too, and comes back into the new book.
    trash(&g, "op-mc-del01", two).await;
    let other = new_book(&g, "op-mc-book2", &format!("chat:{}", g.chat)).await;

    // A stale revision moves nothing, and a retry moves it once.
    let path = format!("/api/memory/entries/{top}/update");
    let rev = memory(&g, top).await["rev"].as_i64().unwrap();
    let stale = json!({"op_id": "op-mc-move0", "base_rev": rev - 1, "book_id": other});
    let (s, j) = post(&g, &path, stale).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(book_of(&g, low).await, book);
    let body = json!({"op_id": "op-mc-move1", "base_rev": rev, "book_id": other});
    let moved = ok(&g, &path, body.clone()).await;
    assert_eq!(ok(&g, &path, body).await, moved);
    assert_eq!(memory(&g, top).await, moved);
    for m in [one, fact, low, top] {
        assert_eq!(book_of(&g, m).await, other);
    }
    assert_eq!(has(&g).await, ["ARC-2"]);

    // The old book can go, and the arc still gives way on another branch.
    let read = get(&format!("/api/memory/books/{book}"), None);
    let (_, _, j) = send(&g.h.app, read).await;
    let body = json!({
        "op_id": "op-mc-del02", "kind": "memory_book", "id": book,
        "base_rev": j["book"]["rev"],
    });
    ok(&g, "/api/trash/delete", body).await;
    go_to(&g, "op-mc-go001", ids[1]).await;
    assert_eq!(has(&g).await, ["One text.", "Fact text."]);
    go_to(&g, "op-mc-go002", ids[3]).await;
    assert_eq!(undo(&g, "op-mc-undo1", top).await, [low, fact]);
    assert_eq!(undo(&g, "op-mc-undo2", low).await, [one]);
    untrash(&g, "op-mc-back1", two).await;
    assert_eq!(book_of(&g, two).await, other);
    assert_eq!(has(&g).await, ["One text.", "Two text.", "Fact text."]);
}

#[tokio::test]
async fn a_source_does_not_leave_the_book_of_its_arc() {
    let g = setup(ARC, 1).await;
    let (_, book, [one, _, fact, low, top]) = two_tiers(&g).await;
    let hers = new_book(&g, "op-mc-book2", "character:1").await;
    for (n, m) in [one, fact, low].into_iter().enumerate() {
        let rev = memory(&g, m).await["rev"].clone();
        let body = json!({"op_id": format!("op-mc-move{n}"), "base_rev": rev, "book_id": hers});
        let said = refused(&g, &format!("/api/memory/entries/{m}/update"), body).await;
        assert!(said.contains("move that one, or undo it first"), "{said}");
        // Its own book again is no move.
        move_to(&g, &format!("op-mc-stay{n}"), m, book).await;
    }
    assert_eq!(has(&g).await, ["ARC-2"]);
    // Once it is free it can.
    undo(&g, "op-mc-undo1", top).await;
    move_to(&g, "op-mc-move9", fact, hers).await;
    assert_eq!(has(&g).await, ["Fact text.", "ARC-1"]);
}

/// While the arc is in the trash its sources can go elsewhere.
#[tokio::test]
async fn an_arc_comes_back_off_when_a_source_is_used_in_another_book() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let other = new_book(&g, "op-mc-book2", &format!("chat:{}", g.chat)).await;
    let arc = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    trash(&g, "op-mc-del01", arc).await;
    move_to(&g, "op-mc-move1", one, other).await;
    untrash(&g, "op-mc-back1", arc).await;
    assert_eq!(has(&g).await, ["One text.", "Two text."]);
    assert_eq!(memory(&g, arc).await["enabled"], false);

    // It is off, so moving it leaves those that are used where they are.
    let third = new_book(&g, "op-mc-book3", &format!("chat:{}", g.chat)).await;
    move_to(&g, "op-mc-move2", arc, third).await;
    assert_eq!(
        (book_of(&g, one).await, book_of(&g, two).await),
        (other, book)
    );
    assert_eq!(has(&g).await, ["One text.", "Two text."]);

    // Turned on by hand, it takes along what is off.
    change(&g, "op-mc-off01", one, json!({"enabled": false})).await;
    change(&g, "op-mc-on001", arc, json!({"enabled": true})).await;
    assert_eq!(
        (book_of(&g, one).await, book_of(&g, two).await),
        (third, book)
    );
    assert_eq!(has(&g).await, ["Two text.", "ARC-1"]);

    // One that is off elsewhere comes back beside the arc.
    change(&g, "op-mc-off02", two, json!({"enabled": false})).await;
    trash(&g, "op-mc-del02", arc).await;
    change(&g, "op-mc-off03", two, json!({"enabled": false})).await;
    untrash(&g, "op-mc-back2", arc).await;
    assert_eq!(book_of(&g, two).await, third);
    assert_eq!(has(&g).await, ["ARC-1"]);
}

/// An undone arc that came back stands for nothing, so moving it takes
/// nothing out of the prompt, and its sources can move without it.
#[tokio::test]
async fn an_arc_that_is_off_moves_without_the_sources_in_use() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let arc = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    undo(&g, "op-mc-undo1", arc).await;
    untrash(&g, "op-mc-back1", arc).await;
    let other = new_book(&g, "op-mc-book2", &format!("chat:{}", g.chat)).await;
    move_to(&g, "op-mc-move1", one, other).await;
    move_to(&g, "op-mc-move2", one, book).await;
    // The book of another chat does not count in this one.
    let body = json!({"op_id": "op-mc-chat2", "character_id": 1});
    let elsewhere = ok(&g, "/api/chats", body).await["chat_id"].clone();
    let away = new_book(&g, "op-mc-book3", &format!("chat:{elsewhere}")).await;
    move_to(&g, "op-mc-move3", arc, away).await;
    for m in [one, two] {
        assert_eq!(book_of(&g, m).await, book);
    }
    assert_eq!(has(&g).await, ["One text.", "Two text."]);
}

/// Two arcs can name the same sources once one came back from the trash.
#[tokio::test]
async fn an_arc_that_is_off_takes_nothing_from_the_one_in_use() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let first = arc_of(&g, "one", book, &[one, two], "ARC-1").await;
    trash(&g, "op-mc-del01", first).await;
    let second = arc_of(&g, "two", book, &[one, two], "ARC-2").await;
    untrash(&g, "op-mc-back1", first).await;
    let other = new_book(&g, "op-mc-book2", &format!("chat:{}", g.chat)).await;
    move_to(&g, "op-mc-move1", first, other).await;
    assert_eq!(book_of(&g, one).await, book);
    let third = new_book(&g, "op-mc-book3", &format!("chat:{}", g.chat)).await;
    move_to(&g, "op-mc-move2", second, third).await;
    for m in [one, two] {
        assert_eq!(book_of(&g, m).await, third);
    }
    assert_eq!(has(&g).await, ["ARC-2"]);
    // The older arc is in another book, but the one in use holds them.
    let rev = memory(&g, one).await["rev"].clone();
    let body = json!({"op_id": "op-mc-move3", "base_rev": rev, "book_id": other});
    let said = refused(&g, &format!("/api/memory/entries/{one}/update"), body).await;
    assert!(said.contains("move that one, or undo it first"), "{said}");
}

/// Arcs that were moved before #869 left their sources behind.
#[tokio::test]
async fn moving_an_arc_brings_back_sources_it_left_behind() {
    let g = setup(ARC, 1).await;
    let (_, book, all) = two_tiers(&g).await;
    let [.., top] = all;
    let other = new_book(&g, "op-mc-book2", &format!("chat:{}", g.chat)).await;
    let third = new_book(&g, "op-mc-book3", &format!("chat:{}", g.chat)).await;
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE memory_entries SET book_id = ?2 WHERE id = ?1",
                [top, other],
            )?;
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    // One left behind can follow by hand.
    move_to(&g, "op-mc-move1", all[2], other).await;
    assert_eq!(book_of(&g, all[0]).await, book);
    move_to(&g, "op-mc-move2", top, third).await;
    for m in all {
        assert_eq!(book_of(&g, m).await, third);
    }
}

/// `text` with enough words after it to be over a budget of 40 tokens.
fn long(text: &str) -> String {
    format!("{text} {}", "word ".repeat(60))
}

/// What the inspector lists as left out for the budget, in its order.
async fn over(g: &Gen) -> Vec<i64> {
    let path = format!("/api/chats/{}/prompt", g.chat);
    let p = ok(g, &path, json!({"kind": "new"})).await;
    let list = p["memories_left_out"].as_array().cloned();
    let list = list.unwrap_or_default();
    assert!(list.iter().all(|m| m["why"] == "budget"), "{list:?}");
    list.iter()
        .map(|m| m["memory_id"].as_i64().unwrap())
        .collect()
}

/// #870: the messages an arc covers came back in full and what it was made
/// from stayed out, though that would have fit.
#[tokio::test]
async fn an_arc_without_room_gives_way_to_its_sources() {
    let g = setup(ARC, 1).await;
    let (_, book, one, two) = two_scenes(&g).await;
    let fact = id(&scene(&g, book, "Fact", None).await);
    set(&g, "op-mc-room1", "lore_budget", json!(40)).await;
    let before = prompt(&g).await;
    let arc = arc_of(&g, "one", book, &[one, two, fact], &long("ARC-1")).await;
    assert_eq!(prompt(&g).await, before, "as if they were not combined");
    assert_eq!(has(&g).await, ["One text.", "Two text.", "Fact text."]);
    assert!(!before.contains("I am Rin.") && before.contains("The gate is shut."));
    assert_eq!(over(&g).await, [arc]);
    assert_eq!(
        memory(&g, one).await["enabled"],
        false,
        "only in the prompt"
    );

    // Each by its own rule: nobody said the word this one waits for.
    let waits = json!({"mode": "keyword", "keywords": ["harbor"]});
    change(&g, "op-mc-word1", two, waits).await;
    assert_eq!(has(&g).await, ["One text.", "Fact text."]);
    assert!(prompt(&g).await.contains("Use the key."));

    // One that does not fit either is left out alone.
    let more = json!({"mode": "always", "content": long("Two text.")});
    change(&g, "op-mc-long1", two, more).await;
    assert_eq!(has(&g).await, ["One text.", "Fact text."]);
    let p = prompt(&g).await;
    assert!(
        !p.contains("I am Rin.") && p.contains("Use the key."),
        "{p}"
    );
    assert_eq!(over(&g).await, [arc, two]);

    // Short enough again, it takes over.
    change(&g, "op-mc-short", arc, json!({"content": "ARC-1"})).await;
    assert_eq!(has(&g).await, ["ARC-1"]);
    assert!(over(&g).await.is_empty());
}

#[tokio::test]
async fn an_arc_without_room_gives_way_one_tier_at_a_time() {
    let g = setup(ARC, 1).await;
    let (_, _, [one, two, fact, low, top]) = two_tiers(&g).await;
    set(&g, "op-mc-room2", "lore_budget", json!(40)).await;
    assert_eq!(has(&g).await, ["ARC-2"]);
    change(&g, "op-mc-top01", top, json!({"content": long("ARC-2")})).await;
    assert_eq!(has(&g).await, ["Fact text.", "ARC-1"]);
    assert_eq!(over(&g).await, [top]);
    change(&g, "op-mc-low01", low, json!({"content": long("ARC-1")})).await;
    assert_eq!(has(&g).await, ["One text.", "Two text.", "Fact text."]);
    assert_eq!(over(&g).await, [top, low]);

    // Nothing fits: nothing stands in for the messages.
    for (i, m) in [one, two, fact].into_iter().enumerate() {
        let text = json!({"content": long("Long.")});
        change(&g, &format!("op-mc-all0{i}"), m, text).await;
    }
    assert!(has(&g).await.is_empty());
    let p = prompt(&g).await;
    assert!(p.contains("I am Rin.") && p.contains("Use the key."), "{p}");
    let mut all = over(&g).await;
    all.sort_unstable();
    assert_eq!(all, [one, two, fact, low, top]);
}

/// A member may know all an arc tells, but not a source changed since.
#[tokio::test]
async fn an_arc_without_room_does_not_tell_a_member_what_they_missed() {
    let g = setup(ARC, 1).await;
    let ids = story(&g).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let chat = format!("/api/chats/{}", g.chat);
    let rev = async || chat_view(&g, g.chat).await["rev"].clone();
    let add = json!({"op_id": "op-mc-ann001", "character_id": ann, "base_rev": rev().await});
    ok(&g, &format!("{chat}/members"), add).await;
    let knows = json!({"op_id": "op-mc-ann002", "character_id": ann, "history": "present",
                       "base_rev": rev().await});
    ok(&g, &format!("{chat}/members/update"), knows).await;
    let late = id(&g.say("op-mc-late1", "Ann, welcome.").await);
    let book = new_book(&g, "op-mc-book1", &format!("chat:{}", g.chat)).await;
    let one = id(&scene(&g, book, "One", Some((late, late))).await);
    let fact = id(&scene(&g, book, "Fact", None).await);
    let arc = arc_of(&g, "one", book, &[one, fact], &long("ARC-1")).await;
    set(&g, "op-mc-room3", "lore_budget", json!(40)).await;
    let ann_has = async || {
        let body = json!({"kind": "new", "target": ann});
        let p = ok(&g, &format!("{chat}/prompt"), body).await;
        let text = p["prompt"].as_str().unwrap();
        let has = ["One text.", "Fact text.", "ARC-1"].map(|t| text.contains(t));
        let out = p["memories_left_out"].as_array().unwrap().iter();
        let out: Vec<_> = out
            .map(|m| (m["memory_id"].as_i64().unwrap(), m["why"].clone()))
            .collect();
        (has, out)
    };
    let (budget, not_there) = (json!("budget"), json!("not_there"));
    assert_eq!(
        ann_has().await,
        ([true, true, false], vec![(arc, budget.clone())])
    );
    let wider = json!({"ranges": [{"first": ids[0], "last": late}]});
    change(&g, "op-mc-wide1", one, wider).await;
    assert_eq!(
        ann_has().await,
        ([false, true, false], vec![(arc, budget), (one, not_there)])
    );

    // While the arc is in use, what it was made from is no news.
    change(&g, "op-mc-short", arc, json!({"content": "ARC-1"})).await;
    let body = json!({"kind": "new", "target": ann});
    let p = ok(&g, &format!("{chat}/prompt"), body).await;
    assert!(p["prompt"].as_str().unwrap().contains("ARC-1"));
    assert!(p.get("memories_left_out").is_none(), "{p}");
}
