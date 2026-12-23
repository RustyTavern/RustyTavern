// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: skills (EXT-04).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/skills`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Skill {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    /// Paths of its files, the instructions first.
    pub files: Vec<String>,
    pub rev: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillFile {
    pub path: String,
    pub text: String,
}

/// `POST /api/skills`: the files of a folder with a `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AddSkill {
    pub op_id: String,
    pub files: Vec<SkillFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AddedSkill {
    pub skill: Skill,
    /// An older skill with this name went to the trash.
    pub replaced: bool,
}

/// `POST /api/skills/{id}/update`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateSkill {
    pub op_id: String,
    pub base_rev: i64,
    pub enabled: bool,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; Skill, SkillFile, AddSkill, AddedSkill, UpdateSkill]
}
