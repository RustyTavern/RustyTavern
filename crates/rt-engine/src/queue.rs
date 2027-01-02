// SPDX-License-Identifier: AGPL-3.0-or-later

//! The queue (GEN-01, GEN-12, SYS-03). Jobs live in the `generations`
//! table, so the queue survives restarts. It wakes when a job is queued or
//! finishes, starts queued jobs while each connection is under its limit,
//! and runs each one in its own task. A KoboldCpp has one model at a time, so
//! everything on its address shares one line (#1197). A llama.cpp router has a
//! line for each model (#1198).

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use rt_gen::Caps;
use rt_store::connections::{self, ConnectionView};
use rt_store::generations::{self as gens, GenKind, Progress};
use rt_store::rusqlite::Transaction;
use rt_store::{Durability, model_loads};
use serde_json::Value;
use tokio::sync::{Notify, watch};

use crate::run::{Ending, run};
use crate::{Engine, Result};

/// The engine checks the queue at least this often, in case a wake-up was
/// missed.
const POLL: Duration = Duration::from_secs(15);
/// The longest wait before another try with a job that the store refused.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How often in a row the store may refuse to start one job while it takes
/// other writes. After that the job is at fault, not the store.
const START_TRIES: u32 = 3;
/// How long a model may take to load.
const LOAD_LIMIT: Duration = Duration::from_secs(600);

/// What jobs take turns for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Line {
    Connection(i64),
    /// A KoboldCpp, whichever users and connections use it.
    Address(String),
    /// A model of a llama.cpp router, whichever users and connections use it:
    /// the address and the model's name.
    Model(String, String),
}

impl Line {
    fn of(id: i64, c: Option<&ConnectionView>) -> Line {
        match c {
            Some(c) if c.kind == "koboldcpp" => Line::Address(model_loads::address(&c.base_url)),
            Some(c) => match c.router_model() {
                Some(m) => Line::Model(model_loads::address(&c.base_url), m.to_string()),
                None => Line::Connection(id),
            },
            None => Line::Connection(id),
        }
    }

