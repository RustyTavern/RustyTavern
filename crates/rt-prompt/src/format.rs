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
    /// Context template: how the card and persona become the story part of
    /// the system turn. `{{description}}`, `{{personality}}`,
    /// `{{scenario}}`, `{{persona}}`, `{{char}}` and `{{user}}` are filled
    /// in; a line whose placeholders are all empty is left out. `None`
    /// uses the built-in layout.
    #[serde(default)]
    pub story: Option<String>,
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
            story: None,
        }
    }

    /// For chat-completion backends: no tags, since the backend applies
    /// the model's own template. `names` puts `Name: ` in front of turns,
    /// which group chats need to tell the characters apart.
    pub fn chat(names: bool) -> Format {
        Format {
            name: "chat".into(),
            names,
            ..Format::plain()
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
            story: None,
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
            story: None,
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
            story: None,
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
            story: None,
        }
    }

    pub fn gemma() -> Format {
        Format {
            name: "gemma".into(),
            // Gemma has no system role; the system text opens the first
            // user turn instead.
            system_prefix: "<start_of_turn>user\n".into(),
            system_suffix: "<end_of_turn>\n".into(),
            user_prefix: "<start_of_turn>user\n".into(),
            user_suffix: "<end_of_turn>\n".into(),
            char_prefix: "<start_of_turn>model\n".into(),
            char_suffix: "<end_of_turn>\n".into(),
            names: true,
            stop: vec!["<end_of_turn>".into(), "<start_of_turn>".into()],
            story: None,
        }
    }

    pub fn metharme() -> Format {
        Format {
            name: "metharme".into(),
            system_prefix: "<|system|>".into(),
            system_suffix: String::new(),
            user_prefix: "<|user|>".into(),
            user_suffix: String::new(),
            char_prefix: "<|model|>".into(),
            char_suffix: String::new(),
            names: true,
            stop: vec!["<|user|>".into(), "<|system|>".into()],
            story: None,
        }
    }

    pub const BUILT_IN: [&'static str; 7] = [
        "plain", "chatml", "mistral", "llama3", "alpaca", "gemma", "metharme",
    ];

    /// The built-in format that suits a model, from its name or file name
    /// (PRM-02). `None` when nothing matches; callers fall back to plain.
    pub fn detect(model: &str) -> Option<&'static str> {
        let m = model.to_ascii_lowercase().replace(['_', ' '], "-");
        let has = |keys: &[&str]| keys.iter().any(|k| m.contains(k));
        // Fine-tunes keep the base model in the name but often switch
        // templates, so known ChatML tunes come first.
        if has(&[
            "chatml",
            "magnum",
            "hermes",
            "dolphin",
            "qwen",
            "yi-",
            "openhermes",
        ]) {
            Some("chatml")
        } else if has(&["llama-3", "llama3", "l3-", "l3.", "l3-1", "llama-4"]) {
            Some("llama3")
        } else if has(&["gemma"]) {
            Some("gemma")
        } else if has(&["pygmalion", "metharme"]) {
            Some("metharme")
        } else if has(&[
            "mistral",
            "mixtral",
            "nemo",
            "ministral",
            "cydonia",
            "magistral",
            "devstral",
        ]) {
            Some("mistral")
        } else if has(&["alpaca"]) {
            Some("alpaca")
        } else {
            None
        }
    }

    /// The built-in format whose markers a chat template uses, e.g. the
    /// `template` Ollama reports for a model.
    pub fn detect_template(template: &str) -> Option<&'static str> {
        if template.contains("<|im_start|>") {
            Some("chatml")
        } else if template.contains("<|start_header_id|>") {
            Some("llama3")
        } else if template.contains("<start_of_turn>") {
            Some("gemma")
        } else if template.contains("[INST]") {
            Some("mistral")
        } else if template.contains("<|model|>") {
            Some("metharme")
        } else if template.contains("### Instruction") {
            Some("alpaca")
        } else {
            None
        }
    }

    pub fn by_name(name: &str) -> Option<Format> {
        Some(match name {
            "plain" => Format::plain(),
            "chatml" => Format::chatml(),
            "mistral" => Format::mistral(),
            "llama3" => Format::llama3(),
            "alpaca" => Format::alpaca(),
            "gemma" => Format::gemma(),
            "metharme" => Format::metharme(),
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

#[cfg(test)]
mod detect_tests {
    use super::Format;

    #[test]
    fn picks_by_model_name() {
        for (model, want) in [
            ("Cydonia-24B-v4zg-Q4_K_M.gguf", Some("mistral")),
            ("koboldcpp/Mistral-Nemo-Instruct-2407", Some("mistral")),
            ("Meta-Llama-3.1-8B-Instruct", Some("llama3")),
            ("L3-8B-Stheno-v3.2", Some("llama3")),
            ("magnum-v4-12b", Some("chatml")),
            ("qwen2.5:14b", Some("chatml")),
            ("gemma3:12b", Some("gemma")),
            ("pygmalion-2-13b", Some("metharme")),
            ("my-merge", None),
        ] {
            assert_eq!(Format::detect(model), want, "{model}");
        }
        assert_eq!(
            Format::detect_template("{{ .System }}<|im_start|>user"),
            Some("chatml")
        );
        for name in Format::BUILT_IN {
            assert_eq!(Format::by_name(name).unwrap().name, name);
        }
    }
}
