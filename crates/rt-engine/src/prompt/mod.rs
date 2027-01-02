// SPDX-License-Identifier: AGPL-3.0-or-later

//! Builds the prompt for a job, one file per part (docs/core-interfaces.md,
//! section 3). A part has up to two functions: `load` reads what it needs,
//! in the one read transaction all parts share, and `add` puts it in the
//! prompt without I/O. A new part is a file here and one line in each half
//! of [`prepare`].

mod card;
mod extension;
mod history;
mod images;
mod instruction;
mod job;
mod lore;
mod macros;
mod members;
mod memory;
mod note;
mod options;
mod parts;
mod persona;
mod preset_prompts;
mod preset_tools;
mod recall;
mod reply;
mod revise;
mod room;
mod speaker;
mod st;
mod summary;
mod text;
mod tools;
mod tracker;

pub use job::LeftOut;
pub use job::{Job, SummaryRange};
pub use memory::{MemoryLeftOut, MemoryLeftOutWhy};
pub use options::format_from;
use options::keep_newest;
pub use options::{context_length, setting};
pub use preset_prompts::PRESET_PROMPTS;
pub(crate) use preset_tools::from_preset;
pub use preset_tools::{FirstCall, PRESET_TOOLS};
pub use recall::RecalledMessage;
pub(crate) use text::{asked, prepare_alone};
pub use tools::Toolset;

use std::collections::HashSet;

use options::Limits;
use rt_gen::{Kind, TextRequest};
use rt_prompt::{Built, Format, Input, Role};
use rt_store::generations::{self as gens, GenKind, GenView};
use rt_store::hearing;
use rt_store::rusqlite::Connection;
use rt_store::users;
use serde_json::{Map, Value};

use crate::{Engine, JobError};

/// What a part can use while it reads.
struct JobContext {
    g: GenView,
    chat_id: i64,
    /// The last message the job may see.
    history_end: Option<i64>,
    speaker: speaker::Speaker,
    hears: Hears,
}

/// Which messages of a group chat the job may have the words of (#1155).
enum Hears {
    /// The user's own words are written, and the user hears everything.
    Everything,
    /// What each of these characters heard. With none, what everybody heard:
    /// the whole chat reads the text, or nobody knows who will read that of a
    /// feature or an extension.
    Each(Vec<i64>),
}

impl Hears {
    fn of(c: &Connection, g: &GenView, speaker: &speaker::Speaker) -> rt_store::Result<Hears> {
        Ok(match (g.kind, g.message_id) {
            (GenKind::Impersonate, _) => Hears::Everything,
            (GenKind::New | GenKind::Swipe | GenKind::Continue, Some(m)) => {
                Hears::Each(hearing::readers(c, m)?)
            }
            // A preview of a reply has no message yet.
            (GenKind::New, None) => Hears::Each(speaker.id.into_iter().collect()),
            _ => Hears::Each(Vec::new()),
        })
    }

    /// The messages of the chat that it may not have the words of, on any
    /// branch and deleted ones too.
    fn unheard(&self, c: &Connection, chat_id: i64) -> rt_store::Result<HashSet<i64>> {
        match self {
            Hears::Everything => Ok(HashSet::new()),
            Hears::Each(who) => hearing::unheard_by_any(c, who, chat_id),
        }
    }
}

/// What a part can use while it adds to the prompt.
struct PromptContext<'a> {
    g: &'a GenView,
    chat_id: i64,
    speaker: &'a speaker::Speaker,
    members: &'a [members::Member],
    scripts: &'a [rt_prompt::scripts::Keyed],
    limits: &'a Limits,
    /// The model sees images.
    vision: bool,
}

/// The job to send. An error when its prompt has no room for the newest
/// message.
pub(crate) async fn prepare(engine: &Engine, g: &GenView) -> Result<Job, JobError> {
    let (job, refusal) = preview(engine, g).await?;
    refusal.map_or(Ok(job), Err)
}

