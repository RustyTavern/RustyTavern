// SPDX-License-Identifier: AGPL-3.0-or-later

//! The chat summary (SUM-01): revisions, clear and restore, the out of
//! date mark, copies and which messages a prompt leaves out.

use rt_store::chats::AuthorKind;
use rt_store::conversation::{self as conv, Edit, NewTurn};
use rt_store::library::{self, NewVersion};
use rt_store::memory::{self, NewSummary, Source};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError};

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    user: i64,
    other: i64,
    character: i64,
}

const CARD: &str = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Seraphina","first_mes":"Welcome, traveler.","alternate_greetings":["You again?",""],"description":"A guardian."}}"#;

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (user, other, character) = store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let other = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            let (character, _) = library::create_character(
                tx,
                user,
                false,
                &NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: CARD.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok((user, other, character))
        })
        .await
        .unwrap();
    World {
        _dir: dir,
        store,
        user,
        other,
        character,
    }
}

impl World {
    async fn w<R: Send + 'static>(
        &self,
        f: impl FnOnce(&rt_store::rusqlite::Transaction<'_>) -> rt_store::Result<R> + Send + 'static,
    ) -> rt_store::Result<R> {
        self.store.write(Durability::Full, f).await
    }

    async fn new_chat(&self) -> i64 {
        let (u, c) = (self.user, self.character);
        self.w(move |tx| conv::create_chat(tx, u, c, None))
            .await
            .unwrap()
            .chat_id
    }

    async fn say(&self, chat: i64, text: &'static str) -> conv::MessageView {
        let u = self.user;
        self.w(move |tx| {
            conv::append(
                tx,
                u,
                chat,
                &NewTurn {
                    images: &[],
                    author: AuthorKind::User,
                    author_id: None,
                    author_name: "Alice",
                    text,
                    parent_id: None,
                    heard_by: &[],
                    extra: None,
                },
            )
        })
        .await
        .unwrap()
        .message
    }

    async fn save(
        &self,
        chat: i64,
        base: i64,
        text: &'static str,
        last: i64,
    ) -> rt_store::Result<memory::Summary> {
        let u = self.user;
        self.w(move |tx| {
            memory::save_summary(
                tx,
                u,
                chat,
                base,
                &NewSummary {
                    content: text,
                    last_message_id: last,
                    source: Source::Manual,
                    connection_id: None,
                    prompt: None,
                },
            )
        })
        .await
    }

    async fn summary(&self, chat: i64) -> Option<memory::Summary> {
        let u = self.user;
        self.store
            .read(move |c| memory::summary(c, u, chat))
            .await
            .unwrap()
    }

    /// A chat with the greeting and `n` more messages; their ids in order.
    async fn chat_with(&self, n: usize) -> (i64, Vec<i64>) {
        let chat = self.new_chat().await;
        let u = self.user;
        let mut ids = vec![
            self.store
                .read(move |c| conv::chat(c, u, chat, 10, None))
                .await
                .unwrap()
                .messages[0]
                .id,
        ];
        for _ in 0..n {
            ids.push(self.say(chat, "hi").await.id);
        }
        (chat, ids)
    }
}

#[tokio::test]
async fn saves_keep_every_version_and_an_old_one_restores_as_new() {
    let w = world().await;
    let (chat, ids) = w.chat_with(3).await;
    assert!(w.summary(chat).await.is_none());
    let s1 = w.save(chat, 0, "First.", ids[1]).await.unwrap();
    assert_eq!((s1.rev, s1.source, s1.cleared), (1, Source::Manual, false));
    assert_eq!(
        s1.content_hash,
        blake3::hash(b"First.").to_hex().to_string()
    );
    let s2 = w.save(chat, 1, "Second.", ids[2]).await.unwrap();
    assert_eq!(s2.rev, 2);

    let u = w.user;
    let restored = w
        .w(move |tx| memory::restore_summary(tx, u, chat, 1, 2))
        .await
        .unwrap();
    assert_eq!(
        (
            restored.rev,
            restored.content.as_str(),
            restored.last_message_id
        ),
        (3, "First.", ids[1])
    );
    let versions = w
        .store
        .read(move |c| memory::summary_versions(c, u, chat))
        .await
        .unwrap();
    let revs: Vec<(i64, &str)> = versions
        .iter()
        .map(|v| (v.rev, v.content.as_str()))
        .collect();
    assert_eq!(revs, [(3, "First."), (2, "Second."), (1, "First.")]);
}

