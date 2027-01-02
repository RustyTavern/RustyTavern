// SPDX-License-Identifier: AGPL-3.0-or-later

//! The order of the prompt's parts and their switches (PRM-18).

use super::preset_tools::segment;
use super::tools::{CALL, Does, chat_api, kobold};
use super::*;

const PARTS: [&str; 13] = [
    "world_info_before",
    "system_prompt",
    "description",
    "personality",
    "scenario",
    "persona",
    "members",
    "world_info_after",
    "examples",
    "memories",
    "summary",
    "history",
    "post_history",
];

/// The parts in this order; the others follow, on.
fn order(names: &[&str]) -> Value {
    let rest = PARTS.iter().filter(|p| !names.contains(p));
    names
        .iter()
        .chain(rest)
        .map(|p| json!({"part": p, "on": true}))
        .collect()
}

/// The built-in order without these parts.
fn without(off: &[&str]) -> Value {
    PARTS
        .iter()
        .map(|p| json!({"part": p, "on": !off.contains(p)}))
        .collect()
}

/// What the prompt of [`fill`]'s chat has, top to bottom.
const BUILT_IN: [&str; 14] = [
    "LORE BEFORE",
    "roleplay between",
    "TALL",
    "Seraphina's personality: CALM",
    ": DUSK",
    "About Rin: BAKER",
    "Mira: MEMBER",
    "LORE AFTER",
    "EXAMPLE",
    "A MEMORY",
    "THE SUMMARY",
    "THREE",
    "FOUR",
    "POST HISTORY",
];

impl<F> Gen<F> {
    async fn ok(&self, path: &str, body: Value) -> Value {
        let (s, _, j) = send(&self.h.app, post_local(path, body)).await;
        assert_eq!(s, StatusCode::OK, "{path}: {j}");
        j
    }

    async fn put(&self, scope: &str, key: &'static str, value: Value) {
        let (uid, scope) = (self.me, scope.parse().unwrap());
        self.h
            .store
            .write(Durability::Full, move |tx| {
                rt_store::settings::set_latest(tx, uid, scope, key, &value)
            })
            .await
            .unwrap();
    }

    async fn set_order(&self, value: Value) {
        self.put("user", "prompt_parts_order", value).await;
    }

    async fn sent_prompt(&self) -> String {
        let p = self.preview(json!({"kind": "new"})).await;
        p["prompt"].as_str().unwrap().to_string()
    }

    /// Gives the chat something for every part. A memory covers the message
    /// ONE and the summary ONE and TWO.
    async fn fill(&self) {
        let entry = |text: &str, position: &str| {
            json!({"keys": [], "constant": true, "enabled": true, "content": text,
                "insertion_order": 1, "position": position})
        };
        let sera = json!({
            "name": "Seraphina", "first_mes": "Welcome.", "description": "TALL",
            "personality": "CALM", "scenario": "DUSK",
            "mes_example": "<START>\nSeraphina: EXAMPLE",
            "post_history_instructions": "POST HISTORY",
            "character_book": {"entries": [
                entry("LORE BEFORE", "before_char"), entry("LORE AFTER", "after_char"),
            ]},
        });
        let mira = json!({"name": "Mira", "first_mes": "Hi.", "description": "MEMBER"});
        let mut ids = Vec::new();
        for data in [sera, mira] {
            let name = data["name"].as_str().unwrap().to_string();
            let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data});
            let (uid, card) = (self.me, card.to_string());
            let made = self.h.store.write(Durability::Full, move |tx| {
                let version = rt_store::library::NewVersion {
                    spec: "v2",
                    name: &name,
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                };
                Ok(rt_store::library::create_character(tx, uid, false, &version)?.0)
            });
            ids.push(made.await.unwrap());
        }
        let persona = json!({"op_id": "op-po-pers01", "name": "Rin", "description": "BAKER"});
        self.ok("/api/personas", persona).await;
        let chat = self.chat;
        self.h
            .store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "UPDATE chat_members SET character_id = ?2, card_version_id = NULL WHERE chat_id = ?1",
                    [chat, ids[0]],
                )?;
                tx.execute(
                    "INSERT INTO chat_members (chat_id, character_id, position, include_card)
                     VALUES (?1, ?2, 1, 1)",
                    [chat, ids[1]],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let mut said = Vec::new();
        for (i, text) in ["ONE", "TWO", "THREE", "FOUR"].iter().enumerate() {
            let m = self.say(&format!("op-po-say00{i}"), text).await;
            said.push(m["id"].as_i64().unwrap());
        }
        let book =
            json!({"op_id": "op-po-book01", "name": "Scenes", "scope": format!("chat:{chat}")});
        let book = self.ok("/api/memory/books", book).await["id"].clone();
        let memory = json!({"op_id": "op-po-mem001", "content": "A MEMORY",
            "ranges": [{"first": said[0], "last": said[0]}]});
        self.ok(&format!("/api/memory/books/{book}/memories"), memory)
            .await;
        let summary = json!({"op_id": "op-po-sum001", "base_rev": 0,
            "content": "THE SUMMARY", "last_message_id": said[1]});
        self.ok(&format!("/api/chats/{chat}/summary"), summary)
            .await;
    }
}

