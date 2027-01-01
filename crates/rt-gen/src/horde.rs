// SPDX-License-Identifier: AGPL-3.0-or-later

//! The AI Horde (GEN-10, `https://aihorde.net/api`): volunteers' machines
//! write the reply. A request is queued, then asked about until it is done,
//! so the text arrives whole and [`Chunk::Progress`] says where it stands.
//! Dropping the stream before that cancels the request on the Horde.

use std::collections::VecDeque;
use std::time::Duration;

use serde_json::{Map, Value, json};
use url::Url;

use crate::{
    BackendError, Caps, Chunk, Finish, Kind, PROBE_TIMEOUT, Progress, Target, TextRequest,
    TokenStream,
};

/// The key the Horde gives everyone without an account.
const ANONYMOUS: &str = "0000000000";
/// Name, version and where to find us, as the Horde asks of clients.
const AGENT: &str = concat!(
    "RustyTavern:",
    env!("CARGO_PKG_VERSION"),
    ":https://github.com/RustyTavern/RustyTavern"
);
/// The Horde allows one status request a second.
const POLL: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_secs(2)
};
/// The wait after the Horde says it is asked too often.
const BACK_OFF: Duration = Duration::from_secs(10);
/// The wait for a new request's id.
const SUBMIT_TIMEOUT: Duration = Duration::from_secs(60);
/// How many status requests in a row may fail, or say that no one can take
/// the request, before the reply is given up. Workers come and go.
const PATIENCE: u32 = 5;
/// The context to ask for when no worker says what it takes.
const CONTEXT: u32 = 4096;

fn endpoint(target: &Target, path: &str) -> Url {
    let mut root = target.base.clone();
    let p = root
        .path()
        .trim_end_matches('/')
        .trim_end_matches("/api/v2");
    let p = format!("{p}/api/v2/{path}");
    root.set_path(&p);
    root
}

fn request(target: &Target, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    rb.header("Client-Agent", AGENT)
        .header("apikey", target.key.as_deref().unwrap_or(ANONYMOUS).trim())
        .timeout(PROBE_TIMEOUT)
}

async fn get(target: &Target, url: &Url) -> Result<reqwest::Response, BackendError> {
    request(target, target.client.get(url.clone()))
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(url, e))
}

fn bad_key() -> BackendError {
    BackendError::BadResponse(
        "the AI Horde does not know this API key; check it on aihorde.net, or leave the key empty to use the Horde without an account".into(),
    )
}

pub async fn probe(target: &Target, model: Option<&str>) -> Result<Option<Caps>, BackendError> {
    let mut url = endpoint(target, "status/models");
    url.set_query(Some("type=text"));
    let res = get(target, &url).await?;
    if !res.status().is_success() {
        return Ok(None);
    }
    let Ok(Value::Array(list)) = res.json::<Value>().await else {
        return Ok(None);
    };
    // Models and workers are public, so only this tells a wrong key.
    if target.key.is_some() {
        let res = get(target, &endpoint(target, "find_user")).await?;
        if matches!(res.status().as_u16(), 401 | 403 | 404) {
            return Err(bad_key());
        }
    }
    let mut served: Vec<(u64, String)> = list
        .iter()
        .filter_map(|m| {
            let name = m.get("name")?.as_str()?.to_string();
            Some((m.get("count").and_then(Value::as_u64).unwrap_or(0), name))
        })
        .collect();
    // The model with the most workers answers soonest.
    served.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut models: Vec<String> = served.into_iter().map(|(_, n)| n).take(500).collect();
    // A picked model stays picked while its workers are away.
    if let Some(m) = model
        && !models.iter().any(|x| x == m)
    {
        models.push(m.to_string());
    }
    let chosen = model
        .map(str::to_string)
        .or_else(|| models.first().cloned());
    let contexts = match &chosen {
        Some(m) => contexts(target, m).await,
        None => Vec::new(),
    };
    Ok(Some(Caps {
        kind: Kind::Horde,
        model: chosen,
        version: None,
        // What every worker takes, so none is ruled out by default.
        context_length: Some(contexts.iter().min().copied().unwrap_or(CONTEXT)),
        max_context_length: contexts.iter().max().copied(),
        can_stream: false,
        can_abort: true,
        can_count_tokens: false,
        parallel: 1,
        models,
        vision: false,
        tools: true,
        service: None,
        admin: None,
        router: false,
        max_loaded: None,
        missing: false,
    }))
}

