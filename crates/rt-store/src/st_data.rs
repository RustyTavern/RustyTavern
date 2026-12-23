// SPDX-License-Identifier: AGPL-3.0-or-later

//! What SillyTavern extensions keep (EXT-07). Each has its own keys, picked
//! here and never by the extension: settings, tools, and per chat its
//! metadata and the text it adds to the prompt, all in extension storage;
//! and its own key in a message's `extra`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::conversation::{chat_row, message_row};
use crate::error::{Result, StoreError};
use crate::ext_storage::{self, Space};
use crate::extensions::{self, ExtensionView};
use crate::sync;

/// Largest value an extension can keep on one message, as JSON.
pub const MAX_MESSAGE_DATA_BYTES: usize = 256 << 10;
/// Most texts an extension can add to one chat's prompt, and their size.
pub const MAX_PROMPTS: usize = 200;
pub const MAX_PROMPT_BYTES: usize = 128 << 10;

/// Storage key of the tools it offers.
pub const TOOLS: &str = "tools";

/// Storage key of its metadata for a chat. A trigger on `chats` removes
/// everything under `chat.<id>.` with the chat.
pub fn metadata_key(chat_id: i64) -> String {
    format!("chat.{chat_id}.metadata")
}

/// Storage key of the text it adds to a chat's prompt.
pub fn prompts_key(chat_id: i64) -> String {
    format!("chat.{chat_id}.prompt")
}

/// Where a text goes in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// This many messages from the end.
    Depth(u32),
    /// Right after this message, while the prompt has it.
    After(i64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptRole {
    #[default]
    System,
    User,
    Assistant,
}

/// Text an extension adds to a chat's prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StPrompt {
    pub text: String,
    #[serde(default)]
    pub role: PromptRole,
    pub place: Place,
}

/// A value with its revision; 0 when nothing was saved yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stored {
    pub value: Value,
    pub rev: i64,
}

/// What an extension keeps for one chat.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChatData {
    pub metadata: Stored,
    pub prompts: Stored,
}

fn stored(conn: &Connection, space: Option<&Space>, key: &str) -> Result<Stored> {
    let Some(space) = space else {
        return Ok(Stored::default());
    };
    let found = ext_storage::values(conn, space, key)?.remove(key);
    Ok(found.map_or_else(Stored::default, |e| Stored {
        value: e.value,
        rev: e.rev,
    }))
}

/// The extension's own key, or an error for one that has none.
fn own_key(e: &ExtensionView) -> Result<&str> {
    e.st_key
        .as_deref()
        .ok_or_else(|| StoreError::Invalid(format!("{} is not a SillyTavern extension", e.name)))
}

/// Its data for a chat. A chat imported from SillyTavern that it has not
/// written to yet starts with the metadata that came with the file.
pub fn chat_data(
    conn: &Connection,
    user_id: i64,
    e: &ExtensionView,
    chat_id: i64,
) -> Result<ChatData> {
    chat_row(conn, user_id, chat_id)?;
    let key = own_key(e)?;
    let space = ext_storage::live(conn, user_id, &e.id)?;
    let mut metadata = stored(conn, space.as_ref(), &metadata_key(chat_id))?;
    if metadata.rev == 0 {
        metadata.value = imported_metadata(conn, chat_id, key)?.unwrap_or(Value::Null);
    }
    Ok(ChatData {
        metadata,
        prompts: stored(conn, space.as_ref(), &prompts_key(chat_id))?,
    })
}

fn imported_metadata(conn: &Connection, chat_id: i64, key: &str) -> Result<Option<Value>> {
    let header: Option<String> =
        conn.query_row("SELECT metadata FROM chats WHERE id = ?1", [chat_id], |r| {
            r.get(0)
        })?;
    let header = header.and_then(|h| serde_json::from_str::<Value>(&h).ok());
    Ok(header.and_then(|h| h.get("chat_metadata")?.get(key).cloned()))
}