#[track_caller]
fn in_order(text: &str, parts: &[&str]) {
    let mut at = 0;
    for p in parts {
        let found = text[at..].find(p);
        at += found.unwrap_or_else(|| panic!("no {p:?} after byte {at}: {text}")) + p.len();
    }
}

#[tokio::test]
async fn the_built_in_order_has_memories_right_before_the_summary() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    let plain = g.sent_prompt().await;
    in_order(&plain, &BUILT_IN);
    assert!(!plain.contains("ONE") && !plain.contains("TWO"), "{plain}");
    assert_eq!(
        segment(
            &g.preview(json!({"kind": "new"})).await,
            "system prompt and card"
        )
        .matches("CALM")
        .count(),
        1
    );
    // The same order from the setting makes the same prompt.
    for same in [json!([]), order(&[])] {
        g.set_order(same).await;
        assert_eq!(g.sent_prompt().await, plain);
    }
    // What is no list is no order.
    g.set_order(json!("summary first")).await;
    assert_eq!(g.sent_prompt().await, plain);
}

#[tokio::test]
async fn every_kind_of_reply_is_sent_in_the_order_set() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    g.user_setting("authors_note", json!({"text": "NOTE", "depth": 1}))
        .await;
    g.set_order(order(&[
        "summary",
        "persona",
        "history",
        "system_prompt",
        "memories",
    ]))
    .await;
    let want = [
        "THE SUMMARY",
        "About Rin: BAKER",
        "THREE",
        "NOTE",
        "FOUR",
        "roleplay between",
        "A MEMORY",
        "LORE BEFORE",
        "TALL",
        "CALM",
        "DUSK",
        "MEMBER",
        "LORE AFTER",
        "EXAMPLE",
        "POST HISTORY",
    ];
    let p = g.preview(json!({"kind": "new"})).await;
    in_order(p["prompt"].as_str().unwrap(), &want);
    // The fields next to each other are one turn, and the inspector names them.
    let card = segment(&p, "description, personality, scenario");
    in_order(card, &["TALL\n", "CALM\n", "DUSK"]);
    segment(&p, "persona");

    for (i, kind) in ["new", "swipe", "continue", "impersonate"]
        .iter()
        .enumerate()
    {
        let (s, j) = g
            .generate(&format!("op-po-gen00{i}"), json!({"kind": kind}))
            .await;
        assert_eq!(s, StatusCode::OK, "{kind}: {j}");
        let done = g.finished(j["id"].as_i64().unwrap()).await;
        assert_eq!(done["status"], "done", "{kind}: {done}");
        let sent = g.fake.requests();
        let prompt = sent.last().unwrap()["prompt"].as_str().unwrap();
        in_order(
            prompt,
            &[
                "THE SUMMARY",
                "BAKER",
                "THREE",
                "roleplay",
                "A MEMORY",
                "POST",
            ],
        );
    }
}

