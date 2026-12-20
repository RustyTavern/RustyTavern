// SPDX-License-Identifier: AGPL-3.0-or-later

//! Instruct formats: how each turn is wrapped for a text-completion model.
//! The built-in ones follow the published chat templates of the model
//! families they are named after.

use serde::{Deserialize, Serialize};

use crate::Role;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub name: String,
    pub system_prefix: String,
    pub system_suffix: String,
    pub user_prefix: String,
    pub user_suffix: String,
    pub char_prefix: String,
    pub char_suffix: String,
    /// Put `Name: ` in front of user and character turns.
    pub names: bool,
    /// Extra stop strings besides the other speaker's name.
    pub stop: Vec<String>,
}

impl Default for Format {
    fn default() -> Self {
        Format::plain()
    }
}

impl Format {
    /// No instruct tags: a plain transcript, `Name: text` per line.
    pub fn plain() -> Format {
        Format {
            name: "plain".into(),
            system_prefix: String::new(),
            system_suffix: "\n".into(),
            user_prefix: String::new(),
            user_suffix: "\n".into(),
            char_prefix: String::new(),
            char_suffix: "\n".into(),
            names: true,
            stop: vec![],
        }
    }

    pub fn chatml() -> Format {
        Format {
            name: "chatml".into(),
            system_prefix: "<|im_start|>system\n".into(),
            system_suffix: "<|im_end|>\n".into(),
            user_prefix: "<|im_start|>user\n".into(),
            user_suffix: "<|im_end|>\n".into(),
            char_prefix: "<|im_start|>assistant\n".into(),
            char_suffix: "<|im_end|>\n".into(),
            names: true,
            stop: vec!["<|im_end|>".into(), "<|im_start|>".into()],
        }
    }

    pub fn mistral() -> Format {
        Format {
            name: "mistral".into(),
            system_prefix: "[SYSTEM_PROMPT]".into(),
            system_suffix: "[/SYSTEM_PROMPT]".into(),
            user_prefix: "[INST]".into(),
            user_suffix: "[/INST]".into(),
            char_prefix: String::new(),
            char_suffix: "</s>".into(),
            names: true,
            stop: vec!["</s>".into(), "[INST]".into()],
        }
    }

    pub fn llama3() -> Format {
        Format {
            name: "llama3".into(),
            system_prefix: "<|start_header_id|>system<|end_header_id|>\n\n".into(),
            system_suffix: "<|eot_id|>".into(),
            user_prefix: "<|start_header_id|>user<|end_header_id|>\n\n".into(),
            user_suffix: "<|eot_id|>".into(),
            char_prefix: "<|start_header_id|>assistant<|end_header_id|>\n\n".into(),
            char_suffix: "<|eot_id|>".into(),
            names: true,
            stop: vec!["<|eot_id|>".into()],
        }
    }

    pub fn alpaca() -> Format {
        Format {
            name: "alpaca".into(),
            system_prefix: String::new(),
            system_suffix: "\n\n".into(),
            user_prefix: "### Instruction:\n".into(),
            user_suffix: "\n\n".into(),
            char_prefix: "### Response:\n".into(),
            char_suffix: "\n\n".into(),
            names: true,
            stop: vec!["### Instruction:".into()],
        }
    }

    pub const BUILT_IN: [&'static str; 5] = ["plain", "chatml", "mistral", "llama3", "alpaca"];

    pub fn by_name(name: &str) -> Option<Format> {
        Some(match name {
            "plain" => Format::plain(),
            "chatml" => Format::chatml(),
            "mistral" => Format::mistral(),
            "llama3" => Format::llama3(),
            "alpaca" => Format::alpaca(),
            _ => return None,
        })
    }

    fn affixes(&self, role: Role) -> (&str, &str) {
        match role {
            Role::System => (&self.system_prefix, &self.system_suffix),
            Role::User => (&self.user_prefix, &self.user_suffix),
            Role::Character => (&self.char_prefix, &self.char_suffix),
        }
    }

    fn name_tag(&self, role: Role, name: &str) -> String {
        if self.names && role != Role::System && !name.is_empty() {
            format!("{name}: ")
        } else {
            String::new()
        }
    }

    /// One complete turn. `_last` is reserved for formats that end the
    /// final turn differently.
    pub fn wrap(&self, role: Role, name: &str, text: &str, _last: bool) -> String {
        let (pre, suf) = self.affixes(role);
        format!("{pre}{}{}{suf}", self.name_tag(role, name), text.trim_end())
    }

    /// The start of a turn the model will write.
    pub fn open(&self, role: Role, name: &str) -> String {
        let (pre, _) = self.affixes(role);
        format!("{pre}{}", self.name_tag(role, name).trim_end())
    }

    /// An unfinished turn the model carries on from.
    pub fn resume(&self, role: Role, name: &str, text: &str) -> String {
        let (pre, _) = self.affixes(role);
        format!("{pre}{}{}", self.name_tag(role, name), text.trim_end())
    }

    /// Stop strings for a reply by `speaker`: the other speaker starting a
    /// line, plus the format's own end markers.
    pub fn stop(&self, other: &str, _speaker: &str) -> Vec<String> {
        let mut out = self.stop.clone();
        if !other.is_empty() {
            out.push(format!("\n{other}:"));
        }
        out
    }
}
