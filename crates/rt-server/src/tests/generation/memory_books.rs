// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory books over HTTP (MEM-01): changes with revisions and `op_id`s,
//! and what the next prompt has of them and leaves out for them.

use super::*;

async fn post(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(g: &Gen, path: &str, body: Value) -> Value {
    let (s, j) = post(g, path, body).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn read(g: &Gen, path: &str) -> Value {
    let (s, _, j) = send(&g.h.app, get(path, None)).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn book(g: &Gen, op: &str, name: &str, scope: String) -> i64 {
    let body = json!({"op_id": op, "name": name, "scope": scope});
    ok(g, "/api/memory/books", body).await["id"]
        .as_i64()
        .unwrap()
}

/// Adds a memory that covers `first` to `last`, with `more` set on it.
async fn remember(g: &Gen, op: &str, book: i64, text: &str, at: (i64, i64), more: Value) -> i64 {
    let mut body = more;
    body["op_id"] = json!(op);
    body["content"] = json!(text);
    body["ranges"] = json!([{"first": at.0, "last": at.1}]);
    ok(g, &format!("/api/memory/books/{book}/memories"), body).await["id"]
        .as_i64()
        .unwrap()
}

async fn say(g: &Gen, op: &str, text: &str) -> i64 {
    g.say(op, text).await["id"].as_i64().unwrap()
}

async fn set(g: &Gen, op: &str, key: &str, value: Value) {
    let scope = format!("chat:{}", g.chat);
    let change = json!({"scope": scope, "key": key, "value": value, "base_rev": 0});
    ok(
        g,
        "/api/settings",
        json!({"op_id": op, "changes": [change]}),
    )
    .await;
}

async fn preview_of(g: &Gen, chat: i64, target: Option<i64>) -> (String, Value) {
    let body = json!({"kind": "new", "target": target});
    let p = ok(g, &format!("/api/chats/{chat}/prompt"), body).await;
    (p["prompt"].as_str().unwrap().to_string(), p)
}

async fn preview(g: &Gen) -> (String, Value) {
    preview_of(g, g.chat, None).await
}

#[tokio::test]
async fn changes_retry_safely_and_conflict_on_a_stale_revision() {
    let g = setup(&["ok"], 1).await;
    let id = say(&g, "op-mb-say001", "first").await;
    let scope = format!("chat:{}", g.chat);
    let new = json!({"op_id": "op-mb-book01", "name": "Scenes", "scope": scope});
    let b = ok(&g, "/api/memory/books", new.clone()).await;
    assert_eq!(ok(&g, "/api/memory/books", new).await, b);
    let list = read(&g, &format!("/api/memory/books?scope={scope}")).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");

    let path = format!("/api/memory/books/{}/memories", b["id"]);
    let new = json!({"op_id": "op-mb-mem001", "content": "They met.", "keywords": ["gate"],
                     "ranges": [{"first": id, "last": id}]});
    let m = ok(&g, &path, new.clone()).await;
    assert_eq!(ok(&g, &path, new).await, m);
    assert_eq!(
        (&m["mode"], &m["enabled"]),
        (&json!("always"), &json!(true))
    );
    assert_eq!((&m["chat_id"], &m["tier"]), (&json!(g.chat), &json!(1)));
    let full = read(&g, &format!("/api/memory/books/{}", b["id"])).await;
    assert_eq!(full["memories"], json!([m]));
    let of_chat = read(&g, &format!("/api/chats/{}/memory", g.chat)).await;
    assert_eq!(of_chat, json!([full]));

    let path = format!("/api/memory/entries/{}", m["id"]);
    let edit = json!({"op_id": "op-mb-edit01", "base_rev": 1, "content": "They met twice."});
    let edited = ok(&g, &format!("{path}/update"), edit.clone()).await;
    assert_eq!(ok(&g, &format!("{path}/update"), edit).await, edited);
    assert_eq!(edited["rev"], 2);
    // Another tab still on revision 1.
    let late = json!({"op_id": "op-mb-edit02", "base_rev": 1, "content": "Lost."});
    let (s, j) = post(&g, &format!("{path}/update"), late).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["current_rev"], 2);
    assert_eq!(j["current"]["content"], "They met twice.");
    let versions = read(&g, &format!("{path}/versions")).await;
    assert_eq!(versions[1]["content"], "They met.");
    let back = json!({"op_id": "op-mb-back01", "base_rev": 2, "rev": 1});
    let back = ok(&g, &format!("{path}/restore"), back).await;
    assert_eq!(
        (&back["rev"], &back["content"]),
        (&json!(3), &json!("They met."))
    );

    let path = format!("/api/memory/books/{}/update", b["id"]);
    let named = json!({"op_id": "op-mb-name01", "base_rev": 1, "name": "Days", "priority": 4});
    assert_eq!(ok(&g, &path, named).await["rev"], 2);
    let late = json!({"op_id": "op-mb-name02", "base_rev": 1, "name": "Nights"});
    let (s, j) = post(&g, &path, late).await;
    assert_eq!(
        (s, &j["current"]["name"]),
        (StatusCode::CONFLICT, &json!("Days"))
    );

    // The trash, and back.
    let gone = json!({"op_id": "op-mb-del001", "kind": "memory", "id": m["id"], "base_rev": 3});
    ok(&g, "/api/trash/delete", gone).await;
    assert!(!preview(&g).await.0.contains("They met."));
    let back = json!({"op_id": "op-mb-res001", "kind": "memory", "id": m["id"]});
    ok(&g, "/api/trash/restore", back).await;
    assert!(preview(&g).await.0.contains("They met."));

    let user = g.me;
    let kinds: Vec<String> =
        g.h.store
            .read(move |c| {
                let mut st = c.prepare(
                    "SELECT DISTINCT kind FROM events WHERE user_id = ?1 AND kind LIKE 'memory%'
                     ORDER BY kind",
                )?;
                let rows = st.query_map([user], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap();
    assert_eq!(kinds, ["memory", "memory_book"], "open tabs hear of it");
}

#[tokio::test]
async fn an_always_on_memory_stands_in_for_its_messages() {
    let g = setup(&["ok"], 1).await;
    say(&g, "op-ms-say001", "alpha-line").await;
    let bravo = say(&g, "op-ms-say002", "bravo-line").await;
    let charlie = say(&g, "op-ms-say003", "charlie-line").await;
    say(&g, "op-ms-say004", "delta-line").await;
    let scope = format!("chat:{}", g.chat);
    let scenes = book(&g, "op-ms-book01", "Scenes", scope).await;
    let more = json!({"title": "The gate"});
    let m = remember(
        &g,
        "op-ms-mem001",
        scenes,
        "GATE-SCENE",
        (bravo, charlie),
        more,
    )
    .await;

    let (prompt, p) = preview(&g).await;
    assert!(prompt.contains("GATE-SCENE"), "{prompt}");
    assert!(!prompt.contains("bravo-line") && !prompt.contains("charlie-line"));
    // What it does not cover stays, before and after.
    assert!(prompt.contains("alpha-line") && prompt.contains("delta-line"));
    let used = &p["lore"][0];
    assert_eq!(
        (&used["book"], &used["entry"]),
        (&json!("Scenes"), &json!("The gate"))
    );
    assert_eq!(
        (&used["memory_id"], &used["why"]),
        (&json!(m), &json!("constant"))
    );
    assert!(p.get("memories_left_out").is_none(), "{p}");

    // The reply sends the same and remembers which memories it had.
    let (_, j) = g.generate("op-ms-gen001", json!({"kind": "new"})).await;
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(sent.contains("GATE-SCENE") && !sent.contains("bravo-line"));
    let lore = read(&g, &format!("/api/messages/{}/lore", done["message_id"])).await;
    assert_eq!(lore["entries"][0]["memory_id"], m);

    // Beside a summary, which covers from the start.
    let summary = json!({"op_id": "op-ms-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": bravo});
    ok(&g, &format!("/api/chats/{}/summary", g.chat), summary).await;
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("SUMMARY") && prompt.contains("delta-line"));
    assert!(!prompt.contains("alpha-line") && !prompt.contains("charlie-line"));

    // With the setting off everything the summary leaves is there.
    set(&g, "op-ms-set001", "memory_hide", json!(false)).await;
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("GATE-SCENE") && prompt.contains("charlie-line"));
}

#[tokio::test]
async fn a_memory_that_is_not_there_for_sure_hides_nothing() {
    let g = setup(&["ok"], 1).await;
    let alpha = say(&g, "op-mk-say001", "alpha-line about the lantern").await;
    say(&g, "op-mk-say002", "bravo-line").await;
    say(&g, "op-mk-say003", "charlie-line").await;
    let scenes = book(&g, "op-mk-book01", "Scenes", format!("chat:{}", g.chat)).await;
    let more = json!({"mode": "keyword", "keywords": ["Harbor"]});
    let m = remember(&g, "op-mk-mem001", scenes, "SCENE", (alpha, alpha), more).await;
    let path = format!("/api/memory/entries/{m}/update");

    // Its word was not said: not in the prompt, and nothing is missing.
    let (prompt, p) = preview(&g).await;
    assert!(!prompt.contains("SCENE") && prompt.contains("alpha-line"));
    assert!(p.get("memories_left_out").is_none(), "{p}");
    // Said: in the prompt, and its messages stay.
    say(&g, "op-mk-say004", "To the harbor!").await;
    let (prompt, p) = preview(&g).await;
    assert!(prompt.contains("SCENE") && prompt.contains("alpha-line"));
    assert_eq!(p["lore"][0]["key"], "Harbor");

    // No room in the budget: named in the inspector, and hides nothing.
    let always = json!({"op_id": "op-mk-upd001", "base_rev": 1, "mode": "always"});
    ok(&g, &path, always).await;
    assert!(!preview(&g).await.0.contains("alpha-line"));
    set(&g, "op-mk-set001", "lore_budget", json!(1)).await;
    let (prompt, p) = preview(&g).await;
    assert!(!prompt.contains("SCENE") && prompt.contains("alpha-line"));
    assert_eq!(
        p["memories_left_out"],
        json!([{"memory_id": m, "book": "Scenes", "memory": "SCENE", "why": "budget"}])
    );
    // Turned off.
    let off = json!({"op_id": "op-mk-upd002", "base_rev": 2, "enabled": false});
    ok(&g, &path, off).await;
    let (prompt, p) = preview(&g).await;
    assert!(!prompt.contains("SCENE") && prompt.contains("alpha-line"));
    assert!(p.get("memories_left_out").is_none(), "off is no news: {p}");
}

#[tokio::test]
async fn a_memory_placed_deep_is_there_when_its_messages_are_not() {
    let g = setup(&["ok"], 1).await;
    set(&g, "op-md-set001", "context_length", json!(2048)).await;
    let mut ids = Vec::new();
    for i in 0..60 {
        let text = format!("line-{i:02} {}", "word ".repeat(30));
        ids.push(say(&g, &format!("op-md-say0{i:02}"), &text).await);
    }
    let scenes = book(&g, "op-md-book01", "Scenes", format!("chat:{}", g.chat)).await;
    let deep = json!({"place": "depth", "depth": 40});
    // Longer than a message, so the room the history leaves is too small.
    let scene = format!("SCENE {}", "word ".repeat(60));
    let m = remember(&g, "op-md-mem001", scenes, &scene, (ids[50], ids[55]), deep).await;
    let (prompt, p) = preview(&g).await;
    assert!(!prompt.contains("line-15"), "the history is cut: {prompt}");
    assert!(prompt.contains("SCENE") && prompt.contains("line-49"));
    assert!(!prompt.contains("line-50") && !prompt.contains("line-55"));
    assert_eq!(p["lore"][0]["memory_id"], m);

    // The summary, at a depth, in the same way.
    let summary = format!("SUMMARY {}", "word ".repeat(60));
    let summary = json!({"op_id": "op-md-sum001", "base_rev": 0, "content": summary,
                         "last_message_id": ids[10]});
    ok(&g, &format!("/api/chats/{}/summary", g.chat), summary).await;
    set(&g, "op-md-set002", "summary_position", json!("depth")).await;
    set(&g, "op-md-set003", "summary_depth", json!(48)).await;
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("SUMMARY") && prompt.contains("SCENE"));
}

#[tokio::test]
async fn the_book_that_matters_more_gets_the_room() {
    let g = setup(&["ok"], 1).await;
    let scope = format!("chat:{}", g.chat);
    let mut ids = Vec::new();
    for (i, name) in ["Low", "High"].into_iter().enumerate() {
        let id = book(&g, &format!("op-mp-book0{i}"), name, scope.clone()).await;
        let body = json!({"op_id": format!("op-mp-prio0{i}"), "base_rev": 1, "priority": i});
        ok(&g, &format!("/api/memory/books/{id}/update"), body).await;
        let text = format!("{name}-memory {}", "word ".repeat(40));
        let body = json!({"op_id": format!("op-mp-mem00{i}"), "content": text});
        let m = ok(&g, &format!("/api/memory/books/{id}/memories"), body).await;
        ids.push(m["id"].clone());
    }
    let budget = rt_prompt::estimate_tokens(&format!("High-memory {}", "word ".repeat(40)));
    set(&g, "op-mp-set001", "lore_budget", json!(budget + 2)).await;
    let (prompt, p) = preview(&g).await;
    assert!(prompt.contains("High-memory") && !prompt.contains("Low-memory"));
    assert_eq!(p["memories_left_out"][0]["memory_id"], ids[0]);
}

#[tokio::test]
async fn a_memory_follows_its_branch_and_its_character() {
    let g = setup(&["ok"], 1).await;
    let alpha = say(&g, "op-mr-say001", "alpha-line").await;
    let bravo = say(&g, "op-mr-say002", "bravo-line").await;
    let chat = g.chat;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"].clone();
    let own = book(&g, "op-mr-book01", "Scenes", format!("chat:{chat}")).await;
    let hers = book(&g, "op-mr-book02", "Hers", format!("character:{sera}")).await;
    remember(
        &g,
        "op-mr-mem001",
        own,
        "OWN-SCENE",
        (alpha, bravo),
        json!({}),
    )
    .await;
    remember(
        &g,
        "op-mr-mem002",
        hers,
        "HER-SCENE",
        (bravo, bravo),
        json!({}),
    )
    .await;
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("OWN-SCENE") && prompt.contains("HER-SCENE"));
    // The newest message always stays (#854).
    assert!(!prompt.contains("alpha-line") && prompt.contains("bravo-line"));

    // A branch from before the last covered message.
    let side = json!({"op_id": "op-mr-side01", "text": "side-line", "parent_id": alpha});
    ok(&g, &format!("/api/chats/{chat}/messages"), side).await;
    let (prompt, _) = preview(&g).await;
    assert!(!prompt.contains("SCENE") && prompt.contains("alpha-line"));

    // In another chat with her, her own memories count.
    let new = json!({"op_id": "op-mr-chat01", "character_id": sera});
    let other = ok(&g, "/api/chats", new).await["chat_id"].as_i64().unwrap();
    let (prompt, _) = preview_of(&g, other, None).await;
    assert!(prompt.contains("HER-SCENE") && !prompt.contains("OWN-SCENE"));
    assert!(prompt.contains("Welcome."), "nothing is hidden: {prompt}");

    // A copy up to the first covered message has no scene of both.
    let dup = json!({"op_id": "op-mr-dup001", "upto": alpha});
    let copy = ok(&g, &format!("/api/chats/{chat}/duplicate"), dup).await;
    let copy = copy["chat_id"].as_i64().unwrap();
    let books = read(&g, &format!("/api/memory/books?scope=chat:{copy}")).await;
    assert_eq!(
        (&books[0]["name"], &books[0]["memories"]),
        (&json!("Scenes"), &json!(0))
    );
    // One up to the last has it, covering its own messages.
    let dup = json!({"op_id": "op-mr-dup002", "upto": bravo});
    let copy = ok(&g, &format!("/api/chats/{chat}/duplicate"), dup).await;
    let (prompt, _) = preview_of(&g, copy["chat_id"].as_i64().unwrap(), None).await;
    assert!(prompt.contains("OWN-SCENE") && !prompt.contains("alpha-line"));
}

#[tokio::test]
async fn a_member_gets_no_memory_of_what_they_missed() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let before = say(&g, "op-mg-say001", "The map is under the floor.").await;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"]
        .as_i64()
        .unwrap();
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = |v: Value| v["rev"].clone();
    let add = json!({"op_id": "op-mg-add001", "character_id": ann,
                     "base_rev": rev(chat_view(&g, chat).await)});
    ok(&g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({"op_id": "op-mg-know01", "character_id": ann, "history": "present",
                       "base_rev": rev(chat_view(&g, chat).await)});
    ok(&g, &format!("/api/chats/{chat}/members/update"), knows).await;
    let after = say(&g, "op-mg-say002", "Ann, welcome aboard.").await;
    // The newest message always stays, so the scene ends before it.
    say(&g, "op-mg-say003", "Cast off.").await;

    let own = book(&g, "op-mg-book01", "Scenes", format!("chat:{chat}")).await;
    let missed = remember(
        &g,
        "op-mg-mem001",
        own,
        "MAP-SCENE",
        (before, after),
        json!({}),
    )
    .await;
    remember(
        &g,
        "op-mg-mem002",
        own,
        "BOARD-SCENE",
        (after, after),
        json!({}),
    )
    .await;
    let hers = book(&g, "op-mg-book02", "Hers", format!("character:{sera}")).await;
    let body = json!({"op_id": "op-mg-mem003", "content": "SERA-SECRET"});
    ok(&g, &format!("/api/memory/books/{hers}/memories"), body).await;

    let (prompt, p) = preview_of(&g, chat, Some(ann)).await;
    assert!(!prompt.contains("MAP-SCENE") && !prompt.contains("under the floor"));
    assert!(
        !prompt.contains("SERA-SECRET"),
        "her book is for her replies"
    );
    assert!(prompt.contains("BOARD-SCENE") && !prompt.contains("welcome aboard"));
    assert_eq!(p["memories_left_out"][0]["memory_id"], missed, "{p}");
    assert_eq!(p["memories_left_out"][0]["why"], "not_there");
    let (prompt, _) = preview_of(&g, chat, Some(sera)).await;
    for text in ["MAP-SCENE", "BOARD-SCENE", "SERA-SECRET"] {
        assert!(prompt.contains(text), "{text}: {prompt}");
    }
}

#[tokio::test]
async fn an_edited_message_marks_the_memory() {
    let g = setup(&["ok"], 1).await;
    let alpha = say(&g, "op-me-say001", "alpha-line").await;
    let own = book(&g, "op-me-book01", "Scenes", format!("chat:{}", g.chat)).await;
    let m = remember(&g, "op-me-mem001", own, "SCENE", (alpha, alpha), json!({})).await;
    let edit = json!({"op_id": "op-me-edit01", "base_rev": 1, "text": "alpha changed"});
    ok(&g, &format!("/api/messages/{alpha}/edit"), edit).await;
    let m = read(&g, &format!("/api/memory/entries/{m}")).await;
    assert_eq!(
        (&m["stale"], &m["content"]),
        (&json!(true), &json!("SCENE"))
    );
    assert!(preview(&g).await.0.contains("SCENE"), "still used");
}

#[tokio::test]
async fn a_book_exports_as_a_lorebook_the_program_reads_back() {
    let g = setup(&["ok"], 1).await;
    let own = book(&g, "op-mx-book01", "Scenes", format!("chat:{}", g.chat)).await;
    let path = format!("/api/memory/books/{own}/memories");
    let first = json!({"op_id": "op-mx-mem001", "title": "Gate", "content": "They met.",
                       "mode": "keyword", "keywords": ["gate", "/doors?/i"], "place": "depth",
                       "depth": 2, "role": "assistant"});
    ok(&g, &path, first).await;
    let second = json!({"op_id": "op-mx-mem002", "content": "Rain.", "enabled": false});
    ok(&g, &path, second).await;

    let file = read(&g, &format!("/api/memory/books/{own}/export")).await;
    let e = &file["entries"]["0"];
    assert_eq!(
        (&e["key"], &e["constant"]),
        (&json!(["gate", "/doors?/i"]), &json!(false))
    );
    assert_eq!((&e["position"], &e["role"]), (&json!(4), &json!(2)));
    assert_eq!(file["entries"]["1"]["disable"], true);
    let entries = rt_prompt::lore::parse_book("Scenes", &file);
    assert_eq!(entries[0].source, "Scenes: Gate");
    let place = rt_prompt::lore::Place::Depth {
        depth: 2,
        role: rt_prompt::Role::Character,
    };
    assert_eq!((entries[0].place, entries[0].enabled), (place, true));
    assert_eq!((entries[1].constant, entries[1].enabled), (true, false));
    assert_eq!(entries[1].place, rt_prompt::lore::Place::AfterCard);

    let off = json!({"scope": "user", "key": "interop.sillytavern", "value": false, "base_rev": 0});
    let off = json!({"op_id": "op-mx-off001", "changes": [off]});
    ok(&g, "/api/settings", off).await;
    let path = format!("/api/memory/books/{own}/export");
    let (s, _, j) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
}

#[tokio::test]
async fn the_routes_are_described() {
    let g = setup(&["ok"], 1).await;
    let doc = read(&g, "/api/openapi.json").await;
    for (path, method) in [
        ("/api/memory/books", "get"),
        ("/api/memory/books", "post"),
        ("/api/memory/books/{id}", "get"),
        ("/api/memory/books/{id}/update", "post"),
        ("/api/memory/books/{id}/export", "get"),
        ("/api/memory/books/{id}/memories", "post"),
        ("/api/chats/{id}/memory", "get"),
        ("/api/memory/entries/{id}", "get"),
        ("/api/memory/entries/{id}/update", "post"),
        ("/api/memory/entries/{id}/versions", "get"),
        ("/api/memory/entries/{id}/restore", "post"),
    ] {
        assert!(doc["paths"][path][method].is_object(), "{method} {path}");
    }
    let schemas = &doc["components"]["schemas"];
    for name in ["Memory", "MemoryBook", "FullBook", "Range", "MadeFrom"] {
        assert!(schemas[name].is_object(), "{name}");
    }
    assert_eq!(
        schemas["MemoryBook"]["properties"]["scope"]["type"],
        "string"
    );
}

#[tokio::test]
async fn a_preset_without_world_info_still_gets_the_memory() {
    let g = setup(&["ok"], 1).await;
    let first = say(&g, "op-mb-say001", "MESSAGE ONE").await;
    say(&g, "op-mb-say002", "MESSAGE TWO").await;
    let b = book(&g, "op-mb-book01", "Scenes", format!("chat:{}", g.chat)).await;
    remember(
        &g,
        "op-mb-mem001",
        b,
        "THE SCENE",
        (first, first),
        json!({}),
    )
    .await;
    let marker = |id: &str| json!({"identifier": id, "marker": true});
    let main = json!({"identifier": "main", "content": "MARKER"});
    g.use_story(json!({"prompts": [main, marker("chatHistory")]}))
        .await;
    let (prompt, p) = preview(&g).await;
    assert!(!prompt.contains("MESSAGE ONE"), "{prompt}");
    let at = |s: &str| prompt.find(s).unwrap_or_else(|| panic!("no {s}: {p}"));
    assert!(at("MARKER") < at("THE SCENE") && at("THE SCENE") < at("MESSAGE TWO"));
}

/// A combined memory follows the rule of who may know it with everything
/// its text tells, and where it is held back its sources are not.
#[tokio::test]
async fn an_arc_with_a_missed_scene_gives_way_to_the_scenes_a_member_knows() {
    use super::memory_combine as mc;
    let g = setup(&["Title: A\nMemory: x."], 1).await;
    let chat = g.chat;
    let before = say(&g, "op-mg-say001", "The map is under the floor.").await;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"]
        .as_i64()
        .unwrap();
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = async || chat_view(&g, chat).await["rev"].clone();
    let add = json!({"op_id": "op-mg-add001", "character_id": ann, "base_rev": rev().await});
    ok(&g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({
        "op_id": "op-mg-know01", "character_id": ann, "history": "present",
        "base_rev": rev().await,
    });
    ok(&g, &format!("/api/chats/{chat}/members/update"), knows).await;
    let after = say(&g, "op-mg-say002", "Ann, welcome aboard.").await;
    let own = book(&g, "op-mg-book01", "Scenes", format!("chat:{chat}")).await;
    let missed = remember(
        &g,
        "op-mg-mem001",
        own,
        "MAP-SCENE",
        (before, before),
        json!({}),
    )
    .await;
    let seen = remember(
        &g,
        "op-mg-mem002",
        own,
        "BOARD-SCENE",
        (after, after),
        json!({}),
    )
    .await;
    let body = json!({"op_id": "op-mg-mem003", "content": "FACT"});
    let path = format!("/api/memory/books/{own}/memories");
    let fact = ok(&g, &path, body).await["id"].as_i64().unwrap();
    let seen_by = async |who: i64| {
        let p = preview_of(&g, chat, Some(who)).await.0;
        let mut all = vec![
            "MAP-SCENE",
            "BOARD-SCENE",
            "FACT",
            "THE ARC",
            "under the floor",
        ];
        all.retain(|t| p.contains(t));
        all
    };
    assert_eq!(seen_by(ann).await, ["BOARD-SCENE", "FACT"]);

    let arc = mc::arc_of(&g, "one", own, &[missed, seen, fact], "THE ARC").await;
    assert_eq!(seen_by(ann).await, ["BOARD-SCENE", "FACT"]);
    assert_eq!(seen_by(sera).await, ["THE ARC"]);
    mc::undo(&g, "op-mg-undo01", arc).await;

    // Saved without the missed scene, the text still tells of it.
    let draft = mc::combined(&g, "op-mg-comb01", own, &[missed, seen, fact]).await;
    mc::trash(&g, "op-mg-del001", missed).await;
    let body = json!({"op_id": "op-mg-save01", "content": "THE ARC", "changed_ok": true});
    ok(&g, &format!("/api/memory/drafts/{draft}/save"), body).await;
    assert_eq!(seen_by(ann).await, ["BOARD-SCENE", "FACT"]);
    assert_eq!(seen_by(sera).await, ["THE ARC"]);
}

#[tokio::test]
async fn hidden_messages_do_not_cost_a_branch_its_scene() {
    use super::memory_combine as mc;
    let g = setup(&["Title: A\nMemory: x."], 1).await;
    let chat = g.chat;
    let mut m = Vec::new();
    for t in ["alpha", "bravo", "charlie", "delta"] {
        m.push(say(&g, &format!("op-hh-{t}"), t).await);
    }
    let own = book(&g, "op-hh-book1", "Scenes", format!("chat:{chat}")).await;
    let one = remember(&g, "op-hh-mem01", own, "ONE-SCENE", (m[0], m[1]), json!({})).await;
    let two = remember(&g, "op-hh-mem02", own, "TWO-SCENE", (m[2], m[3]), json!({})).await;
    for id in &m {
        let rev = g.message(*id).await["rev"].clone();
        let body = json!({"op_id": format!("op-hh-hide{id}"), "base_rev": rev, "hidden": true});
        ok(&g, &format!("/api/messages/{id}/edit"), body).await;
    }
    mc::arc_of(&g, "hh", own, &[one, two], "THE ARC").await;
    let side = json!({"op_id": "op-hh-side1", "text": "aside", "parent_id": m[1]});
    ok(&g, &format!("/api/chats/{chat}/messages"), side).await;
    let p = preview(&g).await.0;
    assert!(p.contains("ONE-SCENE") && p.contains("aside"), "{p}");
    assert!(!p.contains("THE ARC") && !p.contains("TWO-SCENE"), "{p}");
}

/// Which of `words` are in the next prompt.
async fn sent<'a>(g: &Gen, body: Value, words: &[&'a str]) -> Vec<&'a str> {
    let p = ok(g, &format!("/api/chats/{}/prompt", g.chat), body).await;
    let prompt = p["prompt"].as_str().unwrap().to_string();
    let there = |w: &&str| prompt.contains(&format!("{w}-line"));
    words.iter().copied().filter(there).collect()
}

