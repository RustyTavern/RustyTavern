// SPDX-License-Identifier: AGPL-3.0-or-later

//! Ollama (GEN-05), through its native API in raw mode, so the prompt
//! builder's text reaches the model unchanged. Ollama stops a generation
//! when its client disconnects, so aborting is dropping the stream.

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use crate::{
    BackendError, Caps, Chunk, Finish, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream,
};

/// The context size offered by default. Ollama allocates memory for the
/// whole context, so the model's trained maximum (often 128k) would not fit
/// most GPUs; users raise it with the `context_length` setting.
pub const DEFAULT_CONTEXT: u32 = 8192;

async fn send_json(
    target: &Target,
    path: &str,
    body: Option<Value>,
) -> Result<Option<Value>, BackendError> {
    let url = target.url(path);
    let req = match &body {
        Some(b) => target.client.post(url.clone()).json(b),
        None => target.client.get(url.clone()),
    };
    let res = req
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Ok(None);
    }
    Ok(res.json::<Value>().await.ok())
}

/// `Some(caps)` if Ollama answers at `target`. `model` picks one of the
/// installed models; the first is used otherwise.
pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let Some(version) = send_json(target, "api/version", None).await? else {
        return Ok(None);
    };
    let Some(version) = version.get("version").and_then(Value::as_str) else {
        return Ok(None);
    };
    let tags = send_json(target, "api/tags", None)
        .await?
        .unwrap_or_default();
    let models: Vec<String> = tags
        .get("models")
        .and_then(Value::as_array)
        .map(|m| {
            m.iter()
                .filter_map(|x| x.get("name").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let chosen = match model {
        Some(m) if models.iter().any(|x| x == m) => Some(m.to_string()),
        Some(m) => {
            return Err(BackendError::NoModel(format!(
                "Ollama has no model named {m}; installed: {}",
                if models.is_empty() {
                    "none (run `ollama pull <model>` first)".to_string()
                } else {
                    models.join(", ")
                }
            )));
        }
        None => models.first().cloned(),
    };
    let mut max_context = None;
    let mut vision = false;
    if let Some(m) = &chosen
        && let Some(show) = send_json(target, "api/show", Some(json!({ "model": m }))).await?
    {
        max_context = trained_context(&show);
        vision = show
            .get("capabilities")
            .and_then(Value::as_array)
            .is_some_and(|c| c.iter().any(|x| x == "vision"));
    }
    Ok(Some(Caps {
        kind: Kind::Ollama,
        model: chosen,
        version: Some(version.to_string()),
        context_length: Some(max_context.map_or(DEFAULT_CONTEXT, |m| m.min(DEFAULT_CONTEXT))),
        max_context_length: max_context,
        can_stream: true,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        models,
        vision,
        tools: true,
        service: None,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

/// `<architecture>.context_length` from `/api/show`.
fn trained_context(show: &Value) -> Option<u32> {
    let info = show.get("model_info")?.as_object()?;
    let arch = info.get("general.architecture")?.as_str()?;
    info.get(&format!("{arch}.context_length"))?
        .as_u64()
        .map(|n| n as u32)
}

/// Maps neutral sampler names to Ollama's options.
fn options(req: &TextRequest) -> Map<String, Value> {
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
        ("mirostat", "mirostat"),
        ("mirostat_tau", "mirostat_tau"),
        ("mirostat_eta", "mirostat_eta"),
        ("seed", "seed"),
    ];
    let mut out = Map::new();
    for (from, to) in NAMES {
        if let Some(v) = req.samplers.get(*from).filter(|v| !v.is_null()) {
            out.insert((*to).to_string(), v.clone());
        }
    }
    out.insert("num_predict".into(), json!(req.max_tokens));
    out.insert("num_ctx".into(), json!(req.context_length));
    out.insert("stop".into(), json!(req.stop));
    out
}

pub fn request_body(req: &TextRequest) -> Value {
    // In raw mode Ollama finds each image where the prompt says `[img-N]`.
    let (prompt, images) = crate::number_images(&req.prompt, &req.images, |n| format!("[img-{n}]"));
    let mut body = json!({
        "model": req.model,
        "prompt": prompt,
        "raw": true,
        "stream": true,
        "options": options(req),
    });
    if !images.is_empty() {
        body["images"] = json!(images.iter().map(|i| &i.data).collect::<Vec<_>>());
    }
    body
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no Ollama model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = target.url("api/generate");
    let res = target
        .client
        .post(url.clone())
        .json(&request_body(req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        let status = res.status().as_u16();
        let body = res.text().await.unwrap_or_default();
        return Err(BackendError::Http {
            status,
            body: body.chars().take(500).collect(),
        });
    }
    // Newline-delimited JSON; lines, and characters, can split across chunks.
    let mut buf: Vec<u8> = Vec::new();
    let tokens = res.bytes_stream().flat_map(move |chunk| {
        let mut items: Vec<Result<Chunk, BackendError>> = Vec::new();
        match chunk {
            Err(e) => items.push(Err(BackendError::from_reqwest(&url, e))),
            Ok(chunk) => {
                buf.extend_from_slice(&chunk);
                while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=nl).collect();
                    let Ok(v) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if let Some(err) = v.get("error").and_then(Value::as_str) {
                        items.push(Err(BackendError::BadResponse(err.to_string())));
                    } else {
                        if let Some(t) = v.get("response").and_then(Value::as_str)
                            && !t.is_empty()
                        {
                            items.push(Ok(Chunk::Text(t.to_string())));
                        }
                        if let Some(r) = v.get("done_reason").and_then(Value::as_str) {
                            items.push(Ok(Chunk::Finish(Finish::parse(r))));
                        }
                    }
                }
            }
        }
        futures_util::stream::iter(items)
    });
    Ok(Box::pin(tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_is_raw_with_options() {
        let mut samplers = Map::new();
        samplers.insert("rep_pen".into(), json!(1.1));
        samplers.insert("dry_base".into(), json!(1.75));
        let body = request_body(&TextRequest {
            prompt: "Hi".into(),
            model: Some("llama3.2".into()),
            max_tokens: 50,
            context_length: 2048,
            samplers,
            stop: vec!["\nYou:".into()],
            key: "k".into(),
            messages: vec![],
            images: vec![],
            ..TextRequest::default()
        });
        assert_eq!(body["raw"], true);
        assert_eq!(body["model"], "llama3.2");
        assert_eq!(body["options"]["repeat_penalty"], 1.1);
        assert!(body["options"].get("dry_base").is_none());
        assert_eq!(body["options"]["num_ctx"], 2048);
        assert_eq!(body["options"]["num_predict"], 50);
    }

    #[test]
    fn trained_context_from_show() {
        let show = json!({"model_info": {"general.architecture": "llama", "llama.context_length": 131072}});
        assert_eq!(trained_context(&show), Some(131072));
        assert_eq!(trained_context(&json!({})), None);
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
    fn images_are_tagged_in_the_raw_prompt() {
        let body = request_body(&with_image(format!("look{}", crate::image_marker("aa"))));
        assert_eq!(body["prompt"], "look[img-0]");
        assert_eq!(body["images"], json!(["QUJD"]));
    }
}

#[cfg(test)]
mod live_tests {
    use std::time::Duration;

    use futures_util::StreamExt;

    use crate::fake::FakeOllama;
    use crate::{Target, TextRequest};

    #[tokio::test]
    async fn probe_pick_model_and_stream() {
        let f = FakeOllama::start(&["Hi", " there"], Duration::from_millis(1)).await;
        let t = Target::new(
            reqwest::Client::new(),
            &url::Url::parse(&f.url()).unwrap(),
            None,
        );
        let caps = crate::detect(&t, None).await.unwrap();
        assert_eq!(caps.kind, crate::Kind::Ollama);
        assert_eq!(caps.model.as_deref(), Some("small:latest"));
        assert_eq!(caps.context_length, Some(4096));
        assert_eq!(caps.models.len(), 2);
        let big = crate::detect(&t, Some("big:latest")).await.unwrap();
        assert_eq!(big.context_length, Some(super::DEFAULT_CONTEXT));
        assert_eq!(big.max_context_length, Some(131072));
        assert!(crate::detect(&t, Some("missing")).await.is_err());

        let req = TextRequest {
            prompt: "Hello".into(),
            model: Some("small:latest".into()),
            max_tokens: 5,
            context_length: 4096,
            ..TextRequest::default()
        };
        let text: Vec<crate::Chunk> = super::stream(&t, &req)
            .await
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
            .await;
        assert_eq!(crate::text_of(&text), "Hi there");
        assert_eq!(
            text.last(),
            Some(&crate::Chunk::Finish(crate::Finish::Stop))
        );
        assert_eq!(f.requests()[0]["raw"], true);
    }
}
