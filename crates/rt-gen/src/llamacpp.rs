// SPDX-License-Identifier: AGPL-3.0-or-later

//! llama.cpp's server (`llama-server`, GEN-06) through its native API: the
//! prompt goes in as text, samplers keep llama.cpp's full set (DRY, XTC),
//! and token counts come from the loaded model's tokenizer. It stops a
//! generation when the client disconnects.

use serde_json::{Map, Value, json};

use crate::{
    BackendError, Caps, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream, map_samplers,
};

/// `Some(caps)` if llama.cpp's server answers at `target`.
pub async fn probe(target: &Target) -> Result<Option<Caps>, BackendError> {
    let url = target.url("props");
    let res = target
        .auth(target.client.get(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Ok(None);
    }
    let Ok(props) = res.json::<Value>().await else {
        return Ok(None);
    };
    // `/props` is llama.cpp's own; its generation defaults are the tell.
    let Some(defaults) = props.get("default_generation_settings") else {
        return Ok(None);
    };
    let n_ctx = defaults
        .get("n_ctx")
        .or_else(|| props.get("n_ctx"))
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    let slots = props
        .get("total_slots")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1);
    let model = props
        .get("model_alias")
        .or_else(|| props.get("model_path"))
        .and_then(Value::as_str)
        .map(|p| {
            let name = p.rsplit(['/', '\\']).next().unwrap_or(p);
            name.strip_suffix(".gguf").unwrap_or(name).to_string()
        });
    Ok(Some(Caps {
        kind: Kind::Llamacpp,
        model,
        version: props
            .get("build_info")
            .and_then(Value::as_str)
            .map(str::to_string),
        // Each slot gets an equal share of the context.
        context_length: n_ctx.map(|n| (n as u64 / slots) as u32),
        max_context_length: None,
        can_stream: true,
        can_abort: true,
        can_count_tokens: true,
        parallel: slots as u32,
        models: Vec::new(),
        vision: props
            .pointer("/modalities/vision")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        tools: true,
        service: None,
        admin: None,
    }))
}

const NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("top_k", "top_k"),
    ("min_p", "min_p"),
    ("typical_p", "typical_p"),
    ("rep_pen", "repeat_penalty"),
    ("rep_pen_range", "repeat_last_n"),
    ("presence_penalty", "presence_penalty"),
    ("frequency_penalty", "frequency_penalty"),
    ("dry_multiplier", "dry_multiplier"),
    ("dry_base", "dry_base"),
    ("dry_allowed_length", "dry_allowed_length"),
    ("dry_range", "dry_penalty_last_n"),
    ("xtc_threshold", "xtc_threshold"),
    ("xtc_probability", "xtc_probability"),
    ("mirostat", "mirostat"),
    ("mirostat_tau", "mirostat_tau"),
    ("mirostat_eta", "mirostat_eta"),
    ("seed", "seed"),
];

/// llama.cpp's media marker before it was made random per server start.
pub const DEFAULT_MEDIA_MARKER: &str = "<__media__>";

/// The body for `/completion`. `marker` is the server's media marker, from
/// `/props`; images go in `multimodal_data`, one marker each in the prompt.
pub fn request_body(req: &TextRequest, marker: &str) -> Value {
    let mut body: Map<String, Value> = map_samplers(&crate::with_dry_range(req), NAMES);
    let (prompt, images) = crate::number_images(&req.prompt, &req.images, |_| marker.to_string());
    if images.is_empty() {
        body.insert("prompt".into(), json!(prompt));
    } else {
        body.insert(
            "prompt".into(),
            json!({
                "prompt_string": prompt,
                "multimodal_data": images.iter().map(|i| &i.data).collect::<Vec<_>>(),
            }),
        );
    }
    body.insert("n_predict".into(), json!(req.max_tokens));
    body.insert("stop".into(), json!(req.stop));
    body.insert("stream".into(), json!(true));
    // Reuse the cached prefix: chat prompts mostly grow at the end.
    body.insert("cache_prompt".into(), json!(true));
    Value::Object(body)
}

/// The media marker the running server expects. It changes each time the
/// server starts, so it is read just before a request with images.
async fn media_marker(target: &Target) -> String {
    let url = target.url("props");
    let props = match target
        .auth(target.client.get(url))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
        _ => None,
    };
    props
        .as_ref()
        .and_then(|p| p.get("media_marker"))
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_MEDIA_MARKER)
        .to_string()
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    let marker = if req.images.is_empty() {
        DEFAULT_MEDIA_MARKER.to_string()
    } else {
        media_marker(target).await
    };
    let url = target.url("completion");
    let res = target
        .auth(target.client.post(url.clone()))
        .json(&request_body(req, &marker))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    crate::sse::json_tokens(
        url,
        res,
        |v| {
            v.get("content")
                .and_then(Value::as_str)
                .map(|t| Ok(t.to_string()))
        },
        finish,
    )
    .await
}

/// llama-server marks its last event `stop: true` with a `stop_type`
/// (`limit`, `eos`, `word`); older builds set `stopped_limit` instead.
fn finish(v: &Value) -> Option<crate::Finish> {
    if v.get("stop").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    if let Some(t) = v.get("stop_type").and_then(Value::as_str) {
        return Some(crate::Finish::parse(t));
    }
    Some(
        if v.get("stopped_limit").and_then(Value::as_bool) == Some(true) {
            crate::Finish::Length
        } else {
            crate::Finish::Stop
        },
    )
}

