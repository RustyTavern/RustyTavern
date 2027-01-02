// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memory books (MEM-01): revisions and versions, what a memory covers and
//! where it applies, the out of date mark, the trash and copies of a chat.

use rt_core::settings::Scope;
use rt_store::chats::AuthorKind;
use rt_store::conversation::{self as conv, Edit, NewTurn};
use rt_store::library::{self, NewVersion};
use rt_store::memory::books::{self, BookPatch};
use rt_store::memory::entries::{self, MadeFrom, Memory, MemoryPatch, Mode, NewMemory, Place};
use rt_store::memory::{self, NewSummary, Range, Source, Told, books_for_prompt, combine, topic};
use rt_store::presence;
use rt_store::rusqlite::{Connection, Transaction, params};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError};
use serde_json::{Value, json};

struct World {
    _dir: tempfile::TempDir,
    store: Store,
}

/// Runs `f` with the user, a second user, a character and a chat with it
/// that has only the greeting.
async fn with(
    f: impl FnOnce(&Transaction<'_>, i64, i64, i64, i64) -> rt_store::Result<()> + Send + 'static,
) {
    let dir = tempfile::tempdir().unwrap();
    let w = World {
        store: Store::open(dir.path()).unwrap(),
        _dir: dir,
    };
    w.store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let other = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            let sera = character(tx, user, "Seraphina");
            let chat = conv::create_chat(tx, user, sera, None)?.chat_id;
            f(tx, user, other, sera, chat)
        })
        .await
        .unwrap();
}

fn character(c: &Connection, user: i64, name: &str) -> i64 {
    let card = format!(
        r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}","first_mes":"Welcome."}}}}"#
    );
    let v = NewVersion {
        spec: "v2",
        name,
        creator: None,
        image_hash: None,
        image_animated: false,
        card_json: card.as_bytes(),
        v2_companion: None,
        assets: None,
        source_ref: None,
        reason: "test",
    };
    library::create_character(c, user, false, &v).unwrap().0
}

fn say_after(c: &Connection, user: i64, chat: i64, text: &str, parent: Option<i64>) -> i64 {
    let turn = NewTurn {
        images: &[],
        author: AuthorKind::User,
        author_id: None,
        author_name: "Alice",
        text,
        parent_id: parent,
        heard_by: &[],
        extra: None,
    };
    conv::append(c, user, chat, &turn).unwrap().message.id
}

fn say(c: &Connection, user: i64, chat: i64, text: &str) -> i64 {
    say_after(c, user, chat, text, None)
}

fn covers(first: i64, last: i64) -> Vec<Range> {
    vec![Range { first, last }]
}

fn text(content: &str, ranges: Vec<Range>) -> NewMemory {
    NewMemory {
        content: content.into(),
        ranges,
        ..NewMemory::default()
    }
}

fn titles(c: &Connection, user: i64, chat: i64, who: Option<i64>, end: i64) -> Vec<String> {
    books_for_prompt(c, user, chat, who, false, Some(end))
        .unwrap()
        .into_iter()
        .map(|f| f.memory.content)
        .collect()
}

fn invalid<T: std::fmt::Debug>(r: rt_store::Result<T>, says: &str) {
    let err = r.unwrap_err();
    assert!(
        matches!(&err, StoreError::Invalid(m) if m.contains(says)),
        "{err}"
    );
}

fn missing<T: std::fmt::Debug>(r: rt_store::Result<T>) {
    let err = r.unwrap_err();
    assert!(matches!(err, StoreError::NotFound(_)), "{err}");
}

