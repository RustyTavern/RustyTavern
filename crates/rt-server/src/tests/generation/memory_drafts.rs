// SPDX-License-Identifier: AGPL-3.0-or-later

//! Scene memories (MEM-02): the model writes one about a range of
//! messages, and it waits for review until the user saves or discards it.

use rt_store::generations as gens;

use super::*;

const ANSWER: &[&str] = &[
    "Title: The gate\n",
    "Keywords: gate, Rin\n",
    "Memory: They met",
    " at the gate.",
];
pub(super) const TEXT: &str = "They met at the gate.";

pub(super) async fn post(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    (s, j)
}

pub(super) async fn ok(g: &Gen, path: &str, body: Value) -> Value {
    let (s, j) = post(g, path, body).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

pub(super) async fn refused(g: &Gen, path: &str, body: Value) -> String {
    let (s, j) = post(g, path, body).await;
    assert!(s.is_client_error(), "{path}: {j}");
    j.to_string()
}

async fn read(g: &Gen, path: &str) -> Value {
    let (s, _, j) = send(&g.h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

pub(super) async fn scripted(replies: &[&[&str]], delay_ms: u64) -> Gen {
    let fake = FakeKobold::start_script(replies, Duration::from_millis(delay_ms)).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

/// Four messages after the greeting.
pub(super) async fn story(g: &Gen) -> Vec<i64> {
    let mut ids = Vec::new();
    for (i, text) in ["I am Rin.", "The gate is shut.", "Use the key.", "Onward."]
        .iter()
        .enumerate()
    {
        let m = g.say(&format!("op-md-say-{i}"), text).await;
        ids.push(m["id"].as_i64().unwrap());
    }
    ids
}

fn drafts_path(g: &Gen) -> String {
    format!("/api/chats/{}/memory/drafts", g.chat)
}

fn ask(op: &str, first: i64, last: i64, book: Option<i64>) -> Value {
    json!({"op_id": op, "range": {"first": first, "last": last}, "book_id": book})
}

/// Asks for a memory and waits until it is written.
async fn written(g: &Gen, op: &str, first: i64, last: i64) -> i64 {
    let job = ok(g, &drafts_path(g), ask(op, first, last, None)).await;
    let id = job["id"].as_i64().unwrap();
    g.finished(id).await;
    id
}

pub(super) async fn drafts(g: &Gen) -> Vec<Value> {
    read(g, &drafts_path(g)).await.as_array().unwrap().clone()
}

pub(super) async fn draft_ids(g: &Gen) -> Vec<i64> {
    let list = drafts(g).await;
    list.iter()
        .map(|d| d["generation"]["id"].as_i64().unwrap())
        .collect()
}

pub(super) async fn save(g: &Gen, op: &str, id: i64, more: Value) -> Value {
    let mut body = json!({"op_id": op, "title": "The gate", "content": TEXT, "keywords": ["gate"]});
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    ok(g, &format!("/api/memory/drafts/{id}/save"), body).await
}

pub(super) async fn rewrite(g: &Gen, op: &str, id: i64) -> i64 {
    let path = format!("/api/memory/drafts/{id}/rewrite");
    ok(g, &path, json!({"op_id": op})).await["id"]
        .as_i64()
        .unwrap()
}

pub(super) async fn cancel(g: &Gen, op: &str, id: i64) {
    let path = format!("/api/generations/{id}/cancel");
    ok(g, &path, json!({"op_id": op})).await;
    g.finished(id).await;
}

pub(super) async fn books(g: &Gen) -> Vec<Value> {
    let path = format!("/api/chats/{}/memory", g.chat);
    read(g, &path).await.as_array().unwrap().clone()
}

pub(super) async fn prompt(g: &Gen) -> String {
    let path = format!("/api/chats/{}/prompt", g.chat);
    ok(g, &path, json!({"kind": "new"})).await["prompt"]
        .as_str()
        .unwrap()
        .to_string()
}

pub(super) async fn set(g: &Gen, op: &str, key: &str, value: Value) {
    let change = json!({"scope": "user", "key": key, "value": value, "base_rev": 0});
    let body = json!({"op_id": op, "changes": [change]});
    ok(g, "/api/settings", body).await;
}

/// Hides a message or shows it again.
pub(super) async fn hide(g: &Gen, op: &str, id: i64, hidden: bool) {
    let rev = g.message(id).await["rev"].clone();
    let path = format!("/api/messages/{id}/edit");
    ok(
        g,
        &path,
        json!({"op_id": op, "base_rev": rev, "hidden": hidden}),
    )
    .await;
}

pub(super) fn sent(g: &Gen, n: usize) -> String {
    g.fake.requests()[n]["prompt"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_scene_becomes_a_memory_once_it_is_saved() {
    let g = setup(ANSWER, 1).await;
    let ids = story(&g).await;
    hide(&g, "op-md-hide1", ids[1], true).await;

    let body = ask("op-md-start1", ids[0], ids[2], None);
    let job = ok(&g, &drafts_path(&g), body.clone()).await;
    let id = job["id"].as_i64().unwrap();
    assert_eq!(
        (&job["owner"], &job["kind"], &job["priority"], &job["label"]),
        (
            &json!("core:memory"),
            &json!("text"),
            &json!(0),
            &json!("Memory of 2 messages")
        )
    );
    // The same request again is the same job.
    assert_eq!(ok(&g, &drafts_path(&g), body).await["id"], id);
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.requests().len(), 1);
    let asked = sent(&g, 0);
    assert!(
        asked.contains("You: I am Rin.\n\nYou: Use the key."),
        "{asked}"
    );
    assert!(!asked.contains("is shut"), "hidden: {asked}");
    assert!(!asked.contains("Onward") && !asked.contains("Welcome."));
    assert!(asked.contains("between You and Seraphina"), "{asked}");
    assert!(asked.contains("Title: a short name"), "{asked}");
    assert_eq!(g.fake.requests()[0]["max_length"], 600);

    let list = drafts(&g).await;
    assert_eq!(list.len(), 1);
    let d = &list[0];
    assert_eq!(
        (&d["title"], &d["content"], &d["keywords"], &d["messages"]),
        (
            &json!("The gate"),
            &json!(TEXT),
            &json!(["gate", "Rin"]),
            &json!(2)
        )
    );
    assert_eq!(d["range"], json!({"first": ids[0], "last": ids[2]}));
    assert!(books(&g).await.is_empty(), "no book before it is needed");
    assert!(!prompt(&g).await.contains(TEXT), "not saved yet");

    let path = format!("/api/memory/drafts/{id}/save");
    let body =
        json!({"op_id": "op-md-save01", "title": "Gate", "content": TEXT, "keywords": ["gate"]});
    let saved = ok(&g, &path, body.clone()).await;
    assert_eq!(ok(&g, &path, body).await, saved, "a retry saves it once");
    let m = &saved["memory"];
    assert_eq!(
        (&m["title"], &m["source"], &m["mode"], &m["ranges"]),
        (
            &json!("Gate"),
            &json!("generated"),
            &json!("always"),
            &json!([{"first": ids[0], "last": ids[2]}])
        )
    );
    assert!(m["prompt"].as_str().unwrap().contains("one scene"), "{m}");
    let all = books(&g).await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["book"]["scope"], format!("chat:{}", g.chat));
    assert_eq!(all[0]["memories"].as_array().unwrap().len(), 1);
    assert!(drafts(&g).await.is_empty());
    let p = prompt(&g).await;
    assert!(p.contains(TEXT) && p.contains("Onward."), "{p}");
    assert!(!p.contains("I am Rin.") && !p.contains("Use the key."));

    let again = json!({"op_id": "op-md-save02", "content": TEXT});
    assert!(refused(&g, &path, again).await.contains("already saved"));
}

#[tokio::test]
async fn an_edited_draft_is_the_users_text_and_can_go_to_another_book() {
    let g = setup(&["They met and ", "said little."], 1).await;
    let ids = story(&g).await;
    let scope = json!(format!("chat:{}", g.chat));
    let mut made = Vec::new();
    for name in ["One", "Two"] {
        let body = json!({"op_id": format!("op-md-book{name}"), "name": name, "scope": scope});
        made.push(
            ok(&g, "/api/memory/books", body).await["id"]
                .as_i64()
                .unwrap(),
        );
    }
    let id = written(&g, "op-md-start1", ids[0], ids[1]).await;
    // Not in the form asked for: kept whole, without a title.
    let d = &drafts(&g).await[0];
    assert_eq!(
        (&d["title"], &d["content"], &d["keywords"]),
        (&json!(""), &json!("They met and said little."), &json!([]))
    );
    let more = json!({"mode": "keyword", "book_id": made[1]});
    let m = save(&g, "op-md-save01", id, more).await["memory"].clone();
    assert_eq!(
        (&m["book_id"], &m["mode"], &m["source"], &m["prompt"]),
        (
            &json!(made[1]),
            &json!("keyword"),
            &json!("manual"),
            &Value::Null
        )
    );

    // The next scene's job reads the memory before it.
    ok(
        &g,
        &drafts_path(&g),
        ask("op-md-start2", ids[2], ids[3], Some(made[1])),
    )
    .await;
    let next = draft_ids(&g).await[0];
    g.finished(next).await;
    let asked = sent(&g, 1);
    let at = |t: &str| asked.find(t).unwrap_or_else(|| panic!("{t}: {asked}"));
    assert!(at("The gate: They met at the gate.") < at("Use the key."));

    // A book of a character who is not in this chat.
    let other = add_character(&g.h.store, g.me).await;
    let body = json!({"op_id": "op-md-bookC", "name": "C", "scope": format!("character:{other}")});
    let far = ok(&g, "/api/memory/books", body).await["id"].as_i64();
    let why = refused(
        &g,
        &drafts_path(&g),
        ask("op-md-start3", ids[2], ids[3], far),
    )
    .await;
    assert!(why.contains("not used in this chat"), "{why}");
    let path = format!("/api/memory/drafts/{next}/save");
    let body = json!({"op_id": "op-md-save02", "content": "x", "book_id": far});
    assert!(refused(&g, &path, body).await.contains("not used in this"));
    assert_eq!(draft_ids(&g).await, [next], "still waits");
}

#[tokio::test]
async fn saving_asks_when_messages_changed_or_are_covered_already() {
    let g = setup(ANSWER, 1).await;
    let ids = story(&g).await;
    let first = written(&g, "op-md-start1", ids[0], ids[1]).await;
    let second = written(&g, "op-md-start2", ids[1], ids[3]).await;
    assert_eq!(draft_ids(&g).await, [first, second], "both wait");
    let one = save(&g, "op-md-save01", first, json!({})).await["memory"].clone();

    let asked = save(&g, "op-md-save02", second, json!({})).await;
    assert_eq!(
        (&asked["memory"], &asked["changed"]),
        (&Value::Null, &json!(false))
    );
    assert_eq!(asked["overlaps"], json!([one]));
    assert_eq!(books(&g).await[0]["book"]["memories"], 1);

    // Hidden and shown again is no change; hidden is.
    hide(&g, "op-md-hide1", ids[2], true).await;
    let fine = json!({"overlap_ok": true});
    let asked = save(&g, "op-md-save03", second, fine.clone()).await;
    assert_eq!(
        (&asked["memory"], &asked["changed"], &asked["overlaps"]),
        (&Value::Null, &json!(true), &json!([]))
    );
    hide(&g, "op-md-hide2", ids[2], false).await;
    // The last message goes: what is left is covered.
    let gone = json!({"id": ids[3], "base_rev": g.message(ids[3]).await["rev"]});
    let body = json!({"op_id": "op-md-del01", "items": [gone]});
    ok(&g, &format!("/api/chats/{}/messages/delete", g.chat), body).await;
    let asked = save(&g, "op-md-save04", second, fine).await;
    assert_eq!(asked["changed"], true);
    let anyway = json!({"overlap_ok": true, "changed_ok": true});
    let m = save(&g, "op-md-save05", second, anyway).await["memory"].clone();
    assert_eq!(m["ranges"], json!([{"first": ids[1], "last": ids[2]}]));
    assert!(drafts(&g).await.is_empty());
}

#[tokio::test]
async fn a_scene_that_cannot_be_read_is_refused_before_anything_is_sent() {
    let g = setup(ANSWER, 1).await;
    let mut ids = story(&g).await;
    for i in 0..6 {
        let m = g
            .say(&format!("op-md-long{i}"), &"many words ".repeat(120))
            .await;
        ids.push(m["id"].as_i64().unwrap());
    }
    set(&g, "op-md-set01", "context_length", json!(2048)).await;
    let why = refused(
        &g,
        &drafts_path(&g),
        ask("op-md-start1", ids[4], ids[9], None),
    )
    .await;
    assert!(why.contains("these 6 messages are too long"), "{why}");
    let fit: usize = why
        .split("only the first ")
        .nth(1)
        .and_then(|t| t.split(' ').next()?.parse().ok())
        .unwrap();
    assert!((1..6).contains(&fit), "{why}");
    // That many do fit, and one more does not.
    let more = ask("op-md-start2", ids[4], ids[4 + fit], None);
    refused(&g, &drafts_path(&g), more).await;
    let id = written(&g, "op-md-start3", ids[4], ids[3 + fit]).await;
    assert_eq!(g.job(id).await["status"], "done");
    assert_eq!(g.fake.requests().len(), 1);

    hide(&g, "op-md-hide1", ids[0], true).await;
    for (op, first, last, why) in [
        ("op-md-bad001", ids[0], ids[0], "nothing to remember"),
        ("op-md-bad002", ids[2], ids[1], "one branch"),
        ("op-md-bad003", ids[2], 9999, "not found"),
    ] {
        let said = refused(&g, &drafts_path(&g), ask(op, first, last, None)).await;
        assert!(said.contains(why), "{said}");
    }
    let other = json!({"op_id": "op-md-chat2", "character_id": 1});
    let other = ok(&g, "/api/chats", other).await["chat_id"].clone();
    let path = format!("/api/chats/{other}/memory/drafts");
    let said = refused(&g, &path, ask("op-md-bad004", ids[1], ids[2], None)).await;
    assert!(said.contains("another chat"), "{said}");
}

#[tokio::test]
async fn written_again_with_the_settings_of_now_it_takes_the_old_drafts_place() {
    let g = scripted(&[ANSWER, &["Second take."], &["Third."]], 1).await;
    let ids = story(&g).await;
    let old = written(&g, "op-md-start1", ids[0], ids[1]).await;
    set(
        &g,
        "op-md-set01",
        "memory_prompt",
        json!("Only {{char}}'s side."),
    )
    .await;
    set(&g, "op-md-set02", "memory_max_tokens", json!(90)).await;

    let gone = rewrite(&g, "op-md-again1", old).await;
    assert_eq!(rewrite(&g, "op-md-again1", old).await, gone, "a retry");
    g.finished(gone).await;
    assert_eq!(draft_ids(&g).await, [gone], "the new one, not both");
    let asked = sent(&g, 1);
    assert!(asked.contains("Only Seraphina's side."), "{asked}");
    assert!(asked.contains("Title: a short name"), "{asked}");
    assert_eq!(g.fake.requests()[1]["max_length"], 90);

    // Saving the newest is done with all of them.
    let last = rewrite(&g, "op-md-again2", gone).await;
    g.finished(last).await;
    assert_eq!(draft_ids(&g).await, [last]);
    save(&g, "op-md-save01", last, json!({})).await;
    assert!(drafts(&g).await.is_empty());
}

#[tokio::test]
async fn a_failed_rewrite_gives_the_draft_back() {
    let g = scripted(&[ANSWER, &[""]], 1).await;
    let ids = story(&g).await;
    let old = written(&g, "op-md-start1", ids[0], ids[1]).await;
    let empty = rewrite(&g, "op-md-again1", old).await;
    g.finished(empty).await;
    assert_eq!(draft_ids(&g).await, [old, empty], "and says it failed");
    // Trying the failed one again still stands in for the first.
    let third = rewrite(&g, "op-md-again2", empty).await;
    g.finished(third).await;
    assert_eq!(draft_ids(&g).await, [old, third]);
    let path = format!("/api/memory/drafts/{third}/discard");
    ok(&g, &path, json!({"op_id": "op-md-drop1"})).await;
    assert_eq!(draft_ids(&g).await, [old]);
    let path = format!("/api/memory/drafts/{old}/discard");
    ok(&g, &path, json!({"op_id": "op-md-drop2"})).await;
    assert!(drafts(&g).await.is_empty());
    assert!(books(&g).await.is_empty());
}

#[tokio::test]
async fn stopping_keeps_what_was_written_and_blocks_neither_summary_nor_reply() {
    let tokens: Vec<String> = (0..200).map(|i| format!("w{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 20).await;
    let ids = story(&g).await;
    let job = ok(
        &g,
        &drafts_path(&g),
        ask("op-md-start1", ids[0], ids[1], None),
    )
    .await;
    let id = job["id"].as_i64().unwrap();
    g.wait(id, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    assert_eq!(drafts(&g).await[0]["content"], "", "still being written");
    let path = format!("/api/memory/drafts/{id}/save");
    let body = json!({"op_id": "op-md-early", "content": "x"});
    let said = refused(&g, &path, body).await;
    assert!(said.contains("still being written"), "{said}");
    // A queued one that is stopped leaves nothing behind.
    let queued = ok(
        &g,
        &drafts_path(&g),
        ask("op-md-start2", ids[2], ids[3], None),
    )
    .await;
    cancel(&g, "op-md-stop1", queued["id"].as_i64().unwrap()).await;
    cancel(&g, "op-md-stop2", id).await;
    let list = drafts(&g).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["generation"]["status"], "cancelled");
    assert!(list[0]["content"].as_str().unwrap().starts_with("w0"));

    let path = format!("/api/chats/{}/summary/generate", g.chat);
    let sum = ok(&g, &path, json!({"op_id": "op-md-sum01", "base_rev": 0})).await;
    let (s, reply) = g.generate("op-md-reply1", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    for (op, j) in [("op-md-stop3", sum), ("op-md-stop4", reply)] {
        cancel(&g, op, j["id"].as_i64().unwrap()).await;
    }
}

#[tokio::test]
async fn a_draft_survives_a_restart_and_the_cleanup() {
    let g = setup(ANSWER, 1).await;
    let ids = story(&g).await;
    let half = written(&g, "op-md-start1", ids[0], ids[1]).await;
    let none = written(&g, "op-md-start2", ids[2], ids[3]).await;
    let waits = written(&g, "op-md-start3", ids[0], ids[3]).await;
    // Killed mid-stream, one of them before any text.
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE generations SET status = 'running', finished_at = NULL,
                    output = CASE id WHEN ?1 THEN 'Title: The gate' ELSE '' END
                 WHERE id IN (?1, ?2)",
                [half, none],
            )?;
            gens::recover(tx)
        })
        .await
        .unwrap();
    let list = drafts(&g).await;
    assert_eq!(draft_ids(&g).await, [half, none, waits]);
    assert_eq!(list[0]["generation"]["status"], "interrupted");
    assert_eq!(list[0]["content"], "Title: The gate");
    assert_eq!(list[1]["content"], "");

    let month = gens::UNUSED_KEEP_SECS * 3;
    let later = g.job(waits).await["finished_at"].as_i64().unwrap() + month;
    let prune = async || {
        g.h.store
            .write(Durability::Full, move |tx| gens::prune_at(tx, later))
            .await
            .unwrap()
    };
    assert_eq!(prune().await, 1, "only the one without text");
    assert_eq!(draft_ids(&g).await, [half, waits]);
    save(&g, "op-md-save01", waits, json!({})).await;
    assert_eq!(prune().await, 1, "a saved one goes");
    assert_eq!(draft_ids(&g).await, [half]);
}

/// Part of a memory never costs the user the whole one it was to replace.
#[tokio::test]
async fn a_rewrite_that_ends_early_waits_beside_the_finished_draft() {
    let long: Vec<&str> = std::iter::once("Half").chain([" more"; 200]).collect();
    let g = scripted(&[ANSWER, &long], 20).await;
    let ids = story(&g).await;
    let old = written(&g, "op-md-start1", ids[0], ids[1]).await;
    let half = rewrite(&g, "op-md-again1", old).await;
    assert_eq!(draft_ids(&g).await, [half], "while it is being written");
    // From another device, which still shows the old one.
    let path = format!("/api/memory/drafts/{old}/rewrite");
    let said = refused(&g, &path, json!({"op_id": "op-md-again2"})).await;
    assert!(said.contains("written again already"), "{said}");
    g.wait(half, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    cancel(&g, "op-md-stop1", half).await;
    assert_eq!(draft_ids(&g).await, [old, half]);

    // The same for the other ways to end early.
    for (n, status) in ["error", "interrupted"].into_iter().enumerate() {
        g.h.store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "UPDATE generations SET status = ?2 WHERE id = ?1",
                    (half, status),
                )?;
                Ok::<_, rt_store::StoreError>(n)
            })
            .await
            .unwrap();
        assert_eq!(draft_ids(&g).await, [old, half], "{status}");
    }
    let path = format!("/api/memory/drafts/{half}/discard");
    ok(&g, &path, json!({"op_id": "op-md-drop1"})).await;
    assert_eq!(draft_ids(&g).await, [old]);
    assert_eq!(g.job(old).await["used_at"], Value::Null);
}

#[tokio::test]
async fn an_answer_the_token_limit_cut_off_says_so() {
    let g = setup(ANSWER, 1).await;
    let ids = story(&g).await;
    let whole = written(&g, "op-md-start1", ids[0], ids[1]).await;
    set(&g, "op-md-set01", "memory_max_tokens", json!(3)).await;
    let cut = rewrite(&g, "op-md-again1", whole).await;
    assert_eq!(g.finished(cut).await["status"], "done");
    let list = drafts(&g).await;
    assert_eq!(draft_ids(&g).await, [whole, cut], "it does not replace");
    assert_eq!(
        (&list[0]["cut"], &list[1]["cut"], &list[1]["content"]),
        (&json!(false), &json!(true), &json!("They met"))
    );
    save(&g, "op-md-save01", cut, json!({})).await;
    assert_eq!(draft_ids(&g).await, [whole]);
}

#[tokio::test]
async fn one_user_cannot_reach_another_users_drafts() {
    let g = setup(ANSWER, 1).await;
    let ids = story(&g).await;
    let draft = written(&g, "op-md-start1", ids[0], ids[1]).await;
    let scope = format!("chat:{}", g.chat);
    let body = json!({"op_id": "op-md-book1", "name": "Theirs", "scope": scope});
    let book = ok(&g, "/api/memory/books", body).await["id"].as_i64();
    let body = json!({"op_id": "op-md-chat2", "character_id": 1});
    let mine = ok(&g, "/api/chats", body).await["chat_id"]
        .as_i64()
        .unwrap();
    let path = format!("/api/chats/{mine}/messages");
    let said = ok(&g, &path, json!({"op_id": "op-md-mine1", "text": "Mine."})).await;
    let my_message = said["message"]["id"]
        .as_i64()
        .unwrap_or_else(|| panic!("{said}"));
    // The chat, its draft and its book were Bob's all along.
    let chat = g.chat;
    let bob =
        g.h.store
            .write(Durability::Full, move |tx| {
                let bob = rt_store::users::create(tx, "bob", None, rt_store::users::Role::User)?
                    .unwrap()
                    .id;
                tx.execute("UPDATE chats SET user_id = ?1 WHERE id = ?2", [bob, chat])?;
                tx.execute(
                    "UPDATE generations SET user_id = ?1 WHERE id = ?2",
                    [bob, draft],
                )?;
                tx.execute("UPDATE memory_books SET user_id = ?1", [bob])?;
                Ok::<_, rt_store::StoreError>(bob)
            })
            .await
            .unwrap();

    let (s, _, j) = send(&g.h.app, get(&drafts_path(&g), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let my_drafts = format!("/api/chats/{mine}/memory/drafts");
    let act = |what: &str| format!("/api/memory/drafts/{draft}/{what}");
    for (path, body) in [
        (drafts_path(&g), ask("op-md-spy01", ids[0], ids[1], None)),
        (my_drafts.clone(), ask("op-md-spy02", ids[0], ids[1], None)),
        (
            my_drafts.clone(),
            ask("op-md-spy03", my_message, my_message, book),
        ),
        (act("save"), json!({"op_id": "op-md-spy04", "content": "x"})),
        (act("rewrite"), json!({"op_id": "op-md-spy05"})),
        (act("discard"), json!({"op_id": "op-md-spy06"})),
    ] {
        let (s, j) = post(&g, &path, body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
        assert!(!j.to_string().contains(TEXT), "{j}");
    }
    assert_eq!(read(&g, &my_drafts).await, json!([]));
    let left =
        g.h.store
            .read(move |c| gens::memory_jobs(c, bob, chat))
            .await
            .unwrap();
    assert_eq!(left.len(), 1, "nothing of theirs changed");
    assert_eq!(g.fake.requests().len(), 1);
}
