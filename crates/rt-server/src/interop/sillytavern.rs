// SPDX-License-Identifier: AGPL-3.0-or-later

//! The bundled SillyTavern module: its folder importer, chat JSONL,
//! preset, World Info, Quick Reply, regex and theme formats, and the JSONL
//! destination. The parsing lives in `rt-interop`; this is where the server
//! reaches it, so switching the module off switches all of it off.

use std::path::Path;

use rt_interop::st::{self, export::ExportChat};
use rt_store::Store;
use rt_store::rusqlite::Connection;
use serde_json::Value;

use super::{
    BoxFuture, DocKind, Document, ExportTarget, File, FolderImport, ImportSource, Interop,
    MadeMemories, MirrorDestination, Preview,
};

/// The user setting; `false` turns the module off.
pub const SETTING_KEY: &str = "interop.sillytavern";

pub struct SillyTavern;

pub static SILLYTAVERN: SillyTavern = SillyTavern;

impl Interop for SillyTavern {
    fn id(&self) -> &'static str {
        "sillytavern"
    }

    fn name(&self) -> &'static str {
        "SillyTavern"
    }

    fn setting_key(&self) -> &'static str {
        SETTING_KEY
    }

    fn import(&self) -> &dyn ImportSource {
        self
    }

    fn export(&self) -> &dyn ExportTarget {
        self
    }

    fn mirror(&self) -> Option<&dyn MirrorDestination> {
        Some(self)
    }
}

fn count(dir: &Path, ext: &str, deep: bool) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                if deep { count(&p, ext, false) } else { 0 }
            } else {
                usize::from(
                    p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case(ext)),
                )
            }
        })
        .sum()
}

fn report_lines(report: &st::Report) -> Vec<String> {
    let mut out = Vec::new();
    let c = &report.characters;
    out.push(format!(
        "Characters: {} new, {} updated, {} unchanged. Tags: {}, tag links added: {}, Tag Merger rules: {}, verdicts: {}.",
        c.imported,
        c.updated,
        c.unchanged,
        report.tags,
        report.tag_links,
        report.tag_rules,
        report.tag_decisions,
    ));
    let ch = &report.chats;
    out.push(format!(
        "Chats: {} new, {} extended, {} unchanged, {} messages added. Groups: {}.",
        ch.imported, ch.updated, ch.unchanged, report.messages, report.groups
    ));
    for (label, c) in [
        ("World Info books", &report.lorebooks),
        ("Personas", &report.personas),
        ("Presets", &report.presets),
    ] {
        out.push(format!(
            "{label}: {} new, {} updated, {} unchanged.",
            c.imported, c.updated, c.unchanged
        ));
    }
    out.push(format!(
        "World Info books attached to characters and chats: {}.",
        report.lore_attachments
    ));
    if report.memories > 0 {
        out.push(format!(
            "MemoryBooks entries turned into memories: {}. Memory books made or added to: {}.",
            report.memories, report.memory_books
        ));
    }
    let q = &report.quick_replies;
    if q.imported + q.unchanged > 0 {
        out.push(format!(
            "Quick replies: {} new, {} unchanged. {} of the new ones are slash commands. Limits are in docs/interop.md.",
            q.imported, q.unchanged, report.quick_reply_commands
        ));
    }
    let r = &report.regex_scripts;
    if r.imported + r.unchanged > 0 {
        out.push(format!(
            "Regex scripts: {} new, {} unchanged.",
            r.imported, r.unchanged
        ));
    }
    for n in &report.notes {
        out.push(format!("  Note, {}: {}", n.path, n.reason));
    }
    if !report.skipped.is_empty() {
        out.push(format!("Skipped {} files:", report.skipped.len()));
        for s in &report.skipped {
            out.push(format!("  {}: {}", s.path, s.reason));
        }
    }
    out
}

impl ImportSource for SillyTavern {
    fn scan(&self, path: &Path) -> Result<Preview, String> {
        let folder = st::StFolder::locate(path).map_err(|e| e.to_string())?;
        let root = folder.root();
        Ok(Preview {
            root: root.to_path_buf(),
            counts: vec![
                ("characters", count(&root.join("characters"), "png", false)),
                ("chats", count(&root.join("chats"), "jsonl", true)),
                (
                    "group chats",
                    count(&root.join("group chats"), "jsonl", false),
                ),
                (
                    "World Info books",
                    count(&root.join("worlds"), "json", false),
                ),
            ],
        })
    }

