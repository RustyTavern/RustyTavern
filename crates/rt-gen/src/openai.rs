// SPDX-License-Identifier: AGPL-3.0-or-later

//! OpenAI-compatible text completions (GEN-06): `POST {api}/completions`
//! with a prompt, as served by vLLM, TabbyAPI, LM Studio, OpenRouter and
//! others. The API root is kept as entered, because services put it at
//! different paths (`/v1/`, `/api/v1/`). Generation stops when the stream
//! is dropped.

use serde_json::{Map, Value, json};

use crate::chat::{Message, Role, split};
use crate::cut::at_stops;
use crate::service::ChatReader;
use crate::{
    BackendError, Caps, Kind, PROBE_TIMEOUT, Service, Target, TextRequest, TokenStream,
    map_samplers,
};

/// The API root: the address as entered when it already ends in a
/// version (`/v1/`), otherwise that address plus `v1/`. DeepSeek documents
/// its API without a version.
pub fn api_root(target: &Target) -> url::Url {
    let path = target.api.path().trim_end_matches('/');
    let versioned = path.rsplit('/').next().is_some_and(|last| {
        last.len() >= 2 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit())
    });
    if versioned || target.service == Some(Service::Deepseek) {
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
    let status = res.status().as_u16();
    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        if status == 403 || crate::key_refused(status, &body) {
            return Err(BackendError::BadResponse(format!(
                "the API at {} refused the request ({status}); check the API key",
                api_root(target),
            )));
        }
        return Ok(None);
    }
    let Ok(list) = res.json::<Value>().await else {
        return Ok(None);
    };
    let Some(data) = list.get("data").and_then(Value::as_array) else {
        return Ok(None);
    };
    let owner = data.first().and_then(|m| m.get("owned_by"));
    let service = named(target.service, owner.and_then(Value::as_str));
    let grok = match service {
        Some(Service::Xai) => language_models(target).await,
        _ => None,
    };
    let ids: Vec<&Value> = data
        .iter()
        .filter(|m| m.get("id").is_some() && writes_chat(service, m, grok.as_deref()))
        .collect();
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
                return Err(BackendError::NoModel(format!(
                    "the API has no model named {m}; it lists {} models",
                    ids.len()
                )));
            }
        },
        // TabbyAPI lists every model on disk; the loaded one has a length.
        None => ids
            .iter()
            .find(|m| service == Some(Service::Tabbyapi) && m["max_model_len"].is_u64())
            .or(ids.first())
            .copied(),
    };
    // OpenRouter and some servers say how long each model's context is.
    let context = chosen.and_then(|m| {
        m.get("context_length")
            .or_else(|| m.get("max_model_len"))
            .or_else(|| m.get("max_context_length"))
            .or_else(|| m.get("context_window"))
            .or_else(|| m.get("top_provider").and_then(|p| p.get("context_length")))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    });
    let context = context.or((service == Some(Service::Deepseek)).then_some(DEEPSEEK_CONTEXT));
    let vision = chosen.is_some_and(|m| sees_images(target, service, m, grok.as_deref()));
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
        vision,
        tools: chosen.is_none_or(|m| calls_tools(service, m)),
        service,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

/// The service at an address. Servers people run themselves say in their
/// model list what they are, and that counts more than what was picked for
/// them: the sampler names depend on it.
fn named(picked: Option<Service>, owner: Option<&str>) -> Option<Service> {
    match picked {
        Some(s) if s.chat_only() => Some(s),
        _ if owner == Some("koboldcpp") => None,
        _ => Service::from_owner(owner).or(picked),
    }
}

/// DeepSeek's list does not say; its docs give this for every model.
const DEEPSEEK_CONTEXT: u32 = 1_000_000;

/// xAI's `/models` also lists image and video models and leaves out what a
/// model reads; its `/language-models` has only those that write.
async fn language_models(target: &Target) -> Option<Vec<Value>> {
    let url = endpoint(target, "language-models");
    let res = target
        .auth(target.client.get(url))
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    match res.json::<Value>().await.ok()?.get_mut("models")?.take() {
        Value::Array(a) => Some(a),
        _ => None,
    }
}

