// SPDX-License-Identifier: AGPL-3.0-or-later

//! Messages that only some members of a group hear (#1155): the prompt of
//! the others says that something was whispered, and no part of it brings
//! the words, whatever the member's history setting is.

use super::knowledge::{copy_upto, delete, member, memory_of, preview_for, save_summary, say_in};
use super::memory_drafts::{ok, post};
use super::*;

const SECRET: &str = "The locket opens the crypt.";
const NOTICE: &str = "whispers something to Seraphina";

struct Told {
    g: Gen,
    sera: i64,
    ann: i64,
    greeting: i64,
}

impl Told {
    /// Seraphina and Ann, who is there from the greeting on but for it.
    async fn new() -> Told {
        let g = setup(&["LOCKET-REPLY"], 1).await;
        let view = chat_view(&g, g.chat).await;
        let sera = view["members"][0]["character_id"].as_i64().unwrap();
        let greeting = view["messages"][0]["id"].as_i64().unwrap();
        let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
        member(&g, g.chat, "", "op-wh-mem001", json!({"character_id": ann})).await;
        Told {
            g,
            sera,
            ann,
            greeting,
        }
    }

    async fn whisper(&self, op: &str, text: &str, to: &[i64]) -> i64 {
        let body = json!({"op_id": op, "text": text, "heard_by": to});
        let path = format!("/api/chats/{}/messages", self.g.chat);
        let sent = ok(&self.g, &path, body).await;
        sent["message"]["id"].as_i64().unwrap()
    }

    async fn prompt_in(&self, chat: i64, who: i64) -> String {
        let p = preview_for(&self.g, chat, who).await;
        p["prompt"].as_str().unwrap().to_string()
    }

    /// Whether Seraphina and Ann have the text in their prompts.
    async fn told_in(&self, chat: i64, text: &str) -> [bool; 2] {
        let has = async |who| self.prompt_in(chat, who).await.contains(text);
        [has(self.sera).await, has(self.ann).await]
    }

    async fn told(&self, text: &str) -> [bool; 2] {
        self.told_in(self.g.chat, text).await
    }