fn events(c: &Connection, kind: &str) -> i64 {
    c.query_row(
        "SELECT count(*) FROM events WHERE kind = ?1",
        params![kind],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn books_have_one_place_and_a_place_has_several() {
    with(|c, u, bob, sera, chat| {
        let a = books::create(c, u, " Scenes ", Scope::Chat(chat), 0)?;
        assert_eq!((a.name.as_str(), a.rev, a.memories), ("Scenes", 1, 0));
        let b = books::create(c, u, "Facts", Scope::Chat(chat), 5)?;
        let s = books::create(c, u, "Sera", Scope::Character(sera), 0)?;
        let ids = |l: Vec<books::MemoryBook>| l.iter().map(|b| b.id).collect::<Vec<_>>();
        assert_eq!(ids(books::in_scope(c, u, Scope::Chat(chat))?), [a.id, b.id]);
        assert_eq!(ids(books::list(c, u)?), [a.id, b.id, s.id]);
        let full = books::for_chat(c, u, chat)?;
        assert_eq!(full.len(), 3, "the character's book too");

        invalid(
            books::create(c, u, "x", Scope::User, 0),
            "cannot be attached",
        );
        invalid(books::create(c, u, "  ", Scope::Chat(chat), 0), "name");
        for priority in [i64::MIN, i64::MAX, 1_000_001] {
            let r = books::create(c, u, "x", Scope::Chat(chat), priority);
            invalid(r, "priority must be between");
        }
        missing(books::create(c, u, "x", Scope::Chat(999), 0));
        // Another user sees and reaches none of it.
        missing(books::create(c, bob, "x", Scope::Chat(chat), 0));
        missing(books::full(c, bob, a.id));
        assert!(books::list(c, bob)?.is_empty());

        let moved = BookPatch {
            scope: Some(Scope::Character(sera)),
            ..BookPatch::default()
        };
        let a = books::update(c, u, a.id, 1, &moved)?;
        assert_eq!((a.scope, a.rev), (Scope::Character(sera), 2));
        assert_eq!(a.name, "Scenes");
        let err = books::update(c, u, a.id, 1, &BookPatch::default()).unwrap_err();
        match err {
            StoreError::Conflict { current, .. } => {
                assert_eq!(current.unwrap()["name"], "Scenes");
            }
            e => panic!("{e}"),
        }
        assert!(events(c, "memory_book") >= 4);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_memory_keeps_every_text_and_restores_any() {
    with(|c, u, bob, _, chat| {
        let id = say(c, u, chat, "one");
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let first = NewMemory {
            title: "Gate".into(),
            keywords: vec![" gate ".into(), "gate".into(), String::new()],
            source: Source::Generated,
            connection_id: Some(4),
            prompt: Some("Write it.".into()),
            ..text("They met.", covers(id, id))
        };
        let m = entries::create(c, u, book, &first)?;
        assert_eq!((m.rev, m.order, m.mode), (1, 100, Mode::Always));
        assert_eq!(m.keywords, ["gate"]);
        assert_eq!(m.chat_id, Some(chat));
        assert!(m.enabled);
        assert_eq!(entries::create(c, u, book, &text("B", vec![]))?.order, 110);
        missing(entries::create(c, bob, book, &text("B", vec![])));

        // A switch alone is a revision without a version.
        let off = MemoryPatch {
            enabled: Some(false),
            mode: Some(Mode::Keyword),
            place: Some(Place::Depth),
            order: Some(7),
            ..MemoryPatch::default()
        };
        let m = entries::update(c, u, m.id, 1, &off)?;
        assert_eq!((m.rev, m.enabled, m.source), (2, false, Source::Generated));
        assert_eq!(entries::versions(c, u, m.id)?.len(), 1);

        let edit = MemoryPatch {
            content: Some("They met twice.".into()),
            keywords: Some(vec![]),
            ranges: Some(vec![]),
            ..MemoryPatch::default()
        };
        let m = entries::update(c, u, m.id, 2, &edit)?;
        assert_eq!(
            (m.rev, m.source, m.connection_id),
            (3, Source::Manual, None)
        );
        assert_eq!((m.prompt, m.chat_id), (None, None));
        let revs = |v: Vec<entries::MemoryVersion>| v.iter().map(|v| v.rev).collect::<Vec<_>>();
        assert_eq!(revs(entries::versions(c, u, m.id)?), [3, 1]);

        // Stale: refused, with what is there now.
        match entries::update(c, u, m.id, 2, &edit).unwrap_err() {
            StoreError::Conflict { current, .. } => {
                assert_eq!(current.unwrap()["content"], "They met twice.");
            }
            e => panic!("{e}"),
        }
        assert!(matches!(
            entries::restore(c, u, m.id, 1, 2).unwrap_err(),
            StoreError::Conflict { .. }
        ));
        missing(entries::restore(c, u, m.id, 2, 3));

        let m = entries::restore(c, u, m.id, 1, 3)?;
        assert_eq!((m.rev, m.content.as_str()), (4, "They met."));
        assert_eq!((m.title.as_str(), m.keywords.len()), ("Gate", 1));
        assert_eq!((m.ranges, m.chat_id), (covers(id, id), Some(chat)));
        assert_eq!((m.source, m.connection_id), (Source::Generated, Some(4)));
        // The switches are not part of the text.
        assert_eq!((m.enabled, m.mode, m.order), (false, Mode::Keyword, 7));
        assert_eq!(revs(entries::versions(c, u, m.id)?), [4, 3, 1]);

        invalid(entries::create(c, u, book, &text(" \n", vec![])), "empty");
        let big = "x".repeat(entries::MAX_CONTENT_BYTES + 1);
        invalid(entries::create(c, u, book, &text(&big, vec![])), "at most");
        let deep = MemoryPatch {
            depth: Some(-1),
            ..MemoryPatch::default()
        };
        invalid(entries::update(c, u, m.id, 4, &deep), "depth");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn what_it_covers_is_on_one_branch_of_one_chat() {
    with(|c, u, bob, sera, chat| {
        let ids: Vec<i64> = (0..5).map(|_| say(c, u, chat, "line")).collect();
        let side = say_after(c, u, chat, "side", Some(ids[1]));
        let elsewhere = conv::create_chat(c, u, sera, None)?.chat_id;
        let far = say(c, u, elsewhere, "far");
        let theirs = character(c, bob, "Bo");
        let theirs = conv::create_chat(c, bob, theirs, None)?.chat_id;
        let theirs = say(c, bob, theirs, "secret");
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;

        let two = vec![
            Range {
                first: ids[0],
                last: ids[1],
            },
            Range {
                first: ids[3],
                last: ids[4],
            },
        ];
        let m = entries::create(c, u, book, &text("Both.", two.clone()))?;
        assert_eq!(m.ranges, two);
        let used = books_for_prompt(c, u, chat, None, false, Some(ids[4]))?;
        let mut covered = used[0].covered.clone();
        covered.sort_unstable();
        assert_eq!(covered, [ids[0], ids[1], ids[3], ids[4]]);

        for bad in [
            covers(ids[1], ids[0]),
            covers(ids[3], side),
            covers(far, ids[4]),
            covers(ids[0], far),
            vec![two[1], two[0]],
            vec![covers(ids[0], ids[2])[0], covers(ids[2], ids[3])[0]],
        ] {
            let r = entries::create(c, u, book, &text("x", bad.clone()));
            assert!(matches!(r, Err(StoreError::Invalid(_))), "{bad:?}: {r:?}");
        }
        missing(entries::create(
            c,
            u,
            book,
            &text("x", covers(theirs, theirs)),
        ));
        missing(entries::create(c, u, book, &text("x", covers(9999, 9999))));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn where_a_memory_applies() {
    with(|c, u, _, sera, chat| {
        let a = say(c, u, chat, "a");
        let b = say(c, u, chat, "b");
        let side = say_after(c, u, chat, "side", Some(a));
        let own = books::create(c, u, "Own", Scope::Chat(chat), 0)?.id;
        let hers = books::create(c, u, "Hers", Scope::Character(sera), 0)?.id;
        entries::create(c, u, own, &text("plain", vec![]))?;
        entries::create(c, u, own, &text("up to b", covers(a, b)))?;
        entries::create(c, u, hers, &text("hers, b", covers(b, b)))?;
        let off = entries::create(c, u, own, &text("off", vec![]))?;
        let patch = MemoryPatch {
            enabled: Some(false),
            ..MemoryPatch::default()
        };
        entries::update(c, u, off.id, 1, &patch)?;

        assert_eq!(
            titles(c, u, chat, Some(sera), b),
            ["plain", "up to b", "hers, b"]
        );
        // The other branch did not get to b.
        assert_eq!(titles(c, u, chat, Some(sera), side), ["plain"]);
        assert_eq!(titles(c, u, chat, Some(sera), a), ["plain"]);
        // Someone else replies.
        assert_eq!(titles(c, u, chat, None, b), ["plain", "up to b"]);
        // Another chat with her: her book always counts, covering nothing.
        let next = conv::create_chat(c, u, sera, None)?.chat_id;
        let end = say(c, u, next, "hi");
        let used = books_for_prompt(c, u, next, Some(sera), false, Some(end))?;
        assert_eq!(used.len(), 1);
        assert!(used[0].covered.is_empty());

        // With her in the trash her memories still count in this chat, and
        // its list says so.
        let listed = || -> rt_store::Result<Vec<i64>> {
            let books = books::for_chat(c, u, chat)?;
            Ok(books.iter().map(|b| b.book.id).collect())
        };
        assert_eq!(listed()?, [own, hers]);
        let rev = c.query_row("SELECT rev FROM characters WHERE id = ?1", [sera], |r| {
            r.get(0)
        })?;
        trash::delete(c, u, Kind::Character, sera, rev)?;
        assert_eq!(titles(c, u, chat, Some(sera), b).len(), 3);
        assert_eq!(listed()?, [own, hers]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn changing_a_covered_message_marks_it_out_of_date() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..4).map(|_| say(c, u, chat, "line")).collect();
        let side = say_after(c, u, chat, "side", Some(ids[0]));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let m = entries::create(c, u, book, &text("ab", covers(ids[0], ids[1])))?;
        let gap = vec![covers(ids[0], ids[0])[0], covers(ids[3], ids[3])[0]];
        let gap = entries::create(c, u, book, &text("a d", gap))?;
        let stale = |id: i64| entries::memory(c, u, id).unwrap().stale;
        let change = |id: i64, rev: i64| {
            let e = Edit {
                text: Some("changed".into()),
                ..Edit::default()
            };
            conv::edit(c, u, id, rev, &e).unwrap();
        };
        change(ids[2], 1);
        change(side, 1);
        assert!(!stale(m.id) && !stale(gap.id));
        change(ids[1], 1);
        assert!(stale(m.id) && !stale(gap.id), "only the one that covers it");
        let now = entries::memory(c, u, m.id)?;
        assert_eq!((now.rev, now.content.as_str()), (1, "ab"));

        // A switch or an older text does not make it right again.
        let title = MemoryPatch {
            title: Some("t".into()),
            ..MemoryPatch::default()
        };
        assert!(entries::update(c, u, m.id, 1, &title)?.stale);
        assert!(entries::restore(c, u, m.id, 1, 2)?.stale);
        let same = MemoryPatch {
            content: Some("ab".into()),
            ..MemoryPatch::default()
        };
        assert!(!entries::update(c, u, m.id, 3, &same)?.stale);

        // One that covers other messages again: a change to those was not
        // noted while it did not cover them.
        let moved = entries::create(c, u, book, &text("moved", covers(ids[2], ids[2])))?;
        let to = |ranges| MemoryPatch {
            ranges: Some(ranges),
            ..MemoryPatch::default()
        };
        entries::update(c, u, moved.id, 1, &to(covers(ids[3], ids[3])))?;
        change(ids[2], 2);
        assert!(!stale(moved.id));
        assert!(entries::restore(c, u, moved.id, 1, 2)?.stale);
        // Somebody said that this very text is right for these messages.
        assert!(!entries::update(c, u, moved.id, 3, &to(covers(ids[2], ids[2])))?.stale);
        assert!(!entries::restore(c, u, moved.id, 1, 4)?.stale);
        entries::update(c, u, moved.id, 5, &to(vec![]))?;

        // Deleting does it too, also for one in the trash.
        trash::delete(c, u, Kind::Memory, gap.id, 1)?;
        conv::delete_messages(c, u, chat, &[(ids[3], 1)])?;
        trash::restore(c, u, Kind::Memory, gap.id)?;
        assert!(stale(gap.id));
        // Its other fields can still change with that message gone.
        let g = entries::memory(c, u, gap.id)?;
        entries::update(c, u, g.id, g.rev, &title)?;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn trash_restore_and_purge() {
    with(|c, u, bob, sera, chat| {
        let a = say(c, u, chat, "a");
        memory::save_summary(
            c,
            u,
            chat,
            0,
            &NewSummary {
                content: "Sum.",
                last_message_id: a,
                source: Source::Manual,
                connection_id: None,
                prompt: None,
            },
        )?;
        let summary: i64 = c.query_row(
            "SELECT id FROM memory_entries WHERE kind = 'summary'",
            [],
            |r| r.get(0),
        )?;
        memory::clear_summary(c, u, chat, 1)?;
        // A summary is not a memory: the trash neither shows nor takes it.
        assert!(trash::list(c, u)?.is_empty());
        missing(trash::delete(c, u, Kind::Memory, summary, 2));
        missing(trash::purge(c, u, Kind::Memory, summary));

        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?;
        let m = entries::create(c, u, book.id, &text("They met at the gate.", covers(a, a)))?;
        missing(trash::delete(c, bob, Kind::Memory, m.id, 1));
        assert!(matches!(
            trash::delete(c, u, Kind::Memory, m.id, 9).unwrap_err(),
            StoreError::Conflict { .. }
        ));
        trash::delete(c, u, Kind::Memory, m.id, 1)?;
        missing(entries::memory(c, u, m.id));
        assert!(titles(c, u, chat, None, a).is_empty());
        let names: Vec<String> = trash::list(c, u)?.into_iter().map(|i| i.name).collect();
        assert_eq!(names, ["They met at the gate. (Scenes)"]);
        assert_eq!(books::book(c, u, book.id)?.memories, 0);

        trash::delete(c, u, Kind::MemoryBook, book.id, 1)?;
        invalid(
            trash::restore(c, u, Kind::Memory, m.id),
            "restore the book first",
        );
        trash::restore(c, u, Kind::MemoryBook, book.id)?;
        assert_eq!(trash::restore(c, u, Kind::Memory, m.id)?, 3);
        assert_eq!(titles(c, u, chat, None, a), ["They met at the gate."]);
        trash::delete(c, u, Kind::MemoryBook, book.id, 3)?;
        assert!(titles(c, u, chat, None, a).is_empty());
        missing(entries::memory(c, u, m.id));
        trash::restore(c, u, Kind::MemoryBook, book.id)?;

        // Her book remembers this chat, and stays when the chat goes.
        let hers = books::create(c, u, "Hers", Scope::Character(sera), 0)?;
        let told = |chat_id| memory::Told {
            chat_id,
            range: covers(a, a)[0],
            source: false,
            apart: false,
        };
        let new = NewMemory {
            tells_of: vec![told(chat), told(chat + 1)],
            ..text("Kept.", covers(a, a))
        };
        let kept = entries::create(c, u, hers.id, &new)?;
        let rev: i64 = c.query_row("SELECT rev FROM chats WHERE id = ?1", [chat], |r| r.get(0))?;
        trash::delete(c, u, Kind::Chat, chat, rev)?;
        assert!(trash::purge(c, u, Kind::Chat, chat)?);
        missing(books::book(c, u, book.id));
        let kept = entries::memory(c, u, kept.id)?;
        assert_eq!((kept.chat_id, kept.ranges.len()), (None, 0));
        assert_eq!(kept.rev, 2, "open tabs take the change");
        assert!(entries::versions(c, u, kept.id)?[0].ranges.is_empty());
        assert_eq!(kept.tells_of, [told(chat + 1)]);
        assert_eq!(entries::versions(c, u, kept.id)?[0].tells_of, kept.tells_of);

        let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("SELECT count(*) FROM memory_entries"), 1);
        assert_eq!(count("SELECT count(*) FROM memory_entry_versions"), 1);

        // A cleanup pass takes what is old, and only from the trash.
        trash::delete(c, u, Kind::Memory, kept.id, kept.rev)?;
        c.execute(
            "UPDATE memory_entries SET deleted_at = 1 WHERE deleted_at IS NOT NULL",
            [],
        )?;
        assert_eq!(trash::purge_expired(c, 1000)?.1, 1);
        assert_eq!(count("SELECT count(*) FROM memory_entry_versions"), 0);
        assert_eq!(count("SELECT count(*) FROM memory_books"), 1);

        // Its character goes for good, and so does the book.
        let rev: i64 = c.query_row("SELECT rev FROM characters WHERE id = ?1", [sera], |r| {
            r.get(0)
        })?;
        trash::delete(c, u, Kind::Character, sera, rev)?;
        assert!(trash::purge(c, u, Kind::Character, sera)?);
        assert_eq!(count("SELECT count(*) FROM memory_books"), 0);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_cleared_summary_survives_the_cleanup_pass() {
    with(|c, u, _, _, chat| {
        let a = say(c, u, chat, "a");
        let new = NewSummary {
            content: "Sum.",
            last_message_id: a,
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        };
        memory::save_summary(c, u, chat, 0, &new)?;
        memory::clear_summary(c, u, chat, 1)?;
        c.execute("UPDATE memory_entries SET deleted_at = 1", [])?;
        assert_eq!(trash::purge_expired(c, 1000)?.1, 0);
        assert_eq!(memory::summary_versions(c, u, chat)?.len(), 2);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_copied_chat_gets_the_books_with_what_was_copied() {
    with(|c, u, _, sera, chat| {
        let ids: Vec<i64> = (0..4).map(|_| say(c, u, chat, "line")).collect();
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 3)?;
        let gone = books::create(c, u, "Gone", Scope::Chat(chat), 0)?;
        trash::delete(c, u, Kind::MemoryBook, gone.id, 1)?;
        let hers = books::create(c, u, "Hers", Scope::Character(sera), 0)?;
        let trait_ = entries::create(c, u, hers.id, &text("trait", vec![]))?;
        // The arc has the lower id and comes first, before its scenes.
        let arc = entries::create(c, u, book.id, &text("arc", covers(ids[0], ids[1])))?;
        let one = entries::create(c, u, book.id, &text("one", covers(ids[0], ids[1])))?;
        let late = entries::create(c, u, book.id, &text("late", covers(ids[2], ids[3])))?;
        entries::create(c, u, book.id, &text("free", vec![]))?;
        let from =
            [(one.id, 1), (one.id, 7), (late.id, 1), (trait_.id, 1)].map(|(id, rev)| MadeFrom {
                id,
                rev,
                turned_off: true,
            });
        c.execute(
            "UPDATE memory_entries SET made_from = ?2 WHERE id = ?1",
            params![arc.id, serde_json::to_string(&from).unwrap()],
        )?;

        // Imported. A save from before #882 dropped the scene's data, and its
        // versions still have it.
        let st = |n| json!({ "st_entry": { "keysecondary": ["ash"], "probability": n } });
        let set = |table: &str, id: &str, of: i64, extra: Value| {
            let sql = format!("UPDATE {table} SET extra = ?2 WHERE {id} = ?1");
            c.execute(&sql, params![of, extra.to_string()]).unwrap();
        };
        set("memory_entries", "id", arc.id, st(40));
        set("memory_entry_versions", "entry_id", one.id, st(60));

        // Up to the third message: the late scene does not fit.
        let copy = conv::duplicate(c, u, chat, Some(ids[2]))?.chat_id;
        let found = books::in_scope(c, u, Scope::Chat(copy))?;
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].name.as_str(), found[0].priority), ("Scenes", 3));
        let full = books::full(c, u, found[0].id)?.memories;
        let texts: Vec<&str> = full.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(texts, ["arc", "one", "free"]);
        let kept = |m: &Memory| {
            [
                "memory_entries WHERE id",
                "memory_entry_versions WHERE entry_id",
            ]
            .map(|from| {
                let sql = format!("SELECT extra -> '$.st_entry' FROM {from} = ?1");
                let text: Option<String> = c.query_row(&sql, params![m.id], |r| r.get(0)).unwrap();
                text.map(|t| serde_json::from_str::<Value>(&t).unwrap())
            })
        };
        let both = |v: Value| [Some(v["st_entry"].clone()), Some(v["st_entry"].clone())];
        assert_eq!(kept(&full[0]), both(st(40)));
        assert_eq!(kept(&full[1]), both(st(60)));
        assert_eq!(kept(&full[2]), [None, None]);
        let there = |m: &Memory| {
            let path = books_for_prompt(c, u, copy, None, false, Some(m.ranges[0].last)).unwrap();
            path.iter().any(|f| f.memory.id == m.id)
        };
        assert_eq!(full[0].chat_id, Some(copy));
        assert!(there(&full[0]) && full[0].ranges != covers(ids[0], ids[1]));
        // The scene's copy starts over at 1; one read at another revision
        // still counts as changed.
        let made = |rev| MadeFrom {
            id: full[1].id,
            rev,
            turned_off: true,
        };
        // The late scene has no copy; her book is shared by both chats.
        let shared = MadeFrom {
            id: trait_.id,
            rev: 1,
            turned_off: true,
        };
        assert_eq!(full[0].made_from, [made(1), made(0), shared]);
        assert_eq!(entries::versions(c, u, full[0].id)?.len(), 1);

        // The copy and the original go their own ways.
        let patch = MemoryPatch {
            content: Some("changed".into()),
            ..MemoryPatch::default()
        };
        entries::update(c, u, full[1].id, 1, &patch)?;
        assert_eq!(entries::memory(c, u, one.id)?.content, "one");

        // A deleted message inside the range is no reason to leave it out.
        conv::delete_messages(c, u, chat, &[(ids[0], 1)])?;
        let copy = conv::duplicate(c, u, chat, Some(ids[2]))?.chat_id;
        let found = books::in_scope(c, u, Scope::Chat(copy))?;
        assert_eq!(books::full(c, u, found[0].id)?.memories.len(), 3);
        Ok(())
    })
    .await;
}

/// What is written from a text tells of all that the text does, also of
/// messages deleted before that one was saved (#1063).
#[tokio::test]
async fn an_arc_and_a_topic_tell_of_what_their_sources_do() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let told = Told {
            chat_id: chat,
            range: Range {
                first: ids[1],
                last: ids[2],
            },
            source: false,
            apart: false,
        };
        let mut scene = text("A", covers(ids[0], ids[0]));
        scene.tells_of = vec![told];
        let a = entries::create(c, u, book, &scene)?;
        let b = entries::create(c, u, book, &text("B", covers(ids[1], ids[1])))?;
        assert!(topic::tells_of(&[], std::slice::from_ref(&a)).contains(&told));

        let sources = [&a, &b].map(|m| MadeFrom {
            id: m.id,
            rev: m.rev,
            turned_off: false,
        });
        // Its text was read before it went to the trash.
        trash::delete(c, u, Kind::Memory, a.id, a.rev)?;
        let read = combine::Read {
            sources: &sources,
            covers: Some((chat, covers(ids[0], ids[1]))),
            told: &[],
            at: i64::MAX,
            changed: true,
        };
        let arc = combine::create(c, u, book, &read, text("Arc", Vec::new()))?;
        assert_eq!(arc.tells_of, [told]);
        Ok(())
    })
    .await;
}

/// A copy up to a message has the deleted ones above it, still deleted. Of the
/// rest of the chat that an entry about a topic tells of it gets only a few,
/// which say who missed something (#1059, #1060).
#[tokio::test]
async fn copy_up_to_a_message_gets_few_of_those_a_topic_tells_of() {
    with(|c, u, _, sera, chat| {
        let ann = character(c, u, "Ann");
        let ids: Vec<i64> = (0..40)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        say_after(c, u, chat, "Other", Some(ids[0]));
        conv::delete_messages(c, u, chat, &[(ids[1], 1)])?;
        for &id in &ids[10..20] {
            c.execute(
                "INSERT INTO message_presence (message_id, character_id) VALUES (?1, ?2)",
                params![id, ann],
            )?;
        }
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let mut entry = text("entry", vec![]);
        entry.kind = entries::MemoryKind::Topic;
        entry.title = "map".into();
        entry.keywords = vec!["map".into()];
        entry.mode = Mode::Keyword;
        entry.tells_of = [(1, 2), (5, 14), (16, 30)]
            .map(|(first, last)| Told {
                chat_id: chat,
                range: Range {
                    first: ids[first],
                    last: ids[last],
                },
                source: false,
                apart: false,
            })
            .to_vec();
        entries::create(c, u, book, &entry)?;
        let copy = conv::duplicate(c, u, chat, Some(ids[2]))?.chat_id;
        let rows: Vec<(i64, String, bool, Option<i64>)> = c
            .prepare(
                "SELECT m.id, p.content, m.deleted_at IS NOT NULL, m.parent_id
                 FROM messages m JOIN message_parts p ON p.message_id = m.id
                 WHERE m.chat_id = ?1 AND p.content LIKE 'Line%' ORDER BY m.id",
            )?
            .query_map([copy], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rt_store::rusqlite::Result<_>>()?;
        let found: Vec<_> = rows.iter().map(|r| (&*r.1, r.2)).collect();
        let expected = [
            ("Line 0", false),
            ("Line 1", true),
            ("Line 2", false),
            // The first that all and that only Ann was there for, and the
            // last of each that the entry tells of.
            ("Line 3", true),
            ("Line 10", true),
            ("Line 19", true),
            ("Line 30", true),
        ];
        assert_eq!(found, expected);
        for pair in rows.windows(2) {
            assert_eq!(pair[1].3, Some(pair[0].0), "{}", pair[1].1);
        }
        let found = books::in_scope(c, u, Scope::Chat(copy))?;
        let kept = &books::full(c, u, found[0].id)?.memories[0];
        let told = memory::told_ids(c, copy, &kept.tells_of)?;
        let missed = told.len() - presence::seen_by(c, sera, &told)?.len();
        assert_eq!((told.len(), missed), (5, 2));
        Ok(())
    })
    .await;
}

/// A combined memory that ends at a message deleted from the end stays
/// behind. What it was made from is used in the copy, and still knows which
/// deleted messages it tells of (#1059).
#[tokio::test]
async fn copy_uses_the_sources_of_an_arc_that_ends_beside_the_branch() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let mut first = text("first", covers(ids[0], ids[0]));
        first.tells_of = vec![Told {
            chat_id: chat,
            range: Range {
                first: ids[2],
                last: ids[2],
            },
            source: false,
            apart: false,
        }];
        let first = entries::create(c, u, book, &first)?.id;
        let second = entries::create(c, u, book, &text("second", covers(ids[1], ids[2])))?.id;
        let arc = entries::create(c, u, book, &text("arc", covers(ids[0], ids[2])))?.id;
        let from = [first, second].map(|id| MadeFrom {
            id,
            rev: 1,
            turned_off: true,
        });
        c.execute(
            "UPDATE memory_entries SET made_from = ?2 WHERE id = ?1",
            params![arc, serde_json::to_string(&from).unwrap()],
        )?;
        c.execute(
            "UPDATE memory_entries SET enabled = 0 WHERE id IN (?1, ?2)",
            params![first, second],
        )?;
        conv::delete_messages(c, u, chat, &[(ids[2], 1)])?;
        let later = say(c, u, chat, "Later");

        let copy = conv::duplicate(c, u, chat, Some(later))?.chat_id;
        let found = books::in_scope(c, u, Scope::Chat(copy))?;
        let kept = books::full(c, u, found[0].id)?.memories;
        let texts: Vec<_> = kept.iter().map(|m| (&*m.content, m.enabled)).collect();
        assert_eq!(texts, [("first", true)]);
        let told = &kept[0].tells_of[0];
        assert_eq!(told.chat_id, copy);
        let (said, deleted): (String, bool) = c.query_row(
            "SELECT p.content, m.deleted_at IS NOT NULL
             FROM messages m JOIN message_parts p ON p.message_id = m.id
             WHERE m.id = ?1 AND m.chat_id = ?2",
            params![told.range.last, copy],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!((said.as_str(), deleted), ("Three", true));
        Ok(())
    })
    .await;
}

/// A chat with a memory in its own book that has no messages left and tells
/// of `told`.
fn with_told(c: &Connection, u: i64, chat: i64, content: &str, told: &[(i64, i64)]) -> i64 {
    let own = books::in_scope(c, u, Scope::Chat(chat)).unwrap();
    let book = match own.first() {
        Some(b) => b.id,
        None => {
            books::create(c, u, "Scenes", Scope::Chat(chat), 0)
                .unwrap()
                .id
        }
    };
    let mut n = text(content, vec![]);
    n.tells_of = told
        .iter()
        .map(|&(first, last)| Told {
            chat_id: chat,
            range: Range { first, last },
            source: false,
            apart: false,
        })
        .collect();
    entries::create(c, u, book, &n).unwrap().id
}

/// Deletes messages as the trash does, from the last to the first.
fn delete(c: &Connection, u: i64, chat: i64, ids: &[i64]) {
    for id in ids.iter().rev() {
        conv::delete_messages(c, u, chat, &[(*id, 1)]).unwrap();
    }
}

/// What a copy up to `upto` holds: the texts of its messages after the
/// greeting, each with whether it is deleted, and its memories, each with
/// whether it is on.
type Held = (Vec<(String, bool)>, Vec<(String, bool)>);

fn held(c: &Connection, u: i64, chat: i64, upto: i64) -> Held {
    let copy = conv::duplicate(c, u, chat, Some(upto)).unwrap().chat_id;
    let messages = c
        .prepare(
            "SELECT p.content, m.deleted_at IS NOT NULL
             FROM messages m JOIN message_parts p ON p.message_id = m.id
             WHERE m.chat_id = ?1 AND m.parent_id IS NOT NULL ORDER BY m.id",
        )
        .unwrap()
        .query_map([copy], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rt_store::rusqlite::Result<_>>()
        .unwrap();
    let memories = books::in_scope(c, u, Scope::Chat(copy))
        .unwrap()
        .iter()
        .flat_map(|b| books::full(c, u, b.id).unwrap().memories)
        .map(|m| (m.content, m.enabled))
        .collect();
    (messages, memories)
}

fn pairs(of: &[(&str, bool)]) -> Vec<(String, bool)> {
    of.iter().map(|(t, b)| (t.to_string(), *b)).collect()
}

/// A memory of messages deleted since, with none left, says where in the chat
/// it belongs by what it tells of (#1165).
#[tokio::test]
async fn copy_up_to_an_early_message_leaves_a_memory_of_later_deleted_ones_behind() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..40)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        with_told(c, u, chat, "late", &[(ids[38], ids[39])]);
        delete(c, u, chat, &ids[38..]);
        let (messages, memories) = held(c, u, chat, ids[1]);
        assert_eq!(messages, pairs(&[("Line 0", false), ("Line 1", false)]));
        assert_eq!(memories, []);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_takes_a_memory_of_messages_deleted_near_its_end() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        with_told(c, u, chat, "end", &[(ids[1], ids[2])]);
        delete(c, u, chat, &ids[1..]);
        let gone = [("One", false), ("Two", true), ("Three", true)];
        let end = pairs(&[("end", true)]);
        assert_eq!(held(c, u, chat, ids[0]), (pairs(&gone), end.clone()));
        let later = say(c, u, chat, "Later");
        let all = [&gone[..], &[("Later", false)]].concat();
        assert_eq!(held(c, u, chat, later), (pairs(&all), end.clone()));
        // Deleted above the last message, so on the path of the copy.
        let last = say(c, u, chat, "Last");
        delete(c, u, chat, &[later]);
        with_told(c, u, chat, "above", &[(later, later)]);
        let all = [&gone[..], &[("Later", true), ("Last", false)]].concat();
        let both = pairs(&[("end", true), ("above", true)]);
        assert_eq!(held(c, u, chat, last), (pairs(&all), both));
        Ok(())
    })
    .await;
}

/// Its text tells of what has not happened yet in the copy.
#[tokio::test]
async fn copy_leaves_a_memory_behind_that_tells_of_earlier_and_later_deleted_ones() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..8)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        with_told(c, u, chat, "both", &[(ids[0], ids[0]), (ids[7], ids[7])]);
        delete(c, u, chat, &[ids[0], ids[7]]);
        let (messages, memories) = held(c, u, chat, ids[1]);
        assert_eq!(messages, pairs(&[("Line 0", true), ("Line 1", false)]));
        assert_eq!(memories, []);
        Ok(())
    })
    .await;
}

/// The chat uses such a memory on every branch, so the copy of another one has
/// it too, but not all of the branch it was made on.
#[tokio::test]
async fn copy_of_another_branch_gets_few_of_the_messages_before_deleted_ones() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..40)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        let ann = character(c, u, "Ann");
        for &id in &ids[10..39] {
            c.execute(
                "INSERT INTO message_presence (message_id, character_id) VALUES (?1, ?2)",
                params![id, ann],
            )?;
        }
        with_told(c, u, chat, "late", &[(ids[38], ids[39])]);
        delete(c, u, chat, &ids[38..]);
        let other = say_after(c, u, chat, "Other", Some(ids[1]));
        let (messages, memories) = held(c, u, chat, other);
        let expected = [
            ("Line 0", false),
            ("Line 1", false),
            // The first that all and that only Ann was there for, and the last
            // of each that the memory tells of.
            ("Line 2", true),
            ("Line 10", true),
            ("Line 38", true),
            ("Line 39", true),
            ("Other", false),
        ];
        assert_eq!(messages, pairs(&expected));
        assert_eq!(memories, pairs(&[("late", true)]));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_that_ends_before_restored_messages_leaves_their_memory_behind() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        with_told(c, u, chat, "back", &[(ids[1], ids[2])]);
        delete(c, u, chat, &ids[1..]);
        let later = say(c, u, chat, "Later");
        c.execute(
            "UPDATE messages SET deleted_at = NULL WHERE id IN (?1, ?2)",
            params![ids[1], ids[2]],
        )?;
        let one = pairs(&[("One", false)]);
        assert_eq!(held(c, u, chat, ids[0]), (one, vec![]));
        // On the branch that was written since, the chat uses it.
        let all = [
            ("One", false),
            ("Two", true),
            ("Three", true),
            ("Later", false),
        ];
        let back = pairs(&[("back", true)]);
        assert_eq!(held(c, u, chat, later), (pairs(&all), back));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_uses_the_sources_of_an_arc_without_messages_that_it_leaves_behind() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..8)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        let early = with_told(c, u, chat, "early", &[(ids[0], ids[0])]);
        let late = with_told(c, u, chat, "late", &[(ids[7], ids[7])]);
        let arc = with_told(c, u, chat, "arc", &[(ids[0], ids[0]), (ids[7], ids[7])]);
        let from = [early, late].map(|id| MadeFrom {
            id,
            rev: 1,
            turned_off: true,
        });
        c.execute(
            "UPDATE memory_entries SET made_from = ?2 WHERE id = ?1",
            params![arc, serde_json::to_string(&from).unwrap()],
        )?;
        c.execute(
            "UPDATE memory_entries SET enabled = 0 WHERE id IN (?1, ?2)",
            params![early, late],
        )?;
        delete(c, u, chat, &[ids[0], ids[7]]);
        let (messages, memories) = held(c, u, chat, ids[1]);
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert_eq!(memories, pairs(&[("early", true)]));
        Ok(())
    })
    .await;
}

