// SPDX-License-Identifier: AGPL-3.0-or-later

//! The numbers of an imported SillyTavern preset in a reply (#876).

use super::tools::{CALL, Does, chat_api, kobold};
use super::*;

fn numbers() -> Value {
    json!({
        "chat_completion_source": "openai",
        "temperature": 0.123,
        "openai_max_context": 3000,
        "openai_max_tokens": 77,
    })
}

#[tokio::test]
async fn a_text_backend_gets_the_presets_numbers() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    g.use_story(numbers()).await;
    let done = g.reply("op-pv-gen001").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = &g.fake.requests()[0];
    assert_eq!(
        json!([
            sent["temperature"],
            sent["max_context_length"],
            sent["max_length"]
        ]),
        json!([0.123, 3000, 77]),
        "{sent}"
    );
}

#[tokio::test]
async fn a_chat_api_gets_the_presets_numbers() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.say("op-pv-say001", "HELLO").await;
    let mut doc = numbers();
    doc["openai_max_context"] = json!(32000);
    g.use_story(doc).await;
    let done = g.reply("op-pv-gen001").await;
    assert_eq!(done["status"], "done", "{done}");
    let sent = g.fake.lock().unwrap()[0].clone();
    assert_eq!(
        json!([sent["temperature"], sent["max_tokens"]]),
        json!([0.123, 77]),
        "{sent}"
    );
    let p = g.preview(json!({"kind": "new"})).await;
    assert_eq!(p["context_length"], 32000, "{p}");
}

#[tokio::test]
async fn a_context_size_stands_when_the_api_reports_none() {
    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.user_setting("context_length", json!(32000)).await;
    let p = g.preview(json!({"kind": "new"})).await;
    assert_eq!(p["context_length"], 32000);
}

impl<F> Gen<F> {
    async fn set_in(&self, scope: rt_core::settings::Scope, key: &str, value: Value) {
        let (uid, key) = (self.me, key.to_string());
        self.h
            .store
            .write(Durability::Full, move |tx| {
                rt_store::settings::set_latest(tx, uid, scope, &key, &value)
            })
            .await
            .unwrap();
    }
}

/// Temperature, context size and reply length of request `n`.
fn sizes(g: &Gen, n: usize) -> Value {
    let sent = &g.fake.requests()[n];
    json!([
        sent["temperature"],
        sent["max_context_length"],
        sent["max_length"]
    ])
}