    /// Whether both are models of one router, and not the same one.
    fn beside(&self, other: &Line) -> bool {
        match (self, other) {
            (Line::Model(a, m), Line::Model(b, n)) => a == b && m != n,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Queue {
    wake: Notify,
    running: Mutex<HashMap<i64, Running>>,
    /// Follows whether `running` is empty.
    busy: watch::Sender<bool>,
    /// Jobs that are over but could not be ended in the store, so they are
    /// still `queued` or `running` there. They are never run again, only
    /// ended, with a longer wait after each try (#1028). A restart recovers
    /// them like any other job.
    unended: Mutex<HashMap<i64, Unended>>,
    /// Queued jobs that the store refused to start. They keep their place
    /// and are tried again, with a longer wait after each try.
    unstarted: Mutex<HashMap<i64, Unstarted>>,
    /// What the models of routers can do, as the last job found it. Only a
    /// loaded model tells, and a connection that has not used it does not know.
    known: Mutex<HashMap<Line, Caps>>,
    /// Instead of [`LOAD_LIMIT`].
    load_limit: Mutex<Option<Duration>>,
}

struct Unstarted {
    next: Instant,
    /// How long it waits for `next`.
    wait: Duration,
    /// How often in a row it was refused while the store took other writes.
    refused: u32,
}

fn longer(wait: Option<Duration>) -> Duration {
    wait.map_or(POLL, |w| (w * 2).min(LONGEST_WAIT))
}

struct Unended {
    user_id: i64,
    next: Instant,
    /// How long it waits for `next`.
    wait: Duration,
    /// How it ended, with the text that is not in the store yet.
    ending: Ending,
}

struct Running {
    line: Line,
    /// The file KoboldCpp has to load for it.
    load: Option<String>,
    /// Its model is loaded. Until then no other job starts on its line.
    ready: bool,
    priority: i64,
    /// Summary jobs and background text jobs step aside: their text is not
    /// in the chat, so starting over loses nothing the user sees.
    yields: bool,
    stop: watch::Sender<Stop>,
    /// What the job waits for while it writes nothing.
    progress: Option<Progress>,
}

/// Why a running job is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    No,
    /// The user stopped it.
    Cancel,
    /// A higher priority job needs its connection: it goes back in the
    /// queue and starts over later.
    Yield,
}

impl Queue {
    /// How long a model may take to load, for tests.
    pub fn set_load_limit(&self, limit: Duration) {
        *self.load_limit.lock().unwrap() = Some(limit);
    }

    pub(crate) fn load_limit(&self) -> Duration {
        self.load_limit.lock().unwrap().unwrap_or(LOAD_LIMIT)
    }

    /// The model of a job is loaded, so jobs that need the same one may run
    /// beside it.
    pub(crate) fn ready(&self, id: i64) {
        if let Some(r) = self.running.lock().unwrap().get_mut(&id) {
            r.ready = true;
            r.progress = None;
        }
        self.wake();
    }

    /// Whether a job still belongs in the line it was started from. Its
    /// connection can get another address or kind meanwhile.
    pub(crate) fn in_line(&self, id: i64, c: &ConnectionView) -> bool {
        let running = self.running.lock().unwrap();
        (running.get(&id)).is_none_or(|r| r.line == Line::of(c.id, Some(c)))
    }

    /// Whether a job runs alone on its line. If not, one that yields is asked
    /// to make room. No other starts meanwhile, because this one is not
    /// ready.
    pub(crate) fn alone(&self, id: i64, priority: i64) -> bool {
        let line = {
            let running = self.running.lock().unwrap();
            let Some(line) = running.get(&id).map(|r| r.line.clone()) else {
                return true;
            };
            if running.values().filter(|r| r.line == line).count() <= 1 {
                return true;
            }
            line
        };
        self.make_room(&line, priority);
        false
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Signals a running job to stop. False if it is not running here.
    pub fn cancel(&self, id: i64) -> bool {
        match self.running.lock().unwrap().get(&id) {
            Some(r) => {
                // Kept even when `run` is over and nobody listens any more:
                // `let_go` reads it.
                r.stop.send_replace(Stop::Cancel);
                true
            }
            None => false,
        }
    }

    /// Stops a job as the store has it: a waiting one is ended, a running
    /// one gets the signal. Call it in a write. The queue holds a job from
    /// before the write that starts it until after the last one of its run,
    /// so no job can start or go back in the queue in between, and a running
    /// one that it does not hold is ended here: no task would do it.
    ///
    /// A part of a catch-up summary may have ended and queued the next part
    /// after the user pressed Stop, so the stop goes to that one (#916).
    /// Returns the job it went to.
    pub fn cancel_stored(
        &self,
        tx: &Transaction<'_>,
        user_id: i64,
        id: i64,
    ) -> rt_store::Result<i64> {
        let id = gens::catch_up_successor(tx, user_id, id)?.unwrap_or(id);
        if !gens::cancel_queued(tx, id)? && !self.cancel(id) {
            self.end_stopped(tx, user_id, id)?;
        }
        Ok(id)
    }

    /// Ends a stopped job that no task runs, with all the text it wrote.
    fn end_stopped(&self, tx: &Transaction<'_>, user_id: i64, id: i64) -> rt_store::Result<()> {
        let kept = self
            .unended
            .lock()
            .unwrap()
            .get(&id)
            .map(|u| &u.ending)
            .cloned();
        let ending = kept.unwrap_or_else(Ending::broke);
        ending.stopped().save(tx, user_id, id)
    }

    /// Keeps a job that could not be ended, to try again later. Call it
    /// while the queue holds the job, or it could be started again first.
    pub(crate) fn could_not_end(&self, id: i64, user_id: i64, ending: Ending) {
        let mut unended = self.unended.lock().unwrap();
        let wait = longer(unended.get(&id).map(|u| u.wait));
        let next = Instant::now() + wait;
        unended.insert(
            id,
            Unended {
                user_id,
                next,
                wait,
                ending,
            },
        );
    }

    /// Keeps a job that the store refused to start, to try again later.
    /// `job_at_fault` when the store takes other writes. False when it was
    /// refused too often like that. Call it while the queue holds the job.
    pub(crate) fn could_not_start(&self, id: i64, job_at_fault: bool) -> bool {
        let mut unstarted = self.unstarted.lock().unwrap();
        let before = unstarted.get(&id);
        let refused = match before {
            _ if !job_at_fault => 0,
            Some(u) => u.refused + 1,
            None => 1,
        };
        let wait = longer(before.map(|u| u.wait));
        let next = Instant::now() + wait;
        unstarted.insert(
            id,
            Unstarted {
                next,
                wait,
                refused,
            },
        );
        refused < START_TRIES
    }

    /// Forgets that a job could not start. True if it could not.
    pub(crate) fn forget_unstarted(&self, id: i64) -> bool {
        self.unstarted.lock().unwrap().remove(&id).is_some()
    }

    /// Whether a job runs here and was not asked to stop. The store calls it
    /// `queued` until its prompt is built and its model is loaded.
    pub fn started(&self, id: i64) -> bool {
        let running = self.running.lock().unwrap();
        (running.get(&id)).is_some_and(|r| *r.stop.borrow() == Stop::No)
    }

    /// Where a running job stands at the service that will write it, when
    /// the service says so.
    pub fn progress(&self, id: i64) -> Option<Progress> {
        self.running.lock().unwrap().get(&id)?.progress.clone()
    }

    /// Keeps where a job stands. True if that changed.
    pub(crate) fn set_progress(&self, id: i64, p: Progress) -> bool {
        self.keep_progress(id, Some(p))
    }

    /// The same, `None` when it waits for nothing any more.
    pub(crate) fn keep_progress(&self, id: i64, p: Option<Progress>) -> bool {
        match self.running.lock().unwrap().get_mut(&id) {
            Some(r) => std::mem::replace(&mut r.progress, p.clone()) != p,
            None => false,
        }
    }

    /// True while any generation runs here; background jobs wait for it.
    pub fn busy(&self) -> bool {
        !self.running.lock().unwrap().is_empty()
    }

    /// Follows [`Queue::busy`].
    pub fn watch_busy(&self) -> watch::Receiver<bool> {
        self.busy.subscribe()
    }

    // Both publish under the lock, so the last value sent is the true one.
    fn began(&self, id: i64, job: Running) {
        let mut running = self.running.lock().unwrap();
        running.insert(id, job);
        self.busy.send_replace(true);
    }

    /// Forgets a job whose run is over. Unless `even_stopped`, one that was
    /// asked to stop is kept and this is false.
    fn ended(&self, id: i64, even_stopped: bool) -> bool {
        let mut running = self.running.lock().unwrap();
        let stopped = |r: &Running| *r.stop.borrow() == Stop::Cancel;
        if !even_stopped && running.get(&id).is_some_and(stopped) {
            return false;
        }
        running.remove(&id);
        self.busy.send_replace(!running.is_empty());
        true
    }

    /// Asks one running job on the line with a lower priority than
    /// `priority` to make room. True if one was asked.
    fn make_room(&self, line: &Line, priority: i64) -> bool {
        let running = self.running.lock().unwrap();
        let lowest = running
            .values()
            .filter(|r| {
                r.yields && r.line == *line && r.priority < priority && *r.stop.borrow() == Stop::No
            })
            .min_by_key(|r| r.priority);
        match lowest {
            Some(r) => {
                let _ = r.stop.send(Stop::Yield);
                true
            }
            None => false,
        }
    }

    /// The line of a running job.
    pub(crate) fn line(&self, id: i64) -> Option<Line> {
        (self.running.lock().unwrap().get(&id)).map(|r| r.line.clone())
    }

    /// Keeps what a model of a router can do; `None` when that is not known.
    pub(crate) fn learn(&self, model: Line, caps: Option<Caps>) {
        let mut known = self.known.lock().unwrap();
        match caps {
            Some(caps) => known.insert(model, caps),
            None => known.remove(&model),
        };
    }

    /// What the last job found out about the model that this one needs.
    pub(crate) fn known(&self, id: i64) -> Option<Caps> {
        let line = self.line(id)?;
        self.known.lock().unwrap().get(&line).cloned()
    }

    /// Forgets what the models of the router at `base_url` can do, so that the
    /// next job for each asks. For a check by the user.
    pub fn forget_models(&self, base_url: &str) {
        let address = model_loads::address(base_url);
        let there = |l: &Line| matches!(l, Line::Model(at, _) if *at == address);
        self.known.lock().unwrap().retain(|l, _| !there(l));
    }

    /// Asks jobs with a lower priority that use other models of the same
    /// router to step aside. One that writes may go on when the model of this
    /// job is `loaded`. One that still waits for its model may not: the router
    /// could unload this one for it.
    pub(crate) fn go_before(&self, id: i64, loaded: bool) {
        let running = self.running.lock().unwrap();
        let Some(me) = running.get(&id) else {
            return;
        };
        for r in running.values() {
            let waits = !r.ready || r.progress.as_ref().is_some_and(|p| p.loading.is_some());
            if r.yields
                && r.priority < me.priority
                && r.line.beside(&me.line)
                && (waits || !loaded)
                && *r.stop.borrow() == Stop::No
            {
                let _ = r.stop.send(Stop::Yield);
            }
        }
    }

    /// Whether a job with a higher priority uses another model of the same
    /// router.
    fn goes_first(&self, line: &Line, priority: i64) -> bool {
        let running = self.running.lock().unwrap();
        (running.values()).any(|r| r.priority > priority && r.line.beside(line))
    }

    /// Whether a job that needs `load` can start now: there is room for one
    /// more, and it needs no other model than those that run.
    fn has_room(&self, line: &Line, load: Option<&str>, limit: usize) -> bool {
        let running = self.running.lock().unwrap();
        let on: Vec<&Running> = running.values().filter(|r| r.line == *line).collect();
        on.len() < limit && on.iter().all(|r| r.ready && r.load.as_deref() == load)
    }
}

/// Lets go of a job whose run is over. A stop that came too late for the run
/// was told a task would act on it, but the job may wait for an answer, be
/// queued again or have handed over to the next part of a catch-up, so it is
/// acted on here. That happens before the queue forgets the job, or it could
/// be started again first.
async fn let_go(engine: &Engine, user_id: i64, id: i64) {
    if !engine.queue.ended(id, false) {
        // In case the write below fails too.
        if engine.queue.forget_unstarted(id) {
            let ending = Ending::broke().stopped();
            engine.queue.could_not_end(id, user_id, ending);
        }
        if let Some(u) = engine.queue.unended.lock().unwrap().get_mut(&id) {
            u.ending = u.ending.stopped();
        }
        let queue = engine.queue.clone();
        let stopped = engine
            .store
            .write(Durability::Full, move |tx| {
                // The run is over, so nobody is left to hear the signal.
                if queue.cancel_stored(tx, user_id, id)? == id {
                    queue.end_stopped(tx, user_id, id)?;
                }
                Ok(())
            })
            .await;
        if let Err(e) = stopped {
            tracing::error!(error = %e, id, "could not cancel the job");
        }
        engine.queue.ended(id, true);
    }
}

/// The words of a panic, for the log.
fn what(panic: &(dyn Any + Send)) -> &str {
    let owned = panic.downcast_ref::<String>().map(String::as_str);
    owned
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic")
}

/// Recovers from the last run, then runs the queue until the process ends.
pub fn spawn(engine: Engine) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        match engine
            .store
            .write(Durability::Full, |tx| gens::recover(tx))
            .await
        {
            Ok(users) => {
                if !users.is_empty() {
                    tracing::info!(
                        users = users.len(),
                        "marked interrupted replies after restart"
                    );
                }
                for u in users {
                    engine.host.notify(u);
                }
            }
            Err(e) => tracing::error!(error = %e, "could not recover generations"),
        }
        loop {
            if let Err(e) = dispatch(&engine).await {
                tracing::warn!(error = %e, "generation queue pass failed");
            }
            tokio::select! {
                _ = engine.queue.wake.notified() => {}
                _ = tokio::time::sleep(POLL) => {}
            }
        }
    })
}