/// An arc that goes along hands over to what is in the copy, also through an
/// arc it was made from that stayed behind: what that one covers was changed since.
#[tokio::test]
async fn copy_keeps_what_an_arc_left_behind_was_made_from_in_reach_of_the_one_above() {
    with(|c, u, _, _, chat| {
        let ids: Vec<i64> = (0..8)
            .map(|i| say(c, u, chat, &format!("Line {i}")))
            .collect();
        let early = with_told(c, u, chat, "early", &[(ids[0], ids[0])]);
        let late = with_told(c, u, chat, "late", &[]);
        delete(c, u, chat, &[ids[0]]);
        let book = entries::memory(c, u, early)?.book_id;
        let two = entries::create(c, u, book, &text("two", covers(ids[1], ids[1])))?.id;
        let arc = |name: &str, of: [i64; 2], covers| {
            let sources = of.map(|id| MadeFrom {
                id,
                rev: entries::memory(c, u, id).unwrap().rev,
                turned_off: false,
            });
            let read = combine::Read {
                sources: &sources,
                covers,
                told: &[],
                at: i64::MAX,
                changed: false,
            };
            combine::create(c, u, book, &read, text(name, vec![])).unwrap()
        };
        let mid = arc("mid", [early, late], None).id;
        arc("top", [mid, two], Some((chat, covers(ids[1], ids[1]))));
        let moved = MemoryPatch {
            ranges: Some(covers(ids[7], ids[7])),
            ..MemoryPatch::default()
        };
        let rev = entries::memory(c, u, mid)?.rev;
        entries::update(c, u, mid, rev, &moved)?;

        let copy = conv::duplicate(c, u, chat, Some(ids[2]))?.chat_id;
        let end = c.query_row(
            "SELECT head_message_id FROM chats WHERE id = ?1",
            [copy],
            |r| r.get(0),
        )?;
        let used = books_for_prompt(c, u, copy, None, false, Some(end))?;
        assert_eq!(used.len(), 1);
        let top = &used[0].memory;
        assert_eq!(top.content, "top");
        let mut instead: Vec<_> = used[0].instead.iter().map(|f| &*f.memory.content).collect();
        instead.sort_unstable();
        assert_eq!(instead, ["early", "late", "two"]);

        combine::undo(c, u, top.id, top.rev)?;
        let mut on = titles(c, u, copy, None, end);
        on.sort_unstable();
        assert_eq!(on, ["early", "late", "two"]);
        Ok(())
    })
    .await;
}

