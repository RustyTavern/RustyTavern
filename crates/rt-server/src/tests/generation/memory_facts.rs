// SPDX-License-Identifier: AGPL-3.0-or-later

//! Facts and relationships of a character (MEM-08): by hand, found by the
//! model and accepted one at a time, and who gets them in the prompt.

use super::memory_combine::{change, go_to, id, memory, new_book, trash, untrash};
use super::memory_drafts::{
    books, draft_ids, drafts, ok, post, prompt, refused, rewrite, scripted, sent, set, story,
};
use super::*;

const FOUND: &str = r#"[{"do": "add", "kind": "fact", "text": "is afraid of water", "message": 2},
{"do": "add", "kind": "relationship", "with": "Rin", "text": "owes her a key", "message": 3}]"#;
const HEAD: &str = "Facts about Seraphina, and how they stand with others:";

async fn sera(g: &Gen) -> i64 {
    chat_view(g, g.chat).await["members"][0]["character_id"]
        .as_i64()
        .unwrap()
}

fn facts_path(g: &Gen) -> String {
    format!("/api/chats/{}/memory/facts", g.chat)
}

fn ask(op: &str, first: i64, last: i64, who: Option<i64>) -> Value {
    json!({"op_id": op, "range": {"first": first, "last": last}, "character_id": who})
}

/// Asks for facts and waits until the answer is in.
async fn found(g: &Gen, op: &str, first: i64, last: i64, who: Option<i64>) -> i64 {
    let job = id(&ok(g, &facts_path(g), ask(op, first, last, who)).await);
    assert_eq!(g.finished(job).await["status"], "done");
    job
}

fn accept(draft: i64) -> String {
    format!("/api/memory/drafts/{draft}/accept")
}

fn dismiss(draft: i64) -> String {
    format!("/api/memory/drafts/{draft}/dismiss")
}

fn nth(op: &str, index: usize) -> Value {
    json!({"op_id": op, "index": index})
}

async fn proposals(g: &Gen, draft: i64) -> Vec<Value> {
    let all = drafts(g).await;
    let d = all.iter().find(|d| d["generation"]["id"] == draft).unwrap();
    d["facts"]["proposals"].as_array().unwrap().clone()
}

/// An item by hand.
async fn item(g: &Gen, op: &str, book: i64, who: i64, with: &str, text: &str) -> Value {
    let kind = if with.is_empty() {
        "fact"
    } else {
        "relationship"
    };
    let body = json!({"op_id": op, "kind": kind, "character_id": who,
                      "title": with, "content": text});
    ok(g, &format!("/api/memory/books/{book}/memories"), body).await
}

async fn own_book(g: &Gen) -> i64 {
    new_book(g, "op-mf-book1", &format!("chat:{}", g.chat)).await
}

/// The prompt of a reply by `who` in any chat, whole.
async fn for_whom(g: &Gen, chat: i64, who: i64) -> Value {
    let body = json!({"kind": "new", "target": who});
    ok(g, &format!("/api/chats/{chat}/prompt"), body).await
}

async fn tells(g: &Gen, chat: i64, who: i64, text: &str) -> bool {
    for_whom(g, chat, who).await["prompt"]
        .as_str()
        .unwrap()
        .contains(text)
}

