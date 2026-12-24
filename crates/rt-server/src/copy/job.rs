// SPDX-License-Identifier: AGPL-3.0-or-later

//! Receiving a copy: fetch it into a temporary file, read and check it,
//! take a snapshot, then add everything in one transaction. It runs in the
//! background, so closing the page does not stop it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use futures_util::StreamExt;
use rt_core::settings::Scope;
use rt_store::copy::{self, Records, Report};
use rt_store::{Durability, sync};
use serde::Serialize;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use super::bundle::{self, Received};
use super::{CodeBody, Jobs, Offered, Offers, code_invalid, lock};
use crate::AppState;
use crate::auth::new_token;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::net::Guarded;

/// Largest copy taken in, so a broken or hostile server cannot fill the
/// disk.
const MAX_BYTES: u64 = 64 << 30;
const ASK_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest wait for the next piece. The first takes longest, while the
/// other server reads its chats.
const PIECE_TIMEOUT: Duration = Duration::from_secs(120);
/// Where copies are kept while they come in, in the data folder.
const FOLDER: &str = "incoming";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Downloading,
    Reading,
    Saving,
    Done,
    Failed,
    Stopped,
}

impl Phase {
    fn over(self) -> bool {
        matches!(self, Phase::Done | Phase::Failed | Phase::Stopped)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub op_id: String,
    pub phase: Phase,
    /// Bytes downloaded, and about how many there are.
    pub received: u64,
    pub total: Option<u64>,
    pub report: Option<Report>,
    pub error: Option<ApiError>,
}

impl Status {
    fn new(op_id: String, phase: Phase) -> Status {
        Status {
            op_id,
            phase,
            received: 0,
            total: None,
            report: None,
            error: None,
        }
    }
}

pub struct Job {
    status: Mutex<Status>,
    stopping: AtomicBool,
    stop: Notify,
}

impl Job {
    fn set(&self, change: impl FnOnce(&mut Status)) {
        change(&mut lock(&self.status));
    }

    fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    /// Asks the job to stop, unless it is already saving: decided under the
    /// same lock as [`Job::begin_saving`], so it is one or the other.
    fn ask_to_stop(&self) {
        let status = lock(&self.status);
        if status.phase != Phase::Saving && !status.phase.over() {
            self.stopping.store(true, Ordering::Relaxed);
            self.stop.notify_one();
        }
    }

    /// False when the user stopped it first.
    fn begin_saving(&self) -> bool {
        let mut status = lock(&self.status);
        if self.stopping() {
            return false;
        }
        status.phase = Phase::Saving;
        true
    }
}

/// Offers made here and, per account, the copy coming in.
#[derive(Default)]
pub struct Copies {
    pub(super) offers: Offers,
    jobs: Jobs,
}

impl Copies {
    pub(super) fn status(&self, user_id: i64) -> Option<Status> {
        lock(&self.jobs).get(&user_id).map(|j| j.status())
    }

