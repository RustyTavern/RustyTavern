// SPDX-License-Identifier: AGPL-3.0-or-later

//! Before a job for a llama.cpp router (#1198): its model has to be loaded,
//! because the prompt is built for what that model can do. The router loads
//! it, and makes room for it, when a request names it. Unlike a KoboldCpp it
//! can hold several models. When it has no place left, the router gives the
//! next one to whoever asks, and unloads a model as soon as it does not write.
//! So jobs wait here for their turn, by priority, and not at the router.

use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use rt_gen::llamacpp::{self, NoModel, Refusal, State};
use rt_gen::{BackendError, Caps, Target};
use rt_store::connections::{self, ConnectionView};
use rt_store::generations::{self as gens, GenView, Progress};
use rt_store::{Durability, model_loads};
use serde_json::Value;
use tokio::sync::watch;

use crate::load::{ASK_EVERY, unwanted, value};
use crate::queue::Stop;
use crate::{Engine, JobError, Result};

/// How long the router may take to begin a load. After that it waits for a
/// place, which background work may hold.
const BEGINS: Duration = Duration::from_secs(1);
/// How often in a row the router may not say what is loaded while it loads.
const MISSES: u32 = 5;

type Load = BoxFuture<'static, Result<Caps, NoModel>>;

/// What the job's model can do, once it is loaded. `None` when the job is not
/// wanted any more.
pub(crate) async fn ready(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
    connection: &ConnectionView,
    target: &Target,
) -> Result<Option<Value>> {
    let Some(caps) = loaded(engine, g, stop, connection, target).await? else {
        return Ok(None);
    };
    engine.queue.set_slots(g.id, caps.parallel.max(1) as usize);
    let caps = value(&caps)?;
    let (uid, seen, found) = (g.user_id, connection.clone(), caps.clone());
    let save =
        move |tx: &rt_store::rusqlite::Transaction<'_>| connections::found(tx, uid, &seen, &found);
    // The job has what it needs, and the next one looks again.
    if let Err(e) = engine.store.write(Durability::Normal, save).await {
        tracing::warn!(error = %e, id = g.id, "could not save what llama.cpp has loaded");
    }
    Ok(Some(caps))
}

