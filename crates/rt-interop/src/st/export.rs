// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat export (OPS-03): SillyTavern's JSONL chat file, and RustyTavern's
//! own JSON. Pure: the caller gathers the chat, this only writes it. Only
//! the current branch is written; other branches stay in RustyTavern.

use rt_core::names;
use rt_core::tracker::Field;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq)]
pub struct ExportPart {
    /// `text`, `reasoning`, `image`, `tool_call` or `tool_result`.
    pub kind: String,
    pub content: String,
}

/// What a chat's trackers held after a swipe.
#[derive(Debug, Clone, PartialEq)]
pub struct SwipeStates {
    pub swipe: usize,
    /// By the names of the tracker and its fields.
    pub values: Map<String, Value>,
    /// The trackers whose state only a person wrote, before a model read
    /// the message.
    pub by_hand: Vec<String>,
    /// The trackers whose model read the swipe before its text changed, with
    /// what the model wrote then.
    pub outdated: Map<String, Value>,
    /// The trackers whose values a person changed after a model read the
    /// swipe as it is, with what the model wrote.
    pub changed: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportMessage {
    /// `user`, `character`, `narrator` or `system`.
    pub author_kind: String,
    pub name: String,
    pub created_at: i64,
    pub hidden: bool,
    /// Every swipe, each as its parts.
    pub swipes: Vec<Vec<ExportPart>>,
    pub active_swipe: usize,
    /// Swipes without any are left out.
    pub trackers: Vec<SwipeStates>,
    /// For each swipe, the fields of an imported `extra` that RustyTavern
    /// does not use (see [`super::kept`]).
    pub kept: Vec<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportChat {
    pub title: String,
    pub kind: String,
    pub user_name: String,
    pub character_name: String,
    pub members: Vec<String>,
    pub created_at: i64,
    /// The header line of an imported SillyTavern chat, kept as it was.
    pub metadata: Option<String>,
    /// The trackers that `ExportMessage::trackers` names.
    pub trackers: Vec<(String, Vec<Field>)>,
    pub messages: Vec<ExportMessage>,
}

/// Where a World Info entry goes, with SillyTavern's number for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldPlace {
    BeforeCard = 0,
    AfterCard = 1,
    Depth = 4,
}

/// One entry of a world file.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldEntry {
    /// The entry's name.
    pub comment: String,
    pub content: String,
    pub keys: Vec<String>,
    /// Always in the prompt.
    pub constant: bool,
    pub enabled: bool,
    pub order: i64,
    pub place: WorldPlace,
    pub depth: i64,
    /// Who says it at a depth: 0 system, 1 user, 2 assistant.
    pub role: i64,
}

/// A SillyTavern World Info file with these entries, in this order.
pub fn to_world_file(entries: &[WorldEntry]) -> Value {
    let entries: Map<String, Value> = entries
        .iter()
        .enumerate()
        .map(|(uid, e)| {
            let entry = json!({
                "uid": uid,
                "key": e.keys,
                "keysecondary": [],
                "comment": e.comment,
                "content": e.content,
                "constant": e.constant,
                "selective": false,
                "selectiveLogic": 0,
                "addMemo": true,
                "order": e.order,
                "position": e.place as i64,
                "disable": !e.enabled,
                "excludeRecursion": false,
                "preventRecursion": false,
                "probability": 100,
                "useProbability": true,
                "depth": e.depth,
                "role": e.role,
                "displayIndex": uid,
            });
            (uid.to_string(), entry)
        })
        .collect();
    json!({ "entries": entries })
}