/// #854: the model has to see what it answers.
#[tokio::test]
async fn the_newest_messages_stay_whatever_covers_them() {
    let g = setup(&["ok"], 1).await;
    let words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"];
    let mut ids = Vec::new();
    for (i, w) in words.iter().enumerate() {
        ids.push(say(&g, &format!("op-kn-say00{i}"), &format!("{w}-line")).await);
    }
    // Hidden by the user: does not count, and does not come back.
    let hide = json!({"op_id": "op-kn-hide01", "base_rev": 1, "hidden": true});
    ok(&g, &format!("/api/messages/{}/edit", ids[4]), hide).await;
    let next = || json!({"kind": "new"});

    // A memory over the whole chat.
    let scenes = book(&g, "op-kn-book01", "Scenes", format!("chat:{}", g.chat)).await;
    let all = (ids[0], ids[5]);
    let m = remember(&g, "op-kn-mem001", scenes, "SCENE", all, json!({})).await;
    assert_eq!(sent(&g, next(), &words).await, ["foxtrot"]);
    assert!(preview(&g).await.0.contains("SCENE"));

    // A summary over the whole chat as well, then alone.
    let summary = json!({"op_id": "op-kn-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": ids[5]});
    ok(&g, &format!("/api/chats/{}/summary", g.chat), summary).await;
    assert_eq!(sent(&g, next(), &words).await, ["foxtrot"]);
    set(&g, "op-kn-set001", "history_keep_newest", json!(3)).await;
    let three = ["charlie", "delta", "foxtrot"];
    assert_eq!(sent(&g, next(), &words).await, three);
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("SCENE") && prompt.contains("SUMMARY"));
    let off = json!({"op_id": "op-kn-upd001", "base_rev": 1, "enabled": false});
    ok(&g, &format!("/api/memory/entries/{m}/update"), off).await;
    assert_eq!(sent(&g, next(), &words).await, three);
    let clear = json!({"op_id": "op-kn-clr001", "base_rev": 1});
    ok(&g, &format!("/api/chats/{}/summary/clear", g.chat), clear).await;
    let on = json!({"op_id": "op-kn-upd002", "base_rev": 2, "enabled": true});
    ok(&g, &format!("/api/memory/entries/{m}/update"), on).await;
    assert_eq!(sent(&g, next(), &words).await, three);
}

