// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connects `rt-engine` to this server: endpoint approval, event streams
//! and API errors.

use std::sync::Arc;

use axum::http::StatusCode;
use rt_engine::{Engine, Host, JobError};
use rt_gen::Target;
use rt_store::connections::ConnectionView;
use rt_store::users::User;

use crate::AppState;
use crate::error::{ApiError, ErrorCode};

struct ServerHost(AppState);

impl Host for ServerHost {
    fn target<'a>(
        &'a self,
        user: &'a User,
        c: &'a ConnectionView,
    ) -> futures_util::future::BoxFuture<'a, rt_engine::Result<Target>> {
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

    fn notify(&self, user_id: i64) {
        self.0.events.notify(user_id);
    }
}

/// The engine over this server's store and queue.
pub fn of(state: &AppState) -> Engine {
    Engine::new(
        state.store.clone(),
        state.engine.clone(),
        Arc::new(ServerHost(state.clone())),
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
