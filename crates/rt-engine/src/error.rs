// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_core::error_code::ErrorCode;
use rt_gen::BackendError;
use rt_store::StoreError;
use serde_json::Value;

/// Why a job could not run. The server turns it into an API error; a job
/// that fails in the queue stores [`JobError::message`].
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Backend(#[from] BackendError),
    /// Refused by the server or by a check here.
    #[error("{message}")]
    Refused {
        code: ErrorCode,
        /// Says what happened and what to do, for the user.
        message: String,
        /// The facts the client's sentence for `code` needs.
        details: Option<Value>,
    },
}

pub type Result<T, E = JobError> = std::result::Result<T, E>;

impl JobError {
    pub fn invalid(message: impl Into<String>) -> JobError {
        JobError::Refused {
            code: ErrorCode::Invalid,
            message: message.into(),
            details: None,
        }
    }

    pub fn internal(e: impl std::fmt::Display) -> JobError {
        tracing::error!(error = %e, "job failed");
        JobError::Refused {
            code: ErrorCode::Internal,
            message: rt_store::INTERNAL_MESSAGE.into(),
            details: None,
        }
    }

    /// The sentence for the user.
    pub fn message(&self) -> String {
        match self {
            JobError::Store(e) => e.user_message(),
            JobError::Backend(e) => e.user_message(),
            JobError::Refused { message, .. } => message.clone(),
        }
    }
}