#[tokio::test]
async fn the_numbers_count_as_the_presets_own() {
    use rt_core::settings::Scope;
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    let id = g.use_story(numbers()).await;
    let set = async |scope, t: f64, context: u64, length: u64| {
        g.set_in(scope, "sampler.temperature", json!(t)).await;
        g.set_in(scope, "context_length", json!(context)).await;
        g.set_in(scope, "max_tokens", json!(length)).await;
    };
    // The fixture has one of each.
    let (connection, character): (i64, i64) =
        g.h.store
            .read(|c| {
                let ids = "SELECT (SELECT id FROM connections), (SELECT id FROM characters)";
                Ok(c.query_row(ids, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
            })
            .await
            .unwrap();
    set(Scope::User, 0.2, 2000, 20).await;
    set(Scope::Connection(connection), 0.3, 2500, 25).await;
    g.reply("op-pv-gen001").await;
    assert_eq!(sizes(&g, 0), json!([0.123, 3000, 77]), "over wider ones");

    set(Scope::Preset(id), 0.4, 4000, 40).await;
    g.reply("op-pv-gen002").await;
    assert_eq!(sizes(&g, 1), json!([0.4, 4000, 40]), "set on the page");

    set(Scope::Character(character), 0.45, 4500, 45).await;
    g.reply("op-pv-gen005").await;
    assert_eq!(
        sizes(&g, 2),
        json!([0.45, 4500, 45]),
        "set for the character"
    );

    set(Scope::Chat(g.chat), 0.5, 5000, 50).await;
    g.reply("op-pv-gen003").await;
    assert_eq!(sizes(&g, 3), json!([0.5, 5000, 50]), "set for the chat");

    let tab = json!({"kind": "new", "overrides": {
        "sampler.temperature": 0.6, "context_length": 6000, "max_tokens": 60}});
    let (_, j) = g.generate("op-pv-gen004", tab).await;
    g.ended(&j["id"]).await;
    assert_eq!(sizes(&g, 4), json!([0.6, 6000, 60]), "set for the tab");
}

#[tokio::test]
async fn an_off_value_turns_off_one_set_wider() {
    let mut doc = numbers();
    doc["top_k"] = json!(0);
    doc["seed"] = json!(-1);
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    g.user_setting("sampler.top_k", json!(40)).await;
    g.user_setting("sampler.min_p", json!(0.05)).await;
    g.use_story(doc.clone()).await;
    g.reply("op-pv-gen001").await;
    let sent = &g.fake.requests()[0];
    // KoboldCpp has a default of its own, so it is told.
    assert_eq!(sent["top_k"], 0, "{sent}");
    assert_eq!(sent["min_p"], 0.05, "the file does not say");

    let (g, _) = chat_api(vec![vec![json!({"content": "There."})]], Does::Answer).await;
    g.say("op-pv-say001", "HELLO").await;
    g.user_setting("sampler.top_k", json!(40)).await;
    g.use_story(doc).await;
    g.reply("op-pv-gen001").await;
    let sent = g.fake.lock().unwrap()[0].clone();
    // Nor is anything known about this server's defaults. No seed is random.
    assert_eq!(
        (sent.get("top_k"), sent.get("seed")),
        (Some(&json!(0)), None),
        "{sent}"
    );
}

#[tokio::test]
async fn a_number_taken_out_of_the_preset_is_not_sent() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    let id = g.use_story(numbers()).await;
    let change = json!([{"key": "temperature", "base_rev": 0, "value": null}]);
    let (s, e) = g.edit(id, "op-pv-edit1", change).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    g.reply("op-pv-gen001").await;
    let sent = &g.fake.requests()[0];
    assert_eq!(sent.get("temperature"), None, "{sent}");
    assert_eq!(sent["max_length"], 77);
}

#[tokio::test]
async fn a_text_completion_preset_needs_no_copying() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    let me = g.me;
    let id =
        g.h.store
            .write(Durability::Full, move |tx| {
                let doc = json!({"temp": 0.7, "genamt": 90, "max_length": 2500,
                    "dry_multiplier": 0.8, "dry_penalty_last_n": 2048});
                rt_store::books::import_preset(tx, me, "text_completion", "T", "", &doc)
            })
            .await
            .unwrap()
            .id;
    g.user_setting("preset", json!(id)).await;
    g.reply("op-pv-gen001").await;
    assert_eq!(sizes(&g, 0), json!([0.7, 2500, 90]));
    let sent = &g.fake.requests()[0];
    assert_eq!(
        (&sent["dry_multiplier"], &sent["dry_penalty_last_n"]),
        (&json!(0.8), &json!(2048)),
        "{sent}"
    );
}

#[tokio::test]
async fn a_waiting_reply_keeps_the_numbers_it_was_queued_with() {
    let (g, _) = kobold(&[&[CALL], &["Fine."]], Does::Answer).await;
    g.allow_tool("ask").await;
    let id = g.use_story(numbers()).await;
    let (j, step) = g.waiting("op-pv-gen001").await;
    let change = json!([{"key": "temperature", "base_rev": 0, "value": 0.9},
        {"key": "openai_max_context", "base_rev": 0, "value": 2000},
        {"key": "openai_max_tokens", "base_rev": 0, "value": 9}]);
    let (s, e) = g.edit(id, "op-pv-edit1", change).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    g.answer("op-pv-answer1", &step, true).await;
    g.ended(&j["id"]).await;
    assert_eq!(sizes(&g, 1), json!([0.123, 3000, 77]));
    g.reply("op-pv-gen002").await;
    assert_eq!(sizes(&g, 2), json!([0.9, 2000, 9]));
}

