// SPDX-License-Identifier: AGPL-3.0-or-later

//! MCP over a program's input and output: one JSON message a line.
//!
//! The program runs in its own process group (a job object on Windows), so
//! ending it also ends what it started, such as the server behind `npx`. It
//! ends when its [`Program`] is dropped, at any point.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use super::http::answers;
use super::protocol::{self as p, Era, Fault, Found, MAX_MESSAGE_BYTES};

/// How long to wait for a program to say it speaks the current protocol
/// before also trying the older one. Old programs may never answer.
const DISCOVER: Duration = Duration::from_secs(5);
/// How long a program gets to end by itself.
const GRACE: Duration = Duration::from_secs(2);
/// How much of what a program prints for people is kept.
const KEPT_STDERR: usize = 2048;

/// The variables of this process a program gets. The rest may hold secrets
/// that are not its business.
#[cfg(not(windows))]
const INHERITED: &[&str] = &[
    "HOME",
    "LANG",
    "LC_ALL",
    "LOGNAME",
    "PATH",
    "SHELL",
    "TERM",
    "TMPDIR",
    "TZ",
    "USER",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
];
#[cfg(windows)]
const INHERITED: &[&str] = &[
    "APPDATA",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// Who waits for which answer. `None` once the program has ended.
type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;

pub struct Program {
    lines: mpsc::Sender<String>,
    waiting: Waiting,
    next_id: AtomicU64,
    stderr: Arc<Mutex<Vec<u8>>>,
    era: Era,
    /// Dropping it ends the program.
    _running: oneshot::Sender<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a program and agrees on a protocol version with it.
pub async fn open(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Result<Program, Fault> {
    let mut program = start(command, args, env)?;
    match program.greet().await {
        Ok(era) => {
            program.era = era;
            Ok(program)
        }
        Err(e) => {
            // What it printed usually says what is wrong. Give the last
            // lines a moment to arrive.
            tokio::time::sleep(Duration::from_millis(50)).await;
            let said = lock(&program.stderr).clone();
            let said = String::from_utf8_lossy(&said).trim().to_string();
            Err(if said.is_empty() {
                e
            } else {
                Fault::Refused(format!("{}. It printed: {said}", e.text()))
            })
        }
    }
}

fn start(command: &str, args: &[String], env: &BTreeMap<String, String>) -> Result<Program, Fault> {
    let path = find(command);
    let mut wrap = CommandWrap::with_new(path, |c| {
        c.args(args)
            .env_clear()
            .envs(
                INHERITED
                    .iter()
                    .filter_map(|k| Some((*k, std::env::var_os(k)?))),
            )
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Not the server's own folder, where the data may be.
        if let Some(home) = std::env::home_dir().filter(|h| h.is_dir()) {
            c.current_dir(home);
        }
    });
    wrap.wrap(KillOnDrop);
    #[cfg(unix)]
    wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        wrap.wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW));
        wrap.wrap(process_wrap::tokio::JobObject);
    }
    let mut child = wrap.spawn().map_err(|e| {
        Fault::NotSent(if e.kind() == std::io::ErrorKind::NotFound {
            format!("there is no program {command:?} on the computer RustyTavern runs on")
        } else {
            format!("{command:?} could not be started ({e})")
        })
    })?;
    let (stdin, stdout, stderr) = (
        child.stdin().take(),
        child.stdout().take(),
        child.stderr().take(),
    );
    let (running, stopped) = oneshot::channel();
    // From here on the program ends with `running`, also when this future is
    // dropped half way.
    tokio::spawn(watch(child, stopped));

    let (lines, mut to_write) = mpsc::channel::<String>(32);
    // One task owns the input, so a call that is given up on never leaves
    // half a line behind.
    tokio::spawn(async move {
        let Some(mut stdin) = stdin else { return };
        while let Some(mut line) = to_write.recv().await {
            line.push('\n');
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                return;
            }
        }
    });
    let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
    let (w, back) = (waiting.clone(), lines.downgrade());
    tokio::spawn(async move {
        if let Some(out) = stdout {
            listen(out, &w, &back).await;
        }
        // Whoever still waits learns that no answer will come.
        lock(&w).take();
    });
    let kept = Arc::new(Mutex::new(Vec::new()));
    let k = kept.clone();
    tokio::spawn(async move {
        let Some(mut err) = stderr else { return };
        let mut buf = [0; 1024];
        while let Ok(n @ 1..) = err.read(&mut buf).await {
            let mut kept = lock(&k);
            kept.extend_from_slice(&buf[..n]);
            let extra = kept.len().saturating_sub(KEPT_STDERR);
            kept.drain(..extra);
        }
    });
    Ok(Program {
        lines,
        waiting,
        next_id: AtomicU64::new(1),
        stderr: kept,
        era: Era::Modern,
        _running: running,
    })
}

/// Waits until the program ends or is no longer wanted, and then makes sure
/// that nothing it started stays behind.
async fn watch(mut child: Box<dyn ChildWrapper>, stopped: oneshot::Receiver<()>) {
    let ended = tokio::select! {
        _ = child.wait() => true,
        // Its input is closed by now, which asks it to end.
        _ = stopped => tokio::time::timeout(GRACE, child.wait()).await.is_ok(),
    };
    // Also when it ended by itself: what it started may still run.
    match child.start_kill() {
        // Usually because there is nothing left.
        Err(_) if ended => return,
        Err(e) => tracing::warn!(error = %e, "could not end the program of an MCP server"),
        Ok(()) => {}
    }
    let _ = child.wait().await;
}

