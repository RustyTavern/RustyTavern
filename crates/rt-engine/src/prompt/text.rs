// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a text job asks (#566): messages after the chat's normal prompt,
//! or on their own when the job wants no context.

use std::collections::HashSet;

use rt_prompt::{Format, Input, Reply};
use rt_store::generations::{GenKind, GenView};
use rt_store::users;

use super::{Job, Limits, PromptContext, format_from, request_for};
use crate::text::Asked;
use crate::{Engine, JobError};

/// Adds the job's messages. Does nothing for other kinds.
pub(super) fn add(cx: &PromptContext, input: &mut Input) -> Result<(), JobError> {
    if cx.g.kind != GenKind::Text {
        return Ok(());
    }
    let asked = asked(cx.g)?;
    if asked.read.is_some() {
        input.context_length = input.context_length * 3 / 4;
        return Ok(());
    }
    input.request = asked.messages;
    check_room(input)
}

pub(crate) fn asked(g: &GenView) -> Result<Asked, JobError> {
    Asked::of(&g.request)
        .ok_or_else(|| JobError::invalid("This job does not say what to ask. Ask for it again."))
}

/// Refuses messages that cannot fit: they are never trimmed, and a backend
/// would cut off their start without saying so.
fn check_room(input: &Input) -> Result<(), JobError> {
    let asked: usize = input
        .request
        .iter()
        .map(|m| rt_prompt::estimate_tokens(&m.content))
        .sum();
    if asked + input.max_tokens <= input.context_length {
        return Ok(());
    }
    Err(JobError::invalid(format!(
        "This asks for about {asked} tokens of input and up to {} of output, more than this connection's context ({} tokens). Raise the context size or pick a connection with a larger one.",
        input.max_tokens, input.context_length
    )))
}

/// The request of a job that wants no context: its messages alone.
pub(crate) async fn prepare_alone(
    engine: &Engine,
    g: &GenView,
    asked: Asked,
) -> Result<Job, JobError> {
    let (uid, job) = (g.user_id, g.clone());
    let (conn_view, user) = engine
        .store
        .read(move |c| {
            let user = users::by_id(c, uid)?
                .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {uid}")))?;
            Ok((crate::connection::of_job(c, &job)?, user))
        })
        .await?;
    let kind = crate::connection::kind_of(&conn_view)?;
    let target = engine.host.target(&user, &conn_view).await?;
    let limits = Limits::of(&g.request, &conn_view.caps);
    let input = Input {
        format: if kind.is_chat() {
            Format::chat(false)
        } else {
            format_from(&g.request, limits.model.as_deref())
        },
        chat: kind.is_chat(),
        context_length: limits.context_length as usize,
        max_tokens: limits.max_tokens as usize,
        reply: Reply::Text,
        request: asked.messages,
        ..Input::default()
    };
    check_room(&input)?;
    let built = rt_prompt::build(&input, &rt_prompt::estimate_tokens);
    let stop = built.stop.clone();
    Ok(Job {
        kind,
        target,
        prompt_tokens: built.tokens,
        shown: Vec::new(),
        unheard: HashSet::new(),
        telling: rt_store::hearing::Telling::default(),
        request: request_for(g, &built, limits, stop, Vec::new()),
        built,
        lore: None,
        scripts: Vec::new(),
        regex_skipped: Vec::new(),
        summary: None,
        left_out: None,
        memories_left_out: Vec::new(),
        recalled: Vec::new(),
        tools: None,
    })
}
