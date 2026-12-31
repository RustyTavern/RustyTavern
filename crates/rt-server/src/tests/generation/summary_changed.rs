// SPDX-License-Identifier: AGPL-3.0-or-later

//! A summary draft saved after its messages changed is out of date (#961),
//! and so is one that builds on a summary that already was (#966). A save by
//! hand works after the last covered message was deleted (#1030), and after
//! Clear when no covered message is left (#1054).

use super::memory_drafts::{hide, ok, post, set, story};
use super::*;

async fn draft(g: &Gen, op: &str, base: i64) -> i64 {
    let path = format!("/api/chats/{}/summary/generate", g.chat);
    let job = ok(g, &path, json!({"op_id": op, "base_rev": base})).await;
    let id = job["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["draft"], "open");
    id
}

async fn accept(g: &Gen, op: &str, id: i64, base: i64) -> Value {
    let path = format!("/api/chats/{}/summary/draft/accept", g.chat);
    let body = json!({"op_id": op, "generation_id": id, "base_rev": base});
    let saved = ok(g, &path, body.clone()).await;
    assert_eq!(ok(g, &path, body).await, saved, "the same request again");
    let path = format!("/api/chats/{}/summary", g.chat);
    let (_, _, now) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(now["summary"]["stale"], saved["stale"]);
    saved
}

async fn edit(g: &Gen, op: &str, id: i64, text: &str) {
    let rev = g.message(id).await["rev"].clone();
    let body = json!({"op_id": op, "base_rev": rev, "text": text});
    ok(g, &format!("/api/messages/{id}/edit"), body).await;
}

async fn delete(g: &Gen, op: &str, id: i64) {
    let rev = g.message(id).await["rev"].clone();
    let body = json!({"op_id": op, "items": [{"id": id, "base_rev": rev}]});
    ok(g, &format!("/api/chats/{}/messages/delete", g.chat), body).await;
}

#[tokio::test]
async fn a_draft_saved_after_an_edit_is_out_of_date() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    edit(&g, "op-sc-edit1", ids[0], "I am Mira.").await;
    let saved = accept(&g, "op-sc-acc01", id, 0).await;
    assert_eq!(
        (&saved["stale"], &saved["content"]),
        (&json!(true), &json!("Recap."))
    );

    // Saving a text by hand stands by it.
    let path = format!("/api/chats/{}/summary", g.chat);
    let body = json!({"op_id": "op-sc-hand1", "base_rev": 1, "content": "Mira came.",
        "last_message_id": ids[3]});
    assert_eq!(ok(&g, &path, body).await["stale"], false);

    // An update tells of the older messages through the text it read.
    g.say("op-sc-say01", "Night falls.").await;
    let id = draft(&g, "op-sc-gen02", 2).await;
    edit(&g, "op-sc-edit2", ids[0], "I am Rin.").await;
    assert_eq!(accept(&g, "op-sc-acc02", id, 2).await["stale"], true);
}

#[tokio::test]
async fn a_draft_whose_messages_still_say_the_same_is_not() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    hide(&g, "op-sc-hide1", ids[1], true).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    // None of this changes what the text tells of: a newer message, one it
    // tells of hidden and shown, an edit and a delete taken back, and an
    // edit of one it does not tell of.
    let newer = g.say("op-sc-say01", "Night falls.").await;
    edit(&g, "op-sc-edit0", newer["id"].as_i64().unwrap(), "Dawn.").await;
    hide(&g, "op-sc-hide2", ids[0], true).await;
    hide(&g, "op-sc-show2", ids[0], false).await;
    hide(&g, "op-sc-hide3", ids[2], true).await;
    edit(&g, "op-sc-edit1", ids[0], "I am Mira.").await;
    edit(&g, "op-sc-edit2", ids[0], "I am Rin.").await;
    edit(&g, "op-sc-edit3", ids[1], "The gate is open.").await;
    delete(&g, "op-sc-del01", ids[3]).await;
    let path = format!("/api/chats/{}/messages/restore", g.chat);
    ok(&g, &path, json!({"op_id": "op-sc-undo1", "ids": [ids[3]]})).await;
    let saved = accept(&g, "op-sc-acc01", id, 0).await;
    assert_eq!(
        (&saved["stale"], &saved["last_message_id"]),
        (&json!(false), &json!(ids[3]))
    );
}