/// Combines memories through the store, as saving a draft does.
fn combined(
    c: &Connection,
    u: i64,
    chat: i64,
    content: &str,
    of: &[i64],
    ranges: Vec<Range>,
) -> i64 {
    let sources: Vec<_> = of
        .iter()
        .map(|&id| MadeFrom {
            id,
            rev: entries::memory(c, u, id).unwrap().rev,
            turned_off: false,
        })
        .collect();
    let read = combine::Read {
        sources: &sources,
        covers: Some((chat, ranges)),
        told: &[],
        at: i64::MAX,
        changed: false,
    };
    let book = entries::memory(c, u, of[0]).unwrap().book_id;
    combine::create(c, u, book, &read, text(content, vec![]))
        .unwrap()
        .id
}

/// A chat of 40 lines, the last two deleted, with a memory `first` of line 0
/// and `late` of the deleted ones, combined into `arc`.
fn arc_of_first_and_late(c: &Connection, u: i64, chat: i64) -> (Vec<i64>, i64) {
    let ids: Vec<i64> = (0..40)
        .map(|i| say(c, u, chat, &format!("Line {i}")))
        .collect();
    let late = with_told(c, u, chat, "late", &[(ids[38], ids[39])]);
    let book = entries::memory(c, u, late).unwrap().book_id;
    let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))
        .unwrap()
        .id;
    delete(c, u, chat, &ids[38..]);
    let arc = combined(c, u, chat, "arc", &[first, late], covers(ids[0], ids[0]));
    (ids, arc)
}

