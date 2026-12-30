// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern chat files (`.jsonl`): one header line with chat metadata,
//! then one JSON object per message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rt_core::tracker::Field;
use rt_store::chats::{
    self as store_chats, AuthorKind, ChatKind, NewChat, NewMessage, Part, PartKind,
};
use rt_store::library;
use rt_store::memory;
use rt_store::rusqlite;
use rt_store::trackers::{self, Imported, Tracker};
use rt_store::{Durability, Store, StoreError};
use serde_json::{Map, Value};

use super::export::SwipeStates;
use super::{ImportError, Report, SOURCE, Skipped, StFolder};

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedChat {
    /// The header line as it was in the file, if there was one.
    pub header_raw: Option<String>,
    /// Trackers from our own export, as `(name, fields)`.
    pub trackers: Vec<(String, Vec<Field>)>,
    pub messages: Vec<ParsedMessage>,
    /// Lines that were not valid JSON: (1-based line number, error).
    pub bad_lines: Vec<(usize, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMessage {
    /// The source line, byte for byte.
    pub raw: String,
    pub name: String,
    pub kind: AuthorKind,
    pub hidden: bool,
    pub swipes: Vec<Vec<Part>>,
    pub active_swipe: usize,
    /// The `extra` object, re-serialized with key order kept.
    pub extra: Option<String>,
    pub created_at: Option<i64>,
    /// Avatar file of the speaking character, in group chats.
    pub avatar: Option<String>,
    /// The Summarize extension's text (`extra.memory`): the summary of the
    /// chat up to and including this message, when it was written here.
    pub summary: Option<String>,
    /// What trackers held after a swipe, from our own export.
    pub trackers: Vec<SwipeStates>,
}

fn is_header(v: &Value) -> bool {
    v.get("mes").is_none() && (v.get("chat_metadata").is_some() || v.get("user_name").is_some())
}

pub fn parse_chat(text: &str) -> ParsedChat {
    let mut chat = ParsedChat {
        header_raw: None,
        trackers: Vec::new(),
        messages: Vec::new(),
        bad_lines: Vec::new(),
    };
    let mut first = true;
    for (i, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                chat.bad_lines.push((i + 1, e.to_string()));
                continue;
            }
        };
        if std::mem::take(&mut first) && is_header(&value) {
            chat.header_raw = Some(line.to_string());
            chat.trackers = header_trackers(&value);
            continue;
        }
        chat.messages.push(parse_message(line, &value));
    }
    chat
}

/// A tracker that does not read is left out; its states then have nowhere to
/// go.
fn header_trackers(header: &Value) -> Vec<(String, Vec<Field>)> {
    header
        .get("chat_metadata")
        .and_then(|m| m.get(super::export::TRACKERS_KEY))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let fields = serde_json::from_value(t.get("fields")?.clone()).ok()?;
            Some((str_at(t, "name")?.to_string(), fields))
        })
        .collect()
}

fn states(swipe: usize, extra: Option<&Value>) -> Option<SwipeStates> {
    let extra = extra?;
    let by_hand = extra.get(super::export::BY_HAND_KEY);
    let map = |key| {
        let found = extra.get(key).and_then(Value::as_object);
        found.cloned().unwrap_or_default()
    };
    Some(SwipeStates {
        swipe,
        values: extra
            .get(super::export::TRACKERS_KEY)?
            .as_object()
            .cloned()?,
        by_hand: by_hand
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|n| Some(n.as_str()?.to_string()))
            .collect(),
        outdated: map(super::export::OUTDATED_KEY),
        changed: map(super::export::CHANGED_KEY),
    })
}

fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn reasoning(extra: Option<&Value>) -> Option<String> {
    extra
        .and_then(|e| e.get("reasoning"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Tool calls from our own export, on the swipe that made them.
fn tools(extra: Option<&Value>) -> impl Iterator<Item = Part> + '_ {
    extra
        .and_then(|e| e.get(super::export::TOOLS_KEY))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let kind = match str_at(p, "kind")? {
                "tool_call" => PartKind::ToolCall,
                "tool_result" => PartKind::ToolResult,
                _ => return None,
            };
            let content = p.get("content").filter(|c| c.is_object())?;
            Some(Part {
                kind,
                content: content.to_string(),
            })
        })
}