/// Whether a listed model writes chat replies, as far as the service says.
fn writes_chat(service: Option<Service>, m: &Value, grok: Option<&[Value]>) -> bool {
    let id = m.get("id").and_then(Value::as_str).unwrap_or_default();
    match service {
        Some(Service::Mistral) => {
            m.pointer("/capabilities/completion_chat") != Some(&Value::Bool(false))
        }
        // Speech models share the list and nothing marks them but the name.
        Some(Service::Groq) => !["whisper", "tts", "orpheus"].iter().any(|s| id.contains(s)),
        Some(Service::Xai) => grok.is_none_or(|g| g.iter().any(|x| x["id"] == id)),
        _ => true,
    }
}

fn sees_images(
    target: &Target,
    service: Option<Service>,
    m: &Value,
    grok: Option<&[Value]>,
) -> bool {
    let lists_image = |v: Option<&Value>| {
        v.and_then(Value::as_array)
            .map(|a| a.iter().any(|x| x == "image"))
    };
    match service {
        Some(Service::Mistral) => m.pointer("/capabilities/vision") == Some(&Value::Bool(true)),
        Some(Service::Xai) => grok
            .and_then(|g| g.iter().find(|x| x["id"] == m["id"]))
            .and_then(|x| lists_image(x.get("input_modalities")))
            .unwrap_or(false),
        // Per its docs; the list does not say.
        Some(Service::Deepseek) => m["id"] == "deepseek-flash",
        // OpenRouter and llama.cpp list what each model reads. OpenAI's
        // own list does not, but its current chat models all see images.
        _ => lists_image(m.pointer("/architecture/input_modalities"))
            .unwrap_or_else(|| is_openai(target)),
    }
}

