// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tools that SillyTavern extensions offer the model (EXT-07). Their code
//! runs in an island in a browser, so a call goes to whichever window
//! claims it first and waits here for the answer. Waiting calls live in
//! memory: after a restart nobody waits for them any more.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use futures_util::future::BoxFuture;
use rt_ext::manifest::TOOLS;
use rt_ext::st::StTool;
use rt_ext::tools::{Caller, Outcome, Source, Tool};
use rt_gen::tools::ToolSpec;
use rt_store::{Durability, Store, st_data, sync};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::AppState;
use crate::EventHub;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::ext_calls::check;

/// How long a window has to claim a call, and then to answer it.
const CLAIM: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(60);
/// Longest answer the model gets, in bytes.
const MAX_RESULT_BYTES: usize = 64 << 10;

/// Routes for the window that runs a call.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::post;
    axum::Router::new()
        .route("/api/ext/{id}/tool-calls/{call}/claim", post(claim))
        .route("/api/ext/{id}/tool-calls/{call}/result", post(result))
}

struct Waiting {
    user_id: i64,
    extension: String,
    tool: String,
    arguments: Map<String, Value>,
    /// Taken by the window that claims the call.
    claimed: Option<oneshot::Sender<()>>,
    answer: oneshot::Sender<Outcome>,
}

/// The calls that wait for a window.
#[derive(Clone, Default)]
pub struct Calls(Arc<Mutex<HashMap<String, Waiting>>>);

impl Calls {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Waiting>> {
        // The map stays whole when a holder panics: every change is one
        // insert or remove.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Forgets a call when nobody waits for it any more, also when the reply
/// was cancelled.
struct Forget {
    calls: Calls,
    id: String,
}

impl Drop for Forget {
    fn drop(&mut self) {
        self.calls.lock().remove(&self.id);
    }
}

/// The tools of the SillyTavern extensions a user turned on.
pub struct StTools {
    pub store: Store,
    pub events: EventHub,
    pub calls: Calls,
}

impl Source for StTools {
    fn tools<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
    ) -> BoxFuture<'a, rt_store::Result<Vec<Arc<dyn Tool>>>> {
        Box::pin(async move {
            let found = store
                .read(move |c| {
                    let mut out = Vec::new();
                    for e in st_data::allowed(c, user_id, TOOLS)? {
                        let stored = st_data::value(c, user_id, &e.id, st_data::TOOLS)?.value;
                        let tools: Vec<StTool> = serde_json::from_value(stored).unwrap_or_default();
                        out.extend(tools.into_iter().map(|t| (e.id.clone(), e.name.clone(), t)));
                    }
                    Ok(out)
                })
                .await?;
            Ok(found
                .into_iter()
                .map(|(extension, name, tool)| {
                    Arc::new(IslandTool {
                        store: self.store.clone(),
                        events: self.events.clone(),
                        calls: self.calls.clone(),
                        extension,
                        name,
                        tool,
                    }) as Arc<dyn Tool>
                })
                .collect())
        })
    }
}

struct IslandTool {
    store: Store,
    events: EventHub,
    calls: Calls,
    extension: String,
    /// The extension's name.
    name: String,
    tool: StTool,
}

impl Tool for IslandTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.tool.call_name(&self.extension),
            description: self.tool.description.clone(),
            parameters: Value::Object(self.tool.parameters.clone()),
        }
    }

    fn label(&self) -> String {
        match self.tool.label.trim() {
            "" => format!("{}: {}", self.name, self.tool.name),
            l => format!("{}: {l}", self.name),
        }
    }

    fn call(&self, caller: Caller, arguments: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        let id = crate::auth::new_token();
        let (claimed_tx, claimed) = oneshot::channel();
        let (answer_tx, answer) = oneshot::channel();
        self.calls.lock().insert(
            id.clone(),
            Waiting {
                user_id: caller.user_id,
                extension: self.extension.clone(),
                tool: self.tool.name.clone(),
                arguments,
                claimed: Some(claimed_tx),
                answer: answer_tx,
            },
        );
        let forget = Forget {
            calls: self.calls.clone(),
            id: id.clone(),
        };
        let (store, events) = (self.store.clone(), self.events.clone());
        let (extension, name) = (self.extension.clone(), self.name.clone());
        Box::pin(async move {
            let _forget = forget;
            // The arguments stay out of the event: they are handed to the
            // window that claims the call.
            let told = store
                .write(Durability::Normal, move |tx| {
                    let payload = json!({ "extension": extension, "call": id });
                    sync::emit(
                        tx,
                        caller.user_id,
                        "st_tool_call",
                        &extension,
                        None,
                        &payload,
                    )
                })
                .await;
            if let Err(e) = told {
                tracing::error!(error = %e, "could not announce a tool call");
                return Outcome::Failed("The call could not be sent to a window.".into());
            }
            events.notify(caller.user_id);
            if !matches!(tokio::time::timeout(CLAIM, claimed).await, Ok(Ok(()))) {
                return Outcome::Failed(format!(
                    "{name} runs in the app, and RustyTavern is not open in any window."
                ));
            }
            match tokio::time::timeout(ANSWER, answer).await {
                Ok(Ok(outcome)) => outcome,
                _ => Outcome::Unknown(format!("{name} took the call and did not answer.")),
            }
        })
    }
}

type User = axum::Extension<CurrentUser>;

fn gone() -> ApiError {
    ApiError::not_found("This tool call")
}

/// `POST /api/ext/{id}/tool-calls/{call}/claim`: takes a waiting call. The
/// first window gets `{ tool, arguments }`, every other "not found".
pub async fn claim(
    State(state): State<AppState>,
    user: User,
    Path((id, call)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, TOOLS).await?;
    let mut calls = state.st_calls.lock();
    let w = calls
        .get_mut(&call)
        .filter(|w| w.user_id == user.0.0.id && w.extension == id)
        .ok_or_else(gone)?;
    let claimed = w.claimed.take().ok_or_else(gone)?;
    // Fails when the time ran out just now; then the call did not happen.
    claimed.send(()).map_err(|()| gone())?;
    Ok(Json(json!({ "tool": w.tool, "arguments": w.arguments })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultBody {
    pub ok: bool,
    /// What the model is told.
    pub text: String,
}

/// `POST /api/ext/{id}/tool-calls/{call}/result`: the answer to a claimed
/// call.
pub async fn result(
    State(state): State<AppState>,
    user: User,
    Path((id, call)): Path<(String, String)>,
    Json(b): Json<ResultBody>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, TOOLS).await?;
    if b.text.len() > MAX_RESULT_BYTES {
        return Err(ApiError::bad_request(format!(
            "The answer to a tool call can hold at most {} KB.",
            MAX_RESULT_BYTES >> 10
        )));
    }
    let waiting = {
        let mut calls = state.st_calls.lock();
        let mine = calls
            .get(&call)
            .is_some_and(|w| w.user_id == user.0.0.id && w.extension == id && w.claimed.is_none());
        if !mine {
            return Err(gone());
        }
        calls.remove(&call)
    };
    let outcome = if b.ok {
        Outcome::Done(b.text)
    } else {
        Outcome::Failed(b.text)
    };
    // Nobody waits any more: the reply was cancelled.
    if let Some(w) = waiting {
        w.answer.send(outcome).map_err(|_| gone())?;
    }
    Ok(Json(json!({})))
}
