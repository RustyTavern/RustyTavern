// SPDX-License-Identifier: AGPL-3.0-or-later

//! What changed between two versions of a card (LIB-11), and taking an
//! update while keeping some of your own fields.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::card::{CardError, CardJson, Spec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldChange {
    pub field: String,
    pub change: Change,
}

/// `""`, `[]`, `{}` and `null` mean "not set": cards from different tools
/// differ in which one they write, and that is not a change.
fn is_empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        _ => false,
    }
}

/// The card fields that differ, in the new card's field order, then the
/// ones it dropped.
pub fn diff_fields(old: &Map<String, Value>, new: &Map<String, Value>) -> Vec<FieldChange> {
    let mut out = Vec::new();
    let mut push = |field: &str, change| {
        out.push(FieldChange {
            field: field.to_string(),
            change,
        })
    };
    for (k, v) in new {
        let before = old.get(k);
        match (is_empty(before), is_empty(Some(v))) {
            (true, false) => push(k, Change::Added),
            (false, true) => push(k, Change::Removed),
            (false, false) if before != Some(v) => push(k, Change::Changed),
            _ => {}
        }
    }
    for (k, v) in old {
        if !new.contains_key(k) && !is_empty(Some(v)) {
            push(k, Change::Removed);
        }
    }
    out
}

/// `theirs` with the fields named in `keep` taken from `mine` (or removed
/// when `mine` does not set them). With nothing to keep, `theirs` comes
/// back byte for byte.
pub fn merge_keeping(
    theirs: &CardJson,
    mine: &CardJson,
    keep: &[String],
) -> Result<CardJson, CardError> {
    if keep.is_empty() {
        return Ok(theirs.clone());
    }
    let mut value = theirs.value().clone();
    let fields = match theirs.spec() {
        Spec::V1 => value.as_object_mut(),
        _ => value.get_mut("data").and_then(Value::as_object_mut),
    }
    .expect("checked when parsed");
    for k in keep {
        match mine.fields().get(k) {
            Some(v) => {
                fields.insert(k.clone(), v.clone());
            }
            None => {
                fields.remove(k);
            }
        }
    }
    CardJson::from_value(value)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn card(data: Value) -> CardJson {
        CardJson::parse(
            json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": data})
                .to_string()
                .into_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn lists_changed_added_and_removed_fields() {
        let a = card(
            json!({"name": "A", "description": "old", "scenario": "s", "tags": [], "creator_notes": ""}),
        );
        let b = card(
            json!({"name": "A", "description": "new", "first_mes": "hi", "tags": [], "creator_notes": null}),
        );
        let d = diff_fields(a.fields(), b.fields());
        assert_eq!(
            d,
            vec![
                FieldChange {
                    field: "description".into(),
                    change: Change::Changed
                },
                FieldChange {
                    field: "first_mes".into(),
                    change: Change::Added
                },
                FieldChange {
                    field: "scenario".into(),
                    change: Change::Removed
                },
            ]
        );
        assert!(diff_fields(a.fields(), a.fields()).is_empty());
    }

    #[test]
    fn merging_keeps_the_named_fields_from_mine() {
        let theirs = card(json!({"name": "A", "description": "theirs", "scenario": "theirs"}));
        let mine = card(json!({"name": "A", "description": "mine"}));
        let m = merge_keeping(&theirs, &mine, &["description".into(), "scenario".into()]).unwrap();
        assert_eq!(m.str_field("description"), Some("mine"));
        assert_eq!(m.str_field("scenario"), None);
        let same = merge_keeping(&theirs, &mine, &[]).unwrap();
        assert_eq!(same.raw(), theirs.raw());
    }
}
