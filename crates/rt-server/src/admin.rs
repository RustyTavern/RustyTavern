// SPDX-License-Identifier: AGPL-3.0-or-later

//! The admin page's API (OPS-07): accounts, storage use, backups and
//! background work. Admins only; in local mode the one account is admin.

use std::collections::BTreeMap;
use std::path::Path;

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use rt_store::users::{self, Role, User};
use rt_store::{Durability, server_settings, sync};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{CurrentUser, hash_password, valid_handle};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/admin/users",
            routing::get(list_users).post(create_user),
        )
        .route("/api/admin/users/{id}/update", routing::post(update_user))
        .route(
            "/api/admin/users/{id}/password",
            routing::post(set_password),
        )
        .route("/api/admin/storage", routing::get(storage))
        .route("/api/admin/backups", routing::get(backups).post(backup_now))
        .route("/api/admin/backups/settings", routing::post(set_retention))
        .route("/api/admin/jobs", routing::get(jobs))
}

/// Shortest password an admin may set for someone.
pub const MIN_PASSWORD: usize = 8;

pub(crate) fn admin_only(user: &User) -> ApiResult<()> {
    if user.role == Role::Admin {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Only an admin can open the admin page.",
        )
        .with_variant("admin_page"))
    }
}

fn check_password(p: &str) -> ApiResult<()> {
    if p.chars().count() < MIN_PASSWORD {
        return Err(ApiError::bad_request(format!(
            "Use a password of at least {MIN_PASSWORD} characters."
        )));
    }
    Ok(())
}

async fn hashed(password: String) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)
}

/// `GET /api/admin/users`: every account with how much it holds.
pub async fn list_users(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let accounts = state.store.read(rt_store::admin::accounts).await?;
    Ok(Json(json!({ "users": accounts, "you": user.id })))
}

#[derive(Debug, Deserialize)]
pub struct NewUser {
    pub op_id: String,
    pub handle: String,
    pub password: String,
    #[serde(default)]
    pub admin: bool,
}

/// `POST /api/admin/users {op_id, handle, password, admin}`
pub async fn create_user(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<NewUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let handle = b.handle.trim().to_ascii_lowercase();
    if !valid_handle(&handle) {
        return Err(ApiError::bad_request(
            "Use 1 to 32 lowercase letters, digits, '_', '-' or '.', starting with a letter or digit.",
        ));
    }
    check_password(&b.password)?;
    let hash = hashed(b.password).await?;
    let role = if b.admin { Role::Admin } else { Role::User };
    let (uid, device) = (user.id, device(&headers));
    let target = format!("admin/users/new/{handle}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                let created = users::create(tx, &handle, Some(&hash), role)?.ok_or_else(|| {
                    rt_store::StoreError::Invalid(format!(
                        "An account named \"{handle}\" already exists."
                    ))
                })?;
                Ok((json!({ "id": created.id, "rev": created.rev }), None))
            })
        })
        .await?;
    Ok(Json(outcome.value))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUser {
    pub op_id: String,
    pub base_rev: i64,
    pub admin: Option<bool>,
    pub disabled: Option<bool>,
}

/// `POST /api/admin/users/{id}/update {op_id, base_rev, admin?,
/// disabled?}`: role and sign-in. Disabling ends the account's sessions
/// and keeps its data. The last admin cannot be demoted or disabled, and
/// you cannot disable yourself.
pub async fn update_user(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
    Json(b): Json<UpdateUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    if id == user.id && b.disabled == Some(true) {
        return Err(ApiError::bad_request(
            "You cannot disable your own account; ask another admin.",
        ));
    }
    let (uid, device) = (user.id, device(&headers));
    let target = format!("admin/users/{id}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                let rev = rt_store::admin::update(tx, id, b.base_rev, b.admin, b.disabled)?;
                Ok((json!({ "rev": rev }), Some(rev)))
            })
        })
        .await?;
    Ok(Json(outcome.value))
}