/// A combined memory that covers an early message belongs after the late ones
/// it tells of too (#1238).
#[tokio::test]
async fn copy_up_to_an_early_message_uses_the_sources_of_an_arc_of_later_deleted_ones() {
    with(|c, u, _, _, chat| {
        let (ids, _) = arc_of_first_and_late(c, u, chat);
        for upto in [0, 1] {
            let (messages, memories) = held(c, u, chat, ids[upto]);
            let all = [("Line 0", false), ("Line 1", false)];
            assert_eq!(messages, pairs(&all[..=upto]));
            assert_eq!(memories, pairs(&[("first", true)]));
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_takes_an_arc_of_messages_deleted_near_its_end() {
    with(|c, u, _, _, chat| {
        let (ids, _) = arc_of_first_and_late(c, u, chat);
        let (messages, memories) = held(c, u, chat, ids[37]);
        assert_eq!(messages.len(), 40);
        assert!(messages[38].1 && messages[39].1 && !messages[37].1);
        let all = pairs(&[("late", false), ("first", false), ("arc", true)]);
        assert_eq!(memories, all);
        Ok(())
    })
    .await;
}

/// On a branch from a message it covers, the chat uses the arc.
#[tokio::test]
async fn copy_of_another_branch_gets_few_of_the_messages_an_arc_tells_of() {
    with(|c, u, _, _, chat| {
        let (ids, _) = arc_of_first_and_late(c, u, chat);
        let other = say_after(c, u, chat, "Other", Some(ids[1]));
        let (messages, memories) = held(c, u, chat, other);
        let expected = [
            ("Line 0", false),
            ("Line 1", false),
            ("Line 2", true),
            ("Line 39", true),
            ("Other", false),
        ];
        assert_eq!(messages, pairs(&expected));
        let all = pairs(&[("late", false), ("first", false), ("arc", true)]);
        assert_eq!(memories, all);
        Ok(())
    })
    .await;
}

/// The messages come right after what the arc covers, but were never part of
/// the memory that covers it.
#[tokio::test]
async fn copy_that_ends_before_restored_messages_leaves_their_arc_behind() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let back = with_told(c, u, chat, "back", &[(ids[1], ids[2])]);
        let book = entries::memory(c, u, back)?.book_id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        delete(c, u, chat, &ids[1..]);
        combined(c, u, chat, "arc", &[first, back], covers(ids[0], ids[0]));
        c.execute(
            "UPDATE messages SET deleted_at = NULL WHERE id IN (?1, ?2)",
            params![ids[1], ids[2]],
        )?;
        let all = [("One", false), ("Two", false)];
        for upto in [0, 1] {
            let (messages, memories) = held(c, u, chat, ids[upto]);
            assert_eq!(messages, pairs(&all[..=upto]));
            assert_eq!(memories, pairs(&[("first", true)]));
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_uses_the_sources_of_every_arc_it_leaves_behind() {
    with(|c, u, _, _, chat| {
        let (ids, arc) = arc_of_first_and_late(c, u, chat);
        let book = entries::memory(c, u, arc)?.book_id;
        let second = entries::create(c, u, book, &text("second", covers(ids[1], ids[1])))?.id;
        combined(c, u, chat, "top", &[arc, second], covers(ids[0], ids[1]));
        let (messages, memories) = held(c, u, chat, ids[2]);
        assert_eq!(messages.len(), 3, "{messages:?}");
        assert_eq!(memories, pairs(&[("first", true), ("second", true)]));
        Ok(())
    })
    .await;
}

/// The last messages it read were deleted before it was saved. It still ends
/// where the copy does, whether they are back or not.
#[tokio::test]
async fn copy_takes_a_memory_cut_short_up_to_the_last_message_it_covers() {
    for in_arc in [false, true] {
        with(move |c, u, _, _, chat| {
            let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
            let mut cut = text("cut", covers(ids[1], ids[1]));
            cut.tells_of = vec![Told {
                chat_id: chat,
                range: Range {
                    first: ids[1],
                    last: ids[3],
                },
                source: false,
                apart: false,
            }];
            delete(c, u, chat, &ids[2..]);
            let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
            let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
            let cut = entries::create(c, u, book, &cut)?.id;
            let mut memories = pairs(&[("first", !in_arc), ("cut", !in_arc)]);
            if in_arc {
                combined(c, u, chat, "arc", &[first, cut], covers(ids[0], ids[1]));
                memories.extend(pairs(&[("arc", true)]));
            }
            let messages = pairs(&[
                ("One", false),
                ("Two", false),
                ("Three", true),
                ("Four", true),
            ]);
            let expected = (messages, memories);
            assert_eq!(held(c, u, chat, ids[1]), expected);
            c.execute(
                "UPDATE messages SET deleted_at = NULL WHERE id IN (?1, ?2)",
                params![ids[2], ids[3]],
            )?;
            assert_eq!(held(c, u, chat, ids[1]), expected);
            Ok(())
        })
        .await;
    }
}

/// A memory of `ids`, in the chat's own book.
fn scene(c: &Connection, u: i64, chat: i64, ids: &[i64]) -> Memory {
    let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)
        .unwrap()
        .id;
    let n = text("scene", covers(ids[0], ids[ids.len() - 1]));
    entries::create(c, u, book, &n).unwrap()
}

/// Changes what a memory covers and nothing else.
fn cover(c: &Connection, u: i64, m: &Memory, ranges: Vec<Range>) -> Memory {
    let p = MemoryPatch {
        ranges: Some(ranges),
        ..MemoryPatch::default()
    };
    entries::update(c, u, m.id, m.rev, &p).unwrap()
}

/// The messages of `chat` a memory tells of and does not cover.
fn told_besides(c: &Connection, chat: i64, m: &Memory) -> Vec<i64> {
    let mut ids = memory::told_ids(c, chat, &m.tells_of).unwrap();
    ids.retain(|id| !m.ranges.iter().any(|r| (r.first..=r.last).contains(id)));
    ids
}

/// The text stays, so it still tells of what was deleted (#1085). A live
/// message that is cut off is the user's choice.
#[tokio::test]
async fn a_memory_cut_short_notes_the_deleted_messages_it_no_longer_covers() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four", "Five"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &[ids[1], ids[3]]);
        let m = cover(c, u, &m, covers(ids[0], ids[0]));
        assert_eq!(told_besides(c, chat, &m), [ids[1], ids[3]]);
        // The stored text of that revision notes the same.
        let kept = entries::versions(c, u, m.id)?;
        assert_eq!(kept[0].tells_of, m.tells_of);
        assert!(kept[1].tells_of.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_memory_notes_nothing_while_it_still_covers_the_deleted_message() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &[ids[1]]);
        let m = cover(c, u, &m, covers(ids[0], ids[2]));
        assert_eq!(m.tells_of, []);
        // Then it is cut off after all.
        let m = cover(c, u, &m, covers(ids[2], ids[2]));
        assert_eq!(told_besides(c, chat, &m), [ids[1]]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_memory_cut_short_twice_keeps_each_note_once() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &[ids[1], ids[3]]);
        let m = cover(c, u, &m, covers(ids[0], ids[2]));
        assert_eq!(told_besides(c, chat, &m), [ids[3]]);
        let m = cover(c, u, &m, covers(ids[0], ids[0]));
        // The first note starts at the message it came right after.
        assert_eq!(told_besides(c, chat, &m), ids[1..]);
        let again = cover(c, u, &m, covers(ids[0], ids[0]));
        assert_eq!(again.tells_of, m.tells_of);
        // Covering them again and cutting them off again adds nothing.
        let wide = cover(c, u, &again, covers(ids[0], ids[2]));
        let m = cover(c, u, &wide, covers(ids[0], ids[0]));
        assert_eq!(m.tells_of, again.tells_of);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_memory_set_to_cover_other_messages_notes_the_deleted_ones_it_covered() {
    for to in ["branch", "chat", "none"] {
        with(move |c, u, _, sera, chat| {
            let ids = ["One", "Two"].map(|t| say(c, u, chat, t));
            let m = scene(c, u, chat, &ids);
            delete(c, u, chat, &ids[1..]);
            let ranges = match to {
                "branch" => {
                    let next = say(c, u, chat, "Later");
                    covers(next, next)
                }
                "chat" => {
                    let other = conv::create_chat(c, u, sera, None)?.chat_id;
                    let there = say(c, u, other, "Elsewhere");
                    covers(there, there)
                }
                _ => vec![],
            };
            let m = cover(c, u, &m, ranges);
            let told = memory::told_ids(c, chat, &m.tells_of)?;
            assert!(told.contains(&ids[1]), "{to}: {told:?}");
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_cut_with_an_old_revision_notes_nothing() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &ids[1..]);
        let now = entries::memory(c, u, m.id)?;
        let p = MemoryPatch {
            ranges: Some(covers(ids[0], ids[0])),
            ..MemoryPatch::default()
        };
        let err = entries::update(c, u, m.id, now.rev - 1, &p).unwrap_err();
        assert!(matches!(err, StoreError::Conflict { .. }), "{err}");
        assert_eq!(entries::memory(c, u, m.id)?, now);
        // With the right one it is noted.
        let m = cover(c, u, &now, covers(ids[0], ids[0]));
        assert_eq!(told_besides(c, chat, &m), [ids[1]]);
        Ok(())
    })
    .await;
}

/// As for one saved after the delete, see
/// `copy_takes_a_memory_cut_short_up_to_the_last_message_it_covers`.
#[tokio::test]
async fn copy_takes_a_memory_whose_range_was_cut_up_to_the_last_message_it_covers() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &ids[2..]);
        cover(c, u, &m, covers(ids[0], ids[1]));
        let expected = (
            pairs(&[
                ("One", false),
                ("Two", false),
                ("Three", true),
                ("Four", true),
            ]),
            pairs(&[("scene", true)]),
        );
        assert_eq!(held(c, u, chat, ids[1]), expected);
        c.execute(
            "UPDATE messages SET deleted_at = NULL WHERE id IN (?1, ?2)",
            params![ids[2], ids[3]],
        )?;
        assert_eq!(held(c, u, chat, ids[1]), expected);
        Ok(())
    })
    .await;
}

