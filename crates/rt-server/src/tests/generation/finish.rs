// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finishing cut-off sentences (#491) against the stand-in KoboldCpp, which
//! honours `max_length` and reports `finish_reason` like the real one.

use super::*;

/// Four tokens, cut off mid-sentence at a limit of 4.
const CUT: &[&str] = &["She", " opened", " the", " door"];
/// The continuation: ends a sentence after two tokens, then keeps going.
const MORE: &[&str] = &[" and", " left.", " Then", " she", " sang."];

async fn scripted(replies: &[&[&str]], delay_ms: u64) -> Gen {
    let fake = FakeKobold::start_script(replies, Duration::from_millis(delay_ms)).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

async fn settings(g: &Gen, op: &str, scope: &str, values: Value) {
    let changes: Vec<Value> = values
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| json!({"scope": scope, "key": k, "value": v, "base_rev": 0}))
        .collect();
    let (s, _, j) = send(
        &g.h.app,
        post_local("/api/settings", json!({"op_id": op, "changes": changes})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn turn_on(g: &Gen, op: &str) {
    settings(
        g,
        op,
        "user",
        json!({"max_tokens": 4, "finish_sentences": true}),
    )
    .await;
}

async fn reply(g: &Gen, op: &str, kind: &str) -> Value {
    let (s, j) = g.generate(op, json!({"kind": kind})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.finished(j["id"].as_i64().unwrap()).await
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

#[tokio::test]
async fn a_cut_off_reply_is_finished_to_a_sentence_end_from_the_same_prefix() {
    let g = scripted(&[CUT, MORE], 1).await;
    turn_on(&g, "op-fs-set-01").await;
    let done = reply(&g, "op-fs-gen-01", "new").await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "She opened the door and left.");
    assert_eq!(done["auto_finish"]["finish"], "sentence", "{done}");
    assert_eq!(done["auto_finish"]["budget"], 40);
    assert_eq!(done["auto_finish"]["tokens"], 3);
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["parts"][0]["content"], "She opened the door and left.");
    assert_eq!(msg["status"], "complete");

    // The continuation reuses the prompt byte for byte, so the backend's
    // cache is hit, and only the budget changes.
    let sent = g.fake.requests();
    assert_eq!(sent.len(), 2);
    let first = sent[0]["prompt"].as_str().unwrap();
    assert_eq!(
        sent[1]["prompt"].as_str().unwrap(),
        format!("{first}She opened the door")
    );
    assert_eq!(sent[0]["max_length"], 4);
    assert_eq!(sent[1]["max_length"], 40);
    assert_eq!(sent[1]["stop_sequence"], sent[0]["stop_sequence"]);
    assert_eq!(sent[1]["genkey"], sent[0]["genkey"]);

    // Retrying the request with the same op_id runs nothing again.
    let (_, again) = g.generate("op-fs-gen-01", json!({"kind": "new"})).await;
    assert_eq!(again["id"], done["id"]);
    assert_eq!(g.fake.requests().len(), 2);
    assert_eq!(
        g.texts().await.last().unwrap(),
        "She opened the door and left."
    );
}

#[tokio::test]
async fn off_by_default_and_skipped_when_the_model_stopped_itself() {
    // Off: the cut reply stays as it is.
    let g = scripted(&[CUT, MORE], 1).await;
    settings(&g, "op-fs-set-02", "user", json!({"max_tokens": 4})).await;
    let done = reply(&g, "op-fs-gen-02", "new").await;
    assert_eq!(done["output"], "She opened the door");
    assert!(done["auto_finish"].is_null());
    assert_eq!(g.fake.requests().len(), 1);

    // On, but the model stopped on its own (EOS or a stop sequence).
    let g = scripted(&[&["She", " waved"], MORE], 1).await;
    turn_on(&g, "op-fs-set-03").await;
    let done = reply(&g, "op-fs-gen-03", "new").await;
    assert_eq!(done["output"], "She waved");
    assert_eq!(g.fake.requests().len(), 1);

    // On, cut by the limit, but it already ends a sentence.
    let g = scripted(&[&["She", " left", ".", "\""], MORE], 1).await;
    turn_on(&g, "op-fs-set-04").await;
    let done = reply(&g, "op-fs-gen-04", "new").await;
    assert_eq!(done["output"], "She left.\"");
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn a_cancelled_reply_is_not_finished() {
    let long: Vec<String> = (0..200).map(|i| format!(" w{i}")).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let g = scripted(&[&long, MORE], 20).await;
    settings(
        &g,
        "op-fs-set-05",
        "user",
        json!({"max_tokens": 100, "finish_sentences": true}),
    )
    .await;
    let (_, j) = g.generate("op-fs-gen-05", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    cancel(&g, "op-fs-can-05", id).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled");
    assert!(done["auto_finish"].is_null());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(g.fake.requests().len(), 1);
}

#[tokio::test]
async fn cancel_during_the_continuation_keeps_the_text_and_aborts() {
    let slow: Vec<String> = (0..200).map(|i| format!(" w{i}")).collect();
    let slow: Vec<&str> = slow.iter().map(String::as_str).collect();
    let g = scripted(&[CUT, &slow], 30).await;
    settings(
        &g,
        "op-fs-set-06",
        "user",
        json!({"max_tokens": 4, "finish_sentences": true, "finish_sentences_tokens": 100}),
    )
    .await;
    let (_, j) = g.generate("op-fs-gen-06", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| {
        j["output"]
            .as_str()
            .is_some_and(|o| o.starts_with("She opened the door w"))
    })
    .await;
    cancel(&g, "op-fs-can-06", id).await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled", "{done}");
    let out = done["output"].as_str().unwrap();
    assert!(out.starts_with("She opened the door w0"), "{out}");
    assert!(!out.contains("w199"));
    assert_eq!(done["auto_finish"]["finish"], "cancelled");
    let msg = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(msg["parts"][0]["content"], out);
    for _ in 0..100 {
        if !g.fake.aborted().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(g.fake.aborted(), [format!("rustytavern-{id}")]);
}

#[tokio::test]
async fn the_budget_caps_the_continuation_and_it_never_loops() {
    let words: Vec<String> = (0..50).map(|i| format!(" w{i}")).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let g = scripted(&[CUT, &words], 1).await;
    settings(
        &g,
        "op-fs-set-07",
        "user",
        json!({"max_tokens": 4, "finish_sentences": true, "finish_sentences_tokens": 3}),
    )
    .await;
    let done = reply(&g, "op-fs-gen-07", "new").await;
    // The setting's floor is 10 tokens.
    assert_eq!(g.fake.requests()[1]["max_length"], 10);
    let tail: String = words[..10].concat();
    assert_eq!(done["output"], format!("She opened the door{tail}"));
    assert_eq!(done["auto_finish"]["finish"], "length");
    assert_eq!(done["auto_finish"]["tokens"], 10);
    assert_eq!(g.fake.requests().len(), 2);
}

#[tokio::test]
async fn regenerate_appends_to_the_active_swipe_with_one_revision_bump() {
    // First swipe without finishing, second with it, so the message
    // revisions each one adds can be compared.
    let g = scripted(&[CUT, CUT, MORE], 1).await;
    settings(&g, "op-fs-set-08", "user", json!({"max_tokens": 4})).await;
    let chat = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None))
        .await
        .2;
    let rev0 = chat["messages"][0]["rev"].as_i64().unwrap();
    let plain = reply(&g, "op-fs-gen-08", "swipe").await;
    let id = plain["message_id"].as_i64().unwrap();
    let rev1 = g.message(id).await["rev"].as_i64().unwrap();

    settings(
        &g,
        "op-fs-set-09",
        "user",
        json!({"finish_sentences": true}),
    )
    .await;
    let done = reply(&g, "op-fs-gen-09", "swipe").await;
    assert_eq!(done["status"], "done", "{done}");
    let msg = g.message(id).await;
    assert_eq!(msg["swipe_count"], 3);
    assert_eq!(msg["active_swipe"], 2);
    assert_eq!(msg["parts"][0]["content"], "She opened the door and left.");
    let rev2 = msg["rev"].as_i64().unwrap();
    assert_eq!(rev2 - rev1, rev1 - rev0, "same revisions with or without");
}

#[tokio::test]
async fn a_connection_can_turn_it_off_and_a_preset_on() {
    let g = scripted(&[CUT, CUT, MORE], 1).await;
    turn_on(&g, "op-fs-set-10").await;
    let conns = send(&g.h.app, get("/api/connections", None)).await.2;
    let cid = conns[0]["id"].as_i64().unwrap();
    settings(
        &g,
        "op-fs-set-11",
        &format!("connection:{cid}"),
        json!({"finish_sentences": false}),
    )
    .await;
    let done = reply(&g, "op-fs-gen-10", "new").await;
    assert_eq!(done["output"], "She opened the door");
    assert_eq!(g.fake.requests().len(), 1);

    // A preset sits under the connection, so it wins over it.
    let (_, _, p) = send(
        &g.h.app,
        post_local(
            "/api/presets",
            json!({"op_id": "op-fs-pre-01", "name": "Finish"}),
        ),
    )
    .await;
    let pid = p["id"].as_i64().unwrap();
    settings(
        &g,
        "op-fs-set-12",
        &format!("preset:{pid}"),
        json!({"finish_sentences": true, "finish_sentences_tokens": 20}),
    )
    .await;
    settings(&g, "op-fs-set-13", "user", json!({"preset": pid})).await;
    let done = reply(&g, "op-fs-gen-11", "swipe").await;
    assert_eq!(done["output"], "She opened the door and left.", "{done}");
    assert_eq!(g.fake.requests()[2]["max_length"], 20);
}

#[tokio::test]
async fn a_crash_during_the_continuation_leaves_the_message_intact() {
    use rt_store::generations as gens;
    let slow: Vec<String> = (0..200).map(|i| format!(" w{i}")).collect();
    let slow: Vec<&str> = slow.iter().map(String::as_str).collect();
    let g = scripted(&[CUT, &slow], 30).await;
    settings(
        &g,
        "op-fs-set-14",
        "user",
        json!({"max_tokens": 4, "finish_sentences": true, "finish_sentences_tokens": 100}),
    )
    .await;
    let (_, j) = g.generate("op-fs-gen-14", json!({"kind": "new"})).await;
    let id = j["id"].as_i64().unwrap();
    // Wait for a flush that holds continuation text.
    let seen = g
        .wait(id, |j| {
            j["output"]
                .as_str()
                .is_some_and(|o| o.starts_with("She opened the door w"))
        })
        .await;
    let flushed = seen["output"].as_str().unwrap().to_string();
    // The process dies here; on start, recovery runs before anything else.
    g.h.store
        .write(Durability::Full, |tx| gens::recover(tx))
        .await
        .unwrap();
    let (me, mid) = (g.me, seen["message_id"].as_i64().unwrap());
    let (job, msg) =
        g.h.store
            .read(move |c| {
                Ok((
                    gens::get(c, me, id)?,
                    rt_store::conversation::message(c, me, mid)?,
                ))
            })
            .await
            .unwrap();
    assert_eq!(job.status, "interrupted");
    assert_eq!(msg.status, "interrupted");
    assert!(
        msg.parts[0].content.starts_with(&flushed),
        "{:?} vs {flushed:?}",
        msg.parts[0].content
    );
    assert_eq!(
        job.auto_finish.map(|a| a.finish),
        Some("running".to_string())
    );
    // The old run, if still going, can no longer change the message.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = g.message(mid).await;
    assert_eq!(after["status"], "interrupted");
}
