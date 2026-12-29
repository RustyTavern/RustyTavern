// SPDX-License-Identifier: AGPL-3.0-or-later

//! Automatic summaries (MEM-03): the count and idle rules, low priority
//! behind replies, saving without review, failures, and restarts.

use rt_store::generations::{self as gens, BACKGROUND_PRIORITY};

use super::*;

async fn set_chat_setting<F>(g: &Gen<F>, op: &str, key: &str, value: Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": format!("chat:{}", g.chat), "key": key, "value": value, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn post<F>(g: &Gen<F>, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{}/summary{path}", g.chat), body),
    )
    .await;
    (s, j)
}

async fn draft(g: &Gen) -> Value {
    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary/draft", g.chat), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["generation"].clone()
}

async fn summary(g: &Gen) -> Value {
    send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await
    .2["summary"]
        .clone()
}

/// The chat's summary jobs, oldest first, from one snapshot: the server
/// changes two jobs in one write, and separate reads can see half of it.
async fn summary_jobs<F>(g: &Gen<F>) -> Vec<gens::GenView> {
    let (me, chat) = (g.me, g.chat);
    g.h.store
        .read(move |c| {
            let tx = c.unchecked_transaction()?;
            let ids: Vec<i64> = tx
                .prepare("SELECT id FROM generations WHERE chat_id = ?1 AND kind = 'summary' ORDER BY id")?
                .query_map([chat], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            ids.into_iter().map(|id| gens::get(&tx, me, id)).collect()
        })
        .await
        .unwrap()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn summary_requests(g: &Gen) -> usize {
    g.fake
        .requests()
        .iter()
        .filter(|r| {
            r["prompt"]
                .as_str()
                .is_some_and(|p| p.contains("running summary"))
        })
        .count()
}

#[tokio::test]
async fn the_rules_are_off_until_set() {
    let g = setup(&["Sum."], 1).await;
    for i in 0..6 {
        g.say(&format!("op-sa-off-{i}"), "hello").await;
    }
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), now() + 3600).await,
        0
    );
    assert!(draft(&g).await.is_null());
}

#[tokio::test]
async fn every_n_new_messages_queues_a_low_priority_draft() {
    let g = setup(&["They ", "met."], 1).await;
    set_chat_setting(&g, "op-sa-n-set", "summary_auto_every", json!(4)).await;
    // The greeting and two messages: three, one short.
    g.say("op-sa-n-1", "one").await;
    g.say("op-sa-n-2", "two").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );
    g.say("op-sa-n-3", "three").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );

    let job = draft(&g).await;
    assert_eq!(job["kind"], "summary");
    assert_eq!(job["priority"].as_i64(), Some(BACKGROUND_PRIORITY));
    let id = job["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    // Not saved without review unless asked.
    assert_eq!(done["draft"], "open");
    assert!(summary(&g).await.is_null());
    // One job or draft at a time.
    g.say("op-sa-n-4", "four").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );

    // A discarded draft is not tried again until N more messages arrive.
    let (s, j) = post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sa-n-disc", "generation_id": id}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );
    for i in 5..8 {
        g.say(&format!("op-sa-n-{i}"), "more").await;
    }
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
}

#[tokio::test]
async fn idle_rule_waits_for_a_quiet_chat_and_skips_old_ones() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-i-set", "summary_auto_idle", json!(10)).await;
    g.say("op-sa-i-1", "one").await;
    let t = now();
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), t + 60).await,
        0
    );
    // Long after the window, nothing happens: old chats are left alone.
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), t + 3 * 24 * 3600).await,
        0
    );
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), t + 601).await,
        1
    );
    let id = draft(&g).await["id"].as_i64().unwrap();
    g.finished(id).await;
    // Once is enough for one quiet spell.
    post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sa-i-disc", "generation_id": id}),
    )
    .await;
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), t + 1200).await,
        0
    );
}

#[tokio::test]
async fn auto_save_saves_the_draft_unless_the_summary_changed() {
    let g = setup(&["Sum ", "one."], 1).await;
    set_chat_setting(&g, "op-sa-s-set1", "summary_auto_every", json!(2)).await;
    set_chat_setting(&g, "op-sa-s-set2", "summary_auto_save", json!(true)).await;
    let first = g.say("op-sa-s-1", "one").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
    let id = summary_jobs(&g).await.last().unwrap().id;
    let done = g.finished(id).await;
    let saved = g.wait(id, |j| j["draft"] == "accepted").await;
    assert_eq!(saved["status"], "done", "{done}");
    let s = summary(&g).await;
    assert_eq!(
        (
            s["content"].as_str(),
            s["source"].as_str(),
            s["rev"].as_i64()
        ),
        (Some("Sum one."), Some("generated"), Some(1))
    );
    assert_eq!(s["last_message_id"], first["id"]);
    assert!(draft(&g).await.is_null());
}

