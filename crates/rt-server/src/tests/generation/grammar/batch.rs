// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fixing many messages at once (#989): the user's own, the limit they start
//! with, one stop for all, and the numbers that name them.

use super::*;

/// 6 of the 14 words of [`BEFORE`] change, in several places.
const BEFORE: &str = "the old man walk slowly to the big red door and knock twice";
const AFTER: &str = "The old man strides quickly to the huge red gate and knocks once.";

/// Two messages of the user with [`BEFORE`] as their text.
async fn mine(g: &Gen) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for op in ["op-gb-say-01", "op-gb-say-02"] {
        let m = g.say(op, BEFORE).await;
        out.push((m["id"].as_i64().unwrap(), m["rev"].as_i64().unwrap()));
    }
    out
}

async fn set_limit(g: &Gen, op: &str, scope: &str, value: Value, base_rev: i64) {
    let change =
        json!({"scope": scope, "key": "grammar_limit", "value": value, "base_rev": base_rev});
    let body = json!({"op_id": op, "changes": [change]});
    let (s, _, j) = send(&g.h.app, post_local("/api/settings", body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

fn ids(jobs: &Value) -> Vec<i64> {
    let jobs = jobs.as_array().unwrap().iter();
    jobs.map(|j| j["id"].as_i64().unwrap()).collect()
}

async fn stop(g: &Gen, op: &str) -> Value {
    let path = format!("/api/chats/{}/grammar-fixes/stop", g.chat);
    let (s, _, j) = send(&g.h.app, post_local(&path, json!({"op_id": op}))).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

#[tokio::test]
async fn my_own_message_can_be_fixed_and_keeps_its_old_text() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let m = g.say("op-gb-mine-1", BROKEN).await;
    let (m, rev) = (m["id"].as_i64().unwrap(), m["rev"].as_i64().unwrap());
    let id = one(&g, "op-gb-mine-2", m, rev).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    let after = g.message(m).await;
    assert_eq!(
        (text(&after), &after["author_kind"]),
        (FIXED, &json!("user"))
    );
    let (_, _, v) = send(&g.h.app, get(&format!("/api/messages/{m}/versions"), None)).await;
    assert_eq!(v["versions"][0]["content"], BROKEN, "{v}");
}

#[tokio::test]
async fn the_limit_decides_what_is_saved_without_asking() {
    let g = setup(&[&marked(AFTER)], 1).await;
    let items = mine(&g).await;
    let (s, j) = fix(&g, "op-gb-lim-01", &items[..1], json!({})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(ids(&j)[0]).await;
    assert_eq!(done["repair"]["held"], true, "the usual limit: {done}");

    set_limit(&g, "op-gb-lim-02", "user", json!(60), 0).await;
    let (_, j) = fix(&g, "op-gb-lim-03", &items[..1], json!({})).await;
    let done = g.finished(ids(&j)[0]).await;
    assert_eq!(done["repair"]["changed"], true, "{done}");
    assert_eq!(text(&g.message(items[0].0).await), AFTER);
    assert_eq!(held(&g).await, json!([]), "the newer fix replaces it");

    // The tab's own value wins.
    let tab = json!({"overrides": {"grammar_limit": 0}});
    let (_, j) = fix(&g, "op-gb-lim-04", &items[1..], tab).await;
    let done = g.finished(ids(&j)[0]).await;
    assert_eq!(done["repair"]["held"], true, "{done}");
}

#[tokio::test]
async fn a_batch_keeps_the_limit_it_started_with() {
    let g = setup(&[&marked(AFTER)], 150).await;
    let items = mine(&g).await;
    set_limit(&g, "op-gb-keep-1", "user", json!(100), 0).await;
    let (s, j) = fix(&g, "op-gb-keep-2", &items, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    set_limit(&g, "op-gb-keep-3", "user", json!(0), 1).await;
    // The answer was lost, so the request is sent again.
    let (s, again) = fix(&g, "op-gb-keep-2", &items, json!({})).await;
    assert_eq!((s, ids(&again)), (StatusCode::OK, ids(&j)));
    for id in ids(&j) {
        let done = g.finished(id).await;
        assert_eq!(done["repair"]["changed"], true, "{done}");
    }
    assert_eq!(g.fake.requests().len(), 2);
}

#[tokio::test]
async fn no_limit_takes_an_answer_that_lost_a_variable() {
    let g = setup(&[&marked("She opens the gate and Ann steps in.")], 1).await;
    set_limit(&g, "op-gb-var-01", "user", json!(100), 0).await;
    let (m, rev) = broken(&g).await;
    let id = one(&g, "op-gb-var-02", m, rev).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert_eq!(text(&g.message(m).await), BROKEN);
    assert_eq!(held(&g).await, json!([]));
}

#[tokio::test]
async fn one_stop_ends_them_all_and_keeps_what_was_fixed() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let (first, rev) = broken(&g).await;
    let id = one(&g, "op-gb-stop-1", first, rev).await;
    g.finished(id).await;

    let mut items = mine(&g).await;
    items.push((first, g.message(first).await["rev"].as_i64().unwrap()));
    // Held up, so that all of them still wait or run.
    let (chat, me) = (g.chat, g.me);
    let batch = items.clone();
    let jobs =
        g.h.store
            .write(rt_store::Durability::Full, move |tx| {
                let none = serde_json::Map::new();
                let jobs = rt_engine::grammar::queue_repairs(tx, me, chat, &batch, &none)?;
                Ok(jobs.iter().map(|j| j.id).collect::<Vec<_>>())
            })
            .await
            .unwrap();
    let sent = g.fake.requests().len();
    assert_eq!(stop(&g, "op-gb-stop-2").await, json!({"stopped": 3}));
    g.h.state.engine.wake();
    for id in jobs {
        assert_eq!(g.finished(id).await["status"], "cancelled");
    }
    assert_eq!(g.fake.requests().len(), sent);
    assert_eq!(text(&g.message(first).await), FIXED);
    assert_eq!(text(&g.message(items[0].0).await), BEFORE);
    // Sent again, and with nothing left to stop.
    assert_eq!(stop(&g, "op-gb-stop-2").await, json!({"stopped": 3}));
    assert_eq!(stop(&g, "op-gb-stop-3").await, json!({"stopped": 0}));
}

#[tokio::test]
async fn a_stop_ends_the_one_being_written_too() {
    let g = setup(&["<reply>The old ", "man walks."], 400).await;
    let items = mine(&g).await;
    let (s, j) = fix(&g, "op-gb-run-01", &items, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let jobs = ids(&j);
    g.wait(jobs[0], |j| j["output"] != "").await;
    // A reply that waits is not a grammar fix.
    let (s, reply) = g.generate("op-gb-run-02", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    stop(&g, "op-gb-run-03").await;
    for id in jobs {
        assert_eq!(g.finished(id).await["status"], "cancelled");
    }
    let reply = g.finished(reply["id"].as_i64().unwrap()).await;
    assert_eq!(reply["status"], "done", "{reply}");
}

#[tokio::test]
async fn more_messages_than_the_most_are_refused() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let items: Vec<_> = (1..=201).map(|id| (id, 1)).collect();
    let (s, j) = fix(&g, "op-gb-many-1", &items, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j.to_string().contains("at most 200"), "{j}");
}

#[tokio::test]
async fn a_message_has_its_number_on_the_branch_on_screen() {
    let g = setup(&[&marked(FIXED)], 1).await;
    let (first, _) = broken(&g).await;
    let items = mine(&g).await;
    let number = async |id: i64| {
        let path = format!("/api/messages/{id}/number");
        let (s, _, j) = send(&g.h.app, get(&path, None)).await;
        (s, j["number"].clone())
    };
    assert_eq!(number(first).await, (StatusCode::OK, json!(1)));
    assert_eq!(number(items[1].0).await, (StatusCode::OK, json!(3)));
    // A deleted message has none, and those after it move up.
    let (id, rev) = items[0];
    let path = format!("/api/chats/{}/messages/delete", g.chat);
    let gone = json!({"op_id": "op-gb-num-01", "items": [{"id": id, "base_rev": rev}]});
    let (s, _, j) = send(&g.h.app, post_local(&path, gone)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(number(items[1].0).await, (StatusCode::OK, json!(2)));
    assert_eq!(number(id).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(number(9999).await.0, StatusCode::NOT_FOUND);
}
