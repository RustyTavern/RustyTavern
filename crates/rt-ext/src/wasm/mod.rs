// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions that run in the server (EXT-02): WASM components in wasmtime,
//! against the interface in `sdk/server/wit`.
//!
//! - Every call gets a new instance, so a crash ends one call and nothing
//!   one user did stays in memory for the next.
//! - A call has limited time and memory. Its code gives way to the rest of
//!   the server every few milliseconds, and is dropped when its time is up,
//!   whether it computes or waits.
//! - What it can reach is in [`host`], where each function checks the grant.
//!   The system interface (WASI) that most languages need is there without
//!   files, variables or network.

mod host;

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use futures_util::future::BoxFuture;
use rt_store::server_extensions::{self as rows, Problem, ProblemKind};
use rt_store::{Store as Db, StoreError};
use serde_json::Value;
use tokio::sync::Semaphore;
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, Trap};

use crate::mcp::Endpoint;
use host::State;

wasmtime::component::bindgen!({
    path: "../../sdk/server/wit",
    imports: { default: async },
    exports: { default: async },
});

/// Memory of one call, in bytes.
pub const MAX_MEMORY: usize = 64 << 20;
/// Largest answer, in bytes.
pub const MAX_ANSWER_BYTES: usize = 1 << 20;
/// How often running code gives way.
const TICK: Duration = Duration::from_millis(10);

/// What a call is for, which decides how long it may take and what it
/// waits behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// A reply waits for it.
    Prompt,
    /// A page waits for it.
    Route,
    /// Nobody waits for it.
    Later,
}

impl For {
    pub fn limit(self) -> Duration {
        Duration::from_secs(match self {
            For::Prompt => 3,
            For::Route => 30,
            For::Later => 60,
        })
    }
}

/// One call of an extension.
#[derive(Debug, Clone)]
pub struct Call {
    pub user_id: i64,
    pub extension: String,
    /// What the user has to have granted for it.
    pub permission: &'static str,
    /// The event the extension sees.
    pub event: String,
    pub input: Value,
    /// The chat it is about, the only one the extension can read.
    pub chat_id: Option<i64>,
    pub what_for: For,
}

/// Why a call has no answer.
#[derive(Debug)]
pub enum Fault {
    /// The extension's fault. Kept for the settings page.
    Problem(Problem),
    /// Refused, or the database failed.
    Store(StoreError),
    /// Too many calls run already, or it is still being loaded.
    Busy,
}

impl From<StoreError> for Fault {
    fn from(e: StoreError) -> Fault {
        Fault::Store(e)
    }
}

/// What the runner asks the server for.
pub trait Outside: Send + Sync + 'static {
    /// A client that reaches only `url`, or why the server never contacts
    /// it. The caller has checked the user's grant.
    fn client(&self, user_id: i64, url: url::Url) -> BoxFuture<'_, Result<Endpoint, String>>;
    /// Wakes the user's event streams after a committed write.
    fn notify(&self, user_id: i64);
}

/// A component that is ready to start, and the hash of its file.
type Loaded = (String, ExtensionPre<State>);

/// Runs the server parts of all extensions.
pub struct Runner {
    engine: Engine,
    linker: Linker<State>,
    db: Db,
    outside: Arc<dyn Outside>,
    loaded: Mutex<HashMap<String, Loaded>>,
    /// One at a time: compiling uses every core.
    compiling: tokio::sync::Mutex<()>,
    ticker: Ticker,
    /// Separate, so that work nobody waits for never holds up a reply.
    prompt: Semaphore,
    route: Semaphore,
    later: Semaphore,
}

impl Runner {
    pub fn new(db: Db, outside: Arc<dyn Outside>) -> wasmtime::Result<Arc<Runner>> {
        let mut config = Config::new();
        config
            .wasm_component_model(true)
            .epoch_interruption(true)
            // Checks in the code instead of signal handlers, which would be
            // shared with the desktop's web view and Android's runtime.
            .signals_based_traps(false);
        let engine = Engine::new(&config)?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
        Extension::add_to_linker::<_, HasSelf<_>>(&mut linker, |s: &mut State| s)?;
        Ok(Arc::new(Runner {
            ticker: Ticker::start(&engine)?,
            engine,
            linker,
            db,
            outside,
            loaded: Mutex::default(),
            compiling: tokio::sync::Mutex::default(),
            prompt: Semaphore::new(4),
            route: Semaphore::new(4),
            later: Semaphore::new(2),
        }))
    }

