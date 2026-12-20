// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern importer (OPS-02).
//!
//! Points at a SillyTavern user folder (`data/default-user`), reads it and
//! creates RustyTavern records. Re-runnable: each imported file is linked to
//! the record it created, so a second run skips unchanged files and adds a
//! new version for changed ones. Every file that could not be imported is
//! listed with the reason.

pub mod chats;
pub mod documents;
pub mod export;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rt_core::card::{self, Spec};
use rt_store::library::{self, NewVersion};
use rt_store::{Durability, Store};
use serde_json::Value;

/// Source name used in `import_links`.
pub const SOURCE: &str = "st";

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(
        "{0} does not look like a SillyTavern data folder. Point at the folder that holds \
         `characters` and `settings.json`, usually SillyTavern/data/default-user"
    )]
    NotAnStFolder(PathBuf),
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Store(#[from] rt_store::StoreError),
}

/// A SillyTavern user folder.
#[derive(Debug, Clone)]
pub struct StFolder {
    root: PathBuf,
}

impl StFolder {
    /// Accepts the user folder itself, the SillyTavern install folder, or its
    /// `data` folder, and finds `default-user` in the latter two.
    pub fn locate(path: impl AsRef<Path>) -> Result<Self, ImportError> {
        let path = path.as_ref();
        let candidates = [
            path.to_path_buf(),
            path.join("default-user"),
            path.join("data").join("default-user"),
        ];
        candidates
            .into_iter()
            .find(|p| p.join("characters").is_dir())
            .map(|root| StFolder { root })
            .ok_or_else(|| ImportError::NotAnStFolder(path.to_path_buf()))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts {
    pub imported: usize,
    pub updated: usize,
    pub unchanged: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Path relative to the SillyTavern user folder.
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub snapshot: Option<PathBuf>,
    pub characters: Counts,
    pub tags: usize,
    pub tag_links: usize,
    pub chats: Counts,
    pub groups: usize,
    pub messages: usize,
    pub lorebooks: Counts,
    pub personas: Counts,
    pub presets: Counts,
    pub skipped: Vec<Skipped>,
    /// Things that were imported, but differently than a user might expect.
    pub notes: Vec<Skipped>,
}

/// Imports everything the importer supports, in dependency order.
pub async fn import_all(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
) -> Result<Report, ImportError> {
    let mut report = import_characters(store, user_id, folder).await?;
    chats::import_chats(store, user_id, folder, &mut report).await?;
    documents::import_documents(store, user_id, folder, &mut report).await?;
    Ok(report)
}

/// The parts of `settings.json` the importer uses. Everything else in it,
/// including proxy settings that may hold keys, is left alone.
#[derive(Debug, Clone)]
struct StTag {
    st_id: String,
    name: String,
    folder: bool,
    color: Option<String>,
    color2: Option<String>,
}

#[derive(Debug, Default)]
struct StTags {
    tags: Vec<StTag>,
    /// Avatar file name to tag ids.
    tag_map: HashMap<String, Vec<String>>,
}

fn read_tags(folder: &StFolder, report: &mut Report) -> StTags {
    let path = folder.root.join("settings.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return StTags::default();
    };
    let settings: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            report.skipped.push(Skipped {
                path: "settings.json".into(),
                reason: format!("not valid JSON, so tags were not imported: {e}"),
            });
            return StTags::default();
        }
    };
    let text = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let tags = settings
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let id = text(t, "id")?;
            let name = text(t, "name")?;
            let folder = text(t, "folder_type").is_some_and(|f| f != "NONE");
            Some(StTag {
                st_id: id,
                name,
                folder,
                color: text(t, "color"),
                color2: text(t, "color2"),
            })
        })
        .collect();
    let tag_map = settings
        .get("tag_map")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(avatar, ids)| {
            let ids = ids
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            (avatar.clone(), ids)
        })
        .collect();
    StTags { tags, tag_map }
}

/// SillyTavern keeps the favorite flag inside the card.
fn is_favorite(card: &card::CardJson) -> bool {
    let truthy = |v: Option<&Value>| v.and_then(Value::as_bool).unwrap_or(false);
    truthy(card.value().get("fav"))
        || truthy(card.fields().get("extensions").and_then(|e| e.get("fav")))
}

fn spec_name(spec: Spec) -> &'static str {
    match spec {
        Spec::V1 => "v1",
        Spec::V2 => "v2",
        Spec::V3 => "v3",
    }
}

