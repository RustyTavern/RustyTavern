// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stable error codes of the HTTP API (SYS-16, docs/i18n.md). The client
//! turns a code plus its `details` into a sentence in the reader's language;
//! the server's English `message` is only a fallback for a client that does
//! not know the code yet. Renaming a code is a breaking API change.

use serde::{Deserialize, Serialize};

/// Every code an error response can carry, as `snake_case` on the wire.
///
/// `details` keys each code sends are listed on the variant. A code whose
/// sentence depends on where it was raised also sends `details.variant`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Only an admin may do this. `variant`: `admin_page`, `archive`,
    /// `jsonl_folder`, `mcp_program`, `safe_mode`.
    AdminOnly,
    /// Only an admin may change this for every account.
    AdminRequired,
    AuthRequired,
    /// The model backend answered with an error. `status`, `body`.
    BackendError,
    /// The model backend sent something unexpected. `reason`.
    BackendBadResponse,
    /// No supported backend answered. `url`.
    BackendUnknown,
    /// The model backend could not be reached. `url`, `reason`.
    BackendUnreachable,
    /// A stored image could not be decoded. `reason`.
    BadImage,
    BadLogin,
    CardTooLarge,
    /// Someone else changed the record first. `what`.
    Conflict,
    /// No copy is offered under this code: mistyped, stopped or too old.
    CopyCodeInvalid,
    /// The other RustyTavern server did not answer as one. `origin`,
    /// `reason`.
    CopyUnreachable,
    Csrf,
    /// The built-in embedding model could not be loaded. `reason`;
    /// `variant` `find_by_example` when finding tags by example.
    EmbedderUnavailable,
    /// The address is link-local, multicast or reserved. `origin`, `ip`.
    EndpointForbidden,
    /// The address is on this computer or the local network. `origin`;
    /// `variant` `download` when a card download was refused.
    EndpointInternal,
    /// The address has not been approved yet. `origin`.
    EndpointNotApproved,
    /// The address did not resolve. `name`, `reason`; `variant`
    /// `no_address` when it resolved to nothing.
    EndpointUnresolved,
    /// An extension could not be downloaded. `site`, `reason`; `variant`
    /// `hash` with `name` when the file is not the reviewed one, `catalog`
    /// when it was the catalog itself.
    ExtensionDownload,
    /// An extension may not do this for this user. `extension`; `variant`
    /// `not_granted` with `permission`, `too_many_jobs` with `max`, or
    /// `safe_mode`.
    ExtensionRefused,
    /// The server part of an extension did not answer a call. `extension`,
    /// `reason`; `variant` `said` (`reason` is its own message), `timeout`,
    /// `memory`, `busy`, `sent_twice` or `crashed`.
    ExtensionFailed,
    /// The inbox is full. `max`.
    InboxFull,
    InboxTokenInvalid,
    InboxTokenRequired,
    Internal,
    /// A validation error. Its English message is specific to the check that
    /// failed, so the client shows the server's message for it.
    Invalid,
    /// The request named a host this server does not answer to (DNS
    /// rebinding guard in local mode).
    HostNotAllowed,
    /// An MCP server could not be used. `reason`; `variant` `key` when it
    /// wants an API key, `timeout` (`seconds`) when it did not answer.
    McpFailed,
    /// An interop module (such as SillyTavern support) is switched off for
    /// this account. `module`, `name`.
    ModuleOff,
    /// `what`; `variant` `thumbnail_size` for an unknown thumbnail size.
    NotFound,
    /// The `op_id` was already used for a different change. `op`.
    OpReused,
    PairCodeExpired,
    PairCodeInvalid,
    PairCodeUsed,
    ProxyUntrusted,
    /// A card download failed. `site`, `reason`; `variant` `media` when it
    /// was an image or video in a message.
    SourceFailed,
    /// The source sends something that is not a card. `reason`.
    SourceNotACard,
    /// The site has no such card. `site`, `reason`.
    SourceNotFound,
    /// The site asked us to slow down. `site`.
    SourceRateLimited,
    /// The card file is too large. `site`, `reason`.
    SourceTooLarge,
    /// An extension reached its storage limit. `extension`, `max_mb`.
    StorageFull,
    /// The server is shutting down.
    Unavailable,
}