    /// Compiles a component. The error is for the extension's author.
    fn compile(&self, wasm: &[u8]) -> Result<ExtensionPre<State>, String> {
        // `{:#}` has the cause, such as the import that is missing.
        let why = |e: wasmtime::Error| cut(&format!("{e:#}"), 500);
        // Checked first: with the text format off, the error for a text
        // file would not say so.
        if !wasm.starts_with(b"\0asm") {
            return Err("it is not a WASM file".into());
        }
        let component = Component::from_binary(&self.engine, wasm).map_err(why)?;
        let pre = self.linker.instantiate_pre(&component).map_err(why)?;
        ExtensionPre::new(pre).map_err(why)
    }

    /// Whether this server can run the file, before it is installed.
    pub async fn check(self: &Arc<Self>, wasm: Vec<u8>) -> Result<(), String> {
        let _one = self.compiling.lock().await;
        let runner = Arc::clone(self);
        tokio::task::spawn_blocking(move || runner.compile(&wasm).map(drop))
            .await
            .unwrap_or_else(|_| Err("the compiler failed on it".into()))
    }

    fn ready(&self, id: &str, hash: &str) -> Option<ExtensionPre<State>> {
        let loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        loaded
            .get(id)
            .filter(|(h, _)| h == hash)
            .map(|(_, pre)| pre.clone())
    }

    /// Compiles an extension's component unless that is done already.
    pub async fn load(self: &Arc<Self>, id: &str) -> Result<(), Fault> {
        let _one = self.compiling.lock().await;
        let name = id.to_string();
        let Some((hash, wasm)) = self.db.read(move |c| rows::code(c, &name)).await? else {
            let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
            loaded.remove(id);
            return Ok(());
        };
        if self.ready(id, &hash).is_some() {
            return Ok(());
        }
        let runner = Arc::clone(self);
        let compiled = tokio::task::spawn_blocking(move || runner.compile(&wasm))
            .await
            .unwrap_or_else(|_| Err("the compiler failed on it".into()));
        let pre =
            compiled.map_err(|why| Fault::Problem(problem(ProblemKind::Unusable, "load", why)))?;
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        loaded.insert(id.to_string(), (hash, pre));
        Ok(())
    }

    /// Runs one call and keeps for the settings page how it went.
    pub async fn run(self: &Arc<Self>, call: Call) -> Result<Value, Fault> {
        let (user_id, id, permission) = (call.user_id, call.extension.clone(), call.permission);
        let hash = self
            .db
            .read(move |c| {
                let e = rows::require(c, user_id, &id, permission)?;
                Ok(e.server_hash)
            })
            .await?;
        let Some(hash) = hash else {
            return Err(Fault::Store(StoreError::NotFound(format!(
                "A server part of {}",
                call.extension
            ))));
        };
        let (id, event) = (call.extension.clone(), call.event.clone());
        let result = self.answer(call, &hash).await;
        let found = match &result {
            Ok(_) => None,
            Err(Fault::Problem(p)) => Some(p.clone()),
            // Says nothing about the extension.
            Err(_) => return result,
        };
        if let Some(p) = &found {
            tracing::warn!(extension = %id, %event, kind = ?p.kind, detail = %p.detail, "extension failed");
            // Its words are the answer to the page that asked.
            if event == "route" && p.kind == ProblemKind::Said {
                return result;
            }
        }
        self.keep(user_id, id, hash, found).await;
        result
    }

