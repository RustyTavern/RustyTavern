// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply whose prompt has a memory of a message that is made private: in
//! another chat, or later in the same one (#1250).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use futures_util::future::BoxFuture;
use rt_core::group::GroupGreeting;
use rt_core::settings::Scope;
use rt_gen::Target;
use rt_gen::fake::FakeKobold;
use rt_store::Store;
use rt_store::chats::AuthorKind;
use rt_store::connections::{ConnectionView, NewConnection};
use rt_store::conversation as conv;
use rt_store::generations::{Enqueue, GenView};
use rt_store::groups;
use rt_store::memory::entries::{self, MemoryKind, Mode, NewMemory};
use rt_store::memory::{Range, Source, Told, books};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role, User};
use serde_json::{Map, json};

use super::panic_tests::NoTools;
use super::*;
use crate::{ExtensionText, Host, PromptAsk};

/// What the memory says.
const NOTE: &str = "The locket opens the crypt.";

/// Lets only `to` hear a message.
#[derive(Clone)]
struct Hide {
    user: i64,
    message: i64,
    to: Vec<i64>,
}

impl Hide {
    async fn now(self, store: &Store) {
        let hide = move |tx: &Transaction<'_>| {
            let rev = conv::message(tx, self.user, self.message)?.rev;
            let private = conv::Edit {
                heard_by: Some(self.to),
                ..conv::Edit::default()
            };
            conv::edit(tx, self.user, self.message, rev, &private).map(drop)
        };
        store.write(Durability::Full, hide).await.unwrap();
    }
}

/// Counts the prompts that are built, and makes a message private once the
/// first has been read.
struct Watches {
    store: Store,
    built: AtomicUsize,
    first: Option<Hide>,
}

impl Host for Watches {
    fn target<'a>(&'a self, _: &'a User, c: &'a ConnectionView) -> BoxFuture<'a, Result<Target>> {
        Box::pin(async move {
            let url = c.base_url.parse().unwrap();
            Ok(Target::new(reqwest::Client::new(), &url, None))
        })
    }
    fn notify(&self, _: i64) {}
    fn before_prompt(&self, _: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>> {
        Box::pin(async move {
            if self.built.fetch_add(1, SeqCst) == 0
                && let Some(hide) = self.first.clone()
            {
                hide.now(&self.store).await;
            }
            Vec::new()
        })
    }
    fn replied(&self) {}
}

/// Where Bo replies with the memory in mind.
#[derive(Clone, Copy, PartialEq)]
enum Where {
    /// In another group, with the same members.
    Group,
    /// In another group, of Bo and Cleo.
    WithoutMira,
    Solo,
    /// In the same chat, as another take of a reply from before the message.
    Before,
}

struct World {
    dir: tempfile::TempDir,
    store: Store,
    fake: FakeKobold,
    user: i64,
    mira: i64,
    bo: i64,
    cleo: i64,
    /// The message the memory tells of.
    secret: i64,
    note: entries::Memory,
    job: GenView,
}

fn say(
    tx: &Transaction<'_>,
    user: i64,
    chat: i64,
    text: &str,
    by: Option<i64>,
) -> rt_store::Result<i64> {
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
    Ok(conv::append(tx, user, chat, &turn)?.message.id)
}

