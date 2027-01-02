// SPDX-License-Identifier: AGPL-3.0-or-later

//! The vectors of search by meaning: a long text has one per piece, and is
//! done only with its last one (#994).

use rt_store::connections::{self, NewConnection};
use rt_store::conversation as conv;
use rt_store::generations::{self as gens, End, Enqueue, GenKind};
use rt_store::rusqlite::Connection;
use rt_store::search::{self, PieceVector};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};
use serde_json::{Value, json};

const MODEL: &str = "m";

/// A database with one user and one message, and the message's place in the
/// search index.
async fn world(text: &'static str) -> (tempfile::TempDir, Store, i64, i64) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (user, id) = store
        .write(Durability::Full, move |tx| {
            let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
            tx.execute(
                "INSERT INTO chats (id, user_id, kind, title, created_at, updated_at)
                 VALUES (1, ?1, 'solo', 't', 0, 0)",
                [user],
            )?;
            tx.execute(
                "INSERT INTO messages (id, chat_id, author_kind, author_name, created_at)
                 VALUES (1, 1, 'user', 'Ann', 0)",
                [],
            )?;
            tx.execute(
                "INSERT INTO message_parts VALUES (1, 0, 0, 'text', ?1)",
                [text],
            )?;
            Ok((
                user,
                tx.query_row("SELECT id FROM search_map", [], |r| r.get(0))?,
            ))
        })
        .await
        .unwrap();
    (dir, store, user, id)
}

fn piece(start: usize, end: usize) -> PieceVector {
    PieceVector {
        range: start..end,
        vector: vec![start as u8; 4],
    }
}

/// `(done, indexed)`: the pieces an unfinished text has, and how many texts
/// count as indexed.
fn state(c: &Connection, user: i64, model: &str) -> (Option<usize>, i64) {
    let todo = search::unembedded(c, &[user], model, 10).unwrap();
    let (indexed, total) = search::index_status(c, user, model).unwrap();
    assert_eq!(total, 1);
    (todo.first().map(|t| t.done), indexed)
}

fn stored(c: &Connection, user: i64, model: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    search::each_vector(c, user, model, |p| {
        assert_eq!(p.vector, vec![p.start as u8; 4]);
        out.push((p.start, p.end));
    })
    .unwrap();
    out
}

#[tokio::test]
async fn a_text_is_done_with_its_last_piece() {
    let text = "one two three";
    let (_dir, store, user, id) = world(text).await;
    store
        .write(Durability::Full, move |tx| {
            assert_eq!(state(tx, user, MODEL), (Some(0), 0));
            // Out of turn: the first piece is not there.
            assert!(!search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                1,
                &[piece(4, 7)],
                false
            )?);
            assert!(search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                0,
                &[piece(0, 3)],
                false
            )?);
            assert_eq!(state(tx, user, MODEL), (Some(1), 0));
            let rest = [piece(4, 7), piece(8, 13)];
            assert!(search::put_vectors(tx, MODEL, id, text, 1, &rest, true)?);
            assert_eq!(state(tx, user, MODEL), (None, 1));
            assert_eq!(stored(tx, user, MODEL), [(0, 3), (4, 7), (8, 13)]);

            // Another model starts over, and leaves nothing of the first.
            assert_eq!(state(tx, user, "other"), (Some(0), 0));
            assert!(search::put_vectors(
                tx,
                "other",
                id,
                text,
                0,
                &[piece(0, 13)],
                true
            )?);
            assert_eq!(state(tx, user, "other"), (None, 1));
            assert_eq!(stored(tx, user, MODEL), []);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_edited_text_never_gets_vectors_of_the_old_one() {
    let text = "one two three";
    let (_dir, store, user, id) = world(text).await;
    store
        .write(Durability::Full, move |tx| {
            assert!(search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                0,
                &[piece(0, 3)],
                false
            )?);
            tx.execute("UPDATE message_parts SET content = 'four five six'", [])?;
            // The newest part gets the id of its old text again, so the id
            // alone does not tell them apart.
            let now: i64 = tx.query_row("SELECT id FROM search_map", [], |r| r.get(0))?;
            assert_eq!(now, id);
            assert_eq!(state(tx, user, MODEL), (Some(0), 0));
            assert!(!search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                0,
                &[piece(0, 13)],
                true
            )?);
            assert!(!search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                1,
                &[piece(4, 13)],
                true
            )?);
            assert_eq!(stored(tx, user, MODEL), []);
            // Gone altogether.
            tx.execute("DELETE FROM message_parts", [])?;
            assert!(!search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                0,
                &[piece(0, 13)],
                true
            )?);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_snippet_comes_from_the_piece_that_was_found() {
    let text = "The storm is over. {{user}} finds a silver locket. They go home.";
    let (_dir, store, user, id) = world(text).await;
    store
        .read(move |c| {
            let snippet = |range: std::ops::Range<usize>| {
                let hits = search::hits_by_id(c, user, &[(id, range)], &[]).unwrap();
                hits[0].as_ref().unwrap().snippet.clone()
            };
            assert_eq!(snippet(19..50), "…You finds a silver locket.…");
            assert_eq!(snippet(0..18), "The storm is over.…");
            assert_eq!(snippet(51..64), "…They go home.");
            // An edit since then: no such place, so all of it.
            assert!(snippet(60..900).starts_with("The storm"));
            Ok(())
        })
        .await
        .unwrap();
}

