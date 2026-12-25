// SPDX-License-Identifier: AGPL-3.0-or-later

//! What sets the OpenAI-compatible services apart (GEN-10): which settings
//! each accepts, how it names them, and where it puts the model's thinking.
//! Built from the public API docs of each service.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{BackendError, Chunk, Finish, TextRequest};

/// A service reached through the OpenAI-compatible clients that needs its
/// own rules. Stored in [`crate::Caps`], so a proxy or another port keeps
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Mistral,
    Deepseek,
    Xai,
    Groq,
    Vllm,
    Tabbyapi,
}

impl Service {
    /// Hosted services are known by their address.
    pub fn from_host(host: Option<&str>) -> Option<Service> {
        match host? {
            "api.mistral.ai" => Some(Service::Mistral),
            "api.deepseek.com" => Some(Service::Deepseek),
            "api.x.ai" => Some(Service::Xai),
            "api.groq.com" => Some(Service::Groq),
            _ => None,
        }
    }

    /// The servers people run themselves name themselves in the model list.
    pub(crate) fn from_owner(owner: Option<&str>) -> Option<Service> {
        match owner? {
            "vllm" => Some(Service::Vllm),
            "tabbyAPI" => Some(Service::Tabbyapi),
            _ => None,
        }
    }

    /// Whether replies are only written through chat completions.
    pub fn chat_only(self) -> bool {
        !matches!(self, Service::Vllm | Service::Tabbyapi)
    }

    /// Neutral sampler names the service accepts, and its own for them.
    pub(crate) fn names(self) -> &'static [(&'static str, &'static str)] {
        match self {
            // Refuses any field it does not know.
            Service::Mistral => &[
                ("temperature", "temperature"),
                ("top_p", "top_p"),
                ("top_k", "top_k"),
                ("rep_pen", "repetition_penalty"),
                ("presence_penalty", "presence_penalty"),
                ("frequency_penalty", "frequency_penalty"),
                ("seed", "random_seed"),
            ],
            Service::Deepseek => &[("temperature", "temperature"), ("top_p", "top_p")],
            // The penalties are a 400 on current Grok models, and not
            // supported by any model on Groq.
            Service::Xai | Service::Groq => &[
                ("temperature", "temperature"),
                ("top_p", "top_p"),
                ("seed", "seed"),
            ],
            Service::Vllm => &[
                ("temperature", "temperature"),
                ("top_p", "top_p"),
                ("top_k", "top_k"),
                ("min_p", "min_p"),
                ("rep_pen", "repetition_penalty"),
                ("presence_penalty", "presence_penalty"),
                ("frequency_penalty", "frequency_penalty"),
                ("seed", "seed"),
            ],
            Service::Tabbyapi => &[
                ("temperature", "temperature"),
                ("top_p", "top_p"),
                ("top_k", "top_k"),
                ("min_p", "min_p"),
                ("top_a", "top_a"),
                ("typical_p", "typical"),
                ("tfs", "tfs"),
                ("rep_pen", "repetition_penalty"),
                ("rep_pen_range", "penalty_range"),
                ("presence_penalty", "presence_penalty"),
                ("frequency_penalty", "frequency_penalty"),
                ("dry_multiplier", "dry_multiplier"),
                ("dry_base", "dry_base"),
                ("dry_allowed_length", "dry_allowed_length"),
                ("xtc_probability", "xtc_probability"),
                ("xtc_threshold", "xtc_threshold"),
                ("mirostat", "mirostat_mode"),
                ("mirostat_tau", "mirostat_tau"),
                ("mirostat_eta", "mirostat_eta"),
            ],
        }
    }

    /// The highest temperature the service takes; more is an error there.
    fn max_temperature(self) -> Option<f64> {
        match self {
            Service::Mistral => Some(1.5),
            Service::Deepseek | Service::Xai | Service::Groq => Some(2.0),
            Service::Vllm | Service::Tabbyapi => None,
        }
    }

    /// The field that limits a chat reply's length.
    pub(crate) fn limit_field(self) -> &'static str {
        match self {
            Service::Xai | Service::Groq => "max_completion_tokens",
            _ => "max_tokens",
        }
    }

    /// How many stop sequences fit in a request to `model`.
    fn max_stops(self, model: &str) -> usize {
        match self {
            // Grok models that think refuse `stop`, and only the names of
            // the others say so.
            Service::Xai if !model.contains("non-reasoning") => 0,
            Service::Xai | Service::Groq | Service::Mistral => 4,
            Service::Deepseek => 16,
            Service::Vllm | Service::Tabbyapi => usize::MAX,
        }
    }

    /// The samplers and stop sequences of `req`, as this service takes them.
    pub(crate) fn settings(self, req: &TextRequest) -> Map<String, Value> {
        let mut out = match self {
            // These run the user's own model, with its own defaults.
            Service::Vllm | Service::Tabbyapi => {
                crate::map_samplers(&crate::without_random_seed(&req.samplers), self.names())
            }
            _ => crate::map_samplers(&crate::without_off(&req.samplers), self.names()),
        };
        if let Some(max) = self.max_temperature()
            && out
                .get("temperature")
                .and_then(Value::as_f64)
                .is_some_and(|t| t > max)
        {
            out.insert("temperature".into(), json!(max));
        }
        let stop: Vec<&String> = req
            .stop
            .iter()
            .filter(|s| !s.is_empty())
            .take(self.max_stops(req.model.as_deref().unwrap_or_default()))
            .collect();
        if !stop.is_empty() {
            out.insert("stop".into(), json!(stop));
        }
        out
    }
}

