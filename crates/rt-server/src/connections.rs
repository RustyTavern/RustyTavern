// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connections endpoints (GEN-03). Adding a connection probes it first, so
//! the list only holds backends that answered; every probe goes through the
//! endpoint checks in [`crate::net`].

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use rt_gen::{Admin, BackendError, Caps, Kind, Service, Target};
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
        .route("/api/connections/{id}/duplicate", routing::post(duplicate))
        .route("/api/connections/{id}/remove", routing::post(remove))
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
            BackendError::BadResponse(reason) | BackendError::NoModel(reason) => {
                (ErrorCode::BackendBadResponse, json!({ "reason": reason }))
            }
            BackendError::Stale => (ErrorCode::BackendBadResponse, json!({})),
            BackendError::Model(what) => return ApiError::bad_request(what.clone()),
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
    let secrets = Secrets {
        key,
        admin_password: None,
    };
    target_with(state, user, raw, secrets).await
}

/// What the user entered to get in, stored apart from the connections.
#[derive(Default, Clone)]
struct Secrets {
    key: Option<String>,
    /// For KoboldCpp's admin calls.
    admin_password: Option<String>,
}

async fn target_with(
    state: &AppState,
    user: &User,
    raw: &str,
    secrets: Secrets,
) -> ApiResult<Target> {
    let g = guard(state, user, raw).await?;
    if secrets.key.is_some() {
        check_key_is_safe(&g.url)?;
    }
    if secrets.admin_password.is_some() && !is_safe(&g.url) {
        return Err(ApiError::bad_request(
            "The admin password would be sent unencrypted over http to another machine. Use an https address.",
        ));
    }
    Ok(Target::new(g.client, &g.url, secrets.key).with_admin_password(secrets.admin_password))
}

/// Refuses to send a key where others on the way could read it.
pub(crate) fn check_key_is_safe(url: &url::Url) -> ApiResult<()> {
    if !is_safe(url) {
        return Err(ApiError::bad_request(
            "An API key would be sent unencrypted over http to another machine. Use an https address.",
        ));
    }
    Ok(())
}

fn is_safe(url: &url::Url) -> bool {
    url.scheme() != "http" || is_local(url)
}

