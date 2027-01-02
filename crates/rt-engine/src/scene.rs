// SPDX-License-Identifier: AGPL-3.0-or-later

//! Memories the model writes, of a scene (MEM-02), from several others
//! (MEM-07) or about a topic (MEM-06), and the facts it finds about a
//! character (MEM-08): queuing the text job for one. What it sends is read
//! when it is queued, so the draft says which messages it was made from even
//! if they change while it waits.

use rt_core::scene_memory::{COMBINE_FORM, DEFAULT_COMBINE_PROMPT, DEFAULT_PROMPT, FORM};
use rt_core::{facts, topic_memory};
use rt_gen::Kind;
use rt_prompt::{Format, Input, Message, Reply, Role};
use rt_store::generations::{
    self as gens, About, Facts, GenView, HistoryTurn, MemoryJob, ReadItem, ReadMessage, Topic,
};
use rt_store::memory::entries::{MadeFrom, Memory};
use rt_store::memory::{Range, books, combine, item, scene, topic};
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
    /// See [`MemoryJob::replaces`].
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
    let w = Writer::load(tx, uid, chat_id, Some("memory_prompt"), DEFAULT_PROMPT)?;
    let text = Text {
        lines: found
            .messages
            .iter()
            .filter(|m| !m.text.trim().is_empty())
            .map(|m| line(m, &w.char_name, &w.user_name))
            .collect(),
        earlier: earlier.iter().map(titled).collect(),
        entry: None,
        ask: w.ask(FORM),
    };
    let messages = w.fit(tx, &text)?.map_err(|t| t.of_messages())?;
    let count = found.messages.len();
    w.queue(
        tx,
        messages,
        format!(
            "Memory of {count} {}",
            if count == 1 { "message" } else { "messages" }
        ),
        MemoryJob {
            about: About::Scene {
                range: ask.range,
                messages: count,
            },
            read: found.fingerprint(),
            book_id: ask.book_id,
            prompt: w.prompt.clone(),
            replaces: ask.replaces,
            cut: false,
            unheard: false,
        },
    )
}

/// The memories to combine into one (MEM-07).
pub struct Combine {
    pub book_id: i64,
    pub memories: Vec<i64>,
    /// See [`MemoryJob::replaces`].
    pub replaces: Option<i64>,
    /// [`MemoryJob::unheard`] of the draft to write again: the memories still
    /// say what they said, and not any more whom they may be told to.
    pub unheard: bool,
}

/// Queues the job that combines memories. Refuses those that do not fit the
/// connection's context, before anything is sent.
pub fn queue_combine(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    ask: Combine,
) -> rt_store::Result<GenView> {
    books::applies(tx, uid, chat_id, ask.book_id)?;
    let combine::ToRead {
        memories: found,
        covers,
        ranges,
        told,
    } = combine::to_read(tx, uid, ask.book_id, &ask.memories)?;
    let w = Writer::load(
        tx,
        uid,
        chat_id,
        Some("memory_combine_prompt"),
        DEFAULT_COMBINE_PROMPT,
    )?;
    let text = Text {
        lines: found
            .iter()
            .map(|m| rt_core::names::fill(&titled(m), &w.char_name, &w.user_name).into_owned())
            .collect(),
        earlier: Vec::new(),
        entry: None,
        ask: w.ask(COMBINE_FORM),
    };
    let messages = w.fit(tx, &text)?.map_err(|t| t.of_memories())?;
    w.queue(
        tx,
        messages,
        format!("Combining {} memories", found.len()),
        MemoryJob {
            about: About::Combine {
                sources: made_from(&found),
                covers,
                ranges,
                told,
            },
            read: combine::fingerprint(&found),
            book_id: Some(ask.book_id),
            prompt: w.prompt.clone(),
            replaces: ask.replaces,
            cut: false,
            unheard: ask.unheard,
        },
    )
}

/// What to write about a topic (MEM-06).
pub enum TopicAsk {
    New {
        book_id: i64,
        topic: String,
        keywords: Vec<String>,
    },
    /// The entry to bring up to date.
    Update(i64),
}

