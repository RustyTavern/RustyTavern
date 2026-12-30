// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool entries of a preset (PRM-16): declared tools, state sent as the
//! answer to a call, and calls every reply starts with.

use super::tools::{CALL, Does, chat_api, kobold, long};
use super::*;

const NOTHING: &str = "";

impl<F> Gen<F> {
    /// Makes a preset with these tool entries, all on, and uses it.
    pub(super) async fn use_tools(&self, entries: &[Value]) -> i64 {
        let (s, _, p) = send(
            &self.h.app,
            post_local(
                "/api/presets",
                json!({"op_id": "op-pt-new01", "name": "Tools"}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{p}");
        let id = p["id"].as_i64().unwrap();
        let mut changes: Vec<Value> = Vec::new();
        for (i, tool) in entries.iter().enumerate() {
            changes.push(
                json!({"key": format!("prompts/t{i}"), "base_rev": 0, "value": {
                    "identifier": format!("t{i}"), "name": format!("Entry {i}"),
                    "role": "system", "content": NOTHING, "rustytavern_tool": tool,
                }}),
            );
        }
        let (s, j) = self.edit(id, "op-pt-edit1", json!(changes)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        self.user_setting("preset", json!(id)).await;
        id
    }

    pub(super) async fn edit(&self, id: i64, op: &str, changes: Value) -> (StatusCode, Value) {
        let (s, _, j) = send(
            &self.h.app,
            post_local(
                &format!("/api/presets/{id}/edit"),
                json!({"op_id": op, "changes": changes}),
            ),
        )
        .await;
        (s, j)
    }

    pub(super) async fn preview(&self, body: Value) -> Value {
        let (s, _, j) = send(
            &self.h.app,
            post_local(&format!("/api/chats/{}/prompt", self.chat), body),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }

    pub(super) async fn reply(&self, op: &str) -> Value {
        let (s, j) = self.generate(op, json!({"kind": "new"})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        self.ended(&j["id"]).await
    }
}

fn weather() -> Value {
    json!({"type": "declare", "tool": "weather", "description": "Tells the weather.",
        "parameters": {"properties": {"place": {"type": "string"}}},
        "result": "{{user}} sees rain."})
}

fn world() -> Value {
    json!({"type": "state", "tool": "world_state", "description": "The world now.",
        "arguments": {"of": "town"}, "result": "{{char}} is at the gate."})
}

fn start_with(tool: &str) -> Value {
    json!({"type": "call", "tool": tool, "arguments": {"n": 1}})
}

pub(super) fn segment<'a>(p: &'a Value, source: &str) -> &'a str {
    p["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source"] == source)
        .unwrap_or_else(|| panic!("no {source}: {p}"))["text"]
        .as_str()
        .unwrap()
}

#[tokio::test]
async fn a_text_backend_gets_all_three() {
    let ask = r#"<tool_call>{"name":"weather","arguments":{"place":"here"}}</tool_call>"#;
    let (g, ran) = kobold(&[&[ask], &["Wet."]], Does::Answer).await;
    g.allow_tool("always").await;
    g.use_tools(&[weather(), world(), start_with("probe")])
        .await;

    // The inspector shows them before anything runs.
    let p = g.preview(json!({"kind": "new"})).await;
    assert!(segment(&p, "tools").contains("Tells the weather."));
    assert!(segment(&p, "tool calls from the preset").contains("world_state"));
    assert!(segment(&p, "tool results from the preset").contains(" is at the gate."));
    assert!(!segment(&p, "tool results from the preset").contains("{{char}}"));
    assert_eq!(p["first_calls"][0]["tool"], "probe");
    assert_eq!(p["first_calls"][0]["label"], "Entry 2");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);

    let done = g.reply("op-pt-gen001").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Wet.");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);

    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    let first = sent[0]["prompt"].as_str().unwrap();
    let state = first.find(" is at the gate.").unwrap();
    assert!(state < first.find("answer 1").unwrap(), "{first}");
    assert!(!first.contains("sees rain."));
    let second = sent[1]["prompt"].as_str().unwrap();
    assert!(second.contains(" sees rain."), "{second}");
    assert!(!second.contains("{{user}}"), "{second}");

    // The calls made stay with the reply; the state is not one of them.
    let parts = g.tool_parts(&done["message_id"]).await;
    let calls: Vec<&Value> = parts
        .iter()
        .filter(|(k, _)| k == "tool_call")
        .map(|(_, c)| c)
        .collect();
    assert_eq!(calls.len(), 2, "{parts:?}");
    assert_eq!(calls[0]["label"], "Probe");
    assert_eq!(
        (&calls[1]["label"], &calls[1]["state"]),
        (&json!("Entry 0"), &json!("done"))
    );
}

#[tokio::test]
async fn a_chat_api_gets_them_in_its_own_fields() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.allow_tool("always").await;
    g.use_tools(&[world(), start_with("probe")]).await;
    let done = g.reply("op-pt-gen001").await;
    assert_eq!(done["output"], "There.", "{done}");
    let sent = g.fake.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "the call of the preset needs no request");
    let names: Vec<&Value> = sent[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["function"]["name"])
        .collect();
    assert_eq!(names, ["probe", "world_state"]);
    let m = sent[0]["messages"].as_array().unwrap();
    let [.., call, state, first, answer] = &m[..] else {
        panic!("{m:?}");
    };
    assert_eq!(call["tool_calls"][0]["function"]["name"], "world_state");
    assert_eq!(
        call["tool_calls"][0]["function"]["arguments"],
        r#"{"of":"town"}"#
    );
    assert_eq!(state["tool_call_id"], call["tool_calls"][0]["id"]);
    assert!(state["content"].as_str().unwrap().ends_with("at the gate."));
    assert_eq!(first["tool_calls"][0]["function"]["name"], "probe");
    assert_eq!(answer["content"], "answer 1");
}

