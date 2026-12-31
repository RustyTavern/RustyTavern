// SPDX-License-Identifier: AGPL-3.0-or-later

//! Earlier messages that come back when their words do (MEM-12): which
//! messages can, where they go in the prompt, and what the inspector says.

use super::memory_drafts::{hide, ok, set};
use super::*;

const SECRET: &str = "She hid the silver locket under the old bridge.";
const ASK: &str = "Do you still have the locket?";

async fn say(g: &Gen, op: &str, text: &str) -> i64 {
    g.say(op, text).await["id"].as_i64().unwrap()
}

async fn cover(g: &Gen, op: &str, base: i64, last: i64) {
    let path = format!("/api/chats/{}/summary", g.chat);
    let body = json!({"op_id": op, "base_rev": base, "content": "RECAP", "last_message_id": last});
    ok(g, &path, body).await;
}

async fn preview(g: &Gen, body: Value) -> Value {
    ok(g, &format!("/api/chats/{}/prompt", g.chat), body).await
}

async fn next(g: &Gen) -> Value {
    preview(g, json!({"kind": "new"})).await
}

/// The numbers of the recalled messages.
fn numbers(p: &Value) -> Vec<u64> {
    let list = p["recalled"].as_array().cloned().unwrap_or_default();
    list.iter().map(|r| r["number"].as_u64().unwrap()).collect()
}

fn sources(p: &Value) -> Vec<&str> {
    let all = p["segments"].as_array().unwrap();
    all.iter().map(|s| s["source"].as_str().unwrap()).collect()
}

/// A chat with recall on, whose summary covers everything but the question:
/// the greeting, the secret, three other messages, the question.
async fn covered() -> (Gen, Vec<i64>) {
    let g = setup(&["Yes."], 1).await;
    let mut ids = vec![say(&g, "op-rc-say000", SECRET).await];
    for (i, text) in ["It rained.", "We ate bread.", "They slept."]
        .iter()
        .enumerate()
    {
        ids.push(say(&g, &format!("op-rc-say00{}", i + 1), text).await);
    }
    ids.push(say(&g, "op-rc-say009", ASK).await);
    cover(&g, "op-rc-sum001", 0, ids[3]).await;
    set(&g, "op-rc-set001", "recall_earlier", json!(true)).await;
    (g, ids)
}

