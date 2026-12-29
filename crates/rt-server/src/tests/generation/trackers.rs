// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trackers (MEM-09): updates behind replies, by hand and after a failure,
//! edits, the prompt, services that want a person, restarts and files.

use rt_gen::fake_services::{FakeService, Speaks};
use rt_store::generations::{self as gens, BACKGROUND_PRIORITY};

use super::*;

const HURT: &str = r#"{"Stats": {"Health": 60, "Conditions": ["bruised"]}}"#;

async fn script(replies: &[&[&str]], delay_ms: u64) -> Gen {
    let fake = FakeKobold::start_script(replies, Duration::from_millis(delay_ms)).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

impl<F> Gen<F> {
    async fn send_to(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, _, j) = send(&self.h.app, post_local(path, body)).await;
        (s, j)
    }

    /// Makes a tracker and turns it on.
    async fn track(&self, op: &str) -> i64 {
        let fields = json!([
            {"name": "Health", "kind": "number", "min": 0, "max": 100},
            {"name": "Conditions", "kind": "list"},
        ]);
        let body = json!({"op_id": format!("{op}-make"), "name": "Stats", "fields": fields});
        let (s, t) = self.send_to("/api/trackers", body).await;
        assert_eq!(s, StatusCode::OK, "{t}");
        let id = t["id"].as_i64().unwrap();
        let (s, j) = self
            .send_to(
                &format!("/api/chats/{}/trackers/{id}/turn", self.chat),
                json!({"op_id": format!("{op}-turn"), "on": true, "base_rev": 0}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["on"], true);
        id
    }

    async fn trackers(&self) -> Value {
        let path = format!("/api/chats/{}/trackers", self.chat);
        let (s, _, j) = send(&self.h.app, get(&path, None)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }

    /// Waits until the trackers of the chat satisfy `done`.
    async fn tracked(&self, done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..1000 {
            let j = self.trackers().await;
            if done(&j) {
                return j;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never reached: {}", self.trackers().await);
    }

    async fn run_trackers(&self, op: &str) -> (StatusCode, Value) {
        let path = format!("/api/chats/{}/trackers/update", self.chat);
        self.send_to(&path, json!({"op_id": op})).await
    }

    async fn tracker_setting(&self, op: &str, key: &str, value: Value) {
        let (s, j) = self
            .send_to(
                "/api/settings",
                json!({"op_id": op, "changes": [{"scope": format!("chat:{}", self.chat), "key": key, "value": value, "base_rev": 0}]}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }

    async fn reply_and_wait(&self, op: &str, kind: &str) -> Value {
        let (s, j) = self.generate(op, json!({"kind": kind})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        self.finished(j["id"].as_i64().unwrap()).await
    }

    async fn new_prompt(&self) -> Value {
        let path = format!("/api/chats/{}/prompt", self.chat);
        let (s, j) = self.send_to(&path, json!({"kind": "new"})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }
}

/// The state of the first tracker, by field id: 1 is Health.
fn state(j: &Value) -> &Value {
    &j["trackers"][0]["state"]
}

#[tokio::test]
async fn an_update_follows_a_reply_and_reaches_the_next_prompt() {
    let g = script(&[&["Ouch."], &[HURT]], 1).await;
    let before = g.trackers().await;
    assert_eq!(before["trackers"], json!([]));
    assert_eq!(before["every"], 1);
    let id = g.track("op-tr-a").await;
    g.say("op-tr-a-say", "I trip you.").await;
    let reply = g.reply_and_wait("op-tr-a-gen", "new").await;
    let j = g.tracked(|j| !state(j).is_null()).await;
    assert_eq!(state(&j)["values"], json!({"1": 60, "2": ["bruised"]}));
    assert_eq!(state(&j)["message_id"], reply["message_id"]);
    assert_eq!(state(&j)["edited"], false);
    assert!(j["update"].is_null(), "{j}");

    // The model read the messages and the fields.
    let sent = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(
        sent.contains("I trip you.") && sent.contains("Ouch."),
        "{sent}"
    );
    assert!(sent.contains("Health"), "{sent}");

    let (me, chat) = (g.me, g.chat);
    let job =
        g.h.store
            .read(move |c| {
                let id = c.query_row(
                    "SELECT max(id) FROM generations WHERE chat_id = ?1 AND owner = 'core:tracker'",
                    [chat],
                    |r| r.get(0),
                )?;
                gens::get(c, me, id)
            })
            .await
            .unwrap();
    assert_eq!(job.priority, BACKGROUND_PRIORITY);

    // The next reply gets the state, before the last message, and the
    // inspector names it.
    g.say("op-tr-a-sa2", "Are you all right?").await;
    let p = g.new_prompt().await;
    let text = p["prompt"].as_str().unwrap();
    let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("no {s} in {text}"));
    assert!(at("Ouch.") < at("Health: 60"));
    assert!(at("Health: 60") < at("Are you all right?"));
    assert!(p.to_string().contains("tracker: Stats"), "{p}");

    g.tracker_setting("op-tr-a-set", "tracker_in_prompt", json!(false))
        .await;
    assert!(!g.new_prompt().await.to_string().contains("Health: 60"));

    // Off, it shows no state but keeps it.
    let path = format!("/api/chats/{chat}/trackers/{id}/turn");
    let off = json!({"op_id": "op-tr-a-off1", "on": false, "base_rev": 1});
    let (s, j) = g.send_to(&path, off.clone()).await;
    assert_eq!((s, &j["state"]), (StatusCode::OK, &Value::Null), "{j}");
    // A retry is not a second change; an old revision is refused.
    assert_eq!(g.send_to(&path, off).await, (StatusCode::OK, j));
    let stale = json!({"op_id": "op-tr-a-off2", "on": true, "base_rev": 1});
    assert_eq!(g.send_to(&path, stale).await.0, StatusCode::CONFLICT);
    let on = json!({"op_id": "op-tr-a-on01", "on": true, "base_rev": 2});
    assert_eq!(g.send_to(&path, on).await.1["state"]["values"]["1"], 60);
}

#[tokio::test]
async fn a_bad_answer_keeps_the_last_state_and_can_be_tried_again() {
    let replies: &[&[&str]] = &[
        &["Ouch."],
        &[HURT],
        &["Hm."],
        &["I would rather not."],
        &[HURT],
    ];
    let g = script(replies, 1).await;
    g.track("op-tr-b").await;
    g.reply_and_wait("op-tr-b-ge1", "new").await;
    let first = state(&g.tracked(|j| !state(j).is_null()).await).clone();
    g.reply_and_wait("op-tr-b-ge2", "new").await;
    let j = g
        .tracked(|j| j["update"]["generation"]["status"] == "error")
        .await;
    assert_eq!(state(&j), &first, "the last good state stays");
    let error = j["update"]["generation"]["error"].as_str().unwrap();
    assert!(error.contains("Stats"), "{error}");
    assert_eq!(j["update"]["auto"], true);
    assert_eq!(j["update"]["then"], json!([]));

    let (s, again) = g.run_trackers("op-tr-b-run1").await;
    assert_eq!(s, StatusCode::OK, "{again}");
    // A retried request is the same job.
    assert_eq!(g.run_trackers("op-tr-b-run1").await.1["id"], again["id"]);
    let j = g.tracked(|j| j["update"].is_null()).await;
    assert_ne!(state(&j)["message_id"], first["message_id"]);
    assert_eq!(g.fake.requests().len(), 5);
    let (s, j) = g.run_trackers("op-tr-b-run2").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("up to date"), "{j}");
}

#[tokio::test]
async fn a_failure_can_be_put_away() {
    let g = script(&[&["Hm."], &["No."]], 1).await;
    g.track("op-tr-p").await;
    g.reply_and_wait("op-tr-p-gen", "new").await;
    let j = g
        .tracked(|j| j["update"]["generation"]["status"] == "error")
        .await;
    let path = format!("/api/generations/{}/used", j["update"]["generation"]["id"]);
    let (s, j) = g.send_to(&path, json!({"op_id": "op-tr-p-used"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(g.trackers().await["update"].is_null());
}

#[tokio::test]
async fn an_edit_during_an_update_wins_and_an_old_one_is_refused() {
    let slow: Vec<String> = HURT.split_inclusive(' ').map(str::to_string).collect();
    let slow: Vec<&str> = slow.iter().map(String::as_str).collect();
    let g = script(&[&slow], 60).await;
    let id = g.track("op-tr-e").await;
    let path = format!("/api/chats/{}/trackers/{id}/state", g.chat);
    let edit =
        |op: &str, seen: Value, values: Value| json!({"op_id": op, "seen": seen, "values": values});

    let body = edit("op-tr-e-0001", Value::Null, json!({"1": 90, "2": ["dry"]}));
    let (s, first) = g.send_to(&path, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first["edited"], true);
    assert_eq!(
        g.send_to(&path, body).await.1,
        first,
        "a retry changes nothing"
    );
    // It does not fit.
    let seen = json!({"id": first["id"], "rev": first["rev"]});
    let (s, j) = g
        .send_to(&path, edit("op-tr-e-0002", seen.clone(), json!({"1": 900})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    // The model works from what the person wrote, and while it does, the
    // person changes one value more.
    g.say("op-tr-e-say", "I trip you.").await;
    let (s, job) = g.run_trackers("op-tr-e-run").await;
    assert_eq!(s, StatusCode::OK, "{job}");
    let (s, second) = g
        .send_to(&path, edit("op-tr-e-0003", seen.clone(), json!({"1": 75})))
        .await;
    assert_eq!(s, StatusCode::OK, "{second}");
    assert_eq!(
        g.finished(job["id"].as_i64().unwrap()).await["status"],
        "done"
    );
    let sent = g.fake.requests()[0]["prompt"].as_str().unwrap().to_string();
    assert!(sent.contains("90") && sent.contains("dry"), "{sent}");
    let now = g.trackers().await;
    assert_eq!(state(&now)["values"], json!({"1": 75, "2": ["bruised"]}));

    let (s, j) = g
        .send_to(&path, edit("op-tr-e-0004", seen, json!({"1": 10})))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(&j["current"], state(&now));
}

#[tokio::test]
async fn each_alternate_reply_has_its_own_state() {
    let other = r#"{"Stats": {"Health": 20}}"#;
    let g = script(&[&["Ouch."], &[HURT], &["Argh."], &[other]], 1).await;
    g.track("op-tr-s").await;
    let reply = g.reply_and_wait("op-tr-s-ge1", "new").await;
    let message = reply["message_id"].as_i64().unwrap();
    g.tracked(|j| state(j)["values"]["1"] == 60).await;
    g.reply_and_wait("op-tr-s-ge2", "swipe").await;
    // The update of the new reply does not see the state of the other.
    let j = g.tracked(|j| state(j)["values"]["1"] == 20).await;
    assert_eq!(state(&j)["swipe_index"], 1);
    assert!(state(&j)["values"]["2"].is_null(), "{j}");
    let sent = g.fake.requests()[3]["prompt"].as_str().unwrap().to_string();
    assert!(!sent.contains("bruised"), "{sent}");

    let rev = g.message(message).await["rev"].clone();
    let (s, j) = g
        .send_to(
            &format!("/api/messages/{message}/swipe"),
            json!({"op_id": "op-tr-s-back", "base_rev": rev, "index": 0}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(state(&g.trackers().await)["values"]["1"], 60);
}

#[tokio::test]
async fn updates_wait_for_every_n_messages_or_a_person() {
    let g = script(&[&["Aye."], &["Aye."], &[HURT]], 1).await;
    g.track("op-tr-n").await;
    g.tracker_setting("op-tr-n-set", "tracker_every", json!(0))
        .await;
    g.reply_and_wait("op-tr-n-ge1", "new").await;
    let (me, chat) = (g.me, g.chat);
    let auto = async || {
        g.h.store
            .write(Durability::Normal, move |tx| {
                rt_engine::trackers::auto_one(tx, me, chat)
            })
            .await
            .unwrap()
    };
    assert!(auto().await.is_none());
    let (s, j) = g
        .send_to(
            "/api/settings",
            json!({"op_id": "op-tr-n-se2", "changes": [{"scope": format!("chat:{chat}"), "key": "tracker_every", "value": 3, "base_rev": 1}]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // The greeting and one reply: one short.
    assert!(auto().await.is_none());
    assert!(state(&g.trackers().await).is_null());
    g.reply_and_wait("op-tr-n-ge2", "new").await;
    g.tracked(|j| !state(j).is_null()).await;
}

#[tokio::test]
async fn a_service_that_wants_a_person_is_asked_only_by_hand() {
    use rt_gen::fake_services::GOOD_KEY;
    let nai = FakeService::start(Speaks::Novelai).await;
    let extra = json!({"kind": "novelai", "api_key": GOOD_KEY});
    let g = setup_at((), &nai.url(), extra).await;
    g.track("op-tr-w").await;
    g.reply_and_wait("op-tr-w-gen", "new").await;
    let (me, chat) = (g.me, g.chat);
    let queued =
        g.h.store
            .write(Durability::Normal, move |tx| {
                rt_engine::trackers::auto_one(tx, me, chat)
            })
            .await
            .unwrap();
    assert!(queued.is_none());
    let j = g.trackers().await;
    assert_eq!(j["needs_a_person"], true);
    assert!(j["update"].is_null(), "{j}");
    let (s, j) = g.run_trackers("op-tr-w-run").await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.finished(j["id"].as_i64().unwrap()).await;
}

#[tokio::test]
async fn an_update_interrupted_by_a_restart_runs_again() {
    let g = script(&[&[HURT]], 400).await;
    g.track("op-tr-r").await;
    let (s, job) = g.run_trackers("op-tr-r-run").await;
    assert_eq!(s, StatusCode::OK, "{job}");
    let id = job["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;
    g.h.store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let j = g.trackers().await;
    assert_eq!(j["update"]["generation"]["status"], "queued", "{j}");
    assert!(state(&j).is_null());
    // The run that was cut off is over for the engine here too.
    tokio::time::sleep(Duration::from_millis(600)).await;
    g.h.state.engine.wake();
    let j = g.tracked(|j| !state(j).is_null()).await;
    assert_eq!(state(&j)["values"]["1"], 60);
}

#[tokio::test]
async fn a_member_who_was_not_there_does_not_get_the_state() {
    let g = script(&[&[HURT]], 1).await;
    let chat = g.chat;
    g.track("op-tr-k").await;
    let (_, job) = g.run_trackers("op-tr-k-run").await;
    g.finished(job["id"].as_i64().unwrap()).await;
    let sera = chat_view(&g, chat).await["members"][0]["character_id"].clone();
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    for (path, op, body) in [
        ("", "op-tr-k-mem1", json!({"character_id": ann})),
        (
            "/update",
            "op-tr-k-mem2",
            json!({"character_id": ann, "history": "present"}),
        ),
    ] {
        let mut body = body;
        body["op_id"] = json!(op);
        body["base_rev"] = chat_view(&g, chat).await["rev"].clone();
        let (s, j) = g
            .send_to(&format!("/api/chats/{chat}/members{path}"), body)
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    g.say("op-tr-k-say", "Welcome aboard.").await;
    let check = async || {
        for (who, knows) in [(&sera, true), (&json!(ann), false)] {
            let body = json!({"kind": "new", "target": who});
            let (s, p) = g.send_to(&format!("/api/chats/{chat}/prompt"), body).await;
            assert_eq!(s, StatusCode::OK, "{p}");
            assert_eq!(p.to_string().contains("Health: 60"), knows, "{p}");
        }
    };
    check().await;
    // Nor once the messages it tells of are hidden (#851).
    for m in chat_view(&g, chat).await["messages"].as_array().unwrap() {
        if m["parts"][0]["content"] == "Welcome aboard." {
            continue;
        }
        let id = m["id"].as_i64().unwrap();
        let body = json!({"op_id": format!("op-tr-k-hide{id}"), "base_rev": m["rev"],
                          "hidden": true});
        let (s, j) = g.send_to(&format!("/api/messages/{id}/edit"), body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    check().await;
}

/// The state is of a message Ann was there for, but it also tells of earlier
/// ones that she missed and that are deleted by now (#1029).
#[tokio::test]
async fn a_state_of_deleted_messages_still_stays_from_who_missed_them() {
    let g = script(&[&[HURT]], 1).await;
    let chat = g.chat;
    let view = chat_view(&g, chat).await;
    let sera = view["members"][0]["character_id"].clone();
    let missed = view["messages"].as_array().unwrap().iter();
    let missed: Vec<Value> = missed
        .map(|m| json!({"id": m["id"], "base_rev": m["rev"]}))
        .collect();
    let ann = json!(named_character(&g.h.store, g.me, "Ann", "A sailor.").await);
    for (path, op, history) in [
        ("", "op-tr-d-mem1", None),
        ("/update", "op-tr-d-mem2", Some("present")),
    ] {
        let mut body = json!({"character_id": ann, "op_id": op});
        if let Some(history) = history {
            body["history"] = json!(history);
        }
        body["base_rev"] = chat_view(&g, chat).await["rev"].clone();
        let (s, j) = g
            .send_to(&format!("/api/chats/{chat}/members{path}"), body)
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    g.say("op-tr-d-say", "Welcome aboard.").await;
    g.track("op-tr-d").await;
    let (_, job) = g.run_trackers("op-tr-d-run").await;
    g.finished(job["id"].as_i64().unwrap()).await;
    let check = async || {
        for (who, knows) in [(&sera, true), (&ann, false)] {
            let body = json!({"kind": "new", "target": who});
            let (s, p) = g.send_to(&format!("/api/chats/{chat}/prompt"), body).await;
            assert_eq!(s, StatusCode::OK, "{p}");
            assert_eq!(p.to_string().contains("Health: 60"), knows, "{p}");
        }
    };
    check().await;
    let body = json!({"op_id": "op-tr-d-del", "items": missed});
    let (s, j) = g
        .send_to(&format!("/api/chats/{chat}/messages/delete"), body)
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    check().await;
}

#[tokio::test]
async fn trackers_are_made_from_templates_changed_and_deleted() {
    let g = setup(&["x"], 1).await;
    let (_, _, all) = send(&g.h.app, get("/api/trackers/templates", None)).await;
    let keys: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["scene", "outfit", "stats", "inventory", "quests"]);
    for (i, t) in all.as_array().unwrap().iter().enumerate() {
        let body =
            json!({"op_id": format!("op-tr-t-mk{i}"), "name": t["name"], "fields": t["fields"]});
        let (s, j) = g.send_to("/api/trackers", body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    let (_, _, mine) = send(&g.h.app, get("/api/trackers", None)).await;
    assert_eq!(mine.as_array().unwrap().len(), 5);
    let id = mine[0]["id"].as_i64().unwrap();
    let path = format!("/api/trackers/{id}/update");
    let body = json!({"op_id": "op-tr-t-up1", "base_rev": 1, "name": "Where"});
    let (s, j) = g.send_to(&path, body).await;
    assert_eq!((s, &j["name"]), (StatusCode::OK, &json!("Where")), "{j}");
    let body = json!({"op_id": "op-tr-t-up2", "base_rev": 1, "name": "Old"});
    let (s, j) = g.send_to(&path, body).await;
    assert_eq!(
        (s, &j["current"]["name"]),
        (StatusCode::CONFLICT, &json!("Where")),
        "{j}"
    );
    let body = json!({"op_id": "op-tr-t-del", "kind": "tracker", "id": id, "base_rev": 2});
    let (s, j) = g.send_to("/api/trash/delete", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, mine) = send(&g.h.app, get("/api/trackers", None)).await;
    assert_eq!(mine.as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn an_exported_file_brings_its_states_along() {
    let g = script(&[&["Ouch."], &[HURT]], 1).await;
    g.track("op-tr-x").await;
    g.reply_and_wait("op-tr-x-gen", "new").await;
    g.tracked(|j| !state(j).is_null()).await;
    let (me, chat) = (g.me, g.chat);
    let file =
        g.h.store
            .read(move |c| crate::export::gather(c, me, chat))
            .await
            .unwrap();
    assert_eq!(file.trackers.len(), 1);
    assert!(file.messages[0].trackers.is_empty());
    let line = rt_interop::st::export::to_st_jsonl(&file);
    let last: Value = serde_json::from_str(line.lines().last().unwrap()).unwrap();
    assert_eq!(
        last["extra"]["rustytavern_trackers"],
        json!({"Stats": {"Health": 60, "Conditions": ["bruised"]}})
    );
    assert_eq!(
        rt_interop::st::export::to_native(&file)["messages"][1]["trackers"][0]["Stats"]["Health"],
        60
    );
}

/// Imports the chat's exported file as another chat. Gives the messages the
/// next update there reads, newest first, and the state it has before.
async fn unread_after_import(g: &Gen) -> (Vec<String>, rt_core::tracker::Values) {
    use rt_store::{Durability, trackers};
    let (me, chat) = (g.me, g.chat);
    let store = &g.h.store;
    let file = store
        .read(move |c| crate::export::gather(c, me, chat))
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("chats/Mira")).unwrap();
    std::fs::create_dir_all(dir.path().join("characters")).unwrap();
    let card = crate::tests::sources::card_png("Mira");
    std::fs::write(dir.path().join("characters/Mira.png"), card).unwrap();
    std::fs::write(
        dir.path().join("chats/Mira/again.jsonl"),
        rt_interop::st::export::to_st_jsonl(&file),
    )
    .unwrap();
    let folder = rt_interop::st::StFolder::locate(dir.path()).unwrap();
    rt_interop::st::import_all(store, me, &folder)
        .await
        .unwrap();

    store
        .write(Durability::Full, move |c| {
            let chat: i64 = c.query_row("SELECT MAX(id) FROM chats", [], |r| r.get(0))?;
            let id = trackers::of_chat(c, me, chat)?[0].tracker.id;
            let on = trackers::turn(c, me, chat, id, true, 0)?.state.unwrap();
            let plan = trackers::plan(c, me, chat, None, false, None)?.expect("something to read");
            let mut texts = Vec::new();
            for m in plan.messages {
                let text: String = c.query_row(
                    "SELECT content FROM message_parts WHERE message_id = ?1 AND kind = 'text'",
                    [m],
                    |r| r.get(0),
                )?;
                texts.push(text);
            }
            Ok((texts, on.values))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_imported_chat_still_has_its_unread_messages() {
    let g = script(&[&["Ouch."], &[HURT]], 1).await;
    let id = g.track("op-tr-y").await;
    g.reply_and_wait("op-tr-y-gen", "new").await;
    let j = g.tracked(|j| !state(j).is_null()).await;
    g.say("op-tr-y-say", "They go to the tavern.").await;
    let seen = json!({"id": state(&j)["id"], "rev": state(&j)["rev"]});
    let body = json!({"op_id": "op-tr-y-edit", "seen": seen, "values": {"1": 50}});
    let path = format!("/api/chats/{}/trackers/{id}/state", g.chat);
    let (s, j) = g.send_to(&path, body).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (texts, values) = unread_after_import(&g).await;
    assert_eq!(texts, ["They go to the tavern."]);
    assert_eq!(values["1"], 50);
}

#[tokio::test]
async fn an_imported_chat_reads_a_message_edited_after_its_update() {
    let g = script(&[&["Ouch."], &[HURT]], 1).await;
    g.track("op-tr-z").await;
    g.reply_and_wait("op-tr-z-gen", "new").await;
    let j = g.tracked(|j| !state(j).is_null()).await;
    let id = state(&j)["message_id"].as_i64().unwrap();
    let (_, _, m) = send(&g.h.app, get(&format!("/api/messages/{id}"), None)).await;
    let body = json!({"op_id": "op-tr-z-edit", "base_rev": m["rev"], "text": "A miss."});
    let (s, j) = g.send_to(&format!("/api/messages/{id}/edit"), body).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (texts, values) = unread_after_import(&g).await;
    assert_eq!(texts[0], "A miss.");
    assert_eq!(values["1"], 60, "the state stays until the update");
}

#[tokio::test]
async fn one_request_updates_trackers_that_are_at_different_messages() {
    let more = r#"{"Mood": {"Mood": "calm"}}"#;
    let g = script(&[&["Ouch."], &[HURT], &["No."], &[more]], 1).await;
    g.track("op-tr-m").await;
    g.reply_and_wait("op-tr-m-gen", "new").await;
    g.tracked(|j| !state(j).is_null()).await;
    let body = json!({"op_id": "op-tr-m-mood", "name": "Mood",
        "fields": [{"name": "Mood", "kind": "text"}]});
    let mood = g.send_to("/api/trackers", body).await.1["id"].clone();
    let path = format!("/api/chats/{}/trackers/{mood}/turn", g.chat);
    let on = json!({"op_id": "op-tr-m-on", "on": true, "base_rev": 0});
    assert_eq!(g.send_to(&path, on).await.0, StatusCode::OK);
    g.say("op-tr-m-say", "Rest a while.").await;
    assert_eq!(g.run_trackers("op-tr-m-run").await.0, StatusCode::OK);
    let j = g
        .tracked(|j| j["trackers"][1]["state"]["values"]["1"] == "calm")
        .await;
    assert_eq!(state(&j)["values"]["1"], 60);
    // The first one failed, which held up nobody and still shows.
    let failed = &j["update"];
    assert_eq!(failed["generation"]["status"], "error");
    assert_ne!(failed["trackers"], json!([mood]));
    assert_eq!(failed["then"], json!([mood]));
    let sent = g.fake.requests();
    let sent = |i: usize| sent[i]["prompt"].as_str().unwrap().to_string();
    assert!(sent(2).contains("Rest a while.") && !sent(2).contains("Ouch."));
    assert!(sent(3).contains("Rest a while.") && sent(3).contains("Ouch."));
    assert!(!sent(3).contains("Health"));
}
