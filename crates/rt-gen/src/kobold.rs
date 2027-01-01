// SPDX-License-Identifier: AGPL-3.0-or-later

//! KoboldCpp (GEN-04), through its native API: streamed generation, abort by
//! key, and exact token counts from the loaded model's tokenizer.

use std::collections::VecDeque;
use std::time::Duration;

use reqwest::{RequestBuilder, Response};
use serde_json::{Map, Value, json};
use url::Url;

use crate::sse::SseReader;
use crate::{
    Admin, BackendError, Caps, Chunk, Finish, Kind, PROBE_TIMEOUT, Target, TextRequest, TokenStream,
};

async fn get_json(target: &Target, path: &str) -> Result<Option<Value>, BackendError> {
    let url = target.url(path);
    let ask = target.client.get(url.clone());
    answer(url, ask).await
}

async fn answer(url: Url, ask: RequestBuilder) -> Result<Option<Value>, BackendError> {
    let res = ask
        .timeout(PROBE_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Ok(None);
    }
    Ok(res.json::<Value>().await.ok())
}

/// An admin call, with the password when there is one.
fn admin(target: &Target, ask: RequestBuilder) -> RequestBuilder {
    match &target.admin_password {
        Some(p) => ask.bearer_auth(p),
        None => ask,
    }
}

/// In the list, but not a model.
const UNLOAD: &str = "unload_model";

/// The files it can load, when it was started for that.
async fn files(target: &Target, version: &Value) -> Result<(Admin, Vec<String>), BackendError> {
    let mode = version.get("admin").and_then(Value::as_u64).unwrap_or(0);
    if mode == 0 {
        return Ok((Admin::Off, Vec::new()));
    }
    let url = target.url("api/admin/list_options");
    let ask = admin(target, target.client.get(url.clone()));
    let mut files: Vec<String> = answer(url, ask)
        .await?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    // The list is empty when the password is wrong. Otherwise it has at
    // least the entries that are no files.
    let locked = files.is_empty() && mode == 2;
    files.retain(|f| f != UNLOAD);
    Ok((if locked { Admin::Locked } else { Admin::On }, files))
}

/// Asks for another model. KoboldCpp says yes at once and then starts again
/// with it, so nothing answers for a while. False when it refuses.
pub async fn load(target: &Target, file: &str) -> Result<bool, BackendError> {
    let url = target.url("api/admin/reload_config");
    let ask = target
        .client
        .post(url.clone())
        .timeout(PROBE_TIMEOUT)
        .json(&json!({ "filename": file }));
    let res = match admin(target, ask).send().await {
        Ok(res) => res,
        Err(e) if e.is_connect() => return Err(BackendError::from_reqwest(&url, e)),
        // It may have gone down before its answer was out.
        Err(_) => return Ok(true),
    };
    if !res.status().is_success() {
        return Ok(false);
    }
    let said = res.json::<Value>().await.ok();
    let no = said.and_then(|v| v.get("success").and_then(Value::as_bool)) == Some(false);
    Ok(!no)
}

/// How long the program that answers has run. KoboldCpp starts a new one for
/// each load. `None` when it does not say.
pub async fn uptime(target: &Target) -> Option<Duration> {
    let perf = get_json(target, "api/extra/perf").await.ok()??;
    Duration::try_from_secs_f64(perf.get("uptime")?.as_f64()?).ok()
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
    let (admin, models) = files(target, &version).await?;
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
        models,
        // True when KoboldCpp was started with a vision projector (mmproj).
        vision: version
            .get("vision")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        tools: true,
        service: None,
        admin: Some(admin),
        router: false,
        max_loaded: None,
        missing: false,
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
        ("dry_range", "dry_penalty_last_n"),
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
    let mut body = samplers(&crate::with_dry_range(req));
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

/// How long KoboldCpp gets to close the connection after a reply that
/// arrived in one piece. It closes right after a real one.
const CLOSE_AFTER: Duration = Duration::from_millis(500);
/// How often it is told again to stop a reply whose text cannot be read.
const ABORT_EVERY: Duration = Duration::from_secs(1);
/// How many times one reply is asked for before giving up.
const TRIES: u32 = 3;

/// Streams a reply, without the previous one KoboldCpp may send instead.
///
/// All its replies go through one buffer, and it starts reading a fixed
/// time after the request. When the new reply is slower to begin than that,
/// it sends the whole previous reply, perhaps another chat's, as if it were
/// finished. It then writes the real one without sending it, so the
/// connection stays open; that is how the two are told apart.
pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    let reply = Reply {
        res: request(target, req).await?,
        target: target.clone(),
        req: req.clone(),
        reader: SseReader::default(),
        ready: VecDeque::new(),
        begun: false,
        tries: 1,
    };
    Ok(Box::pin(futures_util::stream::try_unfold(
        reply,
        |mut r| async move { Ok(r.next().await?.map(|c| (c, r))) },
    )))
}

async fn request(target: &Target, req: &TextRequest) -> Result<Response, BackendError> {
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
    Ok(res)
}

/// A reply being read.
struct Reply {
    target: Target,
    req: TextRequest,
    res: Response,
    reader: SseReader,
    /// Read but not handed on yet.
    ready: VecDeque<Chunk>,
    /// The first event is known to belong to this reply.
    begun: bool,
    tries: u32,
}

