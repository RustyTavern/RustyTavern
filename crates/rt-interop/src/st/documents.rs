// SPDX-License-Identifier: AGPL-3.0-or-later

//! World Info books, personas and presets.

use std::path::{Path, PathBuf};

use rt_store::documents::{self, DocTable, NewPersona};
use rt_store::library;
use rt_store::rusqlite;
use rt_store::{Durability, Store};
use serde_json::{Map, Value};

use super::{Counts, ImportError, Report, SOURCE, Skipped, StFolder, memory_books};

/// SillyTavern preset folders and the preset kind they hold.
pub const PRESET_DIRS: &[(&str, &str)] = &[
    ("OpenAI Settings", "chat_completion"),
    ("TextGen Settings", "text_completion"),
    ("KoboldAI Settings", "koboldai"),
    ("NovelAI Settings", "novelai"),
    ("instruct", "instruct"),
    ("context", "context"),
    ("sysprompt", "system_prompt"),
    ("reasoning", "reasoning"),
];

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    out.sort();
    out
}

fn is_credential_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("password") || k.contains("api_key") || k.contains("apikey") || k.contains("secret")
}

/// Removes credential-looking fields (for example `proxy_password` in chat
/// completion presets) at any depth. Returns the names removed.
pub fn strip_credentials(value: &mut Value) -> Vec<String> {
    let mut removed = Vec::new();
    match value {
        Value::Object(map) => {
            let keys: Vec<String> = map
                .keys()
                .filter(|k| is_credential_key(k))
                .cloned()
                .collect();
            for k in keys {
                if map.get(&k).is_some_and(|v| !v.is_null() && v != "") {
                    removed.push(k.clone());
                }
                map.shift_remove(&k);
            }
            for v in map.values_mut() {
                removed.extend(strip_credentials(v));
            }
        }
        Value::Array(items) => {
            for v in items {
                removed.extend(strip_credentials(v));
            }
        }
        _ => {}
    }
    removed
}

enum Outcome {
    Imported,
    Updated,
    Unchanged,
    Forked,
}

/// Shared create-or-update logic: unchanged source skips; a changed source
/// updates the record if nobody edited it since the last import, and
/// otherwise creates a new record next to it.
/// The record an imported file maps to.
struct Target {
    rel: String,
    entity: &'static str,
    table: DocTable,
    content_hash: String,
}