#[derive(Debug, Deserialize)]
pub struct NewPassword {
    pub op_id: String,
    pub password: String,
}

/// `POST /api/admin/users/{id}/password {op_id, password}`: sets a new
/// password and signs the account out everywhere.
pub async fn set_password(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
    Json(b): Json<NewPassword>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    check_password(&b.password)?;
    let hash = hashed(b.password).await?;
    let (uid, device) = (user.id, device(&headers));
    let target = format!("admin/users/{id}/password");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                if !users::set_password(tx, id, &hash)? {
                    return Err(rt_store::StoreError::NotFound(format!("Account {id}")));
                }
                Ok((json!({ "ok": true }), None))
            })
        })
        .await?;
    Ok(Json(outcome.value))
}

/// Files and bytes under `path`, following no links.
fn usage(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.is_file() {
        return (1, meta.len());
    }
    if !meta.is_dir() {
        return (0, 0);
    }
    let mut total = (0, 0);
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let (f, b) = usage(&e.path());
        total.0 += f;
        total.1 += b;
    }
    total
}

/// `GET /api/admin/storage`: bytes on disk by kind, and each account's
/// own folders (drop folder, JSONL copies).
pub async fn storage(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let dir = state.store.data_dir().to_path_buf();
    let handles = state.store.read(users::handles).await?;
    let report = tokio::task::spawn_blocking(move || {
        let part = |name: &str| {
            let (files, bytes) = usage(&dir.join(name));
            json!({ "files": files, "bytes": bytes })
        };
        let db: u64 = ["rustytavern.db", "rustytavern.db-wal", "rustytavern.db-shm"]
            .iter()
            .map(|f| usage(&dir.join(f)).1)
            .sum();
        let accounts: Vec<Value> = handles
            .iter()
            .filter(|(_, h)| crate::drop::folder(&dir, h).is_some())
            .map(|(id, h)| {
                let (files, bytes) = usage(&dir.join(h));
                json!({ "id": id, "handle": h, "files": files, "bytes": bytes })
            })
            .collect();
        json!({
            "folder": dir.to_string_lossy(),
            "database_bytes": db,
            "images": part(rt_store::BLOB_DIR),
            "archive": part("archive"),
            "backups": part("backups"),
            "models": part("models"),
            "accounts": accounts,
        })
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(report))
}

/// `GET /api/admin/backups`: database snapshots, newest first, the bytes
/// they use together, and the retention settings as
/// `{key: {value, rev}}` (rev 0 for a key still at its default).
pub async fn backups(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let snaps = state.store.snapshots()?;
    let list: Vec<Value> = snaps
        .iter()
        .map(|s| {
            json!({
                "file": s.path.file_name().map(|n| n.to_string_lossy().into_owned()),
                "label": s.label,
                "at_ms": s.at_ms,
                "bytes": s.bytes,
            })
        })
        .collect();
    let total: u64 = snaps.iter().map(|s| s.bytes).sum();
    let stored = state.store.read(server_settings::all).await?;
    Ok(Json(json!({
        "backups": list,
        "total_bytes": total,
        "settings": retention_settings(&stored),
    })))
}

fn retention_settings(stored: &BTreeMap<String, server_settings::Entry>) -> Value {
    let p = server_settings::policy_from(stored);
    let gib = 1024.0 * 1024.0 * 1024.0;
    let defaults = [
        (server_settings::BACKUPS_HOURLY, json!(p.hourly)),
        (server_settings::BACKUPS_DAILY, json!(p.daily)),
        (server_settings::BACKUPS_WEEKLY, json!(p.weekly)),
        (
            server_settings::BACKUPS_MAX_GB,
            json!(p.max_bytes as f64 / gib),
        ),
    ];
    let mut out = serde_json::Map::new();
    for (key, effective) in defaults {
        // The stored number as the admin typed it, not rounded through bytes.
        let entry = match stored.get(key) {
            Some(e) if e.value.is_number() => json!({ "value": e.value, "rev": e.rev }),
            Some(e) => json!({ "value": effective, "rev": e.rev }),
            None => json!({ "value": effective, "rev": 0 }),
        };
        out.insert(key.into(), entry);
    }
    Value::Object(out)
}

/// Checks a retention setting before it is stored.
fn check_retention(key: &str, value: &Value) -> ApiResult<()> {
    use rt_core::retention::{MAX_DAILY, MAX_HOURLY, MAX_WEEKLY};
    let count = |max: u32| match value.as_u64() {
        Some(n) if n <= u64::from(max) => Ok(()),
        _ => Err(ApiError::bad_request(format!(
            "Use a whole number from 0 to {max}."
        ))),
    };
    match key {
        server_settings::BACKUPS_HOURLY => count(MAX_HOURLY),
        server_settings::BACKUPS_DAILY => count(MAX_DAILY),
        server_settings::BACKUPS_WEEKLY => count(MAX_WEEKLY),
        server_settings::BACKUPS_MAX_GB => match value.as_f64() {
            Some(gb) if gb.is_finite() && (0.0..=MAX_BACKUP_GB).contains(&gb) => Ok(()),
            _ => Err(ApiError::bad_request(format!(
                "Use a size in GB from 0 (no limit) to {MAX_BACKUP_GB}."
            ))),
        },
        _ => Err(ApiError::bad_request(format!(
            "{key} is not a backup setting."
        ))),
    }
}

/// Largest size cap an admin may set, in GiB.
const MAX_BACKUP_GB: f64 = 100_000.0;

#[derive(Debug, Deserialize)]
pub struct RetentionBody {
    pub op_id: String,
    pub key: String,
    /// The new value, or null to go back to the default.
    pub value: Option<Value>,
    pub base_rev: i64,
}

/// `POST /api/admin/backups/settings {op_id, key, value, base_rev}`: sets
/// one retention setting (a stale `base_rev` is a 409), then deletes the
/// snapshots the new setting no longer keeps. Answers `{rev, removed}`.
pub async fn set_retention(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<RetentionBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    if let Some(v) = &b.value {
        check_retention(&b.key, v)?;
    } else {
        check_retention(&b.key, &json!(0))?;
    }
    let (uid, device) = (user.id, device(&headers));
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                uid,
                &b.op_id,
                device.as_deref(),
                "admin/backups/settings",
                || {
                    let rev = server_settings::set(tx, &b.key, b.value.as_ref(), b.base_rev)?;
                    Ok((json!({ "rev": rev }), None))
                },
            )
        })
        .await?;
    let mut answer = outcome.value;
    let policy = state.store.read(server_settings::backup_policy).await?;
    let removed = if outcome.replayed {
        0
    } else {
        state.store.prune_snapshots(&policy)?
    };
    answer["removed"] = json!(removed);
    Ok(Json(answer))
}

#[derive(Debug, Deserialize)]
pub struct BackupBody {
    pub op_id: String,
}

/// `POST /api/admin/backups {op_id}`: takes a snapshot now. It is kept
/// like the automatic ones, by the retention policy.
pub async fn backup_now(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<BackupBody>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let (uid, device) = (user.id, device(&headers));
    let replay = state
        .store
        .read({
            let op = b.op_id.clone();
            move |c| sync::replayed(c, uid, &op)
        })
        .await?;
    if let Some(v) = replay {
        return Ok(Json(v));
    }
    let path = state.store.snapshot("manual").await?;
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), "admin/backup", || {
                Ok((json!({ "file": file, "bytes": bytes }), None))
            })
        })
        .await?;
    Ok(Json(outcome.value))
}

/// `GET /api/admin/jobs`: background work waiting, across all accounts,
/// and whether a reply is generating right now.
pub async fn jobs(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    admin_only(&user)?;
    let jobs = state.store.read(rt_store::admin::jobs).await?;
    let mut v = serde_json::to_value(jobs).map_err(ApiError::internal)?;
    v["generating"] = json!(state.engine.busy());
    Ok(Json(v))
}
