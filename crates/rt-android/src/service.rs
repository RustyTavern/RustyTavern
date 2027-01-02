// SPDX-License-Identifier: AGPL-3.0-or-later

//! Starts and stops the one server in this process and says what it is
//! doing, with calls that block, because that is what Java threads need.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::Duration;

use rt_server::serve::{Listen, Server};
use rt_store::StoreError;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// How long open requests get to finish after a stop. Everything they were
/// told is saved is on disk already, so cutting them off loses nothing.
/// Event streams end by themselves, so an open page does not use this up.
const STOP_GRACE: Duration = Duration::from_secs(2);

/// What the server is doing. The numbers are part of the Java interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Activity {
    Stopped = 0,
    Idle = 1,
    /// A reply or another model job runs: the phone must stay awake.
    Busy = 2,
}

struct Running {
    rt: Runtime,
    stop: oneshot::Sender<()>,
    serving: JoinHandle<()>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static ACTIVITY: Mutex<Activity> = Mutex::new(Activity::Stopped);
static CHANGED: Condvar = Condvar::new();
static LOGGING: Once = Once::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere must not make the server impossible to stop.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn set(activity: Activity) {
    *lock(&ACTIVITY) = activity;
    CHANGED.notify_all();
}

/// Starts the server on loopback and returns once it answers. Does nothing
/// when it already runs. The error is a sentence for the user.
pub fn start(data_dir: &Path, port: u16) -> Result<(), String> {
    let mut running = lock(&RUNNING);
    if let Some(r) = running.take() {
        if !r.serving.is_finished() {
            *running = Some(r);
            return Ok(());
        }
        shut_down(r);
    }
    LOGGING.call_once(|| rt_server::logging::init(data_dir, false, true));
    match launch(data_dir, port) {
        Ok(r) => {
            *running = Some(r);
            Ok(())
        }
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "the server did not start");
            Err(explain(&e, port))
        }
    }
}

fn launch(data_dir: &Path, port: u16) -> anyhow::Result<Running> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let (store, safe) = rt_server::serve::open(data_dir, false)?;
    let listen = Listen {
        host: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port,
        tls: None,
        trust_proxy: false,
    };
    let server = rt.block_on(Server::bind(store, &listen, Default::default(), safe))?;

    let mut busy = server.busy();
    set(Activity::Idle);
    let (stop, stopped) = oneshot::channel::<()>();
    let serving = rt.spawn(async move {
        let serve = server.serve(async {
            let _ = stopped.await;
        });
        // One task does both, so nothing says "idle" after "stopped".
        let follow = async {
            while busy.changed().await.is_ok() {
                let now = *busy.borrow_and_update();
                set(if now { Activity::Busy } else { Activity::Idle });
            }
            std::future::pending::<()>().await;
        };
        tokio::select! {
            result = serve => {
                if let Err(e) = result {
                    tracing::error!(error = format!("{e:#}"), "the server ended");
                }
            }
            () = follow => {}
        }
        set(Activity::Stopped);
    });
    Ok(Running { rt, stop, serving })
}

fn explain(e: &anyhow::Error, port: u16) -> String {
    let in_use = e.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::AddrInUse)
    });
    if let Some(StoreError::InUse(_)) = e.downcast_ref() {
        // Only this app can open its folder.
        "RustyTavern is still stopping. Wait a moment, then tap Start.".into()
    } else if in_use {
        format!(
            "Another app is using port {port}, maybe RustyTavern in Termux. Stop it, then tap Start."
        )
    } else {
        format!("RustyTavern could not start: {e:#}")
    }
}

/// Stops the server and returns once it has ended. A reply that was being
/// written keeps the text it had.
pub fn stop() {
    let mut running = lock(&RUNNING);
    if let Some(r) = running.take() {
        shut_down(r);
    }
}

fn shut_down(r: Running) {
    let _ = r.stop.send(());
    let _ =
        r.rt.block_on(async { tokio::time::timeout(STOP_GRACE, r.serving).await });
    r.rt.shutdown_timeout(STOP_GRACE);
    set(Activity::Stopped);
}

/// Waits until the server does something other than `last`.
pub fn next_activity(last: Activity) -> Activity {
    let mut now = lock(&ACTIVITY);
    while *now == last {
        now = CHANGED.wait(now).unwrap_or_else(|e| e.into_inner());
    }
    *now
}
