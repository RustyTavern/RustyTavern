// SPDX-License-Identifier: AGPL-3.0-or-later

//! Preset documents (PRM-06).
//!
//! A preset imported from SillyTavern is kept as its JSON document so it
//! exports unchanged. Edits address one key of that document at a time, so
//! two tabs that change different fields of one preset never overwrite each
//! other (ARCHITECTURE.md 6.4):
//!
//! - `<field>`: a top-level field, for example `temp` or `input_sequence`.
//! - `prompts/<identifier>`: one entry of a chat completion preset's
//!   `prompts` list.
//! - `layout/<name>`: RustyTavern's own layout for the preset (for example
//!   the sections prompt entries are grouped into). It is stored apart from
//!   the document and never exported.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

/// Where an edit lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetKey<'a> {
    Field(&'a str),
    Prompt(&'a str),
    Layout(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PresetKeyError {
    #[error(
        "preset key {0:?} is not valid; use a field name, prompts/<identifier> or layout/<name>"
    )]
    BadKey(String),
    #[error("the prompt entry for {0:?} must be an object whose identifier is {0:?}")]
    BadPrompt(String),
    #[error("{0}")]
    BadTool(String),
}

/// Reads an edit key.
pub fn parse_key(key: &str) -> Result<PresetKey<'_>, PresetKeyError> {
    let bad = || PresetKeyError::BadKey(key.to_string());
    if key.is_empty() || key.len() > 200 || key.chars().any(char::is_control) {
        return Err(bad());
    }
    let named = |rest: &'_ str| (!rest.is_empty()).then_some(());
    if let Some(rest) = key.strip_prefix("prompts/") {
        named(rest).ok_or_else(bad)?;
        return Ok(PresetKey::Prompt(rest));
    }
    if let Some(rest) = key.strip_prefix("layout/") {
        named(rest).ok_or_else(bad)?;
        return Ok(PresetKey::Layout(rest));
    }
    // The prompt list is edited one entry at a time, never whole.
    if key.contains('/') || key == "prompts" {
        return Err(bad());
    }
    Ok(PresetKey::Field(key))
}

/// The current value at a key, `Null` when it is not set.
pub fn get(doc: &Map<String, Value>, layout: &Map<String, Value>, key: PresetKey<'_>) -> Value {
    match key {
        PresetKey::Field(f) => doc.get(f).cloned().unwrap_or(Value::Null),
        PresetKey::Layout(f) => layout.get(f).cloned().unwrap_or(Value::Null),
        PresetKey::Prompt(id) => prompts(doc)
            .and_then(|list| list.iter().find(|p| identifier(p) == Some(id)))
            .cloned()
            .unwrap_or(Value::Null),
    }
}

/// Writes one key. `Null` removes it. A new prompt entry goes at the end of
/// the list; where it shows is up to `prompt_order`.
pub fn set(
    doc: &mut Map<String, Value>,
    layout: &mut Map<String, Value>,
    key: PresetKey<'_>,
    value: Value,
) -> Result<(), PresetKeyError> {
    let put = |map: &mut Map<String, Value>, f: &str, value: Value| {
        if value.is_null() {
            map.shift_remove(f);
        } else {
            map.insert(f.to_string(), value);
        }
    };
    match key {
        PresetKey::Field(f) => put(doc, f, value),
        PresetKey::Layout(f) => put(layout, f, value),
        PresetKey::Prompt(id) => {
            if !value.is_null() && identifier(&value) != Some(id) {
                return Err(PresetKeyError::BadPrompt(id.to_string()));
            }
            if let Some(Err(e)) = crate::preset_tools::read(&value) {
                return Err(PresetKeyError::BadTool(e));
            }
            let list = doc
                .entry("prompts")
                .or_insert_with(|| Value::Array(Vec::new()));
            if !list.is_array() {
                *list = Value::Array(Vec::new());
            }
            let Value::Array(list) = list else {
                unreachable!()
            };
            let at = list.iter().position(|p| identifier(p) == Some(id));
            match (at, value.is_null()) {
                (Some(i), true) => {
                    list.remove(i);
                }
                (Some(i), false) => list[i] = value,
                (None, true) => {}
                (None, false) => list.push(value),
            }
        }
    }
    Ok(())
}

/// The character id SillyTavern keeps the order for every character under.
const EVERY_CHARACTER: i64 = 100_001;

/// The prompt order in use: each entry's identifier once and whether it is
/// on. A document without an order lists its prompts as they are, all on.
pub fn prompt_order(doc: &Value) -> Vec<(&str, bool)> {
    let lists = doc.get("prompt_order").and_then(Value::as_array);
    let order = lists
        .and_then(|l| {
            l.iter()
                .find(|o| o.get("character_id").and_then(Value::as_i64) == Some(EVERY_CHARACTER))
                .or_else(|| l.first())
        })
        .and_then(|o| o.get("order"))
        .and_then(Value::as_array)
        .or_else(|| doc.get("prompts").and_then(Value::as_array));
    let mut seen = HashSet::new();
    order
        .into_iter()
        .flatten()
        .filter_map(|o| {
            Some((
                identifier(o)?,
                o.get("enabled") != Some(&Value::Bool(false)),
            ))
        })
        .filter(|(id, _)| seen.insert(*id))
        .collect()
}