    pub(super) fn stop(&self, user_id: i64) {
        if let Some(job) = lock(&self.jobs).get(&user_id) {
            job.ask_to_stop();
        }
    }
}

/// Where the copy comes from.
pub enum From {
    Server { server: Guarded, code: String },
    File(Incoming),
}

/// The job or stored result of an `op_id` sent before. One that failed or
/// was stopped runs again.
pub async fn seen(state: &AppState, user_id: i64, op_id: &str) -> ApiResult<Option<Status>> {
    if !sync::valid_op_id(op_id) {
        return Err(ApiError::bad_request(
            "op_id must be 8 to 100 visible characters, for example a UUID",
        ));
    }
    if let Some(status) = state.copies.status(user_id)
        && status.op_id == op_id
        && !matches!(status.phase, Phase::Failed | Phase::Stopped)
    {
        return Ok(Some(status));
    }
    let op = op_id.to_string();
    let stored = state
        .store
        .read(move |c| sync::replayed(c, user_id, &op))
        .await?;
    Ok(stored
        .and_then(|v| serde_json::from_value(v).ok())
        .map(|report| Status {
            report: Some(report),
            ..Status::new(op_id.to_string(), Phase::Done)
        }))
}

/// Starts the job. An account receives one copy at a time.
pub fn start(
    state: &AppState,
    user_id: i64,
    op_id: String,
    device: Option<String>,
    from: From,
) -> ApiResult<Status> {
    let phase = match &from {
        From::Server { .. } => Phase::Downloading,
        From::File(_) => Phase::Reading,
    };
    let job = {
        let mut jobs = lock(&state.copies.jobs);
        if let Some(job) = jobs.get(&user_id) {
            let status = job.status();
            if !status.phase.over() {
                if status.op_id == op_id {
                    return Ok(status);
                }
                return Err(ApiError::bad_request(
                    "Another copy is still coming in. Wait for it, or stop it first.",
                ));
            }
        }
        let job = Arc::new(Job {
            status: Mutex::new(Status::new(op_id.clone(), phase)),
            stopping: AtomicBool::new(false),
            stop: Notify::new(),
        });
        jobs.insert(user_id, Arc::clone(&job));
        job
    };
    let status = job.status();
    let work = tokio::spawn(run(
        state.clone(),
        user_id,
        op_id,
        device,
        from,
        Arc::clone(&job),
    ));
    // Watched from outside, so that a panic also ends the job.
    tokio::spawn(async move {
        let result = work.await.unwrap_or_else(|e| Err(ApiError::internal(e)));
        job.set(|s| match result {
            Ok(Some(report)) => {
                s.phase = Phase::Done;
                s.report = Some(report);
            }
            Ok(None) => s.phase = Phase::Stopped,
            Err(e) => {
                s.phase = Phase::Failed;
                s.error = Some(e);
            }
        });
    });
    Ok(status)
}

/// `Ok(None)` when it was stopped.
async fn run(
    state: AppState,
    user_id: i64,
    op_id: String,
    device: Option<String>,
    from: From,
    job: Arc<Job>,
) -> ApiResult<Option<Report>> {
    let file = match from {
        From::File(file) => file,
        From::Server { server, code } => {
            // Not part of what a stop breaks off, so that the file is gone
            // by the time the copy says it was stopped.
            let (incoming, file) = Incoming::create(state.store.data_dir()).await?;
            tokio::select! {
                fetched = fetch(&server, &code, &job, file) => fetched?,
                () = job.stop.notified() => return Ok(None),
            }
            job.set(|s| s.phase = Phase::Reading);
            incoming
        }
    };
    let received = {
        let (store, job) = (state.store.clone(), Arc::clone(&job));
        // The file goes with the closure, and is deleted when it ends.
        tokio::task::spawn_blocking(move || bundle::read(&store, &file.path, || job.stopping()))
            .await
            .map_err(ApiError::internal)??
    };
    let Some(Received {
        server,
        records,
        images,
    }) = received
    else {
        return Ok(None);
    };
    check_settings(&records)?;
    if !job.begin_saving() {
        return Ok(None);
    }
    let records = Arc::new(records);
    let new = {
        let records = Arc::clone(&records);
        state
            .store
            .read(move |c| copy::has_new(c, user_id, &records))
            .await?
    };
    // Rule 6: a bulk change gets a snapshot first.
    if new {
        state
            .store
            .snapshot("before-copy")
            .await
            .map_err(ApiError::internal)?;
    }
    let outcome = state
        .store
        .write(Durability::Full, move |tx| {
            sync::once(tx, user_id, &op_id, device.as_deref(), "copy", || {
                let report = copy::apply(tx, user_id, &server, &records, &images)?;
                Ok((report, None))
            })
        })
        .await?;
    state.events.notify(user_id);
    serde_json::from_value(outcome.value)
        .map(Some)
        .map_err(ApiError::internal)
}

/// Settings in a copy pass the same checks as ones a client sends.
fn check_settings(records: &Records) -> ApiResult<()> {
    for s in &records.settings {
        let scope = match s.scope {
            copy::Scope::Character(id) => Scope::Character(id),
            copy::Scope::Group(id) => Scope::Group(id),
            copy::Scope::Chat(id) => Scope::Chat(id),
            copy::Scope::Preset(id) => Scope::Preset(id),
        };
        crate::card_folder::refuse_setting(scope, &s.key, Some(&s.value))
            .and_then(|()| crate::jsonl::refuse_setting(scope, &s.key, Some(&s.value)))
            .and_then(|()| crate::scripts::refuse_setting(scope, &s.key, Some(&s.value)))
            .map_err(|_| ApiError::from(copy::damaged()))?;
    }
    Ok(())
}

fn unreachable(server: &Guarded, reason: impl Into<String>) -> ApiError {
    let reason = reason.into();
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorCode::CopyUnreachable,
        format!(
            "Could not get the copy from {}: {reason}. Check that RustyTavern is running there \
             and that this device can reach it, then try again.",
            server.origin
        ),
    )
    .with_details(serde_json::json!({ "origin": server.origin, "reason": reason }))
}

/// Why a request failed, without the address: the message names it.
fn why(e: reqwest::Error) -> String {
    use std::error::Error;
    let e = e.without_url();
    let mut last: &dyn Error = &e;
    while let Some(next) = last.source() {
        last = next;
    }
    last.to_string()
}

async fn post(server: &Guarded, path: &str, code: &str) -> ApiResult<reqwest::Response> {
    let url = server
        .url
        .join(path)
        .map_err(|e| unreachable(server, e.to_string()))?;
    let body = CodeBody { code: code.into() };
    let send = server.client.post(url).json(&body).send();
    let mut res = tokio::time::timeout(PIECE_TIMEOUT, send)
        .await
        .map_err(|_| unreachable(server, "it took too long to answer"))?
        .map_err(|e| unreachable(server, why(e)))?;
    if res.status().is_success() {
        return Ok(res);
    }
    let status = res.status();
    let answer = small_body(&mut res).await.unwrap_or_default();
    let code = serde_json::from_slice::<serde_json::Value>(&answer)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string));
    Err(match code.as_deref() {
        Some(c) if c == ErrorCode::CopyCodeInvalid.as_str() => code_invalid(),
        _ => unreachable(server, format!("it answered HTTP {}", status.as_u16())),
    })
}