/// Queues the job that writes an entry about a topic, or brings one up to
/// date. It reads the scene memories of its book that the entry was not
/// written from yet, the first ones when not all fit. `skipped` were read
/// before and hold nothing. `None`, and no job, when there is nothing new
/// for an entry.
pub fn queue_topic(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    ask: TopicAsk,
    skipped: Vec<MadeFrom>,
    replaces: Option<i64>,
) -> rt_store::Result<Option<GenView>> {
    let (book_id, title, keywords, entry) = match ask {
        TopicAsk::New {
            book_id,
            topic,
            keywords,
        } => (
            book_id,
            topic::name_ok(&topic)?,
            rt_store::memory::entries::clean_keywords(&keywords)?,
            None,
        ),
        TopicAsk::Update(id) => {
            let m = topic::entry(tx, uid, id)?;
            (m.book_id, topic::name_ok(&m.title)?, Vec::new(), Some(m))
        }
    };
    books::applies(tx, uid, chat_id, book_id)?;
    let known = entry.as_ref().map_or(Vec::new(), |m| m.made_from.clone());
    let found = topic::unread(
        tx,
        uid,
        chat_id,
        book_id,
        &topic::together(&known, &skipped),
    )?;
    if found.is_empty() {
        return match entry {
            Some(_) => Ok(None),
            None => Err(StoreError::Invalid(
                "this book has no scene memories to read for a topic; make one first".into(),
            )),
        };
    }
    let update = entry.is_some();
    let default_prompt = if update {
        topic_memory::UPDATE_PROMPT
    } else {
        topic_memory::NEW_PROMPT
    };
    let mut w = Writer::load(tx, uid, chat_id, None, default_prompt)?;
    w.prompt = w.prompt.replace("{{topic}}", &title);
    let named = |text: &str| rt_core::names::fill(text, &w.char_name, &w.user_name).into_owned();
    let text = Text {
        lines: found.iter().map(|m| named(&titled(m))).collect(),
        earlier: Vec::new(),
        entry: entry
            .as_ref()
            .map(|m| format!("{}\n\n{}", topic_memory::ENTRY, named(m.content.trim()))),
        ask: w.ask(topic_memory::FORM),
    };
    let (messages, count) = w.fit_some(tx, &text)?.map_err(|t| t.of_topic(update))?;
    let label = format!(
        "{} a topic from {count} {}",
        if update { "Updating" } else { "Writing about" },
        if count == 1 { "memory" } else { "memories" }
    );
    let job = MemoryJob {
        read: entry.as_ref().map(topic::fingerprint).unwrap_or_default(),
        about: About::Topic(Topic {
            topic: title,
            keywords,
            tells_of: topic::tells_of(entry.as_ref().map_or(&[], |m| &m.tells_of), &found[..count]),
            entry_id: entry.map(|m| m.id),
            known,
            skipped,
            sources: made_from(&found[..count]),
            left: found.len() - count,
        }),
        book_id: Some(book_id),
        prompt: w.prompt.clone(),
        replaces,
        cut: false,
        unheard: false,
    };
    w.queue(tx, messages, label, job).map(Some)
}

/// Messages to look for facts about a character in (MEM-08).
pub struct FactsAsk {
    pub range: Range,
    /// `None` for the only character of the chat.
    pub character_id: Option<i64>,
    /// See [`MemoryJob::replaces`].
    pub replaces: Option<i64>,
}

/// Queues the job that looks for facts and relationships of one character.
/// It reads the messages that character knows of, and what is noted about
/// them. Only items of the chat itself are open to change: one that holds
/// in every chat with the character is not changed by what happens in this
/// one.
pub fn queue_facts(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    ask: FactsAsk,
) -> rt_store::Result<GenView> {
    let members = rt_store::books::chat_scopes(tx, uid, chat_id)?.characters;
    let character = match (ask.character_id, &members[..]) {
        (Some(c), _) => c,
        (None, [only]) => *only,
        _ => {
            return Err(StoreError::Invalid(
                "pick the character to find facts about".into(),
            ));
        }
    };
    let mut found = scene::scene_to_read(tx, uid, chat_id, ask.range)?.messages;
    found.retain(|m| !m.text.trim().is_empty());
    let who = item::witnessed(tx, chat_id, character, &mut found)?;
    if found.is_empty() {
        return Err(StoreError::Invalid(format!(
            "{} was not there for any of these messages; pick others",
            who.name
        )));
    }
    let mut w = Writer::load(tx, uid, chat_id, None, facts::PROMPT)?;
    let lines = found
        .iter()
        .enumerate()
        .map(|(i, m)| format!("[{}] {}", i + 1, line(m, &w.char_name, &w.user_name)))
        .collect();
    // From here on it is about this one, not the first member.
    w.char_name = who.name;
    let (own, fixed): (Vec<_>, Vec<_>) = item::known(tx, uid, chat_id, character, who.limited)?
        .into_iter()
        .partition(|k| k.of_chat);
    let written = |list: &[item::Known]| -> Vec<String> {
        list.iter()
            .map(|k| facts::line(&k.memory.title, &k.memory.content))
            .collect()
    };
    let text = Text {
        lines,
        earlier: Vec::new(),
        entry: facts::noted(&written(&own), &written(&fixed))
            .map(|t| rt_core::names::fill(&t, &w.char_name, &w.user_name).into_owned()),
        ask: w.ask(&facts::form(own.len())),
    };
    let messages = w.fit(tx, &text)?.map_err(|t| t.of_messages())?;
    let count = found.len();
    let label = format!(
        "Finding facts in {count} {}",
        if count == 1 { "message" } else { "messages" }
    );
    let job = MemoryJob {
        about: About::Facts(Facts {
            facts_of: character,
            name: w.char_name.clone(),
            scene: ask.range,
            numbered: found
                .iter()
                .map(|m| ReadMessage {
                    id: m.id,
                    hash: item::message_hash(m),
                })
                .collect(),
            items: own
                .into_iter()
                .map(|k| ReadItem {
                    id: k.memory.id,
                    rev: k.memory.rev,
                    kind: k.memory.kind,
                    title: k.memory.title,
                    content: k.memory.content,
                })
                .collect(),
            accepted: Vec::new(),
            dismissed: Vec::new(),
        }),
        read: String::new(),
        book_id: None,
        prompt: w.prompt.clone(),
        replaces: ask.replaces,
        cut: false,
        unheard: false,
    };
    w.queue(tx, messages, label, job)
}

