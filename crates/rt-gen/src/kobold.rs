// SPDX-License-Identifier: AGPL-3.0-or-later

//! KoboldCpp (GEN-04), through its native API: streamed generation, abort by
//! key, and exact token counts from the loaded model's tokenizer.

use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use crate::sse::SseReader;
use crate::{
    BackendError, Caps, Chunk, Finish, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream,
};

async fn get_json(target: &Target, path: &str) -> Result<Option<Value>, BackendError> {
    let url = target.url(path);
    let res = target
        .client
        .get(url.clone())
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Ok(None);
    }
    Ok(res.json::<Value>().await.ok())
}

/// `Some(caps)` if KoboldCpp answers at `target`, `None` if something else
/// does.
pub async fn probe(target: &Target) -> Result<Option<Caps>, BackendError> {
    let Some(version) = get_json(target, "api/extra/version").await? else {
        return Ok(None);
    };
    if version.get("result").and_then(Value::as_str) != Some("KoboldCpp") {
        return Ok(None);
    }
    let model = get_json(target, "api/v1/model")
        .await?
        .and_then(|v| v.get("result").and_then(Value::as_str).map(str::to_string))
        .map(|m| m.strip_prefix("koboldcpp/").unwrap_or(&m).to_string());
    let context_length = get_json(target, "api/extra/true_max_context_length")
        .await?
        .and_then(|v| v.get("value").and_then(Value::as_u64))
        .map(|v| v as u32);
    Ok(Some(Caps {
        kind: Kind::Koboldcpp,
        model,
        version: version
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_string),
        context_length,
        max_context_length: None,
        can_stream: true,
        can_abort: true,
        can_count_tokens: true,
        parallel: version
            .get("parallelrequests")
            .and_then(Value::as_u64)
            .map_or(1, |p| p.max(1) as u32),
        models: Vec::new(),
        // True when KoboldCpp was started with a vision projector (mmproj).
        vision: version
            .get("vision")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        tools: true,
        service: None,
    }))
}

/// Maps neutral sampler names to KoboldCpp's.
fn samplers(input: &Map<String, Value>) -> Map<String, Value> {
    const NAMES: &[(&str, &str)] = &[
        ("temperature", "temperature"),
        ("top_p", "top_p"),
        ("top_k", "top_k"),
        ("min_p", "min_p"),
        ("top_a", "top_a"),
        ("typical_p", "typical"),
        ("tfs", "tfs"),
        ("rep_pen", "rep_pen"),
        ("rep_pen_range", "rep_pen_range"),
        ("rep_pen_slope", "rep_pen_slope"),
        ("presence_penalty", "presence_penalty"),
        ("dry_multiplier", "dry_multiplier"),
        ("dry_base", "dry_base"),
        ("dry_allowed_length", "dry_allowed_length"),
        ("xtc_threshold", "xtc_threshold"),
        ("xtc_probability", "xtc_probability"),
        ("mirostat", "mirostat"),
        ("mirostat_tau", "mirostat_tau"),
        ("mirostat_eta", "mirostat_eta"),
        ("seed", "sampler_seed"),
    ];
    let mut out = Map::new();
    for (from, to) in NAMES {
        if let Some(v) = input.get(*from).filter(|v| !v.is_null()) {
            out.insert((*to).to_string(), v.clone());
        }
    }
    out
}

pub fn request_body(req: &TextRequest) -> Value {
    let mut body = samplers(&req.samplers);
    // KoboldCpp takes images as a list beside the prompt. The prompt names
    // each one where it was attached, the way KoboldCpp's own chat
    // adapter does.
    let (prompt, images) = crate::number_images(&req.prompt, &req.images, |n| {
        format!("\n(Attached Image {})\n", n + 1)
    });
    body.insert("prompt".into(), json!(prompt));
    if !images.is_empty() {
        body.insert(
            "images".into(),
            json!(images.iter().map(|i| &i.data).collect::<Vec<_>>()),
        );
    }
    body.insert("max_length".into(), json!(req.max_tokens));
    body.insert("max_context_length".into(), json!(req.context_length));
    body.insert("stop_sequence".into(), json!(req.stop));
    body.insert("genkey".into(), json!(req.key));
    // Leave the stop sequence itself out of the reply.
    body.insert("trim_stop".into(), json!(true));
    Value::Object(body)
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    let url = target.url("api/extra/generate/stream");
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
    let mut reader = SseReader::default();
    let bytes = res.bytes_stream();
    let tokens = bytes.flat_map(move |chunk| {
        let items: Vec<Result<Chunk, BackendError>> = match chunk {
            Err(e) => vec![Err(BackendError::from_reqwest(&url, e))],
            Ok(chunk) => reader
                .push(&chunk)
                .into_iter()
                .flat_map(|ev| {
                    let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                        return Vec::new();
                    };
                    chunks(&v)
                })
                .map(Ok)
                .collect(),
        };
        futures_util::stream::iter(items)
    });
    Ok(Box::pin(tokens))
}

