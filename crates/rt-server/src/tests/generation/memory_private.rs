// SPDX-License-Identifier: AGPL-3.0-or-later

//! Drafts made from memories of another chat that is deleted for good before
//! they are saved (#1326). Nothing can tell any more who did not hear a
//! private message in it, so what would have been turned off then, had it
//! been saved, is saved turned off.

use super::knowledge::member;
use super::memory_combine::{ask, combine_path, combined, id, memory, new_book, scene};
use super::memory_drafts::{cancel, draft_ids, ok, prompt, rewrite, save, scripted};
use super::*;
use rt_store::memory::entries::{self, NewMemory};
use rt_store::memory::{Range, Told};

const TEXT: &str = "The locket opens the crypt.";

/// A group of Seraphina and Ann with one message, and a chat with Ann alone,
/// which `g` is about. Ann's own book has a memory of that message, `told`,
/// and another one, `plain`.
struct World {
    g: Gen,
    sera: i64,
    ann: i64,
    group: i64,
    message: i64,
    book: i64,
    told: i64,
    plain: i64,
}

impl World {
    async fn new(private: bool) -> World {
        World::with(private, setup(&[TEXT], 1).await).await
    }

    async fn with(private: bool, mut g: Gen) -> World {
        let group = g.chat;
        let view = chat_view(&g, group).await;
        let sera = view["members"][0]["character_id"].as_i64().unwrap();
        let ann = named_character(&g.h.store, g.me, "Ann", "A sailor.").await;
        member(&g, group, "", "op-mp-mem001", json!({"character_id": ann})).await;
        let heard_by = if private { vec![sera] } else { Vec::new() };
        let body = json!({"op_id": "op-mp-say001", "text": TEXT, "heard_by": heard_by});
        let path = format!("/api/chats/{group}/messages");
        let message = id(&ok(&g, &path, body).await["message"]);

        let body = json!({"op_id": "op-mp-chat01", "character_id": ann});
        g.chat = ok(&g, "/api/chats", body).await["chat_id"]
            .as_i64()
            .unwrap();
        let book = new_book(&g, "op-mp-book01", &format!("character:{ann}")).await;
        let told = id(&scene(&g, book, "Told", Some((message, message))).await);
        let plain = id(&scene(&g, book, "Plain", None).await);
        World {
            g,
            sera,
            ann,
            group,
            message,
            book,
            told,
            plain,
        }
    }

    /// As [`World::new`], but `told` covers nothing and only tells of it.
    async fn only_tells(private: bool) -> World {
        let mut w = World::new(private).await;
        let (me, book, group, at) = (w.g.me, w.book, w.group, w.message);
        let write = w.g.h.store.write(rt_store::Durability::Full, move |c| {
            let n = NewMemory {
                content: "Beside text.".into(),
                tells_of: vec![Told {
                    chat_id: group,
                    range: Range {
                        first: at,
                        last: at,
                    },
                    source: false,
                    apart: false,
                }],
                ..NewMemory::default()
            };
            Ok(entries::create(c, me, book, &n)?.id)
        });
        w.told = write.await.unwrap();
        w
    }

    async fn heard_by(&self, op: &str, who: &[i64]) {
        let rev = self.g.message(self.message).await["rev"].clone();
        let body = json!({"op_id": op, "base_rev": rev, "heard_by": who});
        ok(
            &self.g,
            &format!("/api/messages/{}/edit", self.message),
            body,
        )
        .await;
    }

    /// Deletes the group chat for good.
    async fn purge(&self) {
        purge(&self.g, "op-mp-gone", self.group).await;
    }

    async fn combined(&self, op: &str) -> i64 {
        combined(&self.g, op, self.book, &[self.told, self.plain]).await
    }

    async fn on(&self, id: i64) -> bool {
        memory(&self.g, id).await["enabled"].as_bool().unwrap()
    }

    async fn topic(&self, op: &str) -> i64 {
        let path = format!("/api/chats/{}/memory/topics", self.g.chat);
        let body = json!({"op_id": op, "book_id": self.book, "topic": "The locket"});
        let job = id(&ok(&self.g, &path, body).await);
        self.g.finished(job).await;
        job
    }

    async fn update(&self, op: &str, entry: i64) -> i64 {
        let path = format!("/api/chats/{}/memory/topics/{entry}/update", self.g.chat);
        let job = id(&ok(&self.g, &path, json!({"op_id": op})).await);
        self.g.finished(job).await;
        job
    }
}

