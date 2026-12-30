// SPDX-License-Identifier: AGPL-3.0-or-later

//! `GET /api/chats/{id}/export`: the current branch of a chat as a
//! SillyTavern JSONL file or RustyTavern's own JSON (OPS-03).

use axum::extract::{Path, Query, State};
use axum::response::Response;
use rt_interop::st::export::{self, ExportChat, ExportMessage, ExportPart, SwipeStates};
use rt_interop::st::kept;
use rt_store::rusqlite::OptionalExtension;
use rt_store::{conversation, message_versions, personas, trackers};
use serde::Deserialize;

use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};
use crate::{AppState, interop};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new().route("/api/chats/{id}/export", routing::get(chat_export))
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    /// `st-jsonl` (default) or `json`.
    pub format: Option<String>,
}

pub(crate) fn gather(
    c: &rt_store::rusqlite::Connection,
    uid: i64,
    id: i64,
) -> rt_store::Result<ExportChat> {
    // One snapshot, or an edit in between makes the states not fit the texts.
    let c = &*c.unchecked_transaction()?;
    let view = conversation::chat(c, uid, id, usize::MAX, None)?;
    let metadata: Option<String> = c
        .query_row(
            "SELECT metadata FROM chats WHERE id = ?1 AND user_id = ?2",
            rt_store::rusqlite::params![id, uid],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let user_name = personas::for_chat(c, uid, id)?
        .map(|p| p.name)
        .unwrap_or_else(|| "You".into());
    let members: Vec<String> = view.members.iter().map(|m| m.name.clone()).collect();
    let character_name = if view.kind == "group" {
        view.title.clone()
    } else {
        members
            .first()
            .cloned()
            .unwrap_or_else(|| view.title.clone())
    };
    let tracked = trackers::export(c, uid, id)?;
    let mut source = c.prepare("SELECT import_raw FROM messages WHERE id = ?1")?;
    let mut messages = Vec::with_capacity(view.messages.len());
    for m in &view.messages {
        let mut swipes: Vec<Vec<ExportPart>> = Vec::with_capacity(m.swipe_count.max(1) as usize);
        for i in 0..m.swipe_count.max(1) {
            let parts = if i == m.active_swipe {
                m.parts.clone()
            } else {
                conversation::swipe(c, uid, m.id, i)?
            };
            swipes.push(
                parts
                    .into_iter()
                    .map(|p| ExportPart {
                        kind: p.kind.to_string(),
                        content: p.content,
                    })
                    .collect(),
            );
        }
        let raw: Option<String> = source.query_row([m.id], |r| r.get(0))?;
        let mut earlier = Vec::new();
        // Most messages were not imported and have nothing to match.
        if raw.is_some() || m.extra.is_some() {
            for i in 0..swipes.len() as i64 {
                let v = message_versions::for_swipe(c, uid, m.id, Some(i))?.versions;
                let texts = v.into_iter().filter(|v| v.kind == "text");
                earlier.push(texts.map(|v| v.content).collect());
            }
        }
        let active_swipe = m.active_swipe.max(0) as usize;
        let kept = kept::fields(&kept::Stored {
            raw: raw.as_deref(),
            extra: m.extra.as_ref(),
            swipes: &swipes,
            earlier: &earlier,
            active: active_swipe,
        });
        messages.push(ExportMessage {
            author_kind: m.author_kind.clone(),
            name: m.author_name.clone(),
            created_at: m.created_at,
            hidden: m.hidden,
            swipes,
            active_swipe,
            kept,
            trackers: tracked
                .states
                .iter()
                .skip(tracked.states.partition_point(|s| s.message_id < m.id))
                .take_while(|s| s.message_id == m.id)
                .map(|s| SwipeStates {
                    swipe: s.swipe_index.max(0) as usize,
                    values: s.values.clone(),
                    by_hand: s.by_hand.clone(),
                    outdated: s.outdated.clone(),
                    changed: s.changed.clone(),
                })
                .collect(),
        });
    }
    Ok(ExportChat {
        title: view.title,
        kind: view.kind,
        user_name,
        character_name,
        members,
        created_at: view.created_at,
        metadata,
        trackers: tracked.trackers,
        messages,
    })
}

/// `GET /api/chats/{id}/export?format=st-jsonl|json`. RustyTavern's own
/// JSON is core; the SillyTavern file comes from the SillyTavern module.
pub async fn chat_export(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    let format = q.format.unwrap_or_else(|| "st-jsonl".into());
    if format != "st-jsonl" && format != "json" {
        return Err(ApiError::bad_request(
            "Choose format=st-jsonl (SillyTavern) or format=json (RustyTavern).",
        ));
    }
    let uid = user.id;
    let module = if format == "st-jsonl" {
        Some(interop::sillytavern(&state, uid).await?)
    } else {
        None
    };
    let chat = state.store.read(move |c| gather(c, uid, id)).await?;
    let file = match module {
        Some(m) => m.export().chat(&chat),
        None => interop::File {
            name: chat.title.clone(),
            ext: "json",
            mime: "application/json",
            body: serde_json::to_string_pretty(&export::to_native(&chat))
                .map_err(ApiError::internal)?,
        },
    };
    Ok(file.into_response("chat"))
}