fn parts(extra: Option<&Value>, text: String) -> Vec<Part> {
    let mut out = Vec::with_capacity(2);
    if let Some(r) = reasoning(extra) {
        out.push(Part {
            kind: PartKind::Reasoning,
            content: r,
        });
    }
    out.push(Part {
        kind: PartKind::Text,
        content: text,
    });
    out.extend(tools(extra));
    out
}

/// A swipe as a line of the file has it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Source<'a> {
    pub text: String,
    pub extra: Option<&'a Value>,
}

/// The swipes of a line, and which one is on screen. A message without a
/// swipe list has one.
pub(super) fn sources(v: &Value) -> (Vec<Source<'_>>, usize) {
    // `mes` is what SillyTavern shows; it wins if a manual edit left the
    // swipe list behind.
    let shown = Source {
        text: str_at(v, "mes").unwrap_or_default().to_string(),
        extra: v.get("extra").filter(|e| e.is_object()),
    };
    let swipes = v.get("swipes").and_then(Value::as_array);
    let Some(swipes) = swipes.filter(|s| !s.is_empty()) else {
        return (vec![shown], 0);
    };
    let info = v.get("swipe_info").and_then(Value::as_array);
    let mut out: Vec<Source<'_>> = swipes
        .iter()
        .enumerate()
        .map(|(i, text)| Source {
            text: text.as_str().unwrap_or_default().to_string(),
            extra: info.and_then(|s| s.get(i)).and_then(|s| s.get("extra")),
        })
        .collect();
    let active = v
        .get("swipe_id")
        .and_then(Value::as_u64)
        .map_or(0, |n| n as usize)
        .min(out.len() - 1);
    out[active] = shown;
    (out, active)
}

fn parse_message(raw: &str, v: &Value) -> ParsedMessage {
    let flag = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    let extra = v.get("extra").filter(|e| e.is_object());
    let kind = if flag("is_user") {
        AuthorKind::User
    } else {
        match extra.and_then(|e| str_at(e, "type")) {
            Some("narrator") => AuthorKind::Narrator,
            Some(_) => AuthorKind::System,
            None => AuthorKind::Character,
        }
    };

    let (sources, active_swipe) = sources(v);
    let trackers = sources
        .iter()
        .enumerate()
        .filter_map(|(i, s)| states(i, s.extra))
        .collect();
    let swipes = sources
        .into_iter()
        .map(|s| parts(s.extra, s.text))
        .collect();

    ParsedMessage {
        raw: raw.to_string(),
        name: str_at(v, "name").unwrap_or_default().to_string(),
        kind,
        hidden: flag("is_system"),
        swipes,
        active_swipe,
        extra: extra.map(|e| e.to_string()),
        created_at: v.get("send_date").and_then(parse_send_date),
        summary: extra
            .and_then(|e| str_at(e, "memory"))
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string),
        avatar: str_at(v, "original_avatar")
            .or_else(|| str_at(v, "force_avatar"))
            .map(|a| a.rsplit(['/', '=']).next().unwrap_or(a).to_string()),
        trackers,
    }
}