/// The revisions that a job reads.
fn made_from(memories: &[Memory]) -> Vec<MadeFrom> {
    memories
        .iter()
        .map(|m| MadeFrom {
            id: m.id,
            rev: m.rev,
            turned_off: false,
        })
        .collect()
}

/// The settings and names one job is written with.
struct Writer {
    uid: i64,
    chat_id: i64,
    prompt: String,
    connection: Option<i64>,
    max_tokens: u32,
    char_name: String,
    user_name: String,
}

impl Writer {
    /// `key` is the setting that holds the prompt, if there is one.
    fn load(
        tx: &Connection,
        uid: i64,
        chat_id: i64,
        key: Option<&str>,
        default_prompt: &str,
    ) -> rt_store::Result<Writer> {
        let scopes = crate::connection::chat_scopes(tx, uid, chat_id, None)?;
        let resolved = settings::resolve(tx, uid, &scopes)?;
        let value = |k: &str| resolved.get(k).map(|r| &r.value);
        Ok(Writer {
            uid,
            chat_id,
            prompt: key
                .and_then(value)
                .and_then(Value::as_str)
                .filter(|p| !p.trim().is_empty())
                .unwrap_or(default_prompt)
                .to_string(),
            connection: value("memory_connection").and_then(Value::as_i64),
            max_tokens: value("memory_max_tokens")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .unwrap_or(DEFAULT_MAX_TOKENS),
            char_name: rt_store::names::first_member(tx, chat_id)?,
            user_name: personas::for_chat(tx, uid, chat_id)?
                .map_or(personas::FALLBACK_NAME.to_string(), |p| p.name),
        })
    }

    /// The prompt, and the form to answer in.
    fn ask(&self, form: &str) -> String {
        let fill = |text| rt_core::names::fill(text, &self.char_name, &self.user_name);
        format!("{}\n\n{}", fill(&self.prompt).trim(), fill(form))
    }

    fn fit(&self, tx: &Connection, text: &Text) -> rt_store::Result<Result<Vec<Message>, TooLong>> {
        Ok(Room::of(tx, self.uid, self.chat_id, self.connection, self.max_tokens)?.fit(text))
    }

    /// As many of the lines as fit, from the first one on, and how many
    /// those are.
    fn fit_some(
        &self,
        tx: &Connection,
        text: &Text,
    ) -> rt_store::Result<Result<(Vec<Message>, usize), TooLong>> {
        Ok(match self.fit(tx, text)? {
            Ok(messages) => Ok((messages, text.lines.len())),
            Err(t) if t.fits > 0 => Ok((text.messages(t.fits, 0), t.fits)),
            Err(t) => Err(t),
        })
    }