enum Outcome {
    Imported,
    Updated,
    Unchanged,
}

/// Imports characters, tags and tag assignments for `user_id`.
pub async fn import_characters(
    store: &Store,
    user_id: i64,
    folder: &StFolder,
) -> Result<Report, ImportError> {
    let mut report = Report {
        snapshot: Some(store.snapshot("pre-import-st").await?),
        ..Report::default()
    };

    let st_tags = read_tags(folder, &mut report);
    let tag_rows = st_tags.tags.clone();
    let tag_ids: HashMap<String, i64> = store
        .write(Durability::Full, move |tx| {
            let mut ids = HashMap::new();
            // Saved merges and deletes apply, and names that fold together
            // ("Cat Girl", "cat-girl") land on one tag.
            let mut index = rt_store::tag_rules::Index::load(tx, user_id)?;
            for t in &tag_rows {
                if let Some(id) = index.apply(
                    tx,
                    &t.name,
                    t.folder,
                    t.color.as_deref(),
                    t.color2.as_deref(),
                )? {
                    ids.insert(t.st_id.clone(), id);
                }
            }
            Ok(ids)
        })
        .await?;
    report.tags = tag_ids.len();

    let dir = folder.root.join("characters");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|source| ImportError::Read {
            path: dir.clone(),
            source,
        })?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();

    for path in files {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel = format!("characters/{file_name}");
        let is_png = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"));
        if !is_png {
            report.skipped.push(Skipped {
                path: rel,
                reason: "not a PNG card".into(),
            });
            continue;
        }

        let blobs = store.blobs();
        let read_path = path.clone();
        let parsed = tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&read_path).map_err(|e| e.to_string())?;
            let imported = card::import_png(&bytes).map_err(|e| e.to_string())?;
            let put = match &imported.image {
                Some(image) => Some(blobs.put(image).map_err(|e| e.to_string())?),
                None => None,
            };
            Ok::<_, String>((imported, put))
        })
        .await
        .map_err(|e| ImportError::Store(rt_store::StoreError::WritePanicked(e.to_string())))?;
        let (imported, put) = match parsed {
            Ok(v) => v,
            Err(reason) => {
                report.skipped.push(Skipped { path: rel, reason });
                continue;
            }
        };

        let tags: Vec<i64> = st_tags
            .tag_map
            .get(&file_name)
            .into_iter()
            .flatten()
            .filter_map(|id| tag_ids.get(id).copied())
            .collect();
        let rel_for_tx = rel.clone();
        let (outcome, linked) = store
            .write(Durability::Normal, move |tx| {
                if let Some(put) = &put {
                    rt_store::blobs::record(tx, put)?;
                }
                let image_hash = put.map(|p| p.hash.to_hex());
                let card = &imported.card;
                let hash = library::version_hash(card.raw(), image_hash.as_deref());
                let version = NewVersion {
                    spec: spec_name(card.spec()),
                    name: card.name(),
                    creator: card.creator(),
                    image_hash: image_hash.as_deref(),
                    image_animated: imported.animated,
                    card_json: card.raw(),
                    v2_companion: imported.v2_companion.as_ref().map(|c| c.raw()),
                    source_ref: Some(&rel_for_tx),
                    reason: "import-st",
                };
                let (character_id, outcome) =
                    match library::import_link(tx, user_id, SOURCE, &rel_for_tx)? {
                        Some(link) if link.content_hash == hash => {
                            (link.entity_id, Outcome::Unchanged)
                        }
                        Some(link) => {
                            library::add_version(tx, link.entity_id, &version)?;
                            (link.entity_id, Outcome::Updated)
                        }
                        None => {
                            let (id, _) = library::create_character(
                                tx,
                                user_id,
                                is_favorite(card),
                                &version,
                            )?;
                            (id, Outcome::Imported)
                        }
                    };
                library::set_import_link(
                    tx,
                    user_id,
                    SOURCE,
                    &rel_for_tx,
                    "character",
                    character_id,
                    &hash,
                )?;
                let mut linked = 0;
                for tag in &tags {
                    if library::tag_character(tx, character_id, *tag)? {
                        linked += 1;
                    }
                }
                Ok((outcome, linked))
            })
            .await?;
        report.tag_links += linked;
        match outcome {
            Outcome::Imported => report.characters.imported += 1,
            Outcome::Updated => report.characters.updated += 1,
            Outcome::Unchanged => report.characters.unchanged += 1,
        }
    }
    Ok(report)
}
