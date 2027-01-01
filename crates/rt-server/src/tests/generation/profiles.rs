// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connection profiles (#1215): a profile is a connection with its settings.
//! What wins between a profile and a preset, tools a profile turns off, and
//! adding, copying and removing profiles.

use rt_core::settings::Scope;

use super::tools::{CALL, Does, kobold, kobold_at};
use super::*;

impl<F> Gen<F> {
    async fn profile(&self) -> i64 {
        self.h
            .store
            .read(|c| {
                let first = "SELECT id FROM connections ORDER BY id LIMIT 1";
                Ok(c.query_row(first, [], |r| r.get(0))?)
            })
            .await
            .unwrap()
    }

    async fn store_in(&self, scope: Scope, key: &str, value: Value) {
        let (uid, key) = (self.me, key.to_string());
        self.h
            .store
            .write(Durability::Full, move |tx| {
                rt_store::settings::set_latest(tx, uid, scope, &key, &value)
            })
            .await
            .unwrap();
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, _, j) = send(&self.h.app, post_local(path, body)).await;
        (s, j)
    }

    async fn done_ok(&self, path: &str, body: Value) -> Value {
        let (s, j) = self.post(path, body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }

    async fn fetch(&self, path: &str) -> Value {
        let (s, _, j) = send(&self.h.app, get(path, None)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }
}

/// A preset with a temperature of 0.1 and a system prompt, which nothing
/// picks yet.
async fn preset(g: &Gen) -> i64 {
    let id = g
        .use_story(json!({
            "chat_completion_source": "openai",
            "temperature": 0.1,
            "prompts": [
                {"identifier": "main", "role": "system", "content": "PRESET MAIN"},
                {"identifier": "chatHistory", "marker": true},
            ],
            "prompt_order": [{"character_id": 100001, "order": [
                {"identifier": "main", "enabled": true},
                {"identifier": "chatHistory", "enabled": true},
            ]}],
        }))
        .await;
    g.store_in(Scope::User, "preset", Value::Null).await;
    id
}

/// The temperature and system prompt of the last request.
fn sent(g: &Gen) -> (f64, &'static str) {
    let last = g.fake.requests().pop().unwrap();
    let prompt = last["prompt"].as_str().unwrap();
    let from = |s| prompt.contains(s);
    let system = match (from("PRESET MAIN"), from("PROFILE PROMPT")) {
        (true, false) => "preset",
        (false, true) => "profile",
        both => panic!("{both:?} in {prompt}"),
    };
    (last["temperature"].as_f64().unwrap(), system)
}

#[tokio::test]
async fn a_profile_wins_over_the_preset_it_picks() {
    // Given a profile and a preset that set the same
    let g = setup(&["Ok."], 1).await;
    g.say("op-pr-say001", "HELLO").await;
    let (p, preset) = (g.profile().await, preset(&g).await);
    let profile = Scope::Connection(p);
    g.store_in(profile, "sampler.temperature", json!(0.7)).await;
    g.store_in(profile, "system_prompt", json!("PROFILE PROMPT"))
        .await;

    // When the profile picks the preset, then its own values are used
    g.store_in(profile, "preset", json!(preset)).await;
    g.reply("op-pr-gen001").await;
    assert_eq!(sent(&g), (0.7, "profile"));
    let of = async |scope: &str| {
        let uri = format!("/api/settings/in-use?scope={scope}");
        g.fetch(&uri).await["values"]["sampler.temperature"].clone()
    };
    let v = of(&format!("connection:{p}")).await;
    assert_eq!(
        (&v["wider"]["value"], &v["closer"]),
        (&json!(0.1), &Value::Null)
    );
    let v = of(&format!("preset:{preset}")).await;
    assert_eq!(
        v["closer"],
        json!({"value": 0.7, "from": format!("connection:{p}")})
    );
    let shown = g.fetch(&format!("/api/chats/{}/connection", g.chat)).await;
    assert_eq!(shown["preset"]["from"], "connection");

    // When the chat picks it, then the preset's are
    g.store_in(Scope::Chat(g.chat), "preset", json!(preset))
        .await;
    g.reply("op-pr-gen002").await;
    assert_eq!(sent(&g), (0.1, "preset"));
    g.store_in(Scope::Chat(g.chat), "preset", Value::Null).await;

    // When all chats have it, then the preset's are too, as before
    g.store_in(profile, "preset", Value::Null).await;
    let (uid, chat) = (g.me, g.chat);
    g.h.store
        .write(Durability::Full, move |tx| {
            rt_store::settings::forget(tx, uid, profile, "preset")?;
            rt_store::settings::forget(tx, uid, Scope::Chat(chat), "preset")
        })
        .await
        .unwrap();
    g.store_in(Scope::User, "preset", json!(preset)).await;
    g.reply("op-pr-gen003").await;
    assert_eq!(sent(&g), (0.1, "preset"));
    let v = of(&format!("connection:{p}")).await;
    assert_eq!(v["closer"]["value"], 0.1);
}

#[tokio::test]
async fn the_prompt_order_of_a_profile_decides_about_automatic_summaries() {
    // Given a profile that sends the summary, with a preset that does not
    let g = setup(&["Ok."], 1).await;
    let p = Scope::Connection(g.profile().await);
    let made = g
        .done_ok(
            "/api/presets",
            json!({"op_id": "op-pr-pre001", "name": "P"}),
        )
        .await;
    let preset = made["id"].as_i64().unwrap();
    let order = |on: bool| json!([{"part": "summary", "on": on}]);
    g.store_in(p, "preset", json!(preset)).await;
    g.store_in(p, "prompt_parts_order", order(true)).await;
    g.store_in(Scope::Preset(preset), "prompt_parts_order", order(false))
        .await;
    let (uid, chat) = (g.me, g.chat);
    let on = async || {
        g.h.store
            .read(move |c| rt_engine::summary::in_prompt(c, uid, chat))
            .await
            .unwrap()
            .on
    };
    // Then the profile's order counts
    assert!(on().await);
    // And a preset picked by the chat wins over it
    g.store_in(Scope::Chat(chat), "preset", json!(preset)).await;
    assert!(!on().await);
}

#[tokio::test]
async fn a_tool_turned_off_in_a_profile_is_not_offered() {
    // Given a tool that is on, and off in one of two profiles
    let (g, ran) = kobold(&[&[CALL], &["Done."]], Does::Answer).await;
    g.allow_tool("always").await;
    let p = g.profile().await;
    let copy = json!({"op_id": "op-pr-dup001", "name": "With tools", "settings": true});
    let other = g
        .done_ok(&format!("/api/connections/{p}/duplicate"), copy)
        .await;
    g.store_in(Scope::Connection(p), "tool.probe", json!("off"))
        .await;
    g.say("op-pr-say001", "Go on").await;

    // When it writes and calls the tool all the same
    let (_, j) = g.generate("op-pr-gen001", json!({"kind": "new"})).await;
    let done = g.ended(&j["id"]).await;
    // Then the tool was not described and did not run
    assert_eq!(done["status"], "done", "{done}");
    let prompt = g.fake.requests()[0]["prompt"].to_string();
    assert!(!prompt.contains("probe"), "{prompt}");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);

    // And the other profile offers it
    let body = json!({"kind": "new", "connection_id": other["id"]});
    let (_, j) = g.generate("op-pr-gen002", body).await;
    g.ended(&j["id"]).await;
    let prompt = g.fake.requests().pop().unwrap()["prompt"].to_string();
    assert!(prompt.contains("probe"), "{prompt}");
}

