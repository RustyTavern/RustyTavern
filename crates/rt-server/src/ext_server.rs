// SPDX-License-Identifier: AGPL-3.0-or-later

//! Server parts of extensions (EXT-02, docs/extensions.md): their hooks,
//! their own routes and starting one again. `rt_ext::wasm` runs them.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use futures_util::future::{BoxFuture, join_all};
use rt_engine::{ExtensionText, PromptAsk};
use rt_ext::mcp::Endpoint;
use rt_ext::wasm::{Call, Fault, For, Outside, Runner, problem};
use rt_store::server_extensions::{self as rows, Called, ProblemKind};
use rt_store::{Durability, Store, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode, Outcome};
use crate::events::EventHub;
use crate::ext_calls::not_in_safe_mode;
use crate::settings::device;

/// Longest text one extension can add to a prompt, in bytes.
const MAX_ADDED_BYTES: usize = 32 << 10;
/// Most places in a prompt one extension can add text at.
const MAX_ADDED: usize = 10;
/// Longest answer of a route that is kept for a request sent twice.
const MAX_KEPT_BYTES: usize = 16 << 10;
/// Hooks that run at once, over all extensions and users.
const WORKERS: usize = 2;
/// How often due schedules are looked for.
const POLL: Duration = Duration::from_secs(30);

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::post;
    axum::Router::new()
        .route("/api/ext/{id}/server/{name}", post(call))
        .route("/api/extensions/{id}/restart", post(restart))
}

type User = axum::Extension<CurrentUser>;

struct Net {
    store: Store,
    events: EventHub,
}

impl Outside for Net {
    fn client(&self, user_id: i64, url: url::Url) -> BoxFuture<'_, Result<Endpoint, String>> {
        Box::pin(async move {
            crate::net::guard_granted(&self.store, user_id, url.as_str())
                .await
                .map(|g| Endpoint {
                    client: g.client,
                    url: g.url,
                })
                .map_err(|e| e.message)
        })
    }

    fn notify(&self, user_id: i64) {
        self.events.notify(user_id);
    }
}

/// `None` when this computer cannot run them; everything else still works.
pub fn runner(store: &Store, events: &EventHub) -> Option<Arc<Runner>> {
    let net = Net {
        store: store.clone(),
        events: events.clone(),
    };
    Runner::new(store.clone(), Arc::new(net))
        .inspect_err(|e| tracing::error!(error = %e, "server extensions cannot run here"))
        .ok()
}

/// The runner, unless safe mode turned extensions off.
fn running(state: &AppState) -> Option<&Arc<Runner>> {
    state.wasm.as_ref().filter(|_| !state.safe.active())
}

/// Checks a component before it is installed.
pub async fn check(state: &AppState, wasm: Vec<u8>) -> ApiResult<()> {
    let Some(runner) = &state.wasm else {
        return Err(ApiError::bad_request(
            "This computer cannot run extensions in the server. The server log says why.",
        ));
    };
    runner.check(wasm).await.map_err(|why| {
        ApiError::bad_request(format!(
            "The file for the server cannot run here: {why}. Get a version of the extension made \
             for this RustyTavern."
        ))
    })
}

// ---- before a prompt ----

/// What `before-prompt` answers with. Unknown fields are left alone.
#[derive(Debug, Default, Deserialize)]
struct Added {
    #[serde(default)]
    add: Vec<Place>,
}

#[derive(Debug, Deserialize)]
struct Place {
    text: String,
    /// Messages from the end of the history.
    #[serde(default)]
    depth: usize,
}

/// Asks every extension that adds to prompts, side by side. One that fails
/// is left out: a reply never waits longer than one call may take.
pub async fn before_prompt(state: &AppState, ask: PromptAsk) -> Vec<ExtensionText> {
    let Some(runner) = running(state) else {
        return Vec::new();
    };
    let uid = ask.user_id;
    let called = state
        .store
        .read(move |c| rows::with_hook(c, uid, rows::BEFORE_PROMPT))
        .await;
    let called = match called {
        Ok(all) => all,
        Err(e) => {
            tracing::warn!(error = %e, "could not read which extensions add to prompts");
            return Vec::new();
        }
    };
    let asked = called.into_iter().map(|e| one_prompt(runner, &ask, e));
    // By name, so the order in the prompt stays the same between replies.
    join_all(asked).await.into_iter().flatten().collect()
}

