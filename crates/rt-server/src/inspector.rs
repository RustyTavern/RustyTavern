// SPDX-License-Identifier: AGPL-3.0-or-later

//! The request inspector (PRM-15): the request a finished reply actually
//! sent, read from the stored generation, and what changed since the
//! request before it. The preview of the next request is in `generate`;
//! both go through [`Sent`], so both are redacted the same way.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use rt_gen::Kind;
use rt_prompt::{Message, Segment, SegmentDiff};
use rt_store::generations::{self as gens, GenKind, SentRequest, SentSummary};
use rt_store::lore_uses::LoreUse;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/chats/{id}/requests", routing::get(list))
        .route("/api/generations/{id}/request", routing::get(sent))
}

/// Stands in for a secret wherever one would have been shown or stored.
pub const REDACTED: &str = "[redacted]";

/// Shorter keys are left alone in text: replacing every "ab" in a prompt
/// would hide nothing and wreck the view.
const MIN_SECRET_LEN: usize = 4;

/// Field names whose values are credentials whatever they hold. Request
/// bodies are built without them; this is a second guard for samplers and
/// extra fields a user or preset passes through.
const SECRET_FIELDS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "api_key",
    "api-key",
    "apikey",
    "x-api-key",
    "x-goog-api-key",
];

/// One request to a backend: the labeled segments in the order sent and
/// the JSON body. This is what is stored with a generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub connection_id: i64,
    pub backend: Kind,
    pub segments: Vec<Segment>,
    pub tokens: usize,
    pub dropped: usize,
    pub context_length: u32,
    pub max_tokens: u32,
    pub stop: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Message>,
    pub body: Value,
    /// The lore entries in the prompt. Absent in requests stored before
    /// lore was recorded.
    #[serde(default)]
    pub lore: Vec<LoreUse>,
    /// Regex scripts that were stopped by their bound, on the prompt or on
    /// the reply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regex_skipped: Vec<rt_prompt::scripts::Skipped>,
    /// What the speaker's group setting kept out (GRP-07).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<crate::generate::LeftOut>,
}

impl Sent {
    /// The prompt as one text: the segments in order.
    pub fn prompt(&self) -> String {
        self.segments.iter().map(|s| s.text.as_str()).collect()
    }

    /// Removes the connection's key and any credential field, everywhere.
    /// Every `Sent` passes through here before it is stored or returned.
    pub fn redacted(self, key: Option<&str>) -> Sent {
        let Ok(mut v) = serde_json::to_value(&self) else {
            return self;
        };
        redact(&mut v, key);
        // Redaction only rewrites strings, so the shape still fits.
        serde_json::from_value(v).unwrap_or(self)
    }
}

/// Replaces `key` inside every string and blanks credential fields.
pub fn redact(v: &mut Value, key: Option<&str>) {
    let key = key.filter(|k| k.len() >= MIN_SECRET_LEN);
    match v {
        Value::String(s) => {
            if let Some(k) = key
                && s.contains(k)
            {
                *s = s.replace(k, REDACTED);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|i| redact(i, key)),
        Value::Object(map) => {
            for (name, value) in map.iter_mut() {
                if SECRET_FIELDS.contains(&name.to_ascii_lowercase().as_str()) {
                    *value = Value::String(REDACTED.into());
                } else {
                    redact(value, key);
                }
            }
        }
        _ => {}
    }
}

pub fn parse(stored: &SentRequest) -> ApiResult<Sent> {
    serde_json::from_slice(&stored.sent).map_err(ApiError::internal)
}

/// A stored request with the job it belongs to.
#[derive(Debug, Serialize)]
pub struct SentView {
    pub generation_id: i64,
    pub chat_id: i64,
    pub message_id: Option<i64>,
    pub swipe_index: Option<i64>,
    pub kind: GenKind,
    pub status: String,
    pub sent_at: i64,
    pub request: crate::generate::Preview,
}

/// `GET /api/chats/{id}/requests`: the requests kept for a chat, newest
/// first.
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
) -> ApiResult<Json<Vec<SentSummary>>> {
    Ok(Json(
        state
            .store
            .read(move |c| {
                rt_store::conversation::chat(c, user.id, chat_id, 1, None)?;
                gens::requests(c, user.id, chat_id)
            })
            .await?,
    ))
}

/// `GET /api/generations/{id}/request`: the request a reply sent, with
/// each segment marked against the request before it in the same chat.
pub async fn sent(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<SentView>> {
    let (stored, before) = state
        .store
        .read(move |c| {
            let stored = gens::request(c, user.id, id)?;
            let before = match &stored {
                Some(s) => gens::request_before(c, user.id, s.generation.chat_id, Some(id))?,
                None => None,
            };
            Ok((stored, before))
        })
        .await?;
    let Some(stored) = stored else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            format!(
                "The request for this reply is not stored. The newest {} requests of a chat \
                 are kept, and a reply that never started has none. Open the preview to see \
                 what the next request would send.",
                gens::KEPT_REQUESTS
            ),
        )
        .with_variant("request_not_stored")
        .with_details(serde_json::json!({ "kept": gens::KEPT_REQUESTS })));
    };
    let request = crate::generate::Preview::new(parse(&stored)?, None, before.as_ref())?;
    let g = stored.generation;
    Ok(Json(SentView {
        generation_id: g.id,
        chat_id: g.chat_id,
        message_id: g.message_id,
        swipe_index: g.swipe_index,
        kind: g.kind,
        status: g.status,
        sent_at: stored.sent_at,
        request,
    }))
}

/// The comparison against an earlier stored request, and that request's id.
pub fn compare(
    current: &[Segment],
    previous: Option<&SentRequest>,
) -> ApiResult<(Option<Vec<SegmentDiff>>, Option<i64>)> {
    let Some(p) = previous else {
        return Ok((None, None));
    };
    let before = parse(p)?;
    Ok((
        Some(rt_prompt::diff(&before.segments, current)),
        Some(p.generation.id),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_key_is_removed_from_every_string() {
        let mut v = json!({
            "prompt": "my key is sk-secret-1234, twice: sk-secret-1234",
            "nested": [{"text": "sk-secret-1234"}],
            "n": 3,
        });
        redact(&mut v, Some("sk-secret-1234"));
        assert!(!v.to_string().contains("sk-secret-1234"), "{v}");
        assert_eq!(v["nested"][0]["text"], REDACTED);
        assert_eq!(v["n"], 3);
    }

    #[test]
    fn credential_fields_are_blanked_whatever_they_hold() {
        let mut v = json!({
            "headers": {"Authorization": "Bearer other-token", "X-Api-Key": "abc"},
            "api_key": {"value": "zzz"},
            "genkey": "rustytavern-7",
        });
        redact(&mut v, None);
        assert_eq!(v["headers"]["Authorization"], REDACTED);
        assert_eq!(v["headers"]["X-Api-Key"], REDACTED);
        assert_eq!(v["api_key"], REDACTED);
        // KoboldCpp's genkey names the job so it can be stopped; not a secret.
        assert_eq!(v["genkey"], "rustytavern-7");
    }

    #[test]
    fn very_short_keys_do_not_shred_the_text() {
        let mut v = json!("a cat sat");
        redact(&mut v, Some("a"));
        assert_eq!(v, "a cat sat");
    }
}
