// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a hidden message that is shown again does to the memories and the
//! summary that cover it (#864), and what a change to a message does to the
//! older texts of a memory (#1020), of a fact and of a combined memory (#1043).
//! Older texts of a summary: #1019 and #1051. What a job that regenerates or
//! continues a covered reply does to all of them: #1071 and #1072.

use rt_core::settings::Scope;
use rt_store::chats::{AuthorKind, Part, PartKind};
use rt_store::connections::{self, NewConnection};
use rt_store::conversation::{self as conv, Edit, NewTurn};
use rt_store::generations::{self as gens, End, Enqueue, GenKind};
use rt_store::library::{self, NewVersion};
use rt_store::memory::combine::{self, Read};
use rt_store::memory::entries::{self, MadeFrom, MemoryKind, MemoryPatch, MessageRef, NewMemory};
use rt_store::memory::item::{self, Rewrite};
use rt_store::memory::{self, NewSummary, Range, Source, Told, books};
use rt_store::rusqlite::{Connection, Transaction};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};

struct World<'a> {
    c: &'a Transaction<'a>,
    user: i64,
    chat: i64,
    book: i64,
    ids: Vec<i64>,
}

/// Runs `f` on a chat with four messages after the greeting.
async fn with(f: impl FnOnce(World<'_>) -> rt_store::Result<()> + Send + 'static) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, |c| {
            let user = users::create(c, "alice", None, Role::User)?.unwrap().id;
            let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Sera","first_mes":"Welcome."}}"#;
            let v = NewVersion {
                spec: "v2",
                name: "Sera",
                creator: None,
                image_hash: None,
                image_animated: false,
                card_json: card.as_bytes(),
                v2_companion: None,
                assets: None,
                source_ref: None,
                reason: "test",
            };
            let sera = library::create_character(c, user, false, &v)?.0;
            let chat = conv::create_chat(c, user, sera, None)?.chat_id;
            let book = books::create(c, user, "Scenes", Scope::Chat(chat), 0)?.id;
            let ids = (0..4).map(|_| say(c, user, chat)).collect();
            f(World { c, user, chat, book, ids })
        })
        .await
        .unwrap();
}

fn say(c: &Connection, user: i64, chat: i64) -> i64 {
    let turn = NewTurn {
        images: &[],
        author: AuthorKind::User,
        author_id: None,
        author_name: "Alice",
        text: "line",
        parent_id: None,
        heard_by: &[],
        extra: None,
    };
    conv::append(c, user, chat, &turn).unwrap().message.id
}

fn hide(c: &Connection, user: i64, id: i64, hidden: bool) {
    let rev = c
        .query_row("SELECT rev FROM messages WHERE id = ?1", [id], |r| r.get(0))
        .unwrap();
    let e = Edit {
        hidden: Some(hidden),
        ..Edit::default()
    };
    conv::edit(c, user, id, rev, &e).unwrap();
}

impl World<'_> {
    fn hide(&self, at: usize, hidden: bool) {
        hide(self.c, self.user, self.ids[at], hidden);
    }

    fn reword(&self, at: usize) {
        let id = self.ids[at];
        let rev = "SELECT rev FROM messages WHERE id = ?1";
        let rev = self.c.query_row(rev, [id], |r| r.get(0)).unwrap();
        let e = Edit {
            text: Some("changed".into()),
            ..Edit::default()
        };
        conv::edit(self.c, self.user, id, rev, &e).unwrap();
    }

    fn remember(&self, first: usize, last: usize) -> i64 {
        let n = NewMemory {
            content: "text".into(),
            ranges: self.range(first, last),
            ..NewMemory::default()
        };
        entries::create(self.c, self.user, self.book, &n)
            .unwrap()
            .id
    }

    fn range(&self, first: usize, last: usize) -> Vec<Range> {
        vec![Range {
            first: self.ids[first],
            last: self.ids[last],
        }]
    }

    fn change(&self, id: i64, p: &MemoryPatch) {
        let rev = entries::memory(self.c, self.user, id).unwrap().rev;
        entries::update(self.c, self.user, id, rev, p).unwrap();
    }

    fn stale(&self, id: i64) -> bool {
        entries::memory(self.c, self.user, id).unwrap().stale
    }

    /// Whether the memory is marked once version `rev` is restored.
    fn restored_stale(&self, id: i64, version: i64) -> bool {
        let rev = entries::memory(self.c, self.user, id).unwrap().rev;
        entries::restore(self.c, self.user, id, version, rev)
            .unwrap()
            .stale
    }

    fn sera(&self) -> i64 {
        self.c
            .query_row("SELECT id FROM characters", [], |r| r.get(0))
            .unwrap()
    }

    fn told(&self, at: usize) -> Vec<Told> {
        vec![Told {
            chat_id: self.chat,
            range: self.range(at, at)[0],
            source: true,
            apart: false,
        }]
    }

    /// An item learned from the message `at`.
    fn learn(&self, book: i64, kind: MemoryKind, at: usize) -> i64 {
        let with = if kind == MemoryKind::Fact { "" } else { "Rin" };
        let n = NewMemory {
            kind,
            title: with.into(),
            content: "text".into(),
            character_id: Some(self.sera()),
            tells_of: self.told(at),
            ..NewMemory::default()
        };
        item::create(self.c, self.user, book, n).unwrap().id
    }

    fn combine(&self, ids: &[i64]) -> i64 {
        let sources: Vec<MadeFrom> = ids
            .iter()
            .map(|&id| MadeFrom {
                id,
                rev: entries::memory(self.c, self.user, id).unwrap().rev,
                turned_off: false,
            })
            .collect();
        let read = Read {
            sources: &sources,
            covers: None,
            told: &[],
            at: 0,
            changed: false,
        };
        let n = NewMemory {
            content: "arc".into(),
            ..NewMemory::default()
        };
        combine::create(self.c, self.user, self.book, &read, n)
            .unwrap()
            .id
    }

    fn summarize(&self, base: i64, text: &str, last: usize) {
        let n = NewSummary {
            content: text,
            last_message_id: self.ids[last],
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        };
        memory::save_summary(self.c, self.user, self.chat, base, &n).unwrap();
    }

    fn summary_stale(&self) -> bool {
        let s = memory::summary(self.c, self.user, self.chat).unwrap();
        s.unwrap().stale
    }
}