/// False only when the service lists what a model can do and tools are not
/// in it: Mistral's capabilities, OpenRouter's parameters.
fn calls_tools(service: Option<Service>, m: &Value) -> bool {
    if service == Some(Service::Mistral) {
        return m.pointer("/capabilities/function_calling") != Some(&Value::Bool(false));
    }
    m.get("supported_parameters")
        .and_then(Value::as_array)
        .is_none_or(|a| a.iter().any(|p| p == "tools"))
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

/// The samplers and stop sequences, in the names `target` takes.
fn settings(target: &Target, req: &TextRequest) -> Map<String, Value> {
    if let Some(s) = target.service {
        return s.settings(req);
    }
    let model = req.model.as_deref().unwrap_or_default();
    let mut out = if target.api.host_str() == Some("api.anthropic.com") {
        map_samplers(
            &crate::anthropic::samplers(model, &req.samplers),
            ANTHROPIC_NAMES,
        )
    } else {
        let names = if is_openai(target) {
            openai_names(model)
        } else {
            NAMES
        };
        map_samplers(&crate::without_random_seed(&req.samplers), names)
    };
    if !req.stop.is_empty() && !refuses_stops(target, model) {
        // OpenAI accepts at most four stop sequences.
        out.insert(
            "stop".into(),
            json!(req.stop.iter().take(4).collect::<Vec<_>>()),
        );
    }
    out
}

/// Whether the model answers `stop` with a 400. [`at_stops`] cuts its
/// replies instead.
fn refuses_stops(target: &Target, model: &str) -> bool {
    match target.service {
        Some(s) => s.refuses_stops(model),
        None => is_openai(target) && !is_before_thinking(model),
    }
}

/// The reply as the model writes it, cut at the stop sequences it could not
/// be sent.
fn cut(target: &Target, req: &TextRequest, stream: TokenStream) -> TokenStream {
    if refuses_stops(target, req.model.as_deref().unwrap_or_default()) {
        at_stops(stream, &req.stop)
    } else {
        stream
    }
}

pub fn request_body(target: &Target, req: &TextRequest) -> Value {
    let mut body = settings(target, req);
    body.insert("model".into(), json!(req.model));
    // Text completion has no way to send images.
    body.insert("prompt".into(), json!(crate::strip_images(&req.prompt)));
    body.insert("max_tokens".into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));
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
        .json(&request_body(target, req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    let stream = crate::sse::json_tokens(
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
    .await?;
    Ok(cut(target, req, stream))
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

/// What GPT-5.2 and GPT-5.4 take while they do not think.
const NOT_THINKING_NAMES: &[(&str, &str)] = &[
    ("temperature", "temperature"),
    ("top_p", "top_p"),
    ("seed", "seed"),
];

/// What is left for OpenAI's thinking models.
const THINKING_NAMES: &[(&str, &str)] = &[("seed", "seed")];

/// What Anthropic reads on its chat completions address.
const ANTHROPIC_NAMES: &[(&str, &str)] = &[("temperature", "temperature"), ("top_p", "top_p")];

/// The samplers an OpenAI model takes. Models that think answer
/// `temperature`, `top_p` and the penalties with a 400, so a name this does
/// not know gets none of them, and the reply still works.
fn openai_names(model: &str) -> &'static [(&'static str, &'static str)] {
    if is_before_thinking(model) {
        return OPENAI_NAMES;
    }
    let model = model.to_lowercase();
    let name = model.strip_prefix("ft:").unwrap_or(&model);
    // These think only when asked to, which RustyTavern does not do. Only
    // the plain names and their dates: `-pro` and others always think.
    let dated = |rest: &str| rest.is_empty() || rest.starts_with("-20");
    if ["gpt-5.2", "gpt-5.4"]
        .iter()
        .any(|m| name.strip_prefix(m).is_some_and(dated))
    {
        NOT_THINKING_NAMES
    } else {
        THINKING_NAMES
    }
}

/// Whether OpenAI's `model` is of the GPT-4 kind or older, which takes every
/// setting. `ft:` starts the name of a tuned model.
fn is_before_thinking(model: &str) -> bool {
    let model = model.to_lowercase();
    let name = model.strip_prefix("ft:").unwrap_or(&model);
    let old = ["gpt-3.5", "gpt-4", "chatgpt-4o", "babbage", "davinci"]
        .iter()
        .any(|f| name.starts_with(f));
    // The search models refuse most of them too.
    old && !name.contains("-search")
}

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

pub fn chat_body(target: &Target, req: &TextRequest) -> Value {
    let mut body = settings(target, req);
    let limit = match target.service {
        Some(s) => s.limit_field(),
        None if is_openai(target) => "max_completion_tokens",
        None => "max_tokens",
    };
    let messages = if target.service == Some(Service::Mistral) {
        mistral_messages(req)
    } else {
        chat_messages(req)
    };
    body.insert("model".into(), json!(req.model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert(limit.into(), json!(req.max_tokens));
    body.insert("stream".into(), json!(true));
    let thinking = target.service == Some(Service::Deepseek);
    crate::tools::openai(
        &mut body,
        &req.tools,
        req.tools_closed,
        &req.rounds,
        thinking,
    );
    Value::Object(body)
}

/// Mistral takes system messages only at the start, and continues an
/// assistant message at the end only when it is marked as a prefix.
fn mistral_messages(req: &TextRequest) -> Vec<Value> {
    let (system, turns) = split(&req.messages, false);
    let system = (!system.is_empty()).then_some((Role::System, system));
    let messages = system
        .into_iter()
        .chain(turns)
        .map(|(role, content)| Message { role, content })
        .collect();
    let mut out = chat_messages(&TextRequest {
        messages,
        images: req.images.clone(),
        ..TextRequest::default()
    });
    if req.rounds.is_empty()
        && let Some(last) = out.last_mut().filter(|m| m["role"] == "assistant")
    {
        last["prefix"] = json!(true);
    }
    out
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
        .json(&chat_body(target, req))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    let mut reader = ChatReader::new(target.service);
    let stream = crate::sse::json_chunks(url, res, move |v| reader.read(v)).await?;
    Ok(cut(target, req, stream))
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
        let body = request_body(
            &t("http://h/"),
            &TextRequest {
                prompt: "Hi".into(),
                model: Some("m".into()),
                max_tokens: 10,
                samplers: s,
                stop: (0..6).map(|i| i.to_string()).collect(),
                ..TextRequest::default()
            },
        );
        assert_eq!(body["repetition_penalty"], 1.1);
        assert!(body.get("dry_base").is_none());
        assert_eq!(body["stop"].as_array().unwrap().len(), 4);
        assert_eq!(body["model"], "m");
    }

    fn sent(url: &str, model: &str, samplers: Value) -> Value {
        let req = TextRequest {
            model: Some(model.into()),
            samplers: samplers.as_object().unwrap().clone(),
            ..TextRequest::default()
        };
        chat_body(&t(url), &req)
    }

    #[test]
    fn openai_models_that_think_get_no_samplers() {
        let all = json!({"temperature": 0.9, "top_p": 0.95, "presence_penalty": 0.1,
            "frequency_penalty": 0.2, "seed": 7});
        let has = |model: &str| {
            let body = sent("https://api.openai.com/v1", model, all.clone());
            assert_eq!(body["seed"], 7, "{model}");
            let keys = [
                "temperature",
                "top_p",
                "presence_penalty",
                "frequency_penalty",
            ];
            let n = keys.iter().filter(|k| body.get(**k).is_some()).count();
            assert!(n == 0 || n == keys.len(), "{body}");
            n > 0
        };
        for m in [
            "gpt-4o",
            "gpt-4.1-mini",
            "GPT-4-turbo",
            "gpt-3.5-turbo",
            "chatgpt-4o-latest",
            "ft:gpt-4.1-2025-04-14:me::abc",
        ] {
            assert!(has(m), "{m}");
        }
        for m in [
            "gpt-5",
            "gpt-5-mini",
            "gpt-5.1",
            "gpt-5.2-pro",
            "gpt-5.4-pro-2026-03-05",
            "gpt-5.5",
            "gpt-6-sol",
            "o3",
            "o4-mini",
            "ft:o4-mini-2025-04-16:me::abc",
            "gpt-4o-search-preview",
            "new-model",
        ] {
            assert!(!has(m), "{m}");
        }
        // These do not think unless asked, and refuse only the penalties.
        for m in ["gpt-5.2", "gpt-5.4", "GPT-5.4-2026-03-05"] {
            let body = sent("https://api.openai.com/v1", m, all.clone());
            assert_eq!(
                (&body["temperature"], &body["top_p"]),
                (&json!(0.9), &json!(0.95)),
                "{m}"
            );
            assert!(body.get("presence_penalty").is_none(), "{m}");
            assert!(body.get("frequency_penalty").is_none(), "{m}");
        }
    }

    #[test]
    fn stop_sequences_go_only_to_models_that_take_them() {
        let has = |url: &str, model: &str| {
            let req = TextRequest {
                model: Some(model.into()),
                stop: vec!["\nYou:".into()],
                ..TextRequest::default()
            };
            let chat = chat_body(&t(url), &req).get("stop").is_some();
            assert_eq!(chat, request_body(&t(url), &req).get("stop").is_some());
            chat
        };
        let openai = "https://api.openai.com/v1";
        for m in ["gpt-4o", "GPT-4.1-mini", "ft:gpt-4.1-2025-04-14:me::abc"] {
            assert!(has(openai, m), "{m}");
        }
        for m in ["o3", "o4-mini", "gpt-5.1", "gpt-5.4", "new-model"] {
            assert!(!has(openai, m), "{m}");
        }
        assert!(has("https://openrouter.ai/api/v1", "o4-mini"));
    }

    #[test]
    fn a_server_nobody_knows_is_told_what_is_off() {
        let off = json!({"top_k": 0, "top_p": 1, "min_p": 0, "rep_pen": 1, "seed": -1});
        for url in ["http://127.0.0.1:1234/v1", "https://openrouter.ai/api/v1"] {
            let chat = sent(url, "gpt-5", off.clone());
            let text = request_body(
                &t(url),
                &TextRequest {
                    samplers: off.as_object().unwrap().clone(),
                    ..TextRequest::default()
                },
            );
            for body in [chat, text] {
                assert_eq!(
                    (&body["top_k"], &body["top_p"], &body["min_p"]),
                    (&json!(0), &json!(1), &json!(0))
                );
                assert_eq!(body["repetition_penalty"], 1);
                assert_eq!(body.get("seed"), None, "left out is random");
            }
        }
    }

    #[test]
    fn claude_on_its_chat_completions_address_follows_the_model() {
        let hot = json!({"temperature": 1.2, "top_p": 0.9, "top_k": 40});
        let url = "https://api.anthropic.com/v1";
        let new = sent(url, "claude-opus-4-8", hot.clone());
        assert!(new.get("temperature").is_none() && new.get("top_p").is_none());
        let old = sent(url, "claude-opus-4-6", hot);
        assert_eq!(old["temperature"], 1.0);
        assert!(old.get("top_p").is_none() && old.get("top_k").is_none());
    }

    #[test]
    fn mistral_gets_the_message_order_it_takes() {
        let m = |role, content: &str| Message {
            role,
            content: content.into(),
        };
        let req = TextRequest {
            messages: vec![
                m(Role::System, "Rules."),
                m(Role::System, "Card."),
                m(Role::User, "Hi"),
                m(Role::System, "Note."),
                m(Role::Assistant, "Well"),
            ],
            ..TextRequest::default()
        };
        assert_eq!(
            chat_body(&t("https://api.mistral.ai/v1"), &req)["messages"],
            json!([
                {"role": "system", "content": "Rules.\n\nCard."},
                {"role": "user", "content": "Hi\n\nNote."},
                {"role": "assistant", "content": "Well", "prefix": true},
            ])
        );
        let other = chat_body(&t("https://api.groq.com/openai/v1"), &req);
        assert_eq!(other["messages"].as_array().unwrap().len(), 5);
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
        let body = chat_body(&t("http://h/"), &req);
        assert_eq!(
            body["messages"][0]["content"][0],
            json!({"type": "text", "text": "look"})
        );
        assert_eq!(
            body["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,QUJD"
        );
        req.images.clear();
        assert_eq!(
            chat_body(&t("http://h/"), &req)["messages"][0]["content"],
            "look"
        );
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

    /// A stand-in for the service at `host`. Its `o4-mini` and `grok-4.7`
    /// refuse `stop`, and every model writes on as the other speaker.
    async fn stand_in(host: &str) -> Target {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|Json(b): Json<Value>| async move {
                let thinks = b["model"] == "o4-mini" || b["model"] == "grok-4.7";
                if thinks && b.get("stop").is_some() {
                    let m = "Unsupported parameter: 'stop' is not supported with this model.";
                    return Err((
                        axum::http::StatusCode::BAD_REQUEST,
                        Json(json!({"error": {"message": m}})),
                    ));
                }
                let body: String = ["Hello.", "\nYo", "u: And", " then?"]
                    .iter()
                    .map(|t| json!({"choices": [{"delta": {"content": t}}]}))
                    .map(|v| format!("data: {v}\n\n"))
                    .collect();
                Ok(([("content-type", "text/event-stream")], body))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder()
            .no_proxy()
            .resolve(host, addr)
            .build()
            .unwrap();
        let url = format!("http://{host}:{}/v1", addr.port());
        Target::new(client, &url::Url::parse(&url).unwrap(), None)
    }

    #[tokio::test]
    async fn a_thinking_model_answers_and_is_cut_at_the_other_speaker() {
        for (host, model) in [("api.openai.com", "o4-mini"), ("api.x.ai", "grok-4.7")] {
            let target = stand_in(host).await;
            let req = TextRequest {
                model: Some(model.into()),
                stop: vec!["\nYou:".into()],
                ..TextRequest::default()
            };
            let chunks: Vec<crate::Chunk> = crate::stream(&target, crate::Kind::OpenaiChat, &req)
                .await
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
                .await;
            assert_eq!(crate::text_of(&chunks), "Hello.", "{model}");
            assert_eq!(
                chunks.last(),
                Some(&crate::Chunk::Finish(crate::Finish::Stop)),
                "{model}"
            );
        }
    }
}
