// SPDX-License-Identifier: AGPL-3.0-or-later

//! How a group chat opens and the scenario it shares (GRP-05): the greeting
//! setting, group-only greetings, changing the opening before anyone writes,
//! and the group scenario in the prompt.

use super::*;

/// A V3 card with every kind of greeting and its own scenario.
async fn v3_character(g: &Gen, name: &'static str) -> i64 {
    let user = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            let card = json!({"spec": "chara_card_v3", "spec_version": "3.0", "data": {
                "name": name,
                "description": format!("{name} is here."),
                "scenario": format!("{name}'s own scenario."),
                "first_mes": format!("{name} waves."),
                "alternate_greetings": [format!("{name} nods."), " "],
                "group_only_greetings": [format!("{name} greets everyone.")],
            }})
            .to_string();
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v3",
                    name,
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

async fn post(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    (s, j)
}

async fn group(g: &Gen, op: &str, ids: &[i64], greeting: Value) -> i64 {
    let mut body = json!({"op_id": op, "character_ids": ids});
    if !greeting.is_null() {
        body["greeting"] = greeting;
    }
    let (s, j) = post(g, "/api/chats/group", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["chat_id"].as_i64().unwrap()
}

/// Who opened the chat, with the text shown and how many swipes there are.
fn opening(view: &Value) -> Vec<(String, String, i64)> {
    view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["author_name"].as_str().unwrap().to_string(),
                m["parts"][0]["content"].as_str().unwrap().to_string(),
                m["swipe_count"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn line(who: &str, text: &str, swipes: i64) -> (String, String, i64) {
    (who.into(), text.into(), swipes)
}

async fn chat_setting(g: &Gen, chat: i64, key: &str) -> Value {
    let (_, _, j) = send(
        &g.h.app,
        get(&format!("/api/settings?scope=chat:{chat}"), None),
    )
    .await;
    j["entries"][key].clone()
}

#[tokio::test]
async fn a_group_opens_as_its_greeting_setting_says() {
    let g = setup(&["Sure."], 1).await;
    let ann = v3_character(&g, "Ann").await;
    let bo = v3_character(&g, "Bo").await;

    let chat = group(&g, "op-open-0001", &[ann, bo], Value::Null).await;
    let view = chat_view(&g, chat).await;
    assert_eq!(
        opening(&view),
        [line("Ann", "Ann waves.", 3), line("Bo", "Bo waves.", 3)]
    );
    // The group-only greeting is the last swipe.
    let id = view["messages"][0]["id"].as_i64().unwrap();
    let (_, _, swipes) = send(&g.h.app, get(&format!("/api/messages/{id}/swipes"), None)).await;
    assert!(
        swipes.to_string().contains("Ann greets everyone."),
        "{swipes}"
    );
    // Everyone was there for every greeting, also those before their own.
    let ids: Vec<i64> = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_i64().unwrap())
        .collect();
    let seen =
        g.h.store
            .read(move |c| rt_store::presence::seen_by(c, bo, &ids))
            .await
            .unwrap();
    assert_eq!(seen.len(), 2);

    let chat = group(
        &g,
        "op-open-0002",
        &[ann, bo],
        json!({"mode": "member", "character_id": bo}),
    )
    .await;
    assert_eq!(
        opening(&chat_view(&g, chat).await),
        [line("Bo", "Bo waves.", 3)]
    );

    let written = json!({"mode": "written", "texts": [" The inn is full. ", "", "Rain falls."]});
    let chat = group(&g, "op-open-0003", &[ann, bo], written).await;
    let view = chat_view(&g, chat).await;
    assert_eq!(
        opening(&view),
        [line("Narrator", "The inn is full.", 2)],
        "blank ones are left out"
    );
    assert_eq!(view["messages"][0]["author_kind"], "narrator");
    let saved = chat_setting(&g, chat, "group_greeting").await;
    assert_eq!(saved["rev"], 1);
    assert_eq!(saved["value"]["texts"][1], "Rain falls.");

    for (op, greeting) in [
        ("op-open-0004", json!({"mode": "written", "texts": [" "]})),
        (
            "op-open-0005",
            json!({"mode": "member", "character_id": 999}),
        ),
    ] {
        let (s, j) = post(
            &g,
            "/api/chats/group",
            json!({"op_id": op, "character_ids": [ann, bo], "greeting": greeting}),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    }
}

#[tokio::test]
async fn a_solo_chat_never_offers_group_only_greetings() {
    let g = setup(&["Sure."], 1).await;
    let ann = v3_character(&g, "Ann").await;
    let bo = v3_character(&g, "Bo").await;
    let chat = solo_chat(&g, "op-open-solo1", ann).await;
    let before = chat_view(&g, chat).await;
    assert_eq!(opening(&before), [line("Ann", "Ann waves.", 2)]);

    // Made a group, it gets no greeting and its messages stay as they are.
    let (s, j) = post(
        &g,
        &format!("/api/chats/{chat}/members"),
        json!({"op_id": "op-open-solo2", "base_rev": before["rev"], "character_id": bo}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let after = chat_view(&g, chat).await;
    assert_eq!(after["messages"], before["messages"]);

    // Its history is not an opening to replace.
    let (s, j) = post(
        &g,
        &format!("/api/chats/{chat}/greeting"),
        json!({"op_id": "op-open-solo3", "base_rev": after["rev"], "greeting": {"mode": "every"}}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert_eq!(chat_view(&g, chat).await, after);
}

#[tokio::test]
async fn the_opening_can_change_until_someone_writes() {
    let g = setup(&["Sure."], 1).await;
    let ann = v3_character(&g, "Ann").await;
    let bo = v3_character(&g, "Bo").await;
    let chat = group(&g, "op-swap-0001", &[ann, bo], Value::Null).await;
    let rev = chat_view(&g, chat).await["rev"].clone();
    let path = format!("/api/chats/{chat}/greeting");

    let body = json!({"op_id": "op-swap-0002", "base_rev": rev,
        "greeting": {"mode": "member", "character_id": bo}});
    let (s, first) = post(&g, &path, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let view = chat_view(&g, chat).await;
    assert_eq!(opening(&view), [line("Bo", "Bo waves.", 3)]);
    assert_eq!(view["rev"], first["rev"]);
    let saved = chat_setting(&g, chat, "group_greeting").await;
    assert_eq!(saved["value"]["mode"], "member");
    assert_eq!(saved["rev"], 2);

    // A retry answers the same and changes nothing.
    let (s, again) = post(&g, &path, body).await;
    assert_eq!((s, &again), (StatusCode::OK, &first));
    assert_eq!(chat_view(&g, chat).await, view);

    // A device that has not seen the change gets a conflict.
    let (s, j) = post(
        &g,
        &path,
        json!({"op_id": "op-swap-0003", "base_rev": rev, "greeting": {"mode": "every"}}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(chat_view(&g, chat).await, view);

    let (s, j) = post(
        &g,
        &format!("/api/chats/{chat}/messages"),
        json!({"op_id": "op-swap-0004", "text": "Hello all."}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let started = chat_view(&g, chat).await;
    let (s, j) = post(
        &g,
        &path,
        json!({"op_id": "op-swap-0005", "base_rev": started["rev"], "greeting": {"mode": "every"}}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert_eq!(chat_view(&g, chat).await, started);
}

#[tokio::test]
async fn the_group_scenario_replaces_the_cards() {
    let g = setup(&["Sure."], 1).await;
    let ann = v3_character(&g, "Ann").await;
    let bo = v3_character(&g, "Bo").await;
    let chat = group(&g, "op-scen-0001", &[ann, bo], Value::Null).await;
    let prompt = async |who: i64| -> String {
        let (s, j) = post(
            &g,
            &format!("/api/chats/{chat}/prompt"),
            json!({"kind": "new", "target": who}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j["prompt"].as_str().unwrap().to_string()
    };
    let set = async |op: &str, value: Value, base: i64| -> StatusCode {
        post(
            &g,
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": format!("chat:{chat}"),
                "key": "group_scenario", "value": value, "base_rev": base}]}),
        )
        .await
        .0
    };

    assert!(prompt(ann).await.contains("Ann's own scenario."));
    assert!(prompt(bo).await.contains("Bo's own scenario."));

    let text = json!("Everyone is stuck in one lift.");
    assert_eq!(set("op-scen-0002", text, 0).await, StatusCode::OK);
    for who in [ann, bo] {
        let p = prompt(who).await;
        assert!(p.contains("Everyone is stuck in one lift."), "{p}");
        assert!(!p.contains("own scenario."), "{p}");
    }

    // Blank counts as empty, and a stale change is refused.
    assert_eq!(set("op-scen-0003", json!("  "), 1).await, StatusCode::OK);
    assert!(prompt(ann).await.contains("Ann's own scenario."));
    assert_eq!(
        set("op-scen-0004", json!("Old."), 1).await,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_member_new_in_the_chat_is_told_who_is_there() {
    let g = setup(&["Sure."], 1).await;
    let ann = v3_character(&g, "Ann").await;
    let bo = v3_character(&g, "Bo").await;
    let told = async |chat: i64, body: Value| -> bool {
        let (s, j) = post(&g, &format!("/api/chats/{chat}/prompt"), body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let text = j["prompt"].as_str().unwrap();
        assert!(text.contains("own scenario."), "{text}");
        text.contains(" has come to where ")
    };
    let new = |who: i64| json!({"kind": "new", "target": who});

    // Bo joins Ann's chat.
    let chat = solo_chat(&g, "op-scene-0001", ann).await;
    assert!(!told(chat, new(ann)).await, "a solo chat");
    let rev = chat_view(&g, chat).await["rev"].clone();
    let body = json!({"op_id": "op-scene-0002", "base_rev": rev, "character_id": bo});
    let (s, j) = post(&g, &format!("/api/chats/{chat}/members"), body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let body = json!({"op_id": "op-scene-0003", "text": "Hello."});
    let (s, j) = post(&g, &format!("/api/chats/{chat}/messages"), body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(told(chat, new(bo)).await);
    assert!(!told(chat, new(ann)).await, "it is her scene");

    // Another version of his first reply is told so too, a second reply is
    // not, also when the first is hidden.
    let body = json!({"op_id": "op-scene-0004", "kind": "new", "target": bo});
    let (s, j) = post(&g, &format!("/api/chats/{chat}/generate"), body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let reply = g.finished(j["id"].as_i64().unwrap()).await["message_id"].clone();
    assert!(told(chat, json!({"kind": "swipe", "target": reply})).await);
    assert!(!told(chat, new(bo)).await);
    memory_drafts::hide(&g, "op-scene-0005", reply.as_i64().unwrap(), true).await;
    assert!(!told(chat, new(bo)).await);

    // Everyone who greeted is in the scene already.
    let chat = group(&g, "op-scene-0006", &[ann, bo], Value::Null).await;
    for who in [ann, bo] {
        assert!(!told(chat, new(who)).await);
    }
    let one = json!({"mode": "member", "character_id": bo});
    let chat = group(&g, "op-scene-0007", &[ann, bo], one).await;
    assert!(told(chat, new(ann)).await);
    assert!(!told(chat, new(bo)).await);

    // A reply that failed before its first word is not a first reply.
    g.fake.send_previous(usize::MAX);
    let body = json!({"op_id": "op-scene-0008", "kind": "new", "target": ann});
    let (s, j) = post(&g, &format!("/api/chats/{chat}/generate"), body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(done["output"], "");
    assert!(told(chat, new(ann)).await);

    // After a written greeting whoever answers first is told so too.
    let written = json!({"mode": "written", "texts": ["The inn is full."]});
    let chat = group(&g, "op-scene-0009", &[ann, bo], written).await;
    for who in [ann, bo] {
        assert!(told(chat, new(who)).await);
    }
}
