// SPDX-License-Identifier: AGPL-3.0-or-later

//! A panic while a job runs costs that job only (#610).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use futures_util::future::BoxFuture;
use rt_core::settings::Scope;
use rt_gen::Target;
use rt_gen::fake::FakeKobold;
use rt_store::Store;
use rt_store::connections::{ConnectionView, NewConnection};
use rt_store::conversation as conv;
use rt_store::generations::{Enqueue, GenView};
use rt_store::settings;
use rt_store::users::{self, Role, User};
use serde_json::{Map, json};

use super::*;
use crate::tools::{Offer, ToolOutcome, ToolUse, Tools};
use crate::{ExtensionText, Host, PromptAsk};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum When {
    Never,
    /// Before the job is marked running.
    Preparing,
    /// The job runs, and no text was written.
    Started,
    /// Some text is saved.
    Writing,
}

/// A server that panics once.
pub(super) struct Breaks {
    when: When,
    targets: AtomicUsize,
    /// How many times a prompt was built.
    pub(super) prepared: AtomicUsize,
    notified: AtomicUsize,
}

impl Breaks {
    pub(super) fn new(when: When) -> Arc<Breaks> {
        Arc::new(Breaks {
            when,
            targets: AtomicUsize::new(0),
            prepared: AtomicUsize::new(0),
            notified: AtomicUsize::new(0),
        })
    }
}

impl Host for Breaks {
    fn target<'a>(&'a self, _: &'a User, c: &'a ConnectionView) -> BoxFuture<'a, Result<Target>> {
        let first = self.targets.fetch_add(1, SeqCst) == 0;
        Box::pin(async move {
            assert!(!(first && self.when == When::Preparing), "it broke");
            let url = c.base_url.parse().unwrap();
            Ok(Target::new(reqwest::Client::new(), &url, None))
        })
    }
    /// Called when the job starts, then each time text is saved.
    fn notify(&self, _: i64) {
        let n = self.notified.fetch_add(1, SeqCst);
        assert!(!(n == 0 && self.when == When::Started), "it broke");
        assert!(!(n == 1 && self.when == When::Writing), "it broke");
    }
    fn before_prompt(&self, _: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>> {
        self.prepared.fetch_add(1, SeqCst);
        Box::pin(async { Vec::new() })
    }
    fn replied(&self) {}
}

pub(super) struct NoTools;

impl Tools for NoTools {
    fn offered(&self, _: i64, _: i64) -> BoxFuture<'_, Result<Vec<Offer>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn call(&self, _: ToolUse) -> BoxFuture<'_, ToolOutcome> {
        unreachable!()
    }
}

/// Queues a reply in each of two new chats that share a connection.
pub(super) fn two_replies(
    tx: &Transaction<'_>,
    url: &str,
) -> rt_store::Result<(i64, [GenView; 2])> {
    let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
    let new = NewConnection {
        name: "Test",
        kind: "koboldcpp",
        base_url: url,
        caps: &json!({}),
    };
    let connection = connections::create(tx, user, &new)?.id;
    let counts = json!("Turn {{incvar::turn}}.");
    settings::set_latest(tx, user, Scope::User, "system_prompt", &counts)?;
    let fields = Map::from_iter([("name".to_string(), json!("Mira"))]);
    let (character, _) = rt_store::library::create_blank(tx, user, fields)?;
    let reply = || {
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
        let (connection_id, request) =
            crate::request::snapshot(tx, user, Some(chat), Some(connection), None, &Map::new())?;
        let job = Enqueue {
            chat_id: Some(chat),
            kind: GenKind::New,
            target: None,
            connection_id,
            request,
            priority: 0,
            revise: None,
            owner: gens::OWNER_CHAT.into(),
            label: String::new(),
            detail: Value::Null,
        };
        gens::enqueue(tx, user, &job)
    };
    Ok((user, [reply()?, reply()?]))
}

#[tokio::test]
async fn a_panic_ends_its_job_and_the_next_one_runs() {
    for when in [When::Preparing, When::Started, When::Writing] {
        let long = ["word "; 500];
        let replies: &[&[&str]] = match when {
            When::Writing => &[&long, &["Fine."]],
            // A job that breaks before it asks the model uses no reply.
            _ => &[&["Fine."]],
        };
        let fake = FakeKobold::start_script(replies, Duration::from_millis(5)).await;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let url = fake.url();
        let (user, [broken, next]) = store
            .write(Durability::Full, move |tx| two_replies(tx, &url))
            .await
            .unwrap();
        let host = Breaks::new(when);
        let engine = Engine::new(store.clone(), Arc::default(), host, Arc::new(NoTools));
        let queue = spawn(engine.clone());

        let job = |id| store.read(move |c| gens::get(c, user, id));
        let second = async {
            while job(next.id).await.unwrap().is_active() || engine.queue.busy() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        // Less than `POLL`, so the end of the broken job woke the queue.
        let ran = tokio::time::timeout(Duration::from_secs(10), second).await;
        assert!(ran.is_ok(), "{when:?}: the next job never ran");
        let next = job(next.id).await.unwrap();
        assert_eq!(
            (&*next.status, &*next.output),
            ("done", "Fine."),
            "{when:?}"
        );

        let g = job(broken.id).await.unwrap();
        assert_eq!(g.status, "error", "{when:?}");
        assert!(g.error.unwrap().contains("internal error"), "{when:?}");
        assert_eq!(g.output.starts_with("word"), when == When::Writing);
        let reply = g.message_id.unwrap();
        let m = store
            .read(move |c| conv::message(c, user, reply))
            .await
            .unwrap();
        assert_eq!(m.status, "error", "{when:?}");
        assert_eq!(m.parts[0].content, g.output, "{when:?}");
        // No task holds it, so the store answers a late stop.
        assert!(!engine.queue.cancel(g.id));
        queue.abort();
    }
}