/// A short answer; `None` when it is not one.
async fn small_body(res: &mut reqwest::Response) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(piece) = res.chunk().await.ok()? {
        out.extend_from_slice(&piece);
        if out.len() > 64 << 10 {
            return None;
        }
    }
    Some(out)
}

/// Asks the other server what a code opens.
pub async fn ask(server: &Guarded, code: &str) -> ApiResult<Offered> {
    let answer = async {
        let mut res = post(server, "/api/copy/offered", code).await?;
        small_body(&mut res)
            .await
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| unreachable(server, "it did not answer like RustyTavern"))
    };
    tokio::time::timeout(ASK_TIMEOUT, answer)
        .await
        .map_err(|_| unreachable(server, "it took too long to answer"))?
}

async fn fetch(server: &Guarded, code: &str, job: &Job, mut file: File) -> ApiResult<()> {
    let about = ask(server, code).await?.size.bytes;
    job.set(|s| s.total = Some(about));
    let mut res = post(server, "/api/copy/offered/file", code).await?;
    let mut received = 0;
    loop {
        let piece = tokio::time::timeout(PIECE_TIMEOUT, res.chunk())
            .await
            .map_err(|_| unreachable(server, "it stopped sending"))?
            .map_err(|e| unreachable(server, why(e)))?;
        let Some(piece) = piece else { break };
        received = keep(&mut file, &piece, received).await?;
        job.set(|s| s.received = received);
    }
    file.flush().await.map_err(disk)
}

/// Writes a piece and returns the new length.
async fn keep(file: &mut File, piece: &[u8], so_far: u64) -> ApiResult<u64> {
    let len = so_far + piece.len() as u64;
    if len > MAX_BYTES {
        return Err(ApiError::bad_request(
            "This copy is too large. Copy fewer chats at a time.",
        ));
    }
    file.write_all(piece).await.map_err(disk)?;
    Ok(len)
}

fn disk(e: std::io::Error) -> ApiError {
    tracing::warn!(error = %e, "could not store an incoming copy");
    ApiError::bad_request(format!(
        "The copy could not be stored on this device: {e}. Free some space, then try again."
    ))
}

/// Stores an uploaded copy file.
pub async fn save_upload(state: &AppState, body: Body) -> ApiResult<Incoming> {
    let (incoming, mut file) = Incoming::create(state.store.data_dir()).await?;
    let mut pieces = body.into_data_stream();
    let mut received = 0;
    while let Some(piece) = pieces.next().await {
        let piece = piece.map_err(|e| {
            ApiError::bad_request(format!("The upload broke off ({e}). Try it again."))
        })?;
        received = keep(&mut file, &piece, received).await?;
    }
    file.flush().await.map_err(disk)?;
    Ok(incoming)
}

/// A copy's temporary file, deleted when it is dropped.
pub struct Incoming {
    path: PathBuf,
}

impl Incoming {
    async fn create(data_dir: &Path) -> ApiResult<(Incoming, File)> {
        let dir = data_dir.join(FOLDER);
        tokio::fs::create_dir_all(&dir).await.map_err(disk)?;
        let path = dir.join(format!("copy-{}.part", &new_token()[..32]));
        // Opened together with its guard: when the caller is dropped in the
        // meantime, the open still finishes, and then deletes the file.
        let open = move || {
            let file = std::fs::File::options()
                .write(true)
                .create_new(true)
                .open(&path)?;
            Ok((Incoming { path }, File::from_std(file)))
        };
        tokio::task::spawn_blocking(open)
            .await
            .map_err(ApiError::internal)?
            .map_err(disk)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.path) {
            tracing::warn!(error = %e, path = %self.path.display(), "could not delete a temporary file");
        }
    }
}

/// Deletes what a server that was stopped in the middle left behind. Call
/// it at the start, before any copy can come in.
pub fn clear_leftovers(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(data_dir.join(FOLDER)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .is_some_and(|n| n.starts_with("copy-") && n.ends_with(".part"));
        if ours && let Err(e) = std::fs::remove_file(entry.path()) {
            tracing::warn!(error = %e, path = %entry.path().display(), "could not delete a temporary file");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_file_given_up_while_it_opens_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let left = || std::fs::read_dir(dir.path().join(FOLDER)).map_or(0, |d| d.count());
        for turns in 0..100 {
            // Dropped after this many turns, as when an upload breaks off.
            tokio::select! {
                biased;
                _ = Incoming::create(dir.path()) => {}
                () = async {
                    for _ in 0..turns {
                        tokio::task::yield_now().await;
                    }
                } => {}
            }
        }
        for _ in 0..100 {
            if left() == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{} files left", left());
    }
}