/// All it covered was deleted, and it is set to cover what is right before.
#[tokio::test]
async fn copy_takes_a_memory_moved_to_the_messages_before_the_deleted_ones() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids[2..]);
        delete(c, u, chat, &ids[2..]);
        cover(c, u, &m, covers(ids[0], ids[1]));
        let scene = pairs(&[("scene", true)]);
        assert_eq!(held(c, u, chat, ids[1]).1, scene);
        c.execute(
            "UPDATE messages SET deleted_at = NULL WHERE id IN (?1, ?2)",
            params![ids[2], ids[3]],
        )?;
        assert_eq!(held(c, u, chat, ids[1]).1, scene, "restored");
        Ok(())
    })
    .await;
}

/// With a live message in between, the deleted one comes after the end of the
/// copy, as for any memory that tells of it (#1165, #1238).
#[tokio::test]
async fn copy_leaves_a_memory_behind_whose_cut_off_message_comes_later() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let m = scene(c, u, chat, &ids);
        delete(c, u, chat, &ids[3..]);
        cover(c, u, &m, covers(ids[0], ids[1]));
        assert_eq!(held(c, u, chat, ids[1]).1, []);
        assert_eq!(held(c, u, chat, ids[2]).1, pairs(&[("scene", true)]));
        Ok(())
    })
    .await;
}

/// What a source tells of can reach into what another source covers. The arc
/// still tells of all that the one left behind does.
#[tokio::test]
async fn copy_leaves_an_arc_behind_with_a_memory_it_was_made_from() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let all = with_told(c, u, chat, "all", &[(ids[0], ids[2])]);
        let book = entries::memory(c, u, all)?.book_id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        let arc = combined(c, u, chat, "arc", &[first, all], covers(ids[0], ids[0]));
        let plain = with_told(c, u, chat, "plain", &[]);
        let ranges = covers(ids[0], ids[0]);
        combined(c, u, chat, "top", &[arc, plain], ranges);
        let (messages, memories) = held(c, u, chat, ids[0]);
        assert_eq!(messages, pairs(&[("One", false)]));
        assert_eq!(memories, pairs(&[("first", true), ("plain", true)]));
        Ok(())
    })
    .await;
}

/// Moves a memory to the trash.
fn bin(c: &Connection, u: i64, id: i64) {
    let rev = entries::memory(c, u, id).unwrap().rev;
    trash::delete(c, u, Kind::Memory, id, rev).unwrap();
}

/// The arc was written from it, so it still says where that belongs.
#[tokio::test]
async fn copy_leaves_an_arc_behind_with_a_source_that_is_in_the_trash() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let all = with_told(c, u, chat, "all", &[(ids[0], ids[2])]);
        let book = entries::memory(c, u, all)?.book_id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        combined(c, u, chat, "arc", &[first, all], covers(ids[0], ids[0]));
        bin(c, u, all);
        let (messages, memories) = held(c, u, chat, ids[0]);
        assert_eq!(messages, pairs(&[("One", false)]));
        assert_eq!(memories, pairs(&[("first", true)]));
        Ok(())
    })
    .await;
}

/// Ids of two branches can lie between each other.
#[tokio::test]
async fn copy_gets_few_messages_of_a_branch_written_between_those_an_arc_covers() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two"].map(|t| say(c, u, chat, t));
        let mut side = vec![say_after(c, u, chat, "Side 0", Some(ids[0]))];
        side.extend((1..30).map(|i| say(c, u, chat, &format!("Side {i}"))));
        let late = with_told(c, u, chat, "late", &[(side[28], side[29])]);
        delete(c, u, chat, &side[28..]);
        let back = say_after(c, u, chat, "Back", Some(ids[1]));
        let book = entries::memory(c, u, late)?.book_id;
        let both = entries::create(c, u, book, &text("both", covers(ids[1], back)))?.id;
        combined(c, u, chat, "arc", &[both, late], covers(ids[1], back));
        let (messages, memories) = held(c, u, chat, back);
        let gone: Vec<_> = messages.iter().filter(|m| m.1).map(|m| &*m.0).collect();
        assert_eq!(gone, ["Side 0", "Side 29"]);
        assert!(memories.contains(&("arc".into(), true)));
        Ok(())
    })
    .await;
}

/// Nothing but the arc brings the messages it read right after what it covers.
#[tokio::test]
async fn copy_takes_an_arc_cut_short_with_its_source_in_the_trash() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        let mut cut = text("cut", covers(ids[1], ids[1]));
        cut.tells_of = vec![Told {
            chat_id: chat,
            range: Range {
                first: ids[1],
                last: ids[3],
            },
            source: false,
            apart: false,
        }];
        let cut = entries::create(c, u, book, &cut)?.id;
        delete(c, u, chat, &ids[2..]);
        combined(c, u, chat, "arc", &[first, cut], covers(ids[0], ids[1]));
        bin(c, u, cut);
        let (messages, memories) = held(c, u, chat, ids[1]);
        let all = [
            ("One", false),
            ("Two", false),
            ("Three", true),
            ("Four", true),
        ];
        assert_eq!(messages, pairs(&all));
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}

