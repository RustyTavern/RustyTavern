// SPDX-License-Identifier: AGPL-3.0-or-later

//! Before a job for a llama.cpp router (#1198): the prompt is built for what
//! the job's model can do, and a router tells that only once the model is
//! loaded. Which models stay loaded, and who waits for a place, is up to the
//! router: RustyTavern names the model and waits. The only order kept here is
//! that of its own jobs, where a reply goes before background work.

use rt_gen::llamacpp::{self, NoModel, Refusal, State};
use rt_gen::{BackendError, Caps, Target};
use rt_store::Durability;
use rt_store::connections::{self, ConnectionView};
use rt_store::generations::{self as gens, GenView, Progress};
use serde_json::Value;
use tokio::sync::watch;

use crate::load::{ASK_EVERY, unwanted, value};
use crate::queue::Stop;
use crate::{Engine, JobError, Result};

/// A model that a job can be prepared for.
pub(crate) struct Model {
    pub caps: Value,
    /// It is not loaded now. The request for the reply loads it.
    pub loads: bool,
}

/// What the job's model can do. `None` when the job is not wanted any more.
pub(crate) async fn ready(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
    connection: &ConnectionView,
    target: &Target,
) -> Result<Option<Model>> {
    let Some((caps, loads)) = find(engine, g, stop, connection, target).await? else {
        return Ok(None);
    };
    let found = value(&caps)?;
    // What was known from before is no news. [`look_again`] brings some.
    if !loads {
        if let Some(line) = engine.queue.line(g.id) {
            engine.queue.learn(line, Some(caps));
        }
        save(engine, g, connection.clone(), found.clone()).await;
    }
    Ok(Some(Model { caps: found, loads }))
}

/// Keeps what was found with the connection. The job goes on without that, and
/// the next one looks again.
async fn save(engine: &Engine, g: &GenView, seen: ConnectionView, found: Value) {
    let uid = g.user_id;
    let write =
        move |tx: &rt_store::rusqlite::Transaction<'_>| connections::found(tx, uid, &seen, &found);
    if let Err(e) = engine.store.write(Durability::Normal, write).await {
        tracing::warn!(error = %e, id = g.id, "could not save what llama.cpp has loaded");
    }
}

/// After a job's own request loaded a model that was known from before: reads
/// its details again, since llama.cpp may give it other ones by now. Beside
/// the job, while it writes and so keeps the model loaded. What cannot be read
/// is forgotten, and the next job asks first.
pub(crate) fn look_again(engine: &Engine, g: &GenView, target: &Target) {
    let Some(line) = engine.queue.line(g.id) else {
        return;
    };
    let (engine, g, target) = (engine.clone(), g.clone(), target.clone());
    tokio::spawn(async move {
        let caps = match llamacpp::router(&target).await {
            Ok(Some(router)) => llamacpp::model_caps(&target, &router, false).await.ok(),
            _ => None,
        };
        engine.queue.learn(line, caps.clone());
        let Some(Ok(found)) = caps.as_ref().map(value) else {
            return;
        };
        let (uid, id) = (g.user_id, g.connection_id);
        let now = (engine.store.read(move |c| connections::get(c, uid, id))).await;
        // It may have got another address or model since.
        if let Ok(now) = now
            && now.base_url == target.base.as_str()
            && now.router_model() == target.router_model.as_deref()
        {
            save(&engine, &g, now, found).await;
        }
    });
}

/// The capabilities, and whether the model still has to load.
async fn find(
    engine: &Engine,
    g: &GenView,
    stop: &watch::Receiver<Stop>,
    connection: &ConnectionView,
    target: &Target,
) -> Result<Option<(Caps, bool)>> {
    let model = connection.router_model().unwrap_or_default();
    let at = &target.base;
    let router = match llamacpp::router(target).await {
        Ok(Some(router)) => router,
        Ok(None) => {
            return Err(JobError::invalid(format!(
                "llama.cpp on {at} has one model now and cannot load \"{model}\". Press Check again for this connection under Settings, Connections, to use the one it has."
            )));
        }
        Err(e) => return Err(why(NoModel::Error(e), target)),
    };
    let Some(listed) = router.find(model) else {
        return Err(Refusal::Gone.explain(target).into());
    };
    let loaded = listed.state == State::Ready;
    engine.queue.go_before(g.id, loaded);
    if loaded {
        match llamacpp::model_caps(target, &router, false).await {
            Ok(caps) => return Ok(Some((caps, false))),
            // Unloaded since the list was made, or about to be: until its
            // process is gone it is listed as loaded and answers with a 500.
            Err(NoModel::Refused(Refusal::NotLoaded)) => {}
            Err(NoModel::Error(BackendError::Http { status: 500.., .. })) => {}
            Err(e) => return Err(why(e, target)),
        }
        engine.queue.go_before(g.id, false);
    }
    if listed.state == State::Downloading {
        return Err(JobError::invalid(format!(
            "llama.cpp on {at} still downloads \"{model}\". Try again when that is done."
        )));
    }
    if !router.autoload {
        return Err(Refusal::NotLoaded.explain(target).into());
    }
    // Asking first would load the model and then leave it idle while the
    // prompt is built, and the router may unload an idle one for another job.
    if let Some(known) = engine.queue.known(g.id) {
        return Ok(Some((router.known_caps(known), true)));
    }
    tell(engine, g, Some(model)).await?;
    let load = llamacpp::model_caps(target, &router, true);
    tokio::pin!(load);
    loop {
        tokio::select! {
            caps = &mut load => {
                return caps.map(|c| Some((c, false))).map_err(|e| why(e, target));
            }
            () = tokio::time::sleep(ASK_EVERY) => {}
        }
        if unwanted(engine, g, stop).await? {
            return Ok(None);
        }
    }
}

/// Shows that the model loads, or with `None` that it is loaded. Before the
/// prompt is built the job stays `queued` in the store, so a restart runs it
/// again.
pub(crate) async fn tell(engine: &Engine, g: &GenView, model: Option<&str>) -> Result<()> {
    let id = g.id;
    let progress = model.map(|m| Progress {
        loading: Some(m.to_string()),
        ..Progress::default()
    });
    engine.queue.keep_progress(id, progress.clone());
    let write =
        move |tx: &rt_store::rusqlite::Transaction<'_>| gens::report_progress(tx, id, progress);
    engine.store.write(Durability::Normal, write).await?;
    engine.host.notify(g.user_id);
    Ok(())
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