#[tokio::test]
async fn a_stale_revision_is_a_conflict_with_the_current_summary() {
    let w = world().await;
    let (chat, ids) = w.chat_with(1).await;
    w.save(chat, 0, "One.", ids[1]).await.unwrap();
    // A second tab that never saw revision 1.
    match w.save(chat, 0, "Other tab.", ids[1]).await {
        Err(StoreError::Conflict {
            current_rev,
            current,
            ..
        }) => {
            assert_eq!(current_rev, 1);
            assert_eq!(current.unwrap()["content"], "One.");
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(w.summary(chat).await.unwrap().content, "One.");
}

#[tokio::test]
async fn bad_saves_are_refused() {
    let w = world().await;
    let (chat, ids) = w.chat_with(1).await;
    let (other_chat, other_ids) = w.chat_with(1).await;
    assert!(matches!(
        w.save(chat, 0, "  ", ids[1]).await,
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        w.save(chat, 0, "x", other_ids[1]).await,
        Err(StoreError::Invalid(_))
    ));
    let o = w.other;
    let r = w.w(move |tx| memory::summary(tx, o, other_chat)).await;
    assert!(
        matches!(r, Err(StoreError::NotFound(_))),
        "other users see nothing"
    );
}

#[tokio::test]
async fn clear_keeps_the_summary_and_restore_brings_it_back() {
    let w = world().await;
    let (chat, ids) = w.chat_with(2).await;
    w.save(chat, 0, "Kept.", ids[2]).await.unwrap();
    let u = w.user;
    let cleared = w
        .w(move |tx| memory::clear_summary(tx, u, chat, 1))
        .await
        .unwrap();
    assert!(cleared.cleared);
    assert_eq!((cleared.rev, cleared.content.as_str()), (2, "Kept."));
    let head = ids[2];
    let applies = w
        .store
        .read(move |c| memory::for_prompt(c, chat, Some(head)))
        .await
        .unwrap();
    assert!(applies.is_none(), "a cleared summary leaves the prompt");

    let back = w
        .w(move |tx| memory::restore_summary(tx, u, chat, 1, 2))
        .await
        .unwrap();
    assert!(!back.cleared);
    assert_eq!(back.rev, 3);
}

#[tokio::test]
async fn editing_or_deleting_a_covered_message_marks_the_summary_out_of_date() {
    let w = world().await;
    let (chat, ids) = w.chat_with(3).await;
    w.save(chat, 0, "Sum.", ids[2]).await.unwrap();
    let u = w.user;

    // After the covered range: nothing changes.
    let after = ids[3];
    w.w(move |tx| {
        conv::edit(
            tx,
            u,
            after,
            1,
            &Edit {
                text: Some("new".into()),
                ..Edit::default()
            },
        )
    })
    .await
    .unwrap();
    assert!(!w.summary(chat).await.unwrap().stale);

    // Hiding a covered message changes no text.
    let inside = ids[1];
    w.w(move |tx| {
        conv::edit(
            tx,
            u,
            inside,
            1,
            &Edit {
                hidden: Some(true),
                ..Edit::default()
            },
        )
    })
    .await
    .unwrap();
    assert!(!w.summary(chat).await.unwrap().stale);

    w.w(move |tx| {
        conv::edit(
            tx,
            u,
            inside,
            2,
            &Edit {
                text: Some("changed".into()),
                ..Edit::default()
            },
        )
    })
    .await
    .unwrap();
    let s = w.summary(chat).await.unwrap();
    assert!(s.stale);
    assert_eq!(
        (s.rev, s.content.as_str()),
        (1, "Sum."),
        "the text never changes on its own"
    );

    // Saving again clears the mark; deleting a covered message sets it.
    w.save(chat, 1, "Sum 2.", ids[2]).await.unwrap();
    assert!(!w.summary(chat).await.unwrap().stale);
    let covered = ids[2];
    w.w(move |tx| conv::delete_messages(tx, u, chat, &[(covered, 1)]))
        .await
        .unwrap();
    assert!(w.summary(chat).await.unwrap().stale);
}

#[tokio::test]
async fn copies_take_the_summary_only_from_after_the_covered_range() {
    let w = world().await;
    let (chat, ids) = w.chat_with(4).await;
    w.save(chat, 0, "Sum.", ids[2]).await.unwrap();
    let u = w.user;
    let copy = |upto: Option<i64>| w.w(move |tx| conv::duplicate(tx, u, chat, upto));

    let after = copy(Some(ids[3])).await.unwrap().chat_id;
    let s = w.summary(after).await.expect("copied");
    assert_eq!((s.rev, s.content.as_str()), (1, "Sum."));
    // It points at the copy of the covered message.
    let msgs = w
        .store
        .read(move |c| conv::chat(c, u, after, 10, None))
        .await
        .unwrap()
        .messages;
    assert_eq!(s.last_message_id, msgs[2].id);

    let inside = copy(Some(ids[1])).await.unwrap().chat_id;
    assert!(w.summary(inside).await.is_none());

    let whole = copy(None).await.unwrap().chat_id;
    assert!(w.summary(whole).await.is_some());
}

#[tokio::test]
async fn the_prompt_uses_the_summary_only_on_a_branch_through_it() {
    let w = world().await;
    let (chat, ids) = w.chat_with(3).await;
    w.save(chat, 0, "Sum.", ids[2]).await.unwrap();
    let head = ids[3];
    let (s, covered) = w
        .store
        .read(move |c| memory::for_prompt(c, chat, Some(head)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(s.content, "Sum.");
    assert!(covered.contains(&ids[0]) && covered.contains(&ids[2]));
    assert!(!covered.contains(&ids[3]));

    // A branch that leaves before the covered message does not get it.
    let u = w.user;
    let parent = ids[1];
    let branch = w
        .w(move |tx| {
            conv::append(
                tx,
                u,
                chat,
                &NewTurn {
                    images: &[],
                    author: AuthorKind::User,
                    author_id: None,
                    author_name: "Alice",
                    text: "elsewhere",
                    parent_id: Some(parent),
                    heard_by: &[],
                    extra: None,
                },
            )
        })
        .await
        .unwrap()
        .message
        .id;
    let none = w
        .store
        .read(move |c| memory::for_prompt(c, chat, Some(branch)))
        .await
        .unwrap();
    assert!(none.is_none());
}

#[tokio::test]
async fn purging_a_chat_removes_its_summary() {
    use rt_store::trash::{self, Kind};
    let w = world().await;
    let (chat, ids) = w.chat_with(1).await;
    w.save(chat, 0, "Sum.", ids[1]).await.unwrap();
    w.save(chat, 1, "Sum 2.", ids[1]).await.unwrap();
    let u = w.user;
    let purged = w
        .w(move |tx| {
            let rev = conv::chat_rev(tx, u, chat)?;
            trash::delete(tx, u, Kind::Chat, chat, rev)?;
            trash::purge(tx, u, Kind::Chat, chat)
        })
        .await
        .unwrap();
    assert!(purged);
    let left: i64 = w
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT (SELECT count(*) FROM memory_entries) + (SELECT count(*) FROM memory_entry_versions)",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// The summary jobs migration rebuilds `generations` while foreign keys are
/// on and `generation_requests` points at it. Running its SQL again on a
/// database with jobs and stored requests must keep both.
#[tokio::test]
async fn the_summary_jobs_migration_keeps_jobs_and_their_requests() {
    use rt_store::generations::{self as gens, Enqueue, GenKind};
    let w = world().await;
    let (u, ch) = (w.user, w.character);
    let id = w
        .store
        .write(Durability::Full, move |tx| {
            let conn = rt_store::connections::create(
                tx,
                u,
                &rt_store::connections::NewConnection {
                    name: "k",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:9/",
                    caps: &serde_json::json!({}),
                },
            )?;
            let chat = conv::create_chat(tx, u, ch, None)?.chat_id;
            let g = gens::enqueue(
                tx,
                u,
                &Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::New,
                    target: None,
                    connection_id: conn.id,
                    request: serde_json::json!({}),
                    priority: 0,
                    revise: None,
                    owner: "core:chat".into(),
                    label: String::new(),
                    detail: serde_json::Value::Null,
                },
            )?;
            gens::start(tx, g.id, Some(5), None)?;
            gens::save_request(tx, g.id, b"{\"sent\":1}")?;
            gens::finish(tx, g.id, gens::End::Done, "hi", None)?;
            Ok(g.id)
        })
        .await
        .unwrap();
    let all = rt_store::migrate::MIGRATIONS;
    let at = all
        .iter()
        .position(|m| m.name == "summary_jobs")
        .expect("the summary_jobs migration");
    // The rebuild drops columns later migrations added, so those run again
    // after it, as they did on the real database.
    let later: Vec<&str> = all[at + 1..]
        .iter()
        .filter(|m| m.sql.contains("ALTER TABLE generations"))
        .map(|m| m.sql)
        .collect();
    let sql = all[at].sql;
    w.store
        .write(Durability::Full, move |tx| {
            let fk: bool = tx.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            assert!(fk, "migrations run with foreign keys on");
            tx.execute_batch(sql)?;
            for s in &later {
                tx.execute_batch(s)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (g, sent) = w
        .store
        .read(move |c| Ok((gens::get(c, u, id)?, gens::request(c, u, id)?)))
        .await
        .unwrap();
    assert_eq!((g.status.as_str(), g.output.as_str()), ("done", "hi"));
    assert_eq!(sent.unwrap().sent, b"{\"sent\":1}");
}
