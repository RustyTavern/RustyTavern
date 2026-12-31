// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reply settings, read from the snapshot a job was queued with.

use rt_prompt::Format;
use serde_json::Value;

/// Reply length when no setting gives one, in tokens.
const DEFAULT_MAX_TOKENS: u64 = 300;
/// Context size when neither a setting nor the backend gives one.
const DEFAULT_CONTEXT: u64 = 4096;

pub fn setting<'a>(req: &'a Value, key: &str) -> Option<&'a Value> {
    req.get("settings").and_then(|s| s.get(key))
}

/// How many of the newest messages stay in the history even when a summary
/// or a memory covers them (`history_keep_newest`). At least one, so the
/// model always sees what it answers.
pub(super) fn keep_newest(req: &Value) -> usize {
    setting(req, "history_keep_newest")
        .and_then(Value::as_f64)
        // Rounded down, as the page does.
        .map_or(1, |n| n.max(1.0) as usize)
}

/// The instruct format for a job (PRM-02): a built-in or custom format by
/// name, a whole format object, or `auto` (the default), which picks by
/// the model name and falls back to plain.
pub fn format_from(req: &Value, model: Option<&str>) -> Format {
    let custom = |name: &str| {
        setting(req, "instruct_templates")
            .and_then(|t| t.get(name))
            .and_then(|f| serde_json::from_value::<Format>(f.clone()).ok())
    };
    match setting(req, "instruct_format") {
        Some(Value::String(name)) if name != "auto" => custom(name)
            .or_else(|| Format::by_name(name))
            .unwrap_or_default(),
        Some(obj @ Value::Object(_)) => serde_json::from_value(obj.clone()).unwrap_or_default(),
        _ => model
            .and_then(Format::detect)
            .and_then(Format::by_name)
            .unwrap_or_default(),
    }
}

/// The context size of a job: its setting, held to what the backend
/// reported. A backend that reports none (OpenAI's model list) sets no
/// limit, so the setting stands.
pub fn context_length(req: &Value, caps: &Value) -> u64 {
    let reported = |key: &str| caps.get(key).and_then(Value::as_u64);
    let of_backend = reported("context_length");
    let limit = reported("max_context_length").or(of_backend);
    match setting(req, "context_length").and_then(Value::as_u64) {
        // Requests carry it as a u32.
        Some(set) => set.min(limit.unwrap_or(u32::MAX.into())),
        // A server that moved and could not be checked has only a limit.
        None => of_backend.unwrap_or(DEFAULT_CONTEXT.min(limit.unwrap_or(DEFAULT_CONTEXT))),
    }
}

/// The model and sizes of one request.
pub(crate) struct Limits {
    pub(super) model: Option<String>,
    pub(super) context_length: u64,
    pub(super) max_tokens: u64,
}

impl Limits {
    /// The job's settings, held to what the backend reported (`caps`).
    pub(super) fn of(req: &Value, caps: &Value) -> Limits {
        let context_length = context_length(req, caps);
        let model = setting(req, "model")
            .and_then(Value::as_str)
            .or_else(|| caps.get("model").and_then(Value::as_str))
            .map(str::to_string);
        let max_tokens = setting(req, "max_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_MAX_TOKENS)
            .min(context_length / 2);
        Limits {
            model,
            context_length,
            max_tokens,
        }
    }

    /// Leaves room to write a revised message whole (AST-07): a quarter
    /// more than the original's `tokens`, within half the context.
    pub(super) fn fit_revision(&mut self, tokens: u64) {
        self.max_tokens = self
            .max_tokens
            .max((tokens + tokens.div_ceil(4)).min(self.context_length / 2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_context_setting_is_held_only_to_a_reported_size() {
        let of = |set: Value, caps: Value| {
            context_length(&json!({"settings": {"context_length": set}}), &caps)
        };
        let none = json!({"context_length": null});
        assert_eq!(of(json!(32000), none.clone()), 32000);
        assert_eq!(of(json!(1u64 << 40), none.clone()), u64::from(u32::MAX));
        assert_eq!(of(Value::Null, none), DEFAULT_CONTEXT);
        assert_eq!(of(json!(32000), json!({"context_length": 8192})), 8192);
        let caps = json!({"context_length": 8192, "max_context_length": 16384});
        assert_eq!(of(json!(32000), caps.clone()), 16384);
        assert_eq!(of(Value::Null, caps), 8192);
        // Its server moved and could not be checked there.
        let caps = json!({"unchecked": true, "max_context_length": 2000});
        assert_eq!(of(json!(32000), caps.clone()), 2000);
        assert_eq!(of(Value::Null, caps), 2000);
    }

    #[test]
    fn a_revision_gets_room_for_the_whole_message() {
        let fit = |tokens| {
            let mut l = Limits {
                model: None,
                context_length: 4096,
                max_tokens: 300,
            };
            l.fit_revision(tokens);
            l.max_tokens
        };
        assert_eq!(fit(100), 300, "the setting is never lowered");
        assert_eq!(fit(1000), 1250);
        assert_eq!(fit(1001), 1252);
        assert_eq!(fit(3000), 2048, "half the context at most");
    }
}
