// SPDX-License-Identifier: AGPL-3.0-or-later

//! A message made private between building a prompt and starting its job
//! (#1181, #1242).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use futures_util::future::BoxFuture;
use rt_core::group::GroupGreeting;
use rt_gen::Target;
use rt_gen::fake::FakeKobold;
use rt_store::Store;
use rt_store::chats::AuthorKind;
use rt_store::connections::{ConnectionView, NewConnection};
use rt_store::conversation as conv;
use rt_store::generations::{Enqueue, GenView};
use rt_store::groups;
use rt_store::users::{self, Role, User};
use serde_json::{Map, json};

use super::panic_tests::NoTools;
use super::*;
use crate::{ExtensionText, Host, PromptAsk};

/// Makes a message private the first time a prompt has been read.
struct Interrupts {
    store: Store,
    asked: AtomicUsize,
    user: i64,
    message: i64,
    to: i64,
}

impl Host for Interrupts {
    fn target<'a>(&'a self, _: &'a User, c: &'a ConnectionView) -> BoxFuture<'a, Result<Target>> {
        Box::pin(async move {
            let url = c.base_url.parse().unwrap();
            Ok(Target::new(reqwest::Client::new(), &url, None))
        })
    }
    fn notify(&self, _: i64) {}
    /// Asked once the messages for the prompt have been read.
    fn before_prompt(&self, _: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>> {
        Box::pin(async move {
            if self.asked.fetch_add(1, SeqCst) == 0 {
                let (user, message, to) = (self.user, self.message, self.to);
                let hide = move |tx: &Transaction<'_>| {
                    let rev = conv::message(tx, user, message)?.rev;
                    let private = conv::Edit {
                        heard_by: Some(vec![to]),
                        ..conv::Edit::default()
                    };
                    conv::edit(tx, user, message, rev, &private).map(drop)
                };
                self.store.write(Durability::Full, hide).await.unwrap();
            }
            Vec::new()
        })
    }
    fn replied(&self) {}
}

/// The user, a message for everybody that says a secret, who will be the only
/// one to hear it, and a job for the message after it. That one is the user's,
/// or Bo's when `bo` wrote it; a new reply is always by Bo.
fn job_after_a_secret(
    tx: &Transaction<'_>,
    url: &str,
    kind: GenKind,
    bo: bool,
) -> rt_store::Result<(i64, i64, i64, GenView)> {
    let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
    let new = NewConnection {
        name: "Test",
        kind: "koboldcpp",
        base_url: url,
        caps: &json!({}),
    };
    let connection = connections::create(tx, user, &new)?.id;
    let member = |name: &str| {
        let fields = Map::from_iter([("name".to_string(), json!(name))]);
        rt_store::library::create_blank(tx, user, fields).map(|(id, _)| id)
    };
    let members = [member("Mira")?, member("Bo")?];
    let chat = groups::create_group_chat(tx, user, &members, None, &GroupGreeting::default())?;
    let chat = chat.chat_id;
    let say = |text, by: Option<i64>| {
        let turn = conv::NewTurn {
            author: by.map_or(AuthorKind::User, |_| AuthorKind::Character),
            author_id: by,
            author_name: by.map_or("Ann", |_| "Bo"),
            text,
            images: &[],
            parent_id: None,
            heard_by: &[],
            extra: None,
        };
        conv::append(tx, user, chat, &turn)
    };
    say("The locket opens the crypt.", None)?;
    let secret = conv::chat(tx, user, chat, 1, None)?.head_message_id;
    say("And then", bo.then_some(members[1]))?;
    let (connection_id, request) =
        crate::request::snapshot(tx, user, Some(chat), Some(connection), None, &Map::new())?;
    let job = Enqueue {
        chat_id: Some(chat),
        kind,
        target: (kind == GenKind::New).then_some(members[1]),
        connection_id,
        request,
        priority: 0,
        revise: None,
        owner: gens::OWNER_CHAT.into(),
        label: String::new(),
        detail: Value::Null,
    };
    let job = gens::enqueue(tx, user, &job)?;
    Ok((user, secret.unwrap(), members[0], job))
}

/// Given a job whose prompt is built, when a message in it is made private to
/// Mira before the job starts, then the prompt is built again without it.
async fn is_not_sent(kind: GenKind, bo: bool) {
    let fake = FakeKobold::start_script(&[&[" it rained."]], Duration::ZERO).await;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let url = fake.url();
    let (user, message, to, job) = store
        .write(Durability::Full, move |tx| {
            job_after_a_secret(tx, &url, kind, bo)
        })
        .await
        .unwrap();
    let host = Arc::new(Interrupts {
        store: store.clone(),
        asked: AtomicUsize::new(0),
        user,
        message,
        to,
    });
    let engine = Engine::new(store.clone(), Arc::default(), host, Arc::new(NoTools));
    let queue = spawn(engine.clone());
    let done = async {
        loop {
            let now = store.read(move |c| gens::get(c, user, job.id));
            let now = now.await.unwrap();
            if !now.is_active() {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(10), done).await;
    queue.abort();
    let done = done.expect("the job ended");
    assert_eq!(done.status, "done", "{:?}", done.error);
    let sent = fake.requests();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let prompt = sent[0]["prompt"].as_str().unwrap();
    assert!(!prompt.contains("crypt"), "{prompt}");
    assert!(prompt.contains("whispers something to Mira"), "{prompt}");
    // What was written tells nothing, so everybody hears the message.
    let id = done.message_id.unwrap();
    let m = store.read(move |c| conv::message(c, user, id));
    assert!(m.await.unwrap().heard_by.is_empty());
}

#[tokio::test]
async fn a_message_made_private_before_a_continue_starts_is_not_sent() {
    is_not_sent(GenKind::Continue, false).await;
}

#[tokio::test]
async fn a_message_made_private_before_a_reply_starts_is_not_sent() {
    is_not_sent(GenKind::New, false).await;
}

#[tokio::test]
async fn a_message_made_private_before_a_reply_is_regenerated_is_not_sent() {
    is_not_sent(GenKind::Swipe, true).await;
}

#[tokio::test]
async fn a_message_made_private_before_a_characters_reply_is_continued_is_not_sent() {
    is_not_sent(GenKind::Continue, true).await;
}