#[tokio::test]
async fn five_newest_messages_stay_and_the_context_limit_still_wins() {
    let g = setup(&["ok"], 1).await;
    let chat = g.chat;
    let words = ["one", "two", "three", "four", "five", "six", "seven"];
    let mut ids = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let text = format!("{w}-line {}", "word ".repeat(150));
        ids.push(say(&g, &format!("op-kf-say00{i}"), &text).await);
    }
    set(&g, "op-kf-set001", "history_keep_newest", json!(5)).await;
    let next = || json!({"kind": "new"});
    // A memory alone, with a summary, then the summary alone.
    let scenes = book(&g, "op-kf-book01", "Scenes", format!("chat:{chat}")).await;
    let all = (ids[0], ids[6]);
    let m = remember(&g, "op-kf-mem001", scenes, "SCENE", all, json!({})).await;
    assert_eq!(sent(&g, next(), &words).await, words[2..]);
    let summary = json!({"op_id": "op-kf-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": ids[6]});
    ok(&g, &format!("/api/chats/{chat}/summary"), summary).await;
    assert_eq!(sent(&g, next(), &words).await, words[2..]);
    let off = json!({"op_id": "op-kf-upd001", "base_rev": 1, "enabled": false});
    ok(&g, &format!("/api/memory/entries/{m}/update"), off).await;
    assert_eq!(sent(&g, next(), &words).await, words[2..]);

    // No room for five: the oldest of them go first.
    let on = json!({"op_id": "op-kf-upd002", "base_rev": 2, "enabled": true});
    ok(&g, &format!("/api/memory/entries/{m}/update"), on).await;
    set(&g, "op-kf-set002", "max_tokens", json!(100)).await;
    set(&g, "op-kf-set003", "context_length", json!(900)).await;
    let kept = sent(&g, next(), &words).await;
    assert!((1..5).contains(&kept.len()), "{kept:?}");
    assert_eq!(kept, words[words.len() - kept.len()..]);
    let (prompt, _) = preview(&g).await;
    assert!(prompt.contains("SCENE") && prompt.contains("SUMMARY"));
}