impl ErrorCode {
    /// Every code, for tests that check a catalog covers them all.
    pub const ALL: &[ErrorCode] = &[
        ErrorCode::AdminOnly,
        ErrorCode::AdminRequired,
        ErrorCode::AuthRequired,
        ErrorCode::BackendError,
        ErrorCode::BackendBadResponse,
        ErrorCode::BackendUnknown,
        ErrorCode::BackendUnreachable,
        ErrorCode::BadImage,
        ErrorCode::BadLogin,
        ErrorCode::CardTooLarge,
        ErrorCode::Conflict,
        ErrorCode::CopyCodeInvalid,
        ErrorCode::CopyUnreachable,
        ErrorCode::Csrf,
        ErrorCode::EmbedderUnavailable,
        ErrorCode::EndpointForbidden,
        ErrorCode::EndpointInternal,
        ErrorCode::EndpointNotApproved,
        ErrorCode::EndpointUnresolved,
        ErrorCode::ExtensionDownload,
        ErrorCode::ExtensionRefused,
        ErrorCode::ExtensionFailed,
        ErrorCode::HostNotAllowed,
        ErrorCode::InboxFull,
        ErrorCode::InboxTokenInvalid,
        ErrorCode::InboxTokenRequired,
        ErrorCode::Internal,
        ErrorCode::Invalid,
        ErrorCode::McpFailed,
        ErrorCode::ModuleOff,
        ErrorCode::NotFound,
        ErrorCode::OpReused,
        ErrorCode::PairCodeExpired,
        ErrorCode::PairCodeInvalid,
        ErrorCode::PairCodeUsed,
        ErrorCode::ProxyUntrusted,
        ErrorCode::SourceFailed,
        ErrorCode::SourceNotACard,
        ErrorCode::SourceNotFound,
        ErrorCode::SourceRateLimited,
        ErrorCode::SourceTooLarge,
        ErrorCode::StorageFull,
        ErrorCode::Unavailable,
    ];

    /// The code as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::AdminOnly => "admin_only",
            ErrorCode::AdminRequired => "admin_required",
            ErrorCode::AuthRequired => "auth_required",
            ErrorCode::BackendError => "backend_error",
            ErrorCode::BackendBadResponse => "backend_bad_response",
            ErrorCode::BackendUnknown => "backend_unknown",
            ErrorCode::BackendUnreachable => "backend_unreachable",
            ErrorCode::BadImage => "bad_image",
            ErrorCode::BadLogin => "bad_login",
            ErrorCode::CardTooLarge => "card_too_large",
            ErrorCode::Conflict => "conflict",
            ErrorCode::CopyCodeInvalid => "copy_code_invalid",
            ErrorCode::CopyUnreachable => "copy_unreachable",
            ErrorCode::Csrf => "csrf",
            ErrorCode::EmbedderUnavailable => "embedder_unavailable",
            ErrorCode::EndpointForbidden => "endpoint_forbidden",
            ErrorCode::EndpointInternal => "endpoint_internal",
            ErrorCode::EndpointNotApproved => "endpoint_not_approved",
            ErrorCode::EndpointUnresolved => "endpoint_unresolved",
            ErrorCode::ExtensionDownload => "extension_download",
            ErrorCode::ExtensionRefused => "extension_refused",
            ErrorCode::ExtensionFailed => "extension_failed",
            ErrorCode::HostNotAllowed => "host_not_allowed",
            ErrorCode::InboxFull => "inbox_full",
            ErrorCode::InboxTokenInvalid => "inbox_token_invalid",
            ErrorCode::InboxTokenRequired => "inbox_token_required",
            ErrorCode::Internal => "internal",
            ErrorCode::Invalid => "invalid",
            ErrorCode::McpFailed => "mcp_failed",
            ErrorCode::ModuleOff => "module_off",
            ErrorCode::NotFound => "not_found",
            ErrorCode::OpReused => "op_reused",
            ErrorCode::PairCodeExpired => "pair_code_expired",
            ErrorCode::PairCodeInvalid => "pair_code_invalid",
            ErrorCode::PairCodeUsed => "pair_code_used",
            ErrorCode::ProxyUntrusted => "proxy_untrusted",
            ErrorCode::SourceFailed => "source_failed",
            ErrorCode::SourceNotACard => "source_not_a_card",
            ErrorCode::SourceNotFound => "source_not_found",
            ErrorCode::SourceRateLimited => "source_rate_limited",
            ErrorCode::SourceTooLarge => "source_too_large",
            ErrorCode::StorageFull => "storage_full",
            ErrorCode::Unavailable => "unavailable",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq<&str> for ErrorCode {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_match_serde_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for &code in ErrorCode::ALL {
            let json = serde_json::to_value(code).unwrap();
            assert_eq!(json, code.as_str(), "{code:?}");
            assert_eq!(serde_json::from_value::<ErrorCode>(json).unwrap(), code);
            assert!(seen.insert(code.as_str()), "{code} listed twice");
        }
    }
}
