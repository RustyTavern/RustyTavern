// SPDX-License-Identifier: AGPL-3.0-or-later

//! Safe mode (SYS-11). Each start is counted in a small file next to the
//! database before anything else runs, and the count is cleared once the
//! start is known to be good: a client finished loading (it opened its
//! event stream), or the server ran or stopped cleanly without anyone
//! opening the page. A start that could not get its port is taken out of
//! the count again. After [`LIMIT`] starts in a row that never got that
//! far, the next one runs in safe mode: clients load without extensions
//! and custom CSS, so the settings page can be reached and a settings
//! snapshot restored.
//!
//! The count is a file, not a database row, so it still works when the
//! start fails before or while the database opens.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use rt_store::users::Role;
use rt_store::{Durability, settings_snapshots as snapshots, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/settings/snapshots",
            routing::get(list_snapshots).post(take_snapshot),
        )
        .route(
            "/api/settings/snapshots/{id}/restore",
            routing::post(restore_snapshot),
        )
        .route("/api/safe-mode", routing::get(status))
        .route("/api/safe-mode/leave", routing::post(leave))
}

pub const FILE: &str = "start-state.json";
/// Unfinished starts in a row before safe mode.
pub const LIMIT: u32 = 3;
/// A server nobody opened counts as started well after this long.
pub const QUIET_START: Duration = Duration::from_secs(60);

#[derive(Debug, Default, Serialize, Deserialize)]
struct StartState {
    /// Starts since the last one that was known to be good.
    unfinished_starts: u32,
}

/// Whether a start should be in safe mode, given how many starts before
/// it never finished.
pub fn needed(unfinished_before: u32) -> bool {
    unfinished_before >= LIMIT
}

fn read(path: &Path) -> u32 {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<StartState>(&b).ok())
        .map_or(0, |s| s.unfinished_starts)
}

fn write(path: &Path, unfinished_starts: u32) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("json.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(&serde_json::to_vec(&StartState { unfinished_starts }).unwrap_or_default())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[derive(Debug, Default)]
struct Inner {
    /// `None` when starts are not tracked (tests, one-off commands).
    path: Option<PathBuf>,
    active: AtomicBool,
    requested: bool,
    failed_starts: u32,
    ready: AtomicBool,
    page_served: AtomicBool,
}

/// This start's safe mode state, shared by every handler.
#[derive(Debug, Clone, Default)]
pub struct SafeMode(Arc<Inner>);

impl SafeMode {
    /// Counts this start. Call before opening the database, so a start
    /// that dies there is counted too. `requested` is `--safe-mode`.
    pub fn begin(data_dir: &Path, requested: bool) -> SafeMode {
        let path = data_dir.join(FILE);
        let before = read(&path);
        if let Err(e) =
            std::fs::create_dir_all(data_dir).and_then(|()| write(&path, before.saturating_add(1)))
        {
            tracing::warn!(error = %e, path = %path.display(), "could not record this start; safe mode will not turn on by itself");
        }
        let active = requested || needed(before);
        if active {
            tracing::warn!(
                failed_starts = before,
                requested,
                "starting in safe mode: extensions and custom CSS are off"
            );
        }
        SafeMode(Arc::new(Inner {
            path: Some(path),
            active: AtomicBool::new(active),
            requested,
            failed_starts: before,
            ..Default::default()
        }))
    }

    pub fn active(&self) -> bool {
        self.0.active.load(Ordering::Relaxed)
    }

    fn clear(&self) {
        if self.0.ready.swap(true, Ordering::Relaxed) {
            return;
        }
        if let Some(path) = &self.0.path
            && let Err(e) = write(path, 0)
        {
            tracing::warn!(error = %e, "could not record a good start");
        }
    }

    /// Takes this start out of the count: it ended because its port is not
    /// free, which safe mode cannot help with. Starts that failed before it
    /// stay counted.
    pub fn refused(&self) {
        // Read again: without file locks, a server on the same folder may
        // have cleared the count meanwhile.
        if let Some(path) = &self.0.path
            && let Err(e) = write(path, read(path).saturating_sub(1))
        {
            tracing::warn!(error = %e, "could not take a refused start out of the count");
        }
    }

    /// A client finished loading: this start was good.
    pub fn client_ready(&self) {
        self.clear();
    }

    /// The app page went out. From here only a client that finishes
    /// loading makes the start good.
    pub fn page_served(&self) {
        self.0.page_served.store(true, Ordering::Relaxed);
    }

    /// The server ran for a while or is stopping cleanly. Good, unless
    /// someone opened the page and it never finished loading.
    pub fn ran_cleanly(&self) {
        if !self.0.page_served.load(Ordering::Relaxed) {
            self.clear();
        }
    }

    /// Leaves safe mode for pages loaded from now on.
    pub fn leave(&self) {
        self.0.active.store(false, Ordering::Relaxed);
    }

    pub fn status(&self) -> Value {
        let active = self.active();
        let reason = match (active, self.0.requested) {
            (false, _) => None,
            (true, true) => Some("requested"),
            (true, false) => Some("failed_starts"),
        };
        json!({
            "active": active,
            "reason": reason,
            "failed_starts": self.0.failed_starts,
            "limit": LIMIT,
        })
    }
}

/// Marks a start nobody opened as good after [`QUIET_START`].
pub fn spawn_quiet_start(safe: SafeMode) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        tokio::time::sleep(QUIET_START).await;
        safe.ran_cleanly();
    })
}