    /// A reply by a member, or another take of `target`, and who hears it.
    async fn reply(&self, op: &str, kind: &str, target: i64) -> (i64, Value) {
        let body = json!({"kind": kind, "target": target});
        let (s, j) = self.g.generate(op, body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let job = self.g.finished(j["id"].as_i64().unwrap()).await;
        let id = job["message_id"].as_i64().unwrap();
        (id, self.g.message(id).await["heard_by"].clone())
    }

    async fn hears(&self, op: &str, message: i64, who: &[i64]) {
        let rev = self.g.message(message).await["rev"].clone();
        let body = json!({"op_id": op, "base_rev": rev, "heard_by": who});
        ok(&self.g, &format!("/api/messages/{message}/edit"), body).await;
    }

    async fn knows(&self, op: &str, history: &str) {
        let set = json!({"character_id": self.ann, "history": history});
        member(&self.g, self.g.chat, "/update", op, set).await;
    }

    async fn book(&self, op: &str, scope: &str) -> i64 {
        let body = json!({"op_id": op, "name": "Scenes", "scope": scope});
        let book = ok(&self.g, "/api/memory/books", body).await;
        book["id"].as_i64().unwrap()
    }
}

const ONLY_SERA: [bool; 2] = [true, false];

#[tokio::test]
async fn the_others_only_learn_that_something_was_whispered() {
    let t = Told::new().await;
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    assert_eq!(t.g.message(secret).await["heard_by"], json!([t.sera]));
    for (n, history) in ["all", "present", "summary"].into_iter().enumerate() {
        t.knows(&format!("op-wh-set{n:03}"), history).await;
        assert_eq!(t.told("crypt").await, ONLY_SERA, "{history}");
        assert_eq!(t.told(NOTICE).await, [false, true], "{history}");
        let p = preview_for(&t.g, t.g.chat, t.ann).await;
        assert_eq!(p["left_out"]["unheard"], 1, "{p}");
        assert_eq!(p["left_out"]["history"], history);
    }
    // Everybody hears the next one, and nothing marks it.
    let open = say_in(&t.g, t.g.chat, "op-wh-say002", "Good night all.").await;
    assert!(t.g.message(open).await.get("heard_by").is_none());
    assert_eq!(t.told("Good night all.").await, [true, true]);

    // The user's own next message is written with all they heard.
    let body = json!({"kind": "impersonate", "target": t.ann});
    let p = ok(&t.g, &format!("/api/chats/{}/prompt", t.g.chat), body).await;
    assert!(p["prompt"].as_str().unwrap().contains(SECRET), "{p}");
}

#[tokio::test]
async fn a_text_job_gets_only_what_everybody_heard() {
    let t = Told::new().await;
    let chat = t.g.chat;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let open = say_in(&t.g, chat, "op-wh-say002", "Good night all.").await;
    let engine = crate::engine::of(&t.g.h.state);
    let part = rt_engine::text::Part {
        from: None,
        to: open,
    };
    let pieces = rt_engine::text::read_prompt(&engine, t.g.me, chat, None, part, None)
        .await
        .unwrap();
    let text = serde_json::to_string(&pieces).unwrap();
    assert!(
        text.contains("Good night all.") && text.contains(NOTICE),
        "{text}"
    );
    assert!(!text.contains("crypt"), "{text}");
}

#[tokio::test]
async fn a_reply_reaches_those_who_heard_the_message() {
    let t = Told::new().await;
    let chat = t.g.chat;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let body = json!({"kind": "new", "target": t.sera});
    let (_, j) = t.g.generate("op-wh-gen001", body).await;
    let job = t.g.finished(j["id"].as_i64().unwrap()).await;
    let reply = job["message_id"].as_i64().unwrap();
    assert_eq!(t.g.message(reply).await["heard_by"], json!([t.sera]));
    assert_eq!(t.told("LOCKET-REPLY").await, ONLY_SERA);
    let prompt = t.prompt_in(chat, t.ann).await;
    assert!(prompt.contains("*Seraphina whispers something to "));

    // Another take keeps the list, and the words stay out of Ann's reply.
    let body = json!({"kind": "swipe", "target": reply});
    let (s, j) = t.g.generate("op-wh-gen002", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    t.g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(t.g.message(reply).await["heard_by"], json!([t.sera]));
    let body = json!({"kind": "new", "target": t.ann});
    let (_, j) = t.g.generate("op-wh-gen003", body).await;
    let anns = t.g.finished(j["id"].as_i64().unwrap()).await["message_id"]
        .as_i64()
        .unwrap();
    let sent = t.g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(!sent.contains("crypt"), "{sent}");
    // She heard nothing she could repeat, so all hear her.
    assert!(t.g.message(anns).await.get("heard_by").is_none());

    // Written again, it still does not get the words.
    let body = json!({"kind": "swipe", "target": anns});
    let (s, j) = t.g.generate("op-wh-gen004", body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    t.g.finished(j["id"].as_i64().unwrap()).await;
    let sent = t.g.fake.requests().last().unwrap()["prompt"].to_string();
    assert!(!sent.contains("crypt") && sent.contains(NOTICE), "{sent}");
}

#[tokio::test]
async fn a_later_first_reply_is_private_too() {
    let t = Told::new().await;
    let chat = t.g.chat;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let (_, anns) = t.reply("op-wh-gen001", "new", t.ann).await;
    assert_eq!(anns, Value::Null, "Ann has nothing to repeat");
    say_in(&t.g, chat, "op-wh-say002", "Seraphina?").await;
    let (_, seras) = t.reply("op-wh-gen002", "new", t.sera).await;
    assert_eq!(seras, json!([t.sera]));
    // She has answered, so the talk goes on with everybody.
    say_in(&t.g, chat, "op-wh-say003", "Good night all.").await;
    let (_, seras) = t.reply("op-wh-gen003", "new", t.sera).await;
    assert_eq!(seras, Value::Null);

    // Of two whispers, only those who heard both hear the reply.
    t.whisper("op-wh-say004", "One for both.", &[t.sera, t.ann])
        .await;
    t.whisper("op-wh-say005", "One for you.", &[t.sera]).await;
    say_in(&t.g, chat, "op-wh-say006", "Well?").await;
    let (_, anns) = t.reply("op-wh-gen004", "new", t.ann).await;
    assert_eq!(anns, json!([t.sera, t.ann]));
    let (_, seras) = t.reply("op-wh-gen005", "new", t.sera).await;
    assert_eq!(seras, json!([t.sera]));
}

#[tokio::test]
async fn a_reply_written_again_follows_a_message_made_private() {
    let t = Told::new().await;
    let secret = say_in(&t.g, t.g.chat, "op-wh-say001", SECRET).await;
    let (reply, who) = t.reply("op-wh-gen001", "new", t.sera).await;
    assert_eq!(who, Value::Null);
    t.hears("op-wh-edit01", secret, &[t.sera, t.ann]).await;
    let (_, who) = t.reply("op-wh-gen002", "swipe", reply).await;
    assert_eq!(who, json!([t.sera, t.ann]));
    t.hears("op-wh-edit02", secret, &[t.sera]).await;
    let (_, who) = t.reply("op-wh-gen003", "continue", reply).await;
    assert_eq!(who, json!([t.sera]));
    assert_eq!(t.told("LOCKET-REPLY").await, ONLY_SERA);
}

#[tokio::test]
async fn a_message_made_private_while_the_reply_waits_counts() {
    use rt_store::conversation::{Edit, edit};
    use rt_store::generations::{self as gens, Enqueue, GenKind, OWNER_CHAT};
    let t = Told::new().await;
    let secret = say_in(&t.g, t.g.chat, "op-wh-say001", SECRET).await;
    let rev = t.g.message(secret).await["rev"].as_i64().unwrap();
    let (me, chat, sera) = (t.g.me, t.g.chat, t.sera);
    let reply =
        t.g.h
            .store
            .write(rt_store::Durability::Full, move |tx| {
                let connection_id = rt_store::connections::list(tx, me)?[0].id;
                let job = gens::enqueue(
                    tx,
                    me,
                    &Enqueue {
                        chat_id: Some(chat),
                        kind: GenKind::New,
                        target: Some(sera),
                        connection_id,
                        request: json!({}),
                        priority: 0,
                        revise: None,
                        owner: OWNER_CHAT.into(),
                        label: String::new(),
                        detail: Value::Null,
                    },
                )?;
                let private = Edit {
                    heard_by: Some(vec![sera]),
                    ..Edit::default()
                };
                edit(tx, me, secret, rev, &private)?;
                gens::start(tx, job.id, None, None)?;
                Ok(job.message_id.unwrap())
            })
            .await
            .unwrap();
    assert_eq!(t.g.message(reply).await["heard_by"], json!([sera]));
}

#[tokio::test]
async fn who_hears_it_can_change_with_its_revision() {
    let t = Told::new().await;
    let id = say_in(&t.g, t.g.chat, "op-wh-say001", SECRET).await;
    let path = format!("/api/messages/{id}/edit");
    let rev = t.g.message(id).await["rev"].as_i64().unwrap();
    let body = json!({"op_id": "op-wh-edit01", "base_rev": rev, "heard_by": [t.sera]});
    let first = ok(&t.g, &path, body.clone()).await;
    assert_eq!(first["message"]["rev"], rev + 1);
    assert_eq!(ok(&t.g, &path, body).await, first, "a retry");
    assert_eq!(t.told("crypt").await, ONLY_SERA);

    // From a tab that did not see it: refused, and it stays private.
    let stale = json!({"op_id": "op-wh-edit02", "base_rev": rev, "heard_by": []});
    let (s, j) = post(&t.g, &path, stale).await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(t.told("crypt").await, ONLY_SERA);
    // Other edits leave the list alone.
    let text = json!({"op_id": "op-wh-edit03", "base_rev": rev + 1, "text": "The crypt is open."});
    ok(&t.g, &path, text).await;
    assert_eq!(t.told("crypt").await, ONLY_SERA);
    let open = json!({"op_id": "op-wh-edit04", "base_rev": rev + 2, "heard_by": []});
    ok(&t.g, &path, open).await;
    assert_eq!(t.told("crypt").await, [true, true]);
}

#[tokio::test]
async fn sending_twice_and_lists_that_cannot_be() {
    let t = Told::new().await;
    let path = format!("/api/chats/{}/messages", t.g.chat);
    let id = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    assert_eq!(t.whisper("op-wh-say001", SECRET, &[t.sera]).await, id);
    let count = async |chat| {
        let view = chat_view(&t.g, chat).await;
        view["messages"].as_array().unwrap().len()
    };
    assert_eq!(count(t.g.chat).await, 2);

    let stranger = named_character(&t.g.h.store, t.g.me, "Bo", "A cook.").await;
    let body = json!({"op_id": "op-wh-say002", "text": "Hi", "heard_by": [stranger]});
    let (s, j) = post(&t.g, &path, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert_eq!(count(t.g.chat).await, 2, "nothing was sent");
    let solo = solo_chat(&t.g, "op-wh-solo01", t.sera).await;
    let body = json!({"op_id": "op-wh-say003", "text": "Hi", "heard_by": [t.sera]});
    let (s, j) = post(&t.g, &format!("/api/chats/{solo}/messages"), body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    // Sent as Ann: she knows what she said.
    let body = json!({"op_id": "op-wh-say004", "text": "I took the bell.", "send_as": "character",
                      "character_id": t.ann, "heard_by": [t.sera]});
    let sent = ok(&t.g, &path, body).await;
    assert_eq!(sent["message"]["heard_by"], json!([t.sera, t.ann]));
    assert_eq!(t.told("I took the bell.").await, [true, true]);
    // Nor does a later list take that from her.
    let path = format!("/api/messages/{}/edit", sent["message"]["id"]);
    let body = json!({"op_id": "op-wh-edit01", "base_rev": sent["message"]["rev"],
                      "heard_by": [t.sera]});
    let edited = ok(&t.g, &path, body).await;
    assert_eq!(edited["message"]["heard_by"], json!([t.sera, t.ann]));
}

#[tokio::test]
async fn summaries_memories_and_trackers_do_not_tell() {
    let t = Told::new().await;
    let (g, chat) = (&t.g, t.g.chat);
    let before = say_in(g, chat, "op-wh-say001", "It rains.").await;
    let secret = t.whisper("op-wh-say002", SECRET, &[t.sera]).await;
    let after = say_in(g, chat, "op-wh-say003", "Dawn.").await;
    let book = t.book("op-wh-book01", &format!("chat:{chat}")).await;
    memory_of(g, book, "op-wh-note01", "RAIN-SCENE", t.greeting, before).await;
    memory_of(g, book, "op-wh-note02", "CRYPT-SCENE", before, after).await;
    memory_of(g, book, "op-wh-note03", "DAWN-SCENE", after, after).await;
    // The same in a book that Ann has in every chat, and in Seraphina's.
    let own = t
        .book("op-wh-book02", &format!("character:{}", t.ann))
        .await;
    let body = json!({"op_id": "op-wh-note04", "content": "ANNS-CRYPT",
                      "ranges": [{"first": secret, "last": secret}]});
    ok(g, &format!("/api/memory/books/{own}/memories"), body).await;

    let fields = json!([{"name": "Key", "kind": "text"}]);
    let make = json!({"op_id": "op-wh-track1", "name": "Scene", "fields": fields});
    let id = ok(g, "/api/trackers", make).await["id"].as_i64().unwrap();
    let path = format!("/api/chats/{chat}/trackers/{id}");
    let turn = json!({"op_id": "op-wh-track2", "on": true, "base_rev": 0});
    ok(g, &format!("{path}/turn"), turn).await;
    let edit = json!({"op_id": "op-wh-track3", "values": {"1": "CRYPT-KEY"}});
    ok(g, &format!("{path}/state"), edit).await;

    let check = async |chat: i64, place: &str| {
        for text in ["CRYPT-SCENE", "CRYPT-KEY"] {
            assert_eq!(t.told_in(chat, text).await, ONLY_SERA, "{text} {place}");
        }
        for text in ["RAIN-SCENE", "DAWN-SCENE"] {
            assert_eq!(t.told_in(chat, text).await, [true, true], "{text} {place}");
        }
        assert!(!t.told_in(chat, "ANNS-CRYPT").await[1], "{place}");
        assert!(!t.told_in(chat, "opens the crypt").await[1], "{place}");
    };
    check(chat, "in the chat").await;
    let p = preview_for(g, chat, t.ann).await;
    let out = p["memories_left_out"].as_array().unwrap();
    assert!(out.iter().all(|m| m["why"] == "not_heard"), "{p}");
    assert_eq!(out.len(), 2, "{p}");
    let solo = solo_chat(g, "op-wh-solo01", t.ann).await;
    assert!(!t.prompt_in(solo, t.ann).await.contains("ANNS-CRYPT"));

    let copy = copy_upto(g, "op-wh-copy01", after).await;
    check(copy, "in a copy").await;

    let r = save_summary(g, "op-wh-sum001", 0, "RAIN-SUMMARY", before).await;
    assert_eq!(t.told("RAIN-SUMMARY").await, [true, true]);
    save_summary(g, "op-wh-sum002", r, "CRYPT-SUMMARY", after).await;
    assert_eq!(t.told("CRYPT-SUMMARY").await, ONLY_SERA);
    let p = preview_for(g, chat, t.ann).await;
    assert_eq!(p["left_out"]["summary"], true, "{p}");
    // What it covers is still in Ann's history, but for the words.
    assert_eq!(t.told(NOTICE).await, [false, true]);
    // Deleting the message does not open what was written of it.
    delete(g, secret).await;
    assert_eq!(t.told("CRYPT-SUMMARY").await, ONLY_SERA);
    check(chat, "after a delete").await;
    let copy = copy_upto(g, "op-wh-copy02", after).await;
    check(copy, "in a copy after a delete").await;
    assert_eq!(t.told_in(copy, "CRYPT-SUMMARY").await, ONLY_SERA);
}

#[tokio::test]
async fn recall_and_world_info_do_not_find_the_words() {
    let t = Told::new().await;
    let (g, chat) = (&t.g, t.g.chat);
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let e = json!({"0": {"uid": 0, "key": ["crypt"], "content": "CRYPT-LORE", "position": 0}});
    let book = json!({"op_id": "op-wh-lore01", "name": "World", "data": {"entries": e}});
    let id = ok(g, "/api/lorebooks", book).await["id"].clone();
    set_user_setting(g, "op-wh-set001", "lorebooks", json!([id])).await;
    assert_eq!(t.told("CRYPT-LORE").await, ONLY_SERA);

    set_user_setting(g, "op-wh-set002", "recall_earlier", json!(true)).await;
    for n in 0..3 {
        say_in(g, chat, &format!("op-wh-fill{n:02}"), "We ate bread.").await;
    }
    let last = say_in(g, chat, "op-wh-say002", "It is late.").await;
    say_in(g, chat, "op-wh-say003", "Where is the locket now?").await;
    // Shown to nobody as history: only recall can bring it back.
    save_summary(g, "op-wh-sum001", 0, "A SUMMARY", last).await;
    let p = preview_for(g, chat, t.sera).await;
    assert_eq!(p["recalled"][0]["message_id"], secret, "{p}");
    let p = preview_for(g, chat, t.ann).await;
    assert!(p.get("recalled").is_none(), "{p}");
    assert_eq!(t.told("opens the crypt").await, ONLY_SERA);
}

#[tokio::test]
async fn branches_and_copies_keep_it_private() {
    let t = Told::new().await;
    let chat = t.g.chat;
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    say_in(&t.g, chat, "op-wh-say002", "Dawn.").await;
    let body = json!({"op_id": "op-wh-side01", "text": "Dusk.", "parent_id": secret});
    let path = format!("/api/chats/{chat}/messages");
    ok(&t.g, &path, body).await;
    assert_eq!(t.told("Dusk.").await, [true, true]);
    assert_eq!(t.told("crypt").await, ONLY_SERA, "on a branch");
    let copies = [
        json!({"op_id": "op-wh-copy01"}),
        json!({"op_id": "op-wh-copy02", "upto": secret}),
    ];
    for body in copies {
        let made = ok(&t.g, &format!("/api/chats/{chat}/duplicate"), body).await;
        let copy = made["chat_id"].as_i64().unwrap();
        assert_eq!(t.told_in(copy, "crypt").await, ONLY_SERA);
        assert_eq!(t.told_in(copy, NOTICE).await, [false, true]);
    }
}

#[tokio::test]
async fn facts_are_learned_only_from_what_a_member_heard() {
    let t = Told::new().await;
    let chat = t.g.chat;
    let before = say_in(&t.g, chat, "op-wh-say001", "It rains.").await;
    t.whisper("op-wh-say002", SECRET, &[t.sera]).await;
    let after = say_in(&t.g, chat, "op-wh-say003", "Dawn.").await;
    for (n, (who, reads)) in [(t.ann, false), (t.sera, true)].into_iter().enumerate() {
        let body = json!({"op_id": format!("op-wh-fact{n:02}"), "character_id": who,
                          "range": {"first": before, "last": after}});
        let job = ok(&t.g, &format!("/api/chats/{chat}/memory/facts"), body).await;
        t.g.finished(job["id"].as_i64().unwrap()).await;
        let sent = t.g.fake.requests().last().unwrap()["prompt"].to_string();
        assert!(sent.contains("Dawn."), "{sent}");
        assert_eq!(sent.contains("crypt"), reads, "{sent}");
    }
}

/// Once the messages are gone, nothing says who heard them.
#[tokio::test]
async fn a_memory_of_a_purged_whisper_is_turned_off() {
    let t = Told::new().await;
    let (g, chat) = (&t.g, t.g.chat);
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let ranges = json!([{"first": secret, "last": secret}]);
    let mut notes = Vec::new();
    // Ann's are also in the trash, alone or with their book.
    for (n, (who, bin)) in [
        (t.sera, ""),
        (t.ann, ""),
        (t.ann, "memory"),
        (t.ann, "book"),
    ]
    .into_iter()
    .enumerate()
    {
        let book = t
            .book(&format!("op-wh-book{n:02}"), &format!("character:{who}"))
            .await;
        let body = json!({"op_id": format!("op-wh-note{n:02}"), "content": "CRYPT-NOTE",
                          "ranges": ranges});
        let m = ok(g, &format!("/api/memory/books/{book}/memories"), body).await;
        let id = m["id"].as_i64().unwrap();
        let sql = match bin {
            "memory" => format!("UPDATE memory_entries SET deleted_at = 1 WHERE id = {id}"),
            "book" => format!("UPDATE memory_books SET deleted_at = 1 WHERE id = {book}"),
            _ => String::new(),
        };
        run_sql(g, sql).await;
        notes.push((id, who == t.sera));
    }
    // A fact goes only to the character it is about.
    let shared = t
        .book("op-wh-book10", &format!("chat:{}", other_group(&t).await))
        .await;
    for (n, who) in [t.sera, t.ann].into_iter().enumerate() {
        let body = json!({"op_id": format!("op-wh-fact{n:02}"), "kind": "fact",
                          "character_id": who, "content": "Knows of the crypt."});
        let m = ok(g, &format!("/api/memory/books/{shared}/memories"), body).await;
        let id = m["id"].as_i64().unwrap();
        run_sql(
            g,
            format!(
                "UPDATE memory_entries SET extra = json_set(extra, '$.tells_of', json_array(
                     json_object('chat_id', {chat}, 'first', {secret}, 'last', {secret})))
                 WHERE id = {id}"
            ),
        )
        .await;
        notes.push((id, who == t.sera));
    }
    let (me, rev) = (g.me, chat_view(g, chat).await["rev"].as_i64().unwrap());
    g.h.store
        .write(rt_store::Durability::Full, move |tx| {
            use rt_store::trash::{self, Kind};
            trash::delete(tx, me, Kind::Chat, chat, rev)?;
            trash::purge(tx, me, Kind::Chat, chat).map(drop)
        })
        .await
        .unwrap();
    // Out of the trash again.
    for table in ["memory_entries", "memory_books"] {
        run_sql(g, format!("UPDATE {table} SET deleted_at = NULL")).await;
    }
    for (note, on) in notes {
        let me = g.me;
        let m =
            g.h.store
                .read(move |c| rt_store::memory::entries::memory(c, me, note))
                .await
                .unwrap();
        assert_eq!((m.enabled, m.chat_id), (on, None), "{}", m.id);
    }
}

async fn run_sql(g: &Gen, sql: String) {
    g.h.store
        .write(rt_store::Durability::Full, move |tx| {
            tx.execute_batch(&sql).map_err(Into::into)
        })
        .await
        .unwrap();
}

/// Another chat with the same two members.
async fn other_group(t: &Told) -> i64 {
    let made = ok(
        &t.g,
        &format!("/api/chats/{}/duplicate", t.g.chat),
        json!({"op_id": "op-wh-other1"}),
    )
    .await;
    made["chat_id"].as_i64().unwrap()
}

/// A fact that ended in a whisper still holds for one who did not hear it.
#[tokio::test]
async fn a_change_a_member_did_not_hear_is_none_to_them() {
    use rt_store::memory::{entries::End, item};
    let t = Told::new().await;
    let (g, chat) = (&t.g, t.g.chat);
    let open = say_in(g, chat, "op-wh-say001", "It rains.").await;
    let secret = t.whisper("op-wh-say002", SECRET, &[t.sera]).await;
    let book = t.book("op-wh-book01", &format!("chat:{chat}")).await;
    for (n, (who, at, holds)) in [
        (t.ann, secret, [false, true]),
        (t.ann, open, [false, false]),
        (t.sera, secret, [false, false]),
    ]
    .into_iter()
    .enumerate()
    {
        let text = format!("trusts nobody {n}");
        let body = json!({"op_id": format!("op-wh-fact{n:02}"), "kind": "fact",
                          "character_id": who, "content": text});
        let path = format!("/api/memory/books/{book}/memories");
        let made = ok(g, &path, body).await;
        let fact = (made["id"].as_i64().unwrap(), made["rev"].as_i64().unwrap());
        assert_eq!(t.told(&text).await, [who == t.sera, who == t.ann]);
        let me = g.me;
        let end = End {
            chat_id: chat,
            message_id: at,
            read: Vec::new(),
        };
        g.h.store
            .write(rt_store::Durability::Full, move |tx| {
                item::end(tx, me, fact, end).map(drop)
            })
            .await
            .unwrap();
        assert_eq!(t.told(&text).await, holds, "{n}");
    }
}

impl Told {
    /// What the model gets when the user has it continue one of their
    /// messages, and who hears the message after that.
    async fn continued(&self, op: &str, message: i64) -> (String, Value) {
        let (_, who) = self.reply(op, "continue", message).await;
        let sent = self.g.fake.requests().last().unwrap()["prompt"].to_string();
        (sent, who)
    }
}

/// The user's message has no character as its author, and Seraphina is the
/// first member (#1181).
#[tokio::test]
async fn a_continued_whisper_has_only_what_its_listener_heard() {
    let t = Told::new().await;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    t.whisper("op-wh-say002", "The bell is cracked.", &[t.ann])
        .await;
    let last = t.whisper("op-wh-say003", "And then", &[t.ann]).await;
    let (sent, who) = t.continued("op-wh-gen001", last).await;
    assert!(!sent.contains("crypt") && sent.contains(NOTICE), "{sent}");
    assert!(sent.contains("The bell is cracked."), "{sent}");
    assert_eq!(who, json!([t.ann]));

    // The inspector says whose ears it was made for.
    let body = json!({"kind": "continue", "target": last});
    let p = ok(&t.g, &format!("/api/chats/{}/prompt", t.g.chat), body).await;
    assert!(!p["prompt"].as_str().unwrap().contains("crypt"), "{p}");
    assert_eq!(p["left_out"]["name"], "Ann", "{p}");
    assert_eq!(p["left_out"]["unheard"], 1, "{p}");
}

#[tokio::test]
async fn a_continued_message_for_everybody_has_no_private_words() {
    let t = Told::new().await;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let last = say_in(&t.g, t.g.chat, "op-wh-say002", "And then").await;
    let (sent, who) = t.continued("op-wh-gen001", last).await;
    assert!(!sent.contains("crypt") && sent.contains(NOTICE), "{sent}");
    assert_eq!(who, Value::Null, "everybody still hears it");

    let body = json!({"kind": "continue", "target": last});
    let p = ok(&t.g, &format!("/api/chats/{}/prompt", t.g.chat), body).await;
    assert_eq!(p["left_out"]["name"], "Ann", "{p}");
}

#[tokio::test]
async fn a_continued_whisper_to_two_has_only_what_both_heard() {
    let t = Told::new().await;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    t.whisper("op-wh-say002", "The bell is cracked.", &[t.ann])
        .await;
    t.whisper("op-wh-say003", "It rains.", &[t.sera, t.ann])
        .await;
    let both = [t.sera, t.ann];
    let last = t.whisper("op-wh-say004", "And then", &both).await;
    let (sent, who) = t.continued("op-wh-gen001", last).await;
    assert!(!sent.contains("crypt"), "{sent}");
    assert!(!sent.contains("The bell is cracked."), "{sent}");
    assert!(sent.contains("It rains."), "{sent}");
    assert_eq!(who, json!(both));
}

/// It keeps only the character's name, so nothing says who wrote it.
#[tokio::test]
async fn a_continued_message_sent_as_a_member_has_no_private_words() {
    let t = Told::new().await;
    t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let path = format!("/api/chats/{}/messages", t.g.chat);
    for (n, heard_by) in [json!([]), json!([t.ann])].into_iter().enumerate() {
        let body = json!({"op_id": format!("op-wh-sent{n:02}"), "text": "And then",
                          "send_as": "character", "character_id": t.ann, "heard_by": heard_by});
        let last = ok(&t.g, &path, body).await["message"]["id"]
            .as_i64()
            .unwrap();
        // Written again, it is the same.
        for kind in ["continue", "swipe"] {
            let (_, who) = t.reply(&format!("op-wh-{kind}{n:02}"), kind, last).await;
            let sent = t.g.fake.requests().last().unwrap()["prompt"].to_string();
            assert!(!sent.contains("crypt"), "{kind}: {sent}");
            let same = if n == 0 {
                Value::Null
            } else {
                heard_by.clone()
            };
            assert_eq!(who, same, "{kind}");
        }
    }
}

#[tokio::test]
async fn a_continued_whisper_has_no_summary_or_memory_of_another() {
    let t = Told::new().await;
    let (g, chat) = (&t.g, t.g.chat);
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    let book = t.book("op-wh-book01", &format!("chat:{chat}")).await;
    memory_of(g, book, "op-wh-note01", "CRYPT-SCENE", secret, secret).await;
    save_summary(g, "op-wh-sum001", 0, "CRYPT-SUMMARY", secret).await;
    let to_ann = t.whisper("op-wh-say002", "And then", &[t.ann]).await;
    let (sent, _) = t.continued("op-wh-gen001", to_ann).await;
    assert!(!sent.contains("CRYPT-"), "{sent}");
    let to_sera = t.whisper("op-wh-say003", "And then", &[t.sera]).await;
    let (sent, _) = t.continued("op-wh-gen002", to_sera).await;
    assert!(
        sent.contains("CRYPT-SCENE") || sent.contains("CRYPT-SUMMARY"),
        "{sent}"
    );
}

/// Nobody else reads a solo chat, so its character's own memories stay.
#[tokio::test]
async fn a_continue_in_a_solo_chat_has_what_its_character_heard() {
    let t = Told::new().await;
    let secret = t.whisper("op-wh-say001", SECRET, &[t.sera]).await;
    for (n, (who, has)) in [(t.sera, true), (t.ann, false)].into_iter().enumerate() {
        let book = t
            .book(&format!("op-wh-book{n:02}"), &format!("character:{who}"))
            .await;
        let body = json!({"op_id": format!("op-wh-note{n:02}"), "content": "CRYPT-NOTE",
                          "ranges": [{"first": secret, "last": secret}]});
        let path = format!("/api/memory/books/{book}/memories");
        ok(&t.g, &path, body).await;
        let solo = solo_chat(&t.g, &format!("op-wh-solo{n:02}"), who).await;
        let last = say_in(&t.g, solo, &format!("op-wh-open{n:02}"), "And then").await;
        let body =
            json!({"op_id": format!("op-wh-cont{n:02}"), "kind": "continue", "target": last});
        let job = ok(&t.g, &format!("/api/chats/{solo}/generate"), body).await;
        t.g.finished(job["id"].as_i64().unwrap()).await;
        let sent = t.g.fake.requests().last().unwrap()["prompt"].to_string();
        assert_eq!(sent.contains("CRYPT-NOTE"), has, "{sent}");
    }
}

/// #1263: the prompt is open to be edited while the message is made private.
#[tokio::test]
async fn an_edited_prompt_says_what_it_was_made_from_once() {
    let t = Told::new().await;
    let secret = t.whisper("op-ed-say01", SECRET, &[]).await;
    let opened = preview_for(&t.g, t.g.chat, t.ann).await;
    assert!(opened["prompt"].as_str().unwrap().contains(SECRET));
    t.hears("op-ed-hear1", secret, &[t.sera]).await;

    let send = async |op: &str, keys: &[&str]| {
        let mut body = json!({"kind": "new", "target": t.ann});
        for key in keys {
            body[*key] = opened[*key].clone();
        }
        let (s, j) = t.g.generate(op, body).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let job = t.g.finished(j["id"].as_i64().unwrap()).await;
        t.g.message(job["message_id"].as_i64().unwrap()).await
    };
    // An older tab does not say it, and a prompt built here does not need it.
    for (op, key) in [("op-ed-send1", "prompt"), ("op-ed-send2", "heard")] {
        let reply = send(op, &[key]).await;
        assert!(reply["heard_by"].is_null(), "{reply}");
    }
    let reply = send("op-ed-send3", &["prompt", "heard"]).await;
    assert_eq!(reply["heard_by"], json!([t.sera, t.ann]));
    // The answer was lost, and the client asks again.
    let again = send("op-ed-send3", &["prompt", "heard"]).await;
    assert_eq!(again, reply);
}

/// #1250: the words come from a memory of a message in another chat.
#[tokio::test]
async fn an_edited_prompt_says_which_messages_its_memories_tell_of() {
    let t = Told::new().await;
    let secret = say_in(&t.g, t.g.chat, "op-em-say01", SECRET).await;
    let book = t.book("op-em-book1", &format!("character:{}", t.ann)).await;
    let body = json!({"op_id": "op-em-note1", "content": "CRYPT-NOTE",
                      "ranges": [{"first": secret, "last": secret}]});
    ok(&t.g, &format!("/api/memory/books/{book}/memories"), body).await;
    let chat = other_group(&t).await;
    // The copy has the message too, under another id.
    let opened = preview_for(&t.g, chat, t.ann).await;
    assert!(opened["prompt"].as_str().unwrap().contains("CRYPT-NOTE"));
    t.hears("op-em-hear1", secret, &[t.sera]).await;
    let body = json!({"op_id": "op-em-send1", "kind": "new", "target": t.ann,
                      "prompt": opened["prompt"], "heard": opened["heard"]});
    let job = ok(&t.g, &format!("/api/chats/{chat}/generate"), body).await;
    let job = t.g.finished(job["id"].as_i64().unwrap()).await;
    let reply = t.g.message(job["message_id"].as_i64().unwrap()).await;
    assert_eq!(reply["heard_by"], json!([t.sera, t.ann]));
}