async fn upsert<C, U>(
    store: &Store,
    user_id: i64,
    target: Target,
    create: C,
    update: U,
) -> Result<Outcome, ImportError>
where
    C: FnOnce(&rt_store::rusqlite::Transaction<'_>) -> rt_store::Result<i64> + Send + 'static,
    U: FnOnce(&rt_store::rusqlite::Transaction<'_>, i64) -> rt_store::Result<()> + Send + 'static,
{
    Ok(store
        .write(Durability::Normal, move |tx| {
            let Target {
                rel,
                entity,
                table,
                content_hash,
            } = target;
            let link = library::import_link(tx, user_id, SOURCE, &rel)?;
            let (id, outcome) = match link {
                Some(l) if l.content_hash == content_hash => return Ok(Outcome::Unchanged),
                Some(l) => {
                    let untouched = documents::link_rev(tx, user_id, SOURCE, &rel)?
                        == Some(documents::rev(tx, table, l.entity_id)?);
                    if untouched {
                        update(tx, l.entity_id)?;
                        (l.entity_id, Outcome::Updated)
                    } else {
                        (create(tx)?, Outcome::Forked)
                    }
                }
                None => (create(tx)?, Outcome::Imported),
            };
            library::set_import_link(tx, user_id, SOURCE, &rel, entity, id, &content_hash)?;
            let rev = documents::rev(tx, table, id)?;
            documents::set_link_rev(tx, user_id, SOURCE, &rel, rev)?;
            Ok(outcome)
        })
        .await?)
}

fn count(counts: &mut Counts, report_notes: &mut Vec<Skipped>, rel: &str, outcome: Outcome) {
    match outcome {
        Outcome::Imported => counts.imported += 1,
        Outcome::Updated => counts.updated += 1,
        Outcome::Unchanged => counts.unchanged += 1,
        Outcome::Forked => {
            counts.imported += 1;
            report_notes.push(Skipped {
                path: rel.to_string(),
                reason: "changed in both SillyTavern and RustyTavern since the last import; \
                         imported again as a separate copy so neither side is lost"
                    .into(),
            });
        }
    }
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read_text(path: &Path, rel: &str, report: &mut Report) -> Result<Option<String>, ImportError> {
    let bytes = std::fs::read(path).map_err(|source| ImportError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    match String::from_utf8(bytes) {
        Ok(t) => Ok(Some(t)),
        Err(_) => {
            report.skipped.push(Skipped {
                path: rel.to_string(),
                reason: "not UTF-8 text".into(),
            });
            Ok(None)
        }
    }
}

/// The books SillyTavern's settings add to characters (World Info, "extra
/// books"): avatar file stem to book names.
fn extra_books(root: &Path) -> Vec<(String, Vec<String>)> {
    let Some(settings) = std::fs::read(root.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return Vec::new();
    };
    let world = settings
        .get("world_info_settings")
        .and_then(|s| s.get("world_info"))
        .or_else(|| settings.get("world_info"));
    world
        .and_then(|w| w.get("charLore"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = e.get("name")?.as_str()?.to_string();
            let books = e
                .get("extraBooks")?
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            Some((name, books))
        })
        .collect()
}

fn text_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(v, |v, k| v.get(k))?
        .as_str()
        .filter(|s| !s.is_empty())
}

/// Turns SillyTavern's book bindings into attachments (PRM-09): a card's
/// linked book (`data.extensions.world`), a character's extra books from
/// the settings and a chat's bound book (`chat_metadata.world_info`).
/// Books are found by their file name under `worlds/`. Runs after the
/// characters, chats and books are in; an attachment the user already
/// changed or removed is left alone.
pub async fn import_lore_links(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let extra = extra_books(folder.root());
    let (attached, missing) = store
        .write(Durability::Full, move |tx| {
            use rt_core::settings::Scope;
            // (scope, book name) pairs to attach.
            let mut wanted: Vec<(Scope, String)> = Vec::new();
            let characters: Vec<i64> = {
                let mut st = tx.prepare(
                    "SELECT ch.id FROM import_links il
                     JOIN characters ch ON ch.id = il.entity_id AND ch.deleted_at IS NULL
                     WHERE il.user_id = ?1 AND il.source = ?2 AND il.entity = 'character'
                     ORDER BY ch.id",
                )?;
                st.query_map(rusqlite::params![user_id, SOURCE], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?
            };
            for id in characters {
                let Some(v) = library::current_version(tx, id)? else {
                    continue;
                };
                // Only cards that mention the field are parsed, so a large
                // library stays quick.
                let needle = br#""world""#;
                if !v.card_json.windows(needle.len()).any(|w| w == needle) {
                    continue;
                }
                let Ok(card) = serde_json::from_slice::<Value>(&v.card_json) else {
                    continue;
                };
                if let Some(name) = text_at(&card, &["data", "extensions", "world"]) {
                    wanted.push((Scope::Character(id), name.to_string()));
                }
            }
            for (avatar, books) in &extra {
                for ext in ["png", "PNG"] {
                    let rel = format!("characters/{avatar}.{ext}");
                    if let Some(l) = library::import_link(tx, user_id, SOURCE, &rel)? {
                        for b in books {
                            wanted.push((Scope::Character(l.entity_id), b.clone()));
                        }
                        break;
                    }
                }
            }
            {
                let mut st = tx.prepare(
                    "SELECT c.id, c.metadata FROM import_links il
                     JOIN chats c ON c.id = il.entity_id AND c.deleted_at IS NULL
                     WHERE il.user_id = ?1 AND il.source = ?2 AND il.entity = 'chat'
                       AND instr(c.metadata, '\"world_info\"') > 0
                     ORDER BY c.id",
                )?;
                let rows = st.query_map(rusqlite::params![user_id, SOURCE], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                for row in rows {
                    let (id, header) = row?;
                    let Ok(header) = serde_json::from_str::<Value>(&header) else {
                        continue;
                    };
                    if let Some(name) = text_at(&header, &["chat_metadata", "world_info"]) {
                        wanted.push((Scope::Chat(id), name.to_string()));
                    }
                }
            }
            let (mut attached, mut missing) = (0usize, 0usize);
            for (scope, name) in wanted {
                let rel = format!("worlds/{name}.json");
                let book = library::import_link(tx, user_id, SOURCE, &rel)?.map(|l| l.entity_id);
                let live = match book {
                    Some(id) => rt_store::books::book(tx, user_id, id).is_ok(),
                    None => false,
                };
                match book {
                    Some(id) if live => {
                        attached +=
                            usize::from(rt_store::books::link_if_new(tx, user_id, id, scope)?);
                    }
                    // A book the user moved to the trash stays unattached.
                    Some(_) => {}
                    None => missing += 1,
                }
            }
            Ok((attached, missing))
        })
        .await?;
    report.lore_attachments = attached;
    if missing > 0 {
        report.notes.push(Skipped {
            path: "worlds".into(),
            reason: format!(
                "{missing} characters or chats name a World Info book that is not in the worlds folder, so nothing was attached for them"
            ),
        });
    }
    Ok(())
}

pub async fn import_documents(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
    report: &mut Report,
) -> Result<(), ImportError> {
    let root = folder.root();

    // World Info books.
    for path in json_files(&root.join("worlds")) {
        let rel = format!(
            "worlds/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let Some(text) = read_text(&path, &rel, report)? else {
            continue;
        };
        if let Err(e) = serde_json::from_str::<Value>(&text) {
            report.skipped.push(Skipped {
                path: rel,
                reason: format!("not valid JSON: {e}"),
            });
            continue;
        }
        let name = stem(&path);
        let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
        let data = text.clone();
        let (rel_new, rel_known) = (rel.clone(), rel.clone());
        let outcome = upsert(
            store,
            user_id,
            Target {
                rel: rel.clone(),
                entity: "lorebook",
                table: DocTable::Lorebooks,
                content_hash: hash,
            },
            move |tx| {
                let text = memory_books::without_known(tx, user_id, &rel_new, &text)?;
                documents::create_lorebook(tx, user_id, &name, &text)
            },
            move |tx, id| {
                let data = memory_books::without_known(tx, user_id, &rel_known, &data)?;
                documents::update_lorebook(tx, id, &data)
            },
        )
        .await?;
        count(&mut report.lorebooks, &mut report.notes, &rel, outcome);
    }

    // Presets.
    for (dir, kind) in PRESET_DIRS {
        for path in json_files(&root.join(dir)) {
            let rel = format!(
                "{dir}/{}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            let Some(text) = read_text(&path, &rel, report)? else {
                continue;
            };
            let mut value: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    report.skipped.push(Skipped {
                        path: rel,
                        reason: format!("not valid JSON: {e}"),
                    });
                    continue;
                }
            };
            let removed = strip_credentials(&mut value);
            let data = if removed.is_empty() {
                text.clone()
            } else {
                report.notes.push(Skipped {
                    path: rel.clone(),
                    reason: format!(
                        "left out {} because it holds a credential; enter it again in RustyTavern",
                        removed.join(", ")
                    ),
                });
                value.to_string()
            };
            let name = stem(&path);
            let kind = kind.to_string();
            let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
            let update_data = data.clone();
            let outcome = upsert(
                store,
                user_id,
                Target {
                    rel: rel.clone(),
                    entity: "preset",
                    table: DocTable::Presets,
                    content_hash: hash,
                },
                move |tx| documents::create_preset(tx, user_id, &kind, &name, &data),
                move |tx, id| documents::update_preset(tx, id, &update_data),
            )
            .await?;
            count(&mut report.presets, &mut report.notes, &rel, outcome);
        }
    }

    import_personas(store, user_id, root, report).await
}

/// Personas live in `settings.json` (`power_user.personas` names,
/// `persona_descriptions` text and settings) with avatars in `User Avatars`.
async fn import_personas(
    store: &Store,
    user_id: i64,
    root: &Path,
    report: &mut Report,
) -> Result<(), ImportError> {
    let Ok(bytes) = std::fs::read(root.join("settings.json")) else {
        return Ok(());
    };
    let Ok(settings) = serde_json::from_slice::<Value>(&bytes) else {
        // Already reported by the tag import.
        return Ok(());
    };
    let power = settings.get("power_user");
    let empty = Map::new();
    let names = power
        .and_then(|p| p.get("personas"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let descriptions = power
        .and_then(|p| p.get("persona_descriptions"))
        .and_then(Value::as_object);
    let default = power
        .and_then(|p| p.get("default_persona"))
        .and_then(Value::as_str);

    for (avatar, name) in names {
        let rel = format!("personas/{avatar}");
        let name = name.as_str().unwrap_or(avatar).to_string();
        let mut entry = descriptions
            .and_then(|d| d.get(avatar))
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let description = entry
            .as_object_mut()
            .and_then(|o| o.shift_remove("description"))
            .and_then(|d| d.as_str().map(str::to_string))
            .unwrap_or_default();
        strip_credentials(&mut entry);
        let settings_json = entry.to_string();

        let avatar_path = root.join("User Avatars").join(avatar);
        let image = std::fs::read(&avatar_path).ok();
        let blobs = store.blobs();
        let put = match image {
            Some(bytes) => Some(
                tokio::task::spawn_blocking(move || blobs.put(&bytes))
                    .await
                    .map_err(|e| {
                        ImportError::Store(rt_store::StoreError::WritePanicked(e.to_string()))
                    })??,
            ),
            None => None,
        };
        let avatar_hash = put.map(|p| p.hash.to_hex());
        let is_default = default == Some(avatar.as_str());

        let mut h = blake3::Hasher::new();
        for part in [
            name.as_str(),
            description.as_str(),
            settings_json.as_str(),
            avatar_hash.as_deref().unwrap_or_default(),
            if is_default { "1" } else { "0" },
        ] {
            h.update(part.as_bytes());
            h.update(b"\0");
        }
        let hash = h.finalize().to_hex().to_string();

        let fields = move || {
            (
                name.clone(),
                description.clone(),
                avatar_hash.clone(),
                is_default,
                settings_json.clone(),
            )
        };
        let for_update = fields.clone();
        let outcome = upsert(
            store,
            user_id,
            Target {
                rel: rel.clone(),
                entity: "persona",
                table: DocTable::Personas,
                content_hash: hash,
            },
            move |tx| {
                if let Some(put) = &put {
                    rt_store::blobs::record(tx, put)?;
                }
                let (name, description, avatar_hash, is_default, settings) = fields();
                documents::create_persona(
                    tx,
                    user_id,
                    &NewPersona {
                        name: &name,
                        description: &description,
                        avatar_hash: avatar_hash.as_deref(),
                        is_default,
                        settings: Some(&settings),
                    },
                )
            },
            move |tx, id| {
                if let Some(put) = &put {
                    rt_store::blobs::record(tx, put)?;
                }
                let (name, description, avatar_hash, is_default, settings) = for_update();
                documents::update_persona(
                    tx,
                    id,
                    &NewPersona {
                        name: &name,
                        description: &description,
                        avatar_hash: avatar_hash.as_deref(),
                        is_default,
                        settings: Some(&settings),
                    },
                )
            },
        )
        .await?;
        count(&mut report.personas, &mut report.notes, &rel, outcome);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_removed_at_any_depth() {
        let mut v: Value = serde_json::from_str(
            r#"{"temp":1,"proxy_password":"hunter2","nested":{"api_key_openai":"sk"},"list":[{"secret_token":"x"}],"empty_password":""}"#,
        )
        .unwrap();
        let removed = strip_credentials(&mut v);
        assert_eq!(
            removed,
            vec!["proxy_password", "api_key_openai", "secret_token"]
        );
        assert_eq!(v.to_string(), r#"{"temp":1,"nested":{},"list":[{}]}"#);
    }
}
