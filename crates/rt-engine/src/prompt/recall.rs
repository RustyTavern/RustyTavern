// SPDX-License-Identifier: AGPL-3.0-or-later

//! Earlier messages whose words come up again (MEM-12). What is not in the
//! prompt is only known once it is built, so this runs after that, and the
//! prompt is built once more with what it found.

use std::collections::HashSet;

use rt_prompt::recall::{self, Limits, Line, Recalled};
use rt_prompt::{Built, Injection, Input, Role, Segment};
use rt_store::generations::GenView;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::setting;
use crate::JobError;

const DEFAULT_MESSAGES: u64 = 4;
/// Of the context size, in percent.
const DEFAULT_SHARE: u64 = 10;

/// A message brought back into the prompt, for the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecalledMessage {
    pub message_id: i64,
    /// Its place in the chat when the prompt was built, from 1.
    pub number: usize,
    pub name: String,
    /// The words that matched.
    pub words: Vec<String>,
}

/// Off unless switched on, and for replies only.
pub(super) fn wanted(g: &GenView) -> bool {
    g.kind.is_reply()
        && setting(&g.request, "recall_earlier").and_then(Value::as_bool) == Some(true)
}

/// A message the speaker may know, as the model would read it.
pub(super) struct Known {
    pub(super) role: Role,
    pub(super) line: Line,
}

/// Builds the prompt again with what the newest messages bring back, and
/// leaves that in `input`. `shown` holds the ids of the messages in the
/// history, of which `built` has the newest.
pub(super) async fn rebuild(
    known: Vec<Known>,
    shown: &[i64],
    built: &mut Built,
    g: &GenView,
    input: &mut Input,
) -> Result<Vec<RecalledMessage>, JobError> {
    let found = add(known, shown, built, g, input).await?;
    if found.is_empty() {
        return Ok(found);
    }
    let with = rt_prompt::build(input, &super::images::count_with_images);
    // Messages go whole, so a long one can leave with more than the share.
    // What the newest message answers is worth more than anything recalled.
    let kept = |b: &Built| (input.history.len() - b.dropped).min(2);
    if has_block(&with.segments) && kept(&with) == kept(built) {
        *built = with;
        return Ok(found);
    }
    input.injections.pop();
    Ok(Vec::new())
}

/// Whether the recalled messages are in a prompt. They give way when tool
/// calls need the room.
pub(super) fn has_block(segments: &[Segment]) -> bool {
    segments.iter().any(|s| s.source == recall::SOURCE)
}

async fn add(
    known: Vec<Known>,
    shown: &[i64],
    built: &Built,
    g: &GenView,
    input: &mut Input,
) -> Result<Vec<RecalledMessage>, JobError> {
    let in_prompt: HashSet<i64> = shown.iter().skip(built.dropped).copied().collect();
    // Without any message there is none to put it before, and the history
    // may be switched off.
    if in_prompt.is_empty() {
        return Ok(Vec::new());
    }
    let Some(newest) = known.iter().rposition(|k| k.role == Role::User) else {
        return Ok(Vec::new());
    };
    let before = known[..newest]
        .iter()
        .rposition(|k| k.role == Role::Character);
    let text = |at: usize| known[at].line.text.clone();
    let query = (text(newest), before.map(text).unwrap_or_default());
    let lines: Vec<Line> = known
        .into_iter()
        .take(newest)
        .filter(|k| !in_prompt.contains(&k.line.id))
        .map(|k| k.line)
        .collect();
    let number = |key: &str, default: u64| {
        setting(&g.request, key)
            .and_then(Value::as_f64)
            .map_or(default, |n| n.max(0.0) as u64)
    };
    let share = number("recall_share", DEFAULT_SHARE).min(100) as usize;
    let limits = Limits {
        messages: number("recall_messages", DEFAULT_MESSAGES) as usize,
        tokens: input.context_length.saturating_mul(share) / 100,
    };
    // Macros run here, so a variable an old message sets is not set again.
    let macros = Input {
        char_name: input.char_name.clone(),
        user_name: input.user_name.clone(),
        macros: input.macros.clone(),
        ..Input::default()
    };
    if limits.messages == 0 || limits.tokens == 0 {
        return Ok(Vec::new());
    }
    let format = input.format.clone();
    // A long chat takes a moment to look through.
    let found = tokio::task::spawn_blocking(move || {
        recall::recall(
            &query.0,
            &query.1,
            &lines,
            limits,
            &|line, text| rt_prompt::expand(&macros, text, line.id as u64),
            &|block| rt_prompt::estimate_tokens(&format.wrap(Role::System, "", block, false)),
        )
    })
    .await
    .map_err(JobError::internal)?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    input.injections.push(Injection {
        source: recall::SOURCE.into(),
        text: recall::block(&found),
        // Right before the newest message: everything above stays as it was,
        // so a local model reads only from here on again.
        depth: 1,
        role: Role::System,
        keep: false,
    });
    Ok(found.into_iter().map(message).collect())
}

fn message(r: Recalled) -> RecalledMessage {
    RecalledMessage {
        message_id: r.id,
        number: r.number,
        name: r.name,
        words: r.words,
    }
}