/// Ann joins and only knows what she is there for. Returns her id.
async fn add_ann(g: &Gen) -> i64 {
    let chat = g.chat;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = async || chat_view(g, chat).await["rev"].clone();
    let add = json!({"op_id": "op-mf-add001", "character_id": ann, "base_rev": rev().await});
    ok(g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({"op_id": "op-mf-know01", "character_id": ann, "history": "present",
                       "base_rev": rev().await});
    ok(g, &format!("/api/chats/{chat}/members/update"), knows).await;
    ann
}

async fn edit_message(g: &Gen, op: &str, message: i64, text: &str) {
    let rev = g.message(message).await["rev"].clone();
    let body = json!({"op_id": op, "base_rev": rev, "text": text});
    ok(g, &format!("/api/messages/{message}/edit"), body).await;
}

#[tokio::test]
async fn each_proposal_is_accepted_or_dismissed_alone() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let body = ask("op-mf-start1", ids[0], ids[2], None);
    let job = ok(&g, &facts_path(&g), body.clone()).await;
    let draft = id(&job);
    assert_eq!(
        (&job["owner"], &job["kind"]),
        (&json!("core:memory"), &json!("text"))
    );
    assert_eq!(id(&ok(&g, &facts_path(&g), body).await), draft, "a retry");
    g.finished(draft).await;
    assert_eq!(g.fake.requests().len(), 1);
    let asked = sent(&g, 0);
    assert!(
        asked.contains("Use the key.") && !asked.contains("Onward."),
        "{asked}"
    );
    assert!(asked.contains("what they say about Seraphina"), "{asked}");
    assert!(
        !asked.contains("{{") && !asked.contains("\"remove\""),
        "{asked}"
    );

    let d = drafts(&g).await.remove(0);
    assert_eq!(
        (
            &d["facts"]["character_id"],
            &d["facts"]["character"],
            &d["facts"]["readable"],
            &d["messages"]
        ),
        (&json!(who), &json!("Seraphina"), &json!(true), &json!(3))
    );
    let p = proposals(&g, draft).await;
    assert_eq!(p.len(), 2);
    assert_eq!(
        (
            &p[0]["action"],
            &p[0]["kind"],
            &p[0]["content"],
            &p[0]["message_id"],
            &p[0]["state"]
        ),
        (
            &json!("add"),
            &json!("fact"),
            &json!("is afraid of water"),
            &json!(ids[1]),
            &json!("open")
        )
    );
    assert_eq!(
        (&p[1]["kind"], &p[1]["title"]),
        (&json!("relationship"), &json!("Rin"))
    );
    assert!(books(&g).await.is_empty(), "nothing is stored yet");
    assert!(!prompt(&g).await.contains("afraid"));

    let body = nth("op-mf-yes001", 0);
    let done = ok(&g, &accept(draft), body.clone()).await;
    assert_eq!(
        ok(&g, &accept(draft), body).await,
        done,
        "a retry adds it once"
    );
    assert_eq!(done["open"], 1);
    let m = &done["memory"];
    assert_eq!(
        (
            &m["kind"],
            &m["character_id"],
            &m["source"],
            &m["learned_from"],
            &m["ranges"]
        ),
        (
            &json!("fact"),
            &json!(who),
            &json!("generated"),
            &json!({"chat_id": g.chat, "message_id": ids[1]}),
            &json!([])
        )
    );
    let p = prompt(&g).await;
    assert!(p.contains(&format!("{HEAD}\n- is afraid of water")), "{p}");
    assert!(!p.contains("owes her"), "{p}");
    assert_eq!(
        books(&g).await[0]["book"]["scope"],
        format!("chat:{}", g.chat)
    );

    // Settled ones stay settled, and there are only two.
    for path in [accept(draft), dismiss(draft)] {
        let why = refused(&g, &path, nth(&format!("op-mf-{}", path.len()), 0)).await;
        assert!(why.contains("already accepted or dismissed"), "{why}");
    }
    let (s, _) = post(&g, &accept(draft), nth("op-mf-far001", 2)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let text = json!({"op_id": "op-mf-save01", "content": "x"});
    let why = refused(&g, &format!("/api/memory/drafts/{draft}/save"), text).await;
    assert!(why.contains("each fact on its own"), "{why}");
    assert_eq!(proposals(&g, draft).await[0]["state"], "accepted");

    let done = ok(&g, &dismiss(draft), nth("op-mf-no0001", 1)).await;
    assert_eq!(done, json!({"memory": null, "open": 0}));
    assert!(drafts(&g).await.is_empty(), "done with");
    assert_eq!(books(&g).await[0]["memories"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn items_by_hand_are_checked_edited_and_come_back_from_the_trash() {
    let g = setup(FOUND_NOTHING, 1).await;
    story(&g).await;
    let who = sera(&g).await;
    let book = own_book(&g).await;
    let fear = id(&item(&g, "op-mf-new001", book, who, "", "is  afraid\nof water").await);
    let debt = id(&item(&g, "op-mf-new002", book, who, "Rin", "owes her a key").await);
    let block = format!("{HEAD}\n- is afraid of water\n- Rin: owes her a key");
    assert!(prompt(&g).await.contains(&block), "{}", prompt(&g).await);
    let seen = for_whom(&g, g.chat, who).await;
    let shown: Vec<&Value> = (0..2).map(|i| &seen["lore"][i]["memory_id"]).collect();
    assert_eq!(shown, [&json!(fear), &json!(debt)], "the inspector: {seen}");
    assert_eq!(seen["lore"][1]["entry"], "Rin: owes her a key");
    // With room for one, the later one stays and the other is named.
    let room =
        rt_prompt::estimate_tokens(HEAD) + rt_prompt::estimate_tokens("- Rin: owes her a key") + 1;
    set(&g, "op-mf-set001", "lore_budget", json!(room)).await;
    let short = for_whom(&g, g.chat, who).await;
    let text = short["prompt"].as_str().unwrap();
    assert!(text.contains(&format!("{HEAD}\n- Rin: owes")), "{text}");
    assert_eq!(
        (
            &short["memories_left_out"][0]["memory_id"],
            &short["memories_left_out"][0]["why"]
        ),
        (&json!(fear), &json!("budget"))
    );
    let more = json!({"scope": "user", "key": "lore_budget", "value": 1000, "base_rev": 1});
    let more = json!({"op_id": "op-mf-set002", "changes": [more]});
    ok(&g, "/api/settings", more).await;

    change(&g, "op-mf-edit01", fear, json!({"content": "swims well"})).await;
    change(&g, "op-mf-off001", debt, json!({"enabled": false})).await;
    let p = prompt(&g).await;
    assert!(
        p.contains("swims well") && !p.contains("afraid") && !p.contains("owes"),
        "{p}"
    );
    trash(&g, "op-mf-del001", fear).await;
    assert!(!prompt(&g).await.contains(HEAD), "no heading without items");
    untrash(&g, "op-mf-back01", fear).await;
    assert!(prompt(&g).await.contains("swims well"));

    // What an item does not have is refused, and says why.
    let new = format!("/api/memory/books/{book}/memories");
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    for (n, (body, why)) in [
        (
            json!({"kind": "relationship", "character_id": who}),
            "whom it is with",
        ),
        (
            json!({"kind": "fact", "character_id": who, "title": "T"}),
            "no title",
        ),
        (
            json!({"kind": "fact", "character_id": who, "mode": "keyword"}),
            "together",
        ),
        (json!({"kind": "fact"}), "which character"),
        (
            json!({"kind": "fact", "character_id": ann}),
            "not in the chat",
        ),
        (json!({"character_id": who}), "only a fact"),
        (json!({"kind": "topic"}), "written by the model"),
        (
            json!({"kind": "fact", "character_id": who, "content": "x".repeat(501)}),
            "at most 500",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = json!({"op_id": format!("op-mf-bad{n:03}"), "content": "x"});
        b.as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        let said = refused(&g, &new, b).await;
        assert!(said.contains(why), "{why}: {said}");
    }
    let rev = memory(&g, fear).await["rev"].clone();
    let body = json!({"op_id": "op-mf-bad100", "base_rev": rev, "keywords": ["sea"]});
    let path = format!("/api/memory/entries/{fear}/update");
    assert!(refused(&g, &path, body).await.contains("together"));
}

const FOUND_NOTHING: &[&str] = &["[]"];

#[tokio::test]
async fn an_answer_with_nothing_or_nonsense_only_waits_to_be_discarded() {
    let g = scripted(&[&["[]"], &["She fears water."]], 1).await;
    let ids = story(&g).await;
    let none = found(&g, "op-mf-start1", ids[0], ids[1], None).await;
    let bad = found(&g, "op-mf-start2", ids[0], ids[1], None).await;
    let all = drafts(&g).await;
    let readable: Vec<&Value> = all.iter().map(|d| &d["facts"]["readable"]).collect();
    assert_eq!(readable, [true, false]);
    for d in [none, bad] {
        assert!(proposals(&g, d).await.is_empty());
        let body = json!({"op_id": format!("op-mf-drop{d:03}")});
        ok(&g, &format!("/api/memory/drafts/{d}/discard"), body).await;
    }
    assert!(drafts(&g).await.is_empty() && books(&g).await.is_empty());
}

/// Changes to stored items name the revision that the model read.
#[tokio::test]
async fn a_change_to_an_item_that_changed_meanwhile_is_a_conflict() {
    const CHANGES: &str = r#"[{"do":"change","note":1,"text":"swims well now","message":2},
{"do":"remove","note":2,"message":1},{"do":"change","note":3,"text":"trusts her","message":2}]"#;
    let g = setup(&[CHANGES], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let book = own_book(&g).await;
    let fear = id(&item(&g, "op-mf-new001", book, who, "", "is afraid of water").await);
    let limp = id(&item(&g, "op-mf-new002", book, who, "", "limps").await);
    let debt = id(&item(&g, "op-mf-new003", book, who, "Rin", "owes her").await);
    let first = found(&g, "op-mf-start1", ids[0], ids[1], None).await;
    let asked = sent(&g, 0);
    let noted = "Noted about Seraphina already:\n1. is afraid of water\n2. limps\n3. Rin: owes her";
    assert!(asked.contains(noted), "{asked}");
    let second = found(&g, "op-mf-start2", ids[0], ids[1], None).await;
    let p = proposals(&g, first).await;
    assert_eq!(
        (&p[0]["action"], &p[0]["item"], &p[0]["changed"]),
        (
            &json!("change"),
            &json!({"id": fear, "rev": 1, "content": "is afraid of water"}),
            &json!(false)
        )
    );
    assert_eq!(
        (&p[1]["action"], &p[2]["title"]),
        (&json!("remove"), &json!("Rin"))
    );

    let m = ok(&g, &accept(first), nth("op-mf-yes001", 0)).await["memory"].clone();
    let at = json!([{"chat_id": g.chat, "message_id": ids[1]}]);
    assert_eq!(
        (&m["content"], &m["kind"], &m["ended"]),
        (&json!("swims well now"), &json!("fact"), &json!([]))
    );
    let old = memory(&g, fear).await;
    assert_eq!(
        (&old["content"], &old["ended"], &old["order"]),
        (&json!("is afraid of water"), &at, &m["order"])
    );
    let gone = ok(&g, &accept(first), nth("op-mf-yes002", 1)).await;
    assert_eq!(gone, json!({"memory": null, "open": 1}));
    let p = prompt(&g).await;
    assert!(p.contains("swims well now"), "{p}");
    assert!(!p.contains("limps") && !p.contains("afraid"), "{p}");
    change(
        &g,
        "op-mf-edit01",
        debt,
        json!({"content": "paid her back"}),
    )
    .await;

    // The other draft read all three as they were.
    let p = proposals(&g, second).await;
    assert!(p.iter().all(|p| p["changed"] == true), "{p:?}");
    for (i, current) in [json!(fear), json!(limp), json!(debt)].iter().enumerate() {
        let (s, j) = post(&g, &accept(second), nth(&format!("op-mf-late{i:02}"), i)).await;
        assert_eq!(s, StatusCode::CONFLICT, "{j}");
        assert_eq!(&j["current"]["id"], current, "{j}");
    }
    assert_eq!(memory(&g, debt).await["content"], "paid her back");
    // Deleted is not what was read either, nor is it once restored.
    trash(&g, "op-mf-del001", limp).await;
    let (s, _) = post(&g, &accept(second), nth("op-mf-late11", 1)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    untrash(&g, "op-mf-back01", limp).await;
    let (s, _) = post(&g, &accept(second), nth("op-mf-late10", 1)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    for i in 0..3 {
        ok(&g, &dismiss(second), nth(&format!("op-mf-no{i:04}"), i)).await;
    }
    assert_eq!(draft_ids(&g).await, [first], "one is open there");
}

#[tokio::test]
async fn a_group_member_gets_only_items_from_what_they_were_there_for() {
    let both =
        r#"[{"do":"add","text":"EARLY","message":1},{"do":"add","text":"LATE","message":2}]"#;
    let g = scripted(&[&[both], &[both], &[both]], 1).await;
    let ids = story(&g).await;
    let sera = sera(&g).await;
    let ann = add_ann(&g).await;
    let after = id(&g.say("op-mf-say001", "Ann, welcome aboard.").await);
    let chat = g.chat;
    let why = refused(
        &g,
        &facts_path(&g),
        ask("op-mf-who001", ids[3], after, None),
    )
    .await;
    assert!(why.contains("pick"), "{why}");
    let why = refused(
        &g,
        &facts_path(&g),
        ask("op-mf-who002", ids[0], ids[3], Some(ann)),
    )
    .await;
    assert!(!why.is_empty() && g.fake.requests().is_empty(), "{why}");

    // For Ann the model reads only what she was there for.
    let draft = found(&g, "op-mf-start1", ids[3], after, Some(ann)).await;
    let asked = sent(&g, 0);
    assert!(
        asked.contains("welcome aboard") && !asked.contains("Onward."),
        "{asked}"
    );
    let p = proposals(&g, draft).await;
    assert_eq!(
        (&p[0]["message_id"], &p[1]["message_id"]),
        (&json!(after), &Value::Null)
    );
    ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await;
    assert!(tells(&g, chat, ann, "EARLY").await);
    assert!(!tells(&g, chat, sera, "EARLY").await, "it is about Ann");

    // Learned while she knew everything, then limited to what she was there for.
    let limit = async |op: &str, to: &str| {
        let rev = chat_view(&g, chat).await["rev"].clone();
        let b = json!({"op_id": op, "character_id": ann, "history": to, "base_rev": rev});
        ok(&g, &format!("/api/chats/{chat}/members/update"), b).await;
    };
    limit("op-mf-know02", "all").await;
    let draft = found(&g, "op-mf-start2", ids[3], after, Some(ann)).await;
    let early = ok(&g, &accept(draft), nth("op-mf-yes002", 0)).await["memory"].clone();
    ok(&g, &accept(draft), nth("op-mf-yes003", 1)).await;
    assert_eq!(early["learned_from"]["message_id"], ids[3]);
    limit("op-mf-know03", "present").await;
    let p = for_whom(&g, chat, ann).await;
    let text = p["prompt"].as_str().unwrap();
    assert!(text.contains("LATE"), "{text}");
    assert_eq!(
        text.matches("EARLY").count(),
        1,
        "only the one she saw: {text}"
    );
    let out = p["memories_left_out"].as_array().unwrap();
    assert!(
        out.iter()
            .any(|m| m["memory_id"] == early["id"] && m["why"] == "not_there"),
        "{p}"
    );
}

#[tokio::test]
async fn an_item_stays_in_its_story_until_it_is_moved_to_the_character() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let body = json!({"op_id": "op-mf-chat2", "character_id": who});
    let other = ok(&g, "/api/chats", body).await["chat_id"]
        .as_i64()
        .unwrap();
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    let fear = id(&ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await["memory"]);
    assert!(tells(&g, g.chat, who, "afraid").await && !tells(&g, other, who, "afraid").await);

    let rev = memory(&g, fear).await["rev"].clone();
    let path = format!("/api/memory/entries/{fear}/to-character");
    let (s, _) = post(&g, &path, json!({"op_id": "op-mf-move00", "base_rev": 9})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let body = json!({"op_id": "op-mf-move01", "base_rev": rev});
    let m = ok(&g, &path, body.clone()).await;
    assert_eq!(ok(&g, &path, body).await, m, "a retry");
    assert!(tells(&g, g.chat, who, "afraid").await && tells(&g, other, who, "afraid").await);
    let all = books(&g).await;
    let own = all
        .iter()
        .find(|b| b["book"]["scope"] == format!("character:{who}"))
        .unwrap();
    assert_eq!(
        (&own["book"]["name"], &own["memories"][0]["id"]),
        (&json!("Seraphina"), &json!(fear))
    );
    let again = json!({"op_id": "op-mf-move02", "base_rev": m["rev"]});
    assert!(refused(&g, &path, again).await.contains("already"));

    // What holds everywhere is shown to the model, but this story cannot
    // change it.
    found(&g, "op-mf-start2", ids[0], ids[2], None).await;
    let asked = sent(&g, 1);
    assert!(
        asked.contains("Noted about Seraphina already:\n- is afraid of water"),
        "{asked}"
    );

    // A lorebook made of the book says whom an item is about.
    let path = format!("/api/memory/books/{}/export", id(&own["book"]));
    let (s, _, j) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(
        j.to_string().contains("Seraphina: is afraid of water"),
        "{j}"
    );
}

#[tokio::test]
async fn an_item_counts_only_on_the_branch_it_was_learned_on() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await;
    ok(&g, &accept(draft), nth("op-mf-yes002", 1)).await;
    go_to(&g, "op-mf-go0001", ids[1]).await;
    let p = prompt(&g).await;
    assert!(p.contains("afraid") && !p.contains("owes her"), "{p}");
    go_to(&g, "op-mf-go0002", ids[0]).await;
    assert!(!prompt(&g).await.contains(HEAD));
    go_to(&g, "op-mf-go0003", ids[3]).await;
    assert!(prompt(&g).await.contains("owes her"));
}

#[tokio::test]
async fn an_edited_message_marks_what_was_learned_from_it() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    let fear = id(&ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await["memory"]);
    edit_message(&g, "op-mf-edit01", ids[0], "I am Kim.").await;
    assert_eq!(memory(&g, fear).await["stale"], false, "not its message");
    edit_message(&g, "op-mf-edit02", ids[1], "The gate is open.").await;
    assert_eq!(memory(&g, fear).await["stale"], true);
    let m = change(
        &g,
        "op-mf-edit03",
        fear,
        json!({"content": "is afraid of water"}),
    )
    .await;
    assert_eq!(m["stale"], false, "a person looked at it");
    // Changed between the reading and the accepting.
    edit_message(&g, "op-mf-edit04", ids[2], "Use the axe.").await;
    let debt = ok(&g, &accept(draft), nth("op-mf-yes002", 1)).await;
    assert_eq!(debt["memory"]["stale"], true);
    // Their first texts are still from before the changes.
    let debt = id(&debt["memory"]);
    change(&g, "op-mf-edit05", fear, json!({"content": "likes water"})).await;
    change(
        &g,
        "op-mf-edit06",
        debt,
        json!({"content": "owes her an axe"}),
    )
    .await;
    for (op, one, marked) in [("op-mf-back01", fear, false), ("op-mf-back02", debt, true)] {
        let m = memory(&g, one).await;
        assert_eq!(m["stale"], false);
        let body = json!({"op_id": op, "rev": 1, "base_rev": m["rev"]});
        let m = ok(&g, &format!("/api/memory/entries/{one}/restore"), body).await;
        // The first text of the one was found right above.
        assert_eq!(m["stale"], marked);
    }
}

#[tokio::test]
async fn write_again_replaces_the_draft_and_asks_about_the_same_character() {
    let g = scripted(&[&["[]"], &[FOUND]], 1).await;
    let ids = story(&g).await;
    let old = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    let new = rewrite(&g, "op-mf-again1", old).await;
    g.finished(new).await;
    assert_eq!(draft_ids(&g).await, [new]);
    assert_eq!(proposals(&g, new).await.len(), 2);
    assert_eq!(sent(&g, 0), sent(&g, 1));
}

#[tokio::test]
async fn a_character_deleted_for_good_leaves_the_text_about_nobody() {
    let g = setup(FOUND_NOTHING, 1).await;
    story(&g).await;
    // In a book of a group: chats with her would keep her.
    let me = g.me;
    let chat = g.chat;
    let group =
        g.h.store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "INSERT INTO chat_groups (user_id, name, created_at) VALUES (?1, 'Crew', 0)",
                    [me],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute("UPDATE chats SET group_id = ?1 WHERE id = ?2", [id, chat])?;
                Ok::<_, rt_store::StoreError>(id)
            })
            .await
            .unwrap();
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let book = new_book(&g, "op-mf-book2", &format!("group:{group}")).await;
    let m = id(&item(&g, "op-mf-new001", book, ann, "", "sails").await);
    g.h.store
        .write(Durability::Full, move |tx| {
            let rev: i64 =
                tx.query_row("SELECT rev FROM characters WHERE id = ?1", [ann], |r| {
                    r.get(0)
                })?;
            rt_store::trash::delete(tx, me, rt_store::trash::Kind::Character, ann, rev)?;
            let gone = rt_store::trash::purge(tx, me, rt_store::trash::Kind::Character, ann)?;
            assert!(gone);
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    let m = memory(&g, m).await;
    assert_eq!(
        (&m["content"], &m["character_id"]),
        (&json!("sails"), &Value::Null)
    );
    assert!(!prompt(&g).await.contains("sails"));
}

#[tokio::test]
async fn a_copy_of_the_chat_takes_the_items_with_their_messages() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await;
    ok(&g, &accept(draft), nth("op-mf-yes002", 1)).await;
    let path = format!("/api/chats/{}/duplicate", g.chat);
    for (op, upto, both) in [
        ("op-mf-copy01", None, true),
        ("op-mf-copy02", Some(ids[1]), false),
    ] {
        let copy = ok(&g, &path, json!({"op_id": op, "upto": upto})).await;
        let copy = copy["chat_id"].as_i64().unwrap();
        assert!(tells(&g, copy, who, "afraid").await, "{op}");
        assert_eq!(tells(&g, copy, who, "owes her").await, both, "{op}");
        let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{copy}/memory"), None)).await;
        assert_eq!(j[0]["memories"][0]["learned_from"]["chat_id"], copy, "{j}");
    }
}

/// A deleted message still happened when the story goes on after it, and did
/// not when it was the end.
#[tokio::test]
async fn a_copy_treats_items_of_deleted_messages_as_the_chat_does() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await;
    ok(&g, &accept(draft), nth("op-mf-yes002", 1)).await;
    let mut items = Vec::new();
    for i in [1, 3] {
        items.push(json!({"id": ids[i], "base_rev": g.message(ids[i]).await["rev"]}));
    }
    let path = format!("/api/chats/{}/messages/delete", g.chat);
    let middle = json!({"op_id": "op-mf-del001", "items": items});
    ok(&g, &path, middle).await;
    let copy = async |op: &str| {
        let path = format!("/api/chats/{}/duplicate", g.chat);
        let made = ok(&g, &path, json!({"op_id": op})).await;
        made["chat_id"].as_i64().unwrap()
    };
    let one = copy("op-mf-copy01").await;
    for chat in [g.chat, one] {
        assert!(tells(&g, chat, who, "afraid").await, "{chat}");
        assert!(tells(&g, chat, who, "owes her").await, "{chat}");
    }
    let last = json!([{"id": ids[2], "base_rev": g.message(ids[2]).await["rev"]}]);
    ok(&g, &path, json!({"op_id": "op-mf-del002", "items": last})).await;
    let two = copy("op-mf-copy02").await;
    for chat in [g.chat, two] {
        assert!(!tells(&g, chat, who, "owes her").await, "{chat}");
    }
}

#[tokio::test]
async fn one_user_cannot_reach_another_users_facts() {
    let g = setup(&[FOUND], 1).await;
    let ids = story(&g).await;
    let draft = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    let fear = ok(&g, &accept(draft), nth("op-mf-yes001", 0)).await["memory"].clone();
    let book = fear["book_id"].as_i64().unwrap();
    let who = sera(&g).await;
    g.h.store
        .write(Durability::Full, move |tx| {
            let bob = rt_store::users::create(tx, "bob", None, rt_store::users::Role::User)?
                .unwrap()
                .id;
            for table in ["memory_books", "memory_entries", "generations", "chats"] {
                tx.execute(&format!("UPDATE {table} SET user_id = ?1"), [bob])?;
            }
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    for (n, (path, body)) in [
        (facts_path(&g), ask("", ids[0], ids[1], None)),
        (accept(draft), nth("", 1)),
        (dismiss(draft), nth("", 1)),
        (
            format!("/api/memory/entries/{}/to-character", id(&fear)),
            json!({"base_rev": 1}),
        ),
        (
            format!("/api/memory/books/{book}/memories"),
            json!({"kind": "fact", "character_id": who, "content": "x"}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut body = body;
        body["op_id"] = json!(format!("op-mf-spy{n:03}"));
        let (s, j) = post(&g, &path, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
    }
}

async fn copy_upto(g: &Gen, op: &str, upto: Option<i64>) -> i64 {
    let path = format!("/api/chats/{}/duplicate", g.chat);
    ok(g, &path, json!({"op_id": op, "upto": upto})).await["chat_id"]
        .as_i64()
        .unwrap()
}

/// The item with this text in a book of the chat.
async fn noted(g: &Gen, chat: i64, text: &str) -> Value {
    let path = format!("/api/chats/{chat}/memory");
    let (s, _, books) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(s, StatusCode::OK, "{books}");
    let mut all = books.as_array().unwrap().iter();
    let found = all.find_map(|b| {
        let mut memories = b["memories"].as_array().unwrap().iter();
        memories.find(|m| m["content"] == text)
    });
    found.unwrap().clone()
}

async fn delete(g: &Gen, op: &str, message: i64) {
    let items = json!([{"id": message, "base_rev": g.message(message).await["rev"]}]);
    let path = format!("/api/chats/{}/messages/delete", g.chat);
    ok(g, &path, json!({"op_id": op, "items": items})).await;
}

async fn set_knows(g: &Gen, op: &str, who: i64, to: &str) {
    set_knows_in(g, g.chat, op, who, to).await;
}

async fn set_knows_in(g: &Gen, chat: i64, op: &str, who: i64, to: &str) {
    let rev = chat_view(g, chat).await["rev"].clone();
    let b = json!({"op_id": op, "character_id": who, "history": to, "base_rev": rev});
    ok(g, &format!("/api/chats/{chat}/members/update"), b).await;
}

/// A fact from the shared part of the story, changed on one branch.
#[tokio::test]
async fn change_on_one_branch_keeps_the_fact_on_the_other() {
    let change = r#"[{"do":"change","note":1,"text":"swims well now","message":1}]"#;
    let g = scripted(&[&[FOUND], &[change]], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let d = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    // Fork after message 3: branch A has ids[3], branch B has `b`.
    go_to(&g, "op-mf-go0001", ids[2]).await;
    let b = id(&g.say("op-mf-say001", "She learns to swim.").await);
    let d = found(&g, "op-mf-start2", b, b, None).await;
    ok(&g, &accept(d), nth("op-mf-yes002", 0)).await;
    assert!(
        tells(&g, g.chat, who, "swims well now").await,
        "B has the new text"
    );
    assert!(
        !tells(&g, g.chat, who, "afraid").await,
        "B has the old text"
    );
    go_to(&g, "op-mf-go0002", ids[3]).await;
    assert!(
        tells(&g, g.chat, who, "afraid of water").await,
        "A lost the fact"
    );
    assert!(
        !tells(&g, g.chat, who, "swims well").await,
        "A has B's text"
    );
}

#[tokio::test]
async fn remove_on_one_branch_keeps_the_fact_on_the_other() {
    let remove = r#"[{"do":"remove","note":1,"message":1}]"#;
    let g = scripted(&[&[FOUND], &[remove]], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let d = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    go_to(&g, "op-mf-go0001", ids[2]).await;
    let b = id(&g.say("op-mf-say001", "She learns to swim.").await);
    let d = found(&g, "op-mf-start2", b, b, None).await;
    ok(&g, &accept(d), nth("op-mf-yes002", 0)).await;
    assert!(!tells(&g, g.chat, who, "afraid").await, "B still has it");
    go_to(&g, "op-mf-go0002", ids[3]).await;
    assert!(
        tells(&g, g.chat, who, "afraid of water").await,
        "A lost the fact"
    );
}

/// Ann may not know EARLY. Its message is deleted from the middle, and the
/// chat is copied up to a later message.
#[tokio::test]
async fn copy_keeps_the_group_rule_of_a_deleted_message() {
    let one = r#"[{"do":"add","text":"EARLY","message":1}]"#;
    let g = scripted(&[&[one]], 1).await;
    let ids = story(&g).await;
    let ann = add_ann(&g).await;
    let after = id(&g.say("op-mf-say001", "Ann, welcome aboard.").await);
    set_knows(&g, "op-mf-hist01", ann, "all").await;
    let d = found(&g, "op-mf-start1", ids[3], after, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    set_knows(&g, "op-mf-hist02", ann, "present").await;
    let items = json!([{"id": ids[3], "base_rev": g.message(ids[3]).await["rev"]}]);
    let path = format!("/api/chats/{}/messages/delete", g.chat);
    ok(&g, &path, json!({"op_id": "op-mf-del001", "items": items})).await;
    assert!(!tells(&g, g.chat, ann, "EARLY").await, "original");
    let full = copy_upto(&g, "op-mf-copy01", None).await;
    assert!(!tells(&g, full, ann, "EARLY").await, "full copy leaks");
    let part = copy_upto(&g, "op-mf-copy02", Some(after)).await;
    assert!(
        !tells(&g, part, ann, "EARLY").await,
        "copy up to a message leaks"
    );
}

/// What Ann may not know is not shown to the model that writes for her.
#[tokio::test]
async fn notes_she_may_not_know_are_not_read() {
    let one = r#"[{"do":"add","text":"EARLY","message":1}]"#;
    let g = scripted(&[&[one], &["[]"]], 1).await;
    let ids = story(&g).await;
    let ann = add_ann(&g).await;
    let after = id(&g.say("op-mf-say001", "Ann, welcome aboard.").await);
    set_knows(&g, "op-mf-hist01", ann, "all").await;
    let d = found(&g, "op-mf-start1", ids[3], after, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    set_knows(&g, "op-mf-hist02", ann, "present").await;
    found(&g, "op-mf-start2", after, after, Some(ann)).await;
    assert!(!sent(&g, 1).contains("EARLY"), "{}", sent(&g, 1));
}

/// The book moves to the character while a draft waits.
#[tokio::test]
async fn a_moved_book_is_out_of_reach_of_the_draft() {
    let change = r#"[{"do":"change","note":1,"text":"CHANGED","message":1}]"#;
    let g = scripted(&[&[change]], 1).await;
    let ids = story(&g).await;
    let who = sera(&g).await;
    let book = own_book(&g).await;
    item(&g, "op-mf-new001", book, who, "", "limps").await;
    let d = found(&g, "op-mf-start1", ids[0], ids[2], None).await;
    let rev = books(&g).await[0]["book"]["rev"].clone();
    let b = json!({"op_id": "op-mf-move01", "base_rev": rev, "scope": format!("character:{who}")});
    ok(&g, &format!("/api/memory/books/{book}/update"), b).await;
    let (s, j) = post(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(proposals(&g, d).await[0]["changed"], true);
}

/// Another character's item would never be used there, also once restored.
#[tokio::test]
async fn a_book_with_a_deleted_item_of_another_character_does_not_move() {
    let g = setup(FOUND_NOTHING, 1).await;
    story(&g).await;
    let who = sera(&g).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let book = own_book(&g).await;
    let m = id(&item(&g, "op-mf-new001", book, who, "", "limps").await);
    trash(&g, "op-mf-del001", m).await;
    let rev = books(&g).await[0]["book"]["rev"].clone();
    let path = format!("/api/memory/books/{book}/update");
    let to = |op: &str, who: i64| json!({"op_id": op, "base_rev": rev, "scope": format!("character:{who}")});
    let why = refused(&g, &path, to("op-mf-move01", ann)).await;
    assert!(why.contains("in the trash"), "{why}");
    ok(&g, &path, to("op-mf-move02", who)).await;
}

/// A story in which Seraphina's fear is noted at message 2 and removed at
/// message 3. Gives its messages, the item and her id.
async fn with_an_ended_fact() -> (Gen, Vec<i64>, i64, i64) {
    let remove = r#"[{"do":"remove","note":1,"message":1}]"#;
    let g = scripted(&[&[FOUND], &[remove]], 1).await;
    let ids = story(&g).await.to_vec();
    let who = sera(&g).await;
    let d = found(&g, "op-mf-start1", ids[0], ids[1], None).await;
    let fear = id(&ok(&g, &accept(d), nth("op-mf-yes001", 0)).await["memory"]);
    let d = found(&g, "op-mf-start2", ids[2], ids[2], None).await;
    ok(&g, &accept(d), nth("op-mf-yes002", 0)).await;
    assert!(!tells(&g, g.chat, who, "afraid").await);
    (g, ids, fear, who)
}

#[tokio::test]
async fn an_ended_fact_counts_again_without_the_message_or_by_hand() {
    let (g, ids, fear, who) = with_an_ended_fact().await;
    // Not a place to end a fact by hand, or to end it elsewhere.
    let path = format!("/api/memory/entries/{fear}/update");
    let m = memory(&g, fear).await;
    let elsewhere = json!([{"chat_id": g.chat, "message_id": ids[3]}]);
    let body = json!({"op_id": "op-mf-end001", "base_rev": m["rev"], "ended": elsewhere});
    assert!(refused(&g, &path, body).await.contains("take that back"));
    // Its text can change, and it stays ended.
    let m = change(
        &g,
        "op-mf-edit01",
        fear,
        json!({"content": "is afraid of lakes"}),
    )
    .await;
    assert_eq!(m["ended"][0]["message_id"], ids[2]);

    // Deleted from the middle it still happened, from the end it did not.
    let del = async |op: &str, i: usize| {
        let items = json!([{"id": ids[i], "base_rev": g.message(ids[i]).await["rev"]}]);
        let path = format!("/api/chats/{}/messages/delete", g.chat);
        ok(&g, &path, json!({"op_id": op, "items": items})).await;
    };
    del("op-mf-del001", 2).await;
    assert!(!tells(&g, g.chat, who, "afraid").await);
    let copy = copy_upto(&g, "op-mf-copy01", None).await;
    assert!(!tells(&g, copy, who, "afraid").await, "it had ended there");
    del("op-mf-del002", 3).await;
    assert!(tells(&g, g.chat, who, "afraid of lakes").await);

    let (g, _, fear, who) = with_an_ended_fact().await;
    let m = change(&g, "op-mf-again1", fear, json!({"ended": []})).await;
    assert_eq!(m["ended"], json!([]));
    assert!(tells(&g, g.chat, who, "afraid").await);
}

#[tokio::test]
async fn a_copy_of_the_chat_knows_where_a_fact_ended() {
    let (g, ids, _, who) = with_an_ended_fact().await;
    let full = copy_upto(&g, "op-mf-copy01", None).await;
    assert!(!tells(&g, full, who, "afraid").await);
    let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{full}/memory"), None)).await;
    let ended = &j[0]["memories"][0]["ended"];
    assert_eq!(ended[0]["chat_id"], full, "{j}");
    assert_ne!(ended[0]["message_id"], ids[2], "{j}");
    let part = copy_upto(&g, "op-mf-copy02", Some(ids[1])).await;
    assert!(tells(&g, part, who, "afraid").await, "not ended yet");
}

/// The fact that took its place can be in the same book.
#[tokio::test]
async fn an_ended_fact_does_not_count_in_other_chats() {
    let (g, _, fear, who) = with_an_ended_fact().await;
    move_book(&g, who).await;
    let chat = json!({"op_id": "op-mf-chat01", "character_id": who});
    let other = ok(&g, "/api/chats", chat).await["chat_id"]
        .as_i64()
        .unwrap();
    assert!(!tells(&g, other, who, "afraid").await);
    // Nor once the chat it ended in is gone for good, until turned on.
    let (me, chat) = (g.me, g.chat);
    g.h.store
        .write(Durability::Full, move |tx| {
            let rev = tx.query_row("SELECT rev FROM chats WHERE id = ?1", [chat], |r| r.get(0))?;
            rt_store::trash::delete(tx, me, rt_store::trash::Kind::Chat, chat, rev)?;
            assert!(rt_store::trash::purge(
                tx,
                me,
                rt_store::trash::Kind::Chat,
                chat
            )?);
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    let m = memory(&g, fear).await;
    assert_eq!((&m["ended"], &m["enabled"]), (&json!([]), &json!(false)));
    assert!(!tells(&g, other, who, "afraid").await);
    change(&g, "op-mf-turn01", fear, json!({"enabled": true})).await;
    assert!(tells(&g, other, who, "afraid").await);
}

/// Sera's fear is learned at message 2; on branch B it is removed. Leaves
/// branch A open, where it holds.
async fn ended_on_the_other_branch() -> (Gen, Vec<i64>, i64, i64) {
    let remove = r#"[{"do":"remove","note":1,"message":1}]"#;
    let g = scripted(&[&[FOUND], &[remove]], 1).await;
    let ids = story(&g).await.to_vec();
    let who = sera(&g).await;
    let d = found(&g, "op-mg-start1", ids[0], ids[2], None).await;
    let fear = id(&ok(&g, &accept(d), nth("op-mg-yes001", 0)).await["memory"]);
    go_to(&g, "op-mg-go0001", ids[2]).await;
    let b = id(&g.say("op-mg-say001", "She learns to swim.").await);
    let d = found(&g, "op-mg-start2", b, b, None).await;
    ok(&g, &accept(d), nth("op-mg-yes002", 0)).await;
    go_to(&g, "op-mg-go0002", ids[3]).await;
    assert!(tells(&g, g.chat, who, "afraid").await, "holds on A");
    (g, ids, fear, who)
}

/// Moves the chat's whole book to her.
async fn move_book(g: &Gen, who: i64) {
    let book = books(g).await[0]["book"].clone();
    let b = json!({"op_id": "op-mg-move01", "base_rev": book["rev"], "scope": format!("character:{who}")});
    ok(g, &format!("/api/memory/books/{}/update", id(&book)), b).await;
}

/// It would go where no other chat uses it, or bring it back on the branch
/// where another took its place.
#[tokio::test]
async fn a_fact_that_ended_on_a_branch_does_not_move_to_every_chat() {
    let (g, _, fear, who) = ended_on_the_other_branch().await;
    let mine =
        json!({"op_id": "op-mg-book01", "name": "Hers", "scope": format!("character:{who}")});
    let hers = id(&ok(&g, "/api/memory/books", mine).await);
    let m = memory(&g, fear).await;
    let path = format!("/api/memory/entries/{fear}/to-character");
    let why = refused(
        &g,
        &path,
        json!({"op_id": "op-mg-move02", "base_rev": m["rev"]}),
    )
    .await;
    assert!(why.contains("ended on a branch"), "{why}");
    let path = format!("/api/memory/entries/{fear}/update");
    let by_hand = json!({"op_id": "op-mg-move03", "base_rev": m["rev"], "book_id": hers});
    assert!(
        refused(&g, &path, by_hand)
            .await
            .contains("ended on a branch")
    );
    assert_eq!(memory(&g, fear).await, m);
    assert!(tells(&g, g.chat, who, "afraid").await);
}

#[tokio::test]
async fn an_end_whose_message_was_edited_is_marked() {
    let (g, ids, fear, _) = with_an_ended_fact().await;
    edit_message(&g, "op-mg-edit01", ids[2], "The water still scares her.").await;
    assert_eq!(memory(&g, fear).await["stale"], true, "no sign of it");
}

#[tokio::test]
async fn a_removal_read_before_an_edit_is_marked() {
    let remove = r#"[{"do":"remove","note":1,"message":1}]"#;
    let g = scripted(&[&[FOUND], &[remove]], 1).await;
    let ids = story(&g).await;
    let d = found(&g, "op-mg-start1", ids[0], ids[1], None).await;
    let fear = id(&ok(&g, &accept(d), nth("op-mg-yes001", 0)).await["memory"]);
    let d = found(&g, "op-mg-start2", ids[2], ids[2], None).await;
    edit_message(&g, "op-mg-edit01", ids[2], "The water still scares her.").await;
    ok(&g, &accept(d), nth("op-mg-yes002", 0)).await;
    assert_eq!(memory(&g, fear).await["stale"], true, "no sign of it");
}

#[tokio::test]
async fn a_purge_that_turns_a_fact_off_raises_its_revision() {
    let (g, _, fear, who) = with_an_ended_fact().await;
    move_book(&g, who).await;
    let before = memory(&g, fear).await;
    let (me, chat) = (g.me, g.chat);
    g.h.store
        .write(Durability::Full, move |tx| {
            let rev = tx.query_row("SELECT rev FROM chats WHERE id = ?1", [chat], |r| r.get(0))?;
            rt_store::trash::delete(tx, me, rt_store::trash::Kind::Chat, chat, rev)?;
            rt_store::trash::purge(tx, me, rt_store::trash::Kind::Chat, chat)?;
            Ok::<_, rt_store::StoreError>(())
        })
        .await
        .unwrap();
    let after = memory(&g, fear).await;
    assert_eq!(
        (&before["enabled"], &after["enabled"]),
        (&json!(true), &json!(false))
    );
    assert_ne!(
        before["rev"], after["rev"],
        "changed under the same revision"
    );
}

/// Ann leaves, misses a message and comes back. Gives that message.
async fn while_away(g: &Gen, ann: i64) -> i64 {
    let members = async |op: &str, path: &str| {
        let rev = chat_view(g, g.chat).await["rev"].clone();
        let b = json!({"op_id": op, "character_id": ann, "base_rev": rev});
        ok(g, &format!("/api/chats/{}/{path}", g.chat), b).await;
    };
    members("op-mf-left01", "members/remove").await;
    let missed = id(&g.say("op-mf-say002", "While Ann is away.").await);
    members("op-mf-back01", "members").await;
    missed
}

/// Ann is there for OLD, away while it changes to NEW, and back again. Gives
/// the message she missed and her id. She only knows what she was there for.
async fn with_a_missed_change(answers: &[&[&str]]) -> (Gen, i64, i64) {
    let one = r#"[{"do":"add","text":"OLD","message":1}]"#;
    let change = r#"[{"do":"change","note":1,"text":"NEW","message":1}]"#;
    let (one, change) = ([one], [change]);
    let mut all: Vec<&[&str]> = vec![&one, &change];
    all.extend(answers);
    let g = scripted(&all, 1).await;
    story(&g).await;
    let ann = add_ann(&g).await;
    let there = id(&g.say("op-mf-say001", "Ann, welcome aboard.").await);
    let d = found(&g, "op-mf-start1", there, there, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    let missed = while_away(&g, ann).await;
    set_knows(&g, "op-mf-hist01", ann, "all").await;
    let d = found(&g, "op-mf-start2", missed, missed, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes002", 0)).await;
    assert!(tells(&g, g.chat, ann, "NEW").await);
    assert!(!tells(&g, g.chat, ann, "OLD").await, "she knows it changed");
    set_knows(&g, "op-mf-hist02", ann, "present").await;
    (g, missed, ann)
}

#[tokio::test]
async fn who_missed_the_end_still_has_the_old_fact() {
    let (g, _, ann) = with_a_missed_change(&[]).await;
    for (op, knows) in [("op-mf-hist03", "summary"), ("op-mf-hist04", "present")] {
        set_knows(&g, op, ann, knows).await;
        assert!(!tells(&g, g.chat, ann, "NEW").await, "{knows}: leaked");
        assert!(tells(&g, g.chat, ann, "OLD").await, "{knows}: has neither");
    }
    let copy = copy_upto(&g, "op-mf-copy01", None).await;
    assert!(!tells(&g, copy, ann, "NEW").await, "the copy leaks");
    assert!(tells(&g, copy, ann, "OLD").await, "the copy has neither");
}

/// Find facts reads the old fact for her too, and it can end once more, at a
/// message she is there for.
#[tokio::test]
async fn who_missed_the_end_can_learn_of_a_later_one() {
    let later = r#"[{"do":"change","note":1,"text":"LATER","message":1}]"#;
    let (g, _, ann) = with_a_missed_change(&[&[later]]).await;
    let back = id(&g.say("op-mf-say003", "Ann is back.").await);
    let d = found(&g, "op-mf-start3", back, back, Some(ann)).await;
    let read = sent(&g, 2);
    assert!(read.contains("OLD") && !read.contains("NEW"), "{read}");
    ok(&g, &accept(d), nth("op-mf-yes003", 0)).await;
    assert!(tells(&g, g.chat, ann, "LATER").await);
    assert!(!tells(&g, g.chat, ann, "OLD").await, "she was there for it");
}

/// The message Ann missed is deleted from the middle. A copy up to a later one
/// gives her the same facts as the chat (#1040, #1059).
#[tokio::test]
async fn copy_has_the_facts_of_the_chat_when_the_missed_end_was_deleted() {
    let (g, missed, ann) = with_a_missed_change(&[]).await;
    let later = id(&g.say("op-mf-say003", "Later.").await);
    delete(&g, "op-mf-del001", missed).await;
    // The user looks at it and saves it, which clears the mark.
    let old = id(&noted(&g, g.chat, "OLD").await);
    let old = change(&g, "op-mf-edit01", old, json!({"content": "OLD"})).await;
    assert_eq!(old["stale"], false);
    let all = ["summary", "present", "all"];
    for (n, knows) in all.into_iter().enumerate() {
        set_knows(&g, &format!("op-mf-set{n:03}"), ann, knows).await;
        let copy = copy_upto(&g, &format!("op-mf-copy{n:02}"), Some(later)).await;
        assert_eq!(noted(&g, copy, "OLD").await["stale"], false, "{knows}");
        // As it was copied, and when that is changed later in the copy.
        for (m, then) in [knows].into_iter().chain(all).enumerate() {
            if m > 0 {
                set_knows_in(&g, copy, &format!("op-mf-set{n}{m}x"), ann, then).await;
            }
            let everything = then == "all";
            let told = [
                tells(&g, copy, ann, "OLD").await,
                tells(&g, copy, ann, "NEW").await,
            ];
            assert_eq!(told, [!everything, everything], "{knows}, then {then}");
        }
    }
}

/// She was there for the end, so it is over for her in the copy as well.
#[tokio::test]
async fn copy_leaves_a_fact_behind_whose_deleted_end_was_seen() {
    let later = r#"[{"do":"change","note":1,"text":"LATER","message":1}]"#;
    let (g, _, ann) = with_a_missed_change(&[&[later]]).await;
    let back = id(&g.say("op-mf-say003", "Ann is back.").await);
    let d = found(&g, "op-mf-start3", back, back, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes003", 0)).await;
    let last = id(&g.say("op-mf-say004", "Later.").await);
    delete(&g, "op-mf-del001", back).await;
    let copy = copy_upto(&g, "op-mf-copy01", Some(last)).await;
    assert!(tells(&g, copy, ann, "LATER").await);
    assert!(!tells(&g, copy, ann, "OLD").await, "she knows it changed");
}

/// Ann is there for OLD and misses a message, and is there for the next one.
/// Then the model reads all three for her, and `answer` names no message.
/// Gives the last message and her id. She only knows what she was there for.
async fn with_an_unnamed_message(answer: &str, more: &[&[&str]]) -> (Gen, i64, i64) {
    let one = [r#"[{"do":"add","text":"OLD","message":1}]"#];
    let answer = [answer];
    let mut all: Vec<&[&str]> = vec![&one, &answer];
    all.extend(more);
    let g = scripted(&all, 1).await;
    story(&g).await;
    let ann = add_ann(&g).await;
    let there = id(&g.say("op-mf-say001", "Ann, welcome aboard.").await);
    let d = found(&g, "op-mf-start1", there, there, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes001", 0)).await;
    while_away(&g, ann).await;
    let back = id(&g.say("op-mf-say003", "Ann is back.").await);
    set_knows(&g, "op-mf-hist01", ann, "all").await;
    let d = found(&g, "op-mf-start2", there, back, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes002", 0)).await;
    (g, back, ann)
}

/// Whether Ann gets OLD and NEW, for each thing she can know.
async fn old_and_new(g: &Gen, chat: i64, ann: i64, op: &str) -> Vec<[bool; 2]> {
    let mut out = Vec::new();
    for knows in ["all", "summary", "present"] {
        set_knows_in(g, chat, &format!("op-mf-{op}-{knows}"), ann, knows).await;
        out.push([
            tells(g, chat, ann, "OLD").await,
            tells(g, chat, ann, "NEW").await,
        ]);
    }
    out
}

/// It can come from the message she missed (#1049). The same in copies, also
/// when that message was deleted.
#[tokio::test]
async fn an_end_without_a_message_counts_for_who_was_there_for_all_that_was_read() {
    let (old, new, neither) = ([true, false], [false, true], [false, false]);
    for (answer, knows_all) in [
        (r#"[{"do":"change","note":1,"text":"NEW"}]"#, new),
        (r#"[{"do":"remove","note":1}]"#, neither),
    ] {
        let (g, back, ann) = with_an_unnamed_message(answer, &[]).await;
        let expected = [knows_all, old, old];
        assert_eq!(old_and_new(&g, g.chat, ann, "chat").await, expected);
        g.say("op-mf-say004", "Later.").await;
        let missed = g.message(back).await["parent_id"].as_i64().unwrap();
        for deleted in [false, true] {
            if deleted {
                delete(&g, "op-mf-del001", missed).await;
            }
            for upto in [None, Some(back)] {
                let n = format!("{}{}", u8::from(deleted), u8::from(upto.is_some()));
                let copy = copy_upto(&g, &format!("op-mf-copy{n}"), upto).await;
                let got = old_and_new(&g, copy, ann, &n).await;
                assert_eq!(got, expected, "deleted: {deleted}, up to: {upto:?}");
            }
        }
    }
}

/// The end is still at the last message read: a branch without it keeps OLD.
#[tokio::test]
async fn an_end_without_a_message_leaves_the_other_branches_alone() {
    let change = r#"[{"do":"change","note":1,"text":"NEW"}]"#;
    let (g, back, ann) = with_an_unnamed_message(change, &[]).await;
    let missed = g.message(back).await["parent_id"].as_i64().unwrap();
    let copy = copy_upto(&g, "op-mf-copy01", Some(missed)).await;
    go_to(&g, "op-mf-go0001", missed).await;
    g.say("op-mf-say004", "Another way.").await;
    for chat in [g.chat, copy] {
        let got = old_and_new(&g, chat, ann, &format!("c{chat}")).await;
        assert_eq!(got, [[true, false]; 3]);
    }
}

/// She learns of it at the same message. That one end is enough for all.
#[tokio::test]
async fn an_end_she_was_there_for_takes_the_place_of_the_unsure_one() {
    let remove = r#"[{"do":"remove","note":1}]"#;
    let (g, back, ann) = with_an_unnamed_message(remove, &[&[remove]]).await;
    set_knows(&g, "op-mf-hist02", ann, "present").await;
    let d = found(&g, "op-mf-start3", back, back, Some(ann)).await;
    ok(&g, &accept(d), nth("op-mf-yes003", 0)).await;
    assert!(!tells(&g, g.chat, ann, "OLD").await, "she was there for it");
    let old = noted(&g, g.chat, "OLD").await;
    let at = json!([{"chat_id": g.chat, "message_id": back}]);
    assert_eq!(old["ended"], at);
    // A client names an end by its message alone.
    let old = change(&g, "op-mf-edit01", id(&old), json!({"ended": at})).await;
    assert_eq!(old["ended"], at);
    change(&g, "op-mf-edit02", id(&old), json!({"ended": []})).await;
    assert!(tells(&g, g.chat, ann, "OLD").await, "taken back");
}