/// Vectors from before stand for the start of a message only. They keep the
/// message findable until it is indexed again, and then go.
#[tokio::test]
async fn the_migration_keeps_old_vectors_until_a_message_is_indexed_again() {
    let text = "one two three";
    let (_dir, store, user, id) = world(text).await;
    let sql = rt_store::migrate::MIGRATIONS
        .iter()
        .find(|m| m.name == "message_vector_pieces")
        .unwrap()
        .sql;
    store
        .write(Durability::Full, move |tx| {
            // As it was before, with a vector that lost its text.
            tx.execute_batch(
                "DROP TABLE message_vectors;
                 CREATE TABLE message_vectors (
                     search_id INTEGER PRIMARY KEY, model TEXT NOT NULL, vector BLOB NOT NULL
                 ) STRICT;
                 INSERT INTO message_vectors SELECT id, 'm', x'00000000' FROM search_map;
                 INSERT INTO message_vectors VALUES (999, 'm', x'00000000');",
            )?;
            tx.execute_batch(sql)?;
            let rows = |tx: &Connection| -> i64 {
                tx.query_row("SELECT count(*) FROM message_vectors", [], |r| r.get(0))
                    .unwrap()
            };
            assert_eq!(rows(tx), 1);
            // Found by its start, but not indexed yet.
            assert_eq!(stored(tx, user, MODEL), [(0, 13)]);
            assert_eq!(state(tx, user, MODEL), (Some(0), 0));
            assert!(!search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                1,
                &[piece(4, 7)],
                false
            )?);

            assert!(search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                0,
                &[piece(0, 3)],
                false
            )?);
            assert_eq!(stored(tx, user, MODEL), [(0, 3)]);
            assert_eq!(state(tx, user, MODEL), (Some(1), 0));
            assert!(search::put_vectors(
                tx,
                MODEL,
                id,
                text,
                1,
                &[piece(4, 13)],
                true
            )?);
            assert_eq!(state(tx, user, MODEL), (None, 1));

            // The trigger that clears the vectors of a removed text is back.
            tx.execute("DELETE FROM message_parts", [])?;
            assert_eq!(rows(tx), 0);
            Ok(())
        })
        .await
        .unwrap();
}

/// A second message in the chat of [`world`], with one text.
fn add_message(c: &Connection, id: i64, status: &str, text: &str) {
    c.execute(
        "INSERT INTO messages (id, chat_id, author_kind, author_name, status, created_at)
         VALUES (?1, 1, 'character', 'Mira', ?2, 0)",
        (id, status),
    )
    .unwrap();
    c.execute(
        "INSERT INTO message_parts VALUES (?1, 0, 0, 'text', ?2)",
        (id, text),
    )
    .unwrap();
}

/// Indexes everything there is to index.
fn index_all(c: &Connection, user: i64) {
    for t in search::unembedded(c, &[user], MODEL, 100).unwrap() {
        let whole = [piece(0, t.text.len())];
        assert!(search::put_vectors(c, MODEL, t.search_id, &t.text, 0, &whole, true).unwrap());
    }
}

/// `(indexed, total)`, after checking that what is left is what the index
/// still has to read, for the user and for an administrator.
fn progress(c: &Connection, user: i64) -> (i64, i64) {
    let (indexed, total) = search::index_status(c, user, MODEL).unwrap();
    let todo = search::unembedded(c, &[user], MODEL, 100).unwrap().len() as i64;
    assert_eq!(total - indexed, todo, "left for the user");
    let admin = rt_store::admin::jobs(c).unwrap().search_unindexed;
    assert_eq!(admin, todo, "left for an administrator");
    (indexed, total)
}