    fn import_folder<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<FolderImport, String>> {
        Box::pin(async move {
            let folder = st::StFolder::locate(path).map_err(|e| e.to_string())?;
            // import_all takes the snapshot before its first write.
            let report = st::import_all(store, user_id, &folder)
                .await
                .map_err(|e| e.to_string())?;
            Ok(FolderImport {
                snapshot: report.snapshot.clone(),
                lines: report_lines(&report),
            })
        })
    }

    fn read(
        &self,
        kind: DocKind,
        value: Value,
        name: Option<&str>,
        hint: Option<&str>,
    ) -> Result<Document, String> {
        let own_name = |v: &Value| v.get("name").and_then(Value::as_str).map(str::to_string);
        match kind {
            DocKind::Preset => {
                let mut data = value;
                let kind = match hint.filter(|k| !k.is_empty()) {
                    Some(k) => k.to_string(),
                    None => rt_core::preset::detect_kind(&data)
                        .ok_or(
                            "This file does not look like a SillyTavern preset. Pick its kind and import it again.",
                        )?
                        .to_string(),
                };
                let removed = st::documents::strip_credentials(&mut data);
                let name = name
                    .filter(|n| !n.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| own_name(&data));
                Ok(Document::Preset {
                    kind,
                    name,
                    data,
                    removed,
                })
            }
            DocKind::Lorebook => Ok(Document::Lorebook {
                name: name.map(str::to_string).or_else(|| own_name(&value)),
                data: value,
            }),
            DocKind::QuickReplies => st::quick_replies::parse_set(&value, name.unwrap_or_default())
                .map(Document::QuickReplies)
                .map_err(|e| format!("This is not a Quick Reply set: {e}.")),
            DocKind::RegexScripts => {
                let (scripts, skipped) = st::regex_scripts::parse_any(&value);
                if scripts.is_empty() && !skipped.is_empty() {
                    return Err(format!("Nothing was imported: {}.", skipped.join("; ")));
                }
                Ok(Document::RegexScripts { scripts, skipped })
            }
            DocKind::Theme => {
                let theme = st::themes::parse(&value)
                    .map_err(|e| format!("This is not a SillyTavern theme: {e}."))?;
                Ok(Document::Theme {
                    name: theme.name.clone().or_else(|| name.map(str::to_string)),
                    theme,
                })
            }
        }
    }

    fn memories_in(&self, lorebook: &Value) -> usize {
        st::memory_books::count(lorebook)
    }

    fn make_memories(
        &self,
        conn: &Connection,
        user_id: i64,
        lorebook_id: i64,
        base_rev: i64,
    ) -> rt_store::Result<MadeMemories> {
        let made = st::memory_books::convert(conn, user_id, lorebook_id, base_rev)?;
        Ok(MadeMemories {
            notes: st::memory_books::notes(&made),
            books: made.books,
            memories: made.memories,
            rev: made.rev,
        })
    }
}

fn json_file(name: &str, data: &Value) -> File {
    File {
        name: name.to_string(),
        ext: "json",
        mime: "application/json",
        body: data.to_string(),
    }
}

impl ExportTarget for SillyTavern {
    fn chat(&self, chat: &ExportChat) -> File {
        File {
            name: chat.title.clone(),
            ext: "jsonl",
            mime: "application/jsonl; charset=utf-8",
            body: st::export::to_st_jsonl(chat),
        }
    }

    // RustyTavern stores presets and lorebooks in SillyTavern's own layout,
    // with every imported field kept, so the export is the stored document.
    fn preset(&self, name: &str, data: &Value) -> File {
        json_file(name, data)
    }

    fn lorebook(&self, name: &str, data: &Value) -> File {
        json_file(name, data)
    }
}

impl MirrorDestination for SillyTavern {
    fn extension(&self) -> &'static str {
        "jsonl"
    }

    fn render_chat(&self, chat: &ExportChat) -> String {
        st::export::to_st_jsonl(chat)
    }
}