#[tokio::test]
async fn a_message_shown_again_before_the_draft_is_saved_marks_it() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    hide(&g, "op-sc-hide1", ids[1], true).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(!sent.contains("is shut"), "{sent}");
    hide(&g, "op-sc-show1", ids[1], false).await;
    assert_eq!(accept(&g, "op-sc-acc01", id, 0).await["stale"], true);
}

#[tokio::test]
async fn deleted_messages_mark_it_and_the_last_one_is_not_covered() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    delete(&g, "op-sc-del01", ids[1]).await;
    let saved = accept(&g, "op-sc-acc01", id, 0).await;
    assert_eq!(
        (&saved["stale"], &saved["last_message_id"]),
        (&json!(true), &json!(ids[3]))
    );

    let last = g.say("op-sc-say01", "Night falls.").await["id"]
        .as_i64()
        .unwrap();
    let id = draft(&g, "op-sc-gen02", 1).await;
    delete(&g, "op-sc-del02", last).await;
    let saved = accept(&g, "op-sc-acc02", id, 1).await;
    assert_eq!(
        (&saved["stale"], &saved["last_message_id"]),
        (&json!(true), &json!(ids[3]))
    );
}

#[tokio::test]
async fn a_draft_of_messages_that_are_all_deleted_cannot_be_saved() {
    let g = setup(&["Recap."], 1).await;
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    delete(&g, "op-sc-del01", greeting).await;
    let path = format!("/api/chats/{}/summary/draft/accept", g.chat);
    let body = json!({"op_id": "op-sc-acc01", "generation_id": id, "base_rev": 0});
    let (s, j) = post(&g, &path, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j.to_string().contains("was deleted"), "{j}");
}

async fn hand(g: &Gen, op: &str, base: i64, text: &str, last: i64) -> (StatusCode, Value) {
    let path = format!("/api/chats/{}/summary", g.chat);
    let body = json!({"op_id": op, "base_rev": base, "content": text, "last_message_id": last});
    post(g, &path, body).await
}

#[tokio::test]
async fn a_save_by_hand_covers_up_to_the_message_before_a_deleted_last_one() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    let (s, j) = hand(&g, "op-sc-hand1", 0, "Rin came.", ids[3]).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // The two newest: it goes up to the nearest live one.
    delete(&g, "op-sc-del01", ids[2]).await;
    delete(&g, "op-sc-del02", ids[3]).await;
    let path = format!("/api/chats/{}/summary", g.chat);
    let (_, _, now) = send(&g.h.app, get(&path, None)).await;
    assert_eq!(now["summary"]["stale"], true);

    // A tab on an older revision is still a conflict.
    let (s, j) = hand(&g, "op-sc-hand2", 0, "Rin left.", ids[3]).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    let (s, saved) = hand(&g, "op-sc-hand3", 1, "Rin left.", ids[3]).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (&saved["content"], &saved["last_message_id"]),
        (&json!("Rin left."), &json!(ids[1]))
    );
    assert_eq!((&saved["stale"], &saved["rev"]), (&json!(false), &json!(2)));
    let again = hand(&g, "op-sc-hand3", 1, "Rin left.", ids[3]).await;
    assert_eq!(again, (StatusCode::OK, saved), "the same request again");

    // Only the summary's own last message is replaced; naming another
    // deleted one is still an error.
    let (s, j) = hand(&g, "op-sc-hand4", 2, "Rin hid.", ids[2]).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn a_cleared_summary_is_saved_again_after_its_last_message_was_deleted() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    hand(&g, "op-sc-hand1", 0, "Rin came.", ids[3]).await;
    let path = format!("/api/chats/{}/summary/clear", g.chat);
    ok(&g, &path, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
    delete(&g, "op-sc-del01", ids[3]).await;
    let (s, saved) = hand(&g, "op-sc-hand2", 2, "Rin came.", ids[3]).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(
        (
            &saved["last_message_id"],
            &saved["cleared"],
            &saved["stale"]
        ),
        (&json!(ids[2]), &json!(false), &json!(false))
    );
}