/// Nothing else in the book tells of those messages any more.
#[tokio::test]
async fn copy_with_an_arc_goes_by_what_it_tells_of_when_its_source_is_in_the_trash() {
    with(|c, u, _, _, chat| {
        let (ids, arc) = arc_of_first_and_late(c, u, chat);
        let late = entries::memory(c, u, arc)?.made_from;
        let mut late = late.iter().map(|f| entries::memory(c, u, f.id).unwrap());
        let late = late.find(|m| m.content == "late").unwrap();
        bin(c, u, late.id);
        let other = say_after(c, u, chat, "Other", Some(ids[1]));
        let (messages, memories) = held(c, u, chat, other);
        let gone: Vec<_> = messages.iter().filter(|m| m.1).collect();
        assert_eq!(gone, [&("Line 2".into(), true), &("Line 39".into(), true)]);
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        let (messages, memories) = held(c, u, chat, ids[1]);
        assert_eq!(messages.len(), 2);
        assert_eq!(memories, pairs(&[("first", true)]));
        Ok(())
    })
    .await;
}

/// Deletes a memory, and deletes it from the trash for good.
fn purge(c: &Connection, u: i64, id: i64) {
    bin(c, u, id);
    assert!(trash::purge(c, u, Kind::Memory, id).unwrap());
}

/// A chat of three messages with a memory `first` of the first one and `all`,
/// which covers none and tells of all three, combined into `arc`. Returns the
/// messages, `all` and `arc`.
fn arc_of_first_and_all(c: &Connection, u: i64, chat: i64) -> ([i64; 3], i64, i64) {
    let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
    let all = with_told(c, u, chat, "all", &[(ids[0], ids[2])]);
    let book = entries::memory(c, u, all).unwrap().book_id;
    let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))
        .unwrap()
        .id;
    let arc = combined(c, u, chat, "arc", &[first, all], covers(ids[0], ids[0]));
    (ids, all, arc)
}

