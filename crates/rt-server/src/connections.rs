// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connections endpoints (GEN-03). Adding a connection probes it first, so
//! the list only holds backends that answered; every probe goes through the
//! endpoint checks in [`crate::net`].

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use rt_gen::{BackendError, Caps, Kind, Service, Target};
use rt_store::connections::{self as store, Change, ConnectionView, NewConnection, Probe};
use rt_store::users::User;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net::guard;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/connections", routing::get(list).post(create))
        .route("/api/connections/probe", routing::post(probe))
        .route("/api/connections/{id}/update", routing::post(update))
        .route("/api/connections/{id}/refresh", routing::post(refresh))
        .route("/api/connections/{id}/tokens", routing::post(count_tokens))
}

type UserExt = axum::Extension<CurrentUser>;

impl From<BackendError> for ApiError {
    fn from(e: BackendError) -> Self {
        let (code, details) = match &e {
            BackendError::Unreachable { url, reason } => (
                ErrorCode::BackendUnreachable,
                json!({ "url": url, "reason": reason }),
            ),
            BackendError::Http { status, body } => (
                ErrorCode::BackendError,
                json!({ "status": status, "body": body }),
            ),
            BackendError::BadResponse(reason) => {
                (ErrorCode::BackendBadResponse, json!({ "reason": reason }))
            }
            BackendError::Stale => (ErrorCode::BackendBadResponse, json!({})),
            BackendError::Unknown(url) => (ErrorCode::BackendUnknown, json!({ "url": url })),
        };
        ApiError::new(StatusCode::BAD_GATEWAY, code, e.user_message()).with_details(details)
    }
}

/// A checked target for a user-entered address, with the connection's API
/// key when it has one.
pub async fn target(
    state: &AppState,
    user: &User,
    raw: &str,
    key: Option<String>,
) -> ApiResult<Target> {
    let g = guard(state, user, raw).await?;
    if key.is_some() {
        check_key_is_safe(&g.url)?;
    }
    Ok(Target::new(g.client, &g.url, key))
}

/// Refuses to send a key where others on the way could read it.
pub(crate) fn check_key_is_safe(url: &url::Url) -> ApiResult<()> {
    if url.scheme() == "http" && !is_local(url) {
        return Err(ApiError::bad_request(
            "An API key would be sent unencrypted over http to another machine. Use an https address.",
        ));
    }
    Ok(())
}