fn is_local(u: &url::Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

async fn stored_secrets(state: &AppState, uid: i64, id: i64) -> ApiResult<Secrets> {
    let read = move |c: &rt_store::rusqlite::Connection| {
        Ok(Secrets {
            key: store::key(c, uid, id)?,
            admin_password: store::admin_password(c, uid, id)?,
        })
    };
    Ok(state.store.read(read).await?)
}

/// A saved connection's target, key and admin password included.
pub async fn target_for(state: &AppState, user: &User, c: &ConnectionView) -> ApiResult<Target> {
    let secrets = if c.has_key || c.has_admin_password {
        stored_secrets(state, user.id, c.id).await?
    } else {
        Secrets::default()
    };
    Ok(target_with(state, user, &c.base_url, secrets)
        .await?
        .with_service(service_of(c))
        .with_router_model(c.router_model().map(str::to_string)))
}

/// The model to check a connection with. A llama.cpp that had one model when it
/// was checked last gives a name that a router does not know.
fn model_of(c: &ConnectionView) -> Option<String> {
    if c.kind == kind_str(Kind::Llamacpp) && c.router_model().is_none() {
        return None;
    }
    c.caps.get("model")?.as_str().map(str::to_string)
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
    /// For backends with several models (Ollama, a llama.cpp router,
    /// OpenAI-compatible).
    pub model: Option<String>,
    /// For services that need one (OpenRouter, hosted APIs).
    pub api_key: Option<String>,
    /// For the list of files a KoboldCpp can load, when it has a password.
    pub admin_password: Option<String>,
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

#[allow(clippy::too_many_arguments)]
async fn probe_url(
    state: &AppState,
    user: &User,
    url: &str,
    model: Option<&str>,
    secrets: Secrets,
    kind: Option<Kind>,
    service: Option<Service>,
    // The connection that keeps its model, also when that is gone.
    had: Option<&ConnectionView>,
) -> ApiResult<Probed> {
    let t = target_with(state, user, url, secrets)
        .await?
        .with_service(service)
        .with_router_model(had.and_then(|c| c.router_model()).map(str::to_string));
    let look = async |model| match kind {
        Some(k) => rt_gen::detect_as(&t, k, model).await,
        None => rt_gen::detect(&t, model).await,
    };
    let caps = match (look(model).await, had) {
        // At another address the whole change is refused instead.
        (Err(BackendError::NoModel(_)), Some(had)) if had.base_url == url => {
            without_model(look(None).await?, had)
        }
        // An empty list says nothing new about a model that was gone.
        (Ok(found), Some(had)) if still_gone(&found, had) && had.base_url == url => {
            without_model(found, had)
        }
        (found, _) => found?,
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

/// What a check found for a connection whose model is gone. It keeps the
/// name, so the user sees what is missing, and nothing that holds for another
/// model. Its prompts stay small until one is picked: some servers answer
/// whatever the model is called.
fn without_model(found: Caps, had: &ConnectionView) -> Caps {
    let known = ["context_length", "max_context_length"]
        .iter()
        .filter_map(|k| had.caps.get(*k)?.as_u64()?.try_into().ok())
        .min();
    Caps {
        model: model_of(had),
        context_length: None,
        max_context_length: Some(known.unwrap_or(GONE_CONTEXT).min(GONE_CONTEXT)),
        vision: false,
        tools: true,
        missing: true,
        ..found
    }
}

fn still_gone(found: &Caps, had: &ConnectionView) -> bool {
    let gone = had.caps.get("missing") == Some(&Value::Bool(true));
    gone && found.models.is_empty() && found.model == model_of(had)
}

/// The same as for a connection that could not be checked.
const GONE_CONTEXT: u32 = 4096;

/// The file a KoboldCpp has to load for a connection; empty for whatever is
/// loaded, `None` when the user picked nothing. For all others `model` is
/// what the check already used.
fn picked(caps: &Caps, model: Option<String>) -> ApiResult<Option<String>> {
    let Some(file) = model.filter(|_| caps.kind == Kind::Koboldcpp) else {
        return Ok(None);
    };
    if file.is_empty() || caps.models.contains(&file) {
        return Ok(Some(file));
    }
    // An older app sends back the name of the loaded model.
    if caps.model.as_ref() == Some(&file) {
        return Ok(None);
    }
    Err(ApiError::bad_request(match caps.admin {
        Some(Admin::On) => format!(
            "KoboldCpp has no \"{file}\" in its admin folder. Put it there, or pick another model."
        ),
        Some(Admin::Locked) => {
            format!(
                "KoboldCpp needs its admin password to load \"{file}\". Enter it, then try again."
            )
        }
        _ => format!(
            "KoboldCpp cannot load \"{file}\". Start it with --admin --admindir <folder>, then try again."
        ),
    }))
}

/// A password that was just entered must open the list.
fn check_password_opens(caps: &Caps, password: Option<&str>) -> ApiResult<()> {
    match (password.filter(|p| !p.is_empty()), caps.admin) {
        (Some(_), Some(Admin::Locked)) => Err(ApiError::bad_request(
            "KoboldCpp did not accept the admin password. Enter the one it was started with (--adminpassword).",
        )),
        _ => Ok(()),
    }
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
            Secrets {
                key: b.api_key,
                admin_password: b.admin_password,
            },
            b.kind,
            b.service,
            None,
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
    pub admin_password: Option<String>,
    pub kind: Option<Kind>,
    pub service: Option<Service>,
}

/// `POST /api/connections {op_id, url, name?, model?, api_key?, admin_password?,
/// kind?, service?}`. The key and the password are stored apart and never
/// sent back; views say `has_key` and `has_admin_password`.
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
        Secrets {
            key: key.clone(),
            admin_password: b.admin_password.clone(),
        },
        b.kind,
        b.service,
        None,
    )
    .await?;
    check_password_opens(&p.caps, b.admin_password.as_deref())?;
    let load_model = picked(&p.caps, b.model)?;
    let admin_password = b.admin_password.filter(|_| p.caps.kind == Kind::Koboldcpp);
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
            let view = store::create_with(
                tx,
                uid,
                &NewConnection {
                    name: &name,
                    kind: &kind,
                    base_url: &p.base_url,
                    caps: &caps,
                },
                &store::With {
                    key: key.as_deref(),
                    admin_password: admin_password.as_deref(),
                    load_model: load_model.as_deref(),
                },
            )?;
            let rev = view.rev;
            Ok((view, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct DuplicateBody {
    pub op_id: String,
    pub name: String,
    /// Copy the profile's own settings too.
    pub settings: bool,
}

/// `POST /api/connections/{id}/duplicate {op_id, name, settings}`: another
/// profile on the same server, with the same model. No key is needed.
pub async fn duplicate(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<DuplicateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let target = format!("connection/{id}/duplicate");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let view = store::duplicate(tx, uid, id, &b.name, b.settings)?;
        let rev = view.rev;
        Ok((view, Some(rev)))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct SeenProfile {
    pub id: i64,
    pub base_rev: i64,
}

#[derive(Debug, Deserialize)]
pub struct RemoveBody {
    pub op_id: String,
    /// Every profile on the server, as the user saw them. A 409 when that is
    /// no longer so.
    pub profiles: Vec<SeenProfile>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Removed {
    pub removed: Vec<i64>,
}

/// `POST /api/connections/{id}/remove {op_id, profiles}`: moves the server of
/// this profile to the trash, with all of its profiles as one item.
pub async fn remove(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): UserExt,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RemoveBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let seen = b.profiles.iter().map(|p| (p.id, p.base_rev)).collect();
    let target = format!("connection/{id}/remove");
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let removed = store::remove_server(tx, uid, id, &seen)?;
        Ok((Removed { removed }, None))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct UpdateBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    /// A new address; it is probed before saving.
    pub url: Option<String>,
    /// Switch to another of the backend's models (Ollama, a llama.cpp
    /// router). For KoboldCpp, the
    /// file to load before a reply; empty for whatever is loaded.
    pub model: Option<String>,
    /// A new API key; an empty string removes it. Probed before saving.
    pub api_key: Option<String>,
    /// A new password for KoboldCpp's admin calls; an empty string removes
    /// it. Probed before saving.
    pub admin_password: Option<String>,
    /// Switch how the backend is used (`openai` text or `openai_chat`).
    pub kind: Option<Kind>,
    /// Another OpenAI-compatible service for the server; an empty string for
    /// none with rules of its own. Probed before saving.
    pub service: Option<String>,
}

/// The service that was picked, `None` for none.
fn parse_service(name: &str) -> ApiResult<Option<Service>> {
    if name.is_empty() {
        return Ok(None);
    }
    serde_json::from_value(name.into())
        .map(Some)
        .map_err(|_| ApiError::bad_request(format!("There is no service \"{name}\".")))
}

/// A server that says what it is cannot be used as something else.
fn check_service_fits(found: &Caps, picked: Option<Service>, url: &str) -> ApiResult<()> {
    if found.service == picked {
        return Ok(());
    }
    if !matches!(found.kind, Kind::Openai | Kind::OpenaiChat) {
        return Err(ApiError::bad_request(
            "Only an OpenAI-compatible connection has a service to pick.",
        ));
    }
    // KoboldCpp is the only one that takes a label away.
    let is = found.service.map_or("KoboldCpp", Service::label);
    Err(ApiError::bad_request(format!(
        "The server at {url} says it is {is}, so the service was not changed."
    )))
}

/// What the other connections to a server find at its new address or kind,
/// each with its own model. One whose check fails, or whose model is not
/// there, is left out, and saving marks it.
async fn probe_others(
    state: &AppState,
    user: &User,
    current: &ConnectionView,
    new: &Probed,
    secrets: Secrets,
) -> ApiResult<Vec<(ConnectionView, Value)>> {
    let uid = user.id;
    let all = state.store.read(move |c| store::list(c, uid)).await?;
    let probes = all
        .into_iter()
        .filter(|c| c.server_id == current.server_id && c.id != current.id)
        .map(|c| {
            let secrets = secrets.clone();
            async move {
                let model = model_of(&c);
                let (kind, service) = (Some(new.caps.kind), new.caps.service);
                let p = probe_url(
                    state,
                    user,
                    &new.base_url,
                    model.as_deref(),
                    secrets,
                    kind,
                    service,
                    Some(&c),
                )
                .await;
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
    let mut load_model = None;
    let probes = b.url.is_some()
        || b.model.is_some()
        || b.api_key.is_some()
        || b.admin_password.is_some()
        || b.kind.is_some()
        || b.service.is_some();
    let probed = if probes {
        let uid = user.id;
        let current = state.store.read(move |c| store::get(c, uid, id)).await?;
        let mut secrets = stored_secrets(&state, uid, id).await?;
        if let Some(k) = &b.api_key {
            secrets.key = Some(k.clone()).filter(|k| !k.trim().is_empty());
        }
        if let Some(p) = &b.admin_password {
            secrets.admin_password = Some(p.clone());
        } else if let Some(url) = &b.url {
            // Another address is another program.
            let to = target(&state, &user, url, None).await?;
            secrets
                .admin_password
                .take_if(|_| to.base.as_str() != current.base_url);
        }
        let url = b.url.clone().unwrap_or_else(|| current.base_url.clone());
        let model = b.model.clone().or_else(|| model_of(&current));
        // Keep the kind unless the address changes: OpenAI-compatible
        // services answer as text and chat alike.
        let kind = b.kind.or_else(|| match &b.url {
            Some(_) => None,
            None => rt_engine::connection::kind_of(&current).ok(),
        });
        let picked_service = b.service.as_deref().map(parse_service).transpose()?;
        let service = match (&b.url, picked_service) {
            (_, Some(picked)) => picked,
            (Some(_), None) => None,
            (None, None) => service_of(&current),
        };
        let mut p = probe_url(
            &state,
            &user,
            &url,
            model.as_deref(),
            secrets.clone(),
            kind,
            service,
            b.model.is_none().then_some(&current),
        )
        .await?;
        // A check cannot tell the two styles apart and says text, so a new
        // address keeps the one the user has.
        if b.kind.is_none()
            && p.caps.kind == Kind::Openai
            && current.kind == kind_str(Kind::OpenaiChat)
        {
            p.caps.kind = Kind::OpenaiChat;
        }
        if let Some(picked) = picked_service {
            check_service_fits(&p.caps, picked, &p.base_url)?;
        }
        check_password_opens(&p.caps, b.admin_password.as_deref())?;
        load_model = picked(&p.caps, b.model)?;
        if p.base_url != current.base_url || kind_str(p.caps.kind) != current.kind {
            others = probe_others(&state, &user, &current, &p, secrets).await?;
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
        New {
            key: b.api_key,
            admin_password: b.admin_password,
            load_model,
        },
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
    let model = model_of(&current);
    let t = target_for(&state, &user, &current).await?;
    state.engine.forget_models(&current.base_url);
    let kind = rt_engine::connection::kind_of(&current).ok();
    let probed = probe_url(
        &state,
        &user,
        &current.base_url,
        model.as_deref(),
        Secrets {
            key: t.key,
            admin_password: t.admin_password,
        },
        kind,
        service_of(&current),
        Some(&current),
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
        New::default(),
    )
    .await
}

/// What the user entered for a connection beside its name and address.
#[derive(Default)]
struct New {
    key: Option<String>,
    admin_password: Option<String>,
    load_model: Option<String>,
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
    new: New,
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
                key: new.key.as_deref(),
                admin_password: new.admin_password.as_deref(),
                load_model: new.load_model.as_deref(),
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