/// `GET /api/safe-mode`: `{active, reason, failed_starts, limit}`. While
/// active, clients must not load extensions or custom CSS.
pub async fn status(State(state): State<AppState>) -> Json<Value> {
    Json(state.safe.status())
}

/// `POST /api/safe-mode/leave`: an admin turns safe mode off without a
/// restart. Pages loaded afterwards run extensions and custom CSS again.
pub async fn leave(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    if user.role != Role::Admin {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorCode::AdminOnly,
            "Only an admin can turn safe mode off. Ask an admin, or restart the server.",
        )
        .with_variant("safe_mode"));
    }
    state.safe.leave();
    Ok(Json(state.safe.status()))
}

/// `GET /api/settings/snapshots`: your settings snapshots, newest first.
pub async fn list_snapshots(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> ApiResult<Json<Value>> {
    let list = state
        .store
        .read(move |c| snapshots::list(c, user.id))
        .await?;
    Ok(Json(json!({ "snapshots": list })))
}

#[derive(Debug, Deserialize)]
pub struct OpBody {
    pub op_id: String,
}

/// `POST /api/settings/snapshots {op_id}`: saves your settings as they
/// are now. Returns `{id}`.
pub async fn take_snapshot(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<OpBody>,
) -> ApiResult<Json<Value>> {
    let (uid, device) = (user.id, device(&headers));
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(
                tx,
                uid,
                &b.op_id,
                device.as_deref(),
                "settings/snapshots",
                || {
                    let id = snapshots::take(tx, uid, snapshots::MANUAL, true)?;
                    Ok((json!({ "id": id }), None))
                },
            )
        })
        .await?;
    Ok(Json(outcome.value))
}

/// `POST /api/settings/snapshots/{id}/restore {op_id}`: puts your
/// settings back to that snapshot. Returns `{kept, changed}`, where
/// `kept` is a new snapshot of the settings it replaced.
pub async fn restore_snapshot(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
    Json(b): Json<OpBody>,
) -> ApiResult<Json<Value>> {
    let (uid, device) = (user.id, device(&headers));
    let target = format!("settings/snapshots/{id}");
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, uid, &b.op_id, device.as_deref(), &target, || {
                Ok((snapshots::restore(tx, uid, id)?, None))
            })
        })
        .await?;
    if !outcome.replayed {
        state.events.notify(uid);
    }
    Ok(Json(outcome.value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_mode_follows_three_unfinished_starts() {
        let dir = tempfile::tempdir().unwrap();
        // Three starts that die before a client loads.
        for n in 0..LIMIT {
            let s = SafeMode::begin(dir.path(), false);
            assert!(!s.active(), "start {n}");
            s.page_served();
            s.ran_cleanly();
        }
        let s = SafeMode::begin(dir.path(), false);
        assert!(s.active());
        assert_eq!(s.status()["reason"], "failed_starts");
        assert_eq!(s.status()["failed_starts"], LIMIT);

        // The client loads in safe mode: the next start is normal.
        s.client_ready();
        let s = SafeMode::begin(dir.path(), false);
        assert!(!s.active());
        assert_eq!(s.status()["reason"], Value::Null);
    }

    #[test]
    fn a_start_nobody_opened_is_not_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..LIMIT + 2 {
            let s = SafeMode::begin(dir.path(), false);
            assert!(!s.active());
            s.ran_cleanly();
        }
        assert_eq!(read(&dir.path().join(FILE)), 0);
    }

    #[test]
    fn it_can_be_asked_for_left_and_survives_a_bad_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"not json").unwrap();
        let s = SafeMode::begin(dir.path(), true);
        assert!(s.active());
        assert_eq!(s.status()["reason"], "requested");
        s.leave();
        assert!(!s.active());
        assert_eq!(read(&dir.path().join(FILE)), 1);

        // Untracked (tests, commands): never active, writes nothing.
        let s = SafeMode::default();
        s.client_ready();
        assert!(!s.active());
    }
}
