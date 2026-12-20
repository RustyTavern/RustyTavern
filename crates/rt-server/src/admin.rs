// SPDX-License-Identifier: AGPL-3.0-or-later

//! The admin page's API (OPS-07): accounts, storage use, backups and
//! background work. Admins only; in local mode the one account is admin.

use std::path::Path;

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use rt_store::users::{self, Role, User};
use rt_store::{Durability, sync};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{CurrentUser, hash_password, valid_handle};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

/// Shortest password an admin may set for someone.
pub const MIN_PASSWORD: usize = 8;

fn admin_only(user: &User) -> ApiResult<()> {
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

/// `GET /api/admin/backups`: database snapshots, newest first.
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
    Ok(Json(json!({ "backups": list })))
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