#[tokio::test]
async fn auto_save_never_overwrites_a_summary_edited_meanwhile() {
    let tokens: Vec<String> = (0..30).map(|i| format!("w{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 40).await;
    set_chat_setting(&g, "op-sa-e-set1", "summary_auto_every", json!(2)).await;
    set_chat_setting(&g, "op-sa-e-set2", "summary_auto_save", json!(true)).await;
    let m = g.say("op-sa-e-1", "one").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
    let id = summary_jobs(&g).await.last().unwrap().id;
    g.wait(id, |j| j["status"] == "running").await;
    // The user writes the summary by hand while the job runs.
    let (s, j) = post(
        &g,
        "",
        json!({"op_id": "op-sa-e-save", "base_rev": 0, "content": "Mine.", "last_message_id": m["id"]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["draft"], "open", "left for review: {done}");
    let s = summary(&g).await;
    assert_eq!(
        (s["content"].as_str(), s["rev"].as_i64()),
        (Some("Mine."), Some(1))
    );
}

#[tokio::test]
async fn a_reply_queued_while_an_auto_summary_runs_goes_first() {
    let tokens: Vec<String> = (0..25).map(|i| format!("t{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 40).await;
    set_chat_setting(&g, "op-sa-p-set", "summary_auto_every", json!(2)).await;
    g.say("op-sa-p-1", "one").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
    let sid = summary_jobs(&g).await.last().unwrap().id;
    g.wait(sid, |j| j["status"] == "running").await;

    // KoboldCpp runs one request at a time; the reply takes the slot.
    let (s, reply) = g.generate("op-sa-p-gen", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    let rid = reply["id"].as_i64().unwrap();
    let r = g.finished(rid).await;
    assert_eq!(r["status"], "done", "{r}");
    let sum = g.job(sid).await;
    assert!(
        matches!(sum["status"].as_str(), Some("queued" | "running")),
        "the summary waited for the reply: {sum}"
    );
    assert!(
        g.fake.aborted().contains(&format!("rustytavern-{sid}")),
        "the backend was told to stop the summary"
    );
    // Then it starts over and finishes in full.
    let sum = g.finished(sid).await;
    assert_eq!(sum["status"], "done", "{sum}");
    assert_eq!(sum["output"].as_str().unwrap(), tokens.concat().trim_end());
    assert!(
        sum["finished_at"].as_i64() >= r["finished_at"].as_i64(),
        "{sum} {r}"
    );
    assert_eq!(summary_jobs(&g).await.len(), 1);
}

#[tokio::test]
async fn a_failed_auto_job_shows_its_error_and_is_not_retried() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-f-set1", "summary_auto_every", json!(2)).await;
    // A context too small for even one message makes the job fail.
    set_chat_setting(&g, "op-sa-f-set3", "context_length", json!(64)).await;
    g.say("op-sa-f-1", &"long words ".repeat(200)).await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
    let id = summary_jobs(&g).await.last().unwrap().id;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    // The panel shows why.
    let shown = draft(&g).await;
    assert_eq!(shown["id"].as_i64(), Some(id));
    assert!(shown["error"].as_str().is_some_and(|e| !e.is_empty()));
    // No loop: the same messages do not start another job.
    for _ in 0..3 {
        assert_eq!(
            rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
            0
        );
    }
    assert_eq!(summary_jobs(&g).await.len(), 1);
    // A hand-started job is still allowed.
    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-f-gen", "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// #814: what did not fit in one update is picked up by the next, without
/// waiting for as many new messages again.
#[tokio::test]
async fn messages_an_update_left_out_count_toward_the_next() {
    let g = setup(&["Sum."], 1).await;
    let long = "long words ".repeat(120);
    for i in 0..6 {
        g.say(&format!("op-sa-l-{i}"), &long).await;
    }
    set_chat_setting(&g, "op-sa-l-ctx", "context_length", json!(1600)).await;
    set_chat_setting(&g, "op-sa-l-max", "summary_max_tokens", json!(100)).await;
    set_chat_setting(&g, "op-sa-l-save", "summary_auto_save", json!(true)).await;
    set_chat_setting(&g, "op-sa-l-every", "summary_auto_every", json!(2)).await;
    let engine = crate::engine::of(&g.h.state);
    let mut reached = 0;
    let mut runs = 0;
    while rt_engine::summary::auto_once(&engine).await == 1 {
        let id = summary_jobs(&g).await.last().unwrap().id;
        let done = g.wait(id, |j| j["draft"] == "accepted").await;
        let to = done["summary_to"].as_i64().unwrap();
        assert!(to > reached, "each update gets further: {done}");
        reached = to;
        runs += 1;
        assert!(runs < 10, "it ends");
    }
    assert!(runs > 1, "one update could not cover them all");
    let last = summary_jobs(&g).await.pop().unwrap();
    assert!(last.summary_left < Some(2), "{:?}", last.summary_left);
}

/// Clearing the summary is not undone by messages the last update left out.
#[tokio::test]
async fn a_cleared_summary_is_not_written_back_without_new_messages() {
    let g = setup(&["Sum."], 1).await;
    let long = "long words ".repeat(120);
    for i in 0..6 {
        g.say(&format!("op-sa-c-{i}"), &long).await;
    }
    set_chat_setting(&g, "op-sa-c-ctx", "context_length", json!(1600)).await;
    set_chat_setting(&g, "op-sa-c-max", "summary_max_tokens", json!(100)).await;
    set_chat_setting(&g, "op-sa-c-save", "summary_auto_save", json!(true)).await;
    set_chat_setting(&g, "op-sa-c-every", "summary_auto_every", json!(2)).await;
    let engine = crate::engine::of(&g.h.state);
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
    let id = summary_jobs(&g).await.last().unwrap().id;
    let done = g.wait(id, |j| j["draft"] == "accepted").await;
    assert!(done["summary_left"].as_i64() >= Some(2), "{done}");
    let (s, j) = post(
        &g,
        "/clear",
        json!({"op_id": "op-sa-c-clear", "base_rev": 1}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 0);
    for i in 6..8 {
        g.say(&format!("op-sa-c-{i}"), "more").await;
    }
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
}

#[tokio::test]
async fn a_restart_never_runs_an_auto_job_twice() {
    let tokens: Vec<String> = (0..30).map(|i| format!("r{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 40).await;
    set_chat_setting(&g, "op-sa-r-set", "summary_auto_every", json!(2)).await;
    g.say("op-sa-r-1", "one").await;

    // Queued when the server stops: still queued after recovery, and the
    // check after the restart does not add a second job.
    let (me, chat, t) = (g.me, g.chat, now());
    let queued =
        g.h.store
            .write(Durability::Full, move |tx| {
                let g = rt_engine::summary::auto_one(tx, me, chat, t)?.expect("due");
                gens::recover(tx)?;
                assert_eq!(gens::get(tx, me, g.id)?.status, "queued");
                assert!(rt_engine::summary::auto_one(tx, me, chat, t)?.is_none());
                Ok(g.id)
            })
            .await
            .unwrap();
    g.h.state.engine.wake();
    g.wait(queued, |j| j["status"] == "running").await;

    // Running when the server stops: interrupted, its partial text a
    // draft, and nothing new is queued for the same messages.
    g.h.store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let j = g.job(queued).await;
    assert_eq!(j["status"], "interrupted", "{j}");
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );
    let (s, j) = post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sa-r-disc", "generation_id": queued}),
    )
    .await;
    // Discarding needs text; an interruption before the first token leaves none.
    assert!(s == StatusCode::OK || s == StatusCode::BAD_REQUEST, "{j}");
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );
    assert_eq!(summary_jobs(&g).await.len(), 1);
    assert_eq!(summary_requests(&g), 1);
}

/// NovelAI asks that a person starts each request: nothing is queued by
/// itself there, by count or by idle time, but Summarize works, and so does
/// an automatic summary sent to another connection.
#[tokio::test]
async fn novelai_only_summarizes_when_asked() {
    use rt_gen::fake_services::{FakeService, GOOD_KEY, Speaks};
    let nai = FakeService::start(Speaks::Novelai).await;
    let g = setup_at(
        (),
        &nai.url(),
        json!({"kind": "novelai", "api_key": GOOD_KEY}),
    )
    .await;
    set_chat_setting(&g, "op-sa-nai-every", "summary_auto_every", json!(2)).await;
    set_chat_setting(&g, "op-sa-nai-idle", "summary_auto_idle", json!(1)).await;
    g.say("op-sa-nai-1", "one").await;
    g.say("op-sa-nai-2", "two").await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        0
    );
    assert_eq!(
        rt_engine::summary::auto_once_at(&crate::engine::of(&g.h.state), now() + 600).await,
        0
    );
    assert!(summary_jobs(&g).await.is_empty());

    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-nai-gen", "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    let (s, j) = post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sa-nai-disc", "generation_id": id}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let local = FakeKobold::start(&["Sum."], Duration::from_millis(1)).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": "op-sa-nai-ok", "url": local.url()}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/connections",
            json!({"op_id": "op-sa-nai-conn", "url": local.url()}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    set_chat_setting(&g, "op-sa-nai-set", "summary_connection", j["id"].clone()).await;
    assert_eq!(
        rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await,
        1
    );
}

/// #815: the newest messages stay out of the summary, in the request, and
/// out of the count.
#[tokio::test]
async fn the_newest_messages_can_be_left_out() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-k-every", "summary_auto_every", json!(3)).await;
    set_chat_setting(&g, "op-sa-k-keep", "summary_keep_recent", json!(2)).await;
    let engine = crate::engine::of(&g.h.state);
    // With the greeting: three new messages, but only one that counts.
    g.say("op-sa-k-1", "first").await;
    let second = g.say("op-sa-k-2", "second").await["id"].as_i64();
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 0);
    g.say("op-sa-k-3", "third").await;
    g.say("op-sa-k-4", "fourth").await;
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
    let id = draft(&g).await["id"].as_i64().unwrap();
    let done = g.finished(id).await;
    assert_eq!(done["summary_to"].as_i64(), second, "{done}");
    let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(sent.contains("second") && !sent.contains("third"), "{sent}");
    let (s, j) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-sa-k-acc", "generation_id": id, "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    // The reply gets the summary and the two kept messages.
    let (s, reply) = g.generate("op-sa-k-gen", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    g.finished(reply["id"].as_i64().unwrap()).await;
    let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(!sent.contains("second"), "{sent}");
    for kept in ["Sum.", "third", "fourth"] {
        assert!(sent.contains(kept), "{kept}: {sent}");
    }
}

/// Summarize follows the setting; a picked message does not.
#[tokio::test]
async fn summarize_leaves_the_newest_out_unless_one_is_picked() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-m-keep", "summary_keep_recent", json!(3)).await;
    g.say("op-sa-m-1", "first").await;
    let second = g.say("op-sa-m-2", "second").await;
    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-m-none", "base_rev": 0, "catch_up": true}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j["message"].as_str().unwrap().contains("newest 3"), "{j}");
    // A stale tab hears that first, so it reloads.
    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-m-stale", "base_rev": 7, "catch_up": true}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-m-pick", "base_rev": 0, "to_message_id": second["id"]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["summary_to"], second["id"]);
    post(
        &g,
        "/draft/discard",
        json!({"op_id": "op-sa-m-disc", "generation_id": id}),
    )
    .await;

    let third = g.say("op-sa-m-3", "third").await;
    let (s, j) = post(
        &g,
        "/generate",
        json!({"op_id": "op-sa-m-rest", "base_rev": 0, "catch_up": true}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert!(
        done["summary_to"].as_i64() < second["id"].as_i64(),
        "only the greeting: {done} {third}"
    );
}

/// #875: the rules for all chats reach a chat with none of its own, and a
/// chat can turn them off.
#[tokio::test]
async fn a_rule_for_all_chats_holds_unless_the_chat_turns_it_off() {
    let g = setup(&["Sum."], 1).await;
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-sa-all-1", "changes": [{"scope": "user", "key": "summary_auto_every", "value": 3, "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    set_chat_setting(&g, "op-sa-all-2", "summary_auto_every", json!(0)).await;
    for i in 0..4 {
        g.say(&format!("op-sa-all-say-{i}"), "hello").await;
    }
    let engine = crate::engine::of(&g.h.state);
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 0);

    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-sa-all-3", "changes": [{"scope": format!("chat:{}", g.chat), "key": "summary_auto_every", "value": null, "base_rev": 1}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
}

async fn set_parts(g: &Gen, summary: bool) {
    let rows = json!([{"part": "summary", "on": summary}]);
    g.user_setting("prompt_parts_order", rows).await;
}

async fn auto(g: &Gen) -> usize {
    rt_engine::summary::auto_once(&crate::engine::of(&g.h.state)).await
}

async fn state(g: &Gen) -> (bool, bool) {
    let path = format!("/api/chats/{}/summary", g.chat);
    let j = send(&g.h.app, get(&path, None)).await.2;
    (
        j["switched_off"].as_bool().unwrap(),
        j["auto_when_off"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn updates_pause_while_the_summary_is_switched_off() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-off-set", "summary_auto_every", json!(3)).await;
    set_parts(&g, false).await;
    assert_eq!(state(&g).await, (true, false));
    for i in 0..5 {
        g.say(&format!("op-sa-off-say{i}"), &format!("line {i}"))
            .await;
    }
    assert_eq!(auto(&g).await, 0);

    // One asked for by hand always works.
    let body = json!({"op_id": "op-sa-off-hand", "base_rev": 0});
    let (s, j) = post(&g, "/generate", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["status"], "done");
    let body = json!({"op_id": "op-sa-off-disc", "generation_id": id});
    assert_eq!(post(&g, "/draft/discard", body).await.0, StatusCode::OK);
    assert_eq!(auto(&g).await, 0);

    // Switched on again, the next one reads what was missed.
    set_parts(&g, true).await;
    assert_eq!(state(&g).await, (false, false));
    assert_eq!(auto(&g).await, 1);
    let id = draft(&g).await["id"].as_i64().unwrap();
    g.finished(id).await;
    let sent = g.fake.requests();
    let prompt = sent.last().unwrap()["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("line 0") && prompt.contains("line 4"),
        "{prompt}"
    );
}

#[tokio::test]
async fn updates_go_on_unsent_when_asked_to() {
    let g = setup(&["THE SUM"], 1).await;
    set_chat_setting(&g, "op-sa-keep-set", "summary_auto_every", json!(3)).await;
    set_chat_setting(&g, "op-sa-keep-save", "summary_auto_save", json!(true)).await;
    set_parts(&g, false).await;
    g.user_setting("summary_auto_when_off", json!(true)).await;
    assert_eq!(state(&g).await, (true, true));
    for i in 0..3 {
        g.say(&format!("op-sa-keep-say{i}"), "hello").await;
    }
    assert_eq!(auto(&g).await, 1);
    let jobs = summary_jobs(&g).await;
    g.finished(jobs[0].id).await;
    assert_eq!(summary(&g).await["content"], "THE SUM");
    let sent = async || {
        let p = g.preview(json!({"kind": "new"})).await;
        p["prompt"].as_str().unwrap().contains("THE SUM")
    };
    assert!(!sent().await);
    set_parts(&g, true).await;
    assert!(sent().await);
}

#[tokio::test]
async fn a_preset_with_its_own_order_does_not_pause_updates() {
    let g = setup(&["Sum."], 1).await;
    set_chat_setting(&g, "op-sa-pre-set", "summary_auto_every", json!(2)).await;
    set_parts(&g, false).await;
    g.use_story(json!({"prompts": [{"identifier": "main", "content": "MARKER"}]}))
        .await;
    g.say("op-sa-pre-say1", "hello").await;
    assert_eq!(state(&g).await, (false, false));
    assert_eq!(auto(&g).await, 1);
}

/// #993: a summary the token limit cut off lacks its newest events, so it
/// never stands in for its messages before a person has read it.
#[tokio::test]
async fn auto_save_leaves_a_cut_off_summary_for_review() {
    let g = setup(&["They met.", " Then", " they left."], 1).await;
    set_chat_setting(&g, "op-sa-c-set1", "summary_auto_every", json!(2)).await;
    set_chat_setting(&g, "op-sa-c-set2", "summary_auto_save", json!(true)).await;
    set_chat_setting(&g, "op-sa-c-set3", "summary_max_tokens", json!(2)).await;
    let message = g.say("op-sa-c-1", "one").await;
    let engine = crate::engine::of(&g.h.state);
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
    let id = summary_jobs(&g).await.last().unwrap().id;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "They met. Then");
    assert_eq!(
        (&done["draft"], &done["cut"]),
        (&json!("open"), &json!(true)),
        "{done}"
    );
    assert!(summary(&g).await.is_null(), "nothing was saved");
    // The mark is on what a page loads, too.
    assert_eq!(draft(&g).await["cut"], true);

    // It is still the user's to complete and save.
    let (s, saved) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-sa-c-acc", "generation_id": id, "base_rev": 0, "content": "They met, then left."}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["last_message_id"], message["id"]);
}
