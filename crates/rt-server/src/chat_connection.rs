// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which connection and preset a chat uses (GEN-07), for the chat bar. The
//! rules are in `rt_engine::connection`.

use axum::Json;
use axum::extract::{Path, Query, State};
use rt_core::settings::Scope;
use rt_engine::connection::{Choice, Source, chat_scopes, choose, preset};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new().route("/api/chats/{id}/connection", routing::get(get))
}

#[derive(Debug, Deserialize)]
pub struct ChatConnectionQuery {
    /// The character about to speak in a group chat; the first member by
    /// default.
    pub speaker: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct PresetChoice {
    pub id: i64,
    pub name: String,
    pub from: Source,
}

/// What the chat bar shows.
#[derive(Debug, Serialize)]
pub struct ChatConnection {
    /// `None` when there is no connection at all.
    pub connection: Option<Choice>,
    pub preset: Option<PresetChoice>,
    /// The scopes a lock can be set in for this chat, widest first:
    /// `user`, then `character:<id>` and/or `group:<id>`, then `chat:<id>`.
    pub scopes: Vec<Scope>,
}

/// `GET /api/chats/{id}/connection?speaker=`: the connection and preset a
/// reply here would use, and where each comes from.
pub async fn get(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(chat_id): Path<i64>,
    Query(q): Query<ChatConnectionQuery>,
) -> ApiResult<Json<ChatConnection>> {
    let uid = user.id;
    Ok(Json(
        state
            .store
            .read(move |c| {
                rt_store::conversation::chat_rev(c, uid, chat_id)?;
                let scopes = chat_scopes(c, uid, chat_id, q.speaker)?;
                let connection = choose(c, uid, &scopes, None)?;
                let mut with_conn = scopes.clone();
                if let Some(ch) = &connection {
                    with_conn.insert(1, Scope::Connection(ch.id));
                }
                let preset = preset(c, uid, &with_conn)?.map(|(p, from)| PresetChoice {
                    id: p.id,
                    name: p.name,
                    from,
                });
                Ok(ChatConnection {
                    connection,
                    preset,
                    scopes,
                })
            })
            .await?,
    ))
}