/// The context size of each worker that serves `model`. Best effort: the
/// connection works without it.
async fn contexts(target: &Target, model: &str) -> Vec<u32> {
    let mut url = endpoint(target, "workers");
    url.set_query(Some("type=text"));
    let Ok(res) = get(target, &url).await else {
        return Vec::new();
    };
    let Ok(Value::Array(workers)) = res.json::<Value>().await else {
        return Vec::new();
    };
    workers
        .iter()
        .filter(|w| w.get("maintenance_mode") != Some(&Value::Bool(true)))
        .filter(|w| {
            w.get("models")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|m| m == model))
        })
        .filter_map(|w| w.get("max_context_length")?.as_u64())
        .filter_map(|n| u32::try_from(n).ok())
        .collect()
}

/// Sampler names with the range the Horde accepts; a value outside it
/// would refuse the whole request, so it is moved to the nearest edge.
const SAMPLERS: &[(&str, &str, f64, f64)] = &[
    ("temperature", "temperature", 0.0, 5.0),
    ("top_p", "top_p", 0.001, 1.0),
    ("top_k", "top_k", 0.0, 200.0),
    ("min_p", "min_p", 0.0, 1.0),
    ("top_a", "top_a", 0.0, 1.0),
    ("typical_p", "typical", 0.0, 1.0),
    ("tfs", "tfs", 0.0, 1.0),
    ("rep_pen", "rep_pen", 1.0, 3.0),
    ("rep_pen_range", "rep_pen_range", 0.0, 4096.0),
    ("rep_pen_slope", "rep_pen_slope", 0.0, 10.0),
];

pub fn request_body(req: &TextRequest) -> Value {
    let mut params = Map::new();
    for (from, to, min, max) in SAMPLERS {
        let Some(v) = req.samplers.get(*from) else {
            continue;
        };
        let Some(n) = v.as_f64() else { continue };
        let v = if n < *min || n > *max {
            let edge = n.clamp(*min, *max);
            if edge.fract() == 0.0 {
                json!(edge as i64)
            } else {
                json!(edge)
            }
        } else {
            v.clone()
        };
        params.insert((*to).into(), v);
    }
    params.insert("n".into(), json!(1));
    params.insert("max_length".into(), json!(req.max_tokens.clamp(16, 16_384)));
    params.insert(
        "max_context_length".into(),
        json!(req.context_length.clamp(80, 1_048_576)),
    );
    let stop: Vec<&String> = req.stop.iter().filter(|s| !s.is_empty()).collect();
    if !stop.is_empty() {
        params.insert("stop_sequence".into(), json!(stop));
    }
    json!({
        "prompt": crate::strip_images(&req.prompt),
        "models": req.model.iter().collect::<Vec<_>>(),
        "params": params,
    })
}

/// An error answer, in the Horde's own words when it has some.
async fn refused(res: reqwest::Response) -> BackendError {
    let status = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 401 || v.get("rc").and_then(Value::as_str) == Some("InvalidAPIKey") {
        return bad_key();
    }
    let mut text = match v.get("message").and_then(Value::as_str) {
        Some(m) => m.to_string(),
        None => body,
    };
    if let Some(errors) = v.get("errors").and_then(Value::as_object) {
        for (field, e) in errors {
            text.push_str(&format!(" {field}: {}", e.as_str().unwrap_or_default()));
        }
    }
    BackendError::Http {
        status,
        body: text.chars().take(500).collect(),
    }
}

/// A queued request. Dropped before it is done, it cancels itself on the
/// Horde, whatever ended the stream: a stop, an error or a full reply.
struct Job {
    target: Target,
    url: Url,
    done: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (target, url) = (self.target.clone(), self.url.clone());
        rt.spawn(async move {
            // A lost cancel keeps a volunteer's machine busy for nothing.
            for _ in 0..3 {
                match request(&target, target.client.delete(url.clone()))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() || r.status().as_u16() == 404 => return,
                    _ => tokio::time::sleep(POLL).await,
                }
            }
        });
    }
}