/// The job as [`prepare`] builds it, and why it would not be sent. Only for
/// showing it: the user can see what takes the room (#862).
pub(crate) async fn preview(
    engine: &Engine,
    g: &GenView,
) -> Result<(Job, Option<JobError>), JobError> {
    let gc = g.clone();
    let extensions = engine.host.extensions_on();
    let part = crate::text::Asked::of(&g.request).and_then(|a| a.read);
    let chat_id = g.chat()?;
    let (
        (conn_view, user, speaker, scripts, ask),
        (
            mut history,
            mut summary,
            mut memories,
            mut trackers,
            persona,
            books,
            members,
            vars,
            reply,
            st,
        ),
    ) = engine
        .store
        .read(move |c| {
            let conn_view = crate::connection::of_job(c, &gc)?;
            let user = users::by_id(c, gc.user_id)?
                .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {}", gc.user_id)))?;
            let speaker = speaker::load(c, &gc, chat_id)?;
            let cx = JobContext {
                history_end: match part {
                    Some(p) => Some(p.to),
                    None => gens::history_end(c, &gc)?,
                },
                hears: Hears::of(c, &gc, &speaker)?,
                speaker,
                chat_id,
                g: gc,
            };
            let mut history = history::load(c, &cx)?;
            let summary = summary::load(c, &cx)?;
            let memories = memory::load(c, &cx)?;
            let mut told = memories.tells_of();
            told.extend(summary.iter().flat_map(|s| &s.tells_of));
            history.look_beside(c, &cx, &told)?;
            let parts = (
                history,
                summary,
                memories,
                tracker::load(c, &cx)?,
                persona::load(c, &cx)?,
                lore::load(c, &cx)?,
                members::load(c, &cx)?,
                macros::load(c, &cx)?,
                reply::load(c, &cx)?,
                if extensions {
                    st::load(c, &cx)?
                } else {
                    Vec::new()
                },
            );
            let scripts = crate::scripts::load(c, cx.g.user_id, cx.speaker.id)?;
            let ask = extension::ask(&cx);
            Ok(((conn_view, user, cx.speaker, scripts, ask), parts))
        })
        .await?;
    if let Some(from) = part.and_then(|p| p.from) {
        history.start_at(from);
        summary = None;
        memories.drop_covering();
        trackers.clear();
    }
    let kind = crate::connection::kind_of(&conn_view)?;
    let target = engine.host.target(&user, &conn_view).await?;
    // What is read goes into another request as messages, without images.
    let chat = kind.is_chat() || part.is_some();

    let can_call = crate::tools::wanted(g) && tools::usable(kind, &conn_view.caps);
    let offers = if can_call {
        crate::tools::offered(engine, g, chat_id).await?
    } else {
        Vec::new()
    };

    // Outside the read above: they can take seconds.
    let added = match ask {
        Some(ask) => engine.host.before_prompt(ask).await,
        None => Vec::new(),
    };

    let req = &g.request;
    let mut limits = Limits::of(req, &conn_view.caps);
    let reply_tokens = limits.max_tokens as usize;
    if let Some(r) = g.revise() {
        limits.fit_revision(rt_prompt::estimate_tokens(&r.text) as u64);
    }
    let cx = PromptContext {
        g,
        chat_id,
        speaker: &speaker,
        members: &members,
        scripts: &scripts,
        limits: &limits,
        vision: conn_view
            .caps
            .get("vision")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && part.is_none(),
    };
    let mut format = if chat {
        // Chat backends apply the model's own template.
        Format::chat(false)
    } else {
        format_from(req, limits.model.as_deref())
    };
    // Only names tell group members apart, so a format that leaves them out
    // gets them in a group (#998).
    format.names |= !members.is_empty();
    let mut input = Input {
        format,
        chat,
        context_length: limits.context_length as usize,
        max_tokens: limits.max_tokens as usize,
        ..Input::default()
    };
    // The order here is the order parts depend on each other; where each
    // one lands in the prompt is up to `rt_prompt::build`.
    card::add(&cx, &mut input);
    persona::add(persona, &mut input);
    members::add(&cx, &mut input);
    macros::add(vars, &cx, &mut input);
    reply::add(reply, &cx, &mut input);
    let preset_order = preset_prompts::load(g);
    let order = parts::load(g, &preset_order);
    order.leave_out(&mut summary, &mut memories);
    let mut history = history::add(
        history,
        &mut summary,
        &mut memories,
        &mut trackers,
        &cx,
        &mut input,
    );
    note::add(&cx, &mut input);
    tracker::add(trackers, &cx, &mut input);
    extension::add(added, &mut input);
    revise::add(&cx, &mut input);
    instruction::add(&cx, &mut input);
    text::add(&cx, &mut input)?;
    let fired = lore::add(books, &mut memories, &order, &cx, &mut input);
    let mut lore = Some(fired.uses);
    let mut telling = memories.take_telling(&fired.memories);
    // These two change the history the parts before them scan or place text
    // in. A summary covers the oldest messages, so it goes last.
    let mut memories_left_out = memory::add(
        memories,
        &fired.memories,
        &mut history.shown,
        &cx,
        &mut input,
    );
    summary::add(summary, &mut history.shown, &cx, &mut input);
    // These need what the parts before them filled in, and may take the
    // history out. At most one of them gives the order.
    let from_preset = preset_order.is_some();
    preset_prompts::add(preset_order, &cx, &mut history.shown, &mut input);
    order.add(&mut history.shown, &mut input);
    history.add_unbroken(&mut input);
    // Whoever reads the prompt adds its own text.
    if part.is_none() {
        st::add(st, &history.shown, history.first_unheard, &mut input);
    }
    let edited = req.get("prompt").and_then(Value::as_str);
    let preset = if can_call {
        preset_tools::PresetTools::load(g, &offers, &input, edited.is_some())
    } else {
        preset_tools::PresetTools::default()
    };
    let mut toolset = tools::Toolset::new(offers, preset, edited);
    toolset.add(&mut input);

    let (mut built, rounds) = toolset.fit_first(&mut input);
    // Other jobs ask for something else than an answer to that message.
    let refusal = if g.kind.is_reply() && edited.is_none() {
        room::check(&input, &built, reply_tokens, from_preset).err()
    } else {
        None
    };
    let mut recalled = Vec::new();
    if edited.is_none() && refusal.is_none() {
        let known = std::mem::take(&mut history.known);
        recalled = recall::rebuild(known, &history.shown, &mut built, g, &mut input).await?;
    }
    if let Some(edited) = edited {
        lore = None;
        memories_left_out.clear();
        // Its job has the note of the prompt it was edited from.
        telling = hearing::Telling::default();
        use_edited(&mut built, edited, kind);
    }
    let images = if cx.vision {
        images::load(engine, &built).await?
    } else {
        Vec::new()
    };
    let mut stop = built.stop.clone();
    if g.kind != GenKind::Text {
        stop.extend(members.iter().map(|m| format!("\n{}:", m.name)));
    }
    let mut request = request_for(g, &built, limits, stop, images);
    request.tools = toolset.specs();
    request.rounds = rounds;
    let recall_share = recall::share(g, input.context_length);
    toolset.keep(input, recall_share);
    let job = Job {
        kind,
        target,
        prompt_tokens: built.tokens,
        request,
        // A job that called tools before they were turned off still sends
        // back what they answered.
        tools: crate::tools::wanted(g).then_some(toolset),
        built,
        shown: history.shown,
        unheard: history.unheard,
        telling,
        lore,
        scripts,
        regex_skipped: history.skipped,
        summary: None,
        left_out: history.left_out,
        memories_left_out,
        recalled,
    };
    Ok((job, refusal))
}

