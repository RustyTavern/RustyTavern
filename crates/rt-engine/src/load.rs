// SPDX-License-Identifier: AGPL-3.0-or-later

//! Before a job for a KoboldCpp (#1197): look at which model is loaded, and
//! load the one the job was queued with when it is another. The job stays
//! `queued` in the store meanwhile, so a restart runs it again. The queue
//! starts nothing else on that address until the job is ready.
//! [`crate::router`] does this for llama.cpp.

use std::time::{Duration, Instant};

use rt_gen::{Admin, Caps, Kind, Target, kobold};
use rt_store::connections::{self, ConnectionView};
use rt_store::generations::{self as gens, GenView, Progress};
use rt_store::model_loads::{self, INITIAL, Settled};
use rt_store::{Durability, users};
use serde_json::Value;
use tokio::sync::watch;

use crate::connection::Found;
use crate::queue::Stop;
use crate::{Engine, JobError, Result};

/// How often KoboldCpp is asked whether it is back.
pub(crate) const ASK_EVERY: Duration = Duration::from_millis(250);
/// The first question after a load was asked for; each next one comes later,
/// up to [`ASK_EVERY`]. A small model can be back quickly, and it has to be
/// seen going down when it is the same one again.
const ASK_FIRST: Duration = Duration::from_millis(20);
/// How long it may go on with the old model after it said it would load
/// another one.
const GOES_DOWN: Duration = Duration::from_secs(20);

pub(crate) enum Ready {
    /// Build the prompt, for the model that was found.
    Go(Box<Found>),
    /// The job was stopped, has to make room or belongs in another line now.
    /// It stays as the store has it.
    NotNow,
}

struct Kobold<'a> {
    engine: &'a Engine,
    g: &'a GenView,
    stop: &'a watch::Receiver<Stop>,
    connection: ConnectionView,
    target: Target,
}

pub(crate) async fn ready(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
) -> Result<Ready> {
    let ready = check(engine, g, stop).await;
    // Also after an error: a job that was stopped ended already, and one that
    // moved did not ask the server it belongs to.
    if unwanted(engine, g, stop).await? {
        // The queue shows why it waits, and that is no longer a load.
        if engine.queue.progress(g.id).is_some() {
            let id = g.id;
            let write =
                move |tx: &rt_store::rusqlite::Transaction<'_>| gens::report_progress(tx, id, None);
            engine.store.write(Durability::Normal, write).await?;
            engine.host.notify(g.user_id);
        }
        return Ok(Ready::NotNow);
    }
    let Some(found) = ready? else {
        return Ok(Ready::NotNow);
    };
    engine.queue.ready(g.id);
    Ok(Ready::Go(Box::new(found)))
}

async fn check(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
) -> Result<Option<Found>> {
    let (uid, cid) = (g.user_id, g.connection_id);
    let read = move |c: &rt_store::rusqlite::Connection| {
        let user = users::by_id(c, uid)?
            .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {uid}")))?;
        Ok((connections::get(c, uid, cid)?, user))
    };
    let (connection, user) = engine.store.read(read).await?;
    if !engine.queue.in_line(g.id, &connection) {
        return Ok(None);
    }
    if connection.router_model().is_some() {
        let target = engine.host.target(&user, &connection).await?;
        let model = crate::router::ready(engine, g, stop, &connection, &target).await?;
        return Ok(model.map(|m| Found {
            at: connection,
            caps: Some(m.caps),
            loads: m.loads,
        }));
    }
    if crate::connection::kind_of(&connection)? != Kind::Koboldcpp {
        return Ok(Some(Found {
            at: connection,
            caps: None,
            loads: false,
        }));
    }
    let target = engine.host.target(&user, &connection).await?;
    let kobold = Kobold {
        engine,
        g,
        stop,
        connection,
        target,
    };
    let caps = kobold.ready().await?;
    Ok(Some(Found {
        at: kobold.connection,
        caps,
        loads: false,
    }))
}

/// Whether the job is not to run now: it was stopped, a reply needs its
/// place, or its connection moved to another line.
pub(crate) async fn unwanted(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
) -> Result<bool> {
    if *stop.borrow() != Stop::No {
        return Ok(true);
    }
    let (uid, id, cid) = (g.user_id, g.id, g.connection_id);
    let read = move |c: &rt_store::rusqlite::Connection| {
        let queued = gens::get(c, uid, id)?.status == "queued";
        Ok((queued, connections::get(c, uid, cid).ok()))
    };
    let (queued, connection) = engine.store.read(read).await?;
    // Without its connection the job goes on, and the prompt says so.
    let moved = connection.is_some_and(|c| !engine.queue.in_line(id, &c));
    Ok(!queued || moved)
}