/// The entries of the `prompts` list by identifier.
pub fn prompts_by_id(doc: &Value) -> HashMap<&str, &Value> {
    let mut out = HashMap::new();
    let list = doc.get("prompts").and_then(Value::as_array);
    for p in list.into_iter().flatten() {
        if let Some(id) = identifier(p) {
            out.entry(id).or_insert(p);
        }
    }
    out
}

fn prompts(doc: &Map<String, Value>) -> Option<&Vec<Value>> {
    doc.get("prompts").and_then(Value::as_array)
}

fn identifier(p: &Value) -> Option<&str> {
    p.get("identifier").and_then(Value::as_str)
}

/// The preset kinds a SillyTavern file can be, named as the importer names
/// the folders they come from.
pub const KINDS: &[&str] = &[
    "chat_completion",
    "text_completion",
    "instruct",
    "context",
    "system_prompt",
    "reasoning",
];

/// What kind of SillyTavern preset a document is, from the fields only that
/// kind has. `None` when it looks like none of them.
pub fn detect_kind(v: &Value) -> Option<&'static str> {
    let o = v.as_object()?;
    let has = |k: &str| o.contains_key(k);
    if has("prompts") || has("prompt_order") || has("chat_completion_source") {
        Some("chat_completion")
    } else if has("input_sequence") || has("output_sequence") {
        Some("instruct")
    } else if has("story_string") {
        Some("context")
    } else if has("temp") || has("rep_pen") || has("genamt") || has("top_p") {
        Some("text_completion")
    } else if has("prefix") && has("suffix") && has("separator") {
        Some("reasoning")
    } else if has("content") && has("name") {
        Some("system_prompt")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn keys() {
        assert_eq!(parse_key("temp"), Ok(PresetKey::Field("temp")));
        assert_eq!(
            parse_key("prompts/chatHistory"),
            Ok(PresetKey::Prompt("chatHistory"))
        );
        assert_eq!(
            parse_key("layout/prompt_sections"),
            Ok(PresetKey::Layout("prompt_sections"))
        );
        for bad in ["", "prompts", "prompts/", "layout/", "a/b", "x\ny"] {
            assert!(parse_key(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn fields_set_and_remove_in_place() {
        let mut doc = obj(json!({"a": 1, "b": 2, "c": 3}));
        let mut layout = Map::new();
        set(&mut doc, &mut layout, PresetKey::Field("b"), json!(5)).unwrap();
        assert_eq!(Value::Object(doc.clone()), json!({"a": 1, "b": 5, "c": 3}));
        // Field order is kept, so an export diff shows only what changed.
        assert_eq!(doc.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
        set(&mut doc, &mut layout, PresetKey::Field("b"), Value::Null).unwrap();
        assert_eq!(Value::Object(doc), json!({"a": 1, "c": 3}));
    }

    #[test]
    fn prompt_entries_by_identifier() {
        let mut doc = obj(json!({"prompts": [
            {"identifier": "main", "content": "A"},
            {"identifier": "jb", "content": "B"}
        ]}));
        let mut layout = Map::new();
        let jb = PresetKey::Prompt("jb");
        set(
            &mut doc,
            &mut layout,
            jb,
            json!({"identifier": "jb", "content": "C"}),
        )
        .unwrap();
        assert_eq!(get(&doc, &layout, jb)["content"], "C");
        assert_eq!(
            get(&doc, &layout, PresetKey::Prompt("main"))["content"],
            "A"
        );
        assert!(set(&mut doc, &mut layout, jb, json!({"identifier": "other"})).is_err());
        set(&mut doc, &mut layout, jb, Value::Null).unwrap();
        assert_eq!(doc["prompts"].as_array().unwrap().len(), 1);
        set(
            &mut doc,
            &mut layout,
            PresetKey::Prompt("new"),
            json!({"identifier": "new"}),
        )
        .unwrap();
        assert_eq!(doc["prompts"][1]["identifier"], "new");
    }

    #[test]
    fn layout_is_apart_from_the_document() {
        let mut doc = obj(json!({"a": 1}));
        let mut layout = Map::new();
        let k = PresetKey::Layout("prompt_sections");
        set(&mut doc, &mut layout, k, json!([{"name": "S"}])).unwrap();
        assert_eq!(Value::Object(doc), json!({"a": 1}));
        assert_eq!(layout["prompt_sections"][0]["name"], "S");
    }

    #[test]
    fn kinds() {
        let k = |v: Value| detect_kind(&v);
        assert_eq!(
            k(json!({"prompts": [], "prompt_order": []})),
            Some("chat_completion")
        );
        assert_eq!(
            k(json!({"input_sequence": "", "output_sequence": ""})),
            Some("instruct")
        );
        assert_eq!(k(json!({"story_string": "x"})), Some("context"));
        assert_eq!(
            k(json!({"temp": 0.7, "rep_pen": 1.1})),
            Some("text_completion")
        );
        assert_eq!(
            k(json!({"prefix": "<think>", "suffix": "</think>", "separator": ""})),
            Some("reasoning")
        );
        assert_eq!(
            k(json!({"name": "N", "content": "C"})),
            Some("system_prompt")
        );
        assert_eq!(k(json!({"entries": {}})), None);
        assert_eq!(k(json!([1])), None);
    }
}
