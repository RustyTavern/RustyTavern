// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generation engine: the queue, running a job and gathering its prompt
//! (docs/core-interfaces.md, sections 1 to 3). It knows nothing about HTTP;
//! what it needs from the server goes through [`Host`].

pub mod books;
pub mod connection;
mod error;
pub mod grammar;
pub mod images;
pub mod layers;
mod load;
pub mod prompt;
pub mod queue;
pub mod request;
mod router;
mod run;
pub mod scene;
pub mod scripts;
pub mod sent;
pub mod summary;
pub mod text;
pub mod tools;
pub mod trackers;

use std::sync::Arc;

use futures_util::future::BoxFuture;
use rt_gen::Target;
use rt_store::Store;
use rt_store::connections::ConnectionView;
use rt_store::generations::{GenKind, GenView};
use rt_store::users::User;

pub use error::{JobError, Result};
pub use queue::Queue;

/// What the engine asks the server for.
pub trait Host: Send + Sync + 'static {
    /// The connection's target, after endpoint approval and address
    /// checks. The engine has no other way to reach an address.
    fn target<'a>(&'a self, user: &'a User, c: &'a ConnectionView)
    -> BoxFuture<'a, Result<Target>>;
    /// Whether extensions may add to prompts; not in safe mode.
    fn extensions_on(&self) -> bool {
        true
    }
    /// Wakes the user's event streams after a committed write.
    fn notify(&self, user_id: i64);
    /// Text that server extensions add to a prompt. One that fails or takes
    /// too long is left out, so this always comes back in a few seconds.
    fn before_prompt(&self, ask: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>>;
    /// A reply ended, and hooks may wait for that.
    fn replied(&self);
}

/// What server extensions are told about a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptAsk {
    pub user_id: i64,
    pub chat_id: i64,
    /// Who writes the reply.
    pub character_id: Option<i64>,
    pub kind: GenKind,
    /// The prompt is only shown, not sent.
    pub preview: bool,
}

/// Text an extension adds to a prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionText {
    /// The name the user knows it by.
    pub extension: String,
    pub text: String,
    /// Messages from the end of the history.
    pub depth: usize,
}

/// Handle to the engine. Cheap to clone; clones share one queue.
#[derive(Clone)]
pub struct Engine {
    store: Store,
    queue: Arc<Queue>,
    host: Arc<dyn Host>,
    tools: Arc<dyn tools::Tools>,
}

impl Engine {
    pub fn new(
        store: Store,
        queue: Arc<Queue>,
        host: Arc<dyn Host>,
        tools: Arc<dyn tools::Tools>,
    ) -> Engine {
        Engine {
            store,
            queue,
            host,
            tools,
        }
    }

    /// Everything a reply would send, without queuing or storing it, and
    /// why it would be refused instead when the prompt does not fit.
    pub async fn preview(&self, g: &GenView) -> Result<(prompt::Job, Option<JobError>)> {
        prompt::preview(self, g).await
    }
}
