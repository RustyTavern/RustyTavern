// SPDX-License-Identifier: AGPL-3.0-or-later

//! OpenAI-compatible text completions (GEN-06): `POST {api}/completions`
//! with a prompt, as served by vLLM, TabbyAPI, LM Studio, OpenRouter and
//! others. The API root is kept as entered, because services put it at
//! different paths (`/v1/`, `/api/v1/`). Generation stops when the stream
//! is dropped.

use serde_json::{Map, Value, json};

use crate::{
    BackendError, Caps, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream, map_samplers,
};

/// The API root: the address as entered when it already ends in a
/// version (`/v1/`), otherwise that address plus `v1/`.
pub fn api_root(target: &Target) -> url::Url {
    let path = target.api.path().trim_end_matches('/');
    let versioned = path.rsplit('/').next().is_some_and(|last| {
        last.len() >= 2 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit())
    });
    if versioned {
        target.api.clone()
    } else {
        target
            .api
            .join("v1/")
            .unwrap_or_else(|_| target.api.clone())
    }
}

fn endpoint(target: &Target, path: &str) -> url::Url {
    let root = api_root(target);
    root.join(path).unwrap_or(root)
}

/// `Some(caps)` if an OpenAI-compatible API lists its models at `target`.
/// `model` picks one; the first listed is used otherwise.
pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let url = endpoint(target, "models");
    let res = target
        .auth(target.client.get(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if res.status().as_u16() == 401 || res.status().as_u16() == 403 {
        return Err(BackendError::BadResponse(format!(
            "the API at {} refused the request ({}); check the API key",
            api_root(target),
            res.status().as_u16()
        )));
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
    let ids: Vec<&Value> = data.iter().filter(|m| m.get("id").is_some()).collect();
    let name = |m: &Value| {
        m.get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let chosen = match model {
        Some(m) => match ids.iter().find(|x| name(x) == m) {
            Some(x) => Some(*x),
            None if ids.is_empty() => None,
            None => {
                return Err(BackendError::BadResponse(format!(
                    "the API has no model named {m}; it lists {} models",
                    ids.len()
                )));
            }
        },
        None => ids.first().copied(),
    };
    // OpenRouter and some servers say how long each model's context is.
    let context = chosen.and_then(|m| {
        m.get("context_length")
            .or_else(|| m.get("max_model_len"))
            .or_else(|| m.get("top_provider").and_then(|p| p.get("context_length")))
            .and_then(Value::as_u64)
            .map(|n| n as u32)
    });
    Ok(Some(Caps {
        kind: Kind::Openai,
        model: chosen.map(name).or_else(|| model.map(str::to_string)),
        version: None,
        context_length: context,
        max_context_length: None,
        can_stream: true,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        // Long lists (OpenRouter has hundreds) are capped to keep the
        // stored capabilities small.
        models: ids.iter().take(500).map(|m| name(m)).collect(),
        // OpenRouter and llama.cpp list what each model reads. OpenAI's
        // own list does not, but its current chat models all see images.
        vision: chosen
            .and_then(|m| m.pointer("/architecture/input_modalities"))
            .and_then(Value::as_array)
            .map_or(is_openai(target), |a| a.iter().any(|x| x == "image")),
    }))
}

/// Standard OpenAI fields, plus the common extensions that vLLM, TabbyAPI
/// and OpenRouter accept.
const NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("top_k", "top_k"),
    ("min_p", "min_p"),
    ("top_a", "top_a"),
    ("typical_p", "typical_p"),
    ("rep_pen", "repetition_penalty"),
    ("presence_penalty", "presence_penalty"),
    ("frequency_penalty", "frequency_penalty"),
    ("seed", "seed"),
];

pub fn request_body(req: &TextRequest) -> Value {
    let mut body: Map<String, Value> = map_samplers(&req.samplers, NAMES);
    body.insert("model".into(), json!(req.model));
    // Text completion has no way to send images.
    body.insert("prompt".into(), json!(crate::strip_images(&req.prompt)));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));
    if !req.stop.is_empty() {
        // OpenAI accepts at most four stop sequences.
        body.insert(
            "stop".into(),
            json!(req.stop.iter().take(4).collect::<Vec<_>>()),
        );
    }
    Value::Object(body)
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = endpoint(target, "completions");
    let res = target
        .auth(target.client.post(url.clone()))
        .json(&request_body(req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    crate::sse::json_tokens(
        url,
        res,
        |v| {
            v.get("choices")?
                .get(0)?
                .get("text")
                .and_then(Value::as_str)
                .map(|t| Ok(t.to_string()))
        },
        finish,
    )
    .await
}

/// OpenAI itself accepts only its own fields and has replaced
/// `max_tokens`; other services take the common extensions.
fn is_openai(target: &Target) -> bool {
    target.api.host_str() == Some("api.openai.com")
}

const OPENAI_NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("presence_penalty", "presence_penalty"),
    ("frequency_penalty", "frequency_penalty"),
    ("seed", "seed"),
];

/// The messages, with images as `image_url` parts holding a data URL.
fn chat_messages(req: &TextRequest) -> Vec<Value> {
    req.messages
        .iter()
        .map(|m| {
            let pieces = crate::pieces(&m.content, &req.images);
            if !pieces.iter().any(|p| matches!(p, crate::Piece::Image(_))) {
                return json!({ "role": m.role, "content": crate::strip_images(&m.content) });
            }
            let parts: Vec<Value> = pieces
                .into_iter()
                .map(|p| match p {
                    crate::Piece::Text(t) => json!({ "type": "text", "text": t }),
                    crate::Piece::Image(i) => json!({
                        "type": "image_url",
                        "image_url": { "url": format!("data:{};base64,{}", i.mime, i.data) },
                    }),
                })
                .collect();
            json!({ "role": m.role, "content": parts })
        })
        .collect()
}

pub fn chat_body(req: &TextRequest, strict: bool) -> Value {
    let mut body: Map<String, Value> =
        map_samplers(&req.samplers, if strict { OPENAI_NAMES } else { NAMES });
    body.insert("model".into(), json!(req.model));
    body.insert("messages".into(), Value::Array(chat_messages(req)));
    body.insert(
        if strict {
            "max_completion_tokens"
        } else {
            "max_tokens"
        }
        .into(),
        json!(req.max_tokens),
    );
    body.insert("stream".into(), json!(true));
    if !req.stop.is_empty() {
        body.insert(
            "stop".into(),
            json!(req.stop.iter().take(4).collect::<Vec<_>>()),
        );
    }
    Value::Object(body)
}

pub async fn stream_chat(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = endpoint(target, "chat/completions");
    let res = target
        .auth(target.client.post(url.clone()))
        .json(&chat_body(req, is_openai(target)))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    crate::sse::json_tokens(
        url,
        res,
        |v| {
            v.get("choices")?
                .get(0)?
                .pointer("/delta/content")
                .and_then(Value::as_str)
                .map(|t| Ok(t.to_string()))
        },
        finish,
    )
    .await
}

/// `finish_reason` on the first choice; null until the last event.
fn finish(v: &Value) -> Option<crate::Finish> {
    v.get("choices")?
        .get(0)?
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(crate::Finish::parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_reason_on_the_first_choice() {
        assert_eq!(
            finish(&json!({"choices": [{"text": "a", "finish_reason": null}]})),
            None
        );
        assert_eq!(
            finish(&json!({"choices": [{"text": "", "finish_reason": "length"}]})),
            Some(crate::Finish::Length)
        );
    }

    fn t(u: &str) -> Target {
        Target::new(
            reqwest::Client::new(),
            &url::Url::parse(u).unwrap(),
            Some("sk-x".into()),
        )
    }

    #[test]
    fn api_roots_keep_their_path() {
        assert_eq!(
            api_root(&t("https://openrouter.ai/api/v1")).as_str(),
            "https://openrouter.ai/api/v1/"
        );
        assert_eq!(
            api_root(&t("http://127.0.0.1:5000")).as_str(),
            "http://127.0.0.1:5000/v1/"
        );
        assert_eq!(
            api_root(&t("http://h/proxy/v1/")).as_str(),
            "http://h/proxy/v1/"
        );
        assert_eq!(
            api_root(&t("http://h/v1beta")).as_str(),
            "http://h/v1beta/v1/"
        );
        assert!(
            !format!("{:?}", t("http://h/")).contains("sk-x"),
            "keys stay out of logs"
        );
    }

    #[test]
    fn body_uses_openai_names() {
        let mut s = Map::new();
        s.insert("rep_pen".into(), json!(1.1));
        s.insert("dry_base".into(), json!(1.75));
        let body = request_body(&TextRequest {
            prompt: "Hi".into(),
            model: Some("m".into()),
            max_tokens: 10,
            samplers: s,
            stop: (0..6).map(|i| i.to_string()).collect(),
            ..TextRequest::default()
        });
        assert_eq!(body["repetition_penalty"], 1.1);
        assert!(body.get("dry_base").is_none());
        assert_eq!(body["stop"].as_array().unwrap().len(), 4);
        assert_eq!(body["model"], "m");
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
    fn chat_images_are_data_urls() {
        let mut req = with_image(String::new());
        req.messages = vec![crate::chat::Message {
            role: crate::chat::Role::User,
            content: format!("look{}", crate::image_marker("aa")),
        }];
        let body = chat_body(&req, false);
        assert_eq!(
            body["messages"][0]["content"][0],
            json!({"type": "text", "text": "look"})
        );
        assert_eq!(
            body["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUJD"
        );
        req.images.clear();
        assert_eq!(chat_body(&req, false)["messages"][0]["content"], "look");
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

    use crate::{Target, TextRequest};

    type Seen = Arc<Mutex<Vec<(Option<String>, Value)>>>;

    /// A stand-in OpenAI-compatible API under `/api/v1`, needing a key.
    async fn fake() -> (String, Seen) {
        let seen: Seen = Arc::default();
        let auth = |h: &HeaderMap| {
            h.get("authorization")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let app = Router::new()
            .route(
                "/api/v1/models",
                get(move |h: HeaderMap| async move {
                    if auth(&h).as_deref() != Some("Bearer sk-good") {
                        return Err(axum::http::StatusCode::UNAUTHORIZED);
                    }
                    Ok(Json(json!({"data": [
                        {"id": "small", "context_length": 8192},
                        {"id": "big", "context_length": 131072}]})))
                }),
            )
            .route(
                "/api/v1/completions",
                post(
                    move |State(seen): State<Seen>, h: HeaderMap, Json(b): Json<Value>| async move {
                        seen.lock().unwrap().push((auth(&h), b));
                        let body = "data: {\"choices\":[{\"text\":\"Hel\"}]}\n\n\
                                data: {\"choices\":[{\"text\":\"lo\"}]}\n\n\
                                data: [DONE]\n\n";
                        ([("content-type", "text/event-stream")], body)
                    },
                ),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/api/v1"), seen)
    }

    #[tokio::test]
    async fn probe_with_a_key_and_stream() {
        let (url, seen) = fake().await;
        let u = url::Url::parse(&url).unwrap();
        let bad = Target::new(reqwest::Client::new(), &u, Some("sk-bad".into()));
        let err = crate::detect(&bad, None).await.unwrap_err();
        assert!(err.to_string().contains("API key"), "{err}");

        let t = Target::new(reqwest::Client::new(), &u, Some("sk-good".into()));
        let caps = crate::detect(&t, Some("big")).await.unwrap();
        assert_eq!(caps.kind, crate::Kind::Openai);
        assert_eq!(caps.model.as_deref(), Some("big"));
        assert_eq!(caps.context_length, Some(131072));
        assert_eq!(caps.models, ["small", "big"]);

        let req = TextRequest {
            prompt: "Hi".into(),
            model: Some("big".into()),
            max_tokens: 5,
            ..TextRequest::default()
        };
        let text: Vec<crate::Chunk> = crate::stream(&t, crate::Kind::Openai, &req)
            .await
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
            .await;
        assert_eq!(crate::text_of(&text), "Hello");
        let (key, body) = seen.lock().unwrap()[0].clone();
        assert_eq!(key.as_deref(), Some("Bearer sk-good"));
        assert_eq!(body["prompt"], "Hi");
    }
}
