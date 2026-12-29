// SPDX-License-Identifier: AGPL-3.0-or-later

//! Earlier messages whose words come up again (MEM-12). What is not in the
//! prompt is only known once it is built, so this runs after that, and the
//! prompt is built once more with what it found.

use std::collections::HashSet;

use rt_prompt::recall::{self, Ask, Level, Limits, Line, Recalled};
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

/// The room for recalled messages, in tokens.
pub(super) fn share(g: &GenView, context_length: usize) -> usize {
    let share = number(g, "recall_share", DEFAULT_SHARE).min(100) as usize;
    context_length.saturating_mul(share) / 100
}

/// 0 is no number for these, here and in the web client: `recall_earlier`
/// turns it off.
fn number(g: &GenView, key: &str, default: u64) -> u64 {
    setting(&g.request, key)
        .and_then(Value::as_f64)
        .filter(|n| *n >= 1.0)
        .map_or(default, |n| n as u64)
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
    let share = share(g, input.context_length);
    let mut found = find(known, shown, built, g, input, share).await?;
    while !found.is_empty() {
        input.injections.push(Injection {
            source: recall::SOURCE.into(),
            text: recall::block(&found),
            // Right before the newest message: everything above stays as it
            // was, so a local model reads only from here on again.
            depth: 1,
            role: Role::System,
            keep: false,
        });
        let with = rt_prompt::build(input, &super::images::count_with_images);
        if worth_it(&with, built, input, share) {
            *built = with;
            break;
        }
        input.injections.pop();
        // Messages leave whole, so an excerpt less can save a long one. In
        // quarters, so a hundred of them do not take a hundred tries.
        for _ in 0..found.len().div_ceil(4) {
            let score = |at: usize| found[at].score;
            let weakest = (0..found.len()).min_by(|&a, &b| score(a).total_cmp(&score(b)));
            if let Some(at) = weakest {
                found.remove(at);
            }
        }
    }
    Ok(found.into_iter().map(message).collect())
}

/// Whether the recalled messages are in a prompt.
pub(super) fn has_block(segments: &[Segment]) -> bool {
    segments.iter().any(|s| s.source == recall::SOURCE)
}

/// Whether `with` has the recalled messages and gave up no more of the
/// history for them than `share` tokens, next to `without`. What the newest
/// message answers is worth more than anything recalled.
fn worth_it(with: &Built, without: &Built, input: &Input, share: usize) -> bool {
    let kept = |b: &Built| (input.history.len() - b.dropped).min(2);
    let rest = |b: &Built| -> usize {
        let others = b.segments.iter().filter(|s| s.source != recall::SOURCE);
        others.map(|s| s.tokens).sum()
    };
    has_block(&with.segments)
        && kept(with) == kept(without)
        && rest(without).saturating_sub(rest(with)) <= share
}

/// Takes the recalled messages out of `input` for good when they cost too
/// much of the history, for a prompt that grew since: the results of tool
/// calls need the room.
pub(super) fn give_way(input: &mut Input, share: usize) {
    let Some(at) = input
        .injections
        .iter()
        .position(|i| i.source == recall::SOURCE)
    else {
        return;
    };
    let with = rt_prompt::build(input, &super::images::count_with_images);
    let block = input.injections.remove(at);
    let without = rt_prompt::build(input, &super::images::count_with_images);
    if without.dropped < input.history.len() && worth_it(&with, &without, input, share) {
        input.injections.insert(at, block);
    }
}

async fn find(
    known: Vec<Known>,
    shown: &[i64],
    built: &Built,
    g: &GenView,
    input: &Input,
    share: usize,
) -> Result<Vec<Recalled>, JobError> {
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
    let level = setting(&g.request, "recall_level").and_then(Value::as_str);
    let limits = Limits {
        level: level.and_then(Level::from_name).unwrap_or_default(),
        messages: number(g, "recall_messages", DEFAULT_MESSAGES) as usize,
        tokens: share,
    };
    // Macros run here, so a variable an old message sets is not set again.
    let macros = Input {
        char_name: input.char_name.clone(),
        user_name: input.user_name.clone(),
        macros: input.macros.clone(),
        ..Input::default()
    };
    let format = input.format.clone();
    // A long chat takes a moment to look through.
    tokio::task::spawn_blocking(move || {
        let expand = |line: &Line| rt_prompt::expand(&macros, &line.text, line.id as u64);
        let newest_text = expand(&known[newest].line);
        let before_text = before.map(|at| expand(&known[at].line)).unwrap_or_default();
        let before_id = before.map(|at| known[at].line.id);
        let lines: Vec<Line> = known
            .into_iter()
            .take(newest)
            .map(|k| Line {
                in_prompt: in_prompt.contains(&k.line.id),
                ..k.line
            })
            .collect();
        let ask = Ask {
            newest: &newest_text,
            before: &before_text,
            before_id,
        };
        recall::recall(ask, &lines, limits, &expand, &|block| {
            rt_prompt::estimate_tokens(&format.wrap(Role::System, "", block, false))
        })
    })
    .await
    .map_err(JobError::internal)
}

fn message(r: Recalled) -> RecalledMessage {
    RecalledMessage {
        message_id: r.id,
        number: r.number,
        name: r.name,
        words: r.words,
    }
}
