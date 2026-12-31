// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool calls while a reply is written (EXT-03, docs/core-interfaces.md
//! section 5). The loop itself is in `run`; this holds what a round needs:
//! recording the calls, running the allowed ones and giving the results
//! back to the model.

use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use rt_core::settings::Scope;
use rt_gen::tools::{Round, ToolCall, ToolSpec};
use rt_store::Durability;
use rt_store::generations::{self as gens, GenKind, GenView, NewStep, Question, Step, StepState};
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::prompt::{Toolset, setting};
use crate::queue::Stop;
use crate::{Engine, Result};

/// How often a reply may stop to call tools when no setting says.
pub const DEFAULT_ROUNDS: u64 = 5;
pub const MAX_ROUNDS: u64 = 20;
/// A call that takes longer is given up on. It may still have run.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// The most of a result that is kept.
const MAX_RESULT_BYTES: usize = 64 * 1024;

/// Which tools exist and what running one does. The server connects it to
/// `rt-ext`.
pub trait Tools: Send + Sync + 'static {
    /// The tools the user lets a reply in this chat use, now.
    fn offered(&self, user_id: i64, chat_id: i64) -> BoxFuture<'_, Result<Vec<Offer>>>;
    /// Runs a call that was allowed.
    fn call(&self, call: ToolUse) -> BoxFuture<'_, ToolOutcome>;
}

#[derive(Debug, Clone)]
pub struct Offer {
    pub spec: ToolSpec,
    /// The name people read.
    pub label: String,
    pub asks: Asks,
}

/// What a call needs from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Nothing,
    /// Leave to run.
    Permission,
    /// The call is a question, and the user's answer is its result (EXT-05).
    Question,
}

#[derive(Debug, Clone)]
pub struct ToolUse {
    pub user_id: i64,
    pub chat_id: i64,
    pub name: String,
    pub arguments: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    Done(String),
    /// It did not happen; the text says why.
    Failed(String),
    /// It may have happened. Never tried again.
    Unknown(String),
}

/// The question in a call's arguments. Models write choices as text, numbers
/// or objects with a label; anything else is left out, since the user can
/// write an answer anyway.
fn question(arguments: &Map<String, Value>) -> Option<Question> {
    let text = arguments.get("question")?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let mut choices: Vec<String> = Vec::new();
    for c in arguments
        .get("choices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let c = match c.get("label").unwrap_or(c) {
            Value::String(s) => s.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        if !c.is_empty() && !choices.contains(&c) {
            choices.push(c);
        }
    }
    Some(Question {
        text: text.to_string(),
        choices,
    })
}

/// Prefix of the settings that say what each tool may do. In a profile only
/// `off` counts: it can turn a tool off, never on (#1196).
const PERMISSION_PREFIX: &str = "tool.";

/// The tools this job may call now: those the user allows, without the ones
/// its connection profile turns off.
pub(crate) async fn offered(engine: &Engine, g: &GenView, chat_id: i64) -> Result<Vec<Offer>> {
    let mut offers = engine.tools.offered(g.user_id, chat_id).await?;
    let (uid, profile) = (g.user_id, Scope::Connection(g.connection_id));
    let set = engine
        .store
        .read(move |c| rt_store::settings::scope(c, uid, profile))
        .await?;
    offers.retain(|o| {
        set.get(&format!("{PERMISSION_PREFIX}{}", o.spec.name))
            .is_none_or(|e| e.value != "off")
    });
    Ok(offers)
}

/// Whether a job may call tools: only one that writes a character's whole
/// reply. A continued reply ends mid-message, which chat APIs cannot follow
/// with a call.
pub(crate) fn wanted(g: &GenView) -> bool {
    matches!(g.kind, GenKind::New | GenKind::Swipe) && g.revise().is_none()
}

pub(crate) fn round_limit(g: &GenView) -> usize {
    setting(&g.request, "tool_rounds")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_ROUNDS)
        .clamp(1, MAX_ROUNDS) as usize
}