/// GRP-07: the number never brings back what a member does not know.
#[tokio::test]
async fn a_member_gets_no_kept_message_from_before_they_joined() {
    let g = setup(&["Aye."], 1).await;
    let chat = g.chat;
    let words = ["early", "missed", "joined", "latest"];
    let early = say(&g, "op-kg-say001", "early-line").await;
    let missed = say(&g, "op-kg-say002", "missed-line").await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let rev = |v: Value| v["rev"].clone();
    let add = json!({"op_id": "op-kg-add001", "character_id": ann,
                     "base_rev": rev(chat_view(&g, chat).await)});
    ok(&g, &format!("/api/chats/{chat}/members"), add).await;
    let knows = json!({"op_id": "op-kg-know01", "character_id": ann, "history": "summary",
                       "base_rev": rev(chat_view(&g, chat).await)});
    ok(&g, &format!("/api/chats/{chat}/members/update"), knows).await;
    say(&g, "op-kg-say003", "joined-line").await;
    let latest = say(&g, "op-kg-say004", "latest-line").await;
    let summary = json!({"op_id": "op-kg-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": latest});
    ok(&g, &format!("/api/chats/{chat}/summary"), summary).await;
    let scenes = book(&g, "op-kg-book01", "Scenes", format!("chat:{chat}")).await;
    remember(
        &g,
        "op-kg-mem001",
        scenes,
        "SCENE",
        (early, missed),
        json!({}),
    )
    .await;

    set(&g, "op-kg-set001", "history_keep_newest", json!(5)).await;
    let hers = json!({"kind": "new", "target": ann});
    assert_eq!(sent(&g, hers, &words).await, ["joined", "latest"]);
    let (prompt, _) = preview_of(&g, chat, Some(ann)).await;
    assert!(prompt.contains("SUMMARY"), "{prompt}");
}

