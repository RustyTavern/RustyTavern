// SPDX-License-Identifier: AGPL-3.0-or-later

//! The scopes of a reply's settings as layers, and which layer a value comes
//! from. Queued replies and the settings pages both ask here, so a page never
//! shows another value than the one a reply uses.

use std::collections::BTreeMap;

use rt_core::settings::Scope;
use rt_store::rusqlite::Connection;
use rt_store::{connections, settings};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::connection::{chat_scopes, choose, with_preset};
use crate::request::SAMPLER_PREFIX;

/// What the reply settings and the system prompt are saved as, next to the
/// samplers.
const SHOWN: &[&str] = &[
    "max_tokens",
    "context_length",
    "finish_sentences",
    "finish_sentences_tokens",
    "lore_scan_depth",
    "lore_budget",
    "system_prompt",
    "instruct_format",
    "tool_rounds",
    rt_core::grammar::LIMIT_KEY,
];

/// The values one scope sets.
pub(crate) struct Layer {
    pub from: Scope,
    /// The numbers in a preset's own file. What is stored for the preset wins
    /// over them.
    pub file: bool,
    pub values: Map<String, Value>,
}

/// The layers of `scopes`, which are widest first. Every sampler has its own
/// `sampler.*` key here: older and imported settings keep them in one
/// `samplers` object, which the scope's own `sampler.*` keys win over. `file`
/// holds the numbers of the preset's file.
pub(crate) fn layers(
    c: &Connection,
    uid: i64,
    scopes: &[Scope],
    file: &Map<String, Value>,
) -> rt_store::Result<Vec<Layer>> {
    let mut out = Vec::new();
    for &from in scopes {
        if matches!(from, Scope::Preset(_)) {
            out.push(Layer {
                from,
                file: true,
                values: file.clone(),
            });
        }
        let stored = settings::scope(c, uid, from)?;
        let mut values = Map::new();
        if let Some(Value::Object(m)) = stored.get("samplers").map(|e| &e.value) {
            // One that is null is not set, as with a `sampler.*` key.
            for (name, v) in m.iter().filter(|(_, v)| !v.is_null()) {
                values.insert(format!("{SAMPLER_PREFIX}{name}"), v.clone());
            }
        }
        values.extend(
            stored
                .into_iter()
                .filter(|(k, _)| k != "samplers")
                .map(|(k, e)| (k, e.value)),
        );
        out.push(Layer {
            from,
            file: false,
            values,
        });
    }
    Ok(out)
}

/// The value of `key` that is used, and the layer it comes from.
pub(crate) fn closest<'a>(layers: &'a [Layer], key: &str) -> Option<(&'a Layer, &'a Value)> {
    layers
        .iter()
        .rev()
        .find_map(|l| l.values.get(key).map(|v| (l, v)))
}

/// A value and the scope that sets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Set {
    /// A context size is held to what the backend reports, as in a reply.
    pub value: Value,
    pub from: Scope,
}

/// What applies to a setting around the scope a page edits.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Around {
    /// What is used when that scope sets nothing.
    pub wider: Option<Set>,
    /// What is used instead of anything that scope sets.
    pub closer: Option<Set>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PresetInUse {
    pub id: i64,
    pub name: String,
    /// It has prompt entries, which replace the system prompt and the prompt
    /// order.
    pub has_order: bool,
}

/// The reply settings around one scope, for a chat that sets none itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InUse {
    pub connection: Option<crate::connection::Named>,
    pub preset: Option<PresetInUse>,
    /// The context size when no setting gives one.
    pub context_length: Option<u64>,
    /// By setting. One that nothing around the scope sets is not here.
    pub values: BTreeMap<String, Around>,
}

/// What applies together with `scope` (the user's own settings, a connection
/// or a preset) in a new chat: the connection is the user's default and the
/// preset the one active with it, unless `scope` is one of them.
pub fn in_use(c: &Connection, uid: i64, scope: Scope) -> rt_store::Result<InUse> {
    // A chat has its own wider scopes: its character, group and the like.
    let base = match scope {
        Scope::Chat(id) => chat_scopes(c, uid, id, None)?,
        _ => vec![Scope::User],
    };
    let connection = match scope {
        Scope::Connection(id) => Some(id),
        _ => choose(c, uid, &base, None)?
            .filter(|x| x.available)
            .map(|x| x.id),
    };
    let connection = connection
        .map(|id| connections::get(c, uid, id))
        .transpose()?;
    let (scopes, preset) = match scope {
        Scope::Preset(id) => {
            let mut scopes = vec![Scope::User, scope];
            if let Some(x) = &connection {
                let profile = Scope::Connection(x.id);
                // The profile that picks this preset wins over it.
                let picks = settings::value(c, uid, profile, "preset")?;
                let at = if picks == Some(id.into()) { 2 } else { 1 };
                scopes.insert(at, profile);
            }
            (scopes, Some(rt_store::books::preset(c, uid, id)?))
        }
        _ => with_preset(c, uid, base, connection.as_ref().map(|x| x.id))?,
    };
    let none = Map::new();
    let file = preset.as_ref().map_or(&none, |p| &p.values);
    let layers = layers(c, uid, &scopes, file)?;
    let at = layers
        .iter()
        .position(|l| l.from == scope && !l.file)
        .unwrap_or_default();
    let set = |layers: &[Layer], key: &str| {
        closest(layers, key)
            .filter(|(_, v)| !v.is_null())
            .map(|(l, v)| Set {
                value: match &connection {
                    // A reply holds it to what the backend can take.
                    Some(x) if key == "context_length" => {
                        let req = json!({"settings": {"context_length": v}});
                        crate::prompt::context_length(&req, &x.caps).into()
                    }
                    _ => v.clone(),
                },
                from: l.from,
            })
    };
    let mut values = BTreeMap::new();
    for key in layers.iter().flat_map(|l| l.values.keys()) {
        if !(key.starts_with(SAMPLER_PREFIX) || SHOWN.contains(&key.as_str())) {
            continue;
        }
        let around = Around {
            wider: set(&layers[..at], key),
            closer: set(&layers[at + 1..], key),
        };
        if around.wider.is_some() || around.closer.is_some() {
            values.insert(key.clone(), around);
        }
    }
    Ok(InUse {
        context_length: connection
            .as_ref()
            .map(|x| crate::prompt::context_length(&Value::Null, &x.caps)),
        connection: connection.map(|x| crate::connection::Named {
            id: x.id,
            name: x.name,
        }),
        preset: preset.map(|p| PresetInUse {
            id: p.id,
            name: p.name,
            has_order: p.has_order,
        }),
        values,
    })
}
