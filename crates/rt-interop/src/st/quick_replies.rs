// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern Quick Reply sets (UI-07).
//!
//! A set is one JSON file in `QuickReplies/`. Each entry becomes one
//! quick-reply button, saved as its own settings key so two tabs editing
//! different buttons never overwrite each other. Entries are kept as
//! written: an entry that is an STscript is stored with its text and its
//! SillyTavern flags, and the client runs it only when every command in it
//! is one of the built-in commands. Nothing here runs anything, and the
//! "run on startup" style flags are recorded but never acted on.

use std::path::Path;

use rt_core::settings::{self as core, Scope};
use rt_store::rusqlite::Connection;
use rt_store::{Durability, Store, settings};
use serde_json::{Map, Value, json};

use super::{ImportError, Report, Skipped, StFolder};

/// Settings keys of quick replies start with this.
pub const KEY_PREFIX: &str = "quick_reply.";

/// Most entries taken from one set, so a broken file cannot flood a scope.
pub const MAX_ENTRIES: usize = 500;

const MAX_LABEL_CHARS: usize = 60;

/// SillyTavern's "run this by itself" switches. Kept for the record only.
const AUTO_FLAGS: &[&str] = &[
    "executeOnStartup",
    "executeOnUser",
    "executeOnAi",
    "executeOnChatChange",
    "executeOnGroupMemberDraft",
    "executeOnNewChat",
    "executeBeforeGeneration",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEntry {
    /// Stable part of the settings key, from the set name and the entry id.
    pub id: String,
    pub label: String,
    pub title: String,
    pub text: String,
    /// False when the set only puts the text in the input box.
    pub send: bool,
    pub hidden: bool,
    /// SillyTavern fields with no equivalent here, kept as they were.
    pub st: Map<String, Value>,
}

impl ParsedEntry {
    /// The entry starts with a slash command.
    pub fn is_command(&self) -> bool {
        self.text.trim_start().starts_with('/')
    }

    /// The value stored under `quick_reply.<id>`.
    pub fn value(&self, set: &str, order: i64) -> Value {
        let mut v = json!({
            "label": self.label,
            "text": self.text,
            "order": order,
            "send": self.send,
            "origin": "st",
            "set": set,
        });
        if !self.title.is_empty() {
            v["title"] = json!(self.title);
        }
        if self.hidden {
            v["hidden"] = json!(true);
        }
        if !self.st.is_empty() {
            v["st"] = Value::Object(self.st.clone());
        }
        v
    }

    pub fn key(&self) -> String {
        format!("{KEY_PREFIX}{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSet {
    pub name: String,
    pub entries: Vec<ParsedEntry>,
    /// Entries left out, with the reason.
    pub skipped: Vec<String>,
}

fn text_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

fn truthy(v: Option<&Value>) -> bool {
    v.and_then(Value::as_bool).unwrap_or(false)
}

fn short(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default().trim();
    if line.chars().count() <= MAX_LABEL_CHARS {
        line.to_string()
    } else {
        let cut: String = line.chars().take(MAX_LABEL_CHARS - 1).collect();
        format!("{cut}…")
    }
}

/// Reads one Quick Reply set: the current format (`qrList`) or the older
/// slot list (`quickReplySlots`). `fallback_name` names a set that has no
/// name of its own, usually the file name.
pub fn parse_set(value: &Value, fallback_name: &str) -> Result<ParsedSet, String> {
    let obj = value
        .as_object()
        .ok_or("a Quick Reply set is a JSON object")?;
    let (list, legacy) = match (obj.get("qrList"), obj.get("quickReplySlots")) {
        (Some(Value::Array(l)), _) => (l, false),
        (_, Some(Value::Array(l))) => (l, true),
        _ => {
            return Err(
                "this file has no `qrList`; export the set from SillyTavern's Quick Reply editor"
                    .into(),
            );
        }
    };
    let name = match text_of(obj.get("name")).trim() {
        "" => fallback_name.trim().to_string(),
        n => n.to_string(),
    };
    let name = if name.is_empty() {
        "Quick replies".to_string()
    } else {
        name
    };
    let set_hash = blake3::hash(name.as_bytes()).to_hex();
    let set_send = !truthy(obj.get("disableSend"));

    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    for (index, item) in list.iter().enumerate() {
        if entries.len() >= MAX_ENTRIES {
            skipped.push(format!(
                "entries after the first {MAX_ENTRIES} were left out"
            ));
            break;
        }
        let Some(e) = item.as_object() else {
            skipped.push(format!("entry {} is not an object", index + 1));
            continue;
        };
        let text = text_of(e.get(if legacy { "mes" } else { "message" }));
        let label = text_of(e.get("label"));
        let title = text_of(e.get("title"));
        if text.trim().is_empty() {
            if !label.trim().is_empty() {
                skipped.push(format!("\"{}\" has no text", short(&label)));
            }
            continue;
        }
        let label = [label.as_str(), title.as_str(), text.as_str()]
            .into_iter()
            .map(short)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        // The set's own id when it has one, so a second import of an edited
        // file lands on the same buttons; the position otherwise.
        let st_id = e
            .get("id")
            .and_then(Value::as_i64)
            .map_or_else(|| format!("n{index}"), |id| id.to_string());
        let mut st = Map::new();
        for flag in AUTO_FLAGS {
            if truthy(e.get(*flag)) {
                st.insert((*flag).to_string(), Value::Bool(true));
            }
        }
        if let Some(a) = e.get("automationId").and_then(Value::as_str)
            && !a.is_empty()
        {
            st.insert("automationId".into(), json!(a));
        }
        if let Some(Value::Array(c)) = e.get("contextList")
            && !c.is_empty()
        {
            st.insert("contextList".into(), Value::Array(c.clone()));
        }
        entries.push(ParsedEntry {
            id: format!("st-{}-{st_id}", &set_hash[..8]),
            label,
            title: if legacy { String::new() } else { title },
            text,
            send: set_send,
            hidden: truthy(e.get("isHidden"))
                || (legacy && e.get("enabled") == Some(&json!(false))),
            st,
        });
    }
    Ok(ParsedSet {
        name,
        entries,
        skipped,
    })
}

/// What storing a set did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Stored {
    pub imported: usize,
    /// Already there from an earlier import; left as they are, so edits made
    /// since are never overwritten.
    pub unchanged: usize,
    /// Imported entries that start with a slash command.
    pub commands: usize,
}

/// Adds a set's entries to one settings scope as new keys, after the
/// buttons already there. Call inside a write transaction.
pub fn store_set(
    conn: &Connection,
    user_id: i64,
    scope: Scope,
    set: &ParsedSet,
) -> rt_store::Result<Stored> {
    let existing = settings::scope(conn, user_id, scope)?;
    let mut order = existing
        .iter()
        .filter(|(k, _)| k.starts_with(KEY_PREFIX))
        .filter_map(|(_, e)| e.value.get("order").and_then(Value::as_i64))
        .max()
        .map_or(0, |m| m + 1);
    let mut out = Stored::default();
    for entry in &set.entries {
        let key = entry.key();
        debug_assert!(core::valid_key(&key));
        if existing.contains_key(&key) {
            out.unchanged += 1;
            continue;
        }
        settings::set(
            conn,
            user_id,
            scope,
            &key,
            Some(&entry.value(&set.name, order)),
            0,
        )?;
        order += 1;
        out.imported += 1;
        if entry.is_command() {
            out.commands += 1;
        }
    }
    Ok(out)
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Imports every set in `QuickReplies/` as global quick replies.
pub async fn import_quick_replies(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let dir = folder.root().join("QuickReplies");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    for path in files {
        let rel = format!(
            "QuickReplies/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let mut skip = |reason: String| {
            report.skipped.push(Skipped {
                path: rel.clone(),
                reason,
            });
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                skip(format!("could not be read: {e}"));
                continue;
            }
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                skip(format!("not valid JSON: {e}"));
                continue;
            }
        };
        let set = match parse_set(&value, &stem(&path)) {
            Ok(s) => s,
            Err(e) => {
                skip(e);
                continue;
            }
        };
        let stored = store
            .write(Durability::Full, {
                let set = set.clone();
                move |tx| store_set(tx, user_id, Scope::User, &set)
            })
            .await?;
        report.quick_replies.imported += stored.imported;
        report.quick_replies.unchanged += stored.unchanged;
        report.quick_reply_commands += stored.commands;
        for reason in set.skipped {
            report.notes.push(Skipped {
                path: rel.clone(),
                reason,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> Value {
        json!({
            "version": 2,
            "name": "Scene tools",
            "disableSend": false,
            "qrList": [
                {"id": 1, "label": "Wave", "title": "Say hello", "message": "*waves*"},
                {"id": 2, "label": "", "title": "", "message": "/continue"},
                {"id": 5, "label": "Roll", "message": "/setvar key=hp {{roll:d20}} | /echo {{getvar::hp}}",
                 "executeOnStartup": true, "automationId": "dice", "contextList": [{"set": "Other"}]},
                {"id": 6, "label": "Empty", "message": "  "},
                {"id": 7, "label": "Secret", "message": "psst", "isHidden": true},
                "junk"
            ]
        })
    }

    #[test]
    fn reads_a_set_and_keeps_every_entry_with_text() {
        let s = parse_set(&set(), "file").unwrap();
        assert_eq!(s.name, "Scene tools");
        assert_eq!(s.entries.len(), 4);
        assert_eq!(s.skipped.len(), 2);
        let [wave, cont, roll, secret] = &s.entries[..] else {
            panic!()
        };
        assert_eq!(
            (wave.label.as_str(), wave.title.as_str()),
            ("Wave", "Say hello")
        );
        assert!(!wave.is_command() && wave.send);
        // No label or title: the text names the button.
        assert_eq!(cont.label, "/continue");
        assert!(cont.is_command());
        // Scripts are kept whole, with the flags SillyTavern had on them.
        assert!(roll.text.contains("{{getvar::hp}}"));
        assert_eq!(roll.st["executeOnStartup"], json!(true));
        assert_eq!(roll.st["automationId"], json!("dice"));
        assert!(roll.st.contains_key("contextList"));
        assert!(secret.hidden);
        assert!(core::valid_key(&roll.key()));
        assert!(roll.key().ends_with("-5"));
    }

    #[test]
    fn keys_are_stable_per_set_name_and_entry_id() {
        let a = parse_set(&set(), "x").unwrap();
        let b = parse_set(&set(), "y").unwrap();
        assert_eq!(a.entries[0].key(), b.entries[0].key());
        let mut other = set();
        other["name"] = json!("Other set");
        let c = parse_set(&other, "x").unwrap();
        assert_ne!(a.entries[0].key(), c.entries[0].key());
    }

    #[test]
    fn value_carries_order_set_and_origin() {
        let s = parse_set(&set(), "file").unwrap();
        let v = s.entries[2].value(&s.name, 7);
        assert_eq!(v["order"], 7);
        assert_eq!(v["origin"], "st");
        assert_eq!(v["set"], "Scene tools");
        assert_eq!(v["st"]["executeOnStartup"], true);
        assert!(s.entries[0].value(&s.name, 0).get("st").is_none());
    }

    #[test]
    fn insert_only_sets_and_old_slot_lists() {
        let v = json!({"name": "Notes", "disableSend": true, "qrList": [{"id": 1, "label": "a", "message": "b"}]});
        assert!(!parse_set(&v, "f").unwrap().entries[0].send);

        let old = json!({"quickReplySlots": [
            {"mes": "Hello there", "label": "Hi", "enabled": true},
            {"mes": "", "label": "", "enabled": true},
            {"mes": "Bye", "label": "", "enabled": false}
        ]});
        let s = parse_set(&old, "Default").unwrap();
        assert_eq!(s.name, "Default");
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[1].label, "Bye");
        assert!(s.entries[1].hidden);
        assert!(s.entries[0].key().ends_with("-n0"));
    }

    #[test]
    fn other_json_is_refused_with_a_reason() {
        assert!(parse_set(&json!([1, 2]), "f").is_err());
        let e = parse_set(&json!({"name": "x"}), "f").unwrap_err();
        assert!(e.contains("qrList"));
    }

    #[test]
    fn long_labels_are_cut() {
        let v = json!({"qrList": [{"id": 1, "label": "", "message": "x".repeat(300)}]});
        let s = parse_set(&v, "f").unwrap();
        assert_eq!(s.entries[0].label.chars().count(), MAX_LABEL_CHARS);
        assert_eq!(s.entries[0].text.len(), 300);
    }
}
