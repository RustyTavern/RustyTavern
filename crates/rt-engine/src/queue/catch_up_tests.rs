// SPDX-License-Identifier: AGPL-3.0-or-later

//! A stop that arrives while a part of a catch-up summary ends (#916). The
//! part hands over to the next one in the write that ends it, so the stop
//! has to reach that one.

use rt_store::connections::NewConnection;
use rt_store::conversation as conv;
use rt_store::generations::{Draft, End, Enqueue, GenView};
use rt_store::users::{self, Role};
use rt_store::{Store, trash};
use serde_json::{Map, json};

use super::tests::NoServer;
use super::*;

/// An engine that holds part 1 of a catch-up, which runs.
struct CatchUp {
    _dir: tempfile::TempDir,
    engine: Engine,
    user: i64,
    chat: i64,
    connection: i64,
    first: i64,
}

fn hold(engine: &Engine, connection_id: i64, id: i64) -> watch::Receiver<Stop> {
    let (stop, heard) = watch::channel(Stop::No);
    let job = Running {
        line: Line::Connection(connection_id),
        load: None,
        ready: true,
        needed_place: false,
        priority: 0,
        yields: true,
        stop,
        progress: None,
    };
    engine.queue.began(id, job);
    heard
}

/// Marks a part running, with messages left for another one.
fn start(tx: &Transaction<'_>, user: i64, chat: i64, id: i64) -> rt_store::Result<()> {
    let head = rt_store::memory::pending(tx, user, chat, None)?.to;
    assert!(gens::start(tx, id, None, None)?);
    let read = rt_store::memory::branch_now(tx, chat, head)?.read(head, None, None);
    gens::set_summary_range(tx, id, head, 1, 0, &read)
}

impl CatchUp {
    async fn new() -> CatchUp {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (user, chat, connection, first) = store
            .write(Durability::Full, |tx| {
                let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
                let new = NewConnection {
                    name: "Test",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:1",
                    caps: &json!({}),
                };
                let connection = connections::create(tx, user, &new)?.id;
                let fields = Map::from_iter([("name".to_string(), json!("Mira"))]);
                let (character, _) = rt_store::library::create_blank(tx, user, fields)?;
                let chat = conv::create_chat(tx, user, character, None)?.chat_id;
                let turn = conv::NewTurn {
                    author: rt_store::chats::AuthorKind::User,
                    author_id: None,
                    author_name: "Ann",
                    text: "Hello",
                    images: &[],
                    parent_id: None,
                    heard_by: &[],
                    extra: None,
                };
                conv::append(tx, user, chat, &turn)?;
                let job = Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::Summary,
                    target: None,
                    connection_id: connection,
                    request: json!({"summary_catch_up": true, "summary_catch_up_total": 3,
                        "summary_chunk": 1, "summary_done": 0}),
                    priority: 0,
                    revise: None,
                    owner: "core:summary".into(),
                    label: String::new(),
                    detail: Value::Null,
                };
                let first = gens::enqueue(tx, user, &job)?.id;
                start(tx, user, chat, first)?;
                Ok((user, chat, connection, first))
            })
            .await
            .unwrap();
        let server = std::sync::Arc::new(NoServer);
        let engine = Engine::new(store, Default::default(), server.clone(), server);
        hold(&engine, connection, first);
        CatchUp {
            _dir: dir,
            engine,
            user,
            chat,
            connection,
            first,
        }
    }

    /// Part 1 is saved, which queues part 2. Returns that one.
    async fn hand_over(&self) -> i64 {
        let (user, chat, first) = (self.user, self.chat, self.first);
        self.write(move |tx| {
            gens::finish(tx, first, End::Done, "Part one.", None)?;
            let next = gens::summary_job(tx, user, chat)?.expect("a part 2");
            assert_eq!((next.id > first, &*next.status), (true, "queued"));
            Ok(next.id)
        })
        .await
    }

    async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> rt_store::Result<T> + Send + 'static,
    ) -> T {
        self.engine.store.write(Durability::Full, f).await.unwrap()
    }

    async fn job(&self, id: i64) -> GenView {
        let user = self.user;
        let job = self.engine.store.read(move |c| gens::get(c, user, id));
        job.await.unwrap()
    }

    /// Part 1 opened for review and nothing is left to run.
    async fn assert_stopped(&self, second: i64) {
        assert_eq!(self.job(second).await.status, "cancelled");
        let first = self.job(self.first).await;
        assert_eq!(
            (&*first.status, &*first.output, first.draft),
            ("done", "Part one.", Some(Draft::Open))
        );
        let queued = self.engine.store.read(gens::queued).await.unwrap();
        assert!(queued.is_empty(), "{queued:?}");
    }
}

