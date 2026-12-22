// SPDX-License-Identifier: AGPL-3.0-or-later

//! What macros can see (PRM-03): the clock, dice seeds and variables.

use std::collections::BTreeMap;

use rt_core::settings::Scope;
use rt_prompt::{Input, MacroEnv};
use rt_store::rusqlite::Connection;
use rt_store::settings;
use serde_json::Value;

use super::{JobContext, PromptContext, rand_percent, setting};

pub(super) struct Loaded {
    vars: BTreeMap<String, String>,
    globals: BTreeMap<String, String>,
}

pub(super) fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded> {
    let to_map = |v: Option<Value>| -> BTreeMap<String, String> {
        v.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };
    let (uid, chat) = (cx.g.user_id, Scope::Chat(cx.g.chat_id));
    Ok(Loaded {
        vars: to_map(settings::value(c, uid, chat, "variables")?),
        globals: to_map(settings::value(c, uid, Scope::User, "global_variables")?),
    })
}

pub(super) fn add(loaded: Loaded, cx: &PromptContext, input: &mut Input) {
    input.macros = MacroEnv {
        clock: rt_prompt::macros::Clock::from_unix(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            setting(&cx.g.request, "utc_offset_minutes")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-16 * 60, 16 * 60),
        ),
        seed: (rand_percent() * 1e6) as u64 ^ cx.g.id as u64,
        pick_seed: cx.g.chat_id as u64,
        vars: loaded.vars,
        globals: loaded.globals,
    };
}
