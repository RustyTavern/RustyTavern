// SPDX-License-Identifier: AGPL-3.0-or-later

//! The order of the prompt's parts, as the user sets it (PRM-18). The value
//! of the setting [`KEY`] is a list of `{"part": "summary", "on": true}`.
//! Building the prompt from it is up to `rt-engine` and `rt-prompt`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The setting that holds the order.
pub const KEY: &str = "prompt_parts_order";

/// The setting that keeps automatic summaries going while the summary is
/// switched off in the order. They pause unless it is `true`.
pub const KEEP_SUMMARIES: &str = "summary_auto_when_off";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    WorldInfoBefore,
    SystemPrompt,
    Description,
    Personality,
    Scenario,
    Persona,
    Members,
    WorldInfoAfter,
    Examples,
    Memories,
    Summary,
    History,
    PostHistory,
}

/// The built-in order. A part added later goes where it belongs in here, so
/// that lists saved before it get it in the right place.
pub const PARTS: [Part; 13] = [
    Part::WorldInfoBefore,
    Part::SystemPrompt,
    Part::Description,
    Part::Personality,
    Part::Scenario,
    Part::Persona,
    Part::Members,
    Part::WorldInfoAfter,
    Part::Examples,
    Part::Memories,
    Part::Summary,
    Part::History,
    Part::PostHistory,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub part: Part,
    pub on: bool,
}

/// Every part once, in the order to send them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartsOrder(Vec<Row>);

impl PartsOrder {
    /// Reads a stored value; `None` when it is no list, which counts as no
    /// order. Names it does not know and repeats are skipped. A part that is
    /// missing is on and goes after the one it follows in [`PARTS`].
    pub fn read(value: &Value) -> Option<PartsOrder> {
        let mut rows: Vec<Row> = Vec::with_capacity(PARTS.len());
        for item in value.as_array()? {
            let part = item.get("part").and_then(|p| Part::deserialize(p).ok());
            let Some(part) = part.filter(|p| rows.iter().all(|r| r.part != *p)) else {
                continue;
            };
            let on = item.get("on") != Some(&Value::Bool(false));
            rows.push(Row { part, on });
        }
        let mut at = 0;
        for part in PARTS {
            at = match rows.iter().position(|r| r.part == part) {
                Some(i) => i + 1,
                None => {
                    rows.insert(at, Row { part, on: true });
                    at + 1
                }
            };
        }
        Some(PartsOrder(rows))
    }

    pub fn is_on(&self, part: Part) -> bool {
        self.0.iter().any(|r| r.part == part && r.on)
    }

    pub fn rows(&self) -> &[Row] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parts(v: &Value) -> Vec<Part> {
        let order = PartsOrder::read(v).unwrap();
        order.0.iter().map(|r| r.part).collect()
    }

    #[test]
    fn an_empty_list_is_the_built_in_order_and_anything_else_is_none() {
        assert_eq!(parts(&json!([])), PARTS);
        for v in [json!(null), json!({"part": "summary"}), json!("summary")] {
            assert_eq!(PartsOrder::read(&v), None, "{v}");
        }
    }

    #[test]
    fn a_whole_list_is_kept_as_it_is() {
        let mut rows: Vec<Row> = PARTS.map(|part| Row { part, on: true }).into();
        rows.reverse();
        rows[2].on = false;
        let order = PartsOrder::read(&json!(rows)).unwrap();
        assert_eq!(order.0, rows);
        assert!(!order.is_on(rows[2].part) && order.is_on(rows[3].part));
        assert_eq!(order.rows().len(), PARTS.len());
    }

    #[test]
    fn unknown_and_repeated_names_are_skipped() {
        let v = json!([
            {"part": "summary", "on": false}, {"part": "moon", "on": true}, "history",
            {"part": "summary", "on": true}, {"on": true}, {"part": 3},
        ]);
        let order = PartsOrder::read(&v).unwrap();
        assert_eq!(order.0.len(), PARTS.len());
        assert!(!order.is_on(Part::Summary), "the first one counts");
    }

    #[test]
    fn a_missing_part_goes_after_the_one_it_follows() {
        // Saved before there were rows for memories and World Info, with the
        // examples last and the history first.
        let names = [
            "history",
            "system_prompt",
            "description",
            "personality",
            "scenario",
            "persona",
            "members",
            "summary",
            "post_history",
            "examples",
        ];
        let v: Value = names
            .iter()
            .map(|p| json!({"part": p, "on": false}))
            .collect();
        use Part::*;
        assert_eq!(
            parts(&v),
            [
                WorldInfoBefore,
                History,
                SystemPrompt,
                Description,
                Personality,
                Scenario,
                Persona,
                Members,
                WorldInfoAfter,
                Summary,
                PostHistory,
                Examples,
                Memories,
            ]
        );
        let order = PartsOrder::read(&v).unwrap();
        for part in PARTS {
            let added = [WorldInfoBefore, WorldInfoAfter, Memories].contains(&part);
            assert_eq!(order.is_on(part), added, "{part:?}");
        }
    }
}