#[tokio::test]
async fn a_save_by_hand_with_every_covered_message_deleted_says_what_to_do() {
    let g = setup(&["Recap."], 1).await;
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    hand(&g, "op-sc-hand1", 0, "A greeting.", greeting).await;
    let ids = story(&g).await;
    delete(&g, "op-sc-del01", greeting).await;
    let (s, j) = hand(&g, "op-sc-hand2", 1, "Nothing.", greeting).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let text = j.to_string();
    assert!(text.contains("clear the summary, then write"), "{j}");
    assert!(!confirms(&g).await);

    // Doing that works.
    let path = format!("/api/chats/{}/summary/clear", g.chat);
    ok(&g, &path, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
    let id = draft(&g, "op-sc-gen01", 2).await;
    let saved = accept(&g, "op-sc-acc01", id, 2).await;
    assert_eq!(
        (&saved["last_message_id"], &saved["stale"]),
        (&json!(ids[3]), &json!(false))
    );
}

/// It covers what a first summary written by hand would.
#[tokio::test]
async fn a_cleared_summary_with_no_covered_message_left_starts_over_by_hand() {
    let g = setup(&["Recap."], 1).await;
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    hand(&g, "op-sc-hand1", 0, "A greeting.", greeting).await;
    let ids = story(&g).await;
    delete(&g, "op-sc-del01", greeting).await;
    let clear = format!("/api/chats/{}/summary/clear", g.chat);
    ok(&g, &clear, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;

    // A tab that has not seen the clear is still a conflict.
    let (s, j) = hand(&g, "op-sc-hand2", 1, "Rin came.", greeting).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    // Another deleted message is still an error.
    let gone = g.say("op-sc-say01", "Oops.").await["id"].as_i64().unwrap();
    delete(&g, "op-sc-del02", gone).await;
    let (s, j) = hand(&g, "op-sc-hand3", 2, "Rin came.", gone).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    let saved = hand(&g, "op-sc-hand4", 2, "Rin came.", greeting).await;
    assert_eq!(saved.0, StatusCode::OK, "{}", saved.1);
    let j = &saved.1;
    assert_eq!(
        (&j["content"], &j["last_message_id"], &j["rev"]),
        (&json!("Rin came."), &json!(ids[3]), &json!(3))
    );
    assert_eq!((&j["cleared"], &j["stale"]), (&json!(false), &json!(false)));
    let again = hand(&g, "op-sc-hand4", 2, "Rin came.", greeting).await;
    assert_eq!(again, saved, "the same request again");
}

#[tokio::test]
async fn starting_over_by_hand_leaves_out_the_newest_messages_as_set() {
    // Messages to leave out, and the one it then ends at. Hidden ones do not
    // count, and it covers at least the oldest.
    for (keep, end) in [(1, 1), (2, 0), (9, 0)] {
        let g = setup(&["Recap."], 1).await;
        let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
        let greeting = chat["messages"][0]["id"].as_i64().unwrap();
        hand(&g, "op-sc-hand1", 0, "A greeting.", greeting).await;
        let ids = story(&g).await;
        hide(&g, "op-sc-hide1", ids[2], true).await;
        set(&g, "op-sc-set01", "summary_keep_recent", json!(keep)).await;
        delete(&g, "op-sc-del01", greeting).await;
        let clear = format!("/api/chats/{}/summary/clear", g.chat);
        ok(&g, &clear, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
        let (s, j) = hand(&g, "op-sc-hand2", 2, "Rin came.", greeting).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["last_message_id"], json!(ids[end]), "keep {keep}");
    }
}

/// The summary told of branch A, and the chat is on B.
#[tokio::test]
async fn starting_over_by_hand_ends_on_the_branch_the_chat_is_on() {
    let g = setup(&["Recap."], 1).await;
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    let a = g.say("op-sc-say01", "Branch A.").await["id"]
        .as_i64()
        .unwrap();
    hand(&g, "op-sc-hand1", 0, "Tells of A.", a).await;
    g.say("op-sc-say02", "Further down A.").await;
    let path = format!("/api/chats/{}/messages", g.chat);
    let b = json!({"op_id": "op-sc-say03", "text": "Branch B.", "parent_id": greeting});
    ok(&g, &path, b).await;
    let end = g.say("op-sc-say04", "Further down B.").await["id"].clone();
    delete(&g, "op-sc-del01", a).await;
    delete(&g, "op-sc-del02", greeting).await;
    let clear = format!("/api/chats/{}/summary/clear", g.chat);
    ok(&g, &clear, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
    let (s, j) = hand(&g, "op-sc-hand2", 2, "Tells of B.", a).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!((&j["last_message_id"], &j["stale"]), (&end, &json!(false)));
}

/// With no message left there is nothing to cover.
#[tokio::test]
async fn an_empty_chat_cannot_start_a_summary_over() {
    let g = setup(&["Recap."], 1).await;
    let (_, _, chat) = send(&g.h.app, get(&format!("/api/chats/{}", g.chat), None)).await;
    let greeting = chat["messages"][0]["id"].as_i64().unwrap();
    hand(&g, "op-sc-hand1", 0, "A greeting.", greeting).await;
    delete(&g, "op-sc-del01", greeting).await;
    let clear = format!("/api/chats/{}/summary/clear", g.chat);
    ok(&g, &clear, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
    let (s, j) = hand(&g, "op-sc-hand2", 2, "Rin came.", greeting).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(j.to_string().contains("write a message"), "{j}");
}

async fn confirms(g: &Gen) -> bool {
    let path = format!("/api/chats/{}/summary", g.chat);
    let (_, _, j) = send(&g.h.app, get(&path, None)).await;
    j["save_confirms"].as_bool().unwrap()
}

#[tokio::test]
async fn saving_as_it_is_is_offered_only_on_the_branch_the_summary_tells_of() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    assert!(!confirms(&g).await, "no summary yet");
    let path = format!("/api/chats/{}/messages", g.chat);
    let a = g.say("op-sc-say01", "Branch A.").await["id"]
        .as_i64()
        .unwrap();
    hand(&g, "op-sc-hand1", 0, "Tells of A.", a).await;
    assert!(confirms(&g).await);

    // Deleted at the end of its branch, and with a newer message after it.
    delete(&g, "op-sc-del01", a).await;
    assert!(confirms(&g).await);
    let undo = format!("/api/chats/{}/messages/restore", g.chat);
    ok(&g, &undo, json!({"op_id": "op-sc-undo1", "ids": [a]})).await;
    let after = json!({"op_id": "op-sc-say02", "text": "After A.", "parent_id": a});
    ok(&g, &path, after).await;
    delete(&g, "op-sc-del02", a).await;
    assert!(confirms(&g).await);

    // Another branch from the message before it.
    let b = json!({"op_id": "op-sc-say03", "text": "Branch B.", "parent_id": ids[3]});
    ok(&g, &path, b).await;
    assert!(!confirms(&g).await);
}

#[tokio::test]
async fn another_alternate_reply_marks_it() {
    let g = setup(&["Same."], 1).await;
    let mut reply = 0;
    for (op, kind) in [("op-sc-new01", "new"), ("op-sc-swp01", "swipe")] {
        let (s, j) = g.generate(op, json!({"kind": kind})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        g.finished(j["id"].as_i64().unwrap()).await;
        reply = j["message_id"].as_i64().unwrap();
    }
    edit(&g, "op-sc-edit1", reply, "Another.").await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    let rev = g.message(reply).await["rev"].clone();
    let body = json!({"op_id": "op-sc-pick1", "base_rev": rev, "index": 0});
    ok(&g, &format!("/api/messages/{reply}/swipe"), body).await;
    assert_eq!(accept(&g, "op-sc-acc01", id, 0).await["stale"], true);
}

#[tokio::test]
async fn an_automatic_summary_saved_without_review_is_marked_too() {
    let tokens: Vec<String> = (0..30).map(|i| format!("w{i} ")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let g = setup(&tokens, 40).await;
    set(&g, "op-sc-set01", "summary_auto_every", json!(2)).await;
    set(&g, "op-sc-set02", "summary_auto_save", json!(true)).await;
    let ids = story(&g).await;
    let engine = crate::engine::of(&g.h.state);
    for (n, changes) in [(0, true), (1, false)] {
        g.say(&format!("op-sc-say1{n}"), "One.").await;
        g.say(&format!("op-sc-say2{n}"), "Two.").await;
        assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
        let (me, chat) = (g.me, g.chat);
        let id =
            g.h.store
                .read(move |c| rt_store::generations::summary_job(c, me, chat))
                .await
                .unwrap()
                .unwrap()
                .id;
        g.wait(id, |j| j["status"] == "running").await;
        if changes {
            edit(&g, "op-sc-edit1", ids[0], "I am Mira.").await;
        }
        assert_eq!(g.finished(id).await["draft"], "accepted");
        let path = format!("/api/chats/{chat}/summary");
        let (_, _, now) = send(&g.h.app, get(&path, None)).await;
        assert_eq!(now["summary"]["stale"], changes, "{now}");
        if changes {
            // By hand, so the next round starts without a mark.
            let s = &now["summary"];
            let body = json!({"op_id": "op-sc-hand1", "base_rev": s["rev"],
                "content": "Mira.", "last_message_id": s["last_message_id"]});
            ok(&g, &path, body).await;
        }
    }
}

/// Hiding a message the summary tells of leaves the summary as it is, so an
/// update builds on a text that tells of a message it does not see itself.
#[tokio::test]
async fn a_hidden_message_the_older_summary_tells_of_marks_the_update() {
    for (cleared, stale) in [(false, true), (true, false)] {
        let g = setup(&["Recap."], 1).await;
        let ids = story(&g).await;
        let id = draft(&g, "op-sc-gen01", 0).await;
        assert_eq!(accept(&g, "op-sc-acc01", id, 0).await["stale"], false);
        hide(&g, "op-sc-hide1", ids[0], true).await;
        let mut base = 1;
        if cleared {
            // Then the job starts over and builds on no summary.
            let path = format!("/api/chats/{}/summary/clear", g.chat);
            ok(&g, &path, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
            base = 2;
        }
        g.say("op-sc-say01", "Night falls.").await;
        let id = draft(&g, "op-sc-gen02", base).await;
        edit(&g, "op-sc-edit1", ids[0], "I am Mira.").await;
        let saved = accept(&g, "op-sc-acc02", id, base).await;
        assert_eq!(saved["stale"], stale, "cleared: {cleared}");
    }
}

/// An update reads the old text and the messages after it, not the covered
/// one that changed.
#[tokio::test]
async fn an_update_of_an_outdated_summary_keeps_the_mark() {
    for change in ["shown", "edited", "deleted"] {
        let g = setup(&["Recap."], 1).await;
        let ids = story(&g).await;
        if change == "shown" {
            hide(&g, "op-sc-hide1", ids[1], true).await;
        }
        let path = format!("/api/chats/{}/summary", g.chat);
        let body = json!({"op_id": "op-sc-hand1", "base_rev": 0, "content": "Rin came.",
            "last_message_id": ids[2]});
        assert_eq!(ok(&g, &path, body).await["stale"], false);
        match change {
            "shown" => hide(&g, "op-sc-show1", ids[1], false).await,
            "edited" => edit(&g, "op-sc-edit1", ids[1], "The gate is open.").await,
            _ => delete(&g, "op-sc-del01", ids[1]).await,
        }

        // Also the update after that one, which reads a text the first wrote.
        for base in [1, 2] {
            let id = draft(&g, &format!("op-sc-gen0{base}"), base).await;
            let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
            assert!(!sent.contains("The gate is"), "{change}: {sent}");
            let saved = accept(&g, &format!("op-sc-acc0{base}"), id, base).await;
            assert_eq!(saved["stale"], true, "{change}, update {base}");
            g.say(&format!("op-sc-say0{base}"), "Night falls.").await;
        }

        // The same text saved by hand: somebody stands by it.
        let body = json!({"op_id": "op-sc-hand2", "base_rev": 3, "content": "Recap.",
            "last_message_id": ids[3]});
        assert_eq!(ok(&g, &path, body).await["stale"], false, "{change}");
        let id = draft(&g, "op-sc-gen04", 4).await;
        let saved = accept(&g, "op-sc-acc04", id, 4).await;
        assert_eq!(saved["stale"], false, "{change}, after a save by hand");
    }
}

/// A cleared summary is not built on: the job reads every message again.
#[tokio::test]
async fn a_summary_started_over_drops_the_mark() {
    let g = setup(&["Recap."], 1).await;
    let ids = story(&g).await;
    let id = draft(&g, "op-sc-gen01", 0).await;
    accept(&g, "op-sc-acc01", id, 0).await;
    edit(&g, "op-sc-edit1", ids[1], "The gate is open.").await;
    let path = format!("/api/chats/{}/summary/clear", g.chat);
    let cleared = ok(&g, &path, json!({"op_id": "op-sc-clr01", "base_rev": 1})).await;
    assert_eq!(cleared["stale"], true);
    let id = draft(&g, "op-sc-gen02", 2).await;
    let sent = g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(sent.contains("The gate is open."), "{sent}");
    assert_eq!(accept(&g, "op-sc-acc02", id, 2).await["stale"], false);
}

#[tokio::test]
async fn an_automatic_update_of_an_outdated_summary_keeps_the_mark() {
    let g = setup(&["Recap."], 1).await;
    set(&g, "op-sc-set01", "summary_auto_every", json!(2)).await;
    set(&g, "op-sc-set02", "summary_auto_save", json!(true)).await;
    let ids = story(&g).await;
    let path = format!("/api/chats/{}/summary", g.chat);
    let body = json!({"op_id": "op-sc-hand1", "base_rev": 0, "content": "Rin came.",
        "last_message_id": ids[1]});
    ok(&g, &path, body).await;
    edit(&g, "op-sc-edit1", ids[0], "I am Mira.").await;
    let engine = crate::engine::of(&g.h.state);
    assert_eq!(rt_engine::summary::auto_once(&engine).await, 1);
    let (me, chat) = (g.me, g.chat);
    let job =
        g.h.store
            .read(move |c| rt_store::generations::summary_job(c, me, chat))
            .await
            .unwrap();
    if let Some(job) = job {
        g.finished(job.id).await;
    }
    let (_, _, now) = send(&g.h.app, get(&path, None)).await;
    let s = &now["summary"];
    assert_eq!(
        (&s["content"], &s["last_message_id"], &s["stale"]),
        (&json!("Recap."), &json!(ids[3]), &json!(true))
    );
}