async fn purge(g: &Gen, op: &str, chat: i64) {
    let rev = chat_view(g, chat).await["rev"].clone();
    let body = json!({"op_id": format!("{op}-del"), "kind": "chat", "id": chat, "base_rev": rev});
    ok(g, "/api/trash/delete", body).await;
    let body = json!({"op_id": format!("{op}-pur"), "kind": "chat", "id": chat, "base_rev": 0});
    assert_eq!(ok(g, "/api/trash/purge", body).await["purged"], true);
}

/// Saves a draft as it is, whatever changed, and returns the memory.
async fn saved(g: &Gen, op: &str, draft: i64) -> i64 {
    let body = json!({"content": TEXT, "mode": "always", "changed_ok": true});
    id(&save(g, op, draft, body).await["memory"])
}

#[tokio::test]
async fn an_arc_of_a_private_message_is_saved_off_once_its_chat_is_gone() {
    for w in [World::new(true).await, World::only_tells(true).await] {
        let draft = w.combined("op-mp-start1").await;
        w.purge().await;
        assert!(!w.on(w.told).await);
        let arc = saved(&w.g, "op-mp-save01", draft).await;
        assert!(!w.on(arc).await);
        assert!(!prompt(&w.g).await.contains(TEXT));
    }
}

/// It does not note what its sources told of (#1086). They still say so when
/// the chat goes.
#[tokio::test]
async fn an_arc_from_an_older_version_is_saved_off_too() {
    let w = World::only_tells(true).await;
    let draft = w.combined("op-mp-start1").await;
    let older = w.g.h.store.write(rt_store::Durability::Full, move |c| {
        c.execute(
            "UPDATE generations SET detail = json_remove(detail, '$.told') WHERE id = ?1",
            [draft],
        )?;
        Ok(())
    });
    older.await.unwrap();
    w.purge().await;
    let arc = saved(&w.g, "op-mp-save01", draft).await;
    assert!(!w.on(arc).await);
}

#[tokio::test]
async fn an_arc_of_what_she_heard_is_saved_on_though_its_chat_is_gone() {
    for w in [World::new(false).await, World::only_tells(false).await] {
        let draft = w.combined("op-mp-start1").await;
        w.purge().await;
        let arc = saved(&w.g, "op-mp-save01", draft).await;
        assert!(w.on(arc).await);
        assert!(prompt(&w.g).await.contains(TEXT));
    }
    // Private, but she is one of those who heard it.
    let w = World::new(false).await;
    w.heard_by("op-mp-hear01", &[w.ann]).await;
    let draft = w.combined("op-mp-start1").await;
    w.purge().await;
    let arc = saved(&w.g, "op-mp-save01", draft).await;
    assert!(w.on(arc).await);
}

/// Saving late leaves the book as saving first does.
#[tokio::test]
async fn the_book_is_the_same_whether_the_chat_goes_before_or_after_the_save() {
    let mut all = Vec::new();
    for late in [false, true] {
        let w = World::new(true).await;
        let draft = w.combined("op-mp-start1").await;
        if late {
            w.purge().await;
        }
        let arc = saved(&w.g, "op-mp-save01", draft).await;
        if !late {
            w.purge().await;
        }
        all.push([w.on(arc).await, w.on(w.told).await, w.on(w.plain).await]);
    }
    assert_eq!(all, [[false; 3]; 2]);
}

#[tokio::test]
async fn who_heard_it_counts_as_it_was_when_the_chat_went() {
    for private in [true, false] {
        let w = World::new(!private).await;
        let draft = w.combined("op-mp-start1").await;
        let now = if private { vec![w.sera] } else { Vec::new() };
        w.heard_by("op-mp-hear01", &now).await;
        w.purge().await;
        let arc = saved(&w.g, "op-mp-save01", draft).await;
        assert_eq!(w.on(arc).await, !private);
    }
}

#[tokio::test]
async fn an_arc_still_being_written_when_the_chat_goes_is_saved_off() {
    let long: Vec<&str> = std::iter::once(TEXT).chain([" more"; 200]).collect();
    let w = World::with(true, scripted(&[&long], 20).await).await;
    let start = ask("op-mp-start1", w.book, &[w.told, w.plain]);
    let job = id(&ok(&w.g, &combine_path(&w.g), start).await);
    w.g.wait(job, |j| !j["output"].as_str().unwrap_or("").is_empty())
        .await;
    w.purge().await;
    cancel(&w.g, "op-mp-stop01", job).await;
    let arc = saved(&w.g, "op-mp-save01", job).await;
    assert!(!w.on(arc).await);
}