impl World {
    /// Bo has a memory of a message everybody heard, and a reply of his waits.
    async fn new(place: Where, mode: Mode) -> World {
        let words = [" It", " rained", " all", " day", " long."];
        let fake = FakeKobold::start(&words, Duration::from_millis(100)).await;
        let url = fake.url();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (user, who, secret, note, job) = store
            .write(Durability::Full, move |tx| {
                let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
                let new = NewConnection {
                    name: "Test",
                    kind: "koboldcpp",
                    base_url: &url,
                    caps: &json!({}),
                };
                let connection = connections::create(tx, user, &new)?.id;
                let mut who = Vec::new();
                for name in ["Mira", "Bo", "Cleo"] {
                    let fields = Map::from_iter([("name".to_string(), json!(name))]);
                    who.push(rt_store::library::create_blank(tx, user, fields)?.0);
                }
                let bo = who[1];
                let group = |who: &[i64]| {
                    let none = GroupGreeting::default();
                    groups::create_group_chat(tx, user, who, None, &none).map(|c| c.chat_id)
                };
                let first = group(&who)?;
                let old = say(tx, user, first, "Good morning.", Some(bo))?;
                let secret = say(tx, user, first, "A secret.", None)?;
                let chat = match place {
                    Where::Group => group(&who)?,
                    Where::WithoutMira => group(&who[1..])?,
                    Where::Solo => conv::create_chat(tx, user, bo, None)?.chat_id,
                    Where::Before => first,
                };
                let target = if place == Where::Before {
                    old
                } else {
                    say(tx, user, chat, "Hello there.", None)?;
                    bo
                };
                let book = books::create(tx, user, "Notes", Scope::Character(bo), 0)?.id;
                let note = NewMemory {
                    kind: MemoryKind::Memory,
                    title: "Crypt".into(),
                    content: NOTE.into(),
                    keywords: vec!["tomb".into()],
                    mode,
                    enabled: true,
                    order: None,
                    tier: 1,
                    place: entries::Place::default(),
                    depth: 0,
                    role: entries::Voice::default(),
                    ranges: Vec::new(),
                    made_from: Vec::new(),
                    tells_of: vec![Told {
                        chat_id: first,
                        range: Range {
                            first: secret,
                            last: secret,
                        },
                        source: false,
                    }],
                    character_id: None,
                    ended: Vec::new(),
                    source: Source::Manual,
                    connection_id: None,
                    prompt: None,
                };
                let note = entries::create(tx, user, book, &note)?;
                let some = Some(connection);
                let (connection_id, request) =
                    crate::request::snapshot(tx, user, Some(chat), some, None, &Map::new())?;
                let job = Enqueue {
                    chat_id: Some(chat),
                    kind: if place == Where::Before {
                        GenKind::Swipe
                    } else {
                        GenKind::New
                    },
                    target: Some(target),
                    connection_id,
                    request,
                    priority: 0,
                    revise: None,
                    owner: gens::OWNER_CHAT.into(),
                    label: String::new(),
                    detail: Value::Null,
                };
                let job = gens::enqueue(tx, user, &job)?;
                Ok((user, who, secret, note, job))
            })
            .await
            .unwrap();
        World {
            dir,
            store,
            fake,
            user,
            mira: who[0],
            bo: who[1],
            cleo: who[2],
            secret,
            note,
            job,
        }
    }

    fn hide(&self, to: &[i64]) -> Hide {
        Hide {
            user: self.user,
            message: self.secret,
            to: to.to_vec(),
        }
    }

    /// Runs the job. `first` happens once its first prompt has been read and
    /// `then` once the model has it. Gives the prompt that was sent, how many
    /// were built and who hears the reply.
    async fn run(
        self,
        first: Option<Hide>,
        then: impl AsyncFnOnce(&World),
    ) -> (String, usize, Vec<i64>) {
        let host = Arc::new(Watches {
            store: self.store.clone(),
            built: AtomicUsize::new(0),
            first,
        });
        let engine = Engine::new(
            self.store.clone(),
            Arc::default(),
            host.clone(),
            Arc::new(NoTools),
        );
        let queue = spawn(engine.clone());
        let pause = || tokio::time::sleep(Duration::from_millis(5));
        let done = async {
            while self.fake.requests().is_empty() {
                pause().await;
            }
            let now = self.job().await;
            assert!(now.is_active(), "still being written");
            then(&self).await;
            loop {
                let now = self.job().await;
                if !now.is_active() {
                    return now;
                }
                pause().await;
            }
        };
        let done = tokio::time::timeout(Duration::from_secs(20), done).await;
        queue.abort();
        let done = done.expect("the job ended");
        assert_eq!(done.status, "done", "{:?}", done.error);
        let sent = self.fake.requests();
        assert_eq!(sent.len(), 1, "{sent:?}");
        let (user, id) = (self.user, done.message_id.unwrap());
        let m = self.store.read(move |c| conv::message(c, user, id));
        let heard_by = m.await.unwrap().heard_by;
        drop(self.dir);
        let prompt = sent[0]["prompt"].as_str().unwrap().to_string();
        (prompt, host.built.load(SeqCst), heard_by)
    }

    async fn job(&self) -> GenView {
        let (user, id) = (self.user, self.job.id);
        let now = self.store.read(move |c| gens::get(c, user, id));
        now.await.unwrap()
    }
}

