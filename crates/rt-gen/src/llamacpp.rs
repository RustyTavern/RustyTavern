// SPDX-License-Identifier: AGPL-3.0-or-later

//! llama.cpp's server (`llama-server`, GEN-06) through its native API: the
//! prompt goes in as text, samplers keep llama.cpp's full set (DRY, XTC),
//! and token counts come from the loaded model's tokenizer. It stops a
//! generation when the client disconnects.

use std::time::Duration;

use serde_json::{Map, Value, json};
use url::Url;

use crate::{
    BackendError, Caps, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream, map_samplers,
};

/// Started without a model, it is a router (#1198): it lists models, loads
/// the one a request names and sends the request there.
pub struct Router {
    /// It loads a model that a request names.
    pub autoload: bool,
    /// How many models it holds at most, when it says so and has a limit.
    most: Option<u32>,
    pub models: Vec<Listed>,
    version: Option<String>,
}

/// A model of a router.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: String,
    aliases: Vec<String>,
    pub state: State,
    /// Its last load failed.
    pub failed: bool,
    /// What a slot has, or will have at most when it is not loaded.
    context_length: Option<u32>,
    vision: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unloaded,
    Downloading,
    Loading,
    /// Also one that sleeps: it wakes up for a request.
    Ready,
}

impl Listed {
    /// Whether `model` is its name or one of its other names.
    pub fn is(&self, model: &str) -> bool {
        self.id == model || self.aliases.iter().any(|a| a == model)
    }
}

impl Router {
    pub fn find(&self, model: &str) -> Option<&Listed> {
        self.models.iter().find(|m| m.is(model))
    }

    /// The models that take all its places; `None` when it has room for one
    /// more, or does not say.
    pub fn full(&self) -> Option<Vec<&Listed>> {
        let up = |m: &&Listed| matches!(m.state, State::Loading | State::Ready);
        let up: Vec<&Listed> = self.models.iter().filter(up).collect();
        (up.len() >= self.most? as usize).then_some(up)
    }

    fn read(props: &Value, list: &Value) -> Router {
        let text = |v: &Value, key: &str| v.get(key)?.as_str().map(str::to_string);
        let models = list.get("data").and_then(Value::as_array);
        let models = models.into_iter().flatten().filter_map(|m| {
            let state = match m.pointer("/status/value").and_then(Value::as_str) {
                // A download that was cut short has no model yet.
                Some("incomplete") => return None,
                Some("loaded" | "sleeping") => State::Ready,
                Some("loading") => State::Loading,
                Some("downloading") => State::Downloading,
                _ => State::Unloaded,
            };
            let aliases = m.get("aliases").and_then(Value::as_array);
            let inputs = m.pointer("/architecture/input_modalities");
            Some(Listed {
                id: text(m, "id")?,
                aliases: (aliases.into_iter().flatten())
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect(),
                state,
                failed: m.pointer("/status/failed") == Some(&Value::Bool(true)),
                context_length: number(m.get("context_length")),
                vision: (inputs.and_then(Value::as_array))
                    .is_some_and(|i| i.iter().any(|x| x == "image")),
            })
        });
        Router {
            autoload: props.get("models_autoload").and_then(Value::as_bool) != Some(false),
            // 0 means no limit.
            most: number(props.get("max_instances")),
            models: models.collect(),
            version: text(props, "build_info"),
        }
    }

    /// What the list tells about a model, without loading it.
    fn caps(&self, model: &Listed, name: &str) -> Caps {
        Caps {
            kind: Kind::Llamacpp,
            model: Some(name.to_string()),
            version: self.version.clone(),
            context_length: model.context_length,
            max_context_length: None,
            can_stream: true,
            can_abort: true,
            can_count_tokens: true,
            // Only known once it is loaded.
            parallel: 1,
            models: self.models.iter().map(|m| m.id.clone()).collect(),
            vision: model.vision,
            tools: true,
            service: None,
            admin: None,
            router: true,
        }
    }