/// The text and finish reason in one streamed event. KoboldCpp sends
/// `finish_reason` as null until the last event.
fn chunks(v: &Value) -> Vec<Chunk> {
    let mut out = Vec::new();
    if let Some(t) = v
        .get("token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        out.push(Chunk::Text(t.to_string()));
    }
    if let Some(f) = v.get("finish_reason").and_then(Value::as_str) {
        out.push(Chunk::Finish(Finish::parse(f)));
    }
    out
}

pub async fn abort(target: &Target, key: &str) -> Result<(), BackendError> {
    let url = target.url("api/extra/abort");
    target
        .client
        .post(url.clone())
        .timeout(PROBE_TIMEOUT)
        .json(&json!({ "genkey": key }))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    Ok(())
}

pub async fn count_tokens(target: &Target, text: &str) -> Result<u32, BackendError> {
    let url = target.url("api/extra/tokencount");
    let res = target
        .client
        .post(url.clone())
        .timeout(PROBE_TIMEOUT)
        .json(&json!({ "prompt": text }))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    let v: Value = res
        .json()
        .await
        .map_err(|e| BackendError::BadResponse(e.to_string()))?;
    v.get("value")
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .ok_or_else(|| BackendError::BadResponse("token count missing".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_uses_kobold_names() {
        let mut s = Map::new();
        s.insert("temperature".into(), json!(0.8));
        s.insert("typical_p".into(), json!(0.9));
        s.insert("unknown".into(), json!(1));
        let body = request_body(&TextRequest {
            prompt: "Hi".into(),
            model: None,
            max_tokens: 100,
            context_length: 4096,
            samplers: s,
            stop: vec!["\nYou:".into()],
            key: "k1".into(),
            messages: vec![],
            images: vec![],
            ..TextRequest::default()
        });
        assert_eq!(body["temperature"], 0.8);
        assert_eq!(body["typical"], 0.9);
        assert!(body.get("unknown").is_none());
        assert_eq!(body["max_length"], 100);
        assert_eq!(body["max_context_length"], 4096);
        assert_eq!(body["genkey"], "k1");
        assert_eq!(body["stop_sequence"][0], "\nYou:");
        assert!(body.get("images").is_none());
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
    fn images_ride_beside_the_prompt() {
        let body = request_body(&with_image(format!(
            "Me: look{}\n",
            crate::image_marker("aa")
        )));
        assert_eq!(body["prompt"], "Me: look\n(Attached Image 1)\n\n");
        assert_eq!(body["images"], json!(["QUJD"]));
    }
}

#[cfg(test)]
mod live_tests {
    use std::time::Duration;

    use futures_util::StreamExt;

    use crate::fake::FakeKobold;
    use crate::{Target, TextRequest};

    fn target(f: &FakeKobold) -> Target {
        Target::new(
            reqwest::Client::new(),
            &url::Url::parse(&format!("{}/api", f.url())).unwrap(),
            None,
        )
    }

    #[tokio::test]
    async fn probe_stream_count_and_abort() {
        let f = FakeKobold::start(&["Hel", "lo", "!"], Duration::from_millis(1)).await;
        let t = target(&f);
        let caps = crate::detect(&t, None).await.unwrap();
        assert_eq!(caps.model.as_deref(), Some("Fake-7B"));
        assert_eq!(caps.context_length, Some(8192));
        assert_eq!(super::count_tokens(&t, "one two three").await.unwrap(), 3);

        let req = TextRequest {
            prompt: "Hi".into(),
            max_tokens: 10,
            context_length: 100,
            key: "key-1".into(),
            ..TextRequest::default()
        };
        let text: Vec<crate::Chunk> = super::stream(&t, &req)
            .await
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
            .await;
        assert_eq!(crate::text_of(&text), "Hello!");
        assert_eq!(
            text.last(),
            Some(&crate::Chunk::Finish(crate::Finish::Stop))
        );
        assert_eq!(f.requests()[0]["genkey"], "key-1");

        super::abort(&t, "key-2").await.unwrap();
        assert_eq!(f.aborted(), ["key-2"]);
    }

    #[tokio::test]
    async fn unreachable_backend_says_so() {
        let t = Target::new(
            reqwest::Client::new(),
            &url::Url::parse("http://127.0.0.1:9/").unwrap(),
            None,
        );
        let err = crate::detect(&t, None).await.unwrap_err();
        assert!(
            matches!(err, crate::BackendError::Unreachable { .. }),
            "{err}"
        );
    }
}
