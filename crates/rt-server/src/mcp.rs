// SPDX-License-Identifier: AGPL-3.0-or-later

//! MCP server endpoints (EXT-04). A server is contacted before it is saved,
//! so the list only holds ones that answered. Addresses go through the
//! checks in [`crate::net`], as for a connection. A server that is a program
//! runs with this server's own rights, so only an admin may add, change or
//! check one. Deleting goes through the trash.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use futures_util::future::BoxFuture;
use rt_ext::mcp::{Endpoint, Hub, Problem, Reach};
use rt_store::Store;
use rt_store::mcp_servers::{self as store, Draft, McpTool, Secrets, ServerView, Target};
use rt_store::users::{Role, User};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::connections::check_key_is_safe;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net::{guard_for, origin_of};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/mcp/servers", get(list).post(create))
        .route("/api/mcp/servers/{id}/update", post(update))
        .route("/api/mcp/servers/{id}/check", post(check_again))
}

type UserExt = axum::Extension<CurrentUser>;

/// The address checks for calls that a reply makes.
struct Checked(Store);

async fn endpoint(store: &Store, user_id: i64, url: &str, with_key: bool) -> ApiResult<Endpoint> {
    let g = guard_for(store, user_id, url).await?;
    if with_key {
        check_key_is_safe(&g.url)?;
    }
    Ok(Endpoint {
        client: g.client,
        url: g.url,
    })
}

impl Reach for Checked {
    fn http(
        &self,
        user_id: i64,
        url: String,
        with_key: bool,
    ) -> BoxFuture<'_, Result<Endpoint, String>> {
        Box::pin(async move {
            endpoint(&self.0, user_id, &url, with_key)
                .await
                // It becomes part of a sentence.
                .map_err(|e| e.message.trim_end_matches('.').to_string())
        })
    }
}

pub fn hub(store: &Store) -> Arc<Hub> {
    Hub::new(store.clone(), Arc::new(Checked(store.clone())))
}

impl From<Problem> for ApiError {
    fn from(p: Problem) -> ApiError {
        let e = ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::McpFailed,
            format!("This MCP server could not be used: {p}."),
        );
        match p {
            Problem::Key => e.with_details(json!({})).with_variant("key"),
            Problem::Timeout(d) => e
                .with_details(json!({ "seconds": d.as_secs() }))
                .with_variant("timeout"),
            Problem::Other(reason) => e.with_details(json!({ "reason": reason })),
        }
    }
}

/// Refuses a program to anyone but an admin.
fn may_use(user: &User, target: &Target) -> ApiResult<()> {
    if matches!(target, Target::Program { .. }) && user.role != Role::Admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Only an admin can use an MCP server that runs a program on this computer.",
        )
        .with_variant("mcp_program"));
    }
    Ok(())
}

/// Contacts the server and returns its tools.
async fn check(state: &AppState, user: &User, d: &Draft) -> ApiResult<Vec<McpTool>> {
    may_use(user, &d.target)?;
    d.check()?;
    if let Target::Http { url } = &d.target {
        // The same check as in the hub, for its answer: the client offers to
        // approve an address that is not approved yet.
        endpoint(&state.store, user.id, url, d.secrets.key.is_some()).await?;
    }
    Ok(state.mcp.check(user.id, &d.target, &d.secrets).await?)
}

/// `GET /api/mcp/servers`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
) -> ApiResult<Json<Vec<ServerView>>> {
    let all = state.store.read(move |c| store::list(c, user.id)).await?;
    Ok(Json(all.iter().map(ServerView::from).collect()))
}

