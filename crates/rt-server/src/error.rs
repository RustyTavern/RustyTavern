// SPDX-License-Identifier: AGPL-3.0-or-later

//! API errors (SYS-16). Every error has a stable `error` code the client can
//! switch on, a `message` a person can act on, and an `outcome` that says
//! whether the request may have changed anything. A client never retries a
//! `may_have_run` error blindly; it resends with the same `op_id`, which the
//! server deduplicates.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use rt_store::StoreError;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Nothing changed; the request can be fixed and sent again.
    NotApplied,
    /// The change may or may not have been saved. Resend with the same
    /// `op_id` to find out, never with a new one.
    MayHaveRun,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiError {
    #[serde(skip)]
    pub status: StatusCode,
    pub error: &'static str,
    pub message: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_rev: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<Box<Value>>,
    /// Extra facts the client needs to act, such as the origin to approve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<Value>>,
}

impl ApiError {
    pub fn new(status: StatusCode, error: &'static str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            error,
            message: message.into(),
            outcome: Outcome::NotApplied,
            current_rev: None,
            current: None,
            details: None,
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(Box::new(details));
        self
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid", message)
    }

    pub fn not_found(what: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "not_found",
            format!("{what} was not found. It may have been deleted; reload to see the latest."),
        )
    }

    pub fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!(error = %e, "request failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Something went wrong on the server. Check the server log for details.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self)).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Conflict {
                what,
                current_rev,
                current,
            } => ApiError {
                current_rev: Some(current_rev),
                current: current.map(Box::new),
                ..ApiError::new(
                    StatusCode::CONFLICT,
                    "conflict",
                    format!(
                        "{what} was changed on another device or tab. Compare with the current \
                         version, then keep one or merge by hand."
                    ),
                )
            },
            StoreError::NotFound(what) => ApiError::not_found(&what),
            StoreError::Invalid(message) => ApiError::bad_request(message),
            StoreError::OpReused(op) => ApiError::new(
                StatusCode::CONFLICT,
                "op_reused",
                format!(
                    "The operation id {op} was already used for a different change. Send a new id."
                ),
            ),
            StoreError::WriterGone => ApiError {
                outcome: Outcome::MayHaveRun,
                ..ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "The server is shutting down. Try again once it is back; your change may \
                     already be saved.",
                )
            },
            other => ApiError::internal(other),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
