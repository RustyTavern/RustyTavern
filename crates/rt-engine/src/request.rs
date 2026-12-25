// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a job keeps from the moment it is queued: its connection, its
//! settings and who speaks. None of it changes while the job waits.

use rt_core::settings::Scope;
use rt_store::settings;
use serde_json::{Map, Value, json};

use crate::prompt::rand_percent;

/// Settings that shape a reply, copied into the job when it is queued.
const GEN_KEYS: &[&str] = &[
    "system_prompt",
    "instruct_format",
    "instruct_templates",
    "utc_offset_minutes",
    "max_tokens",
    "context_length",
    "samplers",
    "authors_note",
    "model",
    "lorebooks",
    "lore_scan_depth",
    "lore_budget",
    "group_scenario",
    "summary_hide",
    "summary_position",
    "summary_depth",
    "summary_template",
    "memory_hide",
    "history_keep_newest",
    "tracker_in_prompt",
    "tracker_depth",
    "finish_sentences",
    "finish_sentences_tokens",
    "tool_rounds",
];

/// Prefix of the per-sampler keys (`sampler.temperature`). Each sampler is
/// its own key so two tabs editing different samplers never conflict
/// (rule 12).
pub const SAMPLER_PREFIX: &str = "sampler.";

/// Samplers resolved field by field: in each scope from widest to
/// narrowest, a whole `samplers` object (older and imported settings) and
/// then the `sampler.*` keys override single values. `file` holds the
/// numbers of the preset's own file, which come before both in its scope.
fn merged_samplers(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    scopes: &[Scope],
    file: &Map<String, Value>,
) -> rt_store::Result<Map<String, Value>> {
    let mut out = Map::new();
    let mut ordered = scopes.to_vec();
    ordered.sort_by_key(|s| s.rank());
    for s in ordered {
        if matches!(s, Scope::Preset(_)) {
            for (k, v) in file {
                if let Some(name) = k.strip_prefix(SAMPLER_PREFIX) {
                    out.insert(name.to_string(), v.clone());
                }
            }
        }
        let layer = settings::scope(c, uid, s)?;
        if let Some(Value::Object(m)) = layer.get("samplers").map(|e| &e.value) {
            for (k, v) in m {
                out.insert(k.clone(), v.clone());
            }
        }
        for (k, e) in &layer {
            if let Some(name) = k.strip_prefix(SAMPLER_PREFIX) {
                out.insert(name.to_string(), e.value.clone());
            }
        }
    }
    out.retain(|_, v| !v.is_null());
    Ok(out)
}

/// The tab scope: overrides a tab sends with its request, applied over
/// every stored scope and kept in the job like the rest, but never saved
/// as a setting. Only keys that shape a reply are accepted; `null` drops a
/// value so the backend default applies.
fn apply_overrides(
    snapshot: &mut Map<String, Value>,
    samplers: &mut Map<String, Value>,
    overrides: &Map<String, Value>,
) -> rt_store::Result<()> {
    for (k, v) in overrides {
        if let Some(name) = k.strip_prefix(SAMPLER_PREFIX) {
            if v.is_null() {
                samplers.remove(name);
            } else {
                samplers.insert(name.to_string(), v.clone());
            }
        } else if k == "samplers" {
            for (name, v) in v.as_object().into_iter().flatten() {
                samplers.insert(name.clone(), v.clone());
            }
        } else if GEN_KEYS.contains(&k.as_str()) {
            if v.is_null() {
                snapshot.remove(k);
            } else {
                snapshot.insert(k.clone(), v.clone());
            }
        } else {
            return Err(rt_store::StoreError::Invalid(format!(
                "{k:?} cannot be set for one tab; tab overrides take reply settings such as sampler.temperature, max_tokens or instruct_format"
            )));
        }
    }
    Ok(())
}