#[tokio::test]
async fn a_call_of_a_tool_that_asks_waits_and_one_that_is_off_is_left_out() {
    let (g, ran) = kobold(&[&["Fine."]], Does::Answer).await;
    g.use_tools(&[start_with("probe")]).await;
    let done = g.reply("op-pt-gen001").await;
    assert_eq!(done["output"], "Fine.", "{done}");
    assert!(g.tool_parts(&done["message_id"]).await.is_empty());

    g.allow_tool("ask").await;
    let (j, step) = g.waiting("op-pt-gen002").await;
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);
    g.answer("op-pt-answer1", &step, true).await;
    let done = g.ended(&j["id"]).await;
    assert_eq!(done["output"], "Fine.", "{done}");
    // Going on after the answer does not start the reply over.
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(g.state_of(&done["message_id"]).await, ["done"]);
}

#[tokio::test]
async fn the_presets_call_leaves_the_model_its_rounds() {
    let (g, ran) = kobold(&[&[CALL], &["Fine."]], Does::Answer).await;
    g.allow_tool("always").await;
    g.user_setting("tool_rounds", json!(1)).await;
    g.use_tools(&[start_with("probe")]).await;
    let done = g.reply("op-pt-gen001").await;
    assert_eq!(done["output"], "Fine.", "{done}");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[tokio::test]
async fn only_whole_replies_get_them_and_an_edited_prompt_is_sent_as_written() {
    let (g, ran) = kobold(&[&["Fine."]], Does::Answer).await;
    g.allow_tool("always").await;
    g.use_tools(&[world(), start_with("probe")]).await;
    let p = g.preview(json!({"kind": "impersonate"})).await;
    assert!(
        !p["prompt"].as_str().unwrap().contains("at the gate."),
        "{p}"
    );
    assert!(p.get("first_calls").is_none());

    let (_, j) = g
        .generate(
            "op-pt-gen001",
            json!({"kind": "new", "prompt": "Just this:"}),
        )
        .await;
    g.ended(&j["id"]).await;
    assert_eq!(g.fake.requests()[0]["prompt"], "Just this:");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_waiting_reply_keeps_the_entries_it_was_queued_with() {
    let (g, _) = kobold(&[&["Fine."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let id = g.use_tools(&[world(), start_with("probe")]).await;
    let (j, step) = g.waiting("op-pt-gen001").await;
    let (s, e) = g
        .edit(
            id,
            "op-pt-edit2",
            json!([{"key": "prompts/t0", "base_rev": 1, "value": null}]),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    g.answer("op-pt-answer1", &step, true).await;
    g.ended(&j["id"]).await;
    let sent = g.fake.requests();
    assert!(sent[0]["prompt"].as_str().unwrap().contains("at the gate."));
}

#[tokio::test]
async fn an_entry_that_cannot_be_sent_is_refused() {
    let (g, _) = kobold(&[&["Fine."]], Does::Answer).await;
    let id = g.use_tools(&[world()]).await;
    let bad = json!([{"key": "prompts/t0", "base_rev": 1, "value": {
        "identifier": "t0", "rustytavern_tool": {"type": "state", "tool": "two words"}}}]);
    let (s, j) = g.edit(id, "op-pt-edit2", bad).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j.to_string().contains("two words"), "{j}");
}

#[tokio::test]
async fn an_own_preset_comes_back_from_its_file_and_its_copy_has_the_entries() {
    let (g, _) = kobold(&[&["Fine."]], Does::Answer).await;
    let id = g.use_tools(&[weather(), world()]).await;
    let uid = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            let scope = rt_core::settings::Scope::Preset(id);
            for (k, v) in [
                ("sampler.temperature", json!(0.7)),
                ("max_tokens", json!(222)),
                // An id on this server.
                ("lorebooks", json!([1])),
            ] {
                rt_store::settings::set_latest(tx, uid, scope, k, &v)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    // It is not SillyTavern's format, so its switch does not matter.
    g.user_setting("interop.sillytavern", json!(false)).await;
    let read = |id: i64| get(&format!("/api/presets/{id}/export"), None);
    let (s, _, file) = send(&g.h.app, read(id)).await;
    assert_eq!(s, StatusCode::OK, "{file}");
    assert_eq!(file["rustytavern_preset"]["settings"]["max_tokens"], 222);
    assert!(!file.to_string().contains("lorebooks"));

    let import = Request::post("/api/presets/import?op_id=op-pt-imp01&name=Back")
        .header(CSRF_HEADER, "1")
        .body(Body::from(file.to_string()))
        .unwrap();
    let (s, _, back) = send(&g.h.app, import).await;
    assert_eq!(s, StatusCode::OK, "{back}");
    assert_eq!(back["kind"], "generation");
    let (_, _, again) = send(&g.h.app, read(back["id"].as_i64().unwrap())).await;
    assert_eq!(again, file);

    let copy = json!({"op_id": "op-pt-copy1", "name": "Copy", "copy_from": id});
    let (_, _, copy) = send(&g.h.app, post_local("/api/presets", copy)).await;
    let (_, _, copied) = send(&g.h.app, read(copy["id"].as_i64().unwrap())).await;
    assert_eq!(copied, file);
}

#[tokio::test]
async fn a_long_state_is_shortened_when_calls_need_its_room() {
    let (g, _) = kobold(&[&[CALL], &["Done."]], Does::AnswerLong).await;
    g.allow_tool("always").await;
    g.user_setting("context_length", json!(2048)).await;
    let mut state = world();
    state["result"] = json!(long("STATE", 3000));
    g.use_tools(&[state]).await;
    // Fits beside the whole state, with no room for a call.
    let left = 2048
        - 300
        - g.preview(json!({"kind": "new"})).await["tokens"]
            .as_u64()
            .unwrap();
    g.say(
        "op-pt-say001",
        &long("NEWEST", (left as usize - 30) * 7 / 2),
    )
    .await;
    let done = g.reply("op-pt-gen001").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.requests();
    let prompt = |i: usize| sent[i]["prompt"].as_str().unwrap();
    assert!(prompt(0).contains("NEWEST"), "{}", prompt(0));
    assert!(!prompt(0).contains("[The rest was cut off.]"));
    for part in ["NEWEST", "STATE blah", "answer 1 and more"] {
        assert!(prompt(1).contains(part), "{part}: {}", prompt(1));
    }
}
