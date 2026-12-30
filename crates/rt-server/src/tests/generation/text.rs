// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text jobs (#566): model output that is not a chat reply. Queued the way
//! a feature's route does it, read back over HTTP.

use axum::http::HeaderMap;
use rt_engine::text::TextJob;
use rt_store::generations::{self as gens, GenKind};

use super::*;

const OWNER: &str = "core:test";

fn job(body: Value) -> TextJob {
    let mut full = json!({
        "label": "Review Seraphina",
        "messages": [{"role": "user", "content": "Name three flaws."}],
    });
    full.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    serde_json::from_value(full).unwrap()
}

/// What a feature's own route does with a request.
async fn try_ask(g: &Gen, op: &str, body: Value) -> Result<Value, String> {
    crate::generate::queue_text(
        &g.h.state,
        g.me,
        &HeaderMap::new(),
        op.into(),
        OWNER.into(),
        job(body),
    )
    .await
    .map(|j| j.0)
    .map_err(|e| e.message)
}

pub(super) async fn ask(g: &Gen, op: &str, body: Value) -> i64 {
    try_ask(g, op, body).await.unwrap()["id"].as_i64().unwrap()
}

async fn post(g: &Gen, path: &str, op: &str) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, json!({"op_id": op}))).await;
    (s, j)
}

/// The chat as stored: its revision, messages and settings.
async fn chat_state(g: &Gen) -> String {
    let chat = g.chat;
    g.h.store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT json_array(rev, head_message_id, updated_at,
                    (SELECT json_group_array(json_array(id, rev, status, active_swipe))
                     FROM messages WHERE chat_id = chats.id),
                    (SELECT json_group_array(json_array(scope, key, value, rev)) FROM settings))
                 FROM chats WHERE id = ?1",
                [chat],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_job_without_a_chat_keeps_its_text_on_the_job() {
    // Slow enough that the text is saved while it is written.
    let g = setup(&["One,", " two,", " three."], 150).await;
    let before = chat_state(&g).await;
    let id = ask(
        &g,
        "op-text-0001",
        json!({"max_tokens": 77, "samplers": {"temperature": 0.1}}),
    )
    .await;
    g.wait(id, |j| {
        j["status"] == "running" && j["output"].as_str().is_some_and(|o| !o.is_empty())
    })
    .await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "One, two, three.");
    assert_eq!(done["kind"], "text");
    assert_eq!(done["owner"], OWNER);
    assert_eq!(done["label"], "Review Seraphina");
    assert_eq!(done["priority"], -1);
    assert!(done["chat_id"].is_null() && done["message_id"].is_null());

    let sent = g.fake.requests()[0].clone();
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains("Name three flaws."), "{prompt}");
    assert!(!prompt.contains("Seraphina"), "no chat context: {prompt}");
    assert_eq!(sent["max_length"], 77);
    assert_eq!(sent["temperature"], 0.1);
    assert_eq!(chat_state(&g).await, before);

    // The inspector can show what was sent, compared with nothing.
    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(j["request"]["diff"].is_null());
}