/// The rounds so far as the model gets them back, with each result cut to
/// `limit` bytes.
pub(crate) fn rounds(steps: &[Step], limit: usize) -> Vec<Round> {
    let mut out: Vec<(i64, Round)> = Vec::new();
    for s in steps {
        if out.last().is_none_or(|(n, _)| *n != s.round) {
            out.push((
                s.round,
                Round {
                    text: s.said.clone(),
                    thinking: s.thinking.clone(),
                    calls: Vec::new(),
                },
            ));
        }
        let call = ToolCall {
            id: s.call_id.clone(),
            name: s.tool.clone(),
            arguments: s.arguments.clone(),
            signature: s.signature.clone(),
        };
        let result = cut(s.result.as_deref().unwrap_or(gens::UNKNOWN), limit);
        if let Some((_, r)) = out.last_mut() {
            r.calls.push((call, result));
        }
    }
    out.into_iter().map(|(_, r)| r).collect()
}

/// The same rounds with each result cut to `limit` bytes. One that the
/// notice about the cut would make longer stays whole, so a lower limit
/// never gives a longer text.
pub(crate) fn shorten(rounds: &[Round], limit: usize) -> Vec<Round> {
    let mut out = rounds.to_vec();
    for (_, result) in out.iter_mut().flat_map(|r| &mut r.calls) {
        if result.len() > limit + CUT_OFF.len() {
            *result = cut(result, limit);
        }
    }
    out
}

/// Ends a text that was cut.
const CUT_OFF: &str = "\n[The rest was cut off.]";

/// The start of `text`, saying so when some is missing.
pub(crate) fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{CUT_OFF}", &text[..end])
}

/// Records what the model just asked for, with what the user allows now:
/// a tool turned off since the reply started does not run. A tool of the
/// preset has its answer at once.
pub(crate) async fn record(
    engine: &Engine,
    g: &GenView,
    set: Option<&Toolset>,
    said: &str,
    thinking: &str,
    calls: Vec<ToolCall>,
    round: usize,
) -> Result<Option<GenView>> {
    let offers = offered(engine, g, g.chat()?).await?;
    let new: Vec<NewStep> = calls
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let offer = offers.iter().find(|o| o.spec.name == c.name);
            let arguments = c.object();
            let asked = match (offer, &arguments) {
                (Some(o), Some(a)) if o.asks == Asks::Question => question(a),
                _ => None,
            };
            let nonce = (round * rt_gen::tools::MAX_CALLS + i) as u64 + 1;
            let preset = match offer {
                Some(_) => None,
                None => set.and_then(|s| s.answer(&c.name, nonce)),
            };
            let (label, answer) = match (preset, offer) {
                (Some((label, answer)), _) => (label, Some(answer)),
                (None, Some(o)) => (o.label.clone(), None),
                (None, None) => (c.name.clone(), None),
            };
            let (state, result) = match offer {
                _ if arguments.is_none() => (
                    StepState::Failed,
                    Some(
                        "This call could not be read. The arguments must be one JSON object."
                            .into(),
                    ),
                ),
                None if answer.is_some() => {
                    (StepState::Done, answer.map(|a| cut(&a, MAX_RESULT_BYTES)))
                }
                None => (
                    StepState::Failed,
                    Some(format!("There is no tool named {:?} to call.", c.name)),
                ),
                Some(o) => match o.asks {
                    Asks::Question if asked.is_none() => (
                        StepState::Failed,
                        Some("There was no question. Put it in \"question\" as text.".into()),
                    ),
                    Asks::Question | Asks::Permission => (StepState::Asking, None),
                    Asks::Nothing => (StepState::Allowed, None),
                },
            };
            NewStep {
                call_id: if c.id.is_empty() {
                    format!("call_{round}_{i}")
                } else {
                    c.id
                },
                label,
                tool: c.name,
                arguments: c.arguments,
                signature: c.signature,
                state,
                result,
                question: asked,
            }
        })
        .collect();
    let (id, said, thinking) = (g.id, said.to_string(), thinking.to_string());
    let after = engine
        .store
        .write(Durability::Full, move |tx| {
            gens::add_steps(tx, id, &said, &thinking, &new)
        })
        .await?;
    engine.host.notify(g.user_id);
    Ok(after)
}