/// Hands each answer to whoever waits for it, until the output ends.
async fn listen(out: impl AsyncRead + Unpin, waiting: &Waiting, back: &mpsc::WeakSender<String>) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut limited = (&mut out).take(MAX_MESSAGE_BYTES as u64 + 1);
        match limited.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return,
            Ok(_) if line.len() > MAX_MESSAGE_BYTES => {
                tracing::warn!("an MCP server sent a message that is too large; ending it");
                return;
            }
            Ok(_) => {}
        }
        // Some programs print other text here although they must not.
        let Ok(m) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if let Some(method) = m.get("method").and_then(Value::as_str) {
            // Older servers may ask something themselves. They get an
            // answer, so they do not wait for one.
            if let Some(id) = m.get("id") {
                let answer = if method == "ping" {
                    json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": id,
                            "error": { "code": -32601, "message": "Method not found" } })
                };
                if let Some(back) = back.upgrade() {
                    // A program that does not read its input must not stop
                    // this loop.
                    let _ = back.try_send(answer.to_string());
                }
            }
            continue;
        }
        let Some(id) = m.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if answers(&m, id)
            && let Some(tx) = lock(waiting).as_mut().and_then(|w| w.remove(&id))
        {
            let _ = tx.send(m);
        }
    }
}

/// Forgets a request, and tells the program when nobody waits any more.
struct Pending<'a> {
    program: &'a Program,
    id: u64,
    cancel: bool,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let open = lock(&self.program.waiting)
            .as_mut()
            .is_some_and(|w| w.remove(&self.id).is_some());
        if open && self.cancel {
            let m = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
                            "params": { "requestId": self.id } });
            let _ = self.program.lines.try_send(m.to_string());
        }
    }
}

const ENDED: &str = "the program ended";

impl Program {
    pub fn ended(&self) -> bool {
        lock(&self.waiting).is_none()
    }

    async fn greet(&self) -> Result<Era, Fault> {
        let legacy = Era::Legacy(p::LEGACY[0].into());
        let discover = self.ask("server/discover", Map::new(), &Era::Modern, false);
        tokio::pin!(discover);
        let mut found = tokio::time::timeout(DISCOVER, &mut discover).await.ok();
        if found.is_none() {
            // Old and silent, or slow to start (`npx` downloads first). Ask
            // the old way too and see which one is answered.
            let init = self.ask("initialize", p::initialize_params(), &legacy, false);
            tokio::pin!(init);
            tokio::select! {
                a = &mut discover => found = Some(a),
                a = &mut init => return self.settle_legacy(a?).await,
            }
            if !matches!(&found, Some(Ok(a)) if p::discovered(a) != Found::Legacy) {
                return self.settle_legacy(init.await?).await;
            }
        }
        match p::discovered(&found.unwrap_or_else(|| Err(Fault::Lost(ENDED.into())))?) {
            Found::Modern => Ok(Era::Modern),
            Found::Neither(v) => Err(Fault::Refused(format!(
                "it speaks versions of the protocol RustyTavern does not know: {}",
                p::cut(&v.join(", "), 200)
            ))),
            Found::Legacy => {
                let a = self
                    .ask("initialize", p::initialize_params(), &legacy, false)
                    .await?;
                self.settle_legacy(a).await
            }
        }
    }

    async fn settle_legacy(&self, answer: Value) -> Result<Era, Fault> {
        let era = p::initialized(&p::result_of(answer)?)?;
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        self.lines
            .send(ready.to_string())
            .await
            .map_err(|_| Fault::Lost(ENDED.into()))?;
        Ok(era)
    }

    /// Sends a request and waits for the whole answer.
    async fn ask(
        &self,
        method: &str,
        params: Map<String, Value>,
        era: &Era,
        cancel: bool,
    ) -> Result<Value, Fault> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        match lock(&self.waiting).as_mut() {
            Some(w) => w.insert(id, tx),
            None => return Err(Fault::NotSent(ENDED.into())),
        };
        let _pending = Pending {
            program: self,
            id,
            cancel,
        };
        let line = p::request(id, method, params, era).to_string();
        self.lines
            .send(line)
            .await
            .map_err(|_| Fault::NotSent(ENDED.into()))?;
        rx.await.map_err(|_| Fault::Lost(ENDED.into()))
    }

    pub async fn request(&self, method: &str, params: Map<String, Value>) -> Result<Value, Fault> {
        p::result_of(self.ask(method, params, &self.era, true).await?)
    }
}

/// Windows only finds `.exe` files by their bare name, while `npx` and `uvx`
/// are often scripts.
fn find(command: &str) -> PathBuf {
    if cfg!(windows) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        if let Some(found) = search(command, std::env::split_paths(&path)) {
            return found;
        }
    }
    command.into()
}

fn search(command: &str, folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let name = Path::new(command);
    if name.components().count() != 1 || name.extension().is_some() {
        return None;
    }
    folders
        .filter(|f| f.is_absolute())
        .flat_map(|f| {
            ["exe", "cmd", "bat"].map(|ext| {
                let mut file: OsString = command.into();
                file.push(".");
                file.push(ext);
                f.join(file)
            })
        })
        .find(|f| f.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_found_by_their_bare_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        std::fs::write(folder.join("npx.cmd"), "").unwrap();
        let look = |c: &str| search(c, [PathBuf::from("."), folder.clone()].into_iter());
        assert_eq!(look("npx"), Some(folder.join("npx.cmd")));
        assert_eq!(look("uvx"), None);
        assert_eq!(look("npx.cmd"), None);
        assert_eq!(look("bin/npx"), None);
    }
}