    fn queue(
        &self,
        tx: &Connection,
        messages: Vec<Message>,
        label: String,
        job: MemoryJob,
    ) -> rt_store::Result<GenView> {
        debug_assert!(label.len() <= MAX_LABEL_CHARS);
        queue(
            tx,
            self.uid,
            gens::OWNER_MEMORY,
            &TextJob {
                chat_id: Some(self.chat_id),
                connection_id: self.connection,
                context: Context::None,
                messages,
                max_tokens: Some(self.max_tokens),
                samplers: Map::new(),
                overrides: Map::new(),
                label,
                background: false,
                with_replies: true,
                detail: json!(job),
            },
        )
    }
}

/// A message, with the names filled in as on screen.
pub(crate) fn line(m: &HistoryTurn, first_member: &str, user_name: &str) -> String {
    let who = match m.author_kind.as_str() {
        "character" => &m.name,
        _ => first_member,
    };
    let text = rt_core::names::fill(&m.text, who, user_name);
    format!("{}: {}", m.name, text.trim())
}

fn titled(m: &Memory) -> String {
    let text = m.content.trim();
    if m.title.is_empty() {
        text.to_string()
    } else {
        format!("{}: {text}", m.title)
    }
}

struct Text {
    /// The scene's messages or the memories to read, oldest first.
    lines: Vec<String>,
    earlier: Vec<String>,
    /// What is stored and the lines may change, with what to say before it:
    /// the entry of a topic, or the items of a character.
    entry: Option<String>,
    ask: String,
}

impl Text {
    /// The request with the first `lines` lines and the last `earlier`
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
        if let Some(entry) = &self.entry {
            out.push(message(Role::User, entry.clone()));
        }
        out.push(message(Role::User, self.lines[..lines].join("\n\n")));
        out.push(message(Role::User, self.ask.clone()));
        out
    }
}

/// What does not fit the connection's context.
struct TooLong {
    all: usize,
    /// The most that fit, from the first one on.
    fits: usize,
    context: usize,
}

const LARGER: &str = "pick a connection with a larger context for memories in Settings, Long chats";

impl TooLong {
    fn of_messages(self) -> StoreError {
        let TooLong { all, fits, context } = self;
        StoreError::Invalid(if fits == 0 {
            format!(
                "not even the first of these messages fits this connection's context ({context} tokens) beside the prompt and the answer; raise the context size, or {LARGER}"
            )
        } else {
            format!(
                "these {all} messages are too long for this connection's context ({context} tokens); only the first {fits} fit, so pick fewer, or {LARGER}"
            )
        })
    }

    fn of_memories(self) -> StoreError {
        let TooLong { all, fits, context } = self;
        StoreError::Invalid(if fits < 2 {
            format!(
                "not even the first two of these memories fit this connection's context ({context} tokens) beside the prompt and the answer; raise the context size, or {LARGER}"
            )
        } else {
            format!(
                "these {all} memories are too long for this connection's context ({context} tokens); only the first {fits} fit, so pick fewer, or {LARGER}"
            )
        })
    }
}

impl TooLong {
    fn of_topic(self, update: bool) -> StoreError {
        let context = self.context;
        let beside = if update {
            "the entry, the prompt and the answer"
        } else {
            "the prompt and the answer"
        };
        StoreError::Invalid(format!(
            "not even the first of the memories to read fits this connection's context ({context} tokens) beside {beside}; raise the context size, or {LARGER}"
        ))
    }
}

/// What the connection has room for.
pub(crate) struct Room {
    format: Format,
    chat: bool,
    pub(crate) context: usize,
    answer: usize,
}

impl Room {
    pub(crate) fn of(
        tx: &Connection,
        uid: i64,
        chat_id: i64,
        connection: Option<i64>,
        max_tokens: u32,
    ) -> rt_store::Result<Room> {
        let (id, request) = snapshot(tx, uid, Some(chat_id), connection, None, &Map::new())?;
        let c = connections::get(tx, uid, id)?;
        let context = crate::prompt::context_length(&request, &c.caps) as usize;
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

    /// Whether these fit beside the answer.
    pub(crate) fn has(&self, messages: Vec<Message>) -> bool {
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

    /// All of the text, with as many of the memories before it as fit too.
    fn fit(&self, t: &Text) -> Result<Vec<Message>, TooLong> {
        let all = t.lines.len();
        for earlier in (0..=t.earlier.len()).rev() {
            let messages = t.messages(all, earlier);
            if self.has(messages.clone()) {
                return Ok(messages);
            }
        }
        let (mut fits, mut too_many) = (0, all);
        while too_many - fits > 1 {
            let half = (fits + too_many) / 2;
            if self.has(t.messages(half, 0)) {
                fits = half;
            } else {
                too_many = half;
            }
        }
        Err(TooLong {
            all,
            fits,
            context: self.context,
        })
    }
}