/// Unix seconds from a `send_date`: an ISO 8601 UTC string, or a number of
/// milliseconds (or seconds) since 1970.
pub fn parse_send_date(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        let n = n as i64;
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    let s = v.as_str()?;
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[13] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// What one chat file becomes.
struct ChatPlan {
    rel: String,
    title: String,
    content_hash: String,
    parsed: ParsedChat,
    kind: ChatKind,
    group_id: Option<i64>,
    /// (character id, muted) in member order.
    members: Vec<(i64, bool)>,
    /// Avatar file name to character id, for group speakers.
    avatars: HashMap<String, i64>,
}

enum ChatOutcome {
    Imported,
    Appended,
    Unchanged,
    /// Changed on both sides since the last import; imported as a new chat.
    Forked,
}

fn list(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect();
    out.sort();
    out
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn file_stem(p: &Path) -> String {
    p.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

async fn character_for_avatar(
    store: &Store,
    user_id: i64,
    avatar: &str,
) -> Result<Option<i64>, ImportError> {
    let rel = format!("characters/{avatar}");
    Ok(store
        .read(move |c| library::import_link(c, user_id, SOURCE, &rel))
        .await?
        .map(|l| l.entity_id))
}

/// Imports solo chats, groups and group chats. Characters must be imported
/// first so chats can link to them.
pub async fn import_chats(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let root = folder.root();

    // Solo chats: chats/<avatar file stem>/<chat name>.jsonl
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("chats"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let stem = file_name(&dir);
        let avatar = format!("{stem}.png");
        let character = character_for_avatar(store, user_id, &avatar).await?;
        for path in list(&dir, "jsonl") {
            let rel = format!("chats/{stem}/{}", file_name(&path));
            let Some(character) = character else {
                report.skipped.push(Skipped {
                    path: rel,
                    reason: format!(
                        "its character ({avatar}) is not in the library; import the card first"
                    ),
                });
                continue;
            };
            let avatars = HashMap::from([(avatar.clone(), character)]);
            import_chat_file(
                store,
                user_id,
                &path,
                rel,
                ChatKind::Solo,
                None,
                vec![(character, false)],
                avatars,
                report,
            )
            .await?;
        }
    }

    // Groups: groups/<id>.json, with chats in "group chats/<chat id>.jsonl"
    for path in list(&root.join("groups"), "json") {
        let rel = format!("groups/{}", file_name(&path));
        let bytes = std::fs::read(&path).map_err(|source| ImportError::Read {
            path: path.clone(),
            source,
        })?;
        let group: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                report.skipped.push(Skipped {
                    path: rel,
                    reason: format!("not valid JSON: {e}"),
                });
                continue;
            }
        };
        let names = |key: &str| -> Vec<String> {
            group
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        };
        let disabled = names("disabled_members");
        let mut members = Vec::new();
        let mut avatars = HashMap::new();
        for avatar in names("members") {
            match character_for_avatar(store, user_id, &avatar).await? {
                Some(id) => {
                    members.push((id, disabled.contains(&avatar)));
                    avatars.insert(avatar, id);
                }
                None => report.notes.push(Skipped {
                    path: rel.clone(),
                    reason: format!("member {avatar} is not in the library and was left out"),
                }),
            }
        }

        let group_name = group
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Group")
            .to_string();
        let favorite = group.get("fav").and_then(Value::as_bool).unwrap_or(false);
        let created = group
            .get("date_added")
            .and_then(parse_send_date)
            .unwrap_or_else(now_secs);
        let settings = String::from_utf8_lossy(&bytes).into_owned();
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let rel_tx = rel.clone();
        let group_id = store
            .write(Durability::Normal, move |tx| {
                let id = match library::import_link(tx, user_id, SOURCE, &rel_tx)? {
                    Some(link) => link.entity_id,
                    None => store_chats::create_group(
                        tx,
                        user_id,
                        &group_name,
                        favorite,
                        Some(&settings),
                        created,
                    )?,
                };
                library::set_import_link(tx, user_id, SOURCE, &rel_tx, "group", id, &hash)?;
                Ok(id)
            })
            .await?;
        report.groups += 1;

        for chat_id in names("chats") {
            let path = root.join("group chats").join(format!("{chat_id}.jsonl"));
            let rel = format!("group chats/{chat_id}.jsonl");
            if !path.is_file() {
                report.notes.push(Skipped {
                    path: rel,
                    reason: "listed by a group but the file is missing".into(),
                });
                continue;
            }
            import_chat_file(
                store,
                user_id,
                &path,
                rel,
                ChatKind::Group,
                Some(group_id),
                members.clone(),
                avatars.clone(),
                report,
            )
            .await?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn import_chat_file(
    store: &Store,
    user_id: i64,
    path: &Path,
    rel: String,
    kind: ChatKind,
    group_id: Option<i64>,
    members: Vec<(i64, bool)>,
    avatars: HashMap<String, i64>,
    report: &mut Report,
) -> Result<(), ImportError> {
    let bytes = std::fs::read(path).map_err(|source| ImportError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => {
            report.skipped.push(Skipped {
                path: rel,
                reason: "not UTF-8 text".into(),
            });
            return Ok(());
        }
    };
    let content_hash = blake3::hash(text.as_bytes()).to_hex().to_string();
    let parsed = parse_chat(&text);
    for (line, error) in &parsed.bad_lines {
        report.skipped.push(Skipped {
            path: format!("{rel}, line {line}"),
            reason: format!("not valid JSON: {error}"),
        });
    }
    let plan = ChatPlan {
        title: file_stem(path),
        rel,
        content_hash,
        parsed,
        kind,
        group_id,
        members,
        avatars,
    };
    let rel = plan.rel.clone();
    let (outcome, added) = store
        .write(Durability::Normal, move |tx| apply_chat(tx, user_id, &plan))
        .await?;
    report.messages += added;
    match outcome {
        ChatOutcome::Imported => report.chats.imported += 1,
        ChatOutcome::Appended => report.chats.updated += 1,
        ChatOutcome::Unchanged => report.chats.unchanged += 1,
        ChatOutcome::Forked => {
            report.chats.imported += 1;
            report.notes.push(Skipped {
                path: rel,
                reason: "changed in both SillyTavern and RustyTavern since the last import; \
                         imported again as a separate chat so neither side is lost"
                    .into(),
            });
        }
    }
    Ok(())
}

fn apply_chat(
    tx: &rusqlite::Transaction<'_>,
    user_id: i64,
    plan: &ChatPlan,
) -> rt_store::Result<(ChatOutcome, usize)> {
    let link = library::import_link(tx, user_id, SOURCE, &plan.rel)?;
    let (chat_id, skip, outcome) = match link {
        Some(l) if l.content_hash == plan.content_hash => {
            // A chat imported before summaries were read gets its summary
            // from a second import.
            import_summaries(tx, user_id, l.entity_id, plan)?;
            return Ok((ChatOutcome::Unchanged, 0));
        }
        Some(l) => {
            let stored = store_chats::unedited_import_lines(tx, l.entity_id)?;
            let extends = stored.len() <= plan.parsed.messages.len()
                && stored
                    .iter()
                    .zip(&plan.parsed.messages)
                    .all(|(s, m)| s.as_deref() == Some(m.raw.as_str()));
            if extends {
                tx.execute(
                    "UPDATE chats SET metadata = ?2 WHERE id = ?1",
                    rusqlite::params![l.entity_id, plan.parsed.header_raw],
                )?;
                (l.entity_id, stored.len(), ChatOutcome::Appended)
            } else {
                (new_chat(tx, user_id, plan)?, 0, ChatOutcome::Forked)
            }
        }
        None => (new_chat(tx, user_id, plan)?, 0, ChatOutcome::Imported),
    };

    let single = (plan.kind == ChatKind::Solo)
        .then(|| plan.members.first().map(|m| m.0))
        .flatten();
    let mut added = 0;
    let mut found = FoundTrackers::default();
    if skip == 0 {
        for (name, _) in &plan.parsed.trackers {
            found.get(tx, user_id, plan, name)?;
        }
    }
    // What the file's trackers held before a message. Messages that are here
    // already count too.
    let mut before: HashMap<&str, &Map<String, Value>> = HashMap::new();
    for (i, m) in plan.parsed.messages.iter().enumerate() {
        if i < skip {
            before.extend(shown_states(m));
            continue;
        }
        let author_id = match m.kind {
            AuthorKind::Character => m
                .avatar
                .as_ref()
                .and_then(|a| plan.avatars.get(a).copied())
                .or(single),
            _ => None,
        };
        let id = store_chats::append_message(
            tx,
            chat_id,
            &NewMessage {
                author_kind: m.kind,
                author_id,
                author_name: &m.name,
                hidden: m.hidden,
                swipes: m.swipes.clone(),
                active_swipe: m.active_swipe,
                extra: m.extra.as_deref(),
                import_raw: Some(&m.raw),
                created_at: m.created_at.unwrap_or_else(now_secs),
            },
        )?;
        for s in &m.trackers {
            for (name, values) in &s.values {
                let (Some(t), Some(values)) =
                    (found.get(tx, user_id, plan, name)?, values.as_object())
                else {
                    continue;
                };
                let state = if s.by_hand.contains(name) {
                    Imported::ByHand {
                        before: before.get(name.as_str()).copied(),
                        now: values,
                    }
                } else if let Some(read) = s.outdated.get(name).and_then(Value::as_object) {
                    Imported::Outdated { read, now: values }
                } else if let Some(read) = s.changed.get(name).and_then(Value::as_object) {
                    Imported::Changed { read, now: values }
                } else {
                    Imported::Read(values)
                };
                trackers::import_state(tx, chat_id, id, s.swipe as i64, t, state)?;
            }
        }
        before.extend(shown_states(m));
        added += 1;
    }
    import_summaries(tx, user_id, chat_id, plan)?;
    library::set_import_link(
        tx,
        user_id,
        SOURCE,
        &plan.rel,
        "chat",
        chat_id,
        &plan.content_hash,
    )?;
    Ok((outcome, added))
}

/// The states of the swipe on screen, which count for the messages after it.
fn shown_states(m: &ParsedMessage) -> impl Iterator<Item = (&str, &Map<String, Value>)> {
    let shown = m.trackers.iter().filter(|s| s.swipe == m.active_swipe);
    shown
        .flat_map(|s| &s.values)
        .filter_map(|(name, v)| Some((name.as_str(), v.as_object()?)))
}

/// The user's trackers for the names a file uses. They stay off in the
/// chat: a file never makes the server ask a model for something.
#[derive(Default)]
struct FoundTrackers(HashMap<String, Option<Tracker>>);

impl FoundTrackers {
    /// `None` when the file does not say what the tracker is, or it cannot
    /// be stored, such as when the user has the most there can be. The
    /// messages matter more, so the import goes on without it.
    fn get(
        &mut self,
        tx: &rusqlite::Transaction<'_>,
        user_id: i64,
        plan: &ChatPlan,
        name: &str,
    ) -> rt_store::Result<Option<&Tracker>> {
        if !self.0.contains_key(name) {
            let fields = plan.parsed.trackers.iter().find(|(n, _)| n == name);
            let tracker = match fields {
                Some((_, f)) => match trackers::find_or_create(tx, user_id, name, f.clone()) {
                    Ok(t) => Some(t),
                    Err(StoreError::Invalid(why)) => {
                        tracing::info!(why, "a tracker in a chat file was left out");
                        None
                    }
                    Err(e) => return Err(e),
                },
                None => None,
            };
            self.0.insert(name.to_string(), tracker);
        }
        Ok(self.0.get(name).and_then(Option::as_ref))
    }
}

/// Brings in the Summarize extension's summaries, oldest first, so the
/// newest one is the chat's summary and the earlier ones are its versions.
/// Each covers the path through the message that carries it. A chat that
/// already has a summary row (written, edited or cleared in RustyTavern, or
/// imported before) is left alone, so a re-import never overwrites it.
fn import_summaries(
    tx: &rusqlite::Transaction<'_>,
    user_id: i64,
    chat_id: i64,
    plan: &ChatPlan,
) -> rt_store::Result<()> {
    if !plan.parsed.messages.iter().any(|m| m.summary.is_some())
        || memory::summary(tx, user_id, chat_id)?.is_some()
    {
        return Ok(());
    }
    let mut ids = HashMap::new();
    for (id, raw) in store_chats::imported_lines(tx, chat_id)? {
        ids.entry(raw).or_insert(id);
    }
    let mut rev = 0;
    let mut last: Option<&str> = None;
    for m in &plan.parsed.messages {
        let (Some(text), Some(&id)) = (m.summary.as_deref(), ids.get(&m.raw)) else {
            continue;
        };
        // The extension copies a summary onto later messages unchanged
        // only when it did not run again; keep one version per text.
        if last == Some(text) {
            continue;
        }
        last = Some(text);
        let mut end = text.len().min(memory::MAX_SUMMARY_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let content = &text[..end];
        let saved = memory::save_summary(
            tx,
            user_id,
            chat_id,
            rev,
            &memory::NewSummary {
                content,
                last_message_id: id,
                source: memory::Source::Manual,
                connection_id: None,
                prompt: None,
            },
        )?;
        rev = saved.rev;
    }
    Ok(())
}

fn new_chat(
    tx: &rusqlite::Transaction<'_>,
    user_id: i64,
    plan: &ChatPlan,
) -> rt_store::Result<i64> {
    let created = plan
        .parsed
        .messages
        .iter()
        .find_map(|m| m.created_at)
        .unwrap_or_else(now_secs);
    let chat_id = store_chats::create_chat(
        tx,
        &NewChat {
            user_id,
            kind: plan.kind,
            group_id: plan.group_id,
            title: &plan.title,
            metadata: plan.parsed.header_raw.as_deref(),
            created_at: created,
        },
    )?;
    for (position, (character, muted)) in plan.members.iter().enumerate() {
        let version = library::current_version(tx, *character)?.map(|v| v.id);
        store_chats::add_member(tx, chat_id, *character, version, position as i64, *muted)?;
    }
    Ok(chat_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(
            parse_send_date(&"1970-01-02T00:00:01.000Z".into()),
            Some(86_401)
        );
        assert_eq!(
            parse_send_date(&"2024-02-29T12:00:00.000Z".into()),
            Some(1_709_208_000)
        );
        assert_eq!(
            parse_send_date(&serde_json::json!(1_709_208_000_000i64)),
            Some(1_709_208_000)
        );
        assert_eq!(parse_send_date(&"December 5, 2024 3:42pm".into()), None);
    }

    #[test]
    fn header_and_messages() {
        let text = concat!(
            r#"{"user_name":"U","character_name":"C","chat_metadata":{"note":"x"}}"#,
            "\r\n",
            r#"{"name":"U","is_user":true,"is_system":false,"send_date":"2024-01-01T00:00:00.000Z","mes":"hi","extra":{}}"#,
            "\n\n",
            "{broken\n",
            r#"{"name":"C","is_user":false,"is_system":true,"mes":"b2","swipes":["a1","b1"],"swipe_id":1,"swipe_info":[{"extra":{"reasoning":"think"}},{}],"extra":{"reasoning":"now"}}"#,
            "\n",
            r#"{"name":"N","is_user":false,"is_system":false,"mes":"scene","extra":{"type":"narrator"}}"#,
        );
        let chat = parse_chat(text);
        assert!(chat.header_raw.unwrap().contains("chat_metadata"));
        assert_eq!(chat.bad_lines.len(), 1);
        assert_eq!(chat.bad_lines[0].0, 4);
        let m = &chat.messages;
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].kind, AuthorKind::User);
        assert_eq!(m[0].created_at, Some(1_704_067_200));
        assert!(!m[0].raw.ends_with('\r'));

        assert_eq!(m[1].kind, AuthorKind::Character);
        assert!(m[1].hidden);
        assert_eq!(m[1].active_swipe, 1);
        assert_eq!(m[1].swipes[0][0].content, "think");
        assert_eq!(m[1].swipes[0][1].content, "a1");
        assert_eq!(m[1].swipes[1][0].content, "now");
        assert_eq!(
            m[1].swipes[1][1].content, "b2",
            "mes wins for the active swipe"
        );

        assert_eq!(m[2].kind, AuthorKind::Narrator);
    }

    #[test]
    fn file_without_header() {
        let chat = parse_chat(r#"{"name":"C","is_user":false,"mes":"x"}"#);
        assert_eq!(chat.header_raw, None);
        assert_eq!(chat.messages.len(), 1);
    }
}