/// The sources keep their words, and nothing else says what they tell of.
#[tokio::test]
async fn an_arc_written_again_after_the_chat_is_gone_is_saved_off() {
    let w = World::new(true).await;
    let first = w.combined("op-mp-start1").await;
    w.purge().await;
    let second = rewrite(&w.g, "op-mp-again1", first).await;
    w.g.finished(second).await;
    assert_eq!(draft_ids(&w.g).await, [second]);
    let arc = saved(&w.g, "op-mp-save01", second).await;
    assert!(!w.on(arc).await);
}

/// SQLite gives the id of a deleted chat to the next one.
#[tokio::test]
async fn a_later_chat_with_the_same_id_does_not_turn_an_arc_off() {
    let w = World::new(false).await;
    let g = &w.g;
    // The newest chat, so its id is the one given out again.
    let body = json!({"op_id": "op-mp-chat02", "character_ids": [w.sera, w.ann]});
    let other = ok(g, "/api/chats/group", body).await["chat_id"]
        .as_i64()
        .unwrap();
    let body = json!({"op_id": "op-mp-say002", "text": "Hello."});
    let said = ok(g, &format!("/api/chats/{other}/messages"), body).await;
    let at = id(&said["message"]);
    let one = id(&scene(g, w.book, "One", Some((at, at))).await);
    let draft = combined(g, "op-mp-start1", w.book, &[one, w.plain]).await;
    purge(g, "op-mp-old", other).await;
    let long_ago = g.h.store.write(rt_store::Durability::Full, move |c| {
        c.execute(
            "UPDATE generations SET created_at = created_at - 60 WHERE id = ?1",
            [draft],
        )?;
        Ok(())
    });
    long_ago.await.unwrap();

    let body = json!({"op_id": "op-mp-chat03", "character_ids": [w.sera, w.ann]});
    let again = ok(g, "/api/chats/group", body).await["chat_id"]
        .as_i64()
        .unwrap();
    assert_eq!(again, other, "the test needs the same id");
    for n in 0..3 {
        let body =
            json!({"op_id": format!("op-mp-psst{n}"), "text": "Psst.", "heard_by": [w.sera]});
        ok(g, &format!("/api/chats/{again}/messages"), body).await;
    }
    purge(g, "op-mp-new", again).await;
    let arc = saved(g, "op-mp-save01", draft).await;
    assert!(w.on(arc).await);
}

#[tokio::test]
async fn a_topic_of_a_private_message_is_saved_off_once_its_chat_is_gone() {
    for private in [true, false] {
        let w = World::new(private).await;
        let draft = w.topic("op-mp-topic1").await;
        w.purge().await;
        let entry = saved(&w.g, "op-mp-save01", draft).await;
        assert_eq!(w.on(entry).await, !private);
        assert_eq!(prompt(&w.g).await.contains(TEXT), !private);
    }
}

/// The entry told of nothing private until this update.
#[tokio::test]
async fn an_update_that_brings_a_private_message_into_a_topic_turns_it_off() {
    for private in [true, false] {
        let mut w = World::new(private).await;
        let rev = memory(&w.g, w.told).await["rev"].clone();
        let body =
            json!({"op_id": "op-mp-del001", "kind": "memory", "id": w.told, "base_rev": rev});
        ok(&w.g, "/api/trash/delete", body).await;
        let draft = w.topic("op-mp-topic1").await;
        let entry = saved(&w.g, "op-mp-save01", draft).await;
        let at = Some((w.message, w.message));
        w.told = id(&scene(&w.g, w.book, "News", at).await);
        let draft = w.update("op-mp-topic2", entry).await;
        w.purge().await;
        assert!(w.on(entry).await, "its text tells of nothing private yet");

        let rev = memory(&w.g, entry).await["rev"].clone();
        let more = json!({"content": "Now with news.", "base_rev": rev, "changed_ok": true});
        save(&w.g, "op-mp-save02", draft, more).await;
        assert_eq!(w.on(entry).await, !private);
        assert_eq!(prompt(&w.g).await.contains("Now with news."), !private);
    }
}