#[tokio::test]
async fn the_number_of_newest_messages_to_keep_is_never_below_one() {
    let g = setup(&["ok"], 1).await;
    let words = ["alpha", "bravo"];
    let mut ids = Vec::new();
    for (i, w) in words.iter().enumerate() {
        ids.push(say(&g, &format!("op-kz-say00{i}"), &format!("{w}-line")).await);
    }
    let summary = json!({"op_id": "op-kz-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": ids[1]});
    ok(&g, &format!("/api/chats/{}/summary", g.chat), summary).await;
    let chat = format!("chat:{}", g.chat);
    for (i, (value, want)) in [
        (json!(0), &words[1..]),
        (json!("many"), &words[1..]),
        (json!(2.0), &words[..]),
        (json!(1.9), &words[1..]),
        // More than the chat has.
        (json!(5), &words[..]),
    ]
    .into_iter()
    .enumerate()
    {
        let change = json!({"scope": chat, "key": "history_keep_newest", "value": value,
                            "base_rev": i});
        let body = json!({"op_id": format!("op-kz-set00{i}"), "changes": [change]});
        ok(&g, "/api/settings", body).await;
        assert_eq!(sent(&g, json!({"kind": "new"}), &words).await, want);
    }
}

#[tokio::test]
async fn a_swipe_counts_from_the_message_it_answers_and_keeps_its_number() {
    let g = setup(&["ok"], 1).await;
    let words = ["alpha", "bravo", "charlie"];
    let mut ids = Vec::new();
    for (i, w) in words.iter().enumerate() {
        ids.push(say(&g, &format!("op-ks-say00{i}"), &format!("{w}-line")).await);
    }
    let summary = json!({"op_id": "op-ks-sum001", "base_rev": 0, "content": "SUMMARY",
                         "last_message_id": ids[2]});
    ok(&g, &format!("/api/chats/{}/summary", g.chat), summary).await;
    let (_, j) = g.generate("op-ks-gen001", json!({"kind": "new"})).await;
    let reply = g.finished(j["id"].as_i64().unwrap()).await["message_id"].clone();
    let swipe = json!({"kind": "swipe", "target": reply});
    assert_eq!(sent(&g, swipe.clone(), &words).await, ["charlie"]);

    set(&g, "op-ks-set001", "history_keep_newest", json!(2)).await;
    let (s, j) = g.generate("op-ks-gen002", swipe).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    g.finished(id).await;
    let last = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(last.contains("bravo-line") && last.contains("charlie-line"));
    assert!(!last.contains("alpha-line"), "{last}");
    // The number is part of what was queued, so a later change is for the
    // next reply.
    let queued: String =
        g.h.store
            .read(move |c| {
                Ok(
                    c.query_row("SELECT request FROM generations WHERE id = ?1", [id], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
    let queued: Value = serde_json::from_str(&queued).unwrap();
    assert_eq!(queued["settings"]["history_keep_newest"], 2);
}