#[tokio::test]
async fn a_chat_api_gets_the_order_and_the_switches() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.fill().await;
    let mut parts = order(&["history", "scenario"]);
    let off = |p: &Value| p["part"] == "description" || p["part"] == "examples";
    for row in parts.as_array_mut().unwrap() {
        row["on"] = json!(!off(row));
    }
    g.set_order(parts).await;
    let done = g.reply("op-po-gen001").await;
    assert_eq!(done["output"], "There.", "{done}");
    let sent = g.fake.lock().unwrap()[0]["messages"].clone();
    let m = sent.as_array().unwrap();
    in_order(m[0]["content"].as_str().unwrap(), &["THREE", "FOUR"]);
    assert_eq!(m[1]["role"], "system");
    in_order(
        m[1]["content"].as_str().unwrap(),
        &[
            "DUSK",
            "LORE BEFORE",
            "roleplay",
            "CALM",
            "BAKER",
            "THE SUMMARY",
            "POST HISTORY",
        ],
    );
    // Mira is in the chat too, so the prompt ends with whose turn it is.
    assert_eq!(m.len(), 3, "{sent}");
    in_order(m[2]["content"].as_str().unwrap(), &["Seraphina's next"]);
    let sent = sent.to_string();
    assert!(
        !sent.contains("TALL") && !sent.contains("EXAMPLE"),
        "{sent}"
    );
}

#[tokio::test]
async fn a_part_that_is_off_is_not_sent() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    for (part, text) in [
        ("world_info_before", "LORE BEFORE"),
        ("system_prompt", "roleplay between"),
        ("description", "TALL"),
        ("personality", "CALM"),
        ("scenario", "DUSK"),
        ("persona", "BAKER"),
        ("members", "MEMBER"),
        ("world_info_after", "LORE AFTER"),
        ("examples", "EXAMPLE"),
        ("memories", "A MEMORY"),
        ("summary", "THE SUMMARY"),
        ("history", "FOUR"),
        ("post_history", "POST HISTORY"),
    ] {
        g.set_order(without(&[part])).await;
        let prompt = g.sent_prompt().await;
        assert!(!prompt.contains(text), "{part}: {prompt}");
        let rest: Vec<&str> = match part {
            "history" => [&BUILT_IN[..11], &BUILT_IN[13..]].concat(),
            _ => BUILT_IN.into_iter().filter(|t| !t.contains(text)).collect(),
        };
        in_order(&prompt, &rest);
    }
}

#[tokio::test]
async fn a_summary_or_memory_that_is_off_gives_its_messages_back() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    // At a depth they are switched off too.
    g.user_setting("summary_position", json!("depth")).await;
    in_order(&g.sent_prompt().await, &["A MEMORY", "THE SUMMARY"]);

    g.set_order(without(&["summary"])).await;
    let prompt = g.sent_prompt().await;
    assert!(
        !prompt.contains("THE SUMMARY") && !prompt.contains("ONE"),
        "{prompt}"
    );
    in_order(&prompt, &["A MEMORY", "TWO", "THREE"]);

    g.set_order(without(&["summary", "memories"])).await;
    let prompt = g.sent_prompt().await;
    assert!(!prompt.contains("A MEMORY"), "{prompt}");
    in_order(&prompt, &["EXAMPLE", "ONE", "TWO", "THREE", "FOUR", "POST"]);

    // Nothing stored was changed by it.
    g.set_order(order(&[])).await;
    let prompt = g.sent_prompt().await;
    in_order(&prompt, &["A MEMORY", "THE SUMMARY"]);
    assert!(!prompt.contains("ONE"), "{prompt}");
}

#[tokio::test]
async fn texts_at_a_depth_stay_when_the_history_is_off() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    g.user_setting("authors_note", json!("NOTE")).await;
    g.set_order(without(&["history"])).await;
    let p = g.preview(json!({"kind": "new"})).await;
    in_order(
        p["prompt"].as_str().unwrap(),
        &["THE SUMMARY", "NOTE", "POST"],
    );
    assert_eq!(p["dropped"], 0, "{p}");
}