/// The request for the backend, from a built prompt.
fn request_for(
    g: &GenView,
    built: &Built,
    limits: Limits,
    stop: Vec<String>,
    images: Vec<rt_gen::Image>,
) -> TextRequest {
    TextRequest {
        prompt: built.prompt.clone(),
        max_tokens: limits.max_tokens as u32,
        context_length: limits.context_length as u32,
        model: limits.model,
        samplers: setting(&g.request, "samplers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new),
        stop,
        key: format!("rustytavern-{}", g.id),
        messages: messages_of(built),
        images,
        ..TextRequest::default()
    }
}

fn messages_of(built: &Built) -> Vec<rt_gen::chat::Message> {
    built
        .messages
        .iter()
        .map(|m| rt_gen::chat::Message {
            role: match m.role {
                Role::System => rt_gen::chat::Role::System,
                Role::User => rt_gen::chat::Role::User,
                Role::Character => rt_gen::chat::Role::Assistant,
            },
            content: m.content.clone(),
        })
        .collect()
}

/// A prompt the user edited in the inspector is sent exactly as written.
fn use_edited(built: &mut Built, edited: &str, kind: Kind) {
    let tokens = rt_prompt::estimate_tokens(edited);
    built.segments = vec![rt_prompt::Segment {
        role: Role::User,
        source: "edited in the inspector".into(),
        text: edited.to_string(),
        tokens,
    }];
    built.prompt = edited.to_string();
    if kind.is_chat() {
        built.messages = vec![rt_prompt::Message {
            role: Role::User,
            content: edited.to_string(),
        }];
    }
    built.tokens = tokens;
    built.dropped = 0;
}

/// A number in `[0, 100)` for World Info probability rolls. Not for
/// anything security related.
pub fn rand_percent() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    (h.finish() % 10_000) as f64 / 100.0
}