/// The address or the program in a request.
fn target(url: Option<String>, command: Option<String>, args: Vec<String>) -> ApiResult<Target> {
    match (url, command) {
        (Some(url), None) => {
            let (url, _) = origin_of(&url)?;
            Ok(Target::Http { url: url.into() })
        }
        (None, Some(command)) => Ok(Target::Program {
            command: command.trim().into(),
            args,
        }),
        _ => Err(ApiError::bad_request(
            "Enter the address of an MCP server or the program to run, one of the two.",
        )),
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub name: String,
    pub url: Option<String>,
    pub api_key: Option<String>,
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables for the program.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// `POST /api/mcp/servers {op_id, name, url, api_key?}` or `{op_id, name,
/// command, args?, env?}`. The key and the variables are never sent back.
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let draft = Draft {
        name: b.name,
        target: target(b.url, b.command, b.args)?,
        secrets: Secrets {
            key: b.api_key.and_then(trimmed),
            env: b.env,
        },
    };
    let draft = fitting(draft);
    let tools = check(&state, &user, &draft).await?;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "mcp-servers/new".into(),
        move |tx| {
            let s = store::create(tx, uid, &draft, &tools)?;
            Ok((ServerView::from(&s), Some(s.rev)))
        },
    )
    .await
}

fn trimmed(v: String) -> Option<String> {
    Some(v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Keeps only the secrets this kind of server uses.
fn fitting(mut d: Draft) -> Draft {
    match d.target {
        Target::Http { .. } => d.secrets.env.clear(),
        Target::Program { .. } => d.secrets.key = None,
    }
    d
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub url: Option<String>,
    /// A new key; an empty string removes it.
    pub api_key: Option<String>,
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    /// Variables to set, or with `null` to remove. The others stay.
    #[serde(default)]
    pub env: BTreeMap<String, Option<String>>,
}

/// `POST /api/mcp/servers/{id}/update`: changes what is given. The server is
/// contacted first unless only its name or whether it is on changes.
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let current = state.store.read(move |c| store::get(c, uid, id)).await?;
    let mut secrets = current.secrets.clone();
    let mut moved = false;
    let new_target = match (b.url, b.command, b.args, &current.target) {
        (None, None, None, t) => t.clone(),
        (None, None, Some(args), Target::Program { command, .. }) => Target::Program {
            command: command.clone(),
            args,
        },
        (url, command, args, _) => target(url, command, args.unwrap_or_default())?,
    };
    if let (Target::Http { url: old }, Target::Http { url: new }) = (&current.target, &new_target) {
        moved = origin_of(old)?.1 != origin_of(new)?.1;
    }
    match b.api_key {
        Some(k) => secrets.key = trimmed(k),
        // A key goes to the server it was entered for and to no other.
        None if moved => secrets.key = None,
        None => {}
    }
    for (name, value) in b.env {
        match value {
            Some(v) => secrets.env.insert(name, v),
            None => secrets.env.remove(&name),
        };
    }
    let draft = fitting(Draft {
        name: b.name.unwrap_or_else(|| current.name.clone()),
        target: new_target,
        secrets,
    });
    let enabled = b.enabled.unwrap_or(current.enabled);
    let changed = draft.target != current.target || draft.secrets != current.secrets;
    let tools = if changed {
        Some(check(&state, &user, &draft).await?)
    } else {
        if enabled && !current.enabled {
            may_use(&user, &draft.target)?;
        }
        None
    };
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("mcp-server/{id}"),
        move |tx| {
            let s = store::update(tx, uid, id, b.base_rev, &draft, enabled, tools.as_deref())?;
            Ok((ServerView::from(&s), Some(s.rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct CheckBody {
    pub op_id: String,
}

/// `POST /api/mcp/servers/{id}/check {op_id}`: contacts the server and
/// reads its tools again.
pub async fn check_again(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<CheckBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let s = state.store.read(move |c| store::get(c, uid, id)).await?;
    let draft = Draft {
        name: s.name.clone(),
        target: s.target.clone(),
        secrets: s.secrets.clone(),
    };
    let tools = check(&state, &user, &draft).await?;
    let result = op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("mcp-server/{id}/check"),
        move |tx| {
            // From the revision that was checked: if the server was changed
            // meanwhile, this list is not the one of the new address.
            let s = store::update(tx, uid, id, s.rev, &draft, s.enabled, Some(&tools))?;
            Ok((ServerView::from(&s), Some(s.rev)))
        },
    )
    .await?;
    state.mcp.is_up(id).await;
    Ok(result)
}