/// Tries again to end the jobs whose wait is over.
async fn end_unended(engine: &Engine) {
    let now = Instant::now();
    let due: Vec<(i64, i64, Ending)> = {
        let unended = engine.queue.unended.lock().unwrap();
        let due = unended.iter().filter(|(_, u)| u.next <= now);
        due.map(|(id, u)| (*id, u.user_id, u.ending.clone()))
            .collect()
    };
    for (id, user, ending) in due {
        if crate::run::finish(engine, user, id, ending).await {
            engine.queue.unended.lock().unwrap().remove(&id);
            engine.host.notify(user);
            engine.host.replied();
        }
    }
}

async fn dispatch(engine: &Engine) -> Result<()> {
    end_unended(engine).await;
    let queued = engine.store.read(gens::queued).await?;
    // Some were stopped while they waited.
    let still = |id: &i64| queued.iter().any(|g| g.id == *id);
    (engine.queue.unstarted.lock().unwrap()).retain(|id, _| still(id));
    let mut limits: HashMap<i64, (Line, usize)> = HashMap::new();
    // Lines where a job waits for room. Nothing behind it may take that.
    let mut full: HashSet<Line> = HashSet::new();
    for g in queued {
        let (line, limit) = match limits.get(&g.connection_id) {
            Some(l) => l.clone(),
            None => {
                let (uid, cid) = (g.user_id, g.connection_id);
                let c = (engine
                    .store
                    .read(move |c| connections::get(c, uid, cid))
                    .await)
                    .ok();
                let limit = (c.as_ref())
                    .and_then(|c| c.caps.get("parallel").and_then(Value::as_u64))
                    .unwrap_or(1)
                    .max(1) as usize;
                let l = (Line::of(cid, c.as_ref()), limit);
                limits.insert(cid, l.clone());
                l
            }
        };
        // A job still starting is queued in the database but already ours.
        if engine.queue.running.lock().unwrap().contains_key(&g.id) {
            continue;
        }
        if engine.queue.unended.lock().unwrap().contains_key(&g.id) {
            continue;
        }
        let waits = |u: &Unstarted| u.next > Instant::now();
        if (engine.queue.unstarted.lock().unwrap().get(&g.id)).is_some_and(waits) {
            continue;
        }
        let known = engine.queue.known.lock().unwrap();
        let limit = (known.get(&line)).map_or(limit, |c| c.parallel.max(1) as usize);
        drop(known);
        let yields = match g.kind {
            GenKind::Summary => true,
            // Someone waits for the others.
            GenKind::Text => g.priority <= gens::BACKGROUND_PRIORITY,
            _ => false,
        };
        if yields && engine.queue.goes_first(&line, g.priority) {
            continue;
        }
        let load = g.load_model().map(str::to_string);
        if full.contains(&line) || !engine.queue.has_room(&line, load.as_deref(), limit) {
            // A reply never waits behind background work (core rule 11):
            // a lower priority job on this line steps aside.
            engine.queue.make_room(&line, g.priority);
            full.insert(line);
            continue;
        }
        let (tx, rx) = watch::channel(Stop::No);
        engine.queue.began(
            g.id,
            Running {
                ready: matches!(line, Line::Connection(_)),
                line,
                load,
                priority: g.priority,
                yields,
                stop: tx,
                progress: None,
            },
        );
        let st = engine.clone();
        tokio::spawn(async move {
            let (id, user) = (g.id, g.user_id);
            let replied_in = g.chat_id.filter(|_| g.kind.is_reply());
            // A reply that ended during an update is still to be read.
            let update = (g.owner == gens::OWNER_TRACKER).then_some(g.id);
            let tracked_in = replied_in.or(g.chat_id.filter(|_| update.is_some()));
            // Unwinding past here would leave the job in the queue's hands
            // for good, and its connection with it (#610).
            let ran = AssertUnwindSafe(run(&st, g, rx)).catch_unwind().await;
            if let Err(panic) = ran {
                tracing::error!(id, panic = what(&*panic), "a job panicked");
                crate::run::give_up(&st, user, id).await;
            }
            let_go(&st, user, id).await;
            st.host.notify(user);
            st.queue.wake();
            // New messages may make the chat's summary due (MEM-03).
            if let Some(chat) = replied_in {
                st.host.replied();
                crate::summary::auto_chat(&st, user, chat).await;
            }
            if let Some(chat) = tracked_in {
                crate::trackers::auto_chat(&st, user, chat, update).await;
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod catch_up_tests;
#[cfg(test)]
mod failed_write_tests;
#[cfg(test)]
mod panic_tests;
#[cfg(test)]
mod private_memory_tests;
#[cfg(test)]
mod private_tests;

#[cfg(test)]
mod tests {
    use futures_util::future::BoxFuture;
    use rt_gen::Target;
    use rt_store::Store;
    use rt_store::connections::{ConnectionView, NewConnection};
    use rt_store::users::{self, Role, User};
    use serde_json::json;

    use super::*;
    use crate::tools::{Offer, ToolOutcome, ToolUse, Tools};
    use crate::{ExtensionText, Host, PromptAsk};

    /// Nothing runs in these tests, so nothing is asked of the server.
    pub(super) struct NoServer;

    impl Host for NoServer {
        fn target<'a>(
            &'a self,
            _: &'a User,
            _: &'a ConnectionView,
        ) -> BoxFuture<'a, Result<Target>> {
            unreachable!()
        }
        fn notify(&self, _: i64) {}
        fn before_prompt(&self, _: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>> {
            unreachable!()
        }
        fn replied(&self) {}
    }

    impl Tools for NoServer {
        fn offered(&self, _: i64, _: i64) -> BoxFuture<'_, Result<Vec<Offer>>> {
            unreachable!()
        }
        fn call(&self, _: ToolUse) -> BoxFuture<'_, ToolOutcome> {
            unreachable!()
        }
    }

    /// An engine that holds one job whose run left it in the status `left`
    /// and is over, but which the queue has not let go of yet.
    pub(super) async fn just_ran(left: &'static str) -> (tempfile::TempDir, Engine, i64, i64) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (user, connection, id) = store
            .write(Durability::Full, move |tx| {
                let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
                let new = NewConnection {
                    name: "Test",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:1",
                    caps: &json!({}),
                };
                let connection = connections::create(tx, user, &new)?.id;
                let job = serde_json::from_value(json!({
                    "label": "Review",
                    "messages": [{"role": "user", "content": "Name three flaws."}],
                    "connection_id": connection,
                    "background": true,
                }))
                .unwrap();
                let id = crate::text::queue(tx, user, "core:test", &job)?.id;
                assert!(gens::start(tx, id, None, None)?);
                if left == "queued" {
                    assert!(gens::requeue(tx, id)?);
                } else {
                    tx.execute(
                        "UPDATE generations SET status = ?2 WHERE id = ?1",
                        rt_store::rusqlite::params![id, left],
                    )?;
                }
                Ok((user, connection, id))
            })
            .await
            .unwrap();
        let server = std::sync::Arc::new(NoServer);
        let engine = Engine::new(store, Default::default(), server.clone(), server);
        // `run` drops the receiver when it returns.
        let (stop, _) = watch::channel(Stop::No);
        engine.queue.began(
            id,
            Running {
                line: Line::Connection(connection),
                load: None,
                ready: true,
                priority: gens::BACKGROUND_PRIORITY,
                yields: true,
                stop,
                progress: None,
            },
        );
        (dir, engine, user, id)
    }

    pub(super) async fn status(engine: &Engine, user: i64, id: i64) -> String {
        let job = engine.store.read(move |c| gens::get(c, user, id)).await;
        job.unwrap().status
    }

    /// The store still calls a job `queued` while its prompt is built (#714).
    #[tokio::test]
    async fn a_job_counts_as_started_until_it_makes_room_or_ends() {
        let (_dir, engine, user, id) = just_ran("queued").await;
        assert!(engine.queue.started(id));
        assert!(!engine.queue.started(id + 1), "a job the queue never had");
        let line = engine.queue.line(id).unwrap();
        // The test helper's receiver is gone, and a stop needs one.
        let _hears = engine.queue.running.lock().unwrap()[&id].stop.subscribe();
        assert!(engine.queue.make_room(&line, 0));
        assert!(!engine.queue.started(id), "it goes back to the queue");
        let_go(&engine, user, id).await;
        assert!(!engine.queue.started(id));
    }

    #[tokio::test]
    async fn a_stop_after_the_run_ends_a_job_that_is_not_over() {
        for left in ["waiting", "queued"] {
            let (_dir, engine, user, id) = just_ran(left).await;
            assert!(engine.queue.cancel(id));
            let_go(&engine, user, id).await;
            assert_eq!(status(&engine, user, id).await, "cancelled", "{left}");
            assert!(!engine.queue.busy());
        }
    }

    #[tokio::test]
    async fn a_job_nobody_stopped_stays_as_its_run_left_it() {
        for left in ["waiting", "queued"] {
            let (_dir, engine, user, id) = just_ran(left).await;
            let_go(&engine, user, id).await;
            assert_eq!(status(&engine, user, id).await, left);
            assert!(!engine.queue.busy());
        }
    }

    /// The engine did not hold the job when it was asked to stop it, and the
    /// queue started it before the stop reached the store (#914).
    #[tokio::test]
    async fn a_stop_reaches_a_job_that_started_meanwhile() {
        for then in ["running", "queued", "waiting"] {
            let (_dir, engine, user, id) = just_ran("queued").await;
            let queue = engine.queue.clone();
            let stopped = move |tx: &Transaction<'_>| {
                assert!(gens::start(tx, id, None, None)?);
                queue.cancel_stored(tx, user, id)?;
                // The run may leave it like this before it sees the stop.
                tx.execute(
                    "UPDATE generations SET status = ?2 WHERE id = ?1",
                    rt_store::rusqlite::params![id, then],
                )?;
                Ok(())
            };
            let store = &engine.store;
            store.write(Durability::Full, stopped).await.unwrap();
            let signal = *engine.queue.running.lock().unwrap()[&id].stop.borrow();
            assert_eq!(signal, Stop::Cancel, "{then}");
            if then != "running" {
                let_go(&engine, user, id).await;
                assert_eq!(status(&engine, user, id).await, "cancelled", "{then}");
            }
        }
    }

    /// Otherwise a job back in the queue could start again before the stop
    /// is stored, and a running job is not ended there.
    #[tokio::test]
    async fn a_stopped_job_is_held_until_the_stop_is_stored() {
        let (_dir, engine, user, id) = just_ran("queued").await;
        // The store has one writer, so this holds back the write in `let_go`.
        let (began, started) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let store = engine.store.clone();
        let held = tokio::spawn(async move {
            let wait = move |_: &rt_store::rusqlite::Transaction<'_>| {
                let _ = began.send(());
                let _ = released.recv();
                Ok(())
            };
            store.write(Durability::Normal, wait).await
        });
        started.await.unwrap();

        assert!(engine.queue.cancel(id));
        let going = let_go(&engine, user, id);
        tokio::pin!(going);
        tokio::select! {
            biased;
            () = &mut going => panic!("it did not wait for the write"),
            () = std::future::ready(()) => {}
        }
        assert!(engine.queue.busy());

        release.send(()).unwrap();
        going.await;
        held.await.unwrap().unwrap();
        assert!(!engine.queue.busy());
        assert_eq!(status(&engine, user, id).await, "cancelled");
    }
}
