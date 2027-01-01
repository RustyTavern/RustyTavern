// SPDX-License-Identifier: AGPL-3.0-or-later

//! NovelAI's text models (GEN-10), through the chat completions its API
//! documents at `https://text.novelai.net/docs`. NovelAI lays the prompt
//! out for the model itself. Its older models (Kayra, Erato) have another
//! API whose stream is undocumented, so they are not offered.

use serde_json::{Map, Value, json};

use crate::service::ChatReader;
use crate::{BackendError, Caps, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream};

/// The model list does not say how much a model reads. GLM-4.6 and Xialong
/// read 28,672 tokens, and up to 8,192 more that NovelAI may cut
/// (`https://docs.novelai.net/en/text/models/`).
const CONTEXT: u32 = 28_672;
const MAX_CONTEXT: u32 = 36_864;

/// The API at `target`, whether or not its `/oa/v1` was entered too.
fn endpoint(target: &Target, path: &str) -> url::Url {
    let mut root = target.base.clone();
    let p = root.path().trim_end_matches('/').trim_end_matches("/oa");
    let p = format!("{p}/oa/v1/{path}");
    root.set_path(&p);
    root
}

fn bad_token() -> BackendError {
    BackendError::BadResponse(
        "NovelAI refused the API key; on novelai.net open the account settings, get a persistent API token and use it as the key".into(),
    )
}

pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let url = endpoint(target, "models");
    let res = target
        .auth(target.client.get(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if matches!(res.status().as_u16(), 401 | 403) {
        return Err(bad_token());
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
    let models: Vec<String> = data
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let chosen = match model {
        Some(m) if !models.iter().any(|x| x == m) => {
            return Err(BackendError::NoModel(format!(
                "NovelAI has no model named {m} for this account"
            )));
        }
        Some(m) => Some(m.to_string()),
        None => models.first().cloned(),
    };
    Ok(Some(Caps {
        kind: Kind::Novelai,
        model: chosen,
        version: None,
        context_length: Some(CONTEXT),
        max_context_length: Some(MAX_CONTEXT),
        can_stream: true,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        models,
        vision: false,
        tools: false,
        service: None,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

const NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("top_k", "top_k"),
    ("min_p", "min_p"),
    ("presence_penalty", "presence_penalty"),
    ("frequency_penalty", "frequency_penalty"),
    ("seed", "seed"),
];

pub fn request_body(req: &TextRequest) -> Value {
    let mut body: Map<String, Value> =
        crate::map_samplers(&crate::without_random_seed(&req.samplers), NAMES);
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": crate::strip_images(&m.content) }))
        .collect();
    body.insert("model".into(), json!(req.model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));
    let stop: Vec<&String> = req.stop.iter().filter(|s| !s.is_empty()).collect();
    if !stop.is_empty() {
        body.insert("stop".into(), json!(stop));
    }
    Value::Object(body)
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no NovelAI model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = endpoint(target, "chat/completions");
    let res = target
        .auth(target.client.post(url.clone()))
        .json(&request_body(req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if res.status().as_u16() == 401 {
        return Err(bad_token());
    }
    let mut reader = ChatReader::new(None);
    crate::sse::json_chunks(url, res, move |v| reader.read(v)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Message, Role};

    #[test]
    fn the_api_is_found_from_any_of_its_addresses() {
        for u in [
            "https://text.novelai.net",
            "https://text.novelai.net/oa/v1",
            "https://text.novelai.net/oa/v1/",
        ] {
            let t = Target::new(reqwest::Client::new(), &url::Url::parse(u).unwrap(), None);
            assert_eq!(
                endpoint(&t, "models").as_str(),
                "https://text.novelai.net/oa/v1/models",
                "{u}"
            );
        }
    }

    #[test]
    fn body_has_only_documented_fields() {
        let samplers = json!({"temperature": 1.0, "min_p": 0.05, "rep_pen": 1.1, "top_a": 0.2});
        let body = request_body(&TextRequest {
            model: Some("glm-4-6".into()),
            max_tokens: 200,
            samplers: samplers.as_object().unwrap().clone(),
            stop: vec!["\nYou:".into()],
            messages: vec![Message {
                role: Role::User,
                content: "Hi".into(),
            }],
            ..TextRequest::default()
        });
        assert_eq!(
            body,
            json!({
                "model": "glm-4-6", "temperature": 1.0, "min_p": 0.05, "max_tokens": 200,
                "stream": true, "stop": ["\nYou:"],
                "messages": [{"role": "user", "content": "Hi"}],
            })
        );
    }
}