#[tokio::test]
async fn a_job_about_a_chat_reads_it_and_changes_nothing() {
    let g = setup(&["Sera: a", "\nYou: b"], 1).await;
    g.say("op-say-t0001", "I set {{setvar::mood::grim}}my lamp down.")
        .await;
    let before = chat_state(&g).await;
    let id = ask(
        &g,
        "op-text-0002",
        json!({
            "chat_id": g.chat,
            "context": "chat",
            "messages": [{"role": "system", "content": "List what {{char}} sees."}],
        }),
    )
    .await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Sera: a\nYou: b");
    assert_eq!(done["chat_id"], g.chat);
    let sent = g.fake.requests()[0].clone();
    let prompt = sent["prompt"].as_str().unwrap();
    let at = |t: &str| {
        prompt
            .find(t)
            .unwrap_or_else(|| panic!("{t} not in {prompt}"))
    };
    assert!(at("Welcome.") < at("my lamp down."));
    // The job's own messages come last and are sent as written.
    assert!(at("my lamp down.") < at("List what {{char}} sees."));
    assert!(!prompt.trim_end().ends_with("Seraphina:"), "{prompt}");
    assert!(!sent["stop_sequence"].to_string().contains("You:"));
    // Not even a macro in the chat leaves a mark.
    assert_eq!(chat_state(&g).await, before);

    // It is not one of the chat's replies.
    let (_, _, list) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/requests", g.chat), None),
    )
    .await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn a_running_text_job_does_not_block_a_reply_in_its_chat() {
    let g = setup(&["a"; 20], 30).await;
    let text = ask(
        &g,
        "op-text-0003",
        json!({"chat_id": g.chat, "context": "chat"}),
    )
    .await;
    g.wait(text, |j| j["status"] == "running").await;
    let (s, reply) = g.generate("op-gen-t0001", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    // Someone waits for the text too, so it is not cut short.
    assert_eq!(g.finished(text).await["status"], "done");
    let reply = g.finished(reply["id"].as_i64().unwrap()).await;
    assert_eq!(reply["status"], "done", "{reply}");
    assert_eq!(g.fake.requests().len(), 2);
}

#[tokio::test]
async fn a_background_job_steps_aside_for_a_reply_and_starts_over() {
    let g = setup(&["a"; 30], 40).await;
    let text = ask(&g, "op-text-0004", json!({"background": true})).await;
    let started = g
        .wait(text, |j| {
            j["output"].as_str().is_some_and(|o| !o.is_empty())
        })
        .await;
    assert_eq!(started["priority"], -10);
    let (_, reply) = g.generate("op-gen-t0002", json!({"kind": "new"})).await;
    let reply = g.finished(reply["id"].as_i64().unwrap()).await;
    assert_eq!(reply["status"], "done", "{reply}");
    let done = g.finished(text).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "a".repeat(30));
    assert!(done["started_at"].as_i64() >= reply["finished_at"].as_i64());
}

