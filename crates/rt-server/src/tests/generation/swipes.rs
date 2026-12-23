// SPDX-License-Identifier: AGPL-3.0-or-later

//! The swipe manager over HTTP (CHAT-10): writing an earlier reply again,
//! the overview, keeping one swipe and bringing the others back.

use super::*;

impl Gen {
    async fn swipe_op(&self, id: i64, what: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/messages/{id}/swipes/{what}");
        let (s, _, j) = send(&self.h.app, post_local(&path, body)).await;
        (s, j)
    }

    async fn overview(&self, id: i64) -> Value {
        let (s, _, j) = send(
            &self.h.app,
            get(&format!("/api/messages/{id}/swipes"), None),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }

    /// Queues a reply and returns its message id once it is done.
    async fn replied(&self, op: &str, body: Value) -> i64 {
        let (s, j) = self.generate(op, body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let done = self.finished(j["id"].as_i64().unwrap()).await;
        assert_eq!(done["status"], "done", "{done}");
        done["message_id"].as_i64().unwrap()
    }
}

fn previews(list: &Value) -> Vec<&str> {
    let all = list["swipes"].as_array().unwrap();
    all.iter().map(|s| s["preview"].as_str().unwrap()).collect()
}

async fn scripted(replies: &[&[&str]]) -> Gen {
    let fake = FakeKobold::start_script(replies, Duration::from_millis(1)).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

#[tokio::test]
async fn an_earlier_reply_is_written_again_from_the_history_before_it() {
    let g = scripted(&[&["Old gate."], &["Later reply."], &["New gate."]]).await;
    g.say("op-say-s0001", "Which gate?").await;
    let early = g.replied("op-gen-s0001", json!({"kind": "new"})).await;
    let after = g.say("op-say-s0002", "Afterwards text").await;
    g.replied("op-gen-s0002", json!({"kind": "new"})).await;
    // A summary that covers the later messages must not reach the prompt
    // either, and it no longer matches what it covers.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/summary", g.chat),
            json!({"op_id": "op-sum-s0001", "base_rev": 0, "content": "Spoiler summary",
                   "last_message_id": after["id"]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let body = json!({"kind": "swipe", "target": early});
    assert_eq!(g.replied("op-gen-s0003", body.clone()).await, early);
    let prompt = g.fake.requests()[2]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("Which gate?"), "{prompt}");
    for later in ["Old gate.", "Afterwards", "Later reply.", "Spoiler"] {
        assert!(!prompt.contains(later), "{later} is in: {prompt}");
    }
    assert_eq!(
        g.texts().await,
        [
            "Welcome.",
            "Which gate?",
            "New gate.",
            "Afterwards text",
            "Later reply."
        ]
    );
    let (_, _, sum) = send(
        &g.h.app,
        get(&format!("/api/chats/{}/summary", g.chat), None),
    )
    .await;
    assert!(sum.to_string().contains("\"stale\":true"), "{sum}");

    // A retry with the same op_id writes nothing more.
    g.generate("op-gen-s0003", body).await;
    assert_eq!(g.fake.requests().len(), 3);
    assert_eq!(
        previews(&g.overview(early).await),
        ["Old gate.", "New gate."]
    );

    // Going back to the first one keeps everything after it too, and a
    // branch can start there.
    let rev = g.message(early).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/messages/{early}/swipe"),
            json!({"op_id": "op-pick-s001", "base_rev": rev, "index": 0}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.texts().await.len(), 5);
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/head", g.chat),
            json!({"op_id": "op-head-s001", "message_id": early, "exact": true}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.say("op-say-s0003", "Another way").await;
    assert_eq!(
        g.texts().await,
        ["Welcome.", "Which gate?", "Old gate.", "Another way"]
    );
    assert_eq!(
        g.message(after["id"].as_i64().unwrap()).await["siblings"],
        2
    );
}

#[tokio::test]
async fn keep_only_one_swipe_retry_conflict_and_restore() {
    let g = scripted(&[&["one"], &["two"], &["three"]]).await;
    g.say("op-say-k0001", "Hi").await;
    let id = g.replied("op-gen-k0001", json!({"kind": "new"})).await;
    g.replied("op-gen-k0002", json!({"kind": "swipe"})).await;
    g.replied("op-gen-k0003", json!({"kind": "swipe"})).await;
    let list = g.overview(id).await;
    assert_eq!(previews(&list), ["one", "two", "three"]);
    assert_eq!((&list["active"], &list["removed"]), (&json!(2), &json!([])));
    let rev = list["rev"].as_i64().unwrap();

    let (s, j) = g
        .swipe_op(
            id,
            "keep",
            json!({"op_id": "op-keep-0001", "base_rev": rev - 1, "index": 1}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(previews(&g.overview(id).await).len(), 3);

    let keep = json!({"op_id": "op-keep-0002", "base_rev": rev, "index": 1});
    let (s, done) = g.swipe_op(id, "keep", keep.clone()).await;
    assert_eq!(s, StatusCode::OK, "{done}");
    assert_eq!(done["message"]["swipe_count"], 1);
    assert_eq!(done["message"]["parts"][0]["content"], "two");
    // The retry gets the first answer instead of a conflict.
    let (s, again) = g.swipe_op(id, "keep", keep).await;
    assert_eq!((s, &again), (StatusCode::OK, &done));
    let list = g.overview(id).await;
    assert_eq!(previews(&list), ["two"]);
    assert_eq!(list["removed"].as_array().unwrap().len(), 2);

    let undo = json!({"op_id": "op-rest-0001", "base_rev": done["message"]["rev"], "ids": done["removed"]});
    let (s, back) = g.swipe_op(id, "restore", undo.clone()).await;
    assert_eq!(s, StatusCode::OK, "{back}");
    let (s, again) = g.swipe_op(id, "restore", undo).await;
    assert_eq!((s, &again), (StatusCode::OK, &back));
    let list = g.overview(id).await;
    assert_eq!(previews(&list), ["one", "two", "three"]);
    assert_eq!((&list["active"], &list["removed"]), (&json!(2), &json!([])));

    let (s, j) = g
        .swipe_op(
            id,
            "restore",
            json!({"op_id": "op-rest-0002", "base_rev": rev, "ids": [1]}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
}

#[tokio::test]
async fn swipes_cannot_be_removed_while_one_is_being_written() {
    let g = setup(&["slow", " reply", " here"], 200).await;
    let (_, j) = g.generate("op-gen-w0001", json!({"kind": "swipe"})).await;
    let id = j["message_id"].as_i64().unwrap();
    let rev = g.message(id).await["rev"].clone();
    let (s, j2) = g
        .swipe_op(
            id,
            "keep",
            json!({"op_id": "op-keep-w001", "base_rev": rev, "index": 0}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j2}");
    g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(
        previews(&g.overview(id).await),
        ["Welcome.", "slow reply here"]
    );
}

#[tokio::test]
async fn a_member_who_left_still_writes_their_own_earlier_reply() {
    let mut g = setup(&["Sure."], 1).await;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    let bo = named_character(&g.h.store, g.me, "Bo", "A baker.").await;
    let (_, _, j) = send(
        &g.h.app,
        post_local(
            "/api/chats/group",
            json!({"op_id": "op-group-s01", "character_ids": [ann, bo]}),
        ),
    )
    .await;
    g.chat = j["chat_id"].as_i64().unwrap();
    let reply = g
        .replied("op-gen-l0001", json!({"kind": "new", "target": bo}))
        .await;
    let rev = chat_view(&g, g.chat).await["rev"].clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/members/remove", g.chat),
            json!({"op_id": "op-mem-s001", "base_rev": rev, "character_id": bo}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.replied("op-gen-l0002", json!({"kind": "swipe", "target": reply}))
        .await;
    let prompt = g.fake.requests()[1]["prompt"].as_str().unwrap().to_string();
    assert!(prompt.contains("A baker."), "{prompt}");
    assert!(prompt.ends_with("Bo:"), "{prompt}");
}