    /// Saves how a call went, without a write when there is nothing to say.
    pub async fn keep(&self, user_id: i64, id: String, hash: String, found: Option<Problem>) {
        let fine = found.is_none();
        let name = id.clone();
        if fine {
            let quiet = self
                .db
                .read(move |c| rows::is_quiet(c, user_id, &name))
                .await;
            if matches!(quiet, Ok(true)) {
                return;
            }
        }
        let saved = self
            .db
            .write_housekeeping(rt_store::Durability::Normal, move |tx| {
                rows::report(tx, user_id, &id, Some(&hash), found.as_ref())
            })
            .await;
        match saved {
            Ok(true) => self.outside.notify(user_id),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "could not save how an extension's call went"),
        }
    }

    async fn answer(self: &Arc<Self>, call: Call, hash: &str) -> Result<Value, Fault> {
        let limit = call.what_for.limit();
        let slots = match call.what_for {
            For::Prompt => &self.prompt,
            For::Route => &self.route,
            For::Later => &self.later,
        };
        // Waiting for others is not the extension's fault, so it has a limit
        // of its own and leads to no problem.
        let slot = tokio::time::timeout(limit, slots.acquire());
        let Ok(Ok(_slot)) = slot.await else {
            return Err(Fault::Busy);
        };
        if self.ready(&call.extension, hash).is_none() {
            // In a task, so that it goes on when this call stops waiting.
            let (runner, id) = (Arc::clone(self), call.extension.clone());
            let load = tokio::spawn(async move { runner.load(&id).await });
            match tokio::time::timeout(limit, load).await {
                Ok(Ok(loaded)) => loaded?,
                _ => return Err(Fault::Busy),
            }
        }
        // An update came in between.
        let Some(pre) = self.ready(&call.extension, hash) else {
            return Err(Fault::Busy);
        };

        let event = call.event.clone();
        let input = call.input.to_string();
        let mut store = Store::new(&self.engine, State::new(self, call));
        store.limiter(|s| &mut s.limits);
        store.set_epoch_deadline(1);
        store.epoch_deadline_async_yield_and_update(1);
        let _ticks = self.ticker.run();
        let run = async {
            let instance = pre.instantiate_async(&mut store).await?;
            instance.call_handle(&mut store, &event, &input).await
        };
        let ended = tokio::time::timeout(limit, run).await;
        let state = store.data();
        let fault = |kind, detail: String| Err(Fault::Problem(problem(kind, &event, detail)));
        match ended {
            Err(_) => fault(ProblemKind::Timeout, format!("{} seconds", limit.as_secs())),
            Ok(Err(_)) if state.limits.reached => {
                fault(ProblemKind::Memory, format!("{} MB", MAX_MEMORY >> 20))
            }
            Ok(Err(e)) => fault(ProblemKind::Crashed, state.last_words(&trap(&e))),
            Ok(Ok(Err(said))) => fault(ProblemKind::Said, cut(&said.message, 500)),
            Ok(Ok(Ok(answer))) if answer.len() > MAX_ANSWER_BYTES => fault(
                ProblemKind::BadAnswer,
                format!("the answer is larger than {} MB", MAX_ANSWER_BYTES >> 20),
            ),
            Ok(Ok(Ok(answer))) => match serde_json::from_str(&answer) {
                Ok(v) => Ok(v),
                Err(e) => fault(
                    ProblemKind::BadAnswer,
                    format!("the answer is not JSON: {e}"),
                ),
            },
        }
    }
}

pub fn problem(kind: ProblemKind, event: &str, detail: String) -> Problem {
    Problem {
        kind,
        event: event.to_string(),
        detail,
        at: rt_store::now_secs(),
    }
}

fn trap(e: &wasmtime::Error) -> String {
    match e.downcast_ref::<Trap>() {
        Some(t) => t.to_string(),
        None => cut(&e.root_cause().to_string(), 500),
    }
}

/// At most `max` characters.
fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Moves the engine's clock on while something runs, which is what makes
/// running code give way. A thread and not a task: with every worker of the
/// server busy in extensions, a task would never get its turn.
struct Ticker(Arc<Ticks>);

#[derive(Default)]
struct Ticks {
    /// How many calls run; `None` once the runner is gone.
    running: Mutex<Option<usize>>,
    changed: Condvar,
}

impl Ticker {
    /// Fails when there is no thread for it: without the clock, code that
    /// never ends could not be stopped.
    fn start(engine: &Engine) -> std::io::Result<Ticker> {
        let ticks = Arc::new(Ticks {
            running: Mutex::new(Some(0)),
            changed: Condvar::new(),
        });
        let (seen, engine) = (Arc::clone(&ticks), engine.weak());
        std::thread::Builder::new()
            .name("ext-ticker".into())
            .spawn(move || {
                let mut running = seen.running.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    match *running {
                        None => return,
                        Some(0) => {
                            running = seen
                                .changed
                                .wait(running)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                        Some(_) => {
                            drop(running);
                            std::thread::sleep(TICK);
                            let Some(engine) = engine.upgrade() else {
                                return;
                            };
                            engine.increment_epoch();
                            running = seen.running.lock().unwrap_or_else(PoisonError::into_inner);
                        }
                    }
                }
            })?;
        Ok(Ticker(ticks))
    }

    fn run(&self) -> Running {
        self.0.add(1);
        Running(Arc::downgrade(&self.0))
    }
}

impl Ticks {
    fn add(&self, n: isize) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        *running = running.map(|r| r.saturating_add_signed(n));
        self.changed.notify_one();
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        *self
            .0
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.0.changed.notify_one();
    }
}

/// Keeps the clock going while a call runs.
struct Running(Weak<Ticks>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(t) = self.0.upgrade() {
            t.add(-1);
        }
    }
}
