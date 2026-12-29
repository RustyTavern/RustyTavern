// SPDX-License-Identifier: AGPL-3.0-or-later

//! Repairing the grammar of replies (AST-09): the answer is saved as an
//! edit, or the reply stays exactly as it was.

use rt_store::generations as gens;

use super::*;

mod batch;

const BROKEN: &str = "she opens the gate it creak loudly and {{user}} steps in";
const FIXED: &str = "She opens the gate. It creaks loudly, and {{user}} steps in.";

/// The way a model is told to answer.
fn marked(text: &str) -> String {
    format!("<reply>\n{text}\n</reply>")
}

async fn edit(g: &Gen, op: &str, m: i64, text: &str) -> i64 {
    let rev = g.message(m).await["rev"].clone();
    let body = json!({"op_id": op, "base_rev": rev, "text": text});
    let path = format!("/api/messages/{m}/edit");
    let (s, _, j) = send(&g.h.app, post_local(&path, body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["message"]["rev"].as_i64().unwrap()
}

/// The chat's greeting with [`BROKEN`] as its text: its id and revision.
async fn broken(g: &Gen) -> (i64, i64) {
    let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let m = j["messages"][0]["id"].as_i64().unwrap();
    (m, edit(g, "op-gr-broken", m, BROKEN).await)
}

async fn fix(g: &Gen, op: &str, items: &[(i64, i64)], more: Value) -> (StatusCode, Value) {
    let items: Vec<Value> = items
        .iter()
        .map(|(id, rev)| json!({"id": id, "base_rev": rev}))
        .collect();
    let mut body = json!({"op_id": op, "items": items});
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let path = format!("/api/chats/{}/messages/fix-grammar", g.chat);
    let (s, _, j) = send(&g.h.app, post_local(&path, body)).await;
    (s, j)
}

/// Queues a repair of one reply and returns its job.
async fn one(g: &Gen, op: &str, m: i64, rev: i64) -> i64 {
    let (s, j) = fix(g, op, &[(m, rev)], json!({})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        j[0]["repair"],
        json!({"message_id": m, "changed": null, "held": false})
    );
    j[0]["id"].as_i64().unwrap()
}

fn text(m: &Value) -> &str {
    m["parts"][0]["content"].as_str().unwrap()
}

#[tokio::test]
async fn a_repair_is_an_edit_that_keeps_the_old_text() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let (m, rev) = broken(&g).await;
    g.say("op-gr-say-1", "A later message.").await;
    let set = json!({"overrides": {"sampler.temperature": 0.25, "max_tokens": 700}});
    let (s, j) = fix(&g, "op-gr-fix-01", &[(m, rev)], set).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j[0]["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["repair"]["changed"], true);
    assert!(!done["used_at"].is_null(), "nothing waits for the answer");

    let after = g.message(m).await;
    assert_eq!(text(&after), FIXED);
    assert_eq!(after["swipe_count"], 1, "not another take");
    let (_, _, v) = send(&g.h.app, get(&format!("/api/messages/{m}/versions"), None)).await;
    assert_eq!(v["versions"][0]["content"], BROKEN, "{v}");

    // The reply alone, with the tab's settings.
    let sent = &g.fake.requests()[0];
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains(BROKEN), "{prompt}");
    assert!(!prompt.contains("A later message."), "{prompt}");
    assert_eq!(sent["temperature"], 0.25);
    assert_eq!(sent["max_length"], 700);

    // The answer to the request was lost, so it is sent again.
    let (s, again) = fix(&g, "op-gr-fix-01", &[(m, rev)], json!({})).await;
    assert_eq!((s, &again[0]["id"]), (StatusCode::OK, &j[0]["id"]));
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn a_reply_without_mistakes_is_not_touched() {
    let g = setup(&[&marked(BROKEN)], 1).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gr-same-1", m, rev).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["repair"]["changed"], false);
    assert_eq!(g.message(m).await["rev"], rev);
}

#[tokio::test]
async fn an_answer_that_is_not_a_repair_changes_nothing() {
    for answer in [
        // Whole, but nothing says so, or where the reply ends.
        "She opens the gate. It creaks loudly, and {{user}} steps in. I fixed two mistakes!",
        "<reply>She opens the gate. It creaks loudly.</reply>",
        "<reply>She opens the gate. It creaks loudly, and",
        "<reply></reply>",
    ] {
        let g = setup(&[answer], 1).await;
        let (m, rev) = broken(&g).await;
        let id = one(&g, "op-gr-bad-01", m, rev).await;
        let done = g.finished(id).await;
        assert_eq!(done["status"], "error", "{answer}: {done}");
        assert!(done["error"].as_str().unwrap().contains("left as it was"));
        let after = g.message(m).await;
        assert_eq!((text(&after), &after["rev"]), (BROKEN, &json!(rev)));
        assert_eq!(held(&g).await, json!([]), "{answer}");
    }
}

/// Fixes `before` with a model that answers `after`, and returns the reply.
async fn repaired(before: &str, after: &str) -> (Value, String) {
    let g = setup(&[&marked(after)], 1).await;
    let (m, _) = broken(&g).await;
    let rev = edit(&g, "op-gr-text1", m, before).await;
    let id = one(&g, "op-gr-text2", m, rev).await;
    let done = g.finished(id).await;
    (done, text(&g.message(m).await).to_string())
}

#[tokio::test]
async fn a_passage_or_a_meaning_that_was_lost_is_not_saved() {
    let long = "she opens the gate and walk slowly down the long gravel path toward the old house, her lantern swinging, while the wind pulls at her coat and the dogs bark somewhere behind the barn.";
    let end = "Then she draws the knife. \"I know you killed him,\" she says.";
    for (before, after) in [
        (format!("{long}\n\n{end}"), long),
        (format!("{long} {end}"), long),
        (
            "\"I do not love you, and I never will.\"".into(),
            "\"I do love you, and I will.\"",
        ),
    ] {
        let (done, now) = repaired(&before, after).await;
        assert_eq!(done["repair"]["held"], true, "{done}");
        assert_eq!(now, before);
    }
}

#[tokio::test]
async fn very_bad_grammar_can_be_repaired() {
    let before = "she walk too the dor an open it slow she look out side an see him stand their in teh rane he dont say nothin";
    let after = "She walks to the door and opens it slowly. She looks outside and sees him standing there in the rain. He doesn't say anything.";
    let (done, now) = repaired(before, after).await;
    assert_eq!(now, after, "{done}");
}

#[tokio::test]
async fn an_answer_cut_off_at_the_limit_is_not_used() {
    // More tokens than a reply of this length gets.
    let g = setup(&["gate "; 300], 0).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gr-cut-01", m, rev).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(done["error"].as_str().unwrap().contains("reply length"));
    assert_eq!(text(&g.message(m).await), BROKEN);
}

#[tokio::test]
async fn a_reply_that_changed_meanwhile_wins() {
    let g = setup(&["She opens the gate. ", "It creaks loudly."], 300).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gr-race-1", m, rev).await;
    g.wait(id, |j| j["status"] == "running").await;
    edit(&g, "op-gr-race-2", m, "Typed on the phone.").await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(text(&g.message(m).await), "Typed on the phone.");

    // Deleted, then.
    let rev = g.message(m).await["rev"].as_i64().unwrap();
    let id = one(&g, "op-gr-race-3", m, rev).await;
    g.wait(id, |j| j["status"] == "running").await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/messages/delete", g.chat),
            json!({"op_id": "op-gr-race-4", "items": [{"id": m, "base_rev": rev}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(done["error"].as_str().unwrap().contains("deleted"));
}

#[tokio::test]
async fn a_new_alternate_being_written_is_left_alone() {
    let g = setup(&["Another ", "take ", "entirely."], 200).await;
    let (m, rev) = broken(&g).await;
    // The repair waits behind the reply and ends after it.
    let (s, swipe) = g
        .generate("op-gr-swipe-1", json!({"kind": "swipe", "target": m}))
        .await;
    assert_eq!(s, StatusCode::OK, "{swipe}");
    let (s, j) = fix(&g, "op-gr-swipe-2", &[(m, rev)], json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "it is being written: {j}");
    g.finished(swipe["id"].as_i64().unwrap()).await;

    // Asked for first, answered while the next alternate is on its way.
    let rev = g.message(m).await["rev"].as_i64().unwrap();
    let id = one(&g, "op-gr-swipe-3", m, rev).await;
    let (s, swipe) = g
        .generate("op-gr-swipe-4", json!({"kind": "swipe", "target": m}))
        .await;
    assert_eq!(s, StatusCode::OK, "{swipe}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(
        g.finished(swipe["id"].as_i64().unwrap()).await["status"],
        "done"
    );
    let after = g.message(m).await;
    assert_eq!(text(&after), "Another take entirely.");
    assert_eq!(after["swipe_count"], 3);
}

#[tokio::test]
async fn a_request_with_one_bad_reply_queues_nothing() {
    let g = setup(&[&marked(FIXED)], 200).await;
    let (m, rev) = broken(&g).await;
    let told = json!({"op_id": "op-gr-say-2", "text": "night fall", "send_as": "narrator"});
    let path = format!("/api/chats/{}/messages", g.chat);
    let (s, _, told) = send(&g.h.app, post_local(&path, told)).await;
    assert_eq!(s, StatusCode::OK, "{told}");
    let told = &told["message"];
    let told = (told["id"].as_i64().unwrap(), told["rev"].as_i64().unwrap());

    let (s, j) = fix(&g, "op-gr-old-01", &[(m, rev - 1)], json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(text(&j["current"]), BROKEN);
    for (i, items) in [vec![], vec![(m, rev), told], vec![(m, rev), (m, rev)]]
        .into_iter()
        .enumerate()
    {
        let (s, j) = fix(&g, &format!("op-gr-none-{i}"), &items, json!({})).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{items:?}: {j}");
    }
    let (s, _) = fix(&g, "op-gr-gone-1", &[(9999, 1)], json!({})).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, _, all) = send(&g.h.app, get("/api/generations", None)).await;
    assert_eq!(all, json!([]));

    // Twice at the same time is once.
    let id = one(&g, "op-gr-twice1", m, rev).await;
    let (s, j) = fix(&g, "op-gr-twice2", &[(m, rev)], json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    g.finished(id).await;
}

#[tokio::test]
async fn stopping_changes_nothing() {
    let g = setup(&["She opens the gate. ", "It creaks loudly."], 400).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gr-stop-1", m, rev).await;
    g.wait(id, |j| j["output"] != "").await;
    let path = format!("/api/generations/{id}/cancel");
    let (s, _, j) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": "op-gr-stop-2"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");
    assert_eq!(g.message(m).await["rev"], rev);
}

#[tokio::test]
async fn a_restart_starts_the_repair_over_and_saves_it_once() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let (m, rev) = broken(&g).await;
    // The store as a server that died mid-answer leaves it. The engine is
    // not woken, and recovery runs before anything else.
    let (chat, me) = (g.chat, g.me);
    let id =
        g.h.store
            .write(rt_store::Durability::Full, move |tx| {
                let jobs = rt_engine::grammar::queue_repairs(
                    tx,
                    me,
                    chat,
                    &[(m, rev)],
                    &serde_json::Map::new(),
                )?;
                let id = jobs[0].id;
                assert!(gens::start(tx, id, None, None)?);
                gens::flush(tx, id, "She opens")?;
                gens::cut_job(tx, id)?;
                gens::recover(tx)?;
                let g = gens::get(tx, me, id)?;
                assert_eq!((g.status.as_str(), g.output.as_str()), ("queued", ""));
                Ok(id)
            })
            .await
            .unwrap();
    assert_eq!(text(&g.message(m).await), BROKEN);
    g.h.state.engine.wake();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    let after = g.message(m).await;
    assert_eq!((text(&after), &after["version_count"]), (FIXED, &json!(2)));
}

#[tokio::test]
async fn a_chat_in_the_trash_ends_the_job() {
    let g = setup(&["She opens the gate. ", "It creaks loudly."], 300).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gr-trash1", m, rev).await;
    g.wait(id, |j| j["status"] == "running").await;
    let chat = g.chat;
    g.h.store
        .write(rt_store::Durability::Full, move |tx| {
            tx.execute(
                "UPDATE chats SET deleted_at = unixepoch() WHERE id = ?1",
                [chat],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
}

#[tokio::test]
async fn a_service_that_wants_a_person_gets_one_reply_at_a_time() {
    use rt_gen::fake_services::{FakeService, GOOD_KEY, Speaks};
    let nai = FakeService::start(Speaks::Novelai).await;
    let extra = json!({"kind": "novelai", "api_key": GOOD_KEY});
    let g = setup_at((), &nai.url(), extra).await;
    let (_, _, j) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let first = &j["messages"][0];
    let m = first["id"].as_i64().unwrap();
    let (me, chat, rev) = (g.me, g.chat, first["rev"].as_i64().unwrap());
    let ask = |replies: Vec<(i64, i64)>| {
        g.h.store.write(rt_store::Durability::Normal, move |tx| {
            let none = serde_json::Map::new();
            rt_engine::grammar::queue_repairs(tx, me, chat, &replies, &none)
        })
    };
    let why = ask(vec![(m, rev), (m + 1, 1)]).await.unwrap_err();
    assert!(why.to_string().contains("one message at a time"), "{why}");
    let id = ask(vec![(m, rev)]).await.unwrap()[0].id;
    // It was running when the server stopped, so nobody started it this time.
    g.h.store
        .write(rt_store::Durability::Full, move |tx| {
            assert!(gens::start(tx, id, None, None)?);
            gens::recover(tx)
        })
        .await
        .unwrap();
    g.h.state.engine.wake();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(done["error"].as_str().unwrap().contains("by hand"));
    assert!(nai.requests().is_empty(), "nothing was sent");

    // Started by hand, it is sent.
    let id = ask(vec![(m, rev)]).await.unwrap()[0].id;
    g.h.state.engine.wake();
    g.finished(id).await;
    assert_eq!(nai.requests().len(), 1);
}

#[tokio::test]
async fn one_of_several_is_not_sent_to_a_service_that_wants_a_person() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let (m, rev) = broken(&g).await;
    let (_, second) = g.generate("op-gr-many-1", json!({"kind": "new"})).await;
    g.finished(second["id"].as_i64().unwrap()).await;
    let other = second["message_id"].as_i64().unwrap();
    let other = (other, g.message(other).await["rev"].as_i64().unwrap());
    let sent = g.fake.requests().len();
    let (me, chat) = (g.me, g.chat);
    let jobs = g
        .h
        .store
        .write(rt_store::Durability::Full, move |tx| {
            let none = serde_json::Map::new();
            let jobs = rt_engine::grammar::queue_repairs(tx, me, chat, &[(m, rev), other], &none)?;
            // The connection is changed before the engine gets to them.
            tx.execute("UPDATE connections SET kind = 'novelai'", [])?;
            Ok(jobs)
        })
        .await
        .unwrap();
    g.h.state.engine.wake();
    for job in jobs {
        let done = g.finished(job.id).await;
        assert_eq!(done["status"], "error", "{done}");
        assert!(
            done["error"].as_str().unwrap().contains("by hand"),
            "{done}"
        );
    }
    assert_eq!(g.fake.requests().len(), sent, "nothing was sent");
}

const REWRITE: &str = "Thunder rolls over the hills while {{user}} waits for that door.";

async fn held(g: &Gen) -> Value {
    let path = format!("/api/chats/{}/grammar-fixes", g.chat);
    let (s, _, j) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

async fn accept(g: &Gen, op: &str, id: i64, rev: i64) -> (StatusCode, Value) {
    let path = format!("/api/grammar-fixes/{id}/accept");
    let (s, _, j) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": op, "base_rev": rev})),
    )
    .await;
    (s, j)
}

async fn reject(g: &Gen, op: &str, id: i64) -> Value {
    let path = format!("/api/generations/{id}/used");
    let (s, _, j) = send(&g.h.app, post_local(&path, json!({"op_id": op}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

/// A reply with a fix of it that waits: the message, its revision, the job.
async fn waiting(g: &Gen) -> (i64, i64, i64) {
    let (m, rev) = broken(g).await;
    let id = one(g, "op-gr-held-1", m, rev).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(
        done["repair"],
        json!({"message_id": m, "changed": null, "held": true})
    );
    assert!(done["used_at"].is_null(), "{done}");
    (m, rev, id)
}

#[tokio::test]
async fn a_fix_that_changes_too_much_waits_and_can_be_accepted() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, id) = waiting(&g).await;
    let before = g.message(m).await;
    assert_eq!((text(&before), &before["rev"]), (BROKEN, &json!(rev)));
    // A restart does not lose it.
    g.h.store
        .write(rt_store::Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let list = held(&g).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["generation_id"], id);
    assert_eq!(list[0]["message_id"], m);
    assert_eq!(list[0]["before"], BROKEN);
    assert_eq!(list[0]["after"], REWRITE);
    assert!(list[0]["why"].as_str().unwrap().contains("too many words"));

    let (s, j) = accept(&g, "op-gr-yes-01", id, rev).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(text(&j["message"]), REWRITE);
    // The answer was lost, so it is sent again.
    let (s, again) = accept(&g, "op-gr-yes-01", id, rev).await;
    assert_eq!((s, &again), (StatusCode::OK, &j));
    // Another device accepts it too.
    let now = j["message"]["rev"].as_i64().unwrap();
    let (s, j) = accept(&g, "op-gr-yes-02", id, now).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    let after = g.message(m).await;
    assert_eq!((text(&after), &after["rev"]), (REWRITE, &json!(now)));
    let (_, _, v) = send(&g.h.app, get(&format!("/api/messages/{m}/versions"), None)).await;
    assert_eq!(v["versions"][0]["content"], BROKEN, "{v}");
    assert_eq!(held(&g).await, json!([]));
    let done = g.finished(id).await;
    assert_eq!(done["repair"]["changed"], true);
}

#[tokio::test]
async fn a_rejected_fix_is_gone_and_changes_nothing() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, id) = waiting(&g).await;
    reject(&g, "op-gr-no-001", id).await;
    assert_eq!(held(&g).await, json!([]));
    let (s, j) = accept(&g, "op-gr-no-002", id, rev).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert_eq!(g.message(m).await["rev"], rev);
}

#[tokio::test]
async fn a_fix_of_a_text_that_changed_is_not_saved() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, id) = waiting(&g).await;
    let now = edit(&g, "op-gr-late-1", m, "Typed on the phone.").await;
    // From a screen that shows the old text, and from one that does not.
    for (i, rev) in [rev, now].into_iter().enumerate() {
        let (s, j) = accept(&g, &format!("op-gr-late-a{i}"), id, rev).await;
        assert_eq!(s, StatusCode::CONFLICT, "{j}");
        assert_eq!(text(&j["current"]), "Typed on the phone.");
    }
    assert_eq!(text(&g.message(m).await), "Typed on the phone.");

    // The old text is put back, so the fix is for it again.
    let rev = edit(&g, "op-gr-late-2", m, BROKEN).await;
    let (s, j) = accept(&g, "op-gr-late-3", id, rev).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (s, _) = accept(&g, "op-gr-late-4", 9999, rev).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_newer_fix_takes_the_place_of_one_that_waits() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, first) = waiting(&g).await;
    let id = one(&g, "op-gr-next-1", m, rev).await;
    g.finished(id).await;
    let list = held(&g).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["generation_id"], id);
    let (s, j) = accept(&g, "op-gr-next-2", first, rev).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn a_fix_nobody_decides_about_goes_after_thirty_days() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, id) = waiting(&g).await;
    let ended = g.finished(id).await["finished_at"].as_i64().unwrap();
    for (now, left) in [
        (ended + gens::UNUSED_KEEP_SECS - 1, 1),
        (ended + gens::UNUSED_KEEP_SECS, 0),
    ] {
        g.h.store
            .write(rt_store::Durability::Full, move |tx| {
                gens::prune_at(tx, now)
            })
            .await
            .unwrap();
        assert_eq!(held(&g).await.as_array().unwrap().len(), left);
    }
    let (s, j) = accept(&g, "op-gr-old-02", id, rev).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let after = g.message(m).await;
    assert_eq!((text(&after), &after["rev"]), (BROKEN, &json!(rev)));
}

#[tokio::test]
async fn a_reject_after_an_accept_says_that_the_reply_was_changed() {
    let g = setup(&[&marked(REWRITE)], 1).await;
    let (m, rev, id) = waiting(&g).await;
    let (s, j) = accept(&g, "op-gr-both-1", id, rev).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let late = reject(&g, "op-gr-both-2", id).await;
    assert_eq!(late["repair"]["changed"], true, "{late}");
    assert_eq!(text(&g.message(m).await), REWRITE);
}
