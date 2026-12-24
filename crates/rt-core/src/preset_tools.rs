// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool entries of a preset (PRM-16). Each is an entry of the preset's
//! `prompts` list with a [`FIELD`] object, so it is ordered, switched and
//! edited like any other, and a program that does not know the field sees an
//! entry without text.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Where an entry keeps its tool.
pub const FIELD: &str = "rustytavern_tool";
/// The most entries of one preset that are used.
pub const MAX_ENTRIES: usize = 32;
/// The character id SillyTavern keeps the order for every character under.
const EVERY_CHARACTER: i64 = 100_001;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A tool the model can call. The answer is `result`.
    Declare,
    /// A call that was already answered with `result` when the reply
    /// starts. The model can call it again for the same answer.
    State,
    /// A call every reply starts with, as if the model had made it.
    Call,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolEntry {
    #[serde(rename = "type")]
    pub kind: EntryKind,
    pub tool: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// JSON Schema of the arguments.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub parameters: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub arguments: Map<String, Value>,
    /// May hold macros.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub result: String,
    /// The entry's own name, for people. Read from the entry around it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl ToolEntry {
    /// The parameters as every service takes them: an object schema.
    pub fn schema(&self) -> Value {
        let mut p = self.parameters.clone();
        p.entry("type").or_insert_with(|| "object".into());
        p.entry("properties")
            .or_insert_with(|| Value::Object(Map::new()));
        Value::Object(p)
    }
}

/// Whether services accept `name` as a tool's name.
fn name_ok(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Reads the tool of one prompt entry; `None` when it has none.
pub fn read(entry: &Value) -> Option<Result<ToolEntry, String>> {
    let raw = entry.get(FIELD)?;
    Some(
        serde_json::from_value::<ToolEntry>(raw.clone())
            .map_err(|e| format!("this tool entry cannot be read: {e}"))
            .and_then(|mut t| {
                if !name_ok(&t.tool) {
                    return Err(format!(
                        "{:?} cannot be a tool's name; use 1 to 64 letters, digits, _ or -",
                        t.tool
                    ));
                }
                if t.parameters.get("type").is_some_and(|v| v != "object") {
                    return Err("the parameters must be a JSON Schema of type object".into());
                }
                t.label = entry
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&t.tool)
                    .to_string();
                Ok(t)
            }),
    )
}

/// The tool entries of a preset's document that are switched on, in order.
/// One that cannot be read is left out.
pub fn active(doc: &Value) -> Vec<ToolEntry> {
    let Some(prompts) = doc.get("prompts").and_then(Value::as_array) else {
        return Vec::new();
    };
    let id = |v: &Value| {
        v.get("identifier")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let lists = doc.get("prompt_order").and_then(Value::as_array);
    let order = lists
        .and_then(|l| {
            l.iter()
                .find(|o| o.get("character_id").and_then(Value::as_i64) == Some(EVERY_CHARACTER))
                .or_else(|| l.first())
        })
        .and_then(|o| o.get("order"))
        .and_then(Value::as_array);
    let on: Vec<String> = match order {
        Some(list) => list
            .iter()
            .filter(|o| o.get("enabled") != Some(&Value::Bool(false)))
            .filter_map(id)
            .collect(),
        None => prompts.iter().filter_map(id).collect(),
    };
    on.iter()
        .filter_map(|i| prompts.iter().find(|p| id(p).as_ref() == Some(i)))
        .filter_map(|p| read(p)?.ok())
        .take(MAX_ENTRIES)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(id: &str, tool: Value) -> Value {
        json!({ "identifier": id, "name": id.to_uppercase(), FIELD: tool })
    }

    #[test]
    fn entries_follow_the_order_and_their_switch() {
        let prompts = json!([
            entry("a", json!({"type": "declare", "tool": "look"})),
            { "identifier": "text", "content": "Hi" },
            entry("b", json!({"type": "state", "tool": "world", "result": "Rain."})),
            entry("bad", json!({"type": "state", "tool": "no spaces"})),
            entry("c", json!({"type": "call", "tool": "look", "arguments": {"at": "door"}})),
        ]);
        let names =
            |doc: Value| -> Vec<String> { active(&doc).into_iter().map(|t| t.label).collect() };
        assert_eq!(names(json!({ "prompts": prompts })), ["A", "B", "C"]);
        let order = |list: Value| {
            json!({ "prompts": prompts, "prompt_order": [
                { "character_id": 5, "order": [] },
                { "character_id": 100001, "order": list },
            ]})
        };
        let on = |i: &str| json!({ "identifier": i, "enabled": true });
        let off = json!({ "identifier": "b", "enabled": false });
        assert_eq!(names(order(json!([on("c"), off, on("a")]))), ["C", "A"]);
        assert!(names(json!({})).is_empty());
    }

    #[test]
    fn what_cannot_be_sent_is_refused() {
        for bad in [
            json!({"type": "declare", "tool": ""}),
            json!({"type": "declare", "tool": "a b"}),
            json!({"type": "declare", "tool": "a".repeat(65)}),
            json!({"type": "run", "tool": "a"}),
            json!({"type": "call", "tool": "a", "arguments": [1]}),
            json!({"type": "declare", "tool": "a", "parameters": {"type": "string"}}),
        ] {
            assert!(read(&entry("x", bad.clone())).unwrap().is_err(), "{bad}");
        }
        assert!(read(&json!({"identifier": "x"})).is_none());
        let t = read(&entry("x", json!({"type": "declare", "tool": "a"})))
            .unwrap()
            .unwrap();
        assert_eq!(t.schema(), json!({"type": "object", "properties": {}}));
    }
}
