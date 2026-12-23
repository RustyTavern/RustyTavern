// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text jobs (#566): model output for a feature or an extension that is not
//! a chat reply. The text stays on the job row until it is used or cleaned
//! up; a chat is only read, never changed. Card review, the card creator,
//! quiet prompts and SDK model calls are all this kind with another owner.

use rt_prompt::Message;
use rt_store::StoreError;
use rt_store::generations::{self as gens, Enqueue, GenKind, GenView};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::prompt::{Job, asked, prepare_alone};
use crate::request::{SAMPLER_PREFIX, snapshot};
use crate::{Engine, JobError};

/// The most text a job may send, in bytes.
pub const MAX_REQUEST_BYTES: usize = 8 << 20;
/// Longest label, in characters.
pub const MAX_LABEL_CHARS: usize = 200;

/// What the model sees besides the job's own messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    #[default]
    None,
    /// The chat's normal prompt, before the job's messages.
    Chat,
}

/// A request for text. The caller's route adds the `op_id` and the owner.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TextJob {
    /// The chat it is about: its settings pick the connection. Needed for
    /// [`Context::Chat`].
    pub chat_id: Option<i64>,
    /// Use this connection instead of the chat's or the user's default.
    pub connection_id: Option<i64>,
    #[serde(default)]
    pub context: Context,
    /// Sent as written: macros in them are not filled in.
    pub messages: Vec<Message>,
    /// Instead of the reply length setting.
    pub max_tokens: Option<u32>,
    /// Single samplers to use instead of the settings' values; null drops
    /// one, so the backend's default applies.
    #[serde(default)]
    pub samplers: Map<String, Value>,
    /// What the queue shows.
    pub label: String,
    /// Nobody is waiting for it: it runs behind everything else and steps
    /// aside for a reply.
    #[serde(default)]
    pub background: bool,
    /// State the feature keeps with the job, never from a client.
    #[serde(skip)]
    pub detail: Value,
}

/// What a text job asks, kept in its request under [`Asked::KEY`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub context: Context,
    pub messages: Vec<Message>,
}

impl Asked {
    const KEY: &str = "text";

    pub(crate) fn of(request: &Value) -> Option<Asked> {
        serde_json::from_value(request.get(Self::KEY)?.clone()).ok()
    }
}

/// Queues a text job for `owner` (`core:<feature>` or `ext:<id>`), which
/// the server names, never the client. Call it inside `sync::once`, so a
/// retried `op_id` makes one job.
pub fn queue(
    tx: &rt_store::rusqlite::Connection,
    uid: i64,
    owner: &str,
    job: &TextJob,
) -> rt_store::Result<GenView> {
    let refuse = |why: String| Err(StoreError::Invalid(why));
    let label = job.label.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL_CHARS {
        return refuse(format!(
            "a job needs a label of 1 to {MAX_LABEL_CHARS} characters, for the queue"
        ));
    }
    if job.messages.iter().all(|m| m.content.trim().is_empty()) {
        return refuse("there is nothing to ask: send at least one message with text".into());
    }
    if job.messages.iter().map(|m| m.content.len()).sum::<usize>() > MAX_REQUEST_BYTES {
        return refuse(format!(
            "the messages can hold at most {} MB together",
            MAX_REQUEST_BYTES >> 20
        ));
    }
    if job.max_tokens == Some(0) {
        return refuse("max_tokens must be at least 1".into());
    }
    if job.context == Context::Chat && job.chat_id.is_none() {
        return refuse("context \"chat\" needs a chat_id".into());
    }
    let mut overrides: Map<String, Value> = job
        .samplers
        .iter()
        .map(|(k, v)| (format!("{SAMPLER_PREFIX}{k}"), v.clone()))
        .collect();
    if let Some(n) = job.max_tokens {
        overrides.insert("max_tokens".into(), json!(n));
    }
    let (connection_id, mut request) =
        snapshot(tx, uid, job.chat_id, job.connection_id, None, &overrides)?;
    request[Asked::KEY] = json!(Asked {
        context: job.context,
        messages: job.messages.clone(),
    });
    gens::enqueue(
        tx,
        uid,
        &Enqueue {
            chat_id: job.chat_id,
            kind: GenKind::Text,
            target: None,
            connection_id,
            request,
            priority: if job.background {
                gens::BACKGROUND_PRIORITY
            } else {
                gens::TEXT_PRIORITY
            },
            revise: None,
            owner: owner.to_string(),
            label: label.to_string(),
            detail: job.detail.clone(),
        },
    )
}

pub(crate) async fn prepare(engine: &Engine, g: &GenView) -> Result<Job, JobError> {
    let asked = asked(g)?;
    if asked.context == Context::None {
        return prepare_alone(engine, g, asked).await;
    }
    let mut job = crate::prompt::prepare(engine, g).await?;
    // The answer is for whoever asked, not a reply to rewrite.
    job.scripts = Vec::new();
    Ok(job)
}