fn is_local(u: &url::Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// A saved connection's target, key included.
pub async fn target_for(state: &AppState, user: &User, c: &ConnectionView) -> ApiResult<Target> {
    let (uid, id) = (user.id, c.id);
    let key = if c.has_key {
        state
            .store
            .read(move |conn| store::key(conn, uid, id))
            .await?
    } else {
        None
    };
    Ok(target(state, user, &c.base_url, key)
        .await?
        .with_service(service_of(c)))
}

/// The service an earlier probe found, for one whose address does not say.
fn service_of(c: &ConnectionView) -> Option<Service> {
    serde_json::from_value(c.caps.get("service")?.clone()).ok()
}

fn kind_str(k: Kind) -> String {
    serde_json::to_value(k)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// `GET /api/connections`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
) -> ApiResult<Json<Vec<ConnectionView>>> {
    Ok(Json(
        state.store.read(move |c| store::list(c, user.id)).await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct ProbeBody {
    pub url: String,
    /// For backends with several models (Ollama, OpenAI-compatible).
    pub model: Option<String>,
    /// For services that need one (OpenRouter, hosted APIs).
    pub api_key: Option<String>,
    /// Probe as this backend only, e.g. `openai_chat` for an
    /// OpenAI-compatible service used through chat completions.
    pub kind: Option<Kind>,
    /// The OpenAI-compatible service it is, when the user picked it.
    pub service: Option<Service>,
}

#[derive(Debug, Serialize)]
pub struct Probed {
    pub base_url: String,
    pub caps: Caps,
}

async fn probe_url(
    state: &AppState,
    user: &User,
    url: &str,
    model: Option<&str>,
    key: Option<String>,
    kind: Option<Kind>,
    service: Option<Service>,
) -> ApiResult<Probed> {
    let t = target(state, user, url, key).await?.with_service(service);
    let caps = match kind {
        Some(k) => rt_gen::detect_as(&t, k, model).await?,
        None => rt_gen::detect(&t, model).await?,
    };
    // API services keep their own path; local servers are stored by
    // server root.
    let base_url = match caps.kind {
        Kind::Openai | Kind::OpenaiChat | Kind::Anthropic => {
            rt_gen::openai::api_root(&t).to_string()
        }
        Kind::Gemini => rt_gen::gemini::api_root(&t).to_string(),
        _ => t.base.to_string(),
    };
    Ok(Probed { base_url, caps })
}

/// `POST /api/connections/probe {url}`: what runs there, without saving.
pub async fn probe(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Json(b): Json<ProbeBody>,
) -> ApiResult<Json<Probed>> {
    Ok(Json(
        probe_url(
            &state,
            &user,
            &b.url,
            b.model.as_deref(),
            b.api_key,
            b.kind,
            b.service,
        )
        .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub url: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub kind: Option<Kind>,
    pub service: Option<Service>,
}

/// `POST /api/connections {op_id, url, name?, model?, api_key?, kind?, service?}`. The key
/// is stored apart and never sent back; views say `has_key`.
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let key = b.api_key.filter(|k| !k.trim().is_empty());
    let p = probe_url(
        &state,
        &user,
        &b.url,
        b.model.as_deref(),
        key.clone(),
        b.kind,
        b.service,
    )
    .await?;
    let caps = serde_json::to_value(&p.caps).map_err(ApiError::internal)?;
    let name = b
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| p.caps.model.clone())
        .unwrap_or_else(|| p.base_url.clone());
    let kind = kind_str(p.caps.kind);
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "connections/new".into(),
        move |tx| {
            let view = store::create_with_key(
                tx,
                uid,
                &NewConnection {
                    name: &name,
                    kind: &kind,
                    base_url: &p.base_url,
                    caps: &caps,
                },
                key.as_deref(),
            )?;
            let rev = view.rev;
            Ok((view, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    /// A new address; it is probed before saving.
    pub url: Option<String>,
    /// Switch to another of the backend's models (Ollama).
    pub model: Option<String>,
    /// A new API key; an empty string removes it. Probed before saving.
    pub api_key: Option<String>,
    /// Switch how the backend is used (`openai` text or `openai_chat`).
    pub kind: Option<Kind>,
}

/// What the other connections to a server find at its new address or kind,
/// each with its own model. One whose model is not there is left out.
async fn probe_others(
    state: &AppState,
    user: &User,
    current: &ConnectionView,
    new: &Probed,
    key: Option<String>,
) -> ApiResult<Vec<(ConnectionView, Value)>> {
    let uid = user.id;
    let all = state.store.read(move |c| store::list(c, uid)).await?;
    let probes = all
        .into_iter()
        .filter(|c| c.server_id == current.server_id && c.id != current.id)
        .map(|c| {
            let key = key.clone();
            async move {
                let model = c.caps.get("model").and_then(Value::as_str);
                let (kind, service) = (Some(new.caps.kind), new.caps.service);
                let p = probe_url(state, user, &new.base_url, model, key, kind, service).await;
                let caps = serde_json::to_value(p.ok()?.caps).ok()?;
                Some((c, caps))
            }
        });
    let found = futures_util::future::join_all(probes).await;
    Ok(found.into_iter().flatten().collect())
}

/// `POST /api/connections/{id}/update`
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let mut others = Vec::new();
    let probed = if b.url.is_some() || b.model.is_some() || b.api_key.is_some() || b.kind.is_some()
    {
        let uid = user.id;
        let current = state.store.read(move |c| store::get(c, uid, id)).await?;
        let key = match &b.api_key {
            Some(k) => Some(k.clone()).filter(|k| !k.trim().is_empty()),
            None => state.store.read(move |c| store::key(c, uid, id)).await?,
        };
        let url = b.url.clone().unwrap_or_else(|| current.base_url.clone());
        let model = b.model.clone().or_else(|| {
            current
                .caps
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        // Keep the kind unless the address changes: OpenAI-compatible
        // services answer as text and chat alike.
        let kind = b.kind.or_else(|| match &b.url {
            Some(_) => None,
            None => rt_engine::connection::kind_of(&current).ok(),
        });
        let service = match &b.url {
            Some(_) => None,
            None => service_of(&current),
        };
        let p = probe_url(
            &state,
            &user,
            &url,
            model.as_deref(),
            key.clone(),
            kind,
            service,
        )
        .await?;
        if p.base_url != current.base_url || kind_str(p.caps.kind) != current.kind {
            others = probe_others(&state, &user, &current, &p, key).await?;
        }
        Some(p)
    } else {
        None
    };
    save(
        &state,
        &user,
        id,
        &headers,
        b.op_id,
        Some(b.base_rev),
        b.name,
        probed,
        None,
        others,
        b.api_key,
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RefreshBody {
    pub op_id: String,
}

/// `POST /api/connections/{id}/refresh`: probe again, e.g. after loading
/// another model.
pub async fn refresh(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RefreshBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let current = state.store.read(move |c| store::get(c, uid, id)).await?;
    let model = current
        .caps
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string);
    let t = target_for(&state, &user, &current).await?;
    let kind = rt_engine::connection::kind_of(&current).ok();
    let probed = probe_url(
        &state,
        &user,
        &current.base_url,
        model.as_deref(),
        t.key,
        kind,
        service_of(&current),
    )
    .await?;
    save(
        &state,
        &user,
        id,
        &headers,
        b.op_id,
        None,
        None,
        Some(probed),
        Some(current),
        Vec::new(),
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn save(
    state: &AppState,
    user: &User,
    id: i64,
    headers: &HeaderMap,
    op_id: String,
    base_rev: Option<i64>,
    name: Option<String>,
    probed: Option<Probed>,
    seen: Option<ConnectionView>,
    others: Vec<(ConnectionView, Value)>,
    api_key: Option<String>,
) -> ApiResult<Json<Value>> {
    let probe = match probed {
        Some(p) => Some((
            kind_str(p.caps.kind),
            p.base_url,
            serde_json::to_value(&p.caps).map_err(ApiError::internal)?,
        )),
        None => None,
    };
    let uid = user.id;
    op(
        state,
        uid,
        headers,
        op_id,
        format!("connection/{id}"),
        move |tx| {
            let change = Change {
                base_rev,
                name: name.as_deref(),
                probe: probe.as_ref().map(|(kind, base_url, caps)| Probe {
                    kind,
                    base_url,
                    caps,
                    seen: seen.as_ref(),
                    others: &others,
                }),
                key: api_key.as_deref(),
            };
            let view = store::update(tx, uid, id, &change)?;
            let rev = view.rev;
            Ok((view, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct CountBody {
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Count {
    /// `null` when the backend has no tokenizer endpoint.
    pub tokens: Option<u32>,
}

/// `POST /api/connections/{id}/tokens {text}`: exact count from the
/// backend's tokenizer.
pub async fn count_tokens(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    Json(b): Json<CountBody>,
) -> ApiResult<Json<Count>> {
    let uid = user.id;
    let c = state
        .store
        .read(move |conn| store::get(conn, uid, id))
        .await?;
    let kind = rt_engine::connection::kind_of(&c)?;
    let t = target_for(&state, &user, &c).await?;
    Ok(Json(Count {
        tokens: rt_gen::count_tokens(&t, kind, &b.text).await?,
    }))
}
