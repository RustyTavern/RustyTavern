// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prompt entries of a chat completion preset in a reply (PRM-06, #692).

use super::preset_tools::segment;
use super::tools::{CALL, Does, chat_api, kobold};
use super::*;

/// The preset of the bug report, with more around the history.
fn story() -> Value {
    let on = |id: &str| json!({"identifier": id, "enabled": true});
    json!({
        "chat_completion_source": "openai",
        "temperature": 0.123,
        "prompts": [
            {"identifier": "main", "name": "Main", "role": "system", "content": "MARKER write in haiku."},
            {"identifier": "chatHistory", "name": "Chat History", "marker": true},
            {"identifier": "charDescription", "name": "Char Description", "marker": true},
            {"identifier": "off", "name": "Off", "content": "SWITCHED OFF"},
            {"identifier": "style", "name": "Style", "role": "user", "content": "STYLE for {{user}}."},
            {"identifier": "again", "name": "Again", "content": "ANOTHER TAKE", "injection_trigger": ["swipe"]},
            {"identifier": "deep", "name": "Deep", "content": "DEEP", "injection_position": 1, "injection_depth": 1},
        ],
        "prompt_order": [{"character_id": 100001, "order": [
            on("charDescription"), on("main"), {"identifier": "off", "enabled": false},
            on("deep"), on("chatHistory"), on("style"), on("again"),
        ]}],
    })
}

impl<F> Gen<F> {
    pub(super) async fn use_story(&self, doc: Value) -> i64 {
        let req = Request::post("/api/presets/import?op_id=op-pp-imp01&name=Story")
            .header(CSRF_HEADER, "1")
            .body(Body::from(doc.to_string()))
            .unwrap();
        let (s, _, p) = send(&self.h.app, req).await;
        assert_eq!(s, StatusCode::OK, "{p}");
        assert_eq!(p["kind"], "chat_completion");
        self.user_setting("preset", p["id"].clone()).await;
        p["id"].as_i64().unwrap()
    }

    async fn sources(&self, body: Value) -> Vec<String> {
        let p = self.preview(body).await;
        let list = p["segments"].as_array().unwrap().iter();
        list.map(|s| s["source"].as_str().unwrap().to_string())
            .collect()
    }
}

fn in_order(text: &str, parts: &[&str]) {
    let mut at = 0;
    for p in parts {
        let found = text[at..].find(p);
        at += found.unwrap_or_else(|| panic!("no {p:?} after byte {at}: {text}")) + p.len();
    }
}

#[tokio::test]
async fn a_text_backend_gets_the_entries_in_order() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pp-say001", "HELLO").await;
    g.use_story(story()).await;
    let p = g.preview(json!({"kind": "new"})).await;
    assert!(segment(&p, "preset: Main").contains("MARKER"));
    assert!(!segment(&p, "preset: Style").contains("{{user}}"));

    let done = g.reply("op-pp-gen001").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = &g.fake.requests()[0];
    let prompt = sent["prompt"].as_str().unwrap();
    in_order(prompt, &["MARKER", "DEEP", "HELLO", "STYLE for "]);
    for not in ["SWITCHED OFF", "ANOTHER TAKE", "fictional roleplay"] {
        assert!(!prompt.contains(not), "{prompt}");
    }

    let last = json!({"kind": "swipe", "target": done["message_id"]});
    let again = g.preview(last).await;
    assert!(segment(&again, "preset: Again").contains("ANOTHER TAKE"));
    for kind in ["continue", "impersonate"] {
        let sources = g.sources(json!({ "kind": kind })).await;
        assert!(sources.contains(&"preset: Main".into()), "{sources:?}");
        assert!(!sources.contains(&"preset: Again".into()), "{sources:?}");
        assert_eq!(sources.last().unwrap(), "reply start");
    }
}

#[tokio::test]
async fn a_chat_api_gets_each_entry_with_its_role() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.say("op-pp-say001", "HELLO").await;
    g.use_story(story()).await;
    let done = g.reply("op-pp-gen001").await;
    assert_eq!(done["output"], "There.", "{done}");
    let sent = g.fake.lock().unwrap()[0]["messages"].clone();
    let m = sent.as_array().unwrap();
    assert_eq!(m[0]["role"], "system");
    assert!(m[0]["content"].as_str().unwrap().contains("MARKER"));
    let last = m.last().unwrap();
    assert_eq!(last["role"], "user");
    in_order(last["content"].as_str().unwrap(), &["HELLO", "STYLE for "]);
}