/// Reads the events of a chat completion stream: the reply, the model's
/// thinking wherever the service puts it, and why it stopped.
#[derive(Default)]
pub(crate) struct ChatReader {
    /// Groq puts some models' thinking in the reply, in `<think>` tags.
    tags: Option<ThinkTags>,
    wrote: bool,
    thought: bool,
}

impl ChatReader {
    pub(crate) fn new(service: Option<Service>) -> ChatReader {
        ChatReader {
            tags: (service == Some(Service::Groq)).then(ThinkTags::default),
            ..ChatReader::default()
        }
    }

    pub(crate) fn read(&mut self, v: &Value) -> Vec<Result<Chunk, BackendError>> {
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(delta) = choice.get("delta") {
            // vLLM renamed `reasoning_content` to `reasoning`; Groq uses
            // the new name, DeepSeek, xAI and TabbyAPI the old one.
            if let Some(t) = ["reasoning_content", "reasoning"]
                .iter()
                .find_map(|k| delta.get(*k).and_then(Value::as_str))
            {
                out.push(Chunk::Reasoning(t.to_string()));
            }
            match delta.get("content") {
                Some(Value::String(t)) => match &mut self.tags {
                    Some(tags) => out.extend(tags.push(t)),
                    None => out.push(Chunk::Text(t.clone())),
                },
                // Mistral sends a list of parts while the model thinks.
                Some(Value::Array(parts)) => out.extend(parts.iter().map(part)),
                _ => {}
            }
            let calls = crate::tools::openai_pieces(delta);
            // A call is an answer too, for the check on thinking below.
            self.wrote |= !calls.is_empty();
            out.extend(calls.into_iter().map(Chunk::ToolCall));
        }
        let reason = choice.get("finish_reason").and_then(Value::as_str);
        if reason.is_some()
            && let Some(tags) = &mut self.tags
        {
            out.extend(tags.flush());
        }
        out.retain(|c| match c {
            Chunk::Text(t) | Chunk::Reasoning(t) => !t.is_empty(),
            _ => true,
        });
        for c in &out {
            match c {
                Chunk::Text(t) => self.wrote |= !t.trim().is_empty(),
                Chunk::Reasoning(_) => self.thought = true,
                _ => {}
            }
        }
        let mut out: Vec<Result<Chunk, BackendError>> = out.into_iter().map(Ok).collect();
        if let Some(r) = reason {
            out.push(self.finish(r));
        }
        out
    }

    fn finish(&self, reason: &str) -> Result<Chunk, BackendError> {
        let failed = |m: &str| Err(BackendError::BadResponse(m.into()));
        match reason {
            "insufficient_system_resource" => failed(
                "the service ran out of capacity and stopped the reply; try again in a moment",
            ),
            "error" | "aborted" => {
                failed("the service stopped the reply because of an error on its side; try again")
            }
            "content_filter" if !self.wrote => {
                failed("the service's content filter blocked the reply")
            }
            _ => match Finish::parse(reason) {
                Finish::Length if self.thought && !self.wrote => failed(
                    "the model used the whole reply length for thinking and wrote no reply; raise the reply length, or pick a model that does not think",
                ),
                f => Ok(Chunk::Finish(f)),
            },
        }
    }
}

