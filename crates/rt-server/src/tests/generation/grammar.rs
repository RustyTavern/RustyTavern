// SPDX-License-Identifier: AGPL-3.0-or-later

//! Repairing the grammar of replies (AST-09): the answer is saved as an
//! edit, or the reply stays exactly as it was.

use rt_store::generations as gens;

use super::*;

const BROKEN: &str = "she opens the gate it creak loudly and {{user}} steps in";
const FIXED: &str = "She opens the gate. It creaks loudly, and {{user}} steps in.";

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
    assert_eq!(j[0]["repair"], json!({"message_id": m, "changed": null}));
    j[0]["id"].as_i64().unwrap()
}

fn text(m: &Value) -> &str {
    m["parts"][0]["content"].as_str().unwrap()
}

#[tokio::test]
async fn a_repair_is_an_edit_that_keeps_the_old_text() {
    let answer = format!("<reply>\n{FIXED}\n</reply>");
    let g = setup(&[&answer], 1).await;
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
    let g = setup(&[BROKEN], 1).await;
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
        "Thunder rolls over the hills while nobody dares to open that old door.",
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
    }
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
    let g = setup(&[FIXED], 200).await;
    let (m, rev) = broken(&g).await;
    let mine = g.say("op-gr-say-2", "my own words").await;
    let mine = (mine["id"].as_i64().unwrap(), mine["rev"].as_i64().unwrap());

    let (s, j) = fix(&g, "op-gr-old-01", &[(m, rev - 1)], json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(text(&j["current"]), BROKEN);
    for (i, items) in [vec![], vec![(m, rev), mine], vec![(m, rev), (m, rev)]]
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
    let g = setup(&[FIXED], 1).await;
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
    assert!(why.to_string().contains("one reply at a time"), "{why}");
    assert_eq!(ask(vec![(m, rev)]).await.unwrap().len(), 1);
}