#[tokio::test]
async fn a_waiting_reply_keeps_the_entries_it_was_queued_with() {
    let (g, _) = kobold(&[&[CALL], &["Fine."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let id = g.use_story(story()).await;
    let (j, step) = g.waiting("op-pp-gen001").await;
    let change = json!([{"key": "prompts/main", "base_rev": 0, "value": {
        "identifier": "main", "name": "Main", "content": "CHANGED"}}]);
    let (s, e) = g.edit(id, "op-pp-edit1", change).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    g.answer("op-pp-answer1", &step, true).await;
    g.ended(&j["id"]).await;
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    let second = sent[1]["prompt"].as_str().unwrap();
    assert!(second.contains("MARKER") && !second.contains("CHANGED"));
    let p = g.preview(json!({"kind": "new"})).await;
    assert!(p["prompt"].as_str().unwrap().contains("CHANGED"));
}

#[tokio::test]
async fn a_system_prompt_wins_only_when_set_closer_to_the_chat() {
    let g = setup(&["Ok."], 1).await;
    g.use_story(story()).await;
    g.user_setting("system_prompt", json!("FOR EVERY CHAT"))
        .await;
    let new = json!({"kind": "new"});
    let p = g.preview(new.clone()).await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains("MARKER") && !prompt.contains("FOR EVERY CHAT"));

    let (uid, chat) = (g.me, g.chat);
    g.h.store
        .write(Durability::Full, move |tx| {
            let scope = rt_core::settings::Scope::Chat(chat);
            let v = json!("FOR THIS CHAT. {{original}}");
            rt_store::settings::set_latest(tx, uid, scope, "system_prompt", &v)
        })
        .await
        .unwrap();
    let p = g.preview(new).await;
    let main = segment(&p, "preset: Main (from your system prompt)");
    in_order(main, &["FOR THIS CHAT. ", "MARKER"]);

    let tab = json!({"kind": "new", "overrides": {"system_prompt": "FOR THIS TAB"}});
    let p = g.preview(tab).await;
    assert!(segment(&p, "preset: Main (from your system prompt)").contains("FOR THIS TAB"));
}

#[tokio::test]
async fn a_history_that_is_off_leaves_what_rustytavern_adds() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pp-say001", "HELLO").await;
    g.user_setting("authors_note", json!("NOTE")).await;
    let mut doc = story();
    doc["prompt_order"][0]["order"][4]["enabled"] = json!(false);
    g.use_story(doc).await;
    let p = g
        .preview(json!({"kind": "new", "instruction": "BE KIND"}))
        .await;
    let prompt = p["prompt"].as_str().unwrap();
    assert!(!prompt.contains("HELLO"), "{prompt}");
    assert_eq!(p["dropped"], 0, "nothing was left out for room: {p}");
    in_order(prompt, &["MARKER", "NOTE", "DEEP", "STYLE", "BE KIND"]);
}

#[tokio::test]
async fn a_preset_that_leaves_no_room_for_the_message_is_an_error() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pp-say001", "HELLO").await;
    g.user_setting("context_length", json!(4096)).await;
    let mut doc = story();
    doc["prompts"][0]["content"] = json!("long words ".repeat(3000));
    g.use_story(doc).await;
    let done = g.reply("op-pp-gen001").await;
    assert_eq!(done["status"], "error", "{done}");
    let text = done.to_string();
    assert!(text.contains("Raise the context size"), "{text}");
    assert!(g.fake.requests().is_empty());

    // The inspector shows what takes the room, and says the same (#862).
    let p = g.preview(json!({"kind": "new"})).await;
    let why = p["does_not_fit"].as_str().unwrap();
    assert!(text.contains(why), "{why}");
    assert!(segment(&p, "preset: Main").contains("long words"));
    assert!(segment(&p, "preset: Style").contains("STYLE"));
    let main = p["segments"].as_array().unwrap().iter();
    let main = main.filter(|s| s["source"] == "preset: Main");
    let tokens: u64 = main.map(|s| s["tokens"].as_u64().unwrap()).sum();
    assert!(tokens > 4096, "{tokens}");
    assert!(g.fake.requests().is_empty());
}