/// Who writes a new reply: the requested character, or in a group chat
/// the one the turn order picks (GRP-02). Manual order asks the user.
pub fn pick_speaker(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: i64,
    requested: Option<i64>,
) -> rt_store::Result<Option<i64>> {
    if requested.is_some() {
        return Ok(requested);
    }
    let view = rt_store::conversation::chat(c, uid, chat_id, 1, None)?;
    if view.kind != "group" {
        return Ok(None);
    }
    let order: rt_core::group::TurnOrder =
        settings::resolve(c, uid, &[Scope::User, Scope::Chat(chat_id)])?
            .get("turn_order")
            .and_then(|r| serde_json::from_value(r.value.clone()).ok())
            .unwrap_or_default();
    let (members, text, speaker) = rt_store::groups::turn_state(c, chat_id, view.head_message_id)?;
    let last = rt_core::group::Last {
        text: &text,
        speaker,
    };
    match rt_core::group::next_speaker(&members, order, &last, rand_percent() / 100.0) {
        Some(id) => Ok(Some(id)),
        None => Err(rt_store::StoreError::Invalid(
            "pick who speaks next (the chat uses manual turn order, or every member is muted)"
                .into(),
        )),
    }
}

/// Picks the connection and copies the settings a job uses, so it keeps
/// them even if they change while it waits. Without a chat they are the
/// user's own.
pub fn snapshot(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    chat_id: Option<i64>,
    connection_id: Option<i64>,
    speaker: Option<i64>,
    overrides: &Map<String, Value>,
) -> rt_store::Result<(i64, Value)> {
    let mut scopes = match chat_id {
        Some(id) => {
            rt_store::conversation::chat_rev(c, uid, id)?;
            crate::connection::chat_scopes(c, uid, id, speaker)?
        }
        None => vec![Scope::User],
    };
    let choice = crate::connection::require(c, uid, &scopes, connection_id)?;
    let connection_id = choice.id;
    scopes.insert(1, Scope::Connection(connection_id));
    // The active preset (SYS-17) sits between the connection and the
    // character, so a chat can still override one value.
    let mut preset_tools = Vec::new();
    let mut preset_prompts = None;
    let mut preset_values = Map::new();
    if let Some((p, _)) = crate::connection::preset(c, uid, &scopes)? {
        scopes.insert(2, Scope::Preset(p.id));
        preset_tools = rt_core::preset_tools::active(&p.data);
        if p.kind == "chat_completion" {
            preset_prompts = rt_core::preset_prompts::active(&p.data);
        }
        preset_values = p.values;
    }
    let resolved = settings::resolve(c, uid, &scopes)?;
    let mut snapshot: Map<String, Value> = GEN_KEYS
        .iter()
        .filter_map(|k| {
            resolved
                .get(*k)
                .map(|r| ((*k).to_string(), r.value.clone()))
        })
        .collect();
    for (k, v) in &preset_values {
        // A value stored for the preset, or closer to the chat, wins over
        // the one in its file.
        let stored = resolved
            .get(k)
            .is_some_and(|r| r.from.rank() >= Scope::Preset(0).rank());
        if GEN_KEYS.contains(&k.as_str()) && !stored {
            snapshot.insert(k.clone(), v.clone());
        }
    }
    if let Some(p) = &mut preset_prompts {
        // A system prompt set closer to the chat than the preset wins over
        // the preset's, like any other setting.
        let closer = |r: &&rt_core::settings::Resolved| r.from.rank() > Scope::Preset(0).rank();
        let set = resolved.get("system_prompt").filter(closer);
        p.system_prompt = match overrides.get("system_prompt") {
            Some(v) => v.as_str(),
            None => set.and_then(|r| r.value.as_str()),
        }
        .map(str::to_string);
    }
    let mut samplers = merged_samplers(c, uid, &scopes, &preset_values)?;
    apply_overrides(&mut snapshot, &mut samplers, overrides)?;
    if samplers.is_empty() {
        snapshot.remove("samplers");
    } else {
        snapshot.insert("samplers".into(), Value::Object(samplers));
    }
    let mut request = json!({
        "settings": snapshot,
        "connection": crate::connection::for_request(&choice),
    });
    if !preset_tools.is_empty() {
        request[crate::prompt::PRESET_TOOLS] = json!(preset_tools);
    }
    if let Some(p) = preset_prompts {
        request[crate::prompt::PRESET_PROMPTS] = json!(p);
    }
    Ok((connection_id, request))
}