#[tokio::test]
async fn world_info_that_is_off_takes_no_room_and_brings_nothing_in() {
    let g = setup(&["Ok."], 1).await;
    let e = |uid: i64, text: &str, position: i64, key: &str| {
        json!({"uid": uid, "key": [key], "constant": key.is_empty(), "content": text,
            "position": position, "order": 100 - uid})
    };
    let book = json!({"op_id": "op-po-lore01", "name": "World", "data": {"entries": {
        "0": e(0, &"a gate ".repeat(20), 0, ""),
        "1": e(1, "SMALL", 1, ""),
        "2": e(2, "BROUGHT IN", 1, "gate"),
    }}});
    let id = g.ok("/api/lorebooks", book).await["id"].clone();
    g.user_setting("lorebooks", json!([id])).await;
    g.user_setting("lore_budget", json!(41)).await;
    let prompt = g.sent_prompt().await;
    assert!(
        prompt.contains("a gate") && !prompt.contains("SMALL"),
        "{prompt}"
    );
    g.set_order(without(&["world_info_before"])).await;
    let p = g.preview(json!({"kind": "new"})).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(
        !prompt.contains("a gate") && prompt.contains("SMALL"),
        "{prompt}"
    );
    assert!(!prompt.contains("BROUGHT IN"), "{prompt}");
    assert_eq!(p["lore"].as_array().unwrap().len(), 1, "{p}");
}

#[tokio::test]
async fn the_story_layout_applies_only_without_an_order() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    let format = json!({"name": "own", "system_prefix": "", "system_suffix": "\n",
        "user_prefix": "", "user_suffix": "\n", "char_prefix": "", "char_suffix": "\n",
        "names": true, "stop": [], "story": "LAYOUT {{persona}} {{description}}"});
    g.user_setting("instruct_format", format).await;
    in_order(&g.sent_prompt().await, &["LAYOUT BAKER TALL"]);
    g.set_order(order(&[])).await;
    let prompt = g.sent_prompt().await;
    assert!(!prompt.contains("LAYOUT"), "{prompt}");
    in_order(&prompt, &BUILT_IN);
}

#[tokio::test]
async fn the_closest_order_wins_and_a_waiting_reply_keeps_its_own() {
    let (g, _) = kobold(&[&[CALL], &["Fine."]], Does::Answer).await;
    g.fill().await;
    g.allow_tool("ask").await;
    let chat = format!("chat:{}", g.chat);
    let key = "prompt_parts_order";
    let made = g
        .ok(
            "/api/presets",
            json!({"op_id": "op-po-pre001", "name": "Mine"}),
        )
        .await;
    g.set_order(order(&["persona"])).await;
    let first = |prompt: &str, text: &str| {
        let at = |t: &str| prompt.find(t).unwrap_or_else(|| panic!("no {t}: {prompt}"));
        for other in ["BAKER", "TALL", "CALM", "DUSK"] {
            assert!(other == text || at(text) < at(other), "{text}: {prompt}");
        }
    };
    first(&g.sent_prompt().await, "BAKER");
    g.put("connection:1", key, order(&["description"])).await;
    first(&g.sent_prompt().await, "TALL");
    let preset = format!("preset:{}", made["id"]);
    g.put(&preset, key, order(&["personality"])).await;
    first(&g.sent_prompt().await, "TALL");
    g.put(&chat, "preset", made["id"].clone()).await;
    first(&g.sent_prompt().await, "CALM");
    g.put(&chat, key, order(&["scenario"])).await;

    let (j, step) = g.waiting("op-po-gen001").await;
    g.put(&chat, key, without(&["scenario"])).await;
    g.answer("op-po-answer1", &step, true).await;
    g.ended(&j["id"]).await;
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    for r in &sent {
        first(r["prompt"].as_str().unwrap(), "DUSK");
    }
    assert!(!g.sent_prompt().await.contains("DUSK"));
}

#[tokio::test]
async fn a_preset_with_entries_wins_over_the_order() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    g.set_order(without(&["summary", "history", "memories"]))
        .await;
    let marker = |id: &str| json!({"identifier": id, "marker": true});
    let id = g
        .use_story(json!({"prompts": [
            {"identifier": "main", "content": "MARKER"},
            marker("worldInfoBefore"), marker("charDescription"), marker("worldInfoAfter"),
            marker("chatHistory"),
        ]}))
        .await;
    // The memory is not among the World Info.
    in_order(
        &g.sent_prompt().await,
        &[
            "MARKER",
            "LORE BEFORE",
            "TALL",
            "LORE AFTER",
            "A MEMORY",
            "THE SUMMARY",
            "THREE",
        ],
    );
    let list = send(&g.h.app, get("/api/presets", None)).await.2;
    let of = |id: i64| {
        let mut list = list.as_array().unwrap().iter();
        list.find(|p| p["id"] == id).unwrap()["has_order"].clone()
    };
    assert_eq!(of(id), true);
}