/// Gives a copied chat the extensions' metadata of the original, as
/// SillyTavern does for a branch. Text for the prompt is not copied: it can
/// point at messages, and each extension sets it again for the open chat.
pub(crate) fn copy_chat(conn: &Connection, user_id: i64, from: i64, to: i64) -> Result<()> {
    let spaces: Vec<String> = conn
        .prepare_cached(
            "SELECT s.extension FROM ext_spaces s JOIN extensions e ON e.id = s.extension
             WHERE s.user_id = ?1 AND s.deleted_at IS NULL AND e.st_key IS NOT NULL",
        )?
        .query_map([user_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for extension in spaces {
        let Some(space) = ext_storage::live(conn, user_id, &extension)? else {
            continue;
        };
        let old = stored(conn, Some(&space), &metadata_key(from))?;
        if old.rev != 0 {
            let text = old.value.to_string();
            ext_storage::set_value(conn, &space, &metadata_key(to), Some(&text), 0, None)?;
        }
    }
    Ok(())
}

/// Every text for a chat's prompt, from the extensions that may add some
/// now, with the extension's name.
pub fn prompts(conn: &Connection, user_id: i64, chat_id: i64) -> Result<Vec<(String, StPrompt)>> {
    let mut out = Vec::new();
    for e in allowed(conn, user_id, "prompt")? {
        let space = ext_storage::live(conn, user_id, &e.id)?;
        let value = stored(conn, space.as_ref(), &prompts_key(chat_id))?.value;
        let list: Vec<StPrompt> = serde_json::from_value(value).unwrap_or_default();
        out.extend(list.into_iter().map(|p| (e.name.clone(), p)));
    }
    Ok(out)
}

/// The SillyTavern extensions that may run for the user and were granted
/// `permission`.
pub fn allowed(conn: &Connection, user_id: i64, permission: &str) -> Result<Vec<ExtensionView>> {
    let mut all = extensions::all(conn, user_id)?;
    all.retain(|e| e.st_key.is_some() && e.allowed && e.needs.iter().any(|n| n == permission));
    Ok(all)
}

/// A value of one extension, such as its tools; null when it has none.
pub fn value(conn: &Connection, user_id: i64, extension: &str, key: &str) -> Result<Stored> {
    let space = ext_storage::live(conn, user_id, extension)?;
    stored(conn, space.as_ref(), key)
}

/// Checks a list of texts before it is saved.
pub fn check_prompts(list: &[StPrompt]) -> Result<()> {
    if list.len() > MAX_PROMPTS
        || list.iter().map(|p| p.text.len()).sum::<usize>() > MAX_PROMPT_BYTES
    {
        return Err(StoreError::Invalid(format!(
            "an extension can add at most {MAX_PROMPTS} texts and {} KB to a prompt",
            MAX_PROMPT_BYTES >> 10
        )));
    }
    Ok(())
}

/// Sets (or with `None`, removes) the extension's own key in a message's
/// `extra`. The key comes from the installed extension, so nothing else in
/// `extra`, and nothing else of the message, can change this way.
pub fn set_message_data(
    conn: &Connection,
    user_id: i64,
    e: &ExtensionView,
    message_id: i64,
    value: Option<&Value>,
    base_rev: i64,
) -> Result<crate::conversation::Changed> {
    let key = own_key(e)?;
    let size = value.map_or(0, |v| v.to_string().len());
    if size > MAX_MESSAGE_DATA_BYTES {
        return Err(StoreError::Invalid(format!(
            "{} can keep at most {} KB on a message; this is {} KB",
            e.name,
            MAX_MESSAGE_DATA_BYTES >> 10,
            size.div_ceil(1024)
        )));
    }
    let row = message_row(conn, user_id, message_id)?;
    crate::conversation::ensure_idle(conn, message_id)?;
    if row.deleted {
        return Err(StoreError::NotFound(format!("Message {message_id}")));
    }
    sync::check_rev(&format!("Message {message_id}"), base_rev, row.rev, || {
        crate::conversation::view_one(conn, row.chat_id, message_id)
            .ok()
            .and_then(|m| serde_json::to_value(m).ok())
    })?;
    let old: Option<String> = conn
        .query_row(
            "SELECT extra FROM messages WHERE id = ?1",
            params![message_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let mut extra: Map<String, Value> = match old.as_deref().map(serde_json::from_str) {
        None => Map::new(),
        Some(Ok(Value::Object(map))) => map,
        // Never seen; keep what is there rather than replace it.
        Some(_) => {
            return Err(StoreError::Invalid(format!(
                "message {message_id} holds data that cannot be changed"
            )));
        }
    };
    match value {
        Some(v) => extra.insert(key.to_string(), v.clone()),
        None => extra.remove(key),
    };
    let text = (!extra.is_empty()).then(|| Value::Object(extra).to_string());
    conn.execute(
        "UPDATE messages SET extra = ?2, rev = rev + 1 WHERE id = ?1",
        params![message_id, text],
    )?;
    crate::conversation::changed(conn, user_id, row.chat_id, message_id)
}