/// `2024-02-29T12:00:00.000Z` from Unix seconds, the form SillyTavern
/// writes in `send_date` and `create_date`.
pub fn iso_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The text of a swipe. Image parts hold a blob hash, which means nothing
/// outside RustyTavern, so they stay out of `mes`.
pub(super) fn text_of(parts: &[ExportPart]) -> String {
    parts
        .iter()
        .filter(|p| p.kind == "text")
        .map(|p| p.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(super) fn reasoning_of(parts: &[ExportPart]) -> Option<String> {
    let r: Vec<&str> = parts
        .iter()
        .filter(|p| p.kind == "reasoning")
        .map(|p| p.content.as_str())
        .collect();
    (!r.is_empty()).then(|| r.join("\n\n"))
}

/// Where the tool calls of a swipe go in its `extra` (EXT-03).
/// SillyTavern keeps its own in `tool_invocations`, but only on a message
/// without text: it leaves the text of one that has them out of the prompt.
pub(super) const TOOLS_KEY: &str = "rustytavern_tools";

fn tools_of(parts: &[ExportPart]) -> Vec<Value> {
    parts
        .iter()
        .filter(|p| matches!(p.kind.as_str(), "tool_call" | "tool_result"))
        .filter_map(|p| {
            let content: Value = serde_json::from_str(&p.content).ok()?;
            Some(json!({ "kind": p.kind, "content": content }))
        })
        .collect()
}

/// Where trackers go (MEM-09): what they are in the header's
/// `chat_metadata`, and what they held in the `extra` of each swipe.
pub(super) const TRACKERS_KEY: &str = "rustytavern_trackers";
/// Beside the states in `extra`: a list of the trackers whose state only a
/// person wrote. An older RustyTavern ignores it.
pub(super) const BY_HAND_KEY: &str = "rustytavern_trackers_by_hand";
/// Beside them too: the trackers whose model read another text than the file
/// has, each with what the model wrote. An older RustyTavern ignores it.
pub(super) const OUTDATED_KEY: &str = "rustytavern_trackers_outdated";
/// And the trackers whose model read the text the file has, but whose values
/// a person changed since, each with what the model wrote. An older
/// RustyTavern ignores it.
pub(super) const CHANGED_KEY: &str = "rustytavern_trackers_changed";

/// Fields as a file has them. Their ids count in one database only.
fn fields_of(fields: &[Field]) -> Vec<Value> {
    fields
        .iter()
        .map(|f| {
            let mut v = json!(f);
            if let Some(o) = v.as_object_mut() {
                o.shift_remove("id");
                if !f.fields.is_empty() {
                    o.insert("fields".into(), json!(fields_of(&f.fields)));
                }
            }
            v
        })
        .collect()
}

fn trackers_of(chat: &ExportChat) -> Vec<Value> {
    chat.trackers
        .iter()
        .map(|(name, fields)| json!({ "name": name, "fields": fields_of(fields) }))
        .collect()
}

fn states_of(m: &ExportMessage, swipe: usize) -> Option<&SwipeStates> {
    m.trackers.iter().find(|s| s.swipe == swipe)
}

/// The `extra` of one swipe.
fn swipe_extra(m: &ExportMessage, swipe: usize) -> Map<String, Value> {
    let parts = m.swipes.get(swipe).map_or(&[][..], Vec::as_slice);
    let mut extra = m.kept.get(swipe).cloned().unwrap_or_default();
    if let Some(r) = reasoning_of(parts) {
        extra.insert("reasoning".into(), json!(r));
    }
    // Of these, only what the swipe has now counts.
    let tools = tools_of(parts);
    let tools = (!tools.is_empty()).then(|| json!(tools));
    let states = states_of(m, swipe);
    let by_hand = states.map(|s| &s.by_hand).filter(|b| !b.is_empty());
    let outdated = states.map(|s| &s.outdated).filter(|o| !o.is_empty());
    let changed = states.map(|s| &s.changed).filter(|c| !c.is_empty());
    for (key, now) in [
        (TOOLS_KEY, tools),
        (TRACKERS_KEY, states.map(|s| json!(s.values))),
        (BY_HAND_KEY, by_hand.map(|b| json!(b))),
        (OUTDATED_KEY, outdated.map(|o| json!(o))),
        (CHANGED_KEY, changed.map(|c| json!(c))),
    ] {
        match now {
            Some(v) => extra.insert(key.into(), v),
            None => extra.shift_remove(key),
        };
    }
    extra
}

fn header(chat: &ExportChat) -> Value {
    let mut h = chat
        .metadata
        .as_deref()
        .and_then(|m| serde_json::from_str::<Value>(m).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "chat_metadata": {} }));
    let o = h.as_object_mut().expect("checked above");
    o.insert("user_name".into(), json!(chat.user_name));
    o.insert("character_name".into(), json!(chat.character_name));
    o.entry("create_date")
        .or_insert_with(|| json!(iso_date(chat.created_at)));
    // An imported header can hold the trackers of the file it came from.
    let trackers = trackers_of(chat);
    let metadata = o.entry("chat_metadata").or_insert_with(|| json!({}));
    if let Some(m) = metadata.as_object_mut() {
        m.shift_remove(TRACKERS_KEY);
        if !trackers.is_empty() {
            m.insert(TRACKERS_KEY.into(), json!(trackers));
        }
    }
    h
}

