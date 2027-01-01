// SPDX-License-Identifier: AGPL-3.0-or-later

//! Anthropic's Messages API (GEN-06): streamed replies from a list of
//! turns with the system prompt apart. The key goes in `x-api-key`.

use serde_json::{Map, Value, json};

use crate::chat::{Role, split};
use crate::tools::CallPiece;
use crate::{BackendError, Caps, Chunk, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream};

const VERSION: &str = "2023-06-01";
/// Every current Claude model reads at least this much.
const CONTEXT: u32 = 200_000;

fn request(target: &Target, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    let rb = rb.header("anthropic-version", VERSION);
    match &target.key {
        Some(k) => rb.header("x-api-key", k.trim()),
        None => rb,
    }
}

fn endpoint(target: &Target, path: &str) -> url::Url {
    let root = crate::openai::api_root(target);
    root.join(path).unwrap_or(root)
}

pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let url = endpoint(target, "models?limit=1000");
    let res = request(target, target.client.get(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if matches!(res.status().as_u16(), 401 | 403) {
        return Err(BackendError::BadResponse(
            "Anthropic refused the API key; check it in the Anthropic Console".into(),
        ));
    }
    if !res.status().is_success() {
        return Ok(None);
    }
    let Ok(list) = res.json::<Value>().await else {
        return Ok(None);
    };
    let Some(data) = list.get("data").and_then(Value::as_array) else {
        return Ok(None);
    };
    let ids: Vec<String> = data
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let chosen = match model {
        Some(m) if !ids.is_empty() && !ids.iter().any(|i| i == m) => {
            return Err(BackendError::NoModel(format!(
                "Anthropic has no model named {m}"
            )));
        }
        Some(m) => Some(m.to_string()),
        None => ids.first().cloned(),
    };
    Ok(Some(Caps {
        kind: Kind::Anthropic,
        model: chosen,
        version: Some(VERSION.into()),
        context_length: Some(CONTEXT),
        max_context_length: None,
        can_stream: true,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        models: ids,
        // Every current Claude model reads images.
        vision: true,
        tools: true,
        service: None,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

/// Whether a model takes `temperature`, `top_p` and `top_k`. Claude 4.7 and
/// every later model answers them with a 400, so only the older ones are
/// listed: a name this does not know gets none, and the reply still works.
/// Names look like `claude-opus-4-6`, `claude-sonnet-4-20250514` or
/// `claude-3-5-haiku-latest`, with a cloud's prefix or date at times, and
/// proxies also put the number first (`claude-4-5-sonnet`).
fn takes_samplers(model: &str) -> bool {
    let model = model.to_lowercase();
    let Some((_, name)) = model.rsplit_once("claude-") else {
        return false;
    };
    let mut numbers = name
        .split(['-', '.', '@', ':'])
        .filter_map(|p| p.parse::<u32>().ok());
    match numbers.next() {
        // What follows the 4 is a version, a date or nothing.
        Some(4) => numbers.next().is_none_or(|n| n <= 6 || n > 1000),
        Some(major) => major <= 3,
        None => false,
    }
}

/// The samplers `model` takes, by neutral name and within its limits.
pub(crate) fn samplers(model: &str, input: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    if !takes_samplers(model) {
        return out;
    }
    let on = crate::without_off(input);
    let get = |k: &str| on.get(k).filter(|v| !v.is_null()).cloned();
    // Claude 4 models refuse temperature and top_p together; temperature
    // wins when both are set.
    if let Some(t) = get("temperature") {
        // The range ends at 1 here, and more is an error.
        let over = t.as_f64().is_some_and(|t| t > 1.0);
        out.insert("temperature".into(), if over { json!(1.0) } else { t });
    } else if let Some(p) = get("top_p") {
        out.insert("top_p".into(), p);
    }
    if let Some(k) = get("top_k") {
        out.insert("top_k".into(), k);
    }
    out
}

pub fn request_body(req: &TextRequest) -> Value {
    let (system, turns) = split(&req.messages, true);
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));
    if !system.is_empty() {
        body.insert("system".into(), json!(crate::strip_images(&system)));
    }
    let messages: Vec<Value> = turns
        .iter()
        .map(|(role, text)| {
            let role = if *role == Role::Assistant {
                "assistant"
            } else {
                "user"
            };
            let pieces = crate::pieces(text, &req.images);
            if !pieces.iter().any(|p| matches!(p, crate::Piece::Image(_))) {
                return json!({ "role": role, "content": crate::strip_images(text) });
            }
            let blocks: Vec<Value> = pieces
                .into_iter()
                .map(|p| match p {
                    crate::Piece::Text(t) => json!({ "type": "text", "text": t }),
                    crate::Piece::Image(i) => json!({
                        "type": "image",
                        "source": { "type": "base64", "media_type": i.mime, "data": i.data },
                    }),
                })
                .collect();
            json!({ "role": role, "content": blocks })
        })
        .collect();
    body.insert("messages".into(), Value::Array(messages));
    let model = req.model.as_deref().unwrap_or_default();
    body.extend(samplers(model, &req.samplers));
    let stop: Vec<&String> = req.stop.iter().filter(|s| !s.trim().is_empty()).collect();
    if !stop.is_empty() {
        body.insert("stop_sequences".into(), json!(stop));
    }
    crate::tools::anthropic(&mut body, &req.tools, req.tools_closed, &req.rounds);
    Value::Object(body)
}

/// The text, tool calls and stop reason in one streamed event.
fn chunks(v: &Value) -> Vec<Chunk> {
    let text = |at: &str| v.pointer(at).and_then(Value::as_str).map(str::to_string);
    let index = || v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut out = Vec::new();
    if text("/content_block/type").as_deref() == Some("tool_use") {
        out.push(Chunk::ToolCall(CallPiece {
            index: index(),
            id: text("/content_block/id"),
            name: text("/content_block/name"),
            ..CallPiece::default()
        }));
    }
    match text("/delta/type").as_deref() {
        Some("text_delta") => out.extend(
            text("/delta/text")
                .filter(|t| !t.is_empty())
                .map(Chunk::Text),
        ),
        Some("input_json_delta") => out.push(Chunk::ToolCall(CallPiece {
            index: index(),
            arguments: text("/delta/partial_json").unwrap_or_default(),
            ..CallPiece::default()
        })),
        _ => {}
    }
    // `message_delta` carries the stop reason.
    out.extend(text("/delta/stop_reason").map(|r| Chunk::Finish(crate::Finish::parse(&r))));
    out
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no Claude model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = endpoint(target, "messages");
    let res = request(target, target.client.post(url.clone()))
        .json(&request_body(req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    crate::sse::json_chunks(url, res, |v| chunks(v).into_iter().map(Ok).collect()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Message;

    #[test]
    fn body_puts_system_apart_and_starts_with_the_user() {
        let mut s = Map::new();
        s.insert("temperature".into(), json!(0.9));
        s.insert("top_p".into(), json!(0.95));
        s.insert("min_p".into(), json!(0.1));
        let body = request_body(&TextRequest {
            model: Some("claude-sonnet-4-6".into()),
            max_tokens: 300,
            samplers: s,
            stop: vec!["\nRin:".into()],
            messages: vec![
                Message {
                    role: Role::System,
                    content: "Be Sera.".into(),
                },
                Message {
                    role: Role::Assistant,
                    content: "Hello.".into(),
                },
            ],
            ..TextRequest::default()
        });
        assert_eq!(body["system"], "Be Sera.");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][1]["content"], "Hello.");
        assert_eq!(body["temperature"], 0.9);
        assert!(body.get("top_p").is_none() && body.get("min_p").is_none());
        assert_eq!(body["stop_sequences"][0], "\nRin:");
    }

    #[test]
    fn only_models_that_take_samplers_get_them() {
        for old in [
            "claude-3-haiku-20240307",
            "claude-3-5-sonnet-latest",
            "claude-sonnet-4-20250514",
            "claude-opus-4-0",
            "claude-opus-4-1-20250805",
            "claude-opus-4-5@20251101",
            "anthropic.claude-sonnet-4-5-20250929-v1:0",
            "anthropic/claude-sonnet-4.5",
            "claude-haiku-4-5",
            "claude-opus-4-6",
            "claude-4-5-sonnet",
            "claude-4-sonnet-20250514",
            "Claude-Opus-4-6",
            "claude-2.1",
        ] {
            assert!(takes_samplers(old), "{old}");
        }
        for new in [
            "claude-opus-4-7",
            "claude-opus-4-8",
            "claude-4-7-opus",
            "claude-opus-4-7-20260401",
            "CLAUDE-SONNET-5",
            "claude-sonnet-5",
            "claude-sonnet-5-6",
            "claude-opus-5-5-20260901",
            "claude-haiku-5-5",
            "claude-fable-5-2",
            "claude-next",
            "my-model",
            "",
        ] {
            assert!(!takes_samplers(new), "{new}");
        }
    }

    #[test]
    fn samplers_stay_within_what_the_model_takes() {
        let body = |model: &str, samplers: Value| {
            request_body(&TextRequest {
                model: Some(model.into()),
                samplers: samplers.as_object().unwrap().clone(),
                ..TextRequest::default()
            })
        };
        let hot = json!({"temperature": 1.2, "top_p": 0.9, "top_k": 40});
        let new = body("claude-opus-4-8", hot.clone());
        for k in ["temperature", "top_p", "top_k"] {
            assert_eq!(new.get(k), None, "{new}");
        }
        let old = body("claude-opus-4-6", hot);
        assert_eq!(
            (&old["temperature"], &old["top_k"]),
            (&json!(1.0), &json!(40))
        );
        let off = body("claude-opus-4-6", json!({"top_p": 1, "top_k": 0}));
        assert!(off.get("top_p").is_none() && off.get("top_k").is_none());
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
    fn calls_stream_in_pieces() {
        let start = json!({"type": "content_block_start", "index": 1,
            "content_block": {"type": "tool_use", "id": "t1", "name": "roll", "input": {}}});
        let piece = |s: &str| {
            json!({"type": "content_block_delta", "index": 1,
                "delta": {"type": "input_json_delta", "partial_json": s}})
        };
        let mut calls = crate::tools::Calls::default();
        for v in [start, piece(""), piece("{\"n\""), piece(":1}")] {
            for c in chunks(&v) {
                let Chunk::ToolCall(p) = c else {
                    panic!("{c:?}")
                };
                assert!(calls.push(p));
            }
        }
        let call = &calls.take()[0];
        assert_eq!((call.id.as_str(), call.name.as_str()), ("t1", "roll"));
        assert_eq!(call.arguments, "{\"n\":1}");
    }

    #[test]
    fn images_are_base64_blocks() {
        let mut req = with_image(String::new());
        req.messages = vec![crate::chat::Message {
            role: crate::chat::Role::User,
            content: format!("look{}", crate::image_marker("aa")),
        }];
        let body = request_body(&req);
        let block = &body["messages"][0]["content"][1];
        assert_eq!(block["type"], "image");
        assert_eq!(block["source"]["media_type"], "image/png");
        assert_eq!(block["source"]["data"], "QUJD");
    }
}

#[cfg(test)]
mod live_tests {
    use std::sync::{Arc, Mutex};

    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use futures_util::StreamExt;
    use serde_json::{Value, json};

    use crate::chat::{Message, Role};
    use crate::{Kind, Target, TextRequest};

    type Seen = Arc<Mutex<Vec<(HeaderMap, Value)>>>;

    #[tokio::test]
    async fn probe_and_stream_a_claude_reply() {
        let seen: Seen = Arc::default();
        let app = Router::new()
            .route(
                "/v1/models",
                get(|h: HeaderMap| async move {
                    if h.get("x-api-key").is_none_or(|k| k != "sk-ant") {
                        return Err(axum::http::StatusCode::UNAUTHORIZED);
                    }
                    Ok(Json(json!({"data": [{"id": "claude-a"}, {"id": "claude-b"}]})))
                }),
            )
            .route(
                "/v1/messages",
                post(|State(seen): State<Seen>, h: HeaderMap, Json(b): Json<Value>| async move {
                    seen.lock().unwrap().push((h, b));
                    let body = "event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
                        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hel\"}}\n\n\
                        event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"lo\"}}\n\n\
                        event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
                    ([("content-type", "text/event-stream")], body)
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let u = url::Url::parse(&format!("http://{addr}")).unwrap();

        let bad = Target::new(reqwest::Client::new(), &u, Some("nope".into()));
        assert!(crate::detect_as(&bad, Kind::Anthropic, None).await.is_err());
        let t = Target::new(reqwest::Client::new(), &u, Some("sk-ant".into()));
        let caps = crate::detect_as(&t, Kind::Anthropic, Some("claude-b"))
            .await
            .unwrap();
        assert_eq!(caps.model.as_deref(), Some("claude-b"));
        assert_eq!(caps.models.len(), 2);

        let req = TextRequest {
            model: Some("claude-b".into()),
            max_tokens: 20,
            messages: vec![Message {
                role: Role::User,
                content: "Hi".into(),
            }],
            ..TextRequest::default()
        };
        let text: Vec<crate::Chunk> = crate::stream(&t, Kind::Anthropic, &req)
            .await
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
            .await;
        assert_eq!(crate::text_of(&text), "Hello");
        let (h, b) = seen.lock().unwrap()[0].clone();
        assert_eq!(h["anthropic-version"], super::VERSION);
        assert!(
            h.get("authorization").is_none(),
            "the key goes in x-api-key only"
        );
        assert_eq!(b["messages"][0]["content"], "Hi");
    }
}