/// Runs the allowed calls one after the other. False when the job was
/// stopped meanwhile.
pub(crate) async fn run_allowed(
    engine: &Engine,
    g: &GenView,
    steps: Vec<Step>,
    stop: &mut watch::Receiver<Stop>,
) -> Result<bool> {
    let chat_id = g.chat()?;
    for s in steps {
        if s.state != StepState::Allowed {
            continue;
        }
        if *stop.borrow() != Stop::No {
            return Ok(false);
        }
        let id = s.id;
        // Stored before the call, so a crash from here on reads as "may
        // have run".
        if !engine
            .store
            .write(Durability::Full, move |tx| gens::begin_step(tx, id))
            .await?
        {
            return Ok(false);
        }
        engine.host.notify(g.user_id);
        let arguments = ToolCall {
            arguments: s.arguments,
            ..ToolCall::default()
        }
        .object()
        .unwrap_or_default();
        let call = std::panic::AssertUnwindSafe(engine.tools.call(ToolUse {
            user_id: g.user_id,
            chat_id,
            name: s.tool,
            arguments,
        }))
        .catch_unwind();
        let outcome = tokio::select! {
            // The end of the job marks the call as "may have run".
            _ = stop.changed() => return Ok(false),
            done = tokio::time::timeout(CALL_TIMEOUT, call) => match done {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(_)) => {
                    tracing::error!(id, "a tool panicked");
                    ToolOutcome::Unknown(gens::UNKNOWN.into())
                }
                Err(_) => ToolOutcome::Unknown(format!(
                    "No answer after {} seconds. The call may have run. Do not repeat it.",
                    CALL_TIMEOUT.as_secs()
                )),
            },
        };
        let (state, text) = match outcome {
            ToolOutcome::Done(t) => (StepState::Done, t),
            ToolOutcome::Failed(t) => (StepState::Failed, t),
            ToolOutcome::Unknown(t) => (StepState::MayHaveRun, t),
        };
        let text = cut(&text, MAX_RESULT_BYTES);
        engine
            .store
            .write(Durability::Full, move |tx| {
                gens::end_step(tx, id, state, &text)
            })
            .await?;
        engine.host.notify(g.user_id);
    }
    Ok(true)
}

/// A job's calls as stored.
pub(crate) async fn stored(engine: &Engine, id: i64) -> Result<Vec<Step>> {
    Ok(engine.store.read(move |c| gens::steps(c, id)).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_read_as_models_write_them() {
        let read = |v: Value| question(v.as_object().unwrap());
        let q = read(serde_json::json!({
            "question": " Which door? ",
            "choices": ["Left ", "", "Left", 3, {"label": "Right"}, null, ["x"]],
        }))
        .unwrap();
        assert_eq!(q.text, "Which door?");
        assert_eq!(q.choices, ["Left", "3", "Right"]);
        let open = read(serde_json::json!({"question": "Why?", "choices": "a, b"})).unwrap();
        assert!(open.choices.is_empty());
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"question": " "}),
            serde_json::json!({"question": ["Why?"]}),
        ] {
            assert_eq!(read(bad), None);
        }
    }

    #[test]
    fn results_are_cut_between_characters() {
        assert_eq!(cut("héllo", 10), "héllo");
        assert_eq!(cut("héllo", 2), "h\n[The rest was cut off.]");
    }

    #[test]
    fn a_lower_limit_never_gives_a_longer_result() {
        let text = "é".repeat(50);
        let of = |limit| {
            let round = Round {
                calls: vec![(ToolCall::default(), text.clone())],
                ..Round::default()
            };
            shorten(&[round], limit)[0].calls[0].1.clone()
        };
        let lengths: Vec<usize> = (0..=text.len()).map(|l| of(l).len()).collect();
        assert!(lengths.is_sorted(), "{lengths:?}");
        assert_eq!(of(0), CUT_OFF);
        assert_eq!(of(text.len() - CUT_OFF.len()), text);
    }
}