#[tokio::test]
async fn a_memory_of_a_message_made_private_before_the_start_is_not_sent() {
    for place in [Where::Group, Where::Before] {
        let w = World::new(place, Mode::Always).await;
        let hide = w.hide(&[w.mira]);
        let (prompt, built, heard_by) = w.run(Some(hide), async |_| ()).await;
        assert!(!prompt.contains(NOTE), "{prompt}");
        assert_eq!(built, 2);
        // It tells nothing, so everybody hears it.
        assert!(heard_by.is_empty(), "{heard_by:?}");
    }
}

#[tokio::test]
async fn the_prompt_is_built_once_when_nobody_changes_who_hears_the_message() {
    for private in [false, true] {
        let w = World::new(Where::Group, Mode::Always).await;
        if private {
            w.hide(&[w.mira]).now(&w.store).await;
        }
        let (prompt, built, _) = w.run(None, async |_| ()).await;
        assert_eq!(prompt.contains(NOTE), !private, "{prompt}");
        assert_eq!(built, 1);
    }
    // Also when Bo is among those who hear it.
    let w = World::new(Where::Group, Mode::Always).await;
    w.hide(&[w.mira, w.bo]).now(&w.store).await;
    let (prompt, built, _) = w.run(None, async |_| ()).await;
    assert!(prompt.contains(NOTE), "{prompt}");
    assert_eq!(built, 1);
}

#[tokio::test]
async fn a_reply_being_written_follows_a_message_its_memory_tells_of() {
    for place in [Where::Group, Where::Before] {
        let w = World::new(place, Mode::Always).await;
        let who = vec![w.mira, w.bo];
        let hide = async |w: &World| w.hide(&[w.mira]).now(&w.store).await;
        let (prompt, _, heard_by) = w.run(None, hide).await;
        assert!(prompt.contains(NOTE), "{prompt}");
        assert_eq!(heard_by, who);
    }
}

/// The model has the words all the same.
#[tokio::test]
async fn a_memory_deleted_while_the_reply_is_written_still_counts() {
    let w = World::new(Where::Group, Mode::Always).await;
    let who = vec![w.mira, w.bo];
    let then = async |w: &World| {
        let (user, id, rev) = (w.user, w.note.id, w.note.rev);
        w.store
            .write(Durability::Full, move |tx| {
                trash::delete(tx, user, Kind::Memory, id, rev)
            })
            .await
            .unwrap();
        w.hide(&[w.mira]).now(&w.store).await;
    };
    let (_, _, heard_by) = w.run(None, then).await;
    assert_eq!(heard_by, who);
}

#[tokio::test]
async fn a_memory_that_was_not_in_the_prompt_changes_nothing() {
    let w = World::new(Where::Group, Mode::Keyword).await;
    let hide = async |w: &World| w.hide(&[w.mira]).now(&w.store).await;
    let (prompt, _, heard_by) = w.run(None, hide).await;
    assert!(!prompt.contains(NOTE), "{prompt}");
    assert!(heard_by.is_empty(), "{heard_by:?}");
}

#[tokio::test]
async fn one_more_listener_of_a_private_message_changes_nothing() {
    let w = World::new(Where::Group, Mode::Always).await;
    w.hide(&[w.mira, w.bo]).now(&w.store).await;
    let all = vec![w.mira, w.bo, w.cleo];
    let open = async |w: &World| w.hide(&all).now(&w.store).await;
    let (_, _, heard_by) = w.run(None, open).await;
    assert!(heard_by.is_empty(), "{heard_by:?}");
}

/// Mira is not in the chat of the reply, so its list does not name her.
#[tokio::test]
async fn the_list_names_only_members_of_the_replys_own_chat() {
    let w = World::new(Where::WithoutMira, Mode::Always).await;
    let bo = w.bo;
    let hide = async |w: &World| w.hide(&[w.mira]).now(&w.store).await;
    let (_, _, heard_by) = w.run(None, hide).await;
    assert_eq!(heard_by, [bo]);
}

#[tokio::test]
async fn a_reply_in_a_solo_chat_gets_no_list() {
    let w = World::new(Where::Solo, Mode::Always).await;
    let hide = async |w: &World| w.hide(&[w.mira]).now(&w.store).await;
    let (prompt, _, heard_by) = w.run(None, hide).await;
    assert!(prompt.contains(NOTE), "{prompt}");
    assert!(heard_by.is_empty(), "{heard_by:?}");
}
