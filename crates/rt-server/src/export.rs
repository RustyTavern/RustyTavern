// SPDX-License-Identifier: AGPL-3.0-or-later

//! `GET /api/chats/{id}/export`: the current branch of a chat as a
//! SillyTavern JSONL file or RustyTavern's own JSON (OPS-03).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use rt_interop::st::export::{self, ExportChat, ExportMessage, ExportPart};
use rt_store::rusqlite::OptionalExtension;
use rt_store::{conversation, personas};
use serde::Deserialize;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult};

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
    let mut messages = Vec::with_capacity(view.messages.len());
    for m in &view.messages {
        let mut swipes = Vec::with_capacity(m.swipe_count.max(1) as usize);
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
        messages.push(ExportMessage {
            author_kind: m.author_kind.clone(),
            name: m.author_name.clone(),
            created_at: m.created_at,
            hidden: m.hidden,
            swipes,
            active_swipe: m.active_swipe.max(0) as usize,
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
        messages,
    })
}

/// `GET /api/chats/{id}/export?format=st-jsonl|json`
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
    let chat = state.store.read(move |c| gather(c, uid, id)).await?;
    let (body, mime, ext) = if format == "json" {
        (
            serde_json::to_string_pretty(&export::to_native(&chat)).map_err(ApiError::internal)?,
            "application/json",
            "json",
        )
    } else {
        (export::to_st_jsonl(&chat), "application/jsonl", "jsonl")
    };
    let mut h = HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(if mime == "application/json" {
            "application/json"
        } else {
            "application/jsonl; charset=utf-8"
        }),
    );
    let clean: String = chat
        .title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = if clean.trim().is_empty() {
        "chat"
    } else {
        clean.trim()
    };
    if let Ok(d) = HeaderValue::from_str(&format!("attachment; filename=\"{name}.{ext}\"")) {
        h.insert(header::CONTENT_DISPOSITION, d);
    }
    Ok((h, body).into_response())
}
