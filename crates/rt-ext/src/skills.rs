// SPDX-License-Identifier: AGPL-3.0-or-later

//! Skills (EXT-04): folders with a `SKILL.md` that tells a model how to do
//! something. The model sees the name and description of each and loads the
//! rest with the tool `load_skill` when it needs it. Skills are text:
//! nothing in the folder is run.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use rt_gen::tools::ToolSpec;
use rt_store::skills::{self as store, MAIN, NewSkill, Skill};
use rt_store::{Store, StoreError};
use serde_json::{Map, Value, json};

use crate::tools::{Caller, Outcome, Permission, Source, Tool};

const MAX_FILES: usize = 200;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 1024;

fn invalid<T>(why: impl Into<String>) -> Result<T, StoreError> {
    Err(StoreError::Invalid(why.into()))
}

/// Reads the files of a skill folder, whatever folder they are in.
pub fn read(files: Vec<(String, String)>) -> Result<NewSkill, StoreError> {
    if files.len() > MAX_FILES {
        return invalid(format!("A skill can have at most {MAX_FILES} files."));
    }
    if files.iter().map(|(p, t)| p.len() + t.len()).sum::<usize>() > MAX_BYTES {
        return invalid("A skill can be at most 2 MB.");
    }
    let files: Vec<(String, String)> = files
        .into_iter()
        .map(|(p, t)| (p.replace('\\', "/").trim_start_matches('/').to_string(), t))
        .collect();
    // The one closest to the top; a skill may have others among its examples.
    let main = files
        .iter()
        .map(|(p, _)| p.as_str())
        .filter(|p| {
            p.rsplit('/')
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case(MAIN))
        })
        .min_by_key(|p| (p.matches('/').count(), p.len()));
    let Some(main) = main else {
        return invalid("There is no SKILL.md in this folder. Choose the folder that has one.");
    };
    let folder = main[..main.len() - MAIN.len()].to_string();
    let main = main.to_string();
    let mut own: Vec<(String, String)> = Vec::new();
    for (path, text) in files {
        let path = if path == main {
            MAIN.to_string()
        } else {
            match path.strip_prefix(&folder) {
                Some(p) => p.to_string(),
                None => continue,
            }
        };
        if own.iter().any(|(p, _)| *p == path) {
            return invalid(format!("The file {path} is there twice."));
        }
        own.push((path, text));
    }
    let head = own
        .iter()
        .find(|(p, _)| p == MAIN)
        .and_then(|(_, t)| split(t).0);
    let Some(head) = head else {
        return invalid(
            "SKILL.md has to start with a block between two lines of ---, with a name and a \
             description.",
        );
    };
    let field = |name: &str| field(head, name).filter(|v| !v.is_empty());
    let (Some(name), Some(description)) = (field("name"), field("description")) else {
        return invalid("SKILL.md needs a name and a description at its top.");
    };
    if name.chars().count() > MAX_NAME_CHARS || name.contains('\n') {
        return invalid(format!(
            "The name of a skill is one line of at most {MAX_NAME_CHARS} characters."
        ));
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return invalid(format!(
            "The description of a skill can have at most {MAX_DESCRIPTION_CHARS} characters. It \
             is part of every prompt."
        ));
    }
    Ok(NewSkill {
        name,
        description,
        files: own,
    })
}

/// The front matter of a SKILL.md and the instructions after it.
fn split(text: &str) -> (Option<&str>, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text
        .strip_prefix("---")
        .and_then(|r| r.trim_start_matches([' ', '\t', '\r']).strip_prefix('\n'))
    else {
        return (None, text);
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..at]), rest[at + line.len()..].trim_start());
        }
        at += line.len();
    }
    (None, text)
}

