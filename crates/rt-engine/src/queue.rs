// SPDX-License-Identifier: AGPL-3.0-or-later

//! The queue (GEN-01, GEN-12, SYS-03). Jobs live in the `generations`
//! table, so the queue survives restarts. It wakes when a job is queued or
//! finishes, starts queued jobs while each connection is under its limit,
//! and runs each one in its own task.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use rt_store::generations::{self as gens, GenKind, Progress};
use rt_store::{Durability, connections};
use serde_json::Value;
use tokio::sync::{Notify, watch};

use crate::run::run;
use crate::{Engine, Result};

/// The engine checks the queue at least this often, in case a wake-up was
/// missed.
const POLL: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Queue {
    wake: Notify,
    running: Mutex<HashMap<i64, Running>>,
    /// Follows whether `running` is empty.
    busy: watch::Sender<bool>,
}

struct Running {
    connection_id: i64,
    priority: i64,
    /// Summary jobs and background text jobs step aside: their text is not
    /// in the chat, so starting over loses nothing the user sees.
    yields: bool,
    stop: watch::Sender<Stop>,
    /// Where the job stands at a service that queues it.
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
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Signals a running job to stop. False if it is not running here.
    pub fn cancel(&self, id: i64) -> bool {
        match self.running.lock().unwrap().get(&id) {
            Some(r) => {
                let _ = r.stop.send(Stop::Cancel);
                true
            }
            None => false,
        }
    }

    /// Where a running job stands at the service that will write it, when
    /// the service says so.
    pub fn progress(&self, id: i64) -> Option<Progress> {
        self.running.lock().unwrap().get(&id)?.progress
    }

    /// Keeps where a job stands. True if that changed.
    pub(crate) fn set_progress(&self, id: i64, p: Progress) -> bool {
        match self.running.lock().unwrap().get_mut(&id) {
            Some(r) => r.progress.replace(p) != Some(p),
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

    fn ended(&self, id: i64) -> Option<Running> {
        let mut running = self.running.lock().unwrap();
        let ran = running.remove(&id);
        self.busy.send_replace(!running.is_empty());
        ran
    }

    /// Asks one running job on the connection with a lower priority than
    /// `priority` to make room. True if one was asked.
    fn make_room(&self, connection_id: i64, priority: i64) -> bool {
        let running = self.running.lock().unwrap();
        let lowest = running
            .values()
            .filter(|r| {
                r.yields
                    && r.connection_id == connection_id
                    && r.priority < priority
                    && *r.stop.borrow() == Stop::No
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

    fn running_on(&self, connection_id: i64) -> usize {
        self.running
            .lock()
            .unwrap()
            .values()
            .filter(|r| r.connection_id == connection_id)
            .count()
    }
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

async fn dispatch(engine: &Engine) -> Result<()> {
    let queued = engine.store.read(gens::queued).await?;
    let mut limits: HashMap<i64, usize> = HashMap::new();
    for g in queued {
        let limit = match limits.get(&g.connection_id) {
            Some(l) => *l,
            None => {
                let (uid, cid) = (g.user_id, g.connection_id);
                let l = engine
                    .store
                    .read(move |c| connections::get(c, uid, cid))
                    .await
                    .ok()
                    .and_then(|c| c.caps.get("parallel").and_then(Value::as_u64))
                    .unwrap_or(1)
                    .max(1) as usize;
                limits.insert(cid, l);
                l
            }
        };
        // A job still starting is queued in the database but already ours.
        if engine.queue.running.lock().unwrap().contains_key(&g.id) {
            continue;
        }
        if engine.queue.running_on(g.connection_id) >= limit {
            // A reply never waits behind background work (core rule 11):
            // a lower priority job on this connection steps aside.
            engine.queue.make_room(g.connection_id, g.priority);
            continue;
        }
        let (tx, rx) = watch::channel(Stop::No);
        engine.queue.began(
            g.id,
            Running {
                connection_id: g.connection_id,
                priority: g.priority,
                yields: match g.kind {
                    GenKind::Summary => true,
                    // Someone waits for the others.
                    GenKind::Text => g.priority <= gens::BACKGROUND_PRIORITY,
                    _ => false,
                },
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
            run(&st, g, rx).await;
            let ran = st.queue.ended(id);
            // A cancel that arrived while the job was stepping aside was
            // told a task would act on it, but the job is queued again.
            if ran.is_some_and(|r| *r.stop.borrow() == Stop::Cancel) {
                crate::run::cancel_queued(&st, id).await;
            }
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