async fn one_prompt(runner: &Arc<Runner>, ask: &PromptAsk, e: Called) -> Vec<ExtensionText> {
    let answer = runner
        .run(Call {
            user_id: ask.user_id,
            extension: e.id.clone(),
            permission: rows::BEFORE_PROMPT,
            event: rows::event_of(rows::BEFORE_PROMPT).into(),
            input: json!({
                "chat_id": ask.chat_id,
                "character_id": ask.character_id,
                "kind": ask.kind,
                "preview": ask.preview,
            }),
            chat_id: Some(ask.chat_id),
            what_for: For::Prompt,
        })
        .await;
    let answer = match answer {
        Ok(Value::Null) => return Vec::new(),
        Ok(v) => v,
        Err(why) => {
            log_fault(&e.id, &why);
            return Vec::new();
        }
    };
    let wrong = match serde_json::from_value::<Added>(answer) {
        Err(e) => e.to_string(),
        Ok(a) if a.add.len() > MAX_ADDED => format!("more than {MAX_ADDED} texts"),
        Ok(a) if a.add.iter().map(|p| p.text.len()).sum::<usize>() > MAX_ADDED_BYTES => {
            format!("more than {} KB of text", MAX_ADDED_BYTES >> 10)
        }
        Ok(a) => {
            return a
                .add
                .into_iter()
                .map(|p| ExtensionText {
                    extension: e.name.clone(),
                    text: p.text,
                    depth: p.depth,
                })
                .collect();
        }
    };
    let found = problem(
        ProblemKind::BadAnswer,
        rows::event_of(rows::BEFORE_PROMPT),
        wrong,
    );
    runner.keep(ask.user_id, e.id, e.hash, Some(found)).await;
    Vec::new()
}

/// The runner logs what is the extension's fault.
fn log_fault(id: &str, why: &Fault) {
    match why {
        Fault::Problem(_) => {}
        Fault::Store(e) => tracing::warn!(extension = %id, error = %e, "extension did not run"),
        Fault::Busy => tracing::warn!(extension = %id, "extension skipped: others still run"),
    }
}

// ---- hooks nobody waits for ----

/// Loads what is in use and runs waiting hooks until the process ends.
pub fn spawn(state: &AppState) {
    if state.wasm.is_none() {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        let dropped = state
            .store
            .write_housekeeping(Durability::Full, |tx| rows::drop_interrupted(tx))
            .await;
        if let Err(e) = dropped {
            // Without this a cut off hook would block its extension's next
            // ones, and only until the next start.
            tracing::error!(error = %e, "could not clear the hooks of the last run");
        }
        for _ in 0..WORKERS {
            tokio::spawn(work(state.clone()));
        }
        // So that the first reply does not wait for the compiler.
        let in_use = state.store.read(rows::in_use).await.unwrap_or_default();
        for id in in_use {
            if let Some(runner) = running(&state)
                && let Err(why) = runner.load(&id).await
            {
                tracing::warn!(extension = %id, ?why, "could not load an extension");
            }
        }
    });
}

async fn work(state: AppState) {
    loop {
        match next(&state).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "could not run the waiting hooks; will retry"),
        }
        tokio::select! {
            () = state.wake.wasm.notified() => {}
            () = tokio::time::sleep(POLL) => {}
        }
    }
}

/// Runs one waiting hook. False when none can run now.
pub async fn next(state: &AppState) -> rt_store::Result<bool> {
    let Some(runner) = running(state) else {
        return Ok(false);
    };
    let now = rt_store::now_secs();
    if !state.store.read(move |c| rows::any_waiting(c, now)).await? {
        return Ok(false);
    }
    let task = state
        .store
        .write_housekeeping(Durability::Full, move |tx| {
            rows::queue_due(tx, now)?;
            rows::claim(tx)
        })
        .await?;
    let Some(task) = task else {
        return Ok(false);
    };
    // Others may be able to run beside this one.
    state.wake.wasm.notify_one();
    let permission = [rows::AFTER_REPLY, rows::IMPORT, rows::SCHEDULE]
        .into_iter()
        .find(|h| *h == task.hook);
    if let Some(permission) = permission {
        let runner = Arc::clone(runner);
        let call = Call {
            user_id: task.user_id,
            extension: task.extension.clone(),
            permission,
            event: rows::event_of(&task.hook).into(),
            chat_id: task.input.get("chat_id").and_then(Value::as_i64),
            input: task.input,
            what_for: For::Later,
        };
        // In a task, so that a panic ends this hook and not the worker.
        match tokio::spawn(async move { runner.run(call).await }).await {
            Ok(Ok(_)) => {}
            Ok(Err(why)) => log_fault(&task.extension, &why),
            Err(e) => {
                tracing::error!(extension = %task.extension, error = %e, "a hook ended early")
            }
        }
    }
    let id = task.id;
    state
        .store
        .write_housekeeping(Durability::Full, move |tx| rows::done(tx, id))
        .await?;
    Ok(true)
}