/// One part of a Mistral message: text, or thinking with parts of its own.
fn part(p: &Value) -> Chunk {
    let text = |p: &Value| {
        p.get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    match p.get("thinking").and_then(Value::as_array) {
        Some(inner) => Chunk::Reasoning(inner.iter().map(text).collect()),
        None => Chunk::Text(text(p)),
    }
}

/// Splits a reply that opens with `<think>...</think>` as it streams. Tags
/// anywhere else are part of the reply.
#[derive(Default)]
struct ThinkTags {
    state: ThinkState,
    /// Text that may be the start of a tag.
    held: String,
}

#[derive(Default, PartialEq)]
enum ThinkState {
    #[default]
    Start,
    Thinking,
    Reply,
}

impl ThinkTags {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";

    fn push(&mut self, t: &str) -> Vec<Chunk> {
        let mut out = Vec::new();
        self.held.push_str(t);
        if self.state == ThinkState::Start {
            let seen = self.held.trim_start();
            if let Some(rest) = seen.strip_prefix(Self::OPEN) {
                self.held = rest.to_string();
                self.state = ThinkState::Thinking;
            } else if Self::OPEN.starts_with(seen) {
                return out;
            } else {
                self.state = ThinkState::Reply;
            }
        }
        if self.state == ThinkState::Thinking {
            if let Some(at) = self.held.find(Self::CLOSE) {
                out.push(Chunk::Reasoning(self.held[..at].to_string()));
                self.held.drain(..at + Self::CLOSE.len());
                self.state = ThinkState::Reply;
            } else {
                // Keep back what may be the start of the closing tag.
                let keep = (1..Self::CLOSE.len())
                    .rev()
                    .find(|n| self.held.ends_with(&Self::CLOSE[..*n]))
                    .unwrap_or(0);
                let send = self.held.len() - keep;
                out.push(Chunk::Reasoning(self.held.drain(..send).collect()));
                return out;
            }
        }
        out.push(Chunk::Text(std::mem::take(&mut self.held)));
        out
    }

    /// What was held back when the stream ends.
    fn flush(&mut self) -> Vec<Chunk> {
        let rest = std::mem::take(&mut self.held);
        vec![if self.state == ThinkState::Thinking {
            Chunk::Reasoning(rest)
        } else {
            Chunk::Text(rest)
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(model: &str) -> TextRequest {
        let samplers = json!({
            "temperature": 1.8, "top_p": 0.9, "top_k": 40, "min_p": 0.05, "top_a": 0.1,
            "typical_p": 0.9, "rep_pen": 1.1, "rep_pen_range": 512, "presence_penalty": 0.2,
            "frequency_penalty": 0.3, "seed": 7, "dry_multiplier": 0.8, "mirostat": 2,
        });
        TextRequest {
            model: Some(model.into()),
            samplers: samplers.as_object().unwrap().clone(),
            stop: (0..20).map(|i| format!("s{i}")).collect(),
            ..TextRequest::default()
        }
    }

    fn keys(s: Service, model: &str) -> Vec<String> {
        let mut k: Vec<String> = s.settings(&req(model)).keys().cloned().collect();
        k.sort();
        k
    }

    #[test]
    fn a_sampler_that_is_off_goes_only_to_services_with_defaults_of_their_own() {
        let mut r = req("m");
        for (k, v) in [
            ("top_k", json!(0)),
            ("top_p", json!(1)),
            ("seed", json!(-1)),
        ] {
            r.samplers.insert(k.into(), v);
        }
        let mistral = Service::Mistral.settings(&r);
        for k in ["top_k", "top_p", "random_seed"] {
            assert_eq!(mistral.get(k), None);
        }
        let vllm = Service::Vllm.settings(&r);
        assert_eq!((&vllm["top_k"], vllm.get("seed")), (&json!(0), None));
    }

    #[test]
    fn only_settings_the_service_takes_are_sent() {
        assert_eq!(
            keys(Service::Mistral, "m"),
            [
                "frequency_penalty",
                "presence_penalty",
                "random_seed",
                "repetition_penalty",
                "stop",
                "temperature",
                "top_k",
                "top_p"
            ]
        );
        assert_eq!(
            keys(Service::Deepseek, "m"),
            ["stop", "temperature", "top_p"]
        );
        assert_eq!(
            keys(Service::Xai, "grok-4.7"),
            ["seed", "temperature", "top_p"]
        );
        assert_eq!(
            keys(Service::Xai, "grok-4-fast-non-reasoning"),
            ["seed", "stop", "temperature", "top_p"]
        );
        assert_eq!(
            keys(Service::Groq, "m"),
            ["seed", "stop", "temperature", "top_p"]
        );
        let vllm = keys(Service::Vllm, "m");
        assert!(vllm.contains(&"min_p".into()) && !vllm.contains(&"top_a".into()));
        let tabby = Service::Tabbyapi.settings(&req("m"));
        assert_eq!(tabby["penalty_range"], 512);
        assert_eq!(tabby["mirostat_mode"], 2);
        assert_eq!(tabby["dry_multiplier"], 0.8);
        assert!(tabby.get("seed").is_none());
    }

    #[test]
    fn values_are_kept_in_range() {
        let s = |s: Service| s.settings(&req("m"));
        assert_eq!(s(Service::Mistral)["temperature"], 1.5);
        assert_eq!(s(Service::Deepseek)["temperature"], 1.8);
        assert_eq!(s(Service::Groq)["stop"].as_array().unwrap().len(), 4);
        assert_eq!(s(Service::Deepseek)["stop"].as_array().unwrap().len(), 16);
        assert_eq!(s(Service::Vllm)["stop"].as_array().unwrap().len(), 20);
    }

    fn read(service: Service, events: &[Value]) -> Vec<Result<Chunk, String>> {
        let mut r = ChatReader::new(Some(service));
        events
            .iter()
            .flat_map(|v| r.read(v))
            .map(|c| c.map_err(|e| e.to_string()))
            .collect()
    }

    fn delta(d: Value) -> Value {
        json!({"choices": [{"index": 0, "delta": d, "finish_reason": null}]})
    }

    fn end(reason: &str) -> Value {
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
    }

    fn text(t: &str) -> Result<Chunk, String> {
        Ok(Chunk::Text(t.into()))
    }

    fn thought(t: &str) -> Result<Chunk, String> {
        Ok(Chunk::Reasoning(t.into()))
    }

    #[test]
    fn thinking_is_read_under_each_name() {
        for name in ["reasoning_content", "reasoning"] {
            assert_eq!(
                read(
                    Service::Vllm,
                    &[
                        delta(json!({name: "hm", "content": null})),
                        delta(json!({"content": "Hi"})),
                        end("stop"),
                    ]
                ),
                [thought("hm"), text("Hi"), Ok(Chunk::Finish(Finish::Stop))]
            );
        }
        let think = json!({"type": "thinking", "thinking": [{"type": "text", "text": "hm"}]});
        assert_eq!(
            read(
                Service::Mistral,
                &[
                    delta(json!({"content": [think]})),
                    delta(json!({"content": [{"type": "text", "text": "H"}]})),
                    delta(json!({"content": "i"})),
                    end("length"),
                ]
            ),
            [
                thought("hm"),
                text("H"),
                text("i"),
                Ok(Chunk::Finish(Finish::Length))
            ]
        );
    }

    #[test]
    fn think_tags_split_across_events() {
        let run = |parts: &[&str]| {
            let mut ev: Vec<Value> = parts.iter().map(|p| delta(json!({"content": p}))).collect();
            ev.push(end("stop"));
            let (mut th, mut tx) = (String::new(), String::new());
            for c in read(Service::Groq, &ev) {
                match c.unwrap() {
                    Chunk::Reasoning(t) => th.push_str(&t),
                    Chunk::Text(t) => tx.push_str(&t),
                    _ => {}
                }
            }
            (th, tx)
        };
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            run(&["\n<th", "ink>a <", "b </thi", "nk>Hi", " <think>x"]),
            s("a <b ", "Hi <think>x")
        );
        assert_eq!(run(&["Hi ", "there"]), s("", "Hi there"));
        assert_eq!(run(&["<", "3 you"]), s("", "<3 you"));
        assert_eq!(run(&["<thi"]), s("", "<thi"));
        assert_eq!(run(&["<think>caf\u{e9} </th"]), s("caf\u{e9} </th", ""));
    }

    #[test]
    fn stops_that_need_an_explanation_are_errors() {
        let last = |ev: &[Value]| read(Service::Deepseek, ev).pop().unwrap();
        assert!(
            last(&[delta(json!({"reasoning_content": "hm"})), end("length")])
                .unwrap_err()
                .contains("raise the reply length")
        );
        assert!(
            last(&[end("insufficient_system_resource")])
                .unwrap_err()
                .contains("try again")
        );
        assert!(last(&[end("content_filter")]).is_err());
        assert_eq!(
            last(&[delta(json!({"content": "a"})), end("content_filter")]),
            Ok(Chunk::Finish(Finish::Other))
        );
    }
}
