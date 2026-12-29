// SPDX-License-Identifier: AGPL-3.0-or-later

//! The numbers in a SillyTavern preset file, as the settings they stand
//! for (PRM-06): `sampler.<name>`, `max_tokens` and `context_length`. The
//! format is SillyTavern's documented preset JSON.

use serde_json::{Map, Value};

/// Text completion fields and the samplers they are.
const TEXT_SAMPLERS: &[(&str, &str)] = &[
    ("temp", "temperature"),
    ("top_p", "top_p"),
    ("top_k", "top_k"),
    ("min_p", "min_p"),
    ("top_a", "top_a"),
    ("typical_p", "typical_p"),
    ("tfs", "tfs"),
    ("rep_pen", "rep_pen"),
    ("rep_pen_range", "rep_pen_range"),
    ("rep_pen_slope", "rep_pen_slope"),
    ("presence_pen", "presence_penalty"),
    ("freq_pen", "frequency_penalty"),
    ("mirostat_mode", "mirostat"),
    ("mirostat_tau", "mirostat_tau"),
    ("mirostat_eta", "mirostat_eta"),
    ("dry_multiplier", "dry_multiplier"),
    ("dry_base", "dry_base"),
    ("dry_allowed_length", "dry_allowed_length"),
    ("dry_penalty_last_n", "dry_range"),
    ("xtc_threshold", "xtc_threshold"),
    ("xtc_probability", "xtc_probability"),
    ("seed", "seed"),
];

/// Chat completion fields and the samplers they are.
const CHAT_SAMPLERS: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("top_k", "top_k"),
    ("min_p", "min_p"),
    ("top_a", "top_a"),
    ("repetition_penalty", "rep_pen"),
    ("presence_penalty", "presence_penalty"),
    ("frequency_penalty", "frequency_penalty"),
    ("seed", "seed"),
];

/// The settings a preset file of this kind holds. Kinds without numbers give
/// nothing, and fields RustyTavern has no setting for are left out.
pub fn of(kind: &str, doc: &Value) -> Map<String, Value> {
    let (samplers, length, context) = match kind {
        "text_completion" => (TEXT_SAMPLERS, "genamt", "max_length"),
        "chat_completion" => (CHAT_SAMPLERS, "openai_max_tokens", "openai_max_context"),
        _ => return Map::new(),
    };
    let number = |field: &str| doc.get(field).filter(|v| v.is_number());
    let mut out = Map::new();
    for (from, to) in samplers {
        if let Some(v) = number(from) {
            out.insert(format!("sampler.{to}"), v.clone());
        }
    }
    for (from, to) in [(length, "max_tokens"), (context, "context_length")] {
        if let Some(n) = number(from).and_then(Value::as_u64).filter(|n| *n > 0) {
            out.insert(to.into(), n.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_chat_completion_file() {
        let doc = json!({
            "temperature": 0.9, "top_p": 1, "top_k": 0, "min_p": 0.05, "top_a": 0.0,
            "repetition_penalty": 1.1, "presence_penalty": 0, "frequency_penalty": 0.2,
            "seed": -1, "openai_max_context": 16384, "openai_max_tokens": 500,
            "stream_openai": true,
        });
        assert_eq!(
            Value::Object(of("chat_completion", &doc)),
            json!({
                "sampler.temperature": 0.9, "sampler.top_p": 1, "sampler.top_k": 0,
                "sampler.min_p": 0.05, "sampler.top_a": 0.0, "sampler.rep_pen": 1.1,
                "sampler.presence_penalty": 0, "sampler.frequency_penalty": 0.2,
                "sampler.seed": -1, "context_length": 16384, "max_tokens": 500,
            })
        );
    }

    #[test]
    fn a_text_completion_file() {
        let doc = json!({"temp": 0.7, "top_k": 0, "genamt": 250, "max_length": 8192, "flag": 1,
                         "dry_penalty_last_n": 2048});
        assert_eq!(
            Value::Object(of("text_completion", &doc)),
            json!({"sampler.temperature": 0.7, "sampler.top_k": 0, "sampler.dry_range": 2048, "max_tokens": 250,
                   "context_length": 8192})
        );
    }

    #[test]
    fn values_that_cannot_be_used_are_left_out() {
        let doc = json!({"temperature": "hot", "openai_max_context": 0, "openai_max_tokens": -5});
        assert!(of("chat_completion", &doc).is_empty());
        assert!(of("generation", &json!({"temperature": 1.0})).is_empty());
        assert!(of("chat_completion", &Value::Null).is_empty());
    }
}