async fn loaded(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
    connection: &ConnectionView,
    target: &Target,
) -> Result<Option<Caps>> {
    let model = connection.router_model().unwrap_or_default();
    let address = model_loads::address(&connection.base_url);
    let (queue, limit) = (&engine.queue, engine.queue.load_limit());
    // Since when nothing but the load can take the time.
    let mut start = Instant::now();
    // When the router was asked to load the model, or a place was asked for.
    let mut asked = start;
    let mut load: Option<Load> = None;
    let mut told = false;
    // Somebody's load was seen, so a model that is not loaded now failed.
    let mut loading = false;
    let mut misses = 0;
    loop {
        match llamacpp::router(target).await {
            // The router is busy with the load, and that still has no answer.
            Err(e) if load.is_some() && misses < MISSES => {
                misses += 1;
                tracing::debug!(error = %e, id = g.id, "llama.cpp did not say what is loaded");
            }
            Err(e) => return Err(why(NoModel::Error(e), target)),
            Ok(None) => {
                return Err(JobError::invalid(format!(
                    "llama.cpp on {} has one model now and cannot load \"{model}\". Press Check again for this connection under Settings, Connections, to use the one it has.",
                    target.base
                )));
            }
            Ok(Some(router)) => {
                misses = 0;
                let Some(listed) = router.find(model) else {
                    return Err(Refusal::Gone.explain(target).into());
                };
                let (state, failed) = (listed.state, listed.failed);
                // All places have a model that one of our jobs needs.
                let taken = state == State::Unloaded
                    && router.full().is_some_and(|up| {
                        up.iter()
                            .all(|m| queue.uses(g.id, &address, g.priority, |name| m.is(name)))
                    });
                let waits = queue.gives_way(g.id) || taken;
                if waits {
                    // A request that waits at the router would get the next
                    // place, also that of a reply which is about to write.
                    load = None;
                    start = Instant::now();
                }
                if taken {
                    queue.need_place(g.id, &address, g.priority);
                }
                match state {
                    State::Downloading => {
                        let at = &target.base;
                        return Err(JobError::invalid(format!(
                            "llama.cpp on {at} still downloads \"{model}\". Try again when that is done."
                        )));
                    }
                    _ if waits => {}
                    State::Ready if load.is_none() => {
                        let limit = rt_gen::PROBE_TIMEOUT;
                        match llamacpp::model_caps(target, &router, false, limit).await {
                            Ok(caps) => return Ok(Some(caps)),
                            // Unloaded since the list was made.
                            Err(NoModel::Refused(Refusal::NotLoaded)) => {}
                            Err(e) => return Err(why(e, target)),
                        }
                    }
                    State::Unloaded if load.is_none() => {
                        if loading && failed {
                            return Err(Refusal::Failed.explain(target).into());
                        }
                        if !router.autoload {
                            return Err(Refusal::NotLoaded.explain(target).into());
                        }
                        let target = target.clone();
                        // The check below ends it first, and says it better.
                        let asks = async move {
                            llamacpp::model_caps(&target, &router, true, limit * 2).await
                        };
                        asked = Instant::now();
                        load = Some(Box::pin(asks));
                    }
                    State::Unloaded if asked.elapsed() >= BEGINS => {
                        // It has no place after all, for a reason it does not
                        // tell, such as its memory.
                        asked = Instant::now();
                        if queue.uses(g.id, &address, g.priority, |_| true) {
                            start = Instant::now();
                            queue.need_place(g.id, &address, g.priority);
                        }
                    }
                    State::Loading => loading = true,
                    State::Ready | State::Unloaded => {}
                }
                if !told && state != State::Ready {
                    told = true;
                    tell(engine, g, model).await?;
                }
            }
        }
        tokio::select! {
            answer = answer(&mut load) => match answer {
                Ok(caps) => return Ok(Some(caps)),
                // Unloaded again before it answered.
                Err(NoModel::Refused(Refusal::NotLoaded)) => {
                    load = None;
                    tokio::time::sleep(ASK_EVERY).await;
                }
                Err(e) => return Err(why(e, target)),
            },
            () = tokio::time::sleep(ASK_EVERY) => {}
        }
        if unwanted(engine, g, stop).await? {
            return Ok(None);
        }
        if start.elapsed() >= limit {
            return Err(JobError::invalid(format!(
                "llama.cpp on {} did not load \"{model}\" within {} seconds. Check that it still runs; a smaller model loads faster.",
                target.base,
                limit.as_secs().max(1)
            )));
        }
    }
}

/// Shows that the model loads. The job stays `queued` in the store, so a
/// restart runs it again.
async fn tell(engine: &Engine, g: &GenView, model: &str) -> Result<()> {
    let id = g.id;
    let progress = Progress {
        loading: Some(model.to_string()),
        ..Progress::default()
    };
    engine.queue.set_progress(id, progress.clone());
    let write = move |tx: &rt_store::rusqlite::Transaction<'_>| {
        gens::report_progress(tx, id, Some(progress))
    };
    engine.store.write(Durability::Normal, write).await?;
    engine.host.notify(g.user_id);
    Ok(())
}

/// The answer of the load; never without one.
async fn answer(load: &mut Option<Load>) -> Result<Caps, NoModel> {
    match load {
        Some(load) => load.await,
        None => std::future::pending().await,
    }
}

fn why(e: NoModel, target: &Target) -> JobError {
    match e {
        NoModel::Refused(refusal) => refusal.explain(target).into(),
        NoModel::Error(e) => {
            let model = target.router_model.as_deref().unwrap_or_default();
            let at = &target.base;
            BackendError::Model(format!("Could not load \"{model}\" on {at}: {e}")).into()
        }
    }
}