#[tokio::test]
async fn a_message_the_summary_covers_comes_back_before_the_newest() {
    let (g, ids) = covered().await;
    let p = next(&g).await;
    assert_eq!(
        p["recalled"],
        json!([{"message_id": ids[0], "number": 2, "name": p["recalled"][0]["name"], "words": ["locket"]}])
    );
    let s = sources(&p);
    let at = s.iter().position(|s| *s == "recalled messages").unwrap();
    assert_eq!(s[at + 1], "message 1", "{s:?}");
    assert_eq!(s[at + 2..], ["reply start"], "{s:?}");
    let block = p["segments"][at]["text"].as_str().unwrap();
    assert!(block.contains("Message 2, ") && block.contains(SECRET));
    assert!(!block.contains("bread"), "{block}");

    // The reply sends the same, and its stored request says so.
    let (s, j) = g.generate("op-rc-gen001", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    assert_eq!(g.finished(id).await["status"], "done");
    let sent = g.fake.requests()[0]["prompt"].as_str().unwrap().to_string();
    assert!(sent.contains(SECRET), "{sent}");
    let (_, v) = sent_request(&g, id).await;
    assert_eq!(v["request"]["recalled"], p["recalled"]);

    // A chat can have it off while it is on for all of them.
    let change = json!({"scope": format!("chat:{}", g.chat), "key": "recall_earlier",
                        "value": false, "base_rev": 0});
    let off = json!({"op_id": "op-rc-off001", "changes": [change]});
    ok(&g, "/api/settings", off).await;
    let p = next(&g).await;
    assert!(p.get("recalled").is_none(), "{p}");
    assert!(!p["prompt"].as_str().unwrap().contains(SECRET));
}

#[tokio::test]
async fn nothing_goes_in_without_a_good_match_or_a_place_for_it() {
    let (g, _) = covered().await;
    // Sent as edited.
    let edited = json!({"kind": "new", "prompt": "Mine."});
    let (_, j) = g.generate("op-rn-gen001", edited).await;
    let id = j["id"].as_i64().unwrap();
    g.finished(id).await;
    let (_, v) = sent_request(&g, id).await;
    assert!(v["request"].get("recalled").is_none(), "{v}");

    // The history is switched off.
    let parts = json!([{"part": "history", "on": false}]);
    let off = json!({"kind": "new", "overrides": {"prompt_parts_order": parts}});
    let p = preview(&g, off).await;
    assert!(numbers(&p).is_empty() && !sources(&p).contains(&"recalled messages"));

    say(&g, "op-rn-say001", "And what do you think about it now?").await;
    let p = next(&g).await;
    assert!(numbers(&p).is_empty() && !sources(&p).contains(&"recalled messages"));
}

#[tokio::test]
async fn hidden_messages_other_branches_and_other_swipes_stay_out() {
    let (g, ids) = covered().await;
    hide(&g, "op-rh-hide01", ids[0], true).await;
    assert!(numbers(&next(&g).await).is_empty());
    // Hidden ones still count for the number.
    let again = say(&g, "op-rh-say001", "A locket is a small case.").await;
    say(&g, "op-rh-say002", "It snowed.").await;
    say(&g, "op-rh-say003", ASK).await;
    cover(&g, "op-rh-sum001", 1, again).await;
    let p = next(&g).await;
    // The same question was asked before.
    assert_eq!(numbers(&p), [6, 7]);
    assert_eq!(p["recalled"][1]["message_id"], again, "{p}");

    // A branch from before it does not have it.
    let side = json!({"op_id": "op-rh-side01", "text": ASK, "parent_id": ids[3]});
    ok(&g, &format!("/api/chats/{}/messages", g.chat), side).await;
    assert!(numbers(&next(&g).await).is_empty());
}

#[tokio::test]
async fn only_the_shown_swipe_is_looked_through() {
    let g = setup(&["Yes."], 1).await;
    set(&g, "op-rs-set001", "recall_earlier", json!(true)).await;
    say(&g, "op-rs-say001", "Hello.").await;
    let mut reply = 0;
    for (op, kind) in [("op-rs-gen001", "new"), ("op-rs-gen002", "swipe")] {
        let (s, j) = g.generate(op, json!({"kind": kind})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let done = g.finished(j["id"].as_i64().unwrap()).await;
        reply = done["message_id"].as_i64().unwrap();
        if kind == "new" {
            let rev = g.message(reply).await["rev"].clone();
            let edit = json!({"op_id": "op-rs-edit01", "base_rev": rev, "text": SECRET});
            ok(&g, &format!("/api/messages/{reply}/edit"), edit).await;
        }
    }
    let last = say(&g, "op-rs-say002", "It rained.").await;
    say(&g, "op-rs-say003", ASK).await;
    cover(&g, "op-rs-sum001", 0, last).await;
    assert!(numbers(&next(&g).await).is_empty());
    let rev = g.message(reply).await["rev"].clone();
    let pick = json!({"op_id": "op-rs-pick01", "base_rev": rev, "index": 0});
    ok(&g, &format!("/api/messages/{reply}/swipe"), pick).await;
    let p = next(&g).await;
    assert_eq!(p["recalled"][0]["message_id"], reply, "{p}");
}

/// GRP-07.
#[tokio::test]
async fn a_member_gets_no_message_they_were_not_there_for() {
    let (g, _) = covered().await;
    let chat = g.chat;
    let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
    for (op, path, history) in [
        ("op-rg-mem001", "", None),
        ("op-rg-mem002", "/update", Some("present")),
    ] {
        let mut body = json!({"op_id": op, "character_id": ann,
                              "base_rev": chat_view(&g, chat).await["rev"]});
        if let Some(h) = history {
            body["history"] = json!(h);
        }
        ok(&g, &format!("/api/chats/{chat}/members{path}"), body).await;
    }
    let hers = say(&g, "op-rg-say001", "The locket was gold, Ann.").await;
    say(&g, "op-rg-say002", "It snowed.").await;
    say(&g, "op-rg-say003", ASK).await;
    // Both have it in the prompt until a memory stands in for it.
    let scope = format!("chat:{chat}");
    let book = json!({"op_id": "op-rg-book01", "name": "Scenes", "scope": scope});
    let book = ok(&g, "/api/memory/books", book).await["id"].clone();
    let sera = chat_view(&g, chat).await["members"][0]["character_id"].clone();
    let of = async |who: &Value| {
        let p = preview(&g, json!({"kind": "new", "target": who})).await;
        let words = p["recalled"].as_array().cloned().unwrap_or_default();
        words
            .iter()
            .map(|r| r["message_id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert!(!of(&sera).await.contains(&hers));
    assert!(of(&json!(ann)).await.is_empty());
    let memory = json!({"op_id": "op-rg-mem003", "content": "SCENE",
                        "ranges": [{"first": hers, "last": hers}]});
    ok(&g, &format!("/api/memory/books/{book}/memories"), memory).await;
    assert_eq!(of(&json!(ann)).await, [hers]);
    let all = of(&sera).await;
    assert!(all.len() == 2 && all.contains(&hers), "{all:?}");
}

#[tokio::test]
async fn what_did_not_fit_comes_back_within_its_share() {
    let g = setup(&["Yes."], 1).await;
    set(&g, "op-rf-set001", "max_tokens", json!(100)).await;
    set(&g, "op-rf-set002", "context_length", json!(2000)).await;
    let filler = "word ".repeat(60);
    for i in 0..4 {
        let text = format!("locket {i} {}", "deep ".repeat(200));
        say(&g, &format!("op-rf-old00{i}"), &text).await;
    }
    for i in 0..25 {
        say(&g, &format!("op-rf-say0{i:02}"), &filler).await;
    }
    say(&g, "op-rf-say099", ASK).await;
    let before = next(&g).await;
    assert!(numbers(&before).is_empty(), "off unless switched on");
    let dropped = before["dropped"].as_u64().unwrap();
    assert!(dropped > 4, "{dropped}");

    set(&g, "op-rf-set003", "recall_earlier", json!(true)).await;
    let block = |p: &Value| {
        let at = sources(p).iter().position(|s| *s == "recalled messages");
        at.map_or(0, |at| p["segments"][at]["tokens"].as_u64().unwrap())
    };
    let p = next(&g).await;
    assert_eq!(numbers(&p).len(), 1, "one excerpt fits in a tenth");
    assert!((100..=200).contains(&block(&p)), "{}", block(&p));
    assert!(p["tokens"].as_u64().unwrap() <= 1900);
    // The oldest of the history made room, about as much as the share.
    let message = 87;
    let gone = p["dropped"].as_u64().unwrap() - dropped;
    assert!(gone <= 200u64.div_ceil(message), "{gone}");

    set(&g, "op-rf-set004", "recall_share", json!(40)).await;
    let p = next(&g).await;
    assert_eq!(numbers(&p), [2, 3, 4, 5]);
    assert!(block(&p) <= 800);
    set(&g, "op-rf-set005", "recall_messages", json!(2)).await;
    assert_eq!(numbers(&next(&g).await).len(), 2);
}

/// What the newest message answers is worth more than a recalled one.
#[tokio::test]
async fn it_never_costs_the_message_before_the_newest() {
    let g = setup(&["Yes."], 1).await;
    set(&g, "op-rb-set001", "max_tokens", json!(100)).await;
    set(&g, "op-rb-set002", "context_length", json!(1000)).await;
    set(&g, "op-rb-set003", "recall_earlier", json!(true)).await;
    set(&g, "op-rb-set004", "recall_share", json!(30)).await;
    say(
        &g,
        "op-rb-say001",
        &format!("{SECRET} {}", "deep ".repeat(200)),
    )
    .await;
    say(&g, "op-rb-say002", &"word ".repeat(520)).await;
    say(&g, "op-rb-say003", ASK).await;
    let p = next(&g).await;
    assert!(p["prompt"].as_str().unwrap().contains("word word"), "{p}");
    assert!(numbers(&p).is_empty() && !sources(&p).contains(&"recalled messages"));
}

/// A variable an old message sets is not set again by its excerpt.
#[tokio::test]
async fn macros_of_a_recalled_message_change_nothing() {
    let g = setup(&["Yes."], 1).await;
    set(&g, "op-rm-set001", "recall_earlier", json!(true)).await;
    let old = "{{user}} lost the locket.{{setvar::mood::angry}}";
    let last = say(&g, "op-rm-say001", old).await;
    say(&g, "op-rm-say002", "The locket? {{getvar::mood}}!").await;
    cover(&g, "op-rm-sum001", 0, last).await;
    let p = next(&g).await;
    assert_eq!(numbers(&p), [2]);
    let prompt = p["prompt"].as_str().unwrap();
    assert!(prompt.contains(" lost the locket."), "{prompt}");
    assert!(
        !prompt.contains("{{") && !prompt.contains("angry"),
        "{prompt}"
    );
}

/// The results of a tool call need room too. Recall gives way before the
/// message the newest one answers does.
#[tokio::test]
async fn after_a_tool_call_it_costs_no_more_than_before() {
    use super::tools::{CALL, Does, kobold, long};
    for (size, stays) in [(700, true), (2200, false)] {
        let mut second = Vec::new();
        for on in [false, true] {
            let (g, _) = kobold(&[&[CALL], &["Done."]], Does::AnswerLong).await;
            g.allow_tool("always").await;
            g.user_setting("context_length", json!(2048)).await;
            g.user_setting("recall_earlier", json!(on)).await;
            let old = say(&g, "op-rt-say001", SECRET).await;
            cover(&g, "op-rt-sum001", 0, old).await;
            say(&g, "op-rt-say002", &long("PREVIOUS", size)).await;
            say(&g, "op-rt-say003", ASK).await;
            let done = g.reply("op-rt-gen001").await;
            assert_eq!(done["status"], "done", "{done}");
            let sent = g.fake.requests();
            let has = |n: usize, what| sent[n]["prompt"].as_str().unwrap().contains(what);
            assert_eq!(has(0, SECRET), on);
            second.push((has(1, "PREVIOUS"), has(1, SECRET)));
        }
        assert_eq!(second, [(true, false), (true, stays)], "{size}");
    }
}

/// Messages leave whole, so a short excerpt can cost a long one.
#[tokio::test]
async fn it_gives_up_no_more_history_than_its_share() {
    let g = setup(&["Yes."], 1).await;
    set(&g, "op-rw-set001", "max_tokens", json!(100)).await;
    set(&g, "op-rw-set002", "context_length", json!(4000)).await;
    let old = say(&g, "op-rw-say001", SECRET).await;
    cover(&g, "op-rw-sum001", 0, old).await;
    say(&g, "op-rw-say002", &"word ".repeat(2100)).await;
    say(&g, "op-rw-say003", &"word ".repeat(560)).await;
    say(&g, "op-rw-say004", ASK).await;
    let with = async |on: bool, context: u64| {
        let o = json!({"recall_earlier": on, "context_length": context});
        preview(&g, json!({"kind": "new", "overrides": o})).await
    };
    let (off, on) = (with(false, 4000).await, with(true, 4000).await);
    assert_eq!(off["dropped"], on["dropped"]);
    assert!(numbers(&on).is_empty() && !sources(&on).contains(&"recalled messages"));
    // With room to spare it costs nothing.
    assert_eq!(numbers(&with(true, 4400).await), [2]);
}

/// 0 is no number of messages. The web client shows the default for it too.
#[tokio::test]
async fn zero_means_the_default() {
    let (g, _) = covered().await;
    set(&g, "op-rz-set001", "recall_messages", json!(0)).await;
    set(&g, "op-rz-set002", "recall_share", json!(0)).await;
    assert_eq!(numbers(&next(&g).await), [2]);
}

/// Balanced unless picked, for all chats or for one.
#[tokio::test]
async fn the_level_says_how_long_a_message_may_be() {
    let (g, _) = covered().await;
    let words = "I lean back against the wall and let out a long breath, watching the rain run \
                 down the glass. My coat is still wet from the walk, and I hang it over the back \
                 of the chair to dry by the fire.";
    say(&g, "op-rv-say001", &format!("{words} {ASK}")).await;
    assert_eq!(numbers(&next(&g).await), [2]);
    set(&g, "op-rv-set001", "recall_level", json!("quiet")).await;
    assert!(numbers(&next(&g).await).is_empty());
    let change = json!({"scope": format!("chat:{}", g.chat), "key": "recall_level",
                        "value": "eager", "base_rev": 0});
    let own = json!({"op_id": "op-rv-own001", "changes": [change]});
    ok(&g, "/api/settings", own).await;
    say(&g, "op-rv-say002", &format!("{words} {words} {ASK}")).await;
    assert!(numbers(&next(&g).await).contains(&2));
}
