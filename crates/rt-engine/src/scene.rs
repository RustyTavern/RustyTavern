// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memories of a scene (MEM-02): queuing the text job that writes one. What
//! it sends is read when it is queued, so the draft says which messages it
//! was made from even if they change while it waits.

use rt_gen::Kind;
use rt_prompt::{Format, Input, Message, Reply, Role};
use rt_store::generations::{self as gens, GenView, HistoryTurn, SceneJob};
use rt_store::memory::entries::Memory;
use rt_store::memory::{Range, books, scene};
use rt_store::rusqlite::Connection;
use rt_store::{StoreError, connections, personas, settings};
use serde_json::{Map, Value, json};

use crate::prompt::{format_from, setting};
use crate::request::snapshot;
use crate::text::{Context, MAX_LABEL_CHARS, TextJob, queue};

/// How long an answer may be when `memory_max_tokens` is not set.
pub const DEFAULT_MAX_TOKENS: u32 = 600;
/// How many of the memories before the scene the model gets to read.
const EARLIER: usize = 3;

/// The scene to write a memory of.
pub struct Ask {
    pub range: Range,
    /// `None` for the chat's own book.
    pub book_id: Option<i64>,
    /// See [`SceneJob::replaces`].
    pub replaces: Option<i64>,
}

/// Queues the job. Refuses a scene that does not fit the connection's
/// context, before anything is sent.
pub fn queue_job(tx: &Connection, uid: i64, chat_id: i64, ask: Ask) -> rt_store::Result<GenView> {
    let found = scene::scene_to_read(tx, uid, chat_id, ask.range)?;
    let book = match ask.book_id {
        Some(id) => {
            books::applies(tx, uid, chat_id, id)?;
            Some(id)
        }
        None => books::own(tx, uid, chat_id)?.map(|b| b.id),
    };
    let earlier = match book {
        Some(id) => scene::before(tx, id, chat_id, ask.range, EARLIER)?,
        None => Vec::new(),
    };
    let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
    let resolved = settings::resolve(tx, uid, &scopes)?;
    let value = |k: &str| resolved.get(k).map(|r| &r.value);
    let prompt = value("memory_prompt")
        .and_then(Value::as_str)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(rt_core::scene_memory::DEFAULT_PROMPT)
        .to_string();
    let connection = value("memory_connection").and_then(Value::as_i64);
    let max_tokens = value("memory_max_tokens")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX_TOKENS);

    let char_name = rt_store::names::first_member(tx, chat_id)?;
    let user_name = personas::for_chat(tx, uid, chat_id)?
        .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name);
    let text = Text {
        lines: found
            .messages
            .iter()
            .filter(|m| !m.text.trim().is_empty())
            .map(|m| line(m, &char_name, &user_name))
            .collect(),
        earlier: earlier.iter().map(earlier_memory).collect(),
        ask: format!(
            "{}\n\n{}",
            rt_core::names::fill(&prompt, &char_name, &user_name).trim(),
            rt_core::scene_memory::FORM
        ),
    };
    let messages = Room::of(tx, uid, chat_id, connection, max_tokens)?.fit(&text)?;
    let label = format!(
        "Memory of {} {}",
        found.messages.len(),
        if found.messages.len() == 1 {
            "message"
        } else {
            "messages"
        }
    );
    debug_assert!(label.len() <= MAX_LABEL_CHARS);
    queue(
        tx,
        uid,
        gens::OWNER_MEMORY,
        &TextJob {
            chat_id: Some(chat_id),
            connection_id: connection,
            context: Context::None,
            messages,
            max_tokens: Some(max_tokens),
            samplers: Map::new(),
            label,
            background: false,
            with_replies: true,
            detail: json!(SceneJob {
                range: ask.range,
                messages: found.messages.len(),
                read: found.fingerprint(),
                book_id: ask.book_id,
                prompt,
                replaces: ask.replaces,
                cut: false,
            }),
        },
    )
}

