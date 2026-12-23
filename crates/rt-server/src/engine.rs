// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connects `rt-engine` to this server: endpoint approval, event streams
//! and API errors.

use std::sync::Arc;

use axum::http::StatusCode;
use futures_util::future::BoxFuture;
use rt_engine::tools::{Asks, Offer, ToolOutcome, ToolUse, Tools};
use rt_engine::{Engine, ExtensionText, Host, JobError, PromptAsk};
use rt_ext::tools::{Caller, Outcome, Permission};
use rt_gen::Target;
use rt_store::connections::ConnectionView;
use rt_store::extensions::ST_PREFIX;
use rt_store::users::User;

use crate::AppState;
use crate::error::{ApiError, ErrorCode};

struct ServerHost(AppState);

impl Host for ServerHost {
    fn target<'a>(
        &'a self,
        user: &'a User,
        c: &'a ConnectionView,
    ) -> BoxFuture<'a, rt_engine::Result<Target>> {
        Box::pin(async move {
            crate::connections::target_for(&self.0, user, c)
                .await
                .map_err(|e| JobError::Refused {
                    code: e.error,
                    message: e.message,
                    details: e.details.map(|d| *d),
                })
        })
    }

    fn extensions_on(&self) -> bool {
        !self.0.safe.active()
    }

    fn notify(&self, user_id: i64) {
        self.0.events.notify(user_id);
    }

    fn before_prompt(&self, ask: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>> {
        Box::pin(crate::ext_server::before_prompt(&self.0, ask))
    }

    fn replied(&self) {
        self.0.wasm_wake.notify_one();
    }
}

struct ServerTools(AppState);

impl Tools for ServerTools {
    fn offered(&self, user_id: i64, _: i64) -> BoxFuture<'_, rt_engine::Result<Vec<Offer>>> {
        Box::pin(async move {
            let mut offered = self.0.tools.offered(&self.0.store, user_id).await?;
            if self.0.safe.active() {
                // Safe mode turns extensions off, so nothing would answer.
                offered.retain(|(t, _)| !t.spec().name.starts_with(ST_PREFIX));
            }
            Ok(offered
                .into_iter()
                .map(|(tool, permission)| Offer {
                    spec: tool.spec(),
                    label: tool.label(),
                    asks: if tool.is_question() {
                        Asks::Question
                    } else if permission == Permission::Always {
                        Asks::Nothing
                    } else {
                        Asks::Permission
                    },
                })
                .collect())
        })
    }

    fn call(&self, call: ToolUse) -> BoxFuture<'_, ToolOutcome> {
        let caller = Caller {
            user_id: call.user_id,
            chat_id: call.chat_id,
        };
        Box::pin(async move {
            let (tools, store) = (&self.0.tools, &self.0.store);
            match tools.call(store, caller, &call.name, call.arguments).await {
                Outcome::Done(t) => ToolOutcome::Done(t),
                Outcome::Failed(t) => ToolOutcome::Failed(t),
                Outcome::Unknown(t) => ToolOutcome::Unknown(t),
            }
        })
    }
}

/// The engine over this server's store and queue.
pub fn of(state: &AppState) -> Engine {
    Engine::new(
        state.store.clone(),
        state.engine.clone(),
        Arc::new(ServerHost(state.clone())),
        Arc::new(ServerTools(state.clone())),
    )
}

/// Recovers from the last run, then runs the queue until the process ends.
pub fn spawn(state: &AppState) -> tokio::task::JoinHandle<()> {
    rt_engine::queue::spawn(of(state))
}

/// Queues due automatic summaries until the process ends.
pub fn spawn_auto_summaries(state: &AppState) -> tokio::task::JoinHandle<()> {
    rt_engine::summary::spawn_auto(of(state))
}

impl From<JobError> for ApiError {
    fn from(e: JobError) -> Self {
        match e {
            JobError::Store(e) => e.into(),
            JobError::Backend(e) => e.into(),
            JobError::Refused {
                code,
                message,
                details,
            } => {
                let status = match code {
                    ErrorCode::EndpointForbidden
                    | ErrorCode::EndpointInternal
                    | ErrorCode::EndpointNotApproved => StatusCode::FORBIDDEN,
                    ErrorCode::EndpointUnresolved => StatusCode::BAD_GATEWAY,
                    ErrorCode::NotFound => StatusCode::NOT_FOUND,
                    ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
                    _ => StatusCode::BAD_REQUEST,
                };
                ApiError {
                    details: details.map(Box::new),
                    ..ApiError::new(status, code, message)
                }
            }
        }
    }
}
