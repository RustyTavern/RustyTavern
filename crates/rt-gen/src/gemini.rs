// SPDX-License-Identifier: AGPL-3.0-or-later

//! Google's Gemini API (GEN-06): `streamGenerateContent` with server-sent
//! events. The key goes in `x-goog-api-key`. A reply the API blocks is
//! reported as an error instead of ending empty.

use serde_json::{Map, Value, json};

use crate::chat::{Role, split};
use crate::tools::CallPiece;
use crate::{BackendError, Caps, Chunk, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream};

fn request(target: &Target, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    match &target.key {
        Some(k) => rb.header("x-goog-api-key", k.trim()),
        None => rb,
    }
}

/// The API root: the address as entered when it ends in a version
/// (`/v1beta/`), otherwise that address plus `v1beta/`.
pub fn api_root(target: &Target) -> url::Url {
    let last = target
        .api
        .path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    let versioned = last.len() >= 2
        && last.starts_with('v')
        && last[1..].starts_with(|c: char| c.is_ascii_digit());
    if versioned {
        target.api.clone()
    } else {
        target
            .api
            .join("v1beta/")
            .unwrap_or_else(|_| target.api.clone())
    }
}

fn endpoint(target: &Target, path: &str) -> url::Url {
    let root = api_root(target);
    root.join(path).unwrap_or(root)
}

pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let url = endpoint(target, "models?pageSize=1000");
    let res = request(target, target.client.get(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if matches!(res.status().as_u16(), 400 | 401 | 403) {
        return Err(BackendError::BadResponse(
            "Gemini refused the API key; check it in Google AI Studio".into(),
        ));
    }
    if !res.status().is_success() {
        return Ok(None);
    }
    let Ok(list) = res.json::<Value>().await else {
        return Ok(None);
    };
    let Some(data) = list.get("models").and_then(Value::as_array) else {
        return Ok(None);
    };
    let usable: Vec<&Value> = data
        .iter()
        .filter(|m| {
            m.get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|x| x == "generateContent"))
        })
        .collect();
    let id = |m: &Value| {
        let n = m.get("name").and_then(Value::as_str).unwrap_or_default();
        n.strip_prefix("models/").unwrap_or(n).to_string()
    };
    let chosen = match model {
        Some(want) => match usable.iter().find(|m| id(m) == want) {
            Some(m) => Some(*m),
            None => {
                return Err(BackendError::NoModel(format!(
                    "Gemini has no model named {want} that can write replies"
                )));
            }
        },
        None => usable.first().copied(),
    };
    Ok(Some(Caps {
        kind: Kind::Gemini,
        model: chosen.map(id),
        version: None,
        context_length: chosen
            .and_then(|m| m.get("inputTokenLimit"))
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        max_context_length: None,
        can_stream: true,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        models: usable.iter().map(|m| id(m)).collect(),
        // Gemini models read images.
        vision: true,
        tools: true,
        service: None,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

const NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "topP"),
    ("top_k", "topK"),
    ("presence_penalty", "presencePenalty"),
    ("frequency_penalty", "frequencyPenalty"),
    ("seed", "seed"),
];

pub fn request_body(req: &TextRequest) -> Value {
    let (system, turns) = split(&req.messages, true);
    let contents: Vec<Value> = turns
        .iter()
        .map(|(role, text)| {
            let role = if *role == Role::Assistant {
                "model"
            } else {
                "user"
            };
            let parts: Vec<Value> = crate::pieces(text, &req.images)
                .into_iter()
                .map(|p| match p {
                    crate::Piece::Text(t) => json!({ "text": t }),
                    crate::Piece::Image(i) => {
                        json!({ "inline_data": { "mime_type": i.mime, "data": i.data } })
                    }
                })
                .collect();
            json!({ "role": role, "parts": parts })
        })
        .collect();
    let mut config: Map<String, Value> =
        crate::map_samplers(&crate::without_off(&req.samplers), NAMES);
    // Left out, this is below 1 on Gemini, so 1 has to be said.
    if let Some(p) = req.samplers.get("top_p").filter(|p| !p.is_null()) {
        config.insert("topP".into(), p.clone());
    }
    config.insert("maxOutputTokens".into(), json!(req.max_tokens));
    let stop: Vec<&String> = req
        .stop
        .iter()
        .filter(|s| !s.trim().is_empty())
        .take(5)
        .collect();
    if !stop.is_empty() {
        config.insert("stopSequences".into(), json!(stop));
    }
    let mut body = Map::new();
    body.insert("contents".into(), Value::Array(contents));
    if !system.is_empty() {
        body.insert(
            "systemInstruction".into(),
            json!({ "parts": [{ "text": crate::strip_images(&system) }] }),
        );
    }
    body.insert("generationConfig".into(), Value::Object(config));
    crate::tools::gemini(&mut body, &req.tools, req.tools_closed, &req.rounds);
    Value::Object(body)
}

fn chunk_text(v: &Value) -> Option<Result<String, BackendError>> {
    if let Some(reason) = v
        .pointer("/promptFeedback/blockReason")
        .and_then(Value::as_str)
    {
        return Some(Err(BackendError::BadResponse(format!(
            "Gemini blocked the prompt ({reason})"
        ))));
    }
    let cand = v.get("candidates")?.get(0)?;
    let text: String = cand
        .pointer("/content/parts")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p.get("thought") != Some(&Value::Bool(true)))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    match cand.get("finishReason").and_then(Value::as_str) {
        Some(
            r @ ("SAFETY"
            | "PROHIBITED_CONTENT"
            | "BLOCKLIST"
            | "SPII"
            | "RECITATION"
            | "MALFORMED_FUNCTION_CALL"),
        ) if text.is_empty() => Some(Err(BackendError::BadResponse(format!(
            "Gemini stopped the reply ({r})"
        )))),
        _ => Some(Ok(text)),
    }
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    let Some(model) = req.model.as_deref().filter(|m| !m.is_empty()) else {
        return Err(BackendError::BadResponse(
            "no Gemini model is selected for this connection; pick one under Connections".into(),
        ));
    };
    let url = endpoint(
        target,
        &format!("models/{model}:streamGenerateContent?alt=sse"),
    );
    let res = request(target, target.client.post(url.clone()))
        .json(&request_body(req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    // Each call arrives whole, in a part of its own.
    let mut calls = 0;
    crate::sse::json_chunks(url, res, move |v| {
        let mut out: Vec<Result<Chunk, BackendError>> = Vec::new();
        match chunk_text(v) {
            Some(Ok(t)) if !t.is_empty() => out.push(Ok(Chunk::Text(t))),
            Some(Err(e)) => out.push(Err(e)),
            _ => {}
        }
        for p in call_pieces(v, calls) {
            calls += 1;
            out.push(Ok(Chunk::ToolCall(p)));
        }
        let finish = v
            .pointer("/candidates/0/finishReason")
            .and_then(Value::as_str);
        out.extend(finish.map(|f| Ok(Chunk::Finish(crate::Finish::parse(f)))));
        out
    })
    .await
}

/// The calls in one event, numbered from `first`.
fn call_pieces(v: &Value, first: usize) -> Vec<CallPiece> {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    v.pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p, p.get("functionCall")?)))
        .enumerate()
        .map(|(i, (part, call))| CallPiece {
            index: first + i,
            // Matched by order and name; an id would have to be sent back
            // on both the call and its result.
            id: None,
            name: text(call.get("name")),
            arguments: call.get("args").map(Value::to_string).unwrap_or_default(),
            signature: text(part.get("thoughtSignature")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Message;

    #[test]
    fn roots_and_body() {
        let t = |u: &str| Target::new(reqwest::Client::new(), &url::Url::parse(u).unwrap(), None);
        assert_eq!(
            api_root(&t("https://generativelanguage.googleapis.com")).as_str(),
            "https://generativelanguage.googleapis.com/v1beta/"
        );
        assert_eq!(
            api_root(&t("https://h/v1beta/")).as_str(),
            "https://h/v1beta/"
        );
        let mut s = Map::new();
        s.insert("top_p".into(), json!(0.9));
        let body = request_body(&TextRequest {
            max_tokens: 100,
            samplers: s,
            messages: vec![
                Message {
                    role: Role::System,
                    content: "Be Sera.".into(),
                },
                Message {
                    role: Role::User,
                    content: "Hi".into(),
                },
                Message {
                    role: Role::Assistant,
                    content: "Hello".into(),
                },
            ],
            ..TextRequest::default()
        });
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Be Sera.");
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(body["generationConfig"]["topP"], 0.9);
        assert_eq!(body["generationConfig"]["maxOutputTokens"], 100);
    }

    #[test]
    fn top_p_is_sent_when_it_is_off() {
        let samplers = json!({"top_p": 1, "top_k": 0, "seed": -1});
        let body = request_body(&TextRequest {
            samplers: samplers.as_object().unwrap().clone(),
            ..TextRequest::default()
        });
        let config = &body["generationConfig"];
        assert_eq!(config["topP"], 1);
        assert!(config.get("topK").is_none() && config.get("seed").is_none());
    }

    #[test]
    fn blocked_replies_are_errors() {
        assert!(
            chunk_text(&json!({"promptFeedback": {"blockReason": "SAFETY"}}))
                .unwrap()
                .is_err()
        );
        assert!(
            chunk_text(&json!({"candidates": [{"finishReason": "SAFETY"}]}))
                .unwrap()
                .is_err()
        );
        let ok = chunk_text(&json!({"candidates": [{"content": {"parts": [
            {"text": "plan", "thought": true}, {"text": "Hi"}]}}]}));
        assert_eq!(ok.unwrap().unwrap(), "Hi");
    }

    #[test]
    fn calls_keep_their_signature() {
        let v = json!({"candidates": [{"content": {"parts": [
            {"text": "Hm."},
            {"functionCall": {"name": "roll", "args": {"n": 1}}, "thoughtSignature": "s"},
            {"functionCall": {"name": "roll", "args": {}}},
        ]}}]});
        let got = call_pieces(&v, 2);
        assert_eq!(got.iter().map(|p| p.index).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(got[0].arguments, "{\"n\":1}");
        assert_eq!(got[0].signature.as_deref(), Some("s"));
        assert_eq!(got[1].signature, None);
    }

    fn with_image(prompt: String) -> TextRequest {
        TextRequest {
            prompt,
            images: vec![crate::Image {
                hash: "aa".into(),
                mime: "image/png".into(),
                data: "QUJD".into(),
            }],
            ..TextRequest::default()
        }
    }

    #[test]
    fn images_are_inline_data() {
        let mut req = with_image(String::new());
        req.messages = vec![crate::chat::Message {
            role: crate::chat::Role::User,
            content: format!("look{}", crate::image_marker("aa")),
        }];
        let body = request_body(&req);
        assert_eq!(body["contents"][0]["parts"][0]["text"], "look");
        assert_eq!(
            body["contents"][0]["parts"][1]["inline_data"]["data"],
            "QUJD"
        );
    }
}