/// A message, with the names filled in as on screen.
fn line(m: &HistoryTurn, first_member: &str, user_name: &str) -> String {
    let who = match m.author_kind.as_str() {
        "character" => &m.name,
        _ => first_member,
    };
    let text = rt_core::names::fill(&m.text, who, user_name);
    format!("{}: {}", m.name, text.trim())
}

fn earlier_memory(m: &Memory) -> String {
    let text = m.content.trim();
    if m.title.is_empty() {
        text.to_string()
    } else {
        format!("{}: {text}", m.title)
    }
}

struct Text {
    /// The scene's messages, oldest first.
    lines: Vec<String>,
    earlier: Vec<String>,
    ask: String,
}

impl Text {
    /// The request with the first `lines` messages and the last `earlier`
    /// memories.
    fn messages(&self, lines: usize, earlier: usize) -> Vec<Message> {
        let message = |role, content| Message { role, content };
        let mut out = Vec::new();
        if earlier > 0 {
            let nearest = &self.earlier[self.earlier.len() - earlier..];
            out.push(message(
                Role::System,
                format!(
                    "{}\n\n{}",
                    rt_core::scene_memory::EARLIER,
                    nearest.join("\n\n")
                ),
            ));
        }
        out.push(message(Role::User, self.lines[..lines].join("\n\n")));
        out.push(message(Role::User, self.ask.clone()));
        out
    }
}

/// What the connection has room for.
struct Room {
    format: Format,
    chat: bool,
    context: usize,
    answer: usize,
}

impl Room {
    fn of(
        tx: &Connection,
        uid: i64,
        chat_id: i64,
        connection: Option<i64>,
        max_tokens: u32,
    ) -> rt_store::Result<Room> {
        let (id, request) = snapshot(tx, uid, Some(chat_id), connection, None, &Map::new())?;
        let c = connections::get(tx, uid, id)?;
        let context = crate::summary::context_length(&request, &c.caps) as usize;
        let model = setting(&request, "model")
            .or_else(|| c.caps.get("model"))
            .and_then(Value::as_str);
        let chat = crate::connection::kind_of(&c)
            .map_err(|e| StoreError::Invalid(e.message()))
            .map(Kind::is_chat)?;
        Ok(Room {
            format: if chat {
                Format::chat(false)
            } else {
                format_from(&request, model)
            },
            chat,
            context,
            answer: (max_tokens as usize).min(context / 2),
        })
    }

    fn has(&self, messages: Vec<Message>) -> bool {
        let built = rt_prompt::build(
            &Input {
                format: self.format.clone(),
                chat: self.chat,
                context_length: self.context,
                max_tokens: self.answer,
                reply: Reply::Text,
                request: messages,
                ..Input::default()
            },
            &rt_prompt::estimate_tokens,
        );
        built.tokens + self.answer <= self.context
    }

    /// The whole scene, with as many of the memories before it as fit too.
    fn fit(&self, t: &Text) -> rt_store::Result<Vec<Message>> {
        let all = t.lines.len();
        for earlier in (0..=t.earlier.len()).rev() {
            let messages = t.messages(all, earlier);
            if self.has(messages.clone()) {
                return Ok(messages);
            }
        }
        // The most messages that fit, from the first one on.
        let (mut fits, mut too_many) = (0, all);
        while too_many - fits > 1 {
            let half = (fits + too_many) / 2;
            if self.has(t.messages(half, 0)) {
                fits = half;
            } else {
                too_many = half;
            }
        }
        let context = self.context;
        Err(StoreError::Invalid(if fits == 0 {
            format!(
                "not even the first of these messages fits this connection's context ({context} tokens) beside the prompt and the answer; raise the context size, or pick a connection with a larger one for memories in Settings, Memory books"
            )
        } else {
            format!(
                "these {all} messages are too long for this connection's context ({context} tokens); only the first {fits} fit, so pick fewer, or pick a connection with a larger context for memories in Settings, Memory books"
            )
        }))
    }
}