/// The arc goes on saying where a source belonged that nobody can read any
/// more (#1255).
#[tokio::test]
async fn copy_leaves_an_arc_behind_with_a_source_that_was_deleted_for_good() {
    with(|c, u, _, _, chat| {
        let (ids, all, _) = arc_of_first_and_all(c, u, chat);
        purge(c, u, all);
        let (messages, memories) = held(c, u, chat, ids[0]);
        assert_eq!(messages, pairs(&[("One", false)]));
        assert_eq!(memories, pairs(&[("first", true)]));
        // All that it tells of is there.
        let (messages, memories) = held(c, u, chat, ids[2]);
        let whole = [("One", false), ("Two", false), ("Three", false)];
        assert_eq!(messages, pairs(&whole));
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}

/// The same when a combined memory between them went for good too, before or
/// after the source.
#[tokio::test]
async fn copy_leaves_an_arc_behind_when_sources_of_two_tiers_were_deleted_for_good() {
    for source_first in [true, false] {
        with(move |c, u, _, _, chat| {
            let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
            let plain = with_told(c, u, chat, "plain", &[]);
            let top = combined(c, u, chat, "top", &[arc, plain], covers(ids[0], ids[0]));
            // An arc inside another one cannot be deleted alone.
            bin(c, u, top);
            bin(c, u, arc);
            bin(c, u, all);
            let order = if source_first { [all, arc] } else { [arc, all] };
            for id in order {
                assert!(trash::purge(c, u, Kind::Memory, id)?);
            }
            trash::restore(c, u, Kind::Memory, top)?;
            let (messages, memories) = held(c, u, chat, ids[0]);
            assert_eq!(messages, pairs(&[("One", false)]));
            assert!(!memories.iter().any(|(text, _)| text == "top"));
            Ok(())
        })
        .await;
    }
}

/// Combines memories as a draft does that waits while `meanwhile` happens.
fn combined_later(
    c: &Connection,
    u: i64,
    of: &[i64],
    meanwhile: impl FnOnce(),
) -> rt_store::Result<Memory> {
    let book = entries::memory(c, u, of[0])?.book_id;
    let read = combine::to_read(c, u, book, of)?;
    let sources: Vec<_> = read
        .memories
        .iter()
        .map(|m| MadeFrom {
            id: m.id,
            rev: m.rev,
            turned_off: false,
        })
        .collect();
    meanwhile();
    let read = combine::Read {
        sources: &sources,
        covers: read.covers.map(|chat| (chat, read.ranges)),
        told: &read.told,
        at: i64::MAX,
        changed: true,
    };
    combine::create(c, u, book, &read, text("later", vec![]))
}

/// What a source told of is known after it is gone, also where it belonged in
/// the chat, and also when it was a combined memory itself (#1086).
#[tokio::test]
async fn a_memory_combined_from_one_gone_since_still_says_what_that_told_of() {
    for (tiers, for_good) in [(1, false), (1, true), (2, false), (2, true)] {
        with(move |c, u, _, _, chat| {
            let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
            let book = entries::memory(c, u, all)?.book_id;
            let source = if tiers == 2 {
                arc
            } else {
                bin(c, u, arc);
                all
            };
            let here = entries::create(c, u, book, &text("here", covers(ids[0], ids[0])))?.id;
            let later = combined_later(c, u, &[here, source], || {
                bin(c, u, source);
                if for_good {
                    assert!(trash::purge(c, u, Kind::Memory, source).unwrap());
                }
            })?;
            let case = format!("{tiers} tiers, for good: {for_good}");
            let told: Vec<_> = later.tells_of.iter().map(|t| (t.range, t.apart)).collect();
            let range = Range {
                first: ids[0],
                last: ids[2],
            };
            assert_eq!(told, [(range, true)], "{case}");
            let (_, memories) = held(c, u, chat, ids[0]);
            assert!(memories.contains(&("here".into(), true)), "{case}");
            assert!(!memories.iter().any(|m| m.0 == "later"), "{case}");
            Ok(())
        })
        .await;
    }
}

/// One that is still there says itself where it belongs, and can change.
#[tokio::test]
async fn a_memory_combined_later_leaves_it_to_its_sources_where_they_belong() {
    with(|c, u, _, _, chat| {
        let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
        bin(c, u, arc);
        let first = with_told(c, u, chat, "here", &[(ids[1], ids[1])]);
        let later = combined_later(c, u, &[first, all], || {})?;
        assert_eq!(later.tells_of.len(), 2);
        assert!(later.tells_of.iter().all(|t| !t.apart));
        Ok(())
    })
    .await;
}

/// The id of a chat that was deleted for good can be given out again.
#[tokio::test]
async fn a_memory_combined_later_does_not_tell_of_a_chat_deleted_for_good_since() {
    with(|c, u, _, sera, chat| {
        let other = conv::create_chat(c, u, sera, None)?.chat_id;
        let line = say(c, u, other, "Elsewhere");
        let book = books::create(c, u, "Hers", Scope::Character(sera), 0)?.id;
        let told = |chat_id, id| Told {
            chat_id,
            range: Range {
                first: id,
                last: id,
            },
            source: false,
            apart: false,
        };
        let here = say(c, u, chat, "Here");
        let mut both = text("both", vec![]);
        both.tells_of = vec![told(other, line), told(chat, here)];
        let both = entries::create(c, u, book, &both)?.id;
        let plain = entries::create(c, u, book, &text("plain", vec![]))?.id;
        let later = combined_later(c, u, &[both, plain], || {
            purge(c, u, both);
            let rev = c
                .query_row("SELECT rev FROM chats WHERE id = ?1", [other], |r| r.get(0))
                .unwrap();
            trash::delete(c, u, Kind::Chat, other, rev).unwrap();
            assert!(trash::purge(c, u, Kind::Chat, other).unwrap());
        })?;
        let chats: Vec<_> = later.tells_of.iter().map(|t| t.chat_id).collect();
        assert_eq!(chats, [chat]);
        Ok(())
    })
    .await;
}

/// The cleanup pass takes every memory that is due at once (#1267). `between`
/// goes too, and was the way from `top` to what `all` told of.
#[tokio::test]
async fn copy_leaves_an_arc_behind_when_its_sources_expired_in_the_trash_together() {
    for between_too in [false, true] {
        with(move |c, u, _, _, chat| {
            let (ids, all, between) = arc_of_first_and_all(c, u, chat);
            let plain = with_told(c, u, chat, "plain", &[]);
            let top = combined(c, u, chat, "top", &[between, plain], covers(ids[0], ids[0]));
            // An arc inside another one cannot be deleted alone.
            bin(c, u, top);
            bin(c, u, between);
            bin(c, u, plain);
            bin(c, u, all);
            let back: &[i64] = if between_too { &[top] } else { &[between, top] };
            for &id in back {
                trash::restore(c, u, Kind::Memory, id)?;
            }
            c.execute(
                "UPDATE memory_entries SET deleted_at = 1 WHERE deleted_at IS NOT NULL",
                [],
            )?;
            let gone = trash::purge_expired(c, 1000)?.1;
            assert_eq!(gone, if between_too { 3 } else { 2 });
            let has = |upto| {
                let (_, memories) = held(c, u, chat, upto);
                memories.iter().any(|(text, _)| text == "top")
            };
            assert!(!has(ids[0]), "between too: {between_too}");
            assert!(has(ids[2]), "between too: {between_too}");
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn copy_leaves_an_arc_behind_with_a_source_whose_book_was_deleted_for_good() {
    with(|c, u, _, _, chat| {
        let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
        let set = |id, p: MemoryPatch| {
            let rev = entries::memory(c, u, id)?.rev;
            entries::update(c, u, id, rev, &p)
        };
        let enabled = |on| MemoryPatch {
            enabled: Some(on),
            ..MemoryPatch::default()
        };
        // A source that is on beside an arc that is off can leave its book.
        set(arc, enabled(false))?;
        set(all, enabled(true))?;
        let other = books::create(c, u, "Other", Scope::Chat(chat), 0)?;
        let moved = MemoryPatch {
            book_id: Some(other.id),
            ..MemoryPatch::default()
        };
        set(all, moved)?;
        trash::delete(c, u, Kind::MemoryBook, other.id, other.rev)?;
        assert!(trash::purge(c, u, Kind::MemoryBook, other.id)?);
        set(arc, enabled(true))?;
        let (messages, memories) = held(c, u, chat, ids[0]);
        assert_eq!(messages, pairs(&[("One", false)]));
        assert!(!memories.iter().any(|(text, _)| text == "arc"));
        Ok(())
    })
    .await;
}

/// An older text of the arc was written from the same memories, and so was a
/// copy of it.
#[tokio::test]
async fn an_older_text_and_a_copy_of_an_arc_say_where_a_source_gone_for_good_belonged() {
    with(|c, u, _, _, chat| {
        let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
        let old = entries::memory(c, u, arc)?.rev;
        let edit = MemoryPatch {
            content: Some("edited".into()),
            ..MemoryPatch::default()
        };
        let m = entries::update(c, u, arc, old, &edit)?;
        purge(c, u, all);
        entries::restore(c, u, arc, old, m.rev)?;
        let copy = conv::duplicate(c, u, chat, None)?.chat_id;
        let one: i64 = c.query_row(
            "SELECT m.id FROM messages m JOIN message_parts p ON p.message_id = m.id
             WHERE m.chat_id = ?1 AND p.content = 'One'",
            [copy],
            |r| r.get(0),
        )?;
        for (chat, upto) in [(chat, ids[0]), (copy, one)] {
            let (messages, memories) = held(c, u, chat, upto);
            assert_eq!(messages, pairs(&[("One", false)]));
            assert_eq!(memories, pairs(&[("first", true)]));
        }
        Ok(())
    })
    .await;
}

/// It still goes along to where the messages were deleted, as before.
#[tokio::test]
async fn copy_takes_an_arc_of_messages_deleted_near_its_end_without_its_source() {
    with(|c, u, _, _, chat| {
        let (ids, arc) = arc_of_first_and_late(c, u, chat);
        let from = entries::memory(c, u, arc)?.made_from;
        for f in from {
            if entries::memory(c, u, f.id)?.content == "late" {
                purge(c, u, f.id);
            }
        }
        let (messages, memories) = held(c, u, chat, ids[37]);
        assert_eq!(
            messages[37..],
            pairs(&[("Line 37", false), ("Line 38", true), ("Line 39", true)])
        );
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}

/// Messages that a source read right after those it covered do not say that
/// it belongs later, also once it is gone for good (#1255).
#[tokio::test]
async fn copy_takes_an_arc_cut_short_with_its_source_deleted_for_good() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three", "Four"].map(|t| say(c, u, chat, t));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        let mut cut = text("cut", covers(ids[0], ids[1]));
        cut.tells_of = vec![Told {
            chat_id: chat,
            range: Range {
                first: ids[0],
                last: ids[3],
            },
            source: false,
            apart: false,
        }];
        let cut = entries::create(c, u, book, &cut)?.id;
        combined(c, u, chat, "arc", &[first, cut], covers(ids[0], ids[1]));
        purge(c, u, cut);
        let (_, memories) = held(c, u, chat, ids[1]);
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}

/// The copy of message `One` in a copy of a chat.
fn one_in(c: &Connection, copy: i64) -> i64 {
    c.query_row(
        "SELECT m.id FROM messages m JOIN message_parts p ON p.message_id = m.id
         WHERE m.chat_id = ?1 AND p.content = 'One'",
        [copy],
        |r| r.get(0),
    )
    .unwrap()
}

/// [`arc_of_first_and_all`], with the arc combined into `top` and then in the
/// trash together with `all`.
fn top_over_the_trash(c: &Connection, u: i64, chat: i64) -> [i64; 3] {
    let (ids, all, arc) = arc_of_first_and_all(c, u, chat);
    let plain = with_told(c, u, chat, "plain", &[]);
    let top = combined(c, u, chat, "top", &[arc, plain], covers(ids[0], ids[0]));
    // An arc inside another one cannot be deleted alone.
    for id in [top, arc, all] {
        bin(c, u, id);
    }
    trash::restore(c, u, Kind::Memory, top).unwrap();
    ids
}

/// Every tier says where a combined memory belongs, also in the trash (#1260).
#[tokio::test]
async fn copy_leaves_an_arc_behind_with_a_source_two_tiers_down_in_the_trash() {
    with(|c, u, _, _, chat| {
        let ids = top_over_the_trash(c, u, chat);
        let (messages, memories) = held(c, u, chat, ids[0]);
        assert_eq!(messages, pairs(&[("One", false)]));
        assert_eq!(memories, pairs(&[("first", true), ("plain", true)]));
        Ok(())
    })
    .await;
}

/// A copy has no way to a source in the trash, so it notes what that told of.
#[tokio::test]
async fn copy_of_a_copy_leaves_an_arc_behind_with_a_source_that_was_in_the_trash() {
    with(|c, u, _, _, chat| {
        let (_, all, _) = arc_of_first_and_all(c, u, chat);
        bin(c, u, all);
        let copy = conv::duplicate(c, u, chat, None)?.chat_id;
        // One more in between changes nothing.
        let again = conv::duplicate(c, u, copy, None)?.chat_id;
        for copy in [copy, again] {
            let (messages, memories) = held(c, u, copy, one_in(c, copy));
            assert_eq!(messages, pairs(&[("One", false)]));
            assert_eq!(memories, pairs(&[("first", true)]));
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn copy_of_a_copy_leaves_an_arc_behind_with_two_tiers_that_were_in_the_trash() {
    with(|c, u, _, _, chat| {
        top_over_the_trash(c, u, chat);
        let copy = conv::duplicate(c, u, chat, None)?.chat_id;
        let (messages, memories) = held(c, u, copy, one_in(c, copy));
        assert_eq!(messages, pairs(&[("One", false)]));
        assert_eq!(memories, pairs(&[("first", true), ("plain", true)]));
        Ok(())
    })
    .await;
}

/// The copy still leads to the source there, but that one only tells of the
/// messages of the first chat.
#[tokio::test]
async fn copy_of_a_copy_leaves_an_arc_behind_with_a_source_in_a_book_both_share() {
    for purged in [false, true] {
        with(move |c, u, _, sera, chat| {
            let (_, all, arc) = arc_of_first_and_all(c, u, chat);
            let set = |id, p: MemoryPatch| {
                let rev = entries::memory(c, u, id)?.rev;
                entries::update(c, u, id, rev, &p)
            };
            let enabled = |on| MemoryPatch {
                enabled: Some(on),
                ..MemoryPatch::default()
            };
            set(arc, enabled(false))?;
            set(all, enabled(true))?;
            let shared = books::create(c, u, "Shared", Scope::Character(sera), 0)?;
            let moved = MemoryPatch {
                book_id: Some(shared.id),
                ..MemoryPatch::default()
            };
            set(all, moved)?;
            let copy = conv::duplicate(c, u, chat, None)?.chat_id;
            if purged {
                purge(c, u, all);
            }
            let (messages, memories) = held(c, u, copy, one_in(c, copy));
            assert_eq!(messages, pairs(&[("One", false)]), "purged: {purged}");
            assert!(!memories.iter().any(|(text, _)| text == "arc"));
            Ok(())
        })
        .await;
    }
}

/// What a source in the trash read right after the messages it covered does
/// not hold the arc back, in a copy of a copy either.
#[tokio::test]
async fn copy_of_a_copy_takes_an_arc_cut_short_with_its_source_in_the_trash() {
    with(|c, u, _, _, chat| {
        let ids = ["One", "Two", "Three"].map(|t| say(c, u, chat, t));
        let book = books::create(c, u, "Scenes", Scope::Chat(chat), 0)?.id;
        let first = entries::create(c, u, book, &text("first", covers(ids[0], ids[0])))?.id;
        let mut cut = text("cut", covers(ids[0], ids[0]));
        cut.tells_of = vec![Told {
            chat_id: chat,
            range: Range {
                first: ids[0],
                last: ids[2],
            },
            source: false,
            apart: false,
        }];
        let cut = entries::create(c, u, book, &cut)?.id;
        combined(c, u, chat, "arc", &[first, cut], covers(ids[0], ids[0]));
        bin(c, u, cut);
        let copy = conv::duplicate(c, u, chat, None)?.chat_id;
        let (_, memories) = held(c, u, copy, one_in(c, copy));
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}

/// The messages were deleted right after the end of the last copy.
#[tokio::test]
async fn copy_of_a_copy_takes_an_arc_of_messages_deleted_near_its_end() {
    with(|c, u, _, _, chat| {
        let (_, arc) = arc_of_first_and_late(c, u, chat);
        for f in entries::memory(c, u, arc)?.made_from {
            if entries::memory(c, u, f.id)?.content == "late" {
                bin(c, u, f.id);
            }
        }
        let copy = conv::duplicate(c, u, chat, None)?.chat_id;
        let end: i64 = c.query_row(
            "SELECT max(id) FROM messages WHERE chat_id = ?1 AND deleted_at IS NULL",
            [copy],
            |r| r.get(0),
        )?;
        let (messages, memories) = held(c, u, copy, end);
        assert_eq!(
            messages[37..],
            pairs(&[("Line 37", false), ("Line 38", true), ("Line 39", true)])
        );
        assert_eq!(memories, pairs(&[("first", false), ("arc", true)]));
        Ok(())
    })
    .await;
}
