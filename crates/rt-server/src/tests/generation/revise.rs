// SPDX-License-Identifier: AGPL-3.0-or-later

//! Revising a reply (AST-07): it starts from the shown swipe with its
//! manual edits, becomes a new swipe, and never replaces the original.

use super::*;

const EDITED: &str = "She opens the gate, slowly.";

fn prompt(g: &Gen, i: usize) -> String {
    g.fake.requests()[i]["prompt"].as_str().unwrap().to_string()
}

async fn edit(g: &Gen, op: &str, m: i64, text: &str) {
    let rev = g.message(m).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{m}/edit"),
            json!({"op_id": op, "base_rev": rev, "text": text}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// The chat's greeting, edited by hand. Returns its id and revision.
async fn edited(g: &Gen) -> (i64, i64) {
    let m = g.chat_messages().await[0]["id"].as_i64().unwrap();
    edit(g, "op-rev-edit-1", m, EDITED).await;
    (m, g.message(m).await["rev"].as_i64().unwrap())
}

impl Gen {
    async fn chat_messages(&self) -> Vec<Value> {
        let (_, _, j) = send(&self.h.app, get(&format!("/api/chats/{}", self.chat), None)).await;
        j["messages"].as_array().unwrap().clone()
    }

    async fn swipe_text(&self, m: i64, i: i64) -> String {
        let (s, _, j) = send(
            &self.h.app,
            get(&format!("/api/messages/{m}/swipes/{i}"), None),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j[0]["content"].as_str().unwrap().to_string()
    }
}

fn body(rev: i64) -> Value {
    json!({"kind": "swipe", "revise": true, "instruction": "Make her wary.", "base_rev": rev})
}

#[tokio::test]
async fn a_revision_starts_from_the_edited_swipe_and_keeps_it() {
    let g = setup(&["She", " hesitates."], 1).await;
    let (m, rev) = edited(&g).await;
    let (s, j) = g.generate("op-rev-gen-1", body(rev)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["revised_swipe"], 0);
    let p = prompt(&g, 0);
    assert!(p.contains(EDITED) && p.contains("Make her wary."), "{p}");
    assert!(!p.contains("Welcome."), "the text before the edit: {p}");
    assert!(p.ends_with("Seraphina:"), "{p}");

    let view = g.message(m).await;
    assert_eq!(
        (&view["swipe_count"], &view["active_swipe"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(g.swipe_text(m, 0).await, EDITED);
    assert_eq!(g.swipe_text(m, 1).await, "She hesitates.");

    // The inspector shows the draft and what was asked as their own parts.
    let (_, _, sent) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    let sources: Vec<&str> = sent["request"]["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        sources[sources.len() - 3..],
        [
            rt_prompt::REVISE_SOURCE,
            rt_prompt::INSTRUCTION_SOURCE,
            "reply start"
        ]
    );
}

#[tokio::test]
async fn a_stale_revision_is_refused_and_a_retry_makes_one_swipe() {
    let g = setup(&["New"], 1).await;
    let (m, rev) = edited(&g).await;
    edit(&g, "op-rev-edit-2", m, "Edited on the phone.").await;
    let (s, j) = g.generate("op-rev-gen-2", body(rev)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(j["current"]["parts"][0]["content"], "Edited on the phone.");
    assert_eq!(g.message(m).await["swipe_count"], 1);

    let rev = g.message(m).await["rev"].as_i64().unwrap();
    let (_, first) = g.generate("op-rev-gen-3", body(rev)).await;
    g.finished(first["id"].as_i64().unwrap()).await;
    // The first answer was lost; the revision it names is old by now.
    let (s, again) = g.generate("op-rev-gen-3", body(rev)).await;
    assert_eq!(s, StatusCode::OK, "{again}");
    assert_eq!(again["id"], first["id"]);
    assert_eq!(g.message(m).await["swipe_count"], 2);
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn a_revision_says_what_to_change_and_from_where() {
    let g = setup(&["x"], 1).await;
    let (m, rev) = edited(&g).await;
    let mut bad = Vec::new();
    for key in ["instruction", "base_rev"] {
        let mut b = body(rev);
        b.as_object_mut().unwrap().remove(key);
        bad.push(b);
    }
    for kind in ["new", "continue", "impersonate"] {
        let mut b = body(rev);
        b["kind"] = json!(kind);
        bad.push(b);
    }
    for (i, b) in bad.into_iter().enumerate() {
        let (s, j) = g.generate(&format!("op-rev-bad-{i}"), b.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{b}: {j}");
    }
    edit(&g, "op-rev-edit-3", m, " ").await;
    let rev = g.message(m).await["rev"].as_i64().unwrap();
    let (s, j) = g.generate("op-rev-bad-9", body(rev)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j.to_string().contains("no text to revise"), "{j}");
    assert_eq!(g.message(m).await["swipe_count"], 1);
}

#[tokio::test]
async fn the_preview_shows_a_revision_and_writes_nothing() {
    let g = setup(&["x"], 1).await;
    // The model writes the message whole, so nothing is stripped from it
    // and there is room for all of it.
    add_script(
        &g,
        "op-rev-rx-1",
        "regex_script.q",
        json!({"pattern": "slowly", "replacement": "", "on_output": true, "prompt_only": true}),
    )
    .await;
    let (m, _) = edited(&g).await;
    let long = format!("{EDITED} {}", "The hinges creak. ".repeat(120));
    edit(&g, "op-rev-edit-4", m, &long).await;
    let preview = async |b: Value| {
        let (s, _, j) = send(
            &g.h.app,
            post_local(&format!("/api/chats/{}/prompt", g.chat), b),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    };
    let j =
        preview(json!({"kind": "swipe", "revise": true, "instruction": "Make her wary."})).await;
    assert!(j["prompt"].as_str().unwrap().contains(EDITED), "{j}");
    let revised = j["max_tokens"].as_u64().unwrap();
    // Without `revise` it is another take, which never sees the original.
    let j = preview(json!({"kind": "swipe", "instruction": "Make her wary."})).await;
    assert!(!j["prompt"].as_str().unwrap().contains("opens the gate"));
    assert!(revised > j["max_tokens"].as_u64().unwrap(), "{revised}");
    assert_eq!(g.message(m).await["swipe_count"], 1);
    assert!(g.fake.requests().is_empty());
}

#[tokio::test]
async fn stopping_an_empty_revision_shows_the_original_again() {
    let g = setup(&["late"], 2000).await;
    let (m, rev) = edited(&g).await;
    let (_, j) = g.generate("op-rev-gen-4", body(rev)).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": "op-rev-stop-1"}),
        ),
    )
    .await;
    g.finished(id).await;
    let view = g.message(m).await;
    assert_eq!(
        (&view["swipe_count"], &view["active_swipe"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(view["parts"][0]["content"], EDITED);
}

#[tokio::test]
async fn a_waiting_revision_keeps_its_original_over_a_restart() {
    use rt_store::generations::{self as gens, Enqueue, GenKind};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let me = local_user_id(&store).await;
    let character = add_character(&store, me).await;
    let id = store
        .write(Durability::Full, move |tx| {
            let conn = rt_store::connections::create(
                tx,
                me,
                &rt_store::connections::NewConnection {
                    name: "k",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:9/",
                    caps: &json!({}),
                },
            )?;
            let chat = rt_store::conversation::create_chat(tx, me, character, None)?.chat_id;
            let view = rt_store::conversation::chat(tx, me, chat, 1, None)?;
            let g = gens::enqueue(
                tx,
                me,
                &Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::Swipe,
                    target: None,
                    connection_id: conn.id,
                    request: json!({"instruction": "Make her wary."}),
                    priority: 0,
                    revise: Some(view.messages[0].rev),
                    owner: "core:chat".into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?;
            Ok(g.id)
        })
        .await
        .unwrap();
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    let g = store
        .write(Durability::Full, move |tx| {
            gens::recover(tx)?;
            gens::get(tx, me, id)
        })
        .await
        .unwrap();
    assert_eq!(g.status, "queued");
    assert_eq!(g.revised_swipe, Some(0));
    assert_eq!(g.revise().unwrap().text, "Welcome.");
}