/// `text_of` with the names filled in, as SillyTavern stores a greeting.
fn mes_of(parts: &[ExportPart], m: &ExportMessage, chat: &ExportChat) -> String {
    let who = match m.author_kind.as_str() {
        "character" => &m.name,
        _ => chat.members.first().unwrap_or(&chat.character_name),
    };
    names::fill(&text_of(parts), who, &chat.user_name).into_owned()
}

fn st_message(m: &ExportMessage, chat: &ExportChat) -> Value {
    let empty = Vec::new();
    let active = m.swipes.get(m.active_swipe).unwrap_or(&empty);
    let mut extra = swipe_extra(m, m.active_swipe);
    match m.author_kind.as_str() {
        "narrator" => {
            extra.insert("type".into(), json!("narrator"));
        }
        // An import reads every other type as this kind.
        "system" => {
            extra.entry("type").or_insert_with(|| json!("comment"));
        }
        _ => {}
    }
    let date = iso_date(m.created_at);
    let mut o = Map::new();
    o.insert("name".into(), json!(m.name));
    o.insert("is_user".into(), json!(m.author_kind == "user"));
    // SillyTavern's `is_system` hides a message from the prompt.
    o.insert("is_system".into(), json!(m.hidden));
    o.insert("send_date".into(), json!(date));
    o.insert("mes".into(), json!(mes_of(active, m, chat)));
    o.insert("extra".into(), Value::Object(extra));
    if m.swipes.len() > 1 {
        o.insert(
            "swipes".into(),
            json!(
                m.swipes
                    .iter()
                    .map(|s| mes_of(s, m, chat))
                    .collect::<Vec<_>>()
            ),
        );
        o.insert("swipe_id".into(), json!(m.active_swipe));
        o.insert(
            "swipe_info".into(),
            json!(
                m.swipes
                    .iter()
                    .enumerate()
                    .map(|(i, _)| json!({ "send_date": date, "extra": swipe_extra(m, i) }))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Value::Object(o)
}

/// The chat as a SillyTavern `.jsonl` file: a header line, then one line
/// per message.
pub fn to_st_jsonl(chat: &ExportChat) -> String {
    let mut out = header(chat).to_string();
    for m in &chat.messages {
        out.push('\n');
        out.push_str(&st_message(m, chat).to_string());
    }
    out.push('\n');
    out
}

/// RustyTavern's own export: everything on the current branch, every
/// swipe and part kept apart.
pub fn to_native(chat: &ExportChat) -> Value {
    json!({
        "format": "rustytavern.chat",
        "version": 1,
        "chat": {
            "title": chat.title,
            "kind": chat.kind,
            "members": chat.members,
            "user_name": chat.user_name,
            "created_at": chat.created_at,
            "trackers": trackers_of(chat),
        },
        "messages": chat.messages.iter().map(|m| json!({
            "author_kind": m.author_kind,
            "name": m.name,
            "created_at": m.created_at,
            "hidden": m.hidden,
            "active_swipe": m.active_swipe,
            "swipes": m.swipes.iter().map(|s| s.iter().map(|p| json!({
                "kind": p.kind, "content": p.content
            })).collect::<Vec<_>>()).collect::<Vec<_>>(),
            // One place per swipe, null for one without states.
            "trackers": (!m.trackers.is_empty()).then(|| {
                (0..m.swipes.len()).map(|i| states_of(m, i).map(|s| &s.values)).collect::<Vec<_>>()
            }),
            "trackers_by_hand": m.trackers.iter().any(|s| !s.by_hand.is_empty()).then(|| {
                (0..m.swipes.len()).map(|i| states_of(m, i).map(|s| &s.by_hand)).collect::<Vec<_>>()
            }),
            "trackers_outdated": m.trackers.iter().any(|s| !s.outdated.is_empty()).then(|| {
                (0..m.swipes.len()).map(|i| states_of(m, i).map(|s| &s.outdated)).collect::<Vec<_>>()
            }),
            "trackers_changed": m.trackers.iter().any(|s| !s.changed.is_empty()).then(|| {
                (0..m.swipes.len()).map(|i| states_of(m, i).map(|s| &s.changed)).collect::<Vec<_>>()
            }),
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::st::chats;

    fn part(kind: &str, c: &str) -> ExportPart {
        ExportPart {
            kind: kind.into(),
            content: c.into(),
        }
    }

    fn sample() -> ExportChat {
        ExportChat {
            title: "Tavern".into(),
            kind: "solo".into(),
            user_name: "Rowan".into(),
            character_name: "Mira".into(),
            members: vec!["Mira".into()],
            created_at: 1_709_208_000,
            metadata: None,
            trackers: vec![],
            messages: vec![
                ExportMessage {
                    author_kind: "user".into(),
                    name: "Rowan".into(),
                    created_at: 1_709_208_000,
                    hidden: false,
                    swipes: vec![vec![part("text", "Hello."), part("image", "ab12")]],
                    active_swipe: 0,
                    trackers: vec![],
                    kept: vec![],
                },
                ExportMessage {
                    author_kind: "character".into(),
                    name: "Mira".into(),
                    created_at: 1_709_208_060,
                    hidden: true,
                    swipes: vec![
                        vec![part("text", "First.")],
                        vec![part("reasoning", "hmm"), part("text", "Second.")],
                    ],
                    active_swipe: 1,
                    trackers: vec![],
                    kept: vec![],
                },
                ExportMessage {
                    author_kind: "narrator".into(),
                    name: "Narrator".into(),
                    created_at: 1_709_208_120,
                    hidden: false,
                    swipes: vec![vec![part("text", "Rain falls.")]],
                    active_swipe: 0,
                    trackers: vec![],
                    kept: vec![],
                },
            ],
        }
    }

    #[test]
    fn iso_dates_match_known_days() {
        assert_eq!(iso_date(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_date(1_709_208_000), "2024-02-29T12:00:00.000Z");
        assert_eq!(iso_date(86_401), "1970-01-02T00:00:01.000Z");
        assert_eq!(
            chats::parse_send_date(&iso_date(1_766_000_123).into()),
            Some(1_766_000_123)
        );
    }

    #[test]
    fn jsonl_has_the_names_and_our_own_export_the_variables() {
        let mut c = sample();
        c.messages[1].swipes[0] = vec![part("text", "Hi {{User}}, I am {{char}}.")];
        c.messages[2].swipes = vec![vec![part("text", "<BOT> waits.")]];
        let lines: Vec<Value> = to_st_jsonl(&c)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[2]["swipes"][0], "Hi Rowan, I am Mira.");
        assert_eq!(lines[3]["mes"], "Mira waits.");
        assert!(to_native(&c).to_string().contains("Hi {{User}}"));
    }

    #[test]
    fn jsonl_reads_back_through_the_importer() {
        let text = to_st_jsonl(&sample());
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        // An attached image is not text.
        assert_eq!(lines[1]["mes"], "Hello.");
        assert_eq!(lines[0]["user_name"], "Rowan");
        assert_eq!(lines[0]["character_name"], "Mira");
        assert_eq!(lines[2]["mes"], "Second.");
        assert_eq!(lines[2]["swipes"], json!(["First.", "Second."]));
        assert_eq!(lines[2]["swipe_id"], 1);
        assert_eq!(lines[2]["extra"]["reasoning"], "hmm");
        assert_eq!(lines[2]["is_system"], true);
        assert_eq!(lines[3]["extra"]["type"], "narrator");

        let parsed = chats::parse_chat(&text);
        assert_eq!(parsed.messages.len(), 3);
        assert_eq!(parsed.messages[1].active_swipe, 1);
        assert_eq!(parsed.messages[1].swipes.len(), 2);
        assert_eq!(parsed.messages[0].created_at, Some(1_709_208_000));
    }

    #[test]
    fn tool_calls_come_back_on_the_swipe_that_made_them() {
        let call = r#"{"id":"c","state":"done","step":7,"tool":"roll_dice"}"#;
        let result = r#"{"id":"c","step":7,"text":"1d20: 4","tool":"roll_dice"}"#;
        let mut c = sample();
        c.messages[1].swipes[0].push(part("tool_call", call));
        c.messages[1].swipes[0].push(part("tool_result", result));
        let text = to_st_jsonl(&c);
        assert!(!text.contains("tool_invocations"));
        let parsed = chats::parse_chat(&text);
        let kinds = |i: usize| -> Vec<(rt_store::chats::PartKind, String)> {
            let s = &parsed.messages[1].swipes[i];
            s.iter().map(|p| (p.kind, p.content.clone())).collect()
        };
        use rt_store::chats::PartKind::{Reasoning, Text, ToolCall, ToolResult};
        assert_eq!(
            kinds(0),
            [
                (Text, "First.".to_string()),
                (ToolCall, call.into()),
                (ToolResult, result.into())
            ]
        );
        assert_eq!(
            kinds(1),
            [(Reasoning, "hmm".to_string()), (Text, "Second.".into())]
        );
    }

    #[test]
    fn trackers_come_back_on_the_swipe_they_belong_to() {
        let health = rt_core::tracker::templates()[2].fields.clone();
        let state = |swipe: usize, n: i64, by_hand: &[&str]| SwipeStates {
            swipe,
            values: json!({ "Stats": { "Characters": { "Mira": { "Health": n } } } })
                .as_object()
                .cloned()
                .unwrap(),
            by_hand: by_hand.iter().map(|s| s.to_string()).collect(),
            outdated: Map::new(),
            changed: Map::new(),
        };
        let mut c = sample();
        c.metadata = Some(
            json!({ "chat_metadata": { (TRACKERS_KEY): "old", "note_prompt": "x" } }).to_string(),
        );
        // Nothing is left of the trackers of the file it came from.
        let old = json!({ (TRACKERS_KEY): {}, (BY_HAND_KEY): ["Stats"], (OUTDATED_KEY): {},
            (CHANGED_KEY): {} });
        c.messages[0].kept = vec![old.as_object().cloned().unwrap()];
        assert!(!to_st_jsonl(&c).contains(TRACKERS_KEY));
        c.trackers = vec![("Stats".into(), health.clone())];
        c.messages[1].trackers = vec![state(0, 90, &["Stats"]), state(1, 40, &[])];
        c.messages[1].trackers[1].outdated = state(1, 60, &[]).values;
        c.messages[2].trackers = vec![state(0, 30, &[])];
        c.messages[2].trackers[0].changed = state(0, 20, &[]).values;
        let text = to_st_jsonl(&c);
        assert!(!text.contains(r#""id":"#), "ids mean nothing in a file");
        let parsed = chats::parse_chat(&text);
        assert_eq!(parsed.trackers, [("Stats".to_string(), health)]);
        assert!(parsed.messages[0].trackers.is_empty());
        assert_eq!(parsed.messages[1].trackers, c.messages[1].trackers);
        assert_eq!(parsed.messages[2].trackers, c.messages[2].trackers);
        assert!(text.contains("note_prompt"));
        let native = &to_native(&c)["messages"];
        assert_eq!(native[1]["trackers_by_hand"], json!([["Stats"], []]));
        assert_eq!(native[0]["trackers_by_hand"], Value::Null);
        let read = json!(state(1, 60, &[]).values);
        assert_eq!(native[1]["trackers_outdated"], json!([{}, read]));
        assert_eq!(native[2]["trackers_outdated"], Value::Null);
        let read = json!(state(0, 20, &[]).values);
        assert_eq!(native[2]["trackers_changed"], json!([read]));
        assert_eq!(native[1]["trackers_changed"], Value::Null);
    }

    #[test]
    fn an_imported_header_is_kept() {
        let mut c = sample();
        c.metadata = Some(r#"{"user_name":"Old","character_name":"Mira","create_date":"2023-01-01@10h00m00s","chat_metadata":{"note_prompt":"x"}}"#.into());
        let first: Value = serde_json::from_str(to_st_jsonl(&c).lines().next().unwrap()).unwrap();
        assert_eq!(first["chat_metadata"]["note_prompt"], "x");
        assert_eq!(first["create_date"], "2023-01-01@10h00m00s");
        assert_eq!(first["user_name"], "Rowan");
    }

    #[test]
    fn native_keeps_parts_apart() {
        let v = to_native(&sample());
        assert_eq!(v["format"], "rustytavern.chat");
        assert_eq!(v["messages"][1]["swipes"][1][0]["kind"], "reasoning");
    }
}