    /// The same for a model that is not in the list any more.
    fn caps_without(&self, name: &str) -> Caps {
        let gone = Listed {
            id: name.to_string(),
            aliases: Vec::new(),
            state: State::Unloaded,
            failed: false,
            context_length: None,
            vision: false,
        };
        self.caps(&gone, name)
    }

    /// The same with what `/props` says once the model is loaded.
    fn loaded_caps(&self, model: &Listed, name: &str, props: &Value) -> Caps {
        let listed = self.caps(model, name);
        let context = props.pointer("/default_generation_settings/n_ctx");
        Caps {
            // This is the size of one slot already.
            context_length: number(context).or(listed.context_length),
            parallel: number(props.get("total_slots")).unwrap_or(1),
            vision: (props.pointer("/modalities/vision"))
                .and_then(Value::as_bool)
                .unwrap_or(listed.vision),
            ..listed
        }
    }
}

/// A count above 0.
fn number(v: Option<&Value>) -> Option<u32> {
    let n = u32::try_from(v?.as_u64()?).ok()?;
    (n > 0).then_some(n)
}

/// Why a router does not send a request to a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The request names none.
    Unnamed,
    /// It does not list the model.
    Gone,
    /// It is not loaded, and the request does not load it.
    NotLoaded,
    Failed,
}

impl Refusal {
    /// Reads llama.cpp's own sentences, because it has one code for most.
    fn of(e: &BackendError) -> Option<Refusal> {
        let BackendError::Http { status, body } = e else {
            return None;
        };
        let says = |words: &str| body.contains(words);
        match status {
            400 if says("model name is missing") => Some(Refusal::Unnamed),
            400 if says("model") && says("not found") => Some(Refusal::Gone),
            400 if says("model is not loaded") || says("is not running") => {
                Some(Refusal::NotLoaded)
            }
            // Not an image that failed to load, for example.
            500 if says("model name=") && says("failed to load") => Some(Refusal::Failed),
            _ => None,
        }
    }

    /// What happened and what to do.
    pub fn explain(self, target: &Target) -> BackendError {
        let at = &target.base;
        let model = target.router_model.as_deref().unwrap_or_default();
        BackendError::Model(match self {
            Refusal::Unnamed => format!(
                "llama.cpp on {at} has several models now, and none is picked. Press Check again for this connection under Settings, Connections, then pick one."
            ),
            Refusal::Gone => format!(
                "Could not load \"{model}\" on {at}: llama.cpp does not list it any more. Put it back, or pick another model under Settings, Connections."
            ),
            Refusal::NotLoaded => format!(
                "\"{model}\" is not loaded on {at}, and llama.cpp does not load models for a reply. Load it in llama.cpp, or start llama.cpp without --no-models-autoload, then try again."
            ),
            Refusal::Failed => format!(
                "Could not load \"{model}\" on {at}: it did not start, so nothing was written. llama.cpp's own window says why; often there is not enough memory. Try again, or pick a smaller model."
            ),
        })
    }
}

/// `e` in words for the user when a router refused the model.
fn explained(target: &Target, e: BackendError) -> BackendError {
    // One with a single model has no other reason to speak of models.
    let routes = |r: &Refusal| target.router_model.is_some() || *r == Refusal::Unnamed;
    (Refusal::of(&e).filter(routes)).map_or(e, |r| r.explain(target))
}

async fn get(target: &Target, url: Url, limit: Duration) -> Result<Value, BackendError> {
    let res = target
        .auth(target.client.get(url.clone()))
        .timeout(limit)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Err(crate::http_error(res).await);
    }
    (res.json().await).map_err(|e| BackendError::BadResponse(e.to_string()))
}

/// The router at `target` and its models. `None` when it has one model only.
pub async fn router(target: &Target) -> Result<Option<Router>, BackendError> {
    let props = get(target, target.url("props"), PROBE_TIMEOUT).await?;
    if !is_router(&props) {
        return Ok(None);
    }
    let list = get(target, target.url("models"), PROBE_TIMEOUT).await?;
    Ok(Some(Router::read(&props, &list)))
}