/// The file as the user knows it.
fn named(file: &str) -> String {
    match file {
        INITIAL => "the model KoboldCpp started with".into(),
        _ => format!("\"{file}\""),
    }
}

impl Kobold<'_> {
    /// The capabilities of the model that is loaded, once it is the right one.
    /// `None` for those the connection has, or when the job is not wanted.
    async fn ready(&self) -> Result<Option<Value>> {
        let want = self.g.load_model();
        let Some(now) = self.look(want.is_some()).await? else {
            return Ok(None);
        };
        let loaded = self.notice(&now, want).await?;
        let now = match want {
            Some(file) if loaded.as_deref() != Some(file) => {
                self.check_offered(file, &now)?;
                while !self.engine.queue.alone(self.g.id, self.g.priority) {
                    if self.unwanted().await? {
                        return Ok(None);
                    }
                    tokio::time::sleep(ASK_EVERY).await;
                }
                if self.unwanted().await? {
                    return Ok(None);
                }
                match self.load(file, &now).await? {
                    Some(now) => now,
                    None => return Ok(None),
                }
            }
            _ => now,
        };
        let caps = value(&now)?;
        let (uid, seen, found) = (self.g.user_id, self.connection.clone(), caps.clone());
        let saved = self
            .engine
            .store
            .write(Durability::Normal, move |tx| {
                connections::found(tx, uid, &seen, &found)
            })
            .await;
        // The job has what it needs, and the next one looks again.
        if let Err(e) = saved {
            tracing::warn!(error = %e, id = self.g.id, "could not save what KoboldCpp has loaded");
        }
        Ok(Some(caps))
    }

    /// What runs there now. `None` when nothing answers and the job needs no
    /// model in particular: sending it says what is wrong. After a restart
    /// of RustyTavern it may still be loading what was asked for before.
    async fn look(&self, needed: bool) -> Result<Option<Caps>> {
        loop {
            let failed = match kobold::probe(&self.target).await {
                Ok(Some(caps)) => return Ok(Some(caps)),
                Ok(None) => rt_gen::BackendError::Unknown(self.target.base.to_string()),
                Err(e) => e,
            };
            let url = self.connection.base_url.clone();
            let store = &self.engine.store;
            let since = store.read(move |c| model_loads::pending(c, &url)).await?;
            let limit = self.engine.queue.load_limit().as_secs().max(1);
            let loading = since
                .and_then(|at| u64::try_from(rt_store::now_secs() - at).ok())
                .is_some_and(|ago| ago < limit);
            if !loading {
                return if needed { Err(failed.into()) } else { Ok(None) };
            }
            if self.unwanted().await? {
                return Ok(None);
            }
            tokio::time::sleep(ASK_EVERY).await;
        }
    }

    /// Takes note of what is loaded, and gives its file when that is known.
    async fn notice(&self, now: &Caps, want: Option<&str>) -> Result<Option<String>> {
        let (url, facts) = (self.connection.base_url.clone(), value(now)?);
        let store = &self.engine.store;
        let known = {
            let (url, facts) = (url.clone(), facts.clone());
            store.read(move |c| {
                let loaded = model_loads::loaded(c, &url, &facts)?;
                Ok((loaded, model_loads::pending(c, &url)?))
            })
        };
        let started = match known.await? {
            (Some(file), _) => return Ok(Some(file)),
            (None, Some(_)) => self.started().await,
            (None, None) => None,
        };
        let want = want.map(str::to_string);
        let noticed = store.write(Durability::Normal, move |tx| {
            model_loads::notice(tx, &url, &facts, want.as_deref(), started)
        });
        Ok(noticed.await?)
    }

    /// When the program that answers was started, in seconds since 1970.
    async fn started(&self) -> Option<i64> {
        let mut up = kobold::uptime(&self.target).await;
        if up.is_none() {
            // Without an answer a load of many minutes counts for nothing.
            tokio::time::sleep(ASK_EVERY).await;
            up = kobold::uptime(&self.target).await;
        }
        let up = up?;
        Some(rt_store::now_secs() - i64::try_from(up.as_secs()).ok()?)
    }

    /// What a check finds with the start model loaded, which it loads unless
    /// it did so for the last job: that one may have waited too short.
    async fn start_model(&self, now: &Caps, wanted: &str) -> Result<Caps> {
        let (url, facts) = (self.connection.base_url.clone(), value(now)?);
        let started = self.started().await;
        let store = &self.engine.store;
        let is_start = store.read(move |c| model_loads::is_start(c, &url, &facts, started));
        if is_start.await? {
            return Ok(now.clone());
        }
        if !now.models.iter().any(|m| m == INITIAL) {
            return Err(self.error(
                wanted,
                "KoboldCpp does not list the model it was started with (initial_model), and only that one shows whether a config loaded. Update KoboldCpp, or pick a .gguf file or \"Whatever is loaded\" under Settings, Connections.",
            ));
        }
        let now = self.reload(INITIAL, now, wanted, None).await?;
        let (url, started) = (self.connection.base_url.clone(), self.started().await);
        let replaced = store.write(Durability::Full, move |tx| {
            model_loads::replaced(tx, &url, started)
        });
        if replaced.await? {
            return Err(self.replaced(wanted, &now));
        }
        Ok(now)
    }

    fn check_offered(&self, file: &str, now: &Caps) -> Result<()> {
        let (model, at) = (named(file), &self.connection.base_url);
        let why = match now.admin {
            Some(Admin::On) if now.models.iter().any(|m| m == file) => return Ok(()),
            Some(Admin::On) => {
                "it is not in the admin folder any more. Put it back, or pick another model"
            }
            Some(Admin::Locked) => {
                "KoboldCpp needs its admin password. Enter it for this connection"
            }
            _ => {
                "KoboldCpp was started without admin mode. Start it with --admin --admindir <folder>, or pick \"Whatever is loaded\""
            }
        };
        Err(JobError::invalid(format!(
            "Could not load {model} on {at}: {why} under Settings, Connections."
        )))
    }

    /// Loads `file` in place of `before`. `None` when the job was stopped
    /// before the last step.
    ///
    /// A config that RustyTavern has not loaded yet takes a step more: the
    /// model KoboldCpp was started with, to tell it from a failed load.
    async fn load(&self, file: &str, before: &Caps) -> Result<Option<Caps>> {
        let id = self.g.id;
        let progress = Progress {
            loading: Some(file.to_string()),
            ..Progress::default()
        };
        self.engine.queue.set_progress(id, progress.clone());
        let (url, wanted) = (self.connection.base_url.clone(), file.to_string());
        let known = self
            .engine
            .store
            .write(Durability::Normal, move |tx| {
                gens::report_progress(tx, id, Some(progress))?;
                model_loads::known(tx, &url, &wanted)
            })
            .await?;
        self.engine.host.notify(self.g.user_id);

        let config = !model_loads::is_model_file(file) && file != INITIAL;
        let mut now = before.clone();
        let mut start = None;
        if config && known.is_none() {
            now = self.start_model(&now, file).await?;
            start = Some(value(&now)?);
        }
        loop {
            if self.unwanted().await? {
                return Ok(None);
            }
            now = self.reload(file, &now, file, start.clone()).await?;
            if no_model(&now) {
                self.forget().await;
                return Err(self.error(
                    file,
                    "KoboldCpp came back without a model. Its own window says why.",
                ));
            }
            let (url, asked) = (self.connection.base_url.clone(), file.to_string());
            let (facts, first) = (value(&now)?, start.clone());
            // Only a config that is compared with the start model needs it.
            let started = match &start {
                Some(_) => self.started().await,
                None => None,
            };
            let settled = self
                .engine
                .store
                .write(Durability::Full, move |tx| {
                    model_loads::settle(tx, &url, &asked, &facts, first.as_ref(), started)
                })
                .await?;
            match settled {
                Settled::Loaded => return Ok(Some(now)),
                Settled::Failed => break,
                Settled::Replaced => return Err(self.replaced(file, &now)),
                // The config or KoboldCpp changed since it was loaded last.
                Settled::NeedsStart => {}
            }
            if self.unwanted().await? {
                return Ok(None);
            }
            now = self.start_model(&now, file).await?;
            start = Some(value(&now)?);
        }
        let model = now.model.as_deref().unwrap_or("no model");
        let other = if config {
            " If the file loads that same model, pick \"The model KoboldCpp started with\" for this connection."
        } else {
            ""
        };
        Err(self.error(file, &format!(
            "KoboldCpp came back with \"{model}\", so nothing was written. Its own window says why a model does not load; often there is not enough memory.{other}"
        )))
    }

    /// Somebody started KoboldCpp while `file` was wanted, and it has `now`.
    fn replaced(&self, file: &str, now: &Caps) -> JobError {
        let model = now.model.as_deref().unwrap_or("no model");
        self.error(file, &format!(
            "KoboldCpp was started again during the load and has \"{model}\" now, so nothing was written. Try again to load the file, or pick \"Whatever is loaded\" under Settings, Connections."
        ))
    }

    fn error(&self, file: &str, why: &str) -> JobError {
        let at = &self.connection.base_url;
        JobError::invalid(format!("Could not load {} on {at}: {why}", named(file)))
    }

    /// Asks for `file` and waits until KoboldCpp is back, with whichever
    /// model. It goes on when the job is stopped, because KoboldCpp does too,
    /// and nothing can use it until then. Errors name the file that is
    /// `wanted` in the end. `start` is for [`model_loads::begin`].
    async fn reload(
        &self,
        file: &str,
        before: &Caps,
        wanted: &str,
        start: Option<Value>,
    ) -> Result<Caps> {
        let (url, asked) = (self.connection.base_url.clone(), file.to_string());
        self.engine
            .store
            .write(Durability::Full, move |tx| {
                model_loads::begin(tx, &url, &asked, start.as_ref())
            })
            .await?;
        let limit = self.engine.queue.load_limit();
        let why = match kobold::load(&self.target, file).await {
            Ok(true) => match self.back(before, limit).await {
                Ok(now) => return Ok(now),
                // It may still come back with the model, and then a reply
                // can use it.
                Err(Lost::Late(why)) => return Err(self.error(wanted, &why)),
                Err(Lost::Ignored) => "KoboldCpp said yes but did not start again with it. Restart KoboldCpp, then try again.".into(),
            },
            Ok(false) => "KoboldCpp refused. Check the admin password and that the file is still in its admin folder, then try again.".into(),
            Err(e) => e.to_string(),
        };
        self.forget().await;
        Err(self.error(wanted, &why))
    }

    /// Waits until KoboldCpp answers again.
    async fn back(&self, before: &Caps, limit: Duration) -> std::result::Result<Caps, Lost> {
        let start = Instant::now();
        let mut went = false;
        let mut wait = ASK_FIRST;
        loop {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(ASK_EVERY);
            let left = limit.saturating_sub(start.elapsed());
            // An answer can take long while the computer reads a model.
            let look = tokio::time::timeout(left, kobold::probe(&self.target));
            match look.await {
                Ok(Ok(Some(now))) => {
                    let changed =
                        (&now.model, now.context_length) != (&before.model, before.context_length);
                    if went || changed {
                        return Ok(now);
                    }
                    if start.elapsed() >= GOES_DOWN.min(limit) {
                        return Err(Lost::Ignored);
                    }
                }
                _ => went = true,
            }
            if start.elapsed() >= limit {
                return Err(Lost::Late(format!(
                    "KoboldCpp did not come back within {} seconds. Check that it still runs; a smaller model loads faster.",
                    limit.as_secs().max(1)
                )));
            }
        }
    }

    async fn forget(&self) {
        let url = self.connection.base_url.clone();
        let store = &self.engine.store;
        let forgot = store
            .write(Durability::Normal, move |tx| model_loads::forget(tx, &url))
            .await;
        if let Err(e) = forgot {
            tracing::warn!(error = %e, id = self.g.id, "could not forget a failed load");
        }
    }

    async fn unwanted(&self) -> Result<bool> {
        unwanted(self.engine, self.g, self.stop).await
    }
}

/// Why KoboldCpp is not back.
enum Lost {
    /// It takes longer than the limit.
    Late(String),
    /// It never went down.
    Ignored,
}

fn no_model(caps: &Caps) -> bool {
    matches!(caps.model.as_deref(), None | Some("" | "inactive"))
}

pub(crate) fn value(caps: &Caps) -> Result<Value> {
    serde_json::to_value(caps).map_err(JobError::internal)
}