#[tokio::test]
async fn a_stop_while_a_part_is_saved_ends_the_catch_up() {
    for before_the_write in [true, false] {
        let c = CatchUp::new().await;
        if before_the_write {
            assert!(c.engine.queue.cancel(c.first));
        }
        let second = c.hand_over().await;
        if !before_the_write {
            assert!(c.engine.queue.cancel(c.first));
        }
        let_go(&c.engine, c.user, c.first).await;
        c.assert_stopped(second).await;
        assert!(!c.engine.queue.busy());
    }
}

#[tokio::test]
async fn a_catch_up_nobody_stopped_goes_on() {
    let c = CatchUp::new().await;
    let second = c.hand_over().await;
    let_go(&c.engine, c.user, c.first).await;
    assert_eq!(c.job(second).await.status, "queued");
    assert_eq!(c.job(c.first).await.draft, None);
}

/// A connection that takes several jobs can start part 2 before the queue
/// lets go of part 1.
#[tokio::test]
async fn the_stop_reaches_a_next_part_that_already_runs() {
    let c = CatchUp::new().await;
    assert!(c.engine.queue.cancel(c.first));
    let second = c.hand_over().await;
    let heard = hold(&c.engine, c.connection, second);
    let (user, chat) = (c.user, c.chat);
    c.write(move |tx| start(tx, user, chat, second)).await;

    let_go(&c.engine, c.user, c.first).await;
    assert_eq!(*heard.borrow(), Stop::Cancel);
    // Its own task ends it.
    assert_eq!(c.job(second).await.status, "running");
}

/// The route looked for a next part before there was one, and asked the
/// engine after it had let go of part 1.
#[tokio::test]
async fn a_stop_that_finds_the_part_gone_ends_the_next_one() {
    let c = CatchUp::new().await;
    let second = c.hand_over().await;
    let_go(&c.engine, c.user, c.first).await;
    assert!(!c.engine.queue.cancel(c.first));
    let (queue, user, first) = (c.engine.queue.clone(), c.user, c.first);
    let went_to = c.write(move |tx| queue.cancel_stored(tx, user, first));
    assert_eq!(went_to.await, second);
    c.assert_stopped(second).await;
}

/// Trashing a chat does not end its jobs, so a stop still has to reach them.
#[tokio::test]
async fn a_stop_reaches_the_next_part_in_a_trashed_chat() {
    let c = CatchUp::new().await;
    assert!(c.engine.queue.cancel(c.first));
    let second = c.hand_over().await;
    let (user, chat) = (c.user, c.chat);
    c.write(move |tx| {
        let base_rev = conv::chat_rev(tx, user, chat)?;
        trash::delete(tx, user, trash::Kind::Chat, chat, base_rev)
    })
    .await;
    let_go(&c.engine, c.user, c.first).await;
    c.assert_stopped(second).await;

    // Stopping a part that ended there is no error either.
    let queue = c.engine.queue.clone();
    let went_to = c.write(move |tx| queue.cancel_stored(tx, user, second));
    assert_eq!(went_to.await, second);
}