enum Status {
    Waiting(Progress),
    /// No worker can take the request right now.
    Impossible,
    Done(Vec<Chunk>),
}

/// Reads a status answer.
fn status(v: &Value, stop: &[String]) -> Result<Status, BackendError> {
    let failed = |m: &str| Err(BackendError::BadResponse(m.into()));
    let flag = |k: &str| v.get(k).and_then(Value::as_bool);
    if flag("faulted") == Some(true) {
        return failed("the AI Horde could not finish the reply; try again");
    }
    if flag("done") == Some(true) {
        let Some(g) = v.get("generations").and_then(|g| g.get(0)) else {
            return failed("the AI Horde finished without a reply; try again");
        };
        let censored = g
            .get("state")
            .and_then(Value::as_str)
            .is_some_and(|s| s != "ok")
            || g.get("gen_metadata")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|m| m["type"] == "censorship"));
        if censored {
            return failed("the AI Horde's content filter blocked the reply");
        }
        let text = g.get("text").and_then(Value::as_str).unwrap_or_default();
        // The text keeps the stop sequence that ended it. The Horde does
        // not say why a reply without one ended.
        let end = stop
            .iter()
            .filter(|s| !s.is_empty())
            .filter_map(|s| text.find(s.as_str()))
            .min();
        let mut out = vec![Chunk::Text(text[..end.unwrap_or(text.len())].to_string())];
        out.extend(end.map(|_| Chunk::Finish(Finish::Stop)));
        return Ok(Status::Done(out));
    }
    if flag("is_possible") == Some(false) {
        return Ok(Status::Impossible);
    }
    let n = |k: &str| {
        v.get(k)
            .and_then(Value::as_u64)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    };
    Ok(Status::Waiting(Progress {
        queue_position: n("queue_position"),
        wait_seconds: n("wait_time"),
    }))
}

struct Poll {
    job: Job,
    stop: Vec<String>,
    wait: Duration,
    /// Status requests in a row that failed, and that said `Impossible`.
    failed: u32,
    impossible: u32,
    ready: VecDeque<Chunk>,
    over: bool,
}

impl Poll {
    async fn next(&mut self) -> Option<Result<Chunk, BackendError>> {
        loop {
            if let Some(c) = self.ready.pop_front() {
                return Some(Ok(c));
            }
            if self.over {
                return None;
            }
            tokio::time::sleep(self.wait).await;
            self.wait = POLL;
            match self.ask().await {
                Ok(Some(c)) => return Some(Ok(c)),
                Ok(None) => {}
                Err(e) => {
                    self.over = true;
                    return Some(Err(e));
                }
            }
        }
    }

    /// Asks once. `None` means to look again: either `ready` holds the
    /// reply or there is nothing to say yet.
    async fn ask(&mut self) -> Result<Option<Chunk>, BackendError> {
        let answer = match get(&self.job.target, &self.job.url).await {
            Ok(res) if res.status().is_success() => {
                let url = &self.job.url;
                res.json::<Value>()
                    .await
                    .map_err(|e| BackendError::from_reqwest(url, e))
            }
            Ok(res) if res.status().as_u16() == 429 => {
                self.wait = BACK_OFF;
                return Ok(None);
            }
            Ok(res) if res.status().as_u16() == 404 => {
                self.job.done = true;
                return Err(BackendError::BadResponse(
                    "the AI Horde dropped the request before a worker finished it; try again, or pick a model with more workers".into(),
                ));
            }
            Ok(res) => Err(refused(res).await),
            Err(e) => Err(e),
        };
        let v = match answer {
            Ok(v) => v,
            Err(e) => {
                self.failed += 1;
                return if self.failed >= PATIENCE {
                    Err(e)
                } else {
                    Ok(None)
                };
            }
        };
        self.failed = 0;
        match status(&v, &self.stop)? {
            Status::Waiting(p) => {
                self.impossible = 0;
                Ok(Some(Chunk::Progress(p)))
            }
            Status::Impossible => {
                self.impossible += 1;
                if self.impossible >= PATIENCE {
                    return Err(BackendError::BadResponse(
                        "no AI Horde worker can write this reply right now; lower the context size or the reply length, or pick another model".into(),
                    ));
                }
                Ok(None)
            }
            Status::Done(chunks) => {
                self.job.done = true;
                self.over = true;
                self.ready.extend(chunks);
                Ok(None)
            }
        }
    }
}