fn is_router(props: &Value) -> bool {
    props.get("role").and_then(Value::as_str) == Some("router")
}

/// Why a model has no answer yet.
#[derive(Debug)]
pub enum NoModel {
    Refused(Refusal),
    Error(BackendError),
}

/// What the picked model of a router can do. With `load` the router loads it
/// first, and the answer comes when that is done. Dropping this takes the
/// request back; a load that began goes on.
pub async fn model_caps(
    target: &Target,
    router: &Router,
    load: bool,
    limit: Duration,
) -> Result<Caps, NoModel> {
    let model = target.router_model.as_deref().unwrap_or_default();
    let Some(listed) = router.find(model) else {
        return Err(NoModel::Refused(Refusal::Gone));
    };
    let mut url = props_url(target);
    if !load {
        url.query_pairs_mut().append_pair("autoload", "false");
    }
    match get(target, url, limit).await {
        Ok(props) => Ok(router.loaded_caps(listed, model, &props)),
        Err(e) => Err(Refusal::of(&e).map_or(NoModel::Error(e), NoModel::Refused)),
    }
}

/// `/props` of the model that answers.
fn props_url(target: &Target) -> Url {
    let mut url = target.url("props");
    if let Some(model) = &target.router_model {
        url.query_pairs_mut().append_pair("model", model);
    }
    url
}

/// Without `model`, one that is loaded already, or else the first.
async fn probe_router(
    target: &Target,
    model: Option<&str>,
    props: &Value,
) -> Result<Caps, BackendError> {
    let list = get(target, target.url("models"), PROBE_TIMEOUT).await?;
    let router = Router::read(props, &list);
    let Some(first) = router.models.first() else {
        return Err(BackendError::Model(format!(
            "llama.cpp on {} has no models. Start it with --models-dir <folder>, then check again.",
            target.base
        )));
    };
    let ready = |m: &&Listed| m.state == State::Ready;
    let name = match model {
        Some(m) => m,
        None => &router.models.iter().find(ready).unwrap_or(first).id,
    };
    let Some(listed) = router.find(name) else {
        if target.router_model.as_deref() == Some(name) {
            return Ok(router.caps_without(name));
        }
        let all: Vec<&str> = router.models.iter().map(|m| m.id.as_str()).collect();
        return Err(BackendError::Model(format!(
            "llama.cpp on {} has no model named \"{name}\". It has: {}.",
            target.base,
            all.join(", ")
        )));
    };
    if listed.state == State::Ready {
        let target = target.clone().with_router_model(Some(name.to_string()));
        // It can be gone again by now. What the list says will do.
        if let Ok(caps) = model_caps(&target, &router, false, PROBE_TIMEOUT).await {
            return Ok(caps);
        }
    }
    Ok(router.caps(listed, name))
}