#[tokio::test]
async fn a_retry_makes_one_job() {
    let g = setup(&["ok"], 1).await;
    let id = ask(&g, "op-text-0005", json!({})).await;
    assert_eq!(ask(&g, "op-text-0005", json!({})).await, id);
    g.finished(id).await;
    assert_eq!(ask(&g, "op-text-0005", json!({})).await, id);
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn only_a_cancel_stops_it_and_the_partial_text_stays() {
    let g = setup(&["word "; 200], 20).await;
    let id = ask(&g, "op-text-0006", json!({})).await;
    g.wait(id, |j| j["output"].as_str().is_some_and(|o| !o.is_empty()))
        .await;
    let (s, j) = post(&g, &format!("/api/generations/{id}/used"), "op-used-0001").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "still being written: {j}");
    let (s, j) = post(
        &g,
        &format!("/api/generations/{id}/cancel"),
        "op-cancel-t01",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled");
    assert!(done["output"].as_str().unwrap().starts_with("word"));
}

#[tokio::test]
async fn a_kill_mid_stream_keeps_the_text_so_far() {
    let g = setup(&["ok"], 1).await;
    let (me, chat) = (g.me, g.chat);
    // The engine of this test must not pick the job up, so it is queued and
    // started in one write, as if another process had done it.
    let id =
        g.h.store
            .write(Durability::Full, move |tx| {
                let j = rt_engine::text::queue(tx, me, OWNER, &job(json!({"chat_id": chat})))?;
                gens::start(tx, j.id, Some(5), None)?;
                gens::flush(tx, j.id, "half an ans")?;
                Ok(j.id)
            })
            .await
            .unwrap();
    // The process dies here; on start, recovery runs before anything else.
    let users =
        g.h.store
            .write(Durability::Full, |tx| gens::recover(tx))
            .await
            .unwrap();
    assert_eq!(users, [me]);
    let j = g.job(id).await;
    assert_eq!(
        (j["status"].as_str(), j["output"].as_str()),
        (Some("interrupted"), Some("half an ans"))
    );
    assert_eq!(g.texts().await, ["Welcome."]);
}

#[tokio::test]
async fn one_user_cannot_reach_another_users_job() {
    let g = setup(&["ok"], 1).await;
    let id =
        g.h.store
            .write(Durability::Full, |tx| {
                let bob = rt_store::users::create(tx, "bob", None, rt_store::users::Role::User)?
                    .unwrap()
                    .id;
                rt_store::connections::create(
                    tx,
                    bob,
                    &rt_store::connections::NewConnection {
                        name: "k",
                        kind: "koboldcpp",
                        base_url: "http://127.0.0.1:9/",
                        caps: &json!({}),
                    },
                )?;
                let j = rt_engine::text::queue(tx, bob, OWNER, &job(json!({})))?;
                gens::start(tx, j.id, None, None)?;
                gens::finish(tx, j.id, gens::End::Done, "a secret", None)?;
                Ok(j.id)
            })
            .await
            .unwrap();
    for path in ["", "/request"] {
        let (s, _, j) = send(&g.h.app, get(&format!("/api/generations/{id}{path}"), None)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
        assert!(!j.to_string().contains("a secret"));
    }
    for (path, op) in [
        ("cancel", "op-other-001"),
        ("used", "op-other-002"),
        ("move", "op-other-003"),
    ] {
        let (s, j) = post(&g, &format!("/api/generations/{id}/{path}"), op).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}: {j}");
    }
    // Nor ask about another user's chat.
    let chat = g.chat;
    let refused = g
        .h
        .store
        .write(Durability::Full, move |tx| {
            let bob = gens::queued(tx)?.len(); // nothing waits
            assert_eq!(bob, 0);
            let bob: i64 = tx.query_row("SELECT id FROM users WHERE handle = 'bob'", [], |r| {
                r.get(0)
            })?;
            Ok(rt_engine::text::queue(tx, bob, OWNER, &job(json!({"chat_id": chat}))).is_err())
        })
        .await
        .unwrap();
    assert!(refused);
}

#[tokio::test]
async fn a_used_result_goes_after_a_day_and_an_unused_one_after_thirty() {
    let g = setup(&["ok"], 1).await;
    let used = ask(&g, "op-text-0007", json!({})).await;
    g.finished(used).await;
    let unused = ask(&g, "op-text-0008", json!({"chat_id": g.chat})).await;
    g.finished(unused).await;
    let (_, reply) = g.generate("op-gen-t0003", json!({"kind": "new"})).await;
    let reply = reply["id"].as_i64().unwrap();
    g.finished(reply).await;

    let path = format!("/api/generations/{used}/used");
    let (s, first) = post(&g, &path, "op-used-0002").await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert!(first["used_at"].is_i64());
    // Another device says so too: nothing changes.
    let (s, again) = post(&g, &path, "op-used-0003").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again["rev"], first["rev"]);
    let (s, j) = post(
        &g,
        &format!("/api/generations/{reply}/used"),
        "op-used-0004",
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a reply is not a result: {j}");

    let now = first["used_at"].as_i64().unwrap();
    let prune = async |now: i64| {
        g.h.store
            .write(Durability::Full, move |tx| gens::prune_at(tx, now))
            .await
            .unwrap()
    };
    assert_eq!(prune(now + gens::USED_KEEP_SECS - 60).await, 0);
    assert_eq!(prune(now + gens::USED_KEEP_SECS).await, 1);
    let (s, _, _) = send(&g.h.app, get(&format!("/api/generations/{used}"), None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(g.job(unused).await["output"], "ok");
    assert_eq!(prune(now + gens::UNUSED_KEEP_SECS + 60).await, 1);
    assert_eq!(g.job(reply).await["status"], "done", "replies stay");
}

#[tokio::test]
async fn what_cannot_work_is_refused_before_it_is_queued() {
    let g = setup(&["ok"], 1).await;
    for (n, (body, why)) in [
        (json!({"label": "  "}), "label"),
        (
            json!({"messages": [{"role": "user", "content": " "}]}),
            "nothing to ask",
        ),
        (json!({"context": "chat"}), "chat_id"),
        (json!({"max_tokens": 0}), "max_tokens"),
        (json!({"connection_id": 999}), "Connection"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = try_ask(&g, &format!("op-text-bad{n}"), body)
            .await
            .unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    // The reply endpoint takes replies only.
    for kind in ["text", "from_the_future"] {
        for path in ["generate", "prompt"] {
            let (s, _, j) = send(
                &g.h.app,
                post_local(
                    &format!("/api/chats/{}/{path}", g.chat),
                    json!({"op_id": "op-gen-t0004", "kind": kind}),
                ),
            )
            .await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{kind} {path}: {j}");
        }
    }
    let me = g.me;
    let e =
        g.h.store
            .write(Durability::Full, move |tx| {
                Ok(rt_engine::text::queue(tx, me, "somebody", &job(json!({})))
                    .unwrap_err()
                    .to_string())
            })
            .await
            .unwrap();
    assert!(e.contains("core:<feature>"), "{e}");
    assert!(g.fake.requests().is_empty());
}

#[tokio::test]
async fn messages_that_cannot_fit_end_in_an_error_that_says_so() {
    let g = setup(&["ok"], 1).await;
    let id = ask(
        &g,
        "op-text-0009",
        json!({"messages": [{"role": "user", "content": "many words ".repeat(20_000)}]}),
    )
    .await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "error", "{done}");
    assert!(
        done["error"].as_str().unwrap().contains("context"),
        "{done}"
    );
    assert!(g.fake.requests().is_empty());
}

#[tokio::test]
async fn an_unknown_kind_ends_with_an_error_and_never_writes_a_reply() {
    let g = setup(&["ok"], 1).await;
    let id = ask(&g, "op-text-0010", json!({})).await;
    g.finished(id).await;
    let chat = g.chat;
    let later =
        g.h.store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "INSERT INTO generations (user_id, chat_id, connection_id, kind, status,
                        position, request, created_at)
                     SELECT user_id, ?2, connection_id, 'from_the_future', 'queued', 1, '{}', 1
                     FROM generations WHERE id = ?1",
                    [id, chat],
                )?;
                Ok(tx.last_insert_rowid())
            })
            .await
            .unwrap();
    g.h.state.engine.wake();
    let done = g.finished(later).await;
    assert_eq!(
        (done["kind"].as_str(), done["status"].as_str()),
        (Some("unknown"), Some("error"))
    );
    assert_eq!(g.texts().await, ["Welcome."]);
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn many_text_jobs_do_not_push_replies_out_of_the_inspector() {
    let g = setup(&["ok"], 1).await;
    let (_, reply) = g.generate("op-gen-t0005", json!({"kind": "new"})).await;
    let reply = reply["id"].as_i64().unwrap();
    g.finished(reply).await;
    let (me, chat) = (g.me, g.chat);
    let kept =
        g.h.store
            .write(Durability::Full, move |tx| {
                for _ in 0..gens::KEPT_REQUESTS + 5 {
                    let j = rt_engine::text::queue(tx, me, OWNER, &job(json!({"chat_id": chat})))?;
                    gens::start(tx, j.id, None, None)?;
                    gens::save_request(tx, j.id, b"{}")?;
                    gens::finish(tx, j.id, gens::End::Done, "x", None)?;
                }
                assert!(gens::request(tx, me, reply)?.is_some());
                Ok(tx.query_row(
                    "SELECT count(*) FROM generation_requests r
                     JOIN generations g ON g.id = r.generation_id WHERE g.kind = 'text'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
    assert_eq!(kept, gens::KEPT_REQUESTS);
}

#[tokio::test]
async fn a_job_waiting_for_an_answer_survives_a_restart() {
    let g = setup(&["ok"], 1).await;
    let (_, j) = g.generate("op-gen-t0006", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    let message = g.finished(id).await["message_id"].as_i64().unwrap();
    // Until the engine lets go of the job, a stop is left to its task.
    g.idle().await;
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE generations SET status = 'waiting' WHERE id = ?1",
                [id],
            )?;
            tx.execute(
                "UPDATE messages SET status = 'streaming' WHERE id = ?1",
                [message],
            )?;
            gens::recover(tx)?;
            assert_eq!(gens::active(tx, me)?.len(), 1);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(g.message(message).await["status"], "streaming");
    // The chat's reply is not over, so no second one starts beside it.
    let (s, _) = g.generate("op-gen-t0007", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, j) = post(
        &g,
        &format!("/api/generations/{id}/cancel"),
        "op-cancel-t02",
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "cancelled");
}

/// A cancel can arrive while a background job is going back to the queue;
/// the engine then ends the queued job instead of losing the cancel.
#[tokio::test]
async fn a_job_back_in_the_queue_can_still_be_cancelled() {
    let g = setup(&["ok"], 1).await;
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |tx| {
            let id = rt_engine::text::queue(tx, me, OWNER, &job(json!({"background": true})))?.id;
            gens::start(tx, id, None, None)?;
            gens::flush(tx, id, "half")?;
            assert!(!gens::cancel_queued(tx, id)?, "its task ends a running job");
            assert!(gens::requeue(tx, id)?);
            assert_eq!(gens::get(tx, me, id)?.output, "");
            assert!(gens::cancel_queued(tx, id)?);
            assert_eq!(gens::get(tx, me, id)?.status, "cancelled");
            Ok(())
        })
        .await
        .unwrap();
}

/// Its end could not be saved, so the store has it running and no task will
/// ever end it (#1028).
#[tokio::test]
async fn a_running_job_without_a_task_can_be_stopped() {
    let g = setup(&["ok"], 1).await;
    let me = g.me;
    let start = move |tx: &rt_store::rusqlite::Transaction<'_>| {
        let id = rt_engine::text::queue(tx, me, OWNER, &job(json!({})))?.id;
        assert!(gens::start(tx, id, None, None)?);
        gens::flush(tx, id, "half")?;
        Ok(id)
    };
    let id = g.h.store.write(Durability::Full, start).await.unwrap();
    let path = format!("/api/generations/{id}/cancel");
    // A retry of the same request gets the same answer.
    for _ in 0..2 {
        let (s, j) = post(&g, &path, "op-cancel-t03").await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(
            (&j["status"], &j["output"]),
            (&json!("cancelled"), &json!("half"))
        );
    }
}

#[test]
fn only_replies_count_as_replies() {
    for (kind, reply) in [
        (GenKind::New, true),
        (GenKind::Swipe, true),
        (GenKind::Continue, true),
        (GenKind::Impersonate, true),
        (GenKind::Summary, false),
        (GenKind::Text, false),
        (GenKind::Unknown, false),
    ] {
        assert_eq!(kind.is_reply(), reply, "{kind:?}");
    }
}

/// Installs `id` for the local user, turned on with these permissions.
async fn extension(g: &Gen, id: &'static str, needs: &'static [&'static str]) {
    let me = g.me;
    g.h.store
        .write(Durability::Full, move |c| {
            let new = rt_store::extensions::NewExtension {
                id: id.into(),
                name: id.to_uppercase(),
                version: "1.0.0".into(),
                description: String::new(),
                author: String::new(),
                needs: needs.iter().map(|n| n.to_string()).collect(),
                code: "export default () => {};".into(),
                server: None,
                every_minutes: None,
                st: None,
            };
            let (e, _) = rt_store::extensions::install(c, me, &new, 0)?;
            rt_store::extensions::set_enabled(c, me, id, true, &e.needs, 0)
        })
        .await
        .unwrap();
}

async fn call(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&g.h.app, post_local(path, body)).await;
    (s, j)
}

fn question(op: &str) -> Value {
    json!({"op_id": op, "label": "Topics", "messages": [{"role": "user", "content": "Topics?"}]})
}

#[tokio::test]
async fn an_extension_asks_the_model_and_sees_only_its_own_jobs() {
    let g = setup(&["One", " two"], 1).await;
    extension(&g, "memo", &["generate"]).await;
    extension(&g, "other", &["generate"]).await;
    let core = ask(&g, "op-text-x001", json!({})).await;

    let (s, j) = call(&g, "/api/ext/memo/generate", question("op-ext-g001")).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(
        (&j["owner"], &j["label"]),
        (&json!("ext:memo"), &json!("MEMO: Topics"))
    );
    let (_, again) = call(&g, "/api/ext/memo/generate", question("op-ext-g001")).await;
    assert_eq!(again["id"], j["id"], "a retry asks once");
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["output"], "One two");

    let list = |ext: &str| get(&format!("/api/ext/{ext}/generations"), None);
    let (_, _, j) = send(&g.h.app, list("memo")).await;
    assert_eq!(j.as_array().unwrap().len(), 1, "{j}");
    let (_, _, j) = send(&g.h.app, list("other")).await;
    assert_eq!(j, json!([]));
    // Neither another extension's job nor one of the app itself.
    for (ext, job) in [("other", id), ("memo", core)] {
        let path = format!("/api/ext/{ext}/generations/{job}");
        assert_eq!(
            send(&g.h.app, get(&path, None)).await.0,
            StatusCode::NOT_FOUND
        );
        for act in ["cancel", "used"] {
            let op = json!({"op_id": format!("op-ext-{act}-{job}")});
            assert_eq!(
                call(&g, &format!("{path}/{act}"), op).await.0,
                StatusCode::NOT_FOUND
            );
        }
    }
    let used = format!("/api/ext/memo/generations/{id}/used");
    assert_eq!(
        call(&g, &used, json!({"op_id": "op-ext-g002"})).await.0,
        StatusCode::OK
    );
    let (_, _, j) = send(&g.h.app, list("memo")).await;
    assert_eq!(j, json!([]));
}

#[tokio::test]
async fn an_extension_does_only_what_it_was_granted() {
    let g = setup(&["One"], 1).await;
    extension(&g, "memo", &["generate"]).await;
    let m = g.say("op-say-x001", "secret").await;
    let mut about_chat = question("op-ext-p001");
    about_chat["chat_id"] = json!(g.chat);
    about_chat["context"] = json!("chat");
    let send_body = json!({"op_id": "op-ext-p002", "text": "x"});
    let edit = json!({"op_id": "op-ext-p003", "base_rev": m["rev"], "text": "x"});
    let value = json!({"op_id": "op-ext-p004", "key": "k", "value": 1, "base_rev": 0});
    let mut refused = vec![
        // The answer could repeat the chat, so it takes chat:read too.
        call(&g, "/api/ext/memo/generate", about_chat).await,
        call(
            &g,
            &format!("/api/ext/memo/chats/{}/messages", g.chat),
            send_body,
        )
        .await,
        call(
            &g,
            &format!("/api/ext/memo/messages/{}/edit", m["id"]),
            edit,
        )
        .await,
        call(&g, "/api/ext/memo/state", value).await,
    ];
    let history = get(&format!("/api/ext/memo/chats/{}/history", g.chat), None);
    let (s, _, j) = send(&g.h.app, history).await;
    refused.push((s, j));
    for (s, j) in refused {
        assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
        assert_eq!(j["error"], "extension_refused");
        assert_eq!(j["details"]["variant"], "not_granted");
    }
    assert_eq!(g.texts().await.last().unwrap(), "secret");

    extension(&g, "writer", &["chat:read", "chat:write"]).await;
    let path = format!("/api/ext/writer/chats/{}/messages", g.chat);
    let body = json!({"op_id": "op-ext-p005", "text": "from it", "send_as": "narrator"});
    let (s, j) = call(&g, &path, body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, again) = call(&g, &path, body).await;
    assert_eq!(again["replayed"], true);
    assert_eq!(again["message"], j["message"], "a retry sends once");
    let path = format!("/api/ext/writer/messages/{}/edit", m["id"]);
    let edit = |op: &str, rev: &Value| json!({"op_id": op, "base_rev": rev, "text": "edited"});
    let (s, _) = call(&g, &path, edit("op-ext-p006", &m["rev"])).await;
    assert_eq!(s, StatusCode::OK);
    let (s, j) = call(&g, &path, edit("op-ext-p007", &m["rev"])).await;
    assert_eq!((s, &j["error"]), (StatusCode::CONFLICT, &json!("conflict")));
    let texts = g.texts().await;
    assert_eq!(texts[texts.len() - 2..], ["edited", "from it"]);
}

#[tokio::test]
async fn an_extension_cannot_fill_the_queue() {
    let g = setup(&["One", " two", " three", " four"], 400).await;
    extension(&g, "memo", &["generate"]).await;
    let mut ids = Vec::new();
    for i in 0..crate::ext_calls::MAX_JOBS {
        let (s, j) = call(
            &g,
            "/api/ext/memo/generate",
            question(&format!("op-ext-q00{i}")),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        ids.push(j["id"].as_i64().unwrap());
    }
    let (s, j) = call(&g, "/api/ext/memo/generate", question("op-ext-q100")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{j}");
    assert_eq!(j["details"]["variant"], "too_many_jobs");
    let path = format!("/api/ext/memo/generations/{}/cancel", ids.pop().unwrap());
    assert_eq!(
        call(&g, &path, json!({"op_id": "op-ext-q101"})).await.0,
        StatusCode::OK
    );
    // The refused request was not recorded, so the same one can go through now.
    let (s, j) = call(&g, "/api/ext/memo/generate", question("op-ext-q100")).await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

#[tokio::test]
async fn a_jobs_context_keeps_the_built_in_order_under_a_chat_preset() {
    let g = setup(&["Ok."], 1).await;
    let context = json!({"chat_id": g.chat, "context": "chat"});
    let first = ask(&g, "op-text-0001", context.clone()).await;
    g.finished(first).await;
    g.use_story(json!({"prompts": [{"identifier": "main", "content": "MARKER"}]}))
        .await;
    let second = ask(&g, "op-text-0002", context).await;
    g.finished(second).await;
    let sent = g.fake.requests();
    assert!(!sent[0]["prompt"].as_str().unwrap().is_empty());
    assert_eq!(sent[0]["prompt"], sent[1]["prompt"]);
}
