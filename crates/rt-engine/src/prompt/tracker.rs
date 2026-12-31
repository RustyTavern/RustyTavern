// SPDX-License-Identifier: AGPL-3.0-or-later

//! The latest state of each tracker that is on (MEM-09), at a depth in the
//! history.

use rt_core::tracker as rules;
use rt_prompt::{Injection, Input, Role};
use rt_store::rusqlite::Connection;
use serde_json::Value;

use super::{JobContext, PromptContext, setting};

/// Before the last message: close to the reply, without being the last
/// thing the model reads.
const DEFAULT_DEPTH: u64 = 1;

pub(super) struct State {
    name: String,
    text: String,
    /// The message it was made after. It tells of everything up to there.
    message_id: i64,
}

impl State {
    pub(super) fn tells_of(&self, id: i64) -> bool {
        id <= self.message_id
    }
}

pub(super) type Loaded = Vec<State>;

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    if setting(&cx.g.request, "tracker_in_prompt").and_then(Value::as_bool) == Some(false) {
        return Ok(Vec::new());
    }
    Ok(
        rt_store::trackers::for_prompt(c, cx.chat_id, cx.history_end)?
            .into_iter()
            .filter_map(|(t, s)| {
                Some(State {
                    text: rules::text(&t.name, &t.fields, &s.values)?,
                    name: t.name,
                    message_id: s.message_id,
                })
            })
            .collect(),
    )
}

/// Leaves out each state that tells of something the speaker may not know.
pub(super) fn limit(loaded: &mut Loaded, may_know: impl Fn(&dyn Fn(i64) -> bool) -> bool) {
    loaded.retain(|s| may_know(&|id| s.tells_of(id)));
}

pub(super) fn add(loaded: Loaded, cx: &PromptContext, input: &mut Input) {
    let depth = setting(&cx.g.request, "tracker_depth")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_DEPTH);
    for s in loaded {
        input.injections.push(Injection {
            source: format!("tracker: {}", s.name),
            text: s.text,
            depth: usize::try_from(depth).unwrap_or(usize::MAX),
            role: Role::System,
            keep: false,
        });
    }
}