impl<F> Gen<F> {
    async fn in_use(&self, scope: &str) -> Value {
        let uri = format!("/api/settings/in-use?scope={scope}");
        let (s, _, v) = send(&self.h.app, get(&uri, None)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }
}

#[tokio::test]
async fn a_page_is_told_the_values_a_reply_uses() {
    use rt_core::settings::Scope;
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say001", "HELLO").await;
    let connection: i64 =
        g.h.store
            .read(|c| Ok(c.query_row("SELECT id FROM connections", [], |r| r.get(0))?))
            .await
            .unwrap();
    let conn = format!("connection:{connection}");
    let of = |v: &Value, key: &str, side: &str| v["values"][key][side].clone();

    let v = g.in_use("user").await;
    assert_eq!(v["preset"], Value::Null);
    assert_eq!(v["connection"]["id"], connection);
    assert_eq!(v["values"], json!({}));

    // An older setting that holds the samplers in one object counts too.
    g.user_setting("samplers", json!({"temperature": 0.2, "min_p": 0.05}))
        .await;
    g.user_setting("sampler.min_p", json!(0.06)).await;
    g.user_setting("max_tokens", json!(20)).await;
    g.set_in(Scope::Connection(connection), "max_tokens", json!(25))
        .await;
    let v = g.in_use(&conn).await;
    assert_eq!(
        of(&v, "sampler.temperature", "wider"),
        json!({"value": 0.2, "from": "user"})
    );
    assert_eq!(of(&v, "sampler.min_p", "wider")["value"], 0.06);
    assert_eq!(of(&v, "max_tokens", "wider")["value"], 20);
    assert_eq!(of(&v, "max_tokens", "closer"), Value::Null);

    // The numbers of the active preset's file win over both.
    let id = g.use_story(numbers()).await;
    let preset = format!("preset:{id}");
    let v = g.in_use("user").await;
    assert_eq!(v["preset"]["id"], id);
    assert_eq!(v["preset"]["has_order"], false);
    assert_eq!(
        of(&v, "sampler.temperature", "closer"),
        json!({"value": 0.123, "from": preset})
    );
    assert_eq!(of(&v, "sampler.min_p", "closer"), Value::Null);
    let v = g.in_use(&conn).await;
    assert_eq!(of(&v, "max_tokens", "closer")["value"], 77);

    // Set for the preset, that one wins, and its file is what it falls back to.
    g.set_in(Scope::Preset(id), "sampler.temperature", json!(0.4))
        .await;
    let v = g.in_use(&preset).await;
    assert_eq!(
        of(&v, "sampler.temperature", "wider"),
        json!({"value": 0.123, "from": preset})
    );
    assert_eq!(of(&v, "sampler.min_p", "wider")["from"], "user");
    let v = g.in_use("user").await;
    let shown = |key| of(&v, key, "closer")["value"].clone();
    g.reply("op-pv-gen001").await;
    assert_eq!(
        sizes(&g, 0),
        json!([
            shown("sampler.temperature"),
            shown("context_length"),
            shown("max_tokens")
        ]),
        "the page and the reply agree"
    );
    assert_eq!(g.fake.requests()[0]["min_p"], 0.06);
}

#[tokio::test]
async fn a_page_shows_the_context_size_the_backend_can_take() {
    use rt_core::settings::Scope;
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say002", "HELLO").await;
    let id = g.use_story(numbers()).await;
    g.set_in(Scope::Preset(id), "context_length", json!(1_000_000))
        .await;
    let v = g.in_use("user").await;
    g.reply("op-pv-gen002").await;
    let shown = &v["values"]["context_length"]["closer"]["value"];
    assert_eq!(shown, &sizes(&g, 0)[1]);
    assert_ne!(shown, &json!(1_000_000));
}

#[tokio::test]
async fn a_null_in_an_older_samplers_object_is_not_a_value() {
    use rt_core::settings::Scope;
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say003", "HELLO").await;
    let id = g.use_story(numbers()).await;
    g.set_in(Scope::Preset(id), "samplers", json!({"temperature": null}))
        .await;
    let v = g.in_use(&format!("preset:{id}")).await;
    g.reply("op-pv-gen003").await;
    assert_eq!(v["values"]["sampler.temperature"]["wider"]["value"], 0.123);
    assert_eq!(sizes(&g, 0)[0], 0.123);
}

#[tokio::test]
async fn a_chat_is_told_what_is_used_below_its_own_settings() {
    let g = setup(&["Ok."], 1).await;
    g.say("op-pv-say004", "HELLO").await;
    g.use_story(numbers()).await;
    g.user_setting("sampler.min_p", json!(0.06)).await;
    let v = g.in_use(&format!("chat:{}", g.chat)).await;
    assert_eq!(v["values"]["sampler.temperature"]["wider"]["value"], 0.123);
    assert_eq!(v["values"]["sampler.min_p"]["wider"]["value"], 0.06);
    assert_eq!(v["values"]["max_tokens"]["wider"]["value"], 77);
    g.reply("op-pv-gen004").await;
    assert_eq!(sizes(&g, 0)[0], 0.123);
}

#[tokio::test]
async fn only_places_with_reply_settings_can_be_asked_about() {
    let g = setup(&["Ok."], 1).await;
    for (scope, want) in [
        ("tab".to_string(), StatusCode::BAD_REQUEST),
        ("preset:999".to_string(), StatusCode::NOT_FOUND),
        ("connection:999".to_string(), StatusCode::NOT_FOUND),
    ] {
        let uri = format!("/api/settings/in-use?scope={scope}");
        assert_eq!(send(&g.h.app, get(&uri, None)).await.0, want, "{scope}");
    }
}
