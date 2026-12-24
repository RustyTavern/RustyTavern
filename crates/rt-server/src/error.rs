// SPDX-License-Identifier: AGPL-3.0-or-later

//! API errors (SYS-16). Every error has a stable `error` code the client can
//! switch on and render in the reader's language from the code and `details`
//! (docs/i18n.md), an English `message` a person can act on, and an `outcome` that says
//! whether the request may have changed anything. A client never retries a
//! `may_have_run` error blindly; it resends with the same `op_id`, which the
//! server deduplicates.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
pub use rt_core::error_code::ErrorCode;
use rt_store::{Refusal, StoreError};
use serde::Serialize;
use serde_json::{Value, json};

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
    pub error: ErrorCode,
    pub message: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_rev: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<Box<Value>>,
    /// The facts the client's sentence for `error` needs, such as the origin
    /// to approve. [`ErrorCode`] lists the keys per code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<Value>>,
}

impl ApiError {
    pub fn new(status: StatusCode, error: ErrorCode, message: impl Into<String>) -> Self {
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

    /// Adds facts to `details`, keeping any already there.
    pub fn with_details(mut self, details: Value) -> Self {
        match (self.details.as_deref_mut(), details) {
            (Some(Value::Object(have)), Value::Object(add)) => have.extend(add),
            (_, details) => self.details = Some(Box::new(details)),
        }
        self
    }

    /// Which sentence the client shows for a code that is raised in more
    /// than one situation.
    pub fn with_variant(self, variant: &str) -> Self {
        self.with_details(json!({ "variant": variant }))
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::Invalid, message)
    }

    pub fn not_found(what: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            StoreError::NotFound(what.to_string()).user_message(),
        )
        .with_details(json!({ "what": what }))
    }

    pub fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!(error = %e, "request failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            rt_store::INTERNAL_MESSAGE,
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
        let message = e.user_message();
        match e {
            StoreError::Conflict {
                what,
                current_rev,
                current,
            } => ApiError {
                current_rev: Some(current_rev),
                current: current.map(Box::new),
                ..ApiError::new(StatusCode::CONFLICT, ErrorCode::Conflict, message)
                    .with_details(json!({ "what": what }))
            },
            StoreError::NotFound(what) => ApiError::not_found(&what),
            StoreError::Invalid(_) => ApiError::bad_request(message),
            StoreError::OpReused(op) => {
                ApiError::new(StatusCode::CONFLICT, ErrorCode::OpReused, message)
                    .with_details(json!({ "op": op }))
            }
            StoreError::StorageFull { extension, limit } => ApiError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                ErrorCode::StorageFull,
                message,
            )
            .with_details(json!({ "extension": extension, "max_mb": limit / (1 << 20) })),
            StoreError::ExtensionRefused { extension, why } => {
                let e = ApiError::new(StatusCode::FORBIDDEN, ErrorCode::ExtensionRefused, message)
                    .with_details(json!({ "extension": extension }));
                match why {
                    Refusal::Off => e,
                    Refusal::NotGranted(p) => e
                        .with_variant("not_granted")
                        .with_details(json!({ "permission": p })),
                    Refusal::Paused => e.with_variant("paused"),
                    Refusal::TooManyJobs(max) => ApiError {
                        status: StatusCode::TOO_MANY_REQUESTS,
                        ..e.with_variant("too_many_jobs")
                            .with_details(json!({ "max": max }))
                    },
                }
            }
            StoreError::WriterGone => ApiError {
                outcome: Outcome::MayHaveRun,
                ..ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    ErrorCode::Unavailable,
                    message,
                )
            },
            other => ApiError::internal(other),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_has_code_details_and_message() {
        let e = ApiError::not_found("Chat 5").with_variant("thumbnail_size");
        let body = serde_json::to_value(&e).unwrap();
        assert_eq!(body["error"], "not_found");
        assert_eq!(
            body["details"],
            json!({ "what": "Chat 5", "variant": "thumbnail_size" })
        );
        assert!(
            body["message"]
                .as_str()
                .unwrap()
                .starts_with("Chat 5 was not found")
        );
        assert_eq!(e.error, "not_found");
    }

    #[test]
    fn store_errors_carry_what_the_client_sentence_needs() {
        let e = ApiError::from(StoreError::Conflict {
            what: "Chat 5".into(),
            current_rev: 3,
            current: None,
        });
        assert_eq!(e.error, ErrorCode::Conflict);
        assert_eq!(e.details.as_deref(), Some(&json!({ "what": "Chat 5" })));
        let e = ApiError::from(StoreError::OpReused("op-1".into()));
        assert_eq!(e.details.as_deref(), Some(&json!({ "op": "op-1" })));
    }

    /// Every variant the server sends through `with_variant` has its own sentence in the
    /// web catalog; without one the client shows the code's default.
    #[test]
    fn every_variant_has_a_web_message() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let catalog =
            std::fs::read_to_string(root.join("../../web/src/lib/i18n/en/errors.ts")).unwrap();
        let mut files = vec![root.join("src")];
        let mut found = 0;
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for part in src.split("with_variant(\"").skip(1) {
                let variant = part.split('"').next().unwrap();
                let mut key = String::new();
                let mut upper = false;
                for c in variant.chars() {
                    if c == '_' {
                        upper = true;
                    } else if upper {
                        key.extend(c.to_uppercase());
                        upper = false;
                    } else {
                        key.push(c);
                    }
                }
                assert!(
                    catalog.contains(&format!("    {key}:")),
                    "{}: variant {variant:?} has no message `{key}` in web/src/lib/i18n/en/errors.ts",
                    path.display()
                );
                found += 1;
            }
        }
        assert!(
            found >= 8,
            "found only {found} variants; did the helper get renamed?"
        );
    }
}
