// SPDX-License-Identifier: AGPL-3.0-or-later

//! Before a job for a KoboldCpp (#1197): look at which model is loaded, and
//! load the one the job was queued with when it is another. The job stays
//! `queued` in the store meanwhile, so a restart runs it again. The queue
//! starts nothing else on that address until the job is ready.

use std::time::{Duration, Instant};

use rt_gen::{Admin, Caps, Kind, Target, kobold};
use rt_store::connections::{self, ConnectionView};
use rt_store::generations::{self as gens, GenView, Progress};
use rt_store::model_loads::{self, INITIAL};
use rt_store::{Durability, users};
use serde_json::Value;
use tokio::sync::watch;

use crate::queue::Stop;
use crate::{Engine, JobError, Result};

/// How often KoboldCpp is asked whether it is back.
const ASK_EVERY: Duration = Duration::from_millis(250);
/// The first question after a load was asked for; each next one comes later,
/// up to [`ASK_EVERY`]. A small model can be back quickly, and it has to be
/// seen going down when it is the same one again.
const ASK_FIRST: Duration = Duration::from_millis(20);
/// How long it may go on with the old model after it said it would load
/// another one.
const GOES_DOWN: Duration = Duration::from_secs(20);

pub(crate) enum Ready {
    /// Build the prompt, for the model with these capabilities. `None` for
    /// those the connection has.
    Go(Option<Value>),
    /// The job was stopped or has to make room. It stays as the store has it.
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
    let (uid, cid) = (g.user_id, g.connection_id);
    let read = move |c: &rt_store::rusqlite::Connection| {
        let user = users::by_id(c, uid)?
            .ok_or_else(|| rt_store::StoreError::NotFound(format!("User {uid}")))?;
        Ok((connections::get(c, uid, cid)?, user))
    };
    let (connection, user) = engine.store.read(read).await?;
    if crate::connection::kind_of(&connection)? != Kind::Koboldcpp {
        return Ok(Ready::Go(None));
    }
    let target = engine.host.target(&user, &connection).await?;
    let kobold = Kobold {
        engine,
        g,
        stop,
        connection,
        target,
    };
    let ready = kobold.ready().await;
    // Also after an error: a job that was stopped ended already.
    if kobold.unwanted().await? {
        return Ok(Ready::NotNow);
    }
    let ready = ready?;
    engine.queue.ready(g.id);
    Ok(ready)
}

/// The file as the user knows it.
fn named(file: &str) -> String {
    match file {
        INITIAL => "the model KoboldCpp started with".into(),
        _ => format!("\"{file}\""),
    }
}

impl Kobold<'_> {
    async fn ready(&self) -> Result<Ready> {
        let want = self.g.load_model();
        let Some(now) = self.look(want.is_some()).await? else {
            return Ok(Ready::Go(None));
        };
        let loaded = self.notice(&now).await?;
        let now = match want {
            Some(file) if loaded.as_deref() != Some(file) => {
                self.check_offered(file, &now)?;
                while !self.engine.queue.alone(self.g.id, self.g.priority) {
                    if self.unwanted().await? {
                        return Ok(Ready::NotNow);
                    }
                    tokio::time::sleep(ASK_EVERY).await;
                }
                if self.unwanted().await? {
                    return Ok(Ready::NotNow);
                }
                self.load(file, &now).await?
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
        Ok(Ready::Go(Some(caps)))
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
    async fn notice(&self, now: &Caps) -> Result<Option<String>> {
        let (url, facts) = (self.connection.base_url.clone(), value(now)?);
        let store = &self.engine.store;
        let known = {
            let (url, facts) = (url.clone(), facts.clone());
            store.read(move |c| model_loads::loaded(c, &url, &facts))
        };
        if let Some(file) = known.await? {
            return Ok(Some(file));
        }
        let noticed = store.write(Durability::Normal, move |tx| {
            model_loads::notice(tx, &url, &facts)
        });
        Ok(noticed.await?)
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

    /// Loads `file` in place of `before`. It goes on when the job is stopped,
    /// because KoboldCpp does too, and nothing can use it until it is back.
    async fn load(&self, file: &str, before: &Caps) -> Result<Caps> {
        let id = self.g.id;
        let progress = Progress {
            loading: Some(file.to_string()),
            ..Progress::default()
        };
        self.engine.queue.set_progress(id, progress.clone());
        let (url, asked) = (self.connection.base_url.clone(), file.to_string());
        self.engine
            .store
            .write(Durability::Full, move |tx| {
                model_loads::begin(tx, &url, &asked)?;
                gens::report_progress(tx, id, progress)
            })
            .await?;
        self.engine.host.notify(self.g.user_id);

        let error = |why: String| {
            JobError::invalid(format!(
                "Could not load {} on {}: {why}",
                named(file),
                self.connection.base_url
            ))
        };
        let limit = self.engine.queue.load_limit();
        let asked = match kobold::load(&self.target, file).await {
            Ok(true) => self.back(before, limit).await.map_err(error),
            Ok(false) => Err(error(
                "KoboldCpp refused. Check the admin password and that the file is still in its admin folder, then try again.".into(),
            )),
            Err(e) => Err(error(e.to_string())),
        };
        let now = match asked {
            Ok(now) => now,
            Err(e) => {
                self.forget().await;
                return Err(e);
            }
        };
        let (url, asked, facts) = (
            self.connection.base_url.clone(),
            file.to_string(),
            value(&now)?,
        );
        let right = self
            .engine
            .store
            .write(Durability::Full, move |tx| {
                model_loads::settle(tx, &url, &asked, &facts)
            })
            .await?;
        if right {
            return Ok(now);
        }
        let model = now.model.as_deref().unwrap_or("no model");
        let other = if model_loads::is_model_file(file) || file == INITIAL {
            ""
        } else {
            " If the file loads that same model, pick \"The model KoboldCpp started with\" for this connection."
        };
        Err(error(format!(
            "KoboldCpp came back with \"{model}\", so nothing was written. Its own window says why a model does not load; often there is not enough memory.{other}"
        )))
    }

    /// Waits until KoboldCpp answers again.
    async fn back(&self, before: &Caps, limit: Duration) -> std::result::Result<Caps, String> {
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
                        return match now.model.as_deref() {
                            None | Some("" | "inactive") => Err(
                                "KoboldCpp came back without a model. Its own window says why."
                                    .into(),
                            ),
                            Some(_) => Ok(now),
                        };
                    }
                    if start.elapsed() >= GOES_DOWN.min(limit) {
                        return Err("KoboldCpp said yes but did not start again with it. Restart KoboldCpp, then try again.".into());
                    }
                }
                _ => went = true,
            }
            if start.elapsed() >= limit {
                return Err(format!(
                    "KoboldCpp did not come back within {} seconds. Check that it still runs; a smaller model loads faster.",
                    limit.as_secs().max(1)
                ));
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

    /// Whether the job is not to run now: it was stopped, or a reply needs
    /// its place.
    async fn unwanted(&self) -> Result<bool> {
        if *self.stop.borrow() != Stop::No {
            return Ok(true);
        }
        let (uid, id) = (self.g.user_id, self.g.id);
        let now = self.engine.store.read(move |c| gens::get(c, uid, id));
        Ok(now.await?.status != "queued")
    }
}

fn value(caps: &Caps) -> Result<Value> {
    serde_json::to_value(caps).map_err(JobError::internal)
}