/// Changes message `id`, which is at revision `rev`.
type Change = fn(&World<'_>, i64, i64);

/// What makes a text that tells of the message out of date. Texts are
/// written after [`prepare`].
const CHANGES: [(&str, Change); 4] = [
    ("edited", |w, id, rev| {
        let e = Edit {
            text: Some("changed".into()),
            ..Edit::default()
        };
        conv::edit(w.c, w.user, id, rev, &e).unwrap();
    }),
    ("deleted", |w, id, rev| {
        conv::delete_messages(w.c, w.user, w.chat, &[(id, rev)]).unwrap();
    }),
    ("brought back", |w, id, _| {
        conv::undelete_messages(w.c, w.user, w.chat, &[id]).unwrap();
    }),
    ("given another swipe", |w, id, _| {
        let part = Part {
            kind: PartKind::Text,
            content: "another".into(),
        };
        conv::add_swipe(w.c, w.user, id, &[part]).unwrap();
    }),
];

/// Only a deleted message can be brought back.
fn prepare(w: &World<'_>, what: &str) {
    if what == "brought back" {
        conv::delete_messages(w.c, w.user, w.chat, &[(w.ids[1], 1)]).unwrap();
    }
}

fn patch(content: &str) -> MemoryPatch {
    MemoryPatch {
        content: Some(content.into()),
        ..MemoryPatch::default()
    }
}

#[tokio::test]
async fn only_a_change_of_text_or_range_forgets_what_was_told() {
    with(|w| {
        let (told, ranged, retold) = (w.remember(0, 2), w.remember(2, 3), w.remember(0, 2));
        w.hide(1, true);
        // Neither says anything new about the message.
        let switches = MemoryPatch {
            title: Some("Gate".into()),
            enabled: Some(false),
            order: Some(3),
            ..MemoryPatch::default()
        };
        w.change(told, &switches);
        w.change(told, &patch("text"));
        w.change(retold, &patch("other"));
        let wider = MemoryPatch {
            ranges: Some(w.range(1, 3)),
            ..MemoryPatch::default()
        };
        w.change(ranged, &wider);
        w.hide(1, false);
        assert!(!w.stale(told), "written before");
        assert!(w.stale(ranged), "covers it only since it was hidden");
        assert!(w.stale(retold), "written while it was hidden");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_text_checked_while_the_message_is_hidden_is_not_sure_to_tell_of_it() {
    with(|w| {
        let m = w.remember(0, 2);
        w.summarize(0, "Sum.", 2);
        let e = Edit {
            text: Some("changed".into()),
            ..Edit::default()
        };
        conv::edit(w.c, w.user, w.ids[1], 1, &e)?;
        w.hide(1, true);
        assert!(w.stale(m) && w.summary_stale());
        // Saying it is right clears the mark, without that message in view.
        w.change(m, &patch("text"));
        w.summarize(1, "Sum.", 2);
        assert!(!w.stale(m) && !w.summary_stale());
        w.hide(1, false);
        assert!(w.stale(m) && w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_summary_that_was_cleared_and_restored_still_tells_of_it() {
    with(|w| {
        w.summarize(0, "Sum.", 2);
        w.hide(1, true);
        memory::clear_summary(w.c, w.user, w.chat, 1)?;
        memory::restore_summary(w.c, w.user, w.chat, 1, 2)?;
        w.hide(1, false);
        assert!(!w.summary_stale());

        w.hide(1, true);
        w.summarize(3, "New.", 2);
        w.hide(1, false);
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn clearing_and_restoring_a_summary_keeps_its_mark() {
    with(|w| {
        let (c, u, chat) = (w.c, w.user, w.chat);
        // Shown while the summary is cleared.
        w.hide(1, true);
        w.summarize(0, "Sum.", 2);
        memory::clear_summary(c, u, chat, 1)?;
        w.hide(1, false);
        assert!(memory::restore_summary(c, u, chat, 1, 2)?.stale);
        // Marked before it is cleared.
        assert!(memory::clear_summary(c, u, chat, 3)?.stale);
        assert!(memory::restore_summary(c, u, chat, 1, 4)?.stale);
        // Saving it says that it is right.
        w.summarize(5, "Sum.", 2);
        assert!(!w.summary_stale());
        // The same for an edit while it is cleared (#850).
        memory::clear_summary(c, u, chat, 6)?;
        let e = Edit {
            text: Some("changed".into()),
            ..Edit::default()
        };
        conv::edit(c, u, w.ids[0], 1, &e)?;
        assert!(memory::restore_summary(c, u, chat, 1, 7)?.stale);
        // And when it was never cleared.
        assert!(memory::restore_summary(c, u, chat, 1, 8)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn it_is_marked_when_nobody_noted_what_came_first() {
    with(|w| {
        // As after an import, or hidden before the revisions were kept.
        let m = w.remember(0, 2);
        w.summarize(0, "Sum.", 2);
        w.hide(1, true);
        w.c.execute("UPDATE messages SET hidden_rev = NULL", [])?;

        // A copy of the chat does not know either.
        let copy = conv::duplicate(w.c, w.user, w.chat, None)?.chat_id;
        let (copied, theirs): (i64, i64) = w.c.query_row(
            "SELECT (SELECT id FROM messages WHERE chat_id = ?1 AND hidden),
                    (SELECT id FROM memory_entries WHERE chat_id = ?1 AND book_id IS NOT NULL)",
            [copy],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        hide(w.c, w.user, copied, false);
        assert!(w.stale(theirs));
        assert!(!w.stale(m), "the copy is another chat");
        w.hide(1, false);
        assert!(w.stale(m) && w.summary_stale());

        // From then on the copy keeps track like any chat.
        w.change(theirs, &patch("text"));
        hide(w.c, w.user, copied, true);
        hide(w.c, w.user, copied, false);
        assert!(!w.stale(theirs));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_version_is_marked_when_it_does_not_tell_of_a_message_shown_since() {
    with(|w| {
        let restore = |id, version| {
            let rev = entries::memory(w.c, w.user, id).unwrap().rev;
            entries::restore(w.c, w.user, id, version, rev).unwrap()
        };
        let told = w.remember(0, 2);
        let beside = w.remember(2, 3);
        w.hide(1, true);
        let m = w.remember(0, 2);
        w.hide(1, false);
        assert!(w.stale(m) && !w.stale(told));
        for id in [told, beside, m] {
            w.change(id, &patch("tells of it"));
            assert!(!w.stale(id));
        }
        // Hidden and shown once more: every text so far keeps what it was.
        w.hide(1, true);
        w.hide(1, false);
        assert!(!restore(told, 1).stale, "written before it was hidden");
        assert!(!restore(beside, 1).stale, "does not cover it");
        let back = restore(m, 1);
        assert!(back.stale, "written while it was hidden");

        // The restored text is a version too, and is no better as one.
        w.change(m, &patch("tells of it again"));
        assert!(!w.stale(m));
        assert!(restore(m, back.rev).stale);
        w.change(m, &patch("tells of it once more"));
        assert!(!restore(m, 2).stale, "written after it was shown");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_version_somebody_said_is_right_comes_back_without_a_mark() {
    with(|w| {
        w.hide(1, true);
        let m = w.remember(0, 2);
        w.hide(1, false);
        assert!(w.stale(m));
        // Saving the same text clears the mark and makes no version.
        w.change(m, &patch("text"));
        assert!(!w.stale(m));
        w.change(m, &patch("other"));
        let rev = entries::memory(w.c, w.user, m)?.rev;
        assert!(!entries::restore(w.c, w.user, m, 1, rev)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_version_whose_chat_is_gone_misses_nothing() {
    with(|w| {
        let (c, u) = (w.c, w.user);
        // A book that stays when the chat goes.
        let sera = c.query_row("SELECT id FROM characters", [], |r| r.get(0))?;
        let hers = books::create(c, u, "Hers", Scope::Character(sera), 0)?.id;
        w.hide(1, true);
        let n = NewMemory {
            content: "text".into(),
            ranges: w.range(0, 2),
            ..NewMemory::default()
        };
        let m = entries::create(c, u, hers, &n)?.id;
        w.hide(1, false);
        w.change(m, &patch("tells of it"));
        let rev = c.query_row("SELECT rev FROM chats WHERE id = ?1", [w.chat], |r| {
            r.get(0)
        })?;
        trash::delete(c, u, Kind::Chat, w.chat, rev)?;
        assert!(trash::purge(c, u, Kind::Chat, w.chat)?);
        let rev = entries::memory(c, u, m)?.rev;
        assert!(!entries::restore(c, u, m, 1, rev)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_version_from_before_a_covered_message_changed_is_marked() {
    for (what, change) in CHANGES {
        with(move |w| {
            let restore = |id, version| {
                let rev = entries::memory(w.c, w.user, id).unwrap().rev;
                entries::restore(w.c, w.user, id, version, rev).unwrap()
            };
            prepare(&w, what);
            let (covers, beside) = (w.remember(0, 2), w.remember(2, 3));
            // Two older texts, neither of them the current one.
            w.change(covers, &patch("second"));
            w.change(covers, &patch("third"));
            let rev =
                w.c.query_row("SELECT rev FROM messages WHERE id = ?1", [w.ids[1]], |r| {
                    r.get(0)
                })?;
            change(&w, w.ids[1], rev);
            assert!(w.stale(covers) && !w.stale(beside), "{what}");
            for id in [covers, beside] {
                w.change(id, &patch("written after"));
                assert!(!w.stale(id), "{what}");
            }
            let after = entries::memory(w.c, w.user, covers)?.rev;

            for version in 1..=3 {
                assert!(restore(covers, version).stale, "{what}: version {version}");
                w.change(covers, &patch("right again"));
                assert!(!w.stale(covers), "{what}");
            }
            assert!(!restore(covers, after).stale, "{what}: written after");
            assert!(!restore(beside, 1).stale, "{what}: does not cover it");
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_changed_message_marks_only_the_versions_with_ranges_that_hold_it() {
    with(|w| {
        // Read from the table: restoring other ranges marks the memory anyway.
        let marks = |id: i64| -> Vec<bool> {
            let sql = "SELECT stale FROM memory_entry_versions WHERE entry_id = ?1 ORDER BY rev";
            let mut st = w.c.prepare(sql).unwrap();
            let rows = st.query_map([id], |r| r.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        let to = |ranges: &[Range]| MemoryPatch {
            ranges: Some(ranges.to_vec()),
            ..MemoryPatch::default()
        };
        let gap = [w.range(0, 0), w.range(2, 3)].concat();
        let n = NewMemory {
            content: "text".into(),
            ranges: gap.clone(),
            ..NewMemory::default()
        };
        let m = entries::create(w.c, w.user, w.book, &n)?.id;
        w.change(m, &to(&w.range(0, 3)));
        w.reword(1);
        assert_eq!(marks(m), [false, true]);
        // The same words are right for these messages, not for the others.
        w.change(m, &to(&gap));
        assert_eq!(marks(m), [false, true, false]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn saying_that_a_text_is_right_leaves_versions_with_another_title_marked() {
    with(|w| {
        let titled = |title: &str| MemoryPatch {
            title: Some(title.into()),
            ..patch("text")
        };
        let m = w.remember(0, 2);
        w.change(m, &titled("Anna agrees"));
        let wrong = entries::memory(w.c, w.user, m)?.rev;
        w.reword(1);
        // The editor sends the text along with a new title.
        w.change(m, &titled("Anna refuses"));
        assert!(!w.stale(m));
        let rev = entries::memory(w.c, w.user, m)?.rev;
        assert!(entries::restore(w.c, w.user, m, wrong, rev)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn saving_the_same_words_again_keeps_when_an_older_version_was_written() {
    with(|w| {
        let m = w.remember(0, 2);
        w.hide(1, true);
        w.change(m, &patch("other"));
        w.change(m, &patch("text"));
        w.hide(1, false);
        assert!(w.stale(m), "written while it was hidden");
        w.change(m, &patch("tells of it"));
        let rev = entries::memory(w.c, w.user, m)?.rev;
        assert!(
            !entries::restore(w.c, w.user, m, 1, rev)?.stale,
            "written before it was hidden"
        );
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_fact_from_before_its_message_changed_is_marked() {
    with(|w| {
        for kind in [MemoryKind::Fact, MemoryKind::Relationship] {
            let (hit, other) = (w.learn(w.book, kind, 1), w.learn(w.book, kind, 2));
            // Two older texts, neither of them the current one.
            w.change(hit, &patch("second"));
            let second = entries::memory(w.c, w.user, hit)?.rev;
            w.change(hit, &patch("third"));
            w.reword(1);
            assert!(w.stale(hit) && !w.stale(other));
            w.change(hit, &patch("written after"));
            w.change(other, &patch("written after"));
            let after = entries::memory(w.c, w.user, hit)?.rev;
            assert!(!w.stale(hit));

            assert!(w.restored_stale(hit, second), "{kind:?}");
            // The person says that this text is right after all.
            w.change(hit, &patch("second"));
            assert!(w.restored_stale(hit, 1), "{kind:?}");
            w.change(hit, &patch("right again"));
            assert!(!w.restored_stale(hit, second), "{kind:?}: found right");
            assert!(!w.restored_stale(hit, after), "{kind:?}: written after");
            assert!(!w.restored_stale(other, 1), "{kind:?}: another message");
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn deleting_several_messages_marks_only_facts_learned_from_one_of_them() {
    with(|w| {
        let facts = [0, 1, 2, 3].map(|at| w.learn(w.book, MemoryKind::Fact, at));
        // Not the message between them.
        let gone = [w.ids[1], w.ids[3]].map(|id| {
            let rev = "SELECT rev FROM messages WHERE id = ?1";
            (id, w.c.query_row(rev, [id], |r| r.get(0)).unwrap())
        });
        conv::delete_messages(w.c, w.user, w.chat, &gone)?;
        let expected = [false, true, false, true];
        assert_eq!(facts.map(|id| w.stale(id)), expected);
        for id in facts {
            w.change(id, &patch("written after"));
        }
        assert_eq!(facts.map(|id| w.restored_stale(id, 1)), expected);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_change_where_a_fact_ended_does_not_mark_its_older_texts() {
    with(|w| {
        let m = w.learn(w.book, MemoryKind::Fact, 1);
        let at = MessageRef {
            chat_id: w.chat,
            message_id: w.ids[3],
        };
        item::end(w.c, w.user, (m, 1), at.into())?;
        w.reword(3);
        assert!(w.stale(m));
        w.change(m, &patch("other"));
        assert!(!w.restored_stale(m, 1), "it was not learned from that one");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn the_first_text_of_a_fact_from_a_message_that_changed_meanwhile_stays_marked() {
    with(|w| {
        let old = w.learn(w.book, MemoryKind::Fact, 1);
        let at = MessageRef {
            chat_id: w.chat,
            message_id: w.ids[2],
        };
        let new = Rewrite {
            content: "new".into(),
            tells_of: w.told(2),
            connection_id: None,
            prompt: None,
            changed: true,
        };
        let new = item::replace(w.c, w.user, (old, 1), at.into(), new)?;
        assert!(new.stale);
        w.change(new.id, &patch("right"));
        assert!(!w.stale(new.id));
        assert!(w.restored_stale(new.id, 1));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_fact_whose_chat_is_gone_is_not_marked() {
    with(|w| {
        let (c, u) = (w.c, w.user);
        let hers = books::create(c, u, "Hers", Scope::Character(w.sera()), 0)?.id;
        let m = w.learn(hers, MemoryKind::Fact, 1);
        w.reword(1);
        w.change(m, &patch("written after"));
        let rev = c.query_row("SELECT rev FROM chats WHERE id = ?1", [w.chat], |r| {
            r.get(0)
        })?;
        trash::delete(c, u, Kind::Chat, w.chat, rev)?;
        assert!(trash::purge(c, u, Kind::Chat, w.chat)?);
        assert!(!w.restored_stale(m, 1));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_combined_memory_from_before_a_source_changed_is_marked() {
    with(|w| {
        let scenes = [
            w.remember(0, 0),
            w.remember(1, 1),
            w.remember(2, 2),
            w.remember(3, 3),
        ];
        let (arc, other) = (w.combine(&scenes[..2]), w.combine(&scenes[2..]));
        let top = w.combine(&[arc, other]);
        w.change(arc, &patch("second"));
        w.change(top, &patch("top second"));

        // Its switches are no part of what was read.
        let off = MemoryPatch {
            order: Some(5),
            ..MemoryPatch::default()
        };
        w.change(scenes[0], &off);
        w.change(arc, &patch("third"));
        w.change(top, &patch("top third"));
        assert!(!w.restored_stale(arc, 1), "only the order changed");
        w.change(arc, &patch("third"));
        w.change(top, &patch("top third"));

        w.change(scenes[0], &patch("the scene went another way"));
        assert!(w.stale(arc) && w.stale(top) && !w.stale(other));
        for id in [arc, top] {
            w.change(id, &patch("written after"));
            let after = entries::memory(w.c, w.user, id)?.rev;
            assert!(w.restored_stale(id, 1));
            w.change(id, &patch("right again"));
            assert!(!w.restored_stale(id, after), "written after");
        }
        assert!(!w.restored_stale(other, 1), "made from other scenes");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_summary_is_marked_when_it_does_not_tell_of_a_message_shown_since() {
    with(|w| {
        let restore = |version, base| {
            memory::restore_summary(w.c, w.user, w.chat, version, base)
                .unwrap()
                .stale
        };
        w.summarize(0, "Short.", 0);
        w.summarize(1, "Before.", 2);
        w.hide(1, true);
        w.summarize(2, "Without it.", 2);
        w.summarize(3, "Without it, longer.", 3);
        w.hide(1, false);
        assert!(w.summary_stale());
        w.summarize(4, "Tells of it.", 3);
        assert!(!w.summary_stale());
        // Hidden and shown once more: every text so far keeps what it was.
        w.hide(1, true);
        w.hide(1, false);

        assert!(!restore(1, 5), "does not cover it");
        assert!(!restore(2, 6), "written before it was hidden");
        assert!(!restore(5, 7), "written after it was shown");
        for (version, base) in [(3, 8), (4, 10)] {
            assert!(restore(version, base), "written while it was hidden");
            w.summarize(base + 1, "Right again.", 3);
            assert!(!w.summary_stale());
        }
        // The restored text is a version too, and is no better as one.
        assert!(restore(9, 12));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_summary_shown_while_cleared_marks_its_versions_and_a_save_that_agrees_clears_them() {
    with(|w| {
        let (c, u, chat) = (w.c, w.user, w.chat);
        w.hide(1, true);
        w.summarize(0, "Sum.", 2);
        memory::clear_summary(c, u, chat, 1)?;
        w.hide(1, false);
        w.summarize(2, "Tells of it.", 2);
        assert!(memory::restore_summary(c, u, chat, 1, 3)?.stale);
        // Somebody says the same words are right for these messages.
        w.summarize(4, "Sum.", 2);
        w.summarize(5, "Other.", 2);
        assert!(!memory::restore_summary(c, u, chat, 1, 6)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_version_that_covers_another_branch_is_not_marked() {
    with(|w| {
        // Beside the second message, so its id is higher but not below it.
        let turn = NewTurn {
            images: &[],
            author: AuthorKind::User,
            author_id: None,
            author_name: "Alice",
            text: "another way",
            parent_id: Some(w.ids[0]),
            heard_by: &[],
            extra: None,
        };
        let beside = conv::append(w.c, w.user, w.chat, &turn)?.message.id;
        w.hide(1, true);
        let n = NewSummary {
            content: "Another way.",
            last_message_id: beside,
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        };
        memory::save_summary(w.c, w.user, w.chat, 0, &n)?;
        w.hide(1, false);
        w.summarize(1, "Sum.", 2);
        assert!(!memory::restore_summary(w.c, w.user, w.chat, 1, 2)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_copy_of_a_chat_knows_that_its_summary_is_out_of_date() {
    with(|w| {
        let (c, u) = (w.c, w.user);
        w.hide(1, true);
        w.summarize(0, "Sum.", 2);
        w.hide(1, false);
        let copy = conv::duplicate(c, u, w.chat, None)?.chat_id;
        let last = memory::summary(c, u, copy)?.unwrap().last_message_id;
        let n = NewSummary {
            content: "Tells of it.",
            last_message_id: last,
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        };
        memory::save_summary(c, u, copy, 1, &n)?;
        assert!(memory::restore_summary(c, u, copy, 1, 2)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_summary_that_is_right_for_some_messages_is_not_for_more_of_them() {
    with(|w| {
        w.hide(1, true);
        w.summarize(0, "Sum.", 3);
        w.summarize(1, "Sum.", 2);
        w.hide(1, false);
        assert!(w.summary_stale());
        w.summarize(2, "Sum.", 2);
        assert!(!w.summary_stale());
        assert!(memory::restore_summary(w.c, w.user, w.chat, 1, 3)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_restored_summary_from_before_a_covered_message_changed_is_marked() {
    for (what, change) in CHANGES {
        with(move |w| {
            let restore = |version, base| {
                memory::restore_summary(w.c, w.user, w.chat, version, base)
                    .unwrap()
                    .stale
            };
            prepare(&w, what);
            w.summarize(0, "Short.", 0);
            // Two older texts, neither of them the current one.
            w.summarize(1, "First.", 2);
            w.summarize(2, "Second.", 3);
            w.summarize(3, "Third.", 3);
            change(&w, w.ids[1], 1);
            assert!(w.summary_stale(), "{what}");
            w.summarize(4, "Written after.", 3);
            assert!(!w.summary_stale(), "{what}");

            assert!(!restore(1, 5), "{what}: does not cover it");
            assert!(!restore(5, 6), "{what}: written after");
            for (version, base) in [(2, 7), (3, 9), (4, 11)] {
                assert!(restore(version, base), "{what}: version {version}");
                w.summarize(base + 1, "Right again.", 3);
                assert!(!w.summary_stale(), "{what}");
            }
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_restored_summary_that_ends_at_a_deleted_message_is_marked() {
    with(|w| {
        let (c, u, chat) = (w.c, w.user, w.chat);
        w.summarize(0, "Sum.", 3);
        w.summarize(1, "Shorter.", 2);
        // The summary does not cover it any more, its first text does.
        conv::delete_messages(c, u, chat, &[(w.ids[3], 1)])?;
        assert!(!w.summary_stale());
        let back = memory::restore_summary(c, u, chat, 1, 2)?;
        assert!(back.stale);
        assert_eq!(back.last_message_id, w.ids[3]);

        // The same words are right for the messages that are left, and only
        // for those.
        w.summarize(3, "Sum.", 3);
        assert!(!w.summary_stale());
        assert!(memory::restore_summary(c, u, chat, 1, 4)?.stale);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn deleting_several_messages_marks_only_summaries_that_cover_one_of_them() {
    with(|w| {
        for (base, last) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
            w.summarize(base, "Sum.", last);
        }
        // Beside the second message and newer than all of them.
        let turn = NewTurn {
            images: &[],
            author: AuthorKind::User,
            author_id: None,
            author_name: "Alice",
            text: "another way",
            parent_id: Some(w.ids[0]),
            heard_by: &[],
            extra: None,
        };
        let beside = conv::append(w.c, w.user, w.chat, &turn)?.message.id;
        let n = NewSummary {
            content: "Another way.",
            last_message_id: beside,
            source: Source::Manual,
            connection_id: None,
            prompt: None,
        };
        memory::save_summary(w.c, w.user, w.chat, 4, &n)?;
        conv::delete_messages(w.c, w.user, w.chat, &[(w.ids[3], 1), (w.ids[1], 1)])?;
        let marks = || -> Vec<bool> {
            let sql = "SELECT stale FROM memory_entry_versions ORDER BY rev";
            let mut st = w.c.prepare(sql).unwrap();
            let rows = st.query_map([], |r| r.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        assert_eq!(marks(), [false, true, true, true, false]);

        // One of each branch: no text covers both.
        for (base, last) in [(5, w.ids[2]), (6, beside)] {
            let n = NewSummary {
                last_message_id: last,
                ..n.clone()
            };
            memory::save_summary(w.c, w.user, w.chat, base, &n)?;
        }
        conv::delete_messages(w.c, w.user, w.chat, &[(w.ids[2], 1), (beside, 1)])?;
        assert_eq!(marks()[5..], [true, true]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn deleting_or_bringing_back_a_message_again_marks_nothing() {
    with(|w| {
        let (c, u, chat) = (w.c, w.user, w.chat);
        let restored = |base| memory::restore_summary(c, u, chat, 1, base).unwrap().stale;
        let id = w.ids[1];
        // As a second device with an old view can.
        conv::delete_messages(c, u, chat, &[(id, 1)])?;
        w.summarize(0, "Written after.", 3);
        w.summarize(1, "Short.", 0);
        conv::delete_messages(c, u, chat, &[(id, 1)])?;
        assert!(!restored(2));

        conv::undelete_messages(c, u, chat, &[id])?;
        w.summarize(3, "Written after.", 3);
        assert!(!w.summary_stale());
        conv::undelete_messages(c, u, chat, &[id])?;
        assert!(!w.summary_stale());
        assert!(!restored(4));
        Ok(())
    })
    .await;
}

/// How a job on a covered reply goes, once it is queued.
type Course = fn(&World<'_>, i64);

fn run(w: &World<'_>, job: i64, saved: &str) {
    assert!(gens::start(w.c, job, None, None).unwrap());
    if !saved.is_empty() {
        gens::flush(w.c, job, saved).unwrap();
    }
}

fn end(w: &World<'_>, job: i64, how: End, text: &str) {
    gens::finish(w.c, job, how, text, None).unwrap();
}

const WITH_TEXT: [(&str, Course); 5] = [
    ("done", |w, job| {
        run(w, job, " More");
        end(w, job, End::Done, " More text.");
    }),
    ("done before a flush", |w, job| {
        run(w, job, "");
        end(w, job, End::Done, " More text.");
    }),
    ("stopped part way", |w, job| {
        run(w, job, " More");
        end(w, job, End::Cancelled, " More");
    }),
    ("failed part way", |w, job| {
        run(w, job, " More");
        end(w, job, End::Error, " More");
    }),
    ("cut off by a crash", |w, job| {
        run(w, job, " More");
        gens::recover(w.c).unwrap();
    }),
];

const WITHOUT_TEXT: [(&str, Course); 6] = [
    ("stopped in the queue", |w, job| {
        assert!(gens::cancel_queued(w.c, job).unwrap());
    }),
    ("stopped before any text", |w, job| {
        run(w, job, "");
        end(w, job, End::Cancelled, "");
    }),
    ("done with nothing", |w, job| {
        run(w, job, "");
        end(w, job, End::Done, "");
    }),
    ("only blank text", |w, job| {
        run(w, job, " \n");
        end(w, job, End::Done, " \n");
    }),
    ("failed before any text", |w, job| {
        run(w, job, "");
        end(w, job, End::Error, "");
    }),
    ("a crash before any text", |w, job| {
        run(w, job, "");
        gens::recover(w.c).unwrap();
    }),
];

impl World<'_> {
    /// Adds a reply of Sera as the fifth message.
    fn reply(&mut self) -> i64 {
        let turn = NewTurn {
            images: &[],
            author: AuthorKind::Character,
            author_id: Some(self.sera()),
            author_name: "Sera",
            text: "Reply.",
            parent_id: None,
            heard_by: &[],
            extra: None,
        };
        let id = conv::append(self.c, self.user, self.chat, &turn)
            .unwrap()
            .message
            .id;
        self.ids.push(id);
        id
    }

    /// Queues a job that writes to the message `target`.
    fn job(&self, kind: GenKind, target: i64) -> i64 {
        let new = NewConnection {
            name: "Test",
            kind: "koboldcpp",
            base_url: "http://127.0.0.1:1",
            caps: &serde_json::json!({}),
        };
        let connection_id = connections::create(self.c, self.user, &new).unwrap().id;
        let job = Enqueue {
            chat_id: Some(self.chat),
            kind,
            target: Some(target),
            connection_id,
            request: serde_json::json!({}),
            priority: 0,
            revise: None,
            owner: gens::OWNER_CHAT.into(),
            label: String::new(),
            detail: serde_json::Value::Null,
        };
        gens::enqueue(self.c, self.user, &job).unwrap().id
    }

    /// Of the current texts and of all stored ones: `(marked, all)`.
    fn marks(&self) -> [(i64, i64); 2] {
        ["memory_entries", "memory_entry_versions"].map(|table| {
            let sql = format!("SELECT coalesce(sum(stale), 0), count(*) FROM {table}");
            self.c
                .query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
        })
    }
}

/// The reply, covered by a summary, a memory and a fact with two texts each.
fn cover(w: &mut World<'_>) -> i64 {
    let id = w.reply();
    w.summarize(0, "First.", 4);
    w.summarize(1, "Second.", 4);
    let memory = w.remember(3, 4);
    w.change(memory, &patch("second"));
    let fact = w.learn(w.book, MemoryKind::Fact, 4);
    w.change(fact, &patch("second"));
    id
}

#[tokio::test]
async fn a_job_that_gives_a_covered_reply_text_marks_what_covers_it() {
    for kind in [GenKind::Swipe, GenKind::Continue] {
        for (what, course) in WITH_TEXT {
            with(move |mut w| {
                let reply = cover(&mut w);
                let [(_, texts), (_, versions)] = w.marks();
                // This one ends before the reply.
                let other = w.remember(0, 3);
                let job = w.job(kind, reply);
                let queued = w.marks().map(|(marked, _)| marked);
                assert_eq!(queued, [0, 0], "{kind:?} {what}: queued");
                course(&w, job);
                assert!(!w.stale(other), "{kind:?} {what}");
                let [(marked, _), (marked_versions, _)] = w.marks();
                assert_eq!(
                    (marked, marked_versions),
                    (texts, versions),
                    "{kind:?} {what}"
                );
                Ok(())
            })
            .await;
        }
    }
}

#[tokio::test]
async fn a_job_that_gives_a_covered_reply_no_text_marks_nothing() {
    for kind in [GenKind::Swipe, GenKind::Continue] {
        for (what, course) in WITHOUT_TEXT {
            with(move |mut w| {
                let reply = cover(&mut w);
                let job = w.job(kind, reply);
                course(&w, job);
                let [(marked, _), (versions, _)] = w.marks();
                assert_eq!((marked, versions), (0, 0), "{kind:?} {what}");
                Ok(())
            })
            .await;
        }
    }
}

#[tokio::test]
async fn a_summary_saved_while_a_covered_reply_is_written_is_marked_at_the_end() {
    with(|mut w| {
        let reply = w.reply();
        let job = w.job(GenKind::Continue, reply);
        run(&w, job, " More");
        w.summarize(0, "Tells of the first half.", 4);
        end(&w, job, End::Done, " More text.");
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_reply_deleted_while_it_is_written_marks_no_summary_saved_since() {
    with(|mut w| {
        let reply = w.reply();
        w.ids.push(say(w.c, w.user, w.chat));
        let job = w.job(GenKind::Swipe, reply);
        run(&w, job, "More");
        let rev = "SELECT rev FROM messages WHERE id = ?1";
        let rev = w.c.query_row(rev, [reply], |r| r.get(0))?;
        conv::delete_messages(w.c, w.user, w.chat, &[(reply, rev)])?;
        w.summarize(0, "Written without it.", 5);
        end(&w, job, End::Done, "More text.");
        assert!(!w.summary_stale());
        conv::undelete_messages(w.c, w.user, w.chat, &[reply])?;
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_job_in_a_chat_in_the_trash_still_ends_and_marks() {
    for crash in [false, true] {
        with(move |mut w| {
            let reply = cover(&mut w);
            let job = w.job(GenKind::Continue, reply);
            run(&w, job, " More");
            let rev = "SELECT rev FROM chats WHERE id = ?1";
            let rev = w.c.query_row(rev, [w.chat], |r| r.get(0))?;
            trash::delete(w.c, w.user, Kind::Chat, w.chat, rev)?;
            if crash {
                gens::recover(w.c)?;
            } else {
                end(&w, job, End::Done, " More text.");
            }
            for (marked, all) in w.marks() {
                assert_eq!(marked, all, "crash: {crash}");
            }
            Ok(())
        })
        .await;
    }
}

/// A copy made while the reply is written has no job that ends.
#[tokio::test]
async fn a_chat_copied_while_a_covered_reply_is_written_is_marked_in_the_copy() {
    for kind in [GenKind::Swipe, GenKind::Continue] {
        // The status, and the text so far.
        for (status, text) in [("running", " More"), ("waiting", " More"), ("running", "")] {
            with(move |mut w| {
                let reply = cover(&mut w);
                let job = w.job(kind, reply);
                run(&w, job, text);
                let sql = "UPDATE generations SET status = ?2 WHERE id = ?1";
                w.c.execute(sql, (job, status))?;
                let all = conv::duplicate(w.c, w.user, w.chat, None)?.chat_id;
                let path = conv::duplicate(w.c, w.user, w.chat, Some(reply))?.chat_id;
                let before = conv::duplicate(w.c, w.user, w.chat, Some(w.ids[3]))?.chat_id;
                let stale = |chat: i64| -> (i64, i64) {
                    let sql = "SELECT coalesce(sum(stale), 0), count(*) FROM memory_entries
                               WHERE coalesce(chat_id, (SELECT scope_id FROM memory_books b
                                                        WHERE b.id = book_id)) = ?1";
                    w.c.query_row(sql, [chat], |r| Ok((r.get(0)?, r.get(1)?)))
                        .unwrap()
                };
                for chat in [all, path] {
                    let (marked, texts) = stale(chat);
                    assert_eq!(texts, 3);
                    let expected = if text.is_empty() { 0 } else { texts };
                    assert_eq!(marked, expected, "{kind:?} {status} {text:?}");
                }
                assert_eq!(stale(before).0, 0, "{kind:?}: without the reply");
                assert_eq!(stale(w.chat).0, 0, "{kind:?}: it still runs here");
                Ok(())
            })
            .await;
        }
    }
}

/// Goes from the alternate shown to another one of message `id`.
type Leave = fn(&World<'_>, i64);

impl World<'_> {
    fn rev(&self, id: i64) -> i64 {
        let sql = "SELECT rev FROM messages WHERE id = ?1";
        self.c.query_row(sql, [id], |r| r.get(0)).unwrap()
    }

    fn pick(&self, id: i64, index: i64) {
        conv::select_swipe(self.c, self.user, id, index, self.rev(id)).unwrap();
    }

    fn remove(&self, id: i64, index: i64) {
        conv::delete_swipe(self.c, self.user, id, index, self.rev(id)).unwrap();
    }

    fn shown(&self, id: i64) -> i64 {
        let sql = "SELECT active_swipe FROM messages WHERE id = ?1";
        self.c.query_row(sql, [id], |r| r.get(0)).unwrap()
    }

    /// Regenerates a reply, which fails before any text and so leaves an
    /// empty alternate.
    fn fail(&self, id: i64) {
        let job = self.job(GenKind::Swipe, id);
        run(self, job, "");
        end(self, job, End::Error, "");
    }

    fn marked(&self) -> [i64; 2] {
        self.marks().map(|(marked, _)| marked)
    }
}

/// From the empty alternate 1 back to the reply 0.
const BACK: [(&str, Leave); 3] = [
    ("removed", |w, id| w.remove(id, 1)),
    ("picked", |w, id| w.pick(id, 0)),
    ("only one kept", |w, id| {
        conv::keep_swipe(w.c, w.user, id, 0, w.rev(id)).unwrap();
    }),
];

#[tokio::test]
async fn going_back_from_an_empty_alternate_marks_nothing() {
    // The others leave no alternate.
    for (what, course) in WITHOUT_TEXT.into_iter().skip(4) {
        for (how, leave) in BACK {
            with(move |mut w| {
                let reply = cover(&mut w);
                let job = w.job(GenKind::Swipe, reply);
                course(&w, job);
                assert_eq!(w.shown(reply), 1, "{what}");
                leave(&w, reply);
                assert_eq!(w.shown(reply), 0, "{what}, {how}");
                assert_eq!(w.marked(), [0, 0], "{what}, {how}");
                Ok(())
            })
            .await;
        }
    }
}

#[tokio::test]
async fn going_back_from_several_empty_alternates_marks_nothing() {
    let ways: [(&str, Leave); 2] = [
        ("one by one", |w, id| {
            w.remove(id, 2);
            w.remove(id, 1);
        }),
        ("at once", |w, id| w.pick(id, 0)),
    ];
    for (how, leave) in ways {
        with(move |mut w| {
            let reply = cover(&mut w);
            w.fail(reply);
            w.fail(reply);
            assert_eq!(w.shown(reply), 2);
            leave(&w, reply);
            assert_eq!(w.shown(reply), 0, "{how}");
            assert_eq!(w.marked(), [0, 0], "{how}");
            Ok(())
        })
        .await;
    }
}

/// A reply whose second alternate is the one that is covered.
fn cover_second(w: &mut World<'_>) -> i64 {
    let reply = w.reply();
    let part = Part {
        kind: PartKind::Text,
        content: "Second reply.".into(),
    };
    conv::add_swipe(w.c, w.user, reply, &[part]).unwrap();
    w.summarize(0, "Tells of the second.", 4);
    w.fail(reply);
    reply
}

#[tokio::test]
async fn going_from_an_empty_alternate_to_another_reply_than_before_marks() {
    with(|mut w| {
        let reply = cover_second(&mut w);
        w.pick(reply, 0);
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn the_reply_shown_before_is_known_after_alternates_moved() {
    with(|mut w| {
        let reply = cover_second(&mut w);
        w.remove(reply, 0);
        assert_eq!(w.shown(reply), 1);
        // Undone and done again, so it moves up too.
        let sql = "SELECT id FROM removed_swipes WHERE message_id = ?1";
        let gone: i64 = w.c.query_row(sql, [reply], |r| r.get(0))?;
        conv::restore_swipes(w.c, w.user, reply, &[gone], w.rev(reply))?;
        assert_eq!(w.shown(reply), 2);
        w.remove(reply, 0);
        w.remove(reply, 1);
        assert!(!w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn another_alternate_in_the_place_of_the_removed_reply_marks() {
    with(|mut w| {
        let reply = w.reply();
        w.summarize(0, "Tells of the first.", 4);
        let part = Part {
            kind: PartKind::Text,
            content: "Second reply.".into(),
        };
        conv::add_swipe(w.c, w.user, reply, &[part])?;
        w.pick(reply, 0);
        w.summarize(1, "Tells of the first again.", 4);
        assert!(!w.summary_stale());
        w.fail(reply);
        w.remove(reply, 0);
        w.remove(reply, 1);
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_text_written_while_an_empty_alternate_was_shown_is_marked_when_the_reply_is_back() {
    for (how, leave) in BACK {
        with(move |mut w| {
            let reply = w.reply();
            let before = w.remember(3, 4);
            w.fail(reply);
            let during = w.remember(3, 4);
            w.summarize(0, "Written without the reply.", 4);
            leave(&w, reply);
            assert!(w.stale(during) && w.summary_stale(), "{how}");
            assert!(!w.stale(before), "{how}");
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_reply_edited_behind_an_empty_alternate_marks_also_what_was_written_since() {
    with(|mut w| {
        let reply = cover(&mut w);
        w.fail(reply);
        let e = Edit {
            swipe: Some(0),
            text: Some("changed".into()),
            ..Edit::default()
        };
        conv::edit(w.c, w.user, reply, w.rev(reply), &e)?;
        for (marked, all) in w.marks() {
            assert_eq!(marked, all);
        }
        w.summarize(2, "Written after the edit.", 4);
        assert!(!w.summary_stale());
        w.pick(reply, 0);
        assert!(w.summary_stale());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn going_back_from_an_alternate_that_got_text_later_marks() {
    let fills: [(&str, Leave); 2] = [
        ("edited", |w, id| {
            let e = Edit {
                text: Some("Written by hand.".into()),
                ..Edit::default()
            };
            conv::edit(w.c, w.user, id, w.rev(id), &e).unwrap();
        }),
        ("continued", |w, id| {
            let job = w.job(GenKind::Continue, id);
            run(w, job, "More");
            end(w, job, End::Done, "More text.");
        }),
    ];
    for (what, fill) in fills {
        with(move |mut w| {
            let reply = cover(&mut w);
            w.fail(reply);
            fill(&w, reply);
            w.summarize(2, "Tells of the new text.", 4);
            let fact = w.learn(w.book, MemoryKind::Fact, 4);
            w.pick(reply, 0);
            assert!(w.summary_stale() && w.stale(fact), "{what}");
            Ok(())
        })
        .await;
    }
}

/// The alternate goes with the job, which shows the reply again.
#[tokio::test]
async fn a_text_written_while_a_regenerate_had_none_is_marked_when_it_is_stopped() {
    for (what, course) in WITHOUT_TEXT.into_iter().take(4) {
        with(move |mut w| {
            let reply = w.reply();
            let before = w.remember(3, 4);
            let job = w.job(GenKind::Swipe, reply);
            w.summarize(0, "Written without the reply.", 4);
            course(&w, job);
            assert_eq!(w.shown(reply), 0, "{what}");
            assert!(w.summary_stale(), "{what}");
            assert!(!w.stale(before), "{what}");
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_stopped_regenerate_of_a_deleted_reply_marks_no_summary_saved_since() {
    with(|mut w| {
        let reply = w.reply();
        w.ids.push(say(w.c, w.user, w.chat));
        let job = w.job(GenKind::Swipe, reply);
        run(&w, job, "");
        conv::delete_messages(w.c, w.user, w.chat, &[(reply, w.rev(reply))])?;
        w.summarize(0, "Written without it.", 5);
        end(&w, job, End::Cancelled, "");
        assert!(!w.summary_stale());
        Ok(())
    })
    .await;
}