/// `Some(caps)` if llama.cpp's server answers at `target`. `model` picks one
/// of a router's models, and nothing is loaded for this. It has to be listed,
/// unless it is the one that `target` has already: that stays, so that the
/// user gets the new list to pick from.
pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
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
    if is_router(&props) {
        return probe_router(target, model, &props).await.map(Some);
    }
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
        router: false,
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
pub fn request_body(target: &Target, req: &TextRequest, marker: &str) -> Value {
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
    if let Some(model) = &target.router_model {
        body.insert("model".into(), json!(model));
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
    let props = get(target, props_url(target), PROBE_TIMEOUT).await.ok();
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
        .json(&request_body(target, req, &marker))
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
    .map_err(|e| explained(target, e))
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

/// `None` when a router has not loaded the model: a count is no reason to.
pub async fn count_tokens(target: &Target, text: &str) -> Result<Option<u32>, BackendError> {
    let mut url = target.url("tokenize");
    let mut body = json!({ "content": text });
    if let Some(model) = &target.router_model {
        url.query_pairs_mut().append_pair("autoload", "false");
        body["model"] = json!(model);
    }
    let res = target
        .auth(target.client.post(url.clone()))
        .timeout(PROBE_TIMEOUT)
        .json(&body)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        let e = crate::http_error(res).await;
        return match Refusal::of(&e) {
            Some(Refusal::NotLoaded) => Ok(None),
            _ => Err(explained(target, e)),
        };
    }
    let v: Value = res
        .json()
        .await
        .map_err(|e| BackendError::BadResponse(e.to_string()))?;
    v.get("tokens")
        .and_then(Value::as_array)
        .map(|t| Some(t.len() as u32))
        .ok_or_else(|| BackendError::BadResponse("token list missing".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        let url = Url::parse("http://127.0.0.1:1").unwrap();
        Target::new(reqwest::Client::new(), &url, None)
    }

    #[test]
    fn only_a_router_gets_the_name_of_the_model() {
        let req = TextRequest {
            model: Some("a".into()),
            ..TextRequest::default()
        };
        let body = |t: Target| request_body(&t, &req, DEFAULT_MEDIA_MARKER);
        assert_eq!(body(target()).get("model"), None);
        let named = target().with_router_model(Some("org/b:Q4".into()));
        assert_eq!(props_url(&named).query(), Some("model=org%2Fb%3AQ4"));
        assert_eq!(body(named)["model"], "org/b:Q4");
    }

    #[test]
    fn a_router_is_read_from_its_list() {
        let list = json!({"data": [
            {"id": "a", "aliases": ["nick"], "status": {"value": "sleeping"}, "context_length": 4096},
            {"id": "b", "status": {"value": "unloaded", "failed": true},
             "architecture": {"input_modalities": ["text", "image"]}},
            {"id": "c", "status": {"value": "downloading"}},
            {"id": "d", "status": {"value": "incomplete"}},
        ]});
        let r = Router::read(&json!({"role": "router"}), &list);
        assert!(r.autoload, "older versions do not say");
        assert_eq!(r.full(), None, "nor this");
        let full = |most: u32| {
            let props = json!({"role": "router", "max_instances": most});
            let r = Router::read(&props, &list);
            r.full().map(|up| up.len())
        };
        assert_eq!([full(0), full(1), full(2)], [None, Some(1), None]);
        let states: Vec<State> = r.models.iter().map(|m| m.state).collect();
        assert_eq!(states, [State::Ready, State::Unloaded, State::Downloading]);
        assert_eq!(r.find("nick").unwrap().id, "a");
        let b = r.find("b").unwrap();
        assert!(b.failed && b.vision && b.context_length.is_none());
        assert_eq!(r.find("d"), None);
    }

    /// An image that cannot be read is not a model that does not load.
    #[test]
    fn only_a_routers_refusals_are_explained() {
        let http = |status, body: &str| BackendError::Http {
            status,
            body: body.into(),
        };
        let said = |t: &Target, e| explained(t, e).to_string();
        let image = || http(500, "failed to load image or audio file");
        let routed = target().with_router_model(Some("b".into()));
        assert!(said(&target(), image()).contains("image or audio"));
        assert!(said(&routed, image()).contains("image or audio"));
        let failed = || http(500, "model name=b failed to load");
        assert!(said(&routed, failed()).contains("not enough memory"));
        assert!(said(&target(), failed()).contains("name=b"));
        let unnamed = http(400, "model name is missing from the request");
        assert!(said(&target(), unnamed).contains("Check again"));
    }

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
            &target(),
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
            request_body(&target(), &req, DEFAULT_MEDIA_MARKER)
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
            request_body(&target(), &TextRequest::default(), DEFAULT_MEDIA_MARKER)
                .get("dry_penalty_last_n")
                .is_none()
        );
    }

    #[test]
    fn images_go_in_multimodal_data() {
        let body = request_body(
            &target(),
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