#[tokio::test]
async fn a_tool_turned_off_in_the_profile_during_a_reply_does_not_run() {
    // Given a reply that waits for leave to call a tool
    let (g, ran) = kobold(&[&[CALL], &[CALL], &["Done."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let (job, step) = g.waiting("op-pr-gen001").await;
    // When the tool is turned off in the profile and the model calls it again
    g.store_in(
        Scope::Connection(g.profile().await),
        "tool.probe",
        json!("off"),
    )
    .await;
    g.answer("op-pr-ans001", &step, true).await;
    let done = g.ended(&job["id"]).await;
    // Then only the call from before ran
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(g.state_of(&done["message_id"]).await, ["done", "failed"]);
}

#[tokio::test]
async fn a_tool_turned_off_while_a_round_streams_is_not_offered_in_the_next() {
    // Given a reply whose first round is being written, with a tool that is on
    let replies: &[&[&str]] = &[&["Let me see. ", "Well. ", CALL], &["Done."]];
    let (g, ran) = kobold_at(replies, Does::Answer, Duration::from_millis(300)).await;
    g.allow_tool("always").await;
    g.say("op-pr-say001", "Go on").await;
    let (_, j) = g.generate("op-pr-gen001", json!({"kind": "new"})).await;
    while g.fake.requests().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // When the profile turns the tool off before the model calls it
    let off = Scope::Connection(g.profile().await);
    g.store_in(off, "tool.probe", json!("off")).await;
    let done = g.ended(&j["id"]).await;
    // Then it does not run, and the next round does not describe it
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0);
    let prompts: Vec<String> = g
        .fake
        .requests()
        .iter()
        .map(|r| r["prompt"].to_string())
        .collect();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("Counts."), "{}", prompts[0]);
    assert!(!prompts[1].contains("Counts."), "{}", prompts[1]);
}

#[tokio::test]
async fn a_profile_cannot_turn_a_tool_on() {
    // Given a tool that is off for all chats
    let (g, _) = kobold(&[&["Done."]], Does::Answer).await;
    let p = g.profile().await;
    let set = async |op: &str, value: &str| {
        let change = json!({"scope": format!("connection:{p}"), "key": "tool.probe", "value": value, "base_rev": 0});
        g.post("/api/settings", json!({"op_id": op, "changes": [change]}))
            .await
    };
    // When a profile sets it to anything but off, then that is refused
    for (i, value) in ["always", "ask", "on"].iter().enumerate() {
        let (s, j) = set(&format!("op-pr-set00{i}"), value).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
        assert!(j["message"].as_str().unwrap().contains("off"), "{j}");
    }
    assert_eq!(set("op-pr-set009", "off").await.0, StatusCode::OK);
    // And one that is stored anyway does not count
    g.store_in(Scope::Connection(p), "tool.probe", json!("always"))
        .await;
    let (_, j) = g.generate("op-pr-gen001", json!({"kind": "new"})).await;
    g.ended(&j["id"]).await;
    let prompt = g.fake.requests()[0]["prompt"].to_string();
    assert!(!prompt.contains("probe"), "{prompt}");
}

#[tokio::test]
async fn a_profile_is_copied_with_its_settings_or_without() {
    // Given a profile with a setting and a key
    let g = setup(&["Ok."], 1).await;
    let p = g.profile().await;
    g.store_in(Scope::Connection(p), "max_tokens", json!(77))
        .await;
    let first = g.fetch("/api/connections").await[0].clone();
    let path = format!("/api/connections/{p}/duplicate");

    // When it is duplicated, twice with one request
    let body = json!({"op_id": "op-pr-dup001", "name": "Copy", "settings": true});
    let copy = g.done_ok(&path, body.clone()).await;
    assert_eq!(g.done_ok(&path, body).await, copy);
    // Then there is one copy, on the same server and with the settings
    assert_eq!(copy["name"], "Copy");
    for same in ["server_id", "caps", "load_model", "base_url"] {
        assert_eq!(copy[same], first[same]);
    }
    let settings = async |id: &Value| {
        g.fetch(&format!("/api/settings?scope=connection:{id}"))
            .await["entries"]
            .clone()
    };
    assert_eq!(settings(&copy["id"]).await["max_tokens"]["value"], 77);

    // When one is added without them, then it has none
    let body = json!({"op_id": "op-pr-dup002", "name": "Plain", "settings": false});
    let plain = g.done_ok(&path, body).await;
    assert_eq!(settings(&plain["id"]).await, json!({}));
    assert_eq!(
        g.fetch("/api/connections").await.as_array().unwrap().len(),
        3
    );

    // And a name it cannot have is refused
    let body = json!({"op_id": "op-pr-dup003", "name": " ", "settings": false});
    assert_eq!(g.post(&path, body).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn removing_a_connection_takes_its_profiles_along_and_back() {
    // Given a connection with two profiles, one with a setting
    let g = setup(&["Ok."], 1).await;
    let p = g.profile().await;
    g.store_in(Scope::Connection(p), "max_tokens", json!(77))
        .await;
    let body = json!({"op_id": "op-pr-dup001", "name": "Second", "settings": true});
    let second = g
        .done_ok(&format!("/api/connections/{p}/duplicate"), body)
        .await;
    let list = async || g.fetch("/api/connections").await;
    let named = |l: &Value| -> Vec<Value> {
        let all = l.as_array().unwrap().iter();
        all.map(|c| json!({"id": c["id"], "base_rev": c["rev"]}))
            .collect()
    };
    let path = format!("/api/connections/{p}/remove");
    let both = named(&list().await);

    // When the page did not know about one of them, or it changed meanwhile
    let body = json!({"op_id": "op-pr-rem001", "profiles": [both[0]]});
    assert_eq!(g.post(&path, body).await.0, StatusCode::CONFLICT);
    let stale = json!({"op_id": "op-pr-ren001", "base_rev": second["rev"], "name": "Renamed"});
    g.done_ok(&format!("/api/connections/{}/update", second["id"]), stale)
        .await;
    let body = json!({"op_id": "op-pr-rem002", "profiles": both});
    assert_eq!(g.post(&path, body).await.0, StatusCode::CONFLICT);
    // Then nothing is removed
    assert_eq!(list().await.as_array().unwrap().len(), 2);

    // When it names both, with a retry
    let body = json!({"op_id": "op-pr-rem003", "profiles": named(&list().await)});
    let gone = g.done_ok(&path, body.clone()).await;
    assert_eq!(g.done_ok(&path, body).await, gone);
    // Then both are one item of the trash
    assert_eq!(list().await, json!([]));
    let trash = g.fetch("/api/trash").await;
    assert_eq!(trash.as_array().unwrap().len(), 1, "{trash}");
    let name = trash[0]["name"].as_str().unwrap();
    assert!(name.contains("Renamed") && name.contains(", "), "{name}");

    // When it is restored, then both are back with their settings
    let body = json!({"op_id": "op-pr-res001", "kind": "connection", "id": trash[0]["id"]});
    g.done_ok("/api/trash/restore", body).await;
    assert_eq!(list().await.as_array().unwrap().len(), 2);
    assert_eq!(g.fetch("/api/trash").await, json!([]));
    let kept = g
        .fetch(&format!("/api/settings?scope=connection:{p}"))
        .await;
    assert_eq!(kept["entries"]["max_tokens"]["value"], 77);

    // When they are removed one at a time, then each is its own item
    for (i, c) in named(&list().await).iter().enumerate() {
        let body = json!({"op_id": format!("op-pr-del00{i}"), "kind": "connection",
                          "id": c["id"], "base_rev": c["base_rev"]});
        g.done_ok("/api/trash/delete", body).await;
    }
    assert_eq!(g.fetch("/api/trash").await.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_removed_connection_can_be_deleted_forever() {
    // Given a removed connection with two profiles that wrote nothing
    let g = setup(&["Ok."], 1).await;
    let p = g.profile().await;
    let body = json!({"op_id": "op-pr-dup001", "name": "Second", "settings": true});
    g.done_ok(&format!("/api/connections/{p}/duplicate"), body)
        .await;
    let list = g.fetch("/api/connections").await;
    let all: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| json!({"id": c["id"], "base_rev": c["rev"]}))
        .collect();
    let body = json!({"op_id": "op-pr-rem001", "profiles": all});
    g.done_ok(&format!("/api/connections/{p}/remove"), body)
        .await;
    let item = g.fetch("/api/trash").await[0]["id"].clone();
    // When it is deleted forever
    let body = json!({"op_id": "op-pr-pur001", "kind": "connection", "id": item});
    let done = g.done_ok("/api/trash/purge", body).await;
    // Then nothing of it is left
    assert_eq!(done["purged"], true);
    assert_eq!(g.fetch("/api/trash").await, json!([]));
    let left: i64 =
        g.h.store
            .read(|c| {
                let rows = "SELECT (SELECT count(*) FROM connections)
                                 + (SELECT count(*) FROM api_servers)";
                Ok(c.query_row(rows, [], |r| r.get(0))?)
            })
            .await
            .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn deleting_a_connection_forever_says_when_a_part_was_kept() {
    // Given a removed connection with a profile that wrote a reply and one that did not
    let g = setup(&["Ok."], 1).await;
    let p = g.profile().await;
    let (_, j) = g.generate("op-pr-gen001", json!({"kind": "new"})).await;
    g.ended(&j["id"]).await;
    let body = json!({"op_id": "op-pr-dup001", "name": "Second", "settings": true});
    g.done_ok(&format!("/api/connections/{p}/duplicate"), body)
        .await;
    let list = g.fetch("/api/connections").await;
    let all: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| json!({"id": c["id"], "base_rev": c["rev"]}))
        .collect();
    let body = json!({"op_id": "op-pr-rem001", "profiles": all});
    g.done_ok(&format!("/api/connections/{p}/remove"), body)
        .await;
    // When it is deleted forever
    let body = json!({"op_id": "op-pr-pur001", "kind": "connection", "id": p});
    let done = g.done_ok("/api/trash/purge", body).await;
    // Then the answer says that only a part is gone
    assert_eq!(done, json!({"purged": false, "partly": true}));
    // And again, when nothing more can go, that all of it was kept
    let body = json!({"op_id": "op-pr-pur002", "kind": "connection", "id": p});
    let done = g.done_ok("/api/trash/purge", body).await;
    assert_eq!(done, json!({"purged": false, "partly": false}));
}