/// One text field at the top level of the front matter. This reads the parts
/// of YAML that skills use for text, and also plain text with a colon in it,
/// which many skills have and YAML refuses.
fn field(head: &str, name: &str) -> Option<String> {
    let mut lines = head.lines();
    let first = lines.find_map(|l| l.strip_prefix(name)?.trim_start().strip_prefix(':'))?;
    let first = first.trim();
    // Indented lines belong to the field, and so do empty ones among them.
    let more: Vec<&str> = lines
        .take_while(|l| l.trim().is_empty() || l.starts_with([' ', '\t']))
        .map(str::trim)
        .collect();
    let folded = |parts: &[&str]| {
        parts
            .split(|l| l.is_empty())
            .filter(|p| !p.is_empty())
            .map(|p| p.join(" "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if first.starts_with('|') {
        return Some(more.join("\n").trim().to_string());
    }
    if first.starts_with('>') {
        return Some(folded(&more));
    }
    let mut parts = vec![first];
    parts.extend(&more);
    let text = folded(&parts);
    let quoted = |q: char| {
        text.strip_prefix(q)
            .and_then(|t| t.strip_suffix(q))
            .map(str::to_string)
    };
    Some(if let Some(t) = quoted('"') {
        serde_json::from_str(&text).unwrap_or(t)
    } else if let Some(t) = quoted('\'') {
        t.replace("''", "'")
    } else {
        match text.find(" #") {
            Some(at) => text[..at].trim_end().to_string(),
            None => text,
        }
    })
}

/// Offers `load_skill` to an account with a skill that is on.
pub struct Skills;

impl Source for Skills {
    fn tools<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
    ) -> BoxFuture<'a, rt_store::Result<Vec<Arc<dyn Tool>>>> {
        Box::pin(async move {
            let mut skills = store.read(move |c| store::list(c, user_id)).await?;
            skills.retain(|s| s.enabled);
            if skills.is_empty() {
                return Ok(Vec::new());
            }
            let tool: Arc<dyn Tool> = Arc::new(LoadSkill {
                store: store.clone(),
                skills,
            });
            Ok(vec![tool])
        })
    }
}

struct LoadSkill {
    store: Store,
    skills: Vec<Skill>,
}

impl Tool for LoadSkill {
    fn spec(&self) -> ToolSpec {
        let mut description = String::from(
            "Loads the instructions of a skill. Load one before you do what it is for, or when \
             the user asks for it by name. The skills are:",
        );
        for s in &self.skills {
            description.push_str(&format!(
                "\n- {}: {}",
                s.name,
                s.description.replace('\n', " ")
            ));
        }
        let names: Vec<&str> = self.skills.iter().map(|s| s.name.as_str()).collect();
        ToolSpec {
            name: "load_skill".into(),
            description,
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "enum": names, "description": "The skill." },
                    "file": {
                        "type": "string",
                        "description": "Another file of the skill to read, by the path its \
                                        instructions give. Leave it out for the instructions.",
                    },
                },
                "required": ["name"],
            }),
        }
    }

    fn label(&self) -> String {
        "Load skill".into()
    }

    /// Reading what the user added themselves needs no question. Turning
    /// the skill off takes it away.
    fn fixed(&self) -> Option<Permission> {
        Some(Permission::Always)
    }

    fn call(&self, caller: Caller, arguments: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        let text = |k: &str| {
            let v = arguments.get(k).and_then(Value::as_str).map(str::trim);
            v.filter(|v| !v.is_empty()).map(str::to_string)
        };
        let wanted = text("name").unwrap_or_default();
        let file = text("file").map(|f| f.trim_start_matches("./").to_string());
        let skill = self.skills.iter().find(|s| s.name == wanted).cloned();
        let store = self.store.clone();
        Box::pin(async move {
            let Some(skill) = skill else {
                return Outcome::Failed(format!("There is no skill named {wanted:?}."));
            };
            let path = file.unwrap_or_else(|| MAIN.into());
            let (name, p) = (skill.name.clone(), path.clone());
            let found = store
                .read(move |c| store::file(c, caller.user_id, &name, &p))
                .await;
            let others: Vec<&str> = skill
                .files
                .iter()
                .map(String::as_str)
                .filter(|f| *f != MAIN)
                .collect();
            match found {
                Ok(Some(text)) if path == MAIN => {
                    let mut out = split(&text).1.to_string();
                    if !others.is_empty() {
                        out.push_str(&format!("\n\nFiles of this skill: {}", others.join(", ")));
                    }
                    Outcome::Done(out)
                }
                Ok(Some(text)) => Outcome::Done(text),
                Ok(None) => Outcome::Failed(format!(
                    "The skill has no file {path:?}. It has: {}.",
                    others.join(", ")
                )),
                Err(e) => {
                    tracing::error!(error = %e, "could not read a skill");
                    Outcome::Failed("The skill could not be read.".into())
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(text: &str) -> Result<NewSkill, StoreError> {
        read(vec![("SKILL.md".into(), text.into())])
    }

    #[test]
    fn descriptions_as_people_write_them() {
        for (head, want) in [
            ("description: Use when: always", "Use when: always"),
            ("description: \"Say \\\"hi\\\"\"", "Say \"hi\""),
            ("description: 'It''s fine'", "It's fine"),
            ("description: >-\n  one\n  two\n\n  three", "one two\nthree"),
            ("description: |\n  one\n  two", "one\ntwo"),
            ("description: one\n  two", "one two"),
            ("description: one # not this", "one"),
        ] {
            let s = skill(&format!("---\nname: a\n{head}\nlicense: MIT\n---\nBody")).unwrap();
            assert_eq!(s.description, want, "{head}");
        }
    }

    #[test]
    fn a_folder_without_a_usable_skill_is_refused() {
        for bad in [
            "No front matter",
            "---\nname: a\ndescription: b\n",
            "---\nname: a\n---\n",
            "---\ndescription: b\n---\n",
            "---\nmetadata:\n  name: a\ndescription: b\n---\n",
        ] {
            assert!(skill(bad).is_err(), "{bad}");
        }
        assert!(read(vec![("a/README.md".into(), String::new())]).is_err());
        let long = "x".repeat(MAX_DESCRIPTION_CHARS + 1);
        assert!(skill(&format!("---\nname: a\ndescription: {long}\n---\n")).is_err());
    }

    #[test]
    fn paths_start_at_the_skill() {
        let main = "\u{feff}---\r\nname: verse\r\ndescription: d\r\n---\r\nWrite.";
        let s = read(vec![
            ("pack/verse/forms/SKILL.md".into(), "an example".into()),
            ("pack\\verse\\skill.md".into(), main.into()),
            ("pack/verse/forms/haiku.md".into(), "5 7 5".into()),
            ("pack/README.md".into(), "not part of it".into()),
        ])
        .unwrap();
        let paths: Vec<&str> = s.files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["forms/SKILL.md", "SKILL.md", "forms/haiku.md"]);
        assert_eq!(split(main).1, "Write.");
    }
}