impl Reply {
    async fn next(&mut self) -> Result<Option<Chunk>, BackendError> {
        loop {
            if let Some(c) = self.ready.pop_front() {
                return Ok(Some(c));
            }
            let Some(bytes) = self.read().await? else {
                return Ok(None);
            };
            for ev in self.reader.push(&bytes) {
                let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                    continue;
                };
                let new = chunks(&v);
                let whole = new.iter().any(|c| matches!(c, Chunk::Finish(_)));
                if !self.begun && whole && !self.closes().await? {
                    self.ask_again().await?;
                    break;
                }
                self.begun = true;
                self.ready.extend(new);
            }
        }
    }

    async fn read(&mut self) -> Result<Option<Vec<u8>>, BackendError> {
        match self.res.chunk().await {
            Ok(b) => Ok(b.map(|b| b.to_vec())),
            Err(e) => Err(BackendError::from_reqwest(
                &self.target.url("api/extra/generate/stream"),
                e,
            )),
        }
    }

    /// Whether KoboldCpp ends the response now, as it does after a reply it
    /// really finished.
    async fn closes(&mut self) -> Result<bool, BackendError> {
        let end = async {
            while self.read().await?.is_some() {}
            Ok(())
        };
        match tokio::time::timeout(CLOSE_AFTER, end).await {
            Ok(ended) => ended.map(|()| true),
            Err(_) => Ok(false),
        }
    }

    /// Stops the reply that is being written unseen, then asks for it again.
    async fn ask_again(&mut self) -> Result<(), BackendError> {
        // An abort that arrives before the reply has begun is lost, so it is
        // repeated until the connection closes. Only then is the next
        // request safe from it, as both use the same key.
        loop {
            let _ = abort(&self.target, &self.req.key).await;
            let end = async { while let Ok(Some(_)) = self.read().await {} };
            if tokio::time::timeout(ABORT_EVERY, end).await.is_ok() {
                break;
            }
        }
        if self.tries == TRIES {
            return Err(BackendError::Stale);
        }
        self.tries += 1;
        self.res = request(&self.target, &self.req).await?;
        self.reader = SseReader::default();
        Ok(())
    }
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

    #[test]
    fn the_dry_range_is_a_number_of_tokens() {
        let sent = |range: Value| {
            let req = TextRequest {
                context_length: 8192,
                samplers: Map::from_iter([("dry_range".to_string(), range)]),
                ..TextRequest::default()
            };
            request_body(&req).get("dry_penalty_last_n").cloned()
        };
        assert_eq!(sent(json!(2048)), Some(json!(2048)));
        // KoboldCpp documents no value for the whole context.
        assert_eq!(sent(json!(0)), Some(json!(8192)));
        assert_eq!(sent(json!(-1)), Some(json!(8192)));
        assert_eq!(sent(Value::Null), None);
        let unset = request_body(&TextRequest::default());
        assert!(unset.get("dry_penalty_last_n").is_none());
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
    async fn the_admin_list_and_a_load() {
        use crate::Admin;
        use crate::fake::FakeFile;
        let files = [
            FakeFile::new("a.kcpps", "A-7B", 4096),
            FakeFile::new("sub/b.gguf", "b", 8192),
        ];
        let f = FakeKobold::start_admin(&["Hi"], Duration::ZERO, &files, 1).await;
        f.set_admin_password("open");
        let t = target(&f);
        let caps = crate::detect(&t, None).await.unwrap();
        assert_eq!((caps.admin, caps.models.len()), (Some(Admin::Locked), 0));
        assert!(!super::load(&t, "sub/b.gguf").await.unwrap());

        let t = t.with_admin_password(Some("open".into()));
        assert!(!format!("{t:?}").contains("open"));
        let caps = crate::detect(&t, None).await.unwrap();
        assert_eq!(caps.admin, Some(Admin::On));
        assert_eq!(caps.models, ["a.kcpps", "sub/b.gguf", "initial_model"]);
        assert!(super::load(&t, "sub/b.gguf").await.unwrap());
        assert!(super::probe(&t).await.unwrap().is_none(), "it loads now");
        tokio::time::sleep(Duration::from_millis(80)).await;
        let caps = super::probe(&t).await.unwrap().unwrap();
        assert_eq!(caps.model.as_deref(), Some("b"));
    }

    async fn reply(f: &FakeKobold) -> Result<String, crate::BackendError> {
        let req = TextRequest {
            max_tokens: 10,
            key: "key-1".into(),
            ..TextRequest::default()
        };
        let mut text = String::new();
        let mut s = super::stream(&target(f), &req).await?;
        while let Some(c) = s.next().await {
            if let crate::Chunk::Text(t) = c? {
                text.push_str(&t);
            }
        }
        Ok(text)
    }

    #[tokio::test]
    async fn the_previous_reply_is_not_taken_for_this_one() {
        let f =
            FakeKobold::start_script(&[&["Old", " one"], &["New"]], Duration::from_millis(1)).await;
        assert_eq!(reply(&f).await.unwrap(), "Old one");
        f.send_previous(2);
        assert_eq!(reply(&f).await.unwrap(), "New");
        assert_eq!(f.aborted(), ["key-1", "key-1"]);
    }

    #[tokio::test]
    async fn a_server_that_only_sends_old_replies_is_an_error() {
        let f = FakeKobold::start(&["Old"], Duration::from_millis(1)).await;
        reply(&f).await.unwrap();
        f.send_previous(3);
        let err = reply(&f).await.unwrap_err();
        assert!(matches!(err, crate::BackendError::Stale), "{err}");
    }

    #[tokio::test]
    async fn a_reply_in_one_piece_is_kept() {
        let f = FakeKobold::start(&["Yes."], Duration::from_millis(1)).await;
        f.send_whole();
        assert_eq!(reply(&f).await.unwrap(), "Yes.");
        assert_eq!(f.requests().len(), 1);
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