/// [`world`] with search by meaning turned on.
async fn meaning_on(text: &'static str) -> (tempfile::TempDir, Store, i64) {
    let (dir, store, user, _) = world(text).await;
    store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "INSERT INTO settings (user_id, scope, key, value, rev, updated_at)
                 VALUES (?1, 'user', 'search.meaning', 'true', 1, 0)",
                [user],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    (dir, store, user)
}

/// #1140: with one empty message or failed reply the index never got to 100%.
#[tokio::test]
async fn only_texts_that_get_indexed_count() {
    let (_dir, store, user) = meaning_on("one two three").await;
    store
        .write(Durability::Full, move |tx| {
            for (i, (status, text)) in [
                ("complete", ""),
                ("complete", "   "),
                ("error", "half a rep"),
                ("queued", ""),
                ("streaming", "half a rep"),
                ("draft", "half a rep"),
                // These two are indexed: they have all they will ever have.
                ("interrupted", "half a rep"),
                ("complete", "\n"),
            ]
            .into_iter()
            .enumerate()
            {
                add_message(tx, i as i64 + 2, status, text);
            }
            assert_eq!(progress(tx, user), (0, 3));
            index_all(tx, user);
            assert_eq!(progress(tx, user), (3, 3));
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_text_that_is_removed_stops_counting_until_it_is_written_again() {
    let (_dir, store, user) = meaning_on("one two three").await;
    store
        .write(Durability::Full, move |tx| {
            index_all(tx, user);
            assert_eq!(progress(tx, user), (1, 1));
            tx.execute("UPDATE message_parts SET content = ''", [])?;
            assert_eq!(progress(tx, user), (0, 0));
            tx.execute("UPDATE message_parts SET content = 'four'", [])?;
            assert_eq!(progress(tx, user), (0, 1));
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reply_counts_from_when_it_is_complete() {
    let (_dir, store, user) = meaning_on("one two three").await;
    store
        .write(Durability::Full, move |tx| {
            index_all(tx, user);
            add_message(tx, 2, "streaming", "half a rep");
            let set = |status: &str| {
                tx.execute("UPDATE messages SET status = ?1 WHERE id = 2", [status])
                    .unwrap();
            };
            assert_eq!(progress(tx, user), (1, 1));
            set("error");
            assert_eq!(progress(tx, user), (1, 1));
            set("complete");
            assert_eq!(progress(tx, user), (1, 2));
            index_all(tx, user);
            assert_eq!(progress(tx, user), (2, 2));
            // Its next alternate reply fails: what was indexed is out of
            // both numbers, never of one.
            set("error");
            assert_eq!(progress(tx, user), (1, 1));
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_administrator_is_not_told_of_messages_in_the_trash() {
    let (_dir, store, user) = meaning_on("one two three").await;
    store
        .write(Durability::Full, move |tx| {
            add_message(tx, 2, "complete", "four five six");
            assert_eq!(progress(tx, user), (0, 2));
            tx.execute("UPDATE messages SET deleted_at = 1 WHERE id = 2", [])?;
            assert_eq!(progress(tx, user), (0, 1));
            tx.execute("UPDATE chats SET deleted_at = 1", [])?;
            assert_eq!(progress(tx, user), (0, 0));
            Ok(())
        })
        .await
        .unwrap();
}

/// The message of [`alternates`] with the alternate replies.
const REPLY: i64 = 2;

/// A job for [`REPLY`].
fn job(c: &Connection, user: i64, kind: GenKind) -> Enqueue {
    let connection_id = match connections::list(c, user).unwrap().first() {
        Some(there) => there.id,
        None => {
            let new = NewConnection {
                name: "Test",
                kind: "koboldcpp",
                base_url: "http://127.0.0.1:1",
                caps: &json!({}),
            };
            connections::create(c, user, &new).unwrap().id
        }
    };
    Enqueue {
        chat_id: Some(1),
        kind,
        target: Some(REPLY),
        connection_id,
        request: json!({}),
        priority: 0,
        revise: None,
        owner: gens::OWNER_CHAT.into(),
        label: String::new(),
        detail: Value::Null,
    }
}

fn queue(c: &Connection, user: i64, kind: GenKind) -> i64 {
    gens::enqueue(c, user, &job(c, user, kind)).unwrap().id
}

fn start(c: &Connection, user: i64, kind: GenKind) -> i64 {
    let id = queue(c, user, kind);
    assert!(gens::start(c, id, None, None).unwrap());
    id
}

/// Writes an alternate reply, or goes on with the one shown.
fn write(c: &Connection, user: i64, kind: GenKind, end: End, text: &str) {
    let id = start(c, user, kind);
    gens::finish(c, id, end, text, None).unwrap();
}

fn fail(c: &Connection, user: i64, text: &str) {
    write(c, user, GenKind::Swipe, End::Error, text);
}

fn rev(c: &Connection) -> i64 {
    c.query_row("SELECT rev FROM messages WHERE id = ?1", [REPLY], |r| {
        r.get(0)
    })
    .unwrap()
}

fn show(c: &Connection, user: i64, swipe: i64) {
    conv::select_swipe(c, user, REPLY, swipe, rev(c)).unwrap();
}

/// The texts that are still to be indexed, without the first message's,
/// after checking that the progress says the same.
fn to_index(c: &Connection, user: i64) -> Vec<String> {
    progress(c, user);
    let mut out: Vec<String> = search::unembedded(c, &[user], MODEL, 100)
        .unwrap()
        .into_iter()
        .map(|t| t.text)
        .filter(|t| t != "one two three")
        .collect();
    out.sort();
    out
}

/// Runs `f` in a chat with a complete reply, "good", that is not indexed yet.
async fn alternates(f: impl FnOnce(&Connection, i64) + Send + 'static) {
    let (_dir, store, user) = meaning_on("one two three").await;
    store
        .write(Durability::Full, move |tx| {
            add_message(tx, REPLY, "complete", "good");
            tx.execute("UPDATE messages SET parent_id = 1 WHERE id = 2", [])?;
            tx.execute("UPDATE chats SET head_message_id = 2", [])?;
            f(tx, user);
            Ok(())
        })
        .await
        .unwrap();
}

/// #1290: one failed alternate reply took the whole message out.
#[tokio::test]
async fn a_good_reply_is_indexed_although_an_alternate_reply_failed() {
    alternates(|c, user| {
        fail(c, user, "half");
        assert_eq!(to_index(c, user), ["good"]);
        show(c, user, 0);
        assert_eq!(to_index(c, user), ["good"]);
        assert_eq!(progress(c, user), (0, 2));
        index_all(c, user);
        assert_eq!(progress(c, user), (2, 2));
    })
    .await;
}

#[tokio::test]
async fn every_failed_alternate_reply_stays_out_also_after_a_good_one() {
    alternates(|c, user| {
        fail(c, user, "half a");
        fail(c, user, "half b");
        assert_eq!(to_index(c, user), ["good"]);
        write(c, user, GenKind::Swipe, End::Done, "better");
        assert_eq!(to_index(c, user), ["better", "good"]);
        // Stopped before it had text: back to the one shown before.
        show(c, user, 1);
        write(c, user, GenKind::Swipe, End::Cancelled, "");
        assert_eq!(to_index(c, user), ["better", "good"]);
    })
    .await;
}

#[tokio::test]
async fn a_failed_reply_is_indexed_once_it_is_written_to_its_end() {
    alternates(|c, user| {
        fail(c, user, "half");
        write(c, user, GenKind::Continue, End::Done, " and the rest");
        assert_eq!(to_index(c, user), ["good", "half and the rest"]);
    })
    .await;
}

#[tokio::test]
async fn a_restart_keeps_apart_which_alternate_reply_failed() {
    alternates(|c, user| {
        fail(c, user, "half");
        let job = start(c, user, GenKind::Swipe);
        gens::flush(c, job, "cut by the restart").unwrap();
        gens::recover(c).unwrap();
        // That one has all it will ever have, as before.
        assert_eq!(to_index(c, user), ["cut by the restart", "good"]);
    })
    .await;
}

#[tokio::test]
async fn a_failed_alternate_reply_is_known_after_others_are_removed_and_put_back() {
    alternates(|c, user| {
        fail(c, user, "half");
        write(c, user, GenKind::Swipe, End::Done, "better");
        fail(c, user, "half too");
        // The first goes: the others move down.
        let first = conv::delete_swipe(c, user, REPLY, 0, rev(c)).unwrap();
        assert_eq!(to_index(c, user), ["better"]);
        conv::restore_swipes(c, user, REPLY, &first.removed, rev(c)).unwrap();
        assert_eq!(to_index(c, user), ["better", "good"]);
        // A failed one goes and comes back.
        let failed = conv::delete_swipe(c, user, REPLY, 1, rev(c)).unwrap();
        assert_eq!(to_index(c, user), ["better", "good"]);
        conv::restore_swipes(c, user, REPLY, &failed.removed, rev(c)).unwrap();
        assert_eq!(to_index(c, user), ["better", "good"]);
        // All but one go, a good one and then a failed one.
        for (keep, left) in [(2, vec!["better"]), (1, vec![])] {
            let gone = conv::keep_swipe(c, user, REPLY, keep, rev(c)).unwrap();
            assert_eq!(to_index(c, user), left, "kept {keep}");
            conv::restore_swipes(c, user, REPLY, &gone.removed, rev(c)).unwrap();
            assert_eq!(to_index(c, user), ["better", "good"], "kept {keep}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_copy_of_a_chat_knows_which_alternate_reply_failed() {
    alternates(|c, user| {
        fail(c, user, "half");
        conv::duplicate(c, user, 1, None).unwrap();
        assert_eq!(to_index(c, user), ["good", "good"]);
    })
    .await;
}

/// How a job can end before it has any text.
#[derive(Debug, Clone, Copy)]
enum NoText {
    Failed,
    Stopped,
    StoppedInQueue,
    Restart,
}

const NO_TEXT: [NoText; 4] = [
    NoText::Failed,
    NoText::Stopped,
    NoText::StoppedInQueue,
    NoText::Restart,
];

/// Continues the reply shown, without getting any text.
fn continue_without_text(c: &Connection, user: i64, how: NoText) {
    if let NoText::StoppedInQueue = how {
        let id = queue(c, user, GenKind::Continue);
        assert!(gens::cancel_queued(c, id).unwrap());
        return;
    }
    let id = start(c, user, GenKind::Continue);
    match how {
        NoText::Failed => drop(gens::finish(c, id, End::Error, "", Some("gone")).unwrap()),
        NoText::Stopped => drop(gens::finish(c, id, End::Cancelled, "", None).unwrap()),
        _ => drop(gens::recover(c).unwrap()),
    }
}

fn edit(c: &Connection, user: i64, e: &conv::Edit) {
    conv::edit(c, user, REPLY, rev(c), e).unwrap();
}

fn new_text(text: &str) -> conv::Edit {
    conv::Edit {
        text: Some(text.into()),
        ..conv::Edit::default()
    }
}

/// #1343: a job that changed nothing took a complete reply out.
#[tokio::test]
async fn a_complete_reply_stays_in_when_continuing_it_gets_no_text() {
    for how in NO_TEXT {
        alternates(move |c, user| {
            continue_without_text(c, user, how);
            assert_eq!(to_index(c, user), ["good"], "{how:?}");
            // Also the second time, and beside one that failed.
            continue_without_text(c, user, how);
            assert_eq!(to_index(c, user), ["good"], "{how:?} twice");
            fail(c, user, "half");
            show(c, user, 0);
            continue_without_text(c, user, how);
            assert_eq!(to_index(c, user), ["good"], "{how:?} beside a failed one");
        })
        .await;
    }
}

#[tokio::test]
async fn a_failed_reply_stays_out_when_continuing_it_gets_no_text() {
    for how in NO_TEXT {
        alternates(move |c, user| {
            fail(c, user, "half");
            continue_without_text(c, user, how);
            assert_eq!(to_index(c, user), ["good"], "{how:?}");
        })
        .await;
    }
}

#[tokio::test]
async fn a_reply_that_fails_while_it_is_continued_is_left_out() {
    alternates(|c, user| {
        write(c, user, GenKind::Continue, End::Error, " and ha");
        assert_eq!(to_index(c, user), Vec::<String>::new());
    })
    .await;
}

#[tokio::test]
async fn a_failed_reply_is_indexed_once_the_user_edits_its_text() {
    alternates(|c, user| {
        fail(c, user, "half");
        edit(c, user, &new_text("half, finished by hand"));
        assert_eq!(to_index(c, user), ["good", "half, finished by hand"]);
        // The text from before the edit is half a reply again.
        let half = rt_store::message_versions::for_swipe(c, user, REPLY, None)
            .unwrap()
            .versions[0]
            .id;
        rt_store::message_versions::restore(c, user, REPLY, half, rev(c)).unwrap();
        assert_eq!(to_index(c, user), ["good"]);
    })
    .await;
}

/// A complete reply whose Continue failed is not half a reply when an edit
/// of it is undone.
#[tokio::test]
async fn a_complete_reply_put_back_after_an_edit_is_indexed() {
    alternates(|c, user| {
        continue_without_text(c, user, NoText::Failed);
        edit(c, user, &new_text("other"));
        edit(c, user, &new_text("good"));
        assert_eq!(to_index(c, user), ["good"]);
    })
    .await;
}

#[tokio::test]
async fn an_edit_that_leaves_the_text_of_a_failed_reply_leaves_it_out() {
    alternates(|c, user| {
        fail(c, user, "half");
        edit(c, user, &new_text("half"));
        assert_eq!(to_index(c, user), ["good"], "saved as it was");
        let thinking = conv::Edit {
            reasoning: Some("hm".into()),
            ..conv::Edit::default()
        };
        edit(c, user, &thinking);
        assert_eq!(to_index(c, user), ["good"], "its thinking");
        let other = conv::Edit {
            swipe: Some(0),
            ..new_text("better")
        };
        edit(c, user, &other);
        assert_eq!(to_index(c, user), ["better"], "another alternate reply");
    })
    .await;
}

/// A repair does not write the rest of a reply.
#[tokio::test]
async fn a_failed_reply_stays_out_when_its_grammar_is_fixed() {
    alternates(|c, user| {
        let half = "They is walking along the old road to the harbor while the rain";
        fail(c, user, half);
        let (text, repair) = gens::to_repair(c, user, 1, REPLY, rev(c)).unwrap();
        let job = Enqueue {
            owner: gens::OWNER_GRAMMAR.into(),
            detail: json!(repair),
            target: None,
            ..job(c, user, GenKind::Text)
        };
        let id = gens::enqueue(c, user, &job).unwrap().id;
        assert!(gens::start(c, id, None, None).unwrap());
        let fixed = text.replace("They is", "They are");
        let answer = format!("<reply>{fixed}</reply>");
        gens::finish(c, id, End::Done, &answer, None).unwrap();
        let shown = rt_store::message_versions::for_swipe(c, user, REPLY, None).unwrap();
        assert_eq!(shown.versions.len(), 1, "the repair was saved");
        assert_eq!(to_index(c, user), ["good"]);
    })
    .await;
}

/// From before the notes: nobody knows which one failed, so all were out.
#[tokio::test]
async fn an_edited_reply_is_indexed_although_it_is_not_known_which_one_failed() {
    alternates(|c, user| {
        fail(c, user, "half");
        c.execute("UPDATE messages SET failed_swipes = NULL", [])
            .unwrap();
        assert_eq!(to_index(c, user), Vec::<String>::new());
        edit(c, user, &new_text("half, finished by hand"));
        assert_eq!(to_index(c, user), ["half, finished by hand"]);
    })
    .await;
}

/// The model had nothing to add: it says that the reply was whole.
#[tokio::test]
async fn a_failed_reply_is_indexed_when_the_model_has_nothing_to_add() {
    alternates(|c, user| {
        fail(c, user, "half");
        write(c, user, GenKind::Continue, End::Done, "");
        assert_eq!(to_index(c, user), ["good", "half"]);
    })
    .await;
}

/// From before the notes: all were out, and a job that wrote nothing tells
/// nothing new.
#[tokio::test]
async fn nothing_comes_in_when_it_is_not_known_which_one_failed_and_continuing_gets_no_text() {
    for how in NO_TEXT {
        alternates(move |c, user| {
            fail(c, user, "half");
            c.execute("UPDATE messages SET failed_swipes = NULL", [])
                .unwrap();
            continue_without_text(c, user, how);
            assert_eq!(to_index(c, user), Vec::<String>::new(), "{how:?}");
        })
        .await;
    }
}

#[tokio::test]
async fn a_reply_the_model_had_nothing_to_add_to_stays_whole_when_an_edit_is_undone() {
    alternates(|c, user| {
        fail(c, user, "half");
        write(c, user, GenKind::Continue, End::Done, "");
        edit(c, user, &new_text("other"));
        edit(c, user, &new_text("half"));
        assert_eq!(to_index(c, user), ["good", "half"]);
    })
    .await;
}