// ---- routes of an extension ----

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallBody {
    pub op_id: String,
    #[serde(default)]
    pub input: Value,
    /// The chat the call is about, which it can read with `chat:read`.
    pub chat_id: Option<i64>,
}

/// What the `op_id` of a call holds.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    /// It started, and nothing says how it ended.
    Started,
    Answer(Value),
}

/// `POST /api/ext/{id}/server/{name} {op_id, input, chat_id?}`: a route of
/// the extension. It gets the event `route` and answers with JSON, which is
/// always sent as JSON, so an extension can never put a page or a script on
/// this server's address. A request sent again never runs twice.
pub async fn call(
    State(state): State<AppState>,
    user: User,
    Path((id, name)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<CallBody>,
) -> ApiResult<Json<Value>> {
    not_in_safe_mode(&state)?;
    let uid = user.0.0.id;
    let Some(runner) = state.wasm.clone() else {
        return Err(ApiError::not_found(&format!("A server part of {id}")));
    };
    let (ext, op_id, device) = (id.clone(), b.op_id.clone(), device(&headers));
    let target = format!("ext/{id}/server/{name}");
    let chat_id = b.chat_id;
    let (label, claimed) = state
        .store
        .write(Durability::Full, move |tx| {
            let e = rows::require(tx, uid, &ext, rows::SERVER)?;
            if let Some(chat) = chat_id {
                rt_store::conversation::chat_rev(tx, uid, chat)?;
            }
            let claimed = sync::once(tx, uid, &op_id, device.as_deref(), &target, || {
                Ok((Kept::Started, None))
            })?;
            Ok((e.name, claimed))
        })
        .await?;
    if claimed.replayed {
        return match serde_json::from_value(claimed.value) {
            Ok(Kept::Answer(v)) => Ok(Json(v)),
            _ => Err(ApiError {
                outcome: Outcome::MayHaveRun,
                ..failed(&label, "sent_twice", json!({}))
            }),
        };
    }

    // In a task, so that it goes on when the page goes away (core rule 4).
    let work = tokio::spawn(async move {
        let answer = runner
            .run(Call {
                user_id: uid,
                extension: id,
                permission: rows::SERVER,
                event: "route".into(),
                input: json!({ "name": name, "input": b.input, "chat_id": chat_id }),
                chat_id,
                what_for: For::Route,
            })
            .await;
        if let Ok(v) = &answer {
            let kept = json!(Kept::Answer(v.clone())).to_string();
            if kept.len() <= MAX_KEPT_BYTES {
                let saved = state
                    .store
                    .write_housekeeping(Durability::Normal, move |tx| {
                        sync::set_result(tx, uid, &b.op_id, &kept)
                    })
                    .await;
                if let Err(e) = saved {
                    tracing::warn!(error = %e, "could not keep an extension's answer");
                }
            }
        }
        answer
    });
    match work.await.map_err(ApiError::internal)? {
        Ok(v) => Ok(Json(v)),
        Err(Fault::Store(e)) => Err(e.into()),
        Err(Fault::Busy) => Err(ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            ..failed(&label, "busy", json!({}))
        }),
        Err(Fault::Problem(p)) => {
            let variant = match p.kind {
                ProblemKind::Said => "said",
                ProblemKind::Timeout => "timeout",
                ProblemKind::Memory => "memory",
                _ => "crashed",
            };
            Err(failed(&label, variant, json!({ "reason": p.detail })))
        }
    }
}

fn failed(name: &str, variant: &'static str, details: Value) -> ApiError {
    let reason = details["reason"].as_str().unwrap_or_default();
    let message = match variant {
        "said" => format!("{name}: {reason}"),
        "timeout" => format!("{name} did not answer in time ({reason}), so it was stopped."),
        "memory" => format!("{name} was stopped because it used more than {reason} of memory."),
        "busy" => format!("{name} is waiting for other extensions. Try again in a moment."),
        "sent_twice" => format!(
            "{name} already got this request, and its answer is not known. Reload to see whether \
             it worked."
        ),
        _ => format!("{name} stopped working on this request. Settings, Extensions says why."),
    };
    // The extension's own refusal is a request it would not take, not an upstream failure.
    let status = if variant == "said" {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::BAD_GATEWAY
    };
    ApiError::new(status, ErrorCode::ExtensionFailed, message)
        .with_details(details)
        .with_details(json!({ "extension": name }))
        .with_variant(variant)
}

#[derive(Debug, Deserialize)]
pub struct RestartBody {
    pub op_id: String,
}

/// `POST /api/extensions/{id}/restart {op_id}`: calls a paused extension
/// again for this user and forgets what went wrong.
pub async fn restart(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<RestartBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.0.0.id;
    let target = format!("extension/{id}/restart");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        Ok((rows::restart(tx, uid, &id)?, None))
    })
    .await
}