pub async fn stream(target: &Target, req: &TextRequest) -> Result<TokenStream, BackendError> {
    if req.model.as_deref().unwrap_or("").is_empty() {
        return Err(BackendError::BadResponse(
            "no AI Horde model is selected for this connection; pick one under Connections".into(),
        ));
    }
    let url = endpoint(target, "generate/text/async");
    let res = request(target, target.client.post(url.clone()))
        .json(&request_body(req))
        // An answer that is missed leaves a job no one can cancel.
        .timeout(SUBMIT_TIMEOUT)
        .send()
        .await
        .map_err(|e| BackendError::from_reqwest(&url, e))?;
    if !res.status().is_success() {
        return Err(refused(res).await);
    }
    let v: Value = res
        .json()
        .await
        .map_err(|e| BackendError::BadResponse(e.to_string()))?;
    // The id goes into an address, so it must look like one.
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .ok_or_else(|| BackendError::BadResponse("the AI Horde gave no request id".into()))?;
    let poll = Poll {
        job: Job {
            target: target.clone(),
            url: endpoint(target, &format!("generate/text/status/{id}")),
            done: false,
        },
        stop: req.stop.clone(),
        wait: POLL,
        failed: 0,
        impossible: 0,
        ready: VecDeque::new(),
        over: false,
    };
    Ok(Box::pin(futures_util::stream::unfold(
        poll,
        |mut p| async move { p.next().await.map(|c| (c, p)) },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_stays_in_the_hordes_ranges() {
        let samplers = json!({"temperature": 0.8, "top_k": 500, "rep_pen": 0.5, "top_p": 0,
            "typical_p": 0.9, "seed": 4, "min_p": null});
        let body = request_body(&TextRequest {
            prompt: format!("Hi{}", crate::image_marker("aa")),
            model: Some("koboldcpp/M".into()),
            max_tokens: 5,
            context_length: 4096,
            samplers: samplers.as_object().unwrap().clone(),
            stop: vec!["\nYou:".into(), String::new()],
            ..TextRequest::default()
        });
        assert_eq!(
            body,
            json!({
                "prompt": "Hi", "models": ["koboldcpp/M"],
                "params": {
                    "temperature": 0.8, "top_k": 200, "rep_pen": 1, "top_p": 0.001,
                    "typical": 0.9, "n": 1, "max_length": 16, "max_context_length": 4096,
                    "stop_sequence": ["\nYou:"],
                }
            })
        );
    }

    #[test]
    fn status_answers() {
        let stop = ["\nYou:".to_string()];
        let read = |v: Value| status(&v, &stop);
        assert!(matches!(
            read(json!({"done": false, "is_possible": true, "queue_position": 3, "wait_time": 40})),
            Ok(Status::Waiting(Progress {
                queue_position: 3,
                wait_seconds: 40
            }))
        ));
        assert!(matches!(
            read(json!({"done": false, "is_possible": false})),
            Ok(Status::Impossible)
        ));
        assert!(read(json!({"done": false, "faulted": true})).is_err());
        assert!(read(json!({"done": true, "generations": []})).is_err());
        let Ok(Status::Done(c)) =
            read(json!({"done": true, "generations": [{"text": "Hey.\nYou: x", "state": "ok"}]}))
        else {
            panic!()
        };
        assert_eq!(c, [Chunk::Text("Hey.".into()), Chunk::Finish(Finish::Stop)]);
        for g in [
            json!({"text": "", "state": "censored"}),
            json!({"text": "", "state": "ok", "gen_metadata": [{"type": "censorship", "value": "csam"}]}),
        ] {
            assert!(read(json!({"done": true, "generations": [g]})).is_err());
        }
    }
}