pub async fn count_tokens(target: &Target, text: &str) -> Result<u32, BackendError> {
    let url = target.url("tokenize");
    let res = target
        .auth(target.client.post(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .json(&json!({ "content": text }))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Err(crate::http_error(res).await);
    }
    let v: Value = res
        .json()
        .await
        .map_err(|e| BackendError::BadResponse(e.to_string()))?;
    v.get("tokens")
        .and_then(Value::as_array)
        .map(|t| t.len() as u32)
        .ok_or_else(|| BackendError::BadResponse("token list missing".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_reason_from_the_last_event() {
        use crate::Finish;
        assert_eq!(finish(&json!({"content": "a", "stop": false})), None);
        assert_eq!(
            finish(&json!({"stop": true, "stop_type": "limit"})),
            Some(Finish::Length)
        );
        assert_eq!(
            finish(&json!({"stop": true, "stop_type": "eos"})),
            Some(Finish::Stop)
        );
        assert_eq!(
            finish(&json!({"stop": true, "stopped_limit": true})),
            Some(Finish::Length)
        );
    }

    #[test]
    fn body_uses_llamacpp_names() {
        let mut s = Map::new();
        s.insert("rep_pen".into(), json!(1.1));
        s.insert("dry_multiplier".into(), json!(0.8));
        s.insert("top_a".into(), json!(0.2));
        let body = request_body(
            &TextRequest {
                prompt: "Hi".into(),
                max_tokens: 64,
                samplers: s,
                stop: vec!["\nYou:".into()],
                ..TextRequest::default()
            },
            DEFAULT_MEDIA_MARKER,
        );
        assert_eq!(body["repeat_penalty"], 1.1);
        assert_eq!(body["dry_multiplier"], 0.8);
        assert!(body.get("top_a").is_none());
        assert_eq!(body["n_predict"], 64);
        assert_eq!(body["cache_prompt"], true);
        assert_eq!(body["prompt"], "Hi");
    }

    #[test]
    fn the_dry_range_is_a_number_of_tokens() {
        let sent = |range: Value| {
            let req = TextRequest {
                context_length: 8192,
                samplers: Map::from_iter([("dry_range".to_string(), range)]),
                ..TextRequest::default()
            };
            request_body(&req, DEFAULT_MEDIA_MARKER)
                .get("dry_penalty_last_n")
                .cloned()
        };
        assert_eq!(sent(json!(2048)), Some(json!(2048)));
        // The whole context: 0 would turn DRY off here.
        assert_eq!(sent(json!(0)), Some(json!(8192)));
        assert_eq!(sent(json!(-1)), Some(json!(8192)));
        assert_eq!(sent(json!(100_000)), Some(json!(8192)));
        assert_eq!(sent(Value::Null), None);
        assert!(
            request_body(&TextRequest::default(), DEFAULT_MEDIA_MARKER)
                .get("dry_penalty_last_n")
                .is_none()
        );
    }

    #[test]
    fn images_go_in_multimodal_data() {
        let body = request_body(
            &TextRequest {
                prompt: format!("See {} now", crate::image_marker("aa")),
                images: vec![crate::Image {
                    hash: "aa".into(),
                    mime: "image/png".into(),
                    data: "QUJD".into(),
                }],
                ..TextRequest::default()
            },
            "<__m__>",
        );
        assert_eq!(body["prompt"]["prompt_string"], "See <__m__> now");
        assert_eq!(body["prompt"]["multimodal_data"], json!(["QUJD"]));
    }
}

#[cfg(test)]
mod live_tests {
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use futures_util::StreamExt;
    use serde_json::{Value, json};

    use crate::{Target, TextRequest};

    #[tokio::test]
    async fn probe_count_and_stream() {
        let app = Router::new()
            .route(
                "/props",
                get(|| async {
                    Json(json!({"default_generation_settings": {"n_ctx": 16384},
                                "total_slots": 2, "model_path": "/models/Cydonia-24B.Q4_K_M.gguf",
                                "build_info": "b6000"}))
                }),
            )
            .route(
                "/tokenize",
                post(|Json(b): Json<Value>| async move {
                    let n = b["content"].as_str().unwrap().split_whitespace().count();
                    Json(json!({"tokens": vec![1; n]}))
                }),
            )
            .route(
                "/completion",
                post(|| async {
                    let body = "data: {\"content\":\"Hi\",\"stop\":false}\n\n\
                                data: {\"content\":\" there\",\"stop\":false}\n\n\
                                data: {\"content\":\"\",\"stop\":true}\n\n";
                    ([("content-type", "text/event-stream")], body)
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let t = Target::new(
            reqwest::Client::new(),
            &url::Url::parse(&format!("http://{addr}")).unwrap(),
            None,
        );

        let caps = crate::detect(&t, None).await.unwrap();
        assert_eq!(caps.kind, crate::Kind::Llamacpp);
        assert_eq!(caps.model.as_deref(), Some("Cydonia-24B.Q4_K_M"));
        assert_eq!(
            caps.context_length,
            Some(8192),
            "two slots share the context"
        );
        assert_eq!(caps.parallel, 2);
        assert_eq!(
            crate::count_tokens(&t, crate::Kind::Llamacpp, "a b c")
                .await
                .unwrap(),
            Some(3)
        );
        let text: Vec<crate::Chunk> =
            crate::stream(&t, crate::Kind::Llamacpp, &TextRequest::default())
                .await
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
                .await;
        assert_eq!(crate::text_of(&text), "Hi there");
    }
}
