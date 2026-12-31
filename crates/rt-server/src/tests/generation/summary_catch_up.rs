// SPDX-License-Identifier: AGPL-3.0-or-later

//! Summary catch-up (MEM-05): a chat longer than one request is summarized
//! in ordered chunks, each building on the text of the one before; replies
//! go first between chunks, cancel and failures keep the finished chunks,
//! and a restart repeats none of them.

use rt_store::generations::{self as gens, BACKGROUND_PRIORITY};

use super::*;

async fn post(g: &Gen, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(&format!("/api/chats/{}/summary{path}", g.chat), body),
    )
    .await;
    (s, j)
}

async fn set_chat_setting(g: &Gen, op: &str, key: &str, value: Value) {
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

async fn catch_up(g: &Gen, op: &str, base: i64) -> (StatusCode, Value) {
    post(
        g,
        "/generate",
        json!({"op_id": op, "base_rev": base, "catch_up": true}),
    )
    .await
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

/// Waits until the catch-up has stopped with a draft to review.
async fn settled(g: &Gen) -> Value {
    for _ in 0..1500 {
        let d = draft(g).await;
        if d["draft"] == "open" {
            return d;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the catch-up never left a draft: {}", draft(g).await);
}

/// The chat's summary jobs, oldest first, from one snapshot: the server
/// changes two jobs in one write, and separate reads can see half of it.
async fn summary_jobs(g: &Gen) -> Vec<gens::GenView> {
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

/// Prompts the model got for summary jobs, in order.
fn summary_prompts(g: &Gen) -> Vec<String> {
    g.fake
        .requests()
        .iter()
        .filter_map(|r| r["prompt"].as_str().map(str::to_string))
        .filter(|p| p.contains("running summary"))
        .collect()
}

/// A chat too long for one summary request: a small context and eight
/// long messages. Returns their ids.
async fn long_chat(g: &Gen, tag: &str) -> Vec<i64> {
    set_chat_setting(g, &format!("{tag}-ctx"), "context_length", json!(400)).await;
    set_chat_setting(g, &format!("{tag}-max"), "summary_max_tokens", json!(50)).await;
    let mut ids = Vec::new();
    for i in 0..8 {
        let text = format!("message {i} {}", "and the road went on ".repeat(8));
        ids.push(
            g.say(&format!("{tag}-say-{i}"), &text).await["id"]
                .as_i64()
                .unwrap(),
        );
    }
    ids
}

async fn cancel(g: &Gen, op: &str, id: i64) {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/generations/{id}/cancel"),
            json!({"op_id": op}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

/// Waits until the chat has a second summary job and it is running.
async fn second_chunk_running(g: &Gen) -> gens::GenView {
    for _ in 0..1500 {
        let jobs = summary_jobs(g).await;
        if let Some(j) = jobs.get(1)
            && j.status == "running"
        {
            return j.clone();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no second chunk ran: {:?}", summary_jobs(g).await);
}

fn slow_tokens() -> Vec<String> {
    (0..20).map(|i| format!("w{i} ")).collect()
}

#[tokio::test]
async fn a_long_chat_is_summarized_in_ordered_chunks_with_one_draft() {
    let g = setup(&["Part."], 1).await;
    let ids = long_chat(&g, "op-cu1").await;
    let last = *ids.last().unwrap();
    // A summary written by hand covers the greeting; the catch-up builds on
    // it and keeps it in the versions.
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    let (s, j) = post(
        &g,
        "",
        json!({"op_id": "op-cu1-hand", "base_rev": 0, "content": "Earlier: hello.", "last_message_id": greeting}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (s, j) = catch_up(&g, "op-cu1-gen", 0).await;
    assert_eq!(s, StatusCode::CONFLICT, "a stale summary revision: {j}");
    let (s, first) = catch_up(&g, "op-cu1-gen-2", 1).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(
        first["catch_up"],
        json!({"chunk": 1, "done": 0, "total": 8})
    );
    // A retried request attaches to the same run.
    let (s, again) = catch_up(&g, "op-cu1-gen-2", 1).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again["id"], first["id"]);

    let fin = settled(&g).await;
    let jobs = summary_jobs(&g).await;
    assert!(jobs.len() >= 2, "{jobs:?}");
    assert_eq!(fin["id"].as_i64(), Some(jobs.last().unwrap().id));
    assert_eq!(fin["status"], "done", "{fin}");
    assert_eq!(fin["summary_to"].as_i64(), Some(last));
    assert_eq!(fin["summary_left"].as_i64(), Some(0));
    assert_eq!(
        fin["catch_up"],
        json!({"chunk": jobs.len(), "done": 8, "total": 8})
    );
    let mut done = 0;
    for (i, j) in jobs.iter().enumerate() {
        assert_eq!(j.status, "done", "{j:?}");
        let c = j.catch_up.unwrap();
        assert_eq!(c.chunk, i as i64 + 1);
        assert!(c.done > done, "every chunk covers more: {jobs:?}");
        done = c.done;
        // Only the user's own request runs at reply priority.
        let want = if i == 0 { 0 } else { BACKGROUND_PRIORITY };
        assert_eq!(j.priority, want);
        if i + 1 < jobs.len() {
            assert_eq!(j.draft, None, "only the last chunk opens a draft");
        }
    }

    let prompts = summary_prompts(&g);
    assert_eq!(prompts.len(), jobs.len());
    assert!(
        prompts[0].contains("Summary so far:\nEarlier: hello."),
        "{}",
        prompts[0]
    );
    for p in &prompts[1..] {
        assert!(p.contains("Summary so far:\nPart."), "{p}");
        assert!(!p.contains("Earlier: hello."), "{p}");
    }
    // In order, and no message is sent twice.
    for i in 0..8 {
        let at: Vec<usize> = prompts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.contains(&format!("message {i} ")))
            .map(|(n, _)| n)
            .collect();
        assert_eq!(at.len(), 1, "message {i} in chunks {at:?}");
    }

    let (s, saved) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-cu1-acc", "generation_id": fin["id"], "base_rev": 1}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (saved["rev"].as_i64(), saved["last_message_id"].as_i64()),
        (Some(2), Some(last))
    );
    let (_, _, v) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary/versions", g.chat), None),
    )
    .await;
    assert_eq!(
        v.as_array().unwrap().len(),
        2,
        "the summary before stays: {v}"
    );
}

#[tokio::test]
async fn cancel_keeps_the_finished_chunks_and_the_next_run_resumes() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    let ids = long_chat(&g, "op-cu2").await;
    let (s, j) = catch_up(&g, "op-cu2-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let second = second_chunk_running(&g).await;
    cancel(&g, "op-cu2-cancel", second.id).await;
    let d = settled(&g).await;
    let jobs = summary_jobs(&g).await;
    let first = &jobs[0];
    assert_eq!(d["id"].as_i64(), Some(first.id), "{d}");
    assert_eq!(d["status"], "done");
    assert_eq!(d["output"].as_str().unwrap(), tokens.concat().trim_end());
    let c = first.catch_up.unwrap();
    assert!(c.done > 0 && c.done < c.total, "{c:?}");
    let stopped = jobs.iter().find(|j| j.id == second.id).unwrap();
    assert_eq!(stopped.status, "cancelled");
    assert_eq!(
        stopped.draft, None,
        "the unfinished chunk's text is dropped"
    );
    assert_eq!(jobs.len(), 2, "nothing more was queued");

    let (s, saved) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-cu2-acc", "generation_id": first.id, "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["last_message_id"].as_i64(), first.summary_to);

    // The next run starts after the last finished chunk.
    let seen = summary_prompts(&g).len();
    let (s, j) = catch_up(&g, "op-cu2-gen-2", 1).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["catch_up"]["total"].as_i64(), Some(c.total - c.done));
    settled(&g).await;
    let prompts = summary_prompts(&g);
    let resumed = &prompts[seen];
    let next = ids
        .iter()
        .position(|id| Some(*id) == first.summary_to)
        .unwrap()
        + 1;
    assert!(resumed.contains(&format!("message {next} ")), "{resumed}");
    assert!(!resumed.contains("message 0 "), "{resumed}");
}

#[tokio::test]
async fn a_reply_goes_before_the_next_chunk() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    long_chat(&g, "op-cu3").await;
    let (s, j) = catch_up(&g, "op-cu3-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let first = j["id"].as_i64().unwrap();
    g.wait(first, |j| j["status"] == "running").await;

    let (s, reply) = g.generate("op-cu3-reply", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    let r = g.finished(reply["id"].as_i64().unwrap()).await;
    assert_eq!(r["status"], "done", "{r}");
    settled(&g).await;

    // The model saw the first chunk, then the reply, then the rest.
    let order: Vec<bool> = g
        .fake
        .requests()
        .iter()
        .map(|r| {
            r["prompt"]
                .as_str()
                .unwrap_or("")
                .contains("running summary")
        })
        .collect();
    let reply_at = order.iter().position(|s| !s).unwrap();
    assert!(order[..reply_at].iter().all(|s| *s), "{order:?}");
    assert_eq!(reply_at, 1, "the reply ran right after chunk 1: {order:?}");
    assert!(
        order.len() > 2 && order[2..].iter().all(|s| *s),
        "{order:?}"
    );
}

#[tokio::test]
async fn a_summary_changed_mid_run_stops_at_the_last_finished_chunk() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    let ids = long_chat(&g, "op-cu4").await;
    let (_, j) = catch_up(&g, "op-cu4-gen", 0).await;
    let first = j["id"].as_i64().unwrap();
    g.wait(first, |j| j["status"] == "running").await;
    // Another tab saves a summary by hand while chunk 1 is written.
    let (s, j) = post(
        &g,
        "",
        json!({"op_id": "op-cu4-hand", "base_rev": 0, "content": "Mine.", "last_message_id": ids[0]}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let d = settled(&g).await;
    assert_eq!(d["id"].as_i64(), Some(first), "{d}");
    assert!(
        d["error"]
            .as_str()
            .unwrap_or("")
            .contains("changed while the catch-up ran"),
        "{d}"
    );
    let jobs = summary_jobs(&g).await;
    assert_eq!(jobs.len(), 2, "{jobs:?}");
    assert_eq!(jobs[1].status, "error");
    // Accepting from the revision the run started with is a conflict.
    let (s, j) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-cu4-acc", "generation_id": first, "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
}

#[tokio::test]
async fn a_restart_resumes_after_the_last_finished_chunk() {
    use rt_store::generations::{Draft, End, Enqueue, GenKind};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let me = local_user_id(&store).await;
    let character = add_character(&store, me).await;
    let (first, second) = store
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
            let chat = rt_store::conversation::create_chat(tx, me, character, None)?;
            let head = rt_store::memory::pending(tx, me, chat.chat_id, None)?.to;
            let g = gens::enqueue(
                tx,
                me,
                &Enqueue {
                    chat_id: Some(chat.chat_id),
                    kind: GenKind::Summary,
                    target: None,
                    connection_id: conn.id,
                    request: json!({"summary_to": head, "summary_catch_up": true,
                        "summary_catch_up_total": 3, "summary_catch_up_rev": 0,
                        "summary_chunk": 1, "summary_done": 0}),
                    priority: 0,
                    revise: None,
                    owner: "core:summary".into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?;
            gens::start(tx, g.id, None, None)?;
            let read = rt_store::memory::branch_now(tx, chat.chat_id, head)?.read(head, None, None);
            gens::set_summary_range(tx, g.id, head, 2, 0, &read)?;
            gens::finish(tx, g.id, End::Done, "Part one.", None)?;
            // The hand-over happened in the same write.
            let next = gens::summary_job(tx, me, chat.chat_id)?.unwrap();
            assert_ne!(next.id, g.id);
            gens::start(tx, next.id, None, None)?;
            gens::set_summary_range(tx, next.id, head, 1, 0, &read)?;
            gens::flush(tx, next.id, "Part one and")?;
            Ok((g.id, next.id))
        })
        .await
        .unwrap();
    let users = store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    assert_eq!(users, vec![me]);
    let (a, b) = store
        .read(move |c| Ok((gens::get(c, me, first)?, gens::get(c, me, second)?)))
        .await
        .unwrap();
    assert_eq!(
        (a.status.as_str(), a.output.as_str(), a.draft),
        ("done", "Part one.", None)
    );
    assert_eq!(b.status, "queued", "the unfinished chunk runs again");
    assert_eq!(b.output, "");
    assert_eq!(b.request["summary_from"].as_i64(), Some(first));
    assert_eq!(b.priority, BACKGROUND_PRIORITY);
    let c = b.catch_up.unwrap();
    assert_eq!((c.chunk, c.done, c.total), (2, 1, 3));

    // Stopping it now opens the finished chunk for review.
    let a = store
        .write(Durability::Full, move |tx| {
            gens::finish(tx, second, End::Cancelled, "", None)?;
            gens::get(tx, me, first)
        })
        .await
        .unwrap();
    assert_eq!(a.draft, Some(Draft::Open));
    assert_eq!(a.catch_up.unwrap().done, 1);
}

#[tokio::test]
async fn stop_on_a_chunk_that_handed_over_stops_the_run() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    long_chat(&g, "op-cu5").await;
    let (_, j) = catch_up(&g, "op-cu5-gen", 0).await;
    let first = j["id"].as_i64().unwrap();
    let second = second_chunk_running(&g).await;
    // A tab that still shows chunk 1 presses Stop.
    cancel(&g, "op-cu5-cancel", first).await;
    let d = settled(&g).await;
    assert_eq!(d["id"].as_i64(), Some(first), "{d}");
    assert_eq!(g.job(second.id).await["status"], "cancelled");
}

/// #916: the route looked for the next chunk before there was one, and the
/// chunk was over when it asked the store, so that step is called here.
#[tokio::test]
async fn a_stop_that_arrived_before_the_hand_over_stops_the_run() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    long_chat(&g, "op-cu6").await;
    let (_, j) = catch_up(&g, "op-cu6-gen", 0).await;
    let first = j["id"].as_i64().unwrap();
    let second = second_chunk_running(&g).await;

    let headers = axum::http::HeaderMap::new();
    let op_id = "op-cu6-cancel".to_string();
    let answer = crate::generate::cancel_waiting(&g.h.state, g.me, &headers, op_id, first).await;
    assert_eq!(answer.unwrap().0["id"].as_i64(), Some(second.id));
    let d = settled(&g).await;
    assert_eq!(d["id"].as_i64(), Some(first), "{d}");
    assert_eq!(g.job(second.id).await["status"], "cancelled");
    assert_eq!(summary_jobs(&g).await.len(), 2, "nothing more was queued");
}

/// #1037: the first stop ends the waiting chunk, so the retry no longer
/// finds it. It is still the same operation.
#[tokio::test]
async fn a_retried_stop_on_a_chunk_that_handed_over_gets_the_first_answer() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    long_chat(&g, "op-cu10").await;
    let (_, j) = catch_up(&g, "op-cu10-gen", 0).await;
    let first = j["id"].as_i64().unwrap();
    g.wait(first, |j| j["status"] == "running").await;
    // The reply goes first, so the second chunk waits behind it.
    let (s, reply) = g.generate("op-cu10-reply", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{reply}");
    let reply = reply["id"].as_i64().unwrap();
    g.wait(reply, |j| j["status"] == "running").await;
    let second = summary_jobs(&g).await[1].clone();
    assert_eq!(second.status, "queued");

    let path = format!("/api/generations/{first}/cancel");
    let stop = || post_local(&path, json!({"op_id": "op-cu10-stop"}));
    let (s, _, answer) = send(&g.h.app, stop()).await;
    assert_eq!(s, StatusCode::OK, "{answer}");
    assert_eq!(answer["id"].as_i64(), Some(second.id), "{answer}");
    assert_eq!(answer["status"], "cancelled", "{answer}");

    let (s, _, again) = send(&g.h.app, stop()).await;
    assert_eq!(s, StatusCode::OK, "{again}");
    assert_eq!(again, answer);
    assert_eq!(g.finished(reply).await["status"], "done");
}

/// #819: an empty later chunk fails, and what was finished stays to review.
#[tokio::test]
async fn an_empty_later_chunk_keeps_the_finished_ones() {
    let fake = FakeKobold::start_script(
        &[&["The road", " began."], &[" "]],
        Duration::from_millis(1),
    )
    .await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;
    long_chat(&g, "op-cu-empty").await;
    let (s, j) = catch_up(&g, "op-cu-empty-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let mut jobs = summary_jobs(&g).await;
    for _ in 0..1500 {
        if jobs.get(1).is_some_and(|j| j.status == "error") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        jobs = summary_jobs(&g).await;
    }
    assert_eq!(jobs.len(), 2, "nothing more was queued");
    assert_eq!(jobs[1].status, "error");
    assert_eq!(jobs[1].draft, None);
    assert_eq!(jobs[0].draft, Some(gens::Draft::Open));
    assert_eq!(jobs[0].output, "The road began.");
    let d = draft(&g).await;
    assert!(d["error"].as_str().unwrap().contains("accept it"), "{d}");
}

/// #961: the last chunk reads the text of the ones before, not their
/// messages, so what changed since those were read counts too.
#[tokio::test]
async fn a_message_an_earlier_chunk_read_marks_the_summary_when_it_changed() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    for (n, change) in ["nothing", "during chunk 1", "during chunk 2"]
        .iter()
        .enumerate()
    {
        let g = setup(&tokens, 15).await;
        let ids = long_chat(&g, "op-cu9").await;
        let (_, j) = catch_up(&g, "op-cu9-gen", 0).await;
        let first = j["id"].as_i64().unwrap();
        g.wait(first, |j| j["status"] == "running").await;
        if n == 2 {
            second_chunk_running(&g).await;
        }
        if n > 0 {
            let rev = g.message(ids[0]).await["rev"].clone();
            let path = format!("/api/messages/{}/edit", ids[0]);
            let body = json!({"op_id": "op-cu9-edit", "base_rev": rev, "text": "Changed."});
            let (s, _, j) = send(&g.h.app, post_local(&path, body)).await;
            assert_eq!(s, StatusCode::OK, "{j}");
        }
        let d = settled(&g).await;
        assert!(d["catch_up"]["chunk"].as_i64() > Some(1), "{d}");
        let body = json!({"op_id": "op-cu9-acc", "generation_id": d["id"], "base_rev": 0});
        let (s, saved) = post(&g, "/draft/accept", body).await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        assert_eq!(saved["stale"], n > 0, "{change}");
    }
}

/// The run builds on a summary that tells of a message hidden since. An edit
/// of that one during the first chunk still counts at the end.
#[tokio::test]
async fn a_hidden_message_the_older_summary_tells_of_marks_a_catch_up() {
    let tokens = slow_tokens();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 15).await;
    let ids = long_chat(&g, "op-cua").await;
    let body = json!({"op_id": "op-cua-hand", "base_rev": 0, "content": "Earlier.",
        "last_message_id": ids[0]});
    let (s, j) = post(&g, "", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let change = async |op: &str, field: &str, value: Value| {
        let rev = g.message(ids[0]).await["rev"].clone();
        let path = format!("/api/messages/{}/edit", ids[0]);
        let body = json!({"op_id": op, "base_rev": rev, field: value});
        let (s, _, j) = send(&g.h.app, post_local(&path, body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
    };
    change("op-cua-hide", "hidden", json!(true)).await;
    let (_, j) = catch_up(&g, "op-cua-gen", 1).await;
    let first = j["id"].as_i64().unwrap();
    g.wait(first, |j| j["status"] == "running").await;
    change("op-cua-edit", "text", json!("Changed.")).await;
    let d = settled(&g).await;
    assert!(d["catch_up"]["chunk"].as_i64() > Some(1), "{d}");
    let body = json!({"op_id": "op-cua-acc", "generation_id": d["id"], "base_rev": 1});
    let (s, saved) = post(&g, "/draft/accept", body).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["stale"], true, "{saved}");
}

/// #993: no part builds on one that lacks its end.
#[tokio::test]
async fn a_cut_off_first_chunk_stops_the_run_and_waits_for_review() {
    let long = ["word "; 60];
    let g = setup(&long, 1).await;
    long_chat(&g, "op-cut1").await;
    let (s, j) = catch_up(&g, "op-cut1-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let first = j["id"].as_i64().unwrap();
    g.finished(first).await;
    let jobs = summary_jobs(&g).await;
    assert_eq!(jobs.len(), 1, "nothing more was queued");
    let d = draft(&g).await;
    assert_eq!(
        (&d["id"], &d["draft"], &d["cut"]),
        (&json!(first), &json!("open"), &json!(true)),
        "{d}"
    );
    assert!(d["summary_left"].as_i64() > Some(0), "{d}");
}

/// #993: a whole text of fewer messages beats one that lacks its end.
#[tokio::test]
async fn a_cut_off_later_chunk_keeps_the_finished_ones() {
    let long = ["word "; 60];
    let fake =
        FakeKobold::start_script(&[&["The road", " began."], &long], Duration::from_millis(1))
            .await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;
    long_chat(&g, "op-cut2").await;
    let (s, j) = catch_up(&g, "op-cut2-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let first = j["id"].as_i64().unwrap();

    let d = settled(&g).await;
    assert_eq!(d["id"].as_i64(), Some(first), "{d}");
    assert_eq!(
        (&d["output"], &d["cut"]),
        (&json!("The road began."), &json!(false))
    );
    assert!(
        d["error"]
            .as_str()
            .unwrap_or("")
            .contains("longest summary"),
        "{d}"
    );
    let jobs = summary_jobs(&g).await;
    assert_eq!(jobs.len(), 2, "nothing more was queued");
    assert_eq!((jobs[1].status.as_str(), jobs[1].draft), ("error", None));
}

/// #1004: the error of a later chunk says that the finished part waits, so
/// it goes away with that part's draft, accepted or discarded.
#[tokio::test]
async fn a_failed_later_chunk_is_not_shown_once_the_finished_part_was_reviewed() {
    for (tag, verb) in [("op-rev-a", "accept"), ("op-rev-d", "discard")] {
        let fake = FakeKobold::start_script(
            &[&["The road", " began."], &[" "]],
            Duration::from_millis(1),
        )
        .await;
        let url = fake.url();
        let g = setup_at(fake, &url, json!({})).await;
        long_chat(&g, tag).await;
        let (s, j) = catch_up(&g, &format!("{tag}-gen"), 0).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let d = settled(&g).await;
        assert_eq!(summary_jobs(&g).await[1].status, "error");

        let (s, j) = post(
            &g,
            &format!("/draft/{verb}"),
            json!({"op_id": format!("{tag}-{verb}"), "generation_id": d["id"], "base_rev": 0}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(draft(&g).await, Value::Null, "{verb}: nothing waits");
    }
}

/// A new run that fails at its first part still says so after an earlier
/// one was reviewed.
#[tokio::test]
async fn a_new_failure_after_a_reviewed_part_is_shown() {
    let fake = FakeKobold::start_script(
        &[&["The road", " began."], &[" "], &[" "]],
        Duration::from_millis(1),
    )
    .await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;
    long_chat(&g, "op-new").await;
    let (s, j) = catch_up(&g, "op-new-gen", 0).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let d = settled(&g).await;
    let (s, j) = post(
        &g,
        "/draft/accept",
        json!({"op_id": "op-new-accept", "generation_id": d["id"], "base_rev": 0}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, j) = catch_up(&g, "op-new-again", j["rev"].as_i64().unwrap()).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();

    for _ in 0..1500 {
        let d = draft(&g).await;
        if d["status"] == "error" {
            assert_eq!(d["id"].as_i64(), Some(id), "{d}");
            assert!(!d["error"].as_str().unwrap().contains("accept it"), "{d}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the failure never showed: {}", draft(&g).await);
}