#[tokio::test]
async fn other_jobs_keep_the_built_in_order_with_every_part() {
    let g = setup(&["Ok."], 1).await;
    g.fill().await;
    for (op, parts) in [
        ("op-po-text001", json!(null)),
        (
            "op-po-text002",
            without(&["summary", "description", "history"]),
        ),
    ] {
        g.set_order(parts).await;
        let id = super::text::ask(&g, op, json!({"chat_id": g.chat, "context": "chat"})).await;
        g.finished(id).await;
    }
    let sent = g.fake.requests();
    in_order(sent[0]["prompt"].as_str().unwrap(), &BUILT_IN);
    assert_eq!(sent[0]["prompt"], sent[1]["prompt"]);
}

#[tokio::test]
async fn a_preset_is_made_from_what_is_set() {
    let g = setup(&["Ok."], 1).await;
    let mine = without(&["examples"]);
    g.set_order(mine.clone()).await;
    g.user_setting("max_tokens", json!(222)).await;
    g.user_setting("system_prompt", json!("BE BRIEF")).await;
    g.user_setting("lorebooks", json!([])).await;
    g.put("connection:1", "sampler.temperature", json!(0.4))
        .await;
    let stored = async |id: &Value| {
        let path = format!("/api/settings?scope=preset:{id}");
        let (_, _, j) = send(&g.h.app, get(&path, None)).await;
        let entries = j["entries"].as_object().unwrap().clone();
        entries
            .into_iter()
            .map(|(k, e)| (k, e["value"].clone()))
            .collect::<serde_json::Map<_, _>>()
    };
    let count = async || {
        let list = send(&g.h.app, get("/api/presets", None)).await.2;
        list.as_array().unwrap().len()
    };

    let all = json!({"op_id": "op-po-save01", "name": "All", "from_settings": "user"});
    let made = g.ok("/api/presets", all.clone()).await;
    let want = json!({"prompt_parts_order": mine, "max_tokens": 222, "system_prompt": "BE BRIEF"});
    assert_eq!(Value::Object(stored(&made["id"]).await), want);
    // A retry makes no second one, also after the settings changed.
    g.user_setting("max_tokens", json!(111)).await;
    assert_eq!(g.ok("/api/presets", all).await["id"], made["id"]);
    assert_eq!(count().await, 1);
    assert_eq!(stored(&made["id"]).await["max_tokens"], 222);

    // A connection takes the order from all chats until it has its own.
    let of = |op: &str| json!({"op_id": op, "name": "Con", "from_settings": "connection:1"});
    let made = g.ok("/api/presets", of("op-po-save02")).await;
    let want = json!({"prompt_parts_order": mine, "sampler.temperature": 0.4});
    assert_eq!(Value::Object(stored(&made["id"]).await), want);

    // It comes back from its file with the order and the switches.
    let file = get(&format!("/api/presets/{}/export", made["id"]), None);
    let file = send(&g.h.app, file).await.2;
    let import = Request::post("/api/presets/import?op_id=op-po-imp01&name=Back")
        .header(CSRF_HEADER, "1")
        .body(Body::from(file.to_string()))
        .unwrap();
    let back = send(&g.h.app, import).await.2;
    assert_eq!(Value::Object(stored(&back["id"]).await), want);

    let refused = [
        json!({"op_id": "op-po-bad001", "name": "X", "from_settings": "connection:99"}),
        json!({"op_id": "op-po-bad002", "name": "X", "from_settings": "chat:1"}),
        json!({"op_id": "op-po-bad003", "name": "X", "from_settings": "user", "copy_from": 1}),
    ];
    for body in refused {
        let (s, _, j) = send(&g.h.app, post_local("/api/presets", body)).await;
        assert!(s.is_client_error(), "{j}");
    }
    assert_eq!(count().await, 3);
}
