// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text jobs (#566): model output for a feature or an extension that is not
//! a chat reply. The text stays on the job row until it is used or cleaned
//! up; a chat is only read, never changed. Card review, the card creator,
//! quiet prompts and SDK model calls are all this kind with another owner.

use rt_prompt::{Message, Role};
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
    /// The reply settings of the tab that asks, below `samplers` and
    /// `max_tokens`.
    #[serde(skip)]
    pub overrides: Map<String, Value>,
    /// What the queue shows.
    pub label: String,
    /// Nobody is waiting for it: it runs behind everything else and steps
    /// aside for a reply.
    #[serde(default)]
    pub background: bool,
    /// The user asked for it in the chat, so it takes turns with replies
    /// instead of going behind them. Never from a client.
    #[serde(skip)]
    pub with_replies: bool,
    /// State the feature keeps with the job, never from a client.
    #[serde(skip)]
    pub detail: Value,
}

/// What a text job asks, kept in its request under [`Asked::KEY`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub context: Context,
    pub messages: Vec<Message>,
    /// Set to read the chat's prompt instead of asking something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<Part>,
}

/// The part of a chat whose prompt is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// The first message; the summary is then left out. From the start of
    /// the chat without it.
    pub from: Option<i64>,
    /// The last message.
    pub to: i64,
}

/// One piece of a chat's prompt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piece {
    pub role: Role,
    pub content: String,
    /// The message it is, for the history.
    pub message_id: Option<i64>,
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
    let mut overrides = job.overrides.clone();
    overrides.extend(
        job.samplers
            .iter()
            .map(|(k, v)| (format!("{SAMPLER_PREFIX}{k}"), v.clone())),
    );
    if let Some(n) = job.max_tokens {
        overrides.insert("max_tokens".into(), json!(n));
    }
    let (connection_id, mut request) =
        snapshot(tx, uid, job.chat_id, job.connection_id, None, &overrides)?;
    request[Asked::KEY] = json!(Asked {
        context: job.context,
        messages: job.messages.clone(),
        read: None,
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
            } else if job.with_replies {
                0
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

/// The prompt a chat would send up to a message, for an extension that puts
/// it into a request of its own. Nothing is queued. It leaves half the
/// context, less the part kept for the reply, for what the extension adds.
pub async fn read_prompt(
    engine: &Engine,
    uid: i64,
    chat_id: i64,
    connection_id: Option<i64>,
    part: Part,
    max_tokens: Option<u32>,
) -> Result<Vec<Piece>, JobError> {
    let g = engine
        .store
        .read(move |c| {
            for id in part.from.into_iter().chain([part.to]) {
                if rt_store::conversation::message(c, uid, id)?.chat_id != chat_id {
                    return Err(StoreError::NotFound(format!(
                        "Message {id} in chat {chat_id}"
                    )));
                }
            }
            let mut overrides = Map::new();
            if let Some(n) = max_tokens {
                overrides.insert("max_tokens".into(), json!(n));
            }
            let (connection_id, mut request) =
                snapshot(c, uid, Some(chat_id), connection_id, None, &overrides)?;
            request[Asked::KEY] = json!(Asked {
                context: Context::Chat,
                messages: Vec::new(),
                read: Some(part),
            });
            Ok(GenView::unqueued(
                uid,
                chat_id,
                connection_id,
                GenKind::Text,
                request,
            ))
        })
        .await?;
    let job = crate::prompt::prepare(engine, &g).await?;
    Ok(job
        .built
        .segments
        .into_iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| Piece {
            role: s.role,
            // The history's segments are numbered from 1.
            message_id: s
                .source
                .strip_prefix("message ")
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| job.shown.get(n.checked_sub(1)?).copied()),
            content: s.text.trim().to_string(),
        })
        .collect())
}

pub(crate) async fn prepare(engine: &Engine, g: &GenView) -> Result<Job, JobError> {
    let asked = asked(g)?;
    if asked.context == Context::None {
        let job = prepare_alone(engine, g, asked).await?;
        crate::trackers::may_run(g, job.kind)?;
        crate::grammar::may_run(g, job.kind)?;
        return Ok(job);
    }
    let mut job = crate::prompt::prepare(engine, g).await?;
    // The answer is for whoever asked, not a reply to rewrite.
    job.scripts = Vec::new();
    Ok(job)
}
