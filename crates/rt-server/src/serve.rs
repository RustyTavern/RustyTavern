// SPDX-License-Identifier: AGPL-3.0-or-later

//! Binding and running the whole server: the listener and every background
//! task. The command line, the desktop window and the Android app start it
//! here.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use futures_util::FutureExt;
use rt_core::net::NetKind;
use rt_store::{Durability, ServerLock, Store};

use crate::access_log::Peer;
use crate::auth::{self, AuthMode, Transport};
use crate::safemode::SafeMode;
use crate::tls::{self, TlsListener};
use crate::{AppState, router};

/// Says where other devices can open the server, so a wrong address or a
/// loopback-only start shows in the console before anyone scans a code.
fn log_reach(addr: SocketAddr, scheme: &str, mode: AuthMode) {
    tracing::info!("open on this computer: {scheme}://{}", window_addr(addr));
    if mode == AuthMode::Local && !addr.ip().is_unspecified() {
        tracing::info!(
            "other devices cannot reach this address; start with --host 0.0.0.0 to pair a phone \
             on this network"
        );
        return;
    }
    let origins = crate::devices::origins_for(addr, scheme == "https");
    if origins.is_empty() {
        tracing::warn!(
            "found no network address another device could open; check that this computer is \
             on a network"
        );
    }
    for (i, o) in origins.iter().enumerate() {
        let interface = o.interface.as_deref().unwrap_or("default route");
        let kind = match o.kind {
            NetKind::Lan => "home network",
            NetKind::Vpn => "VPN",
            NetKind::Virtual => "inside this computer, a phone cannot use it",
        };
        if i == 0 {
            tracing::info!(
                "phones on this network open: {} ({interface}, {kind})",
                o.url
            );
        } else {
            tracing::info!("also listening on: {} ({interface}, {kind})", o.url);
        }
    }
    if cfg!(windows) && !origins.is_empty() {
        tracing::info!(
            "if a phone times out and no \"first request from a new address\" line shows here, Windows Firewall most likely dropped it: allow rustytavern.exe for \
             this network's profile (docs/troubleshooting.md)"
        );
    }
}

/// The loopback form of a listen address, for a link on this computer.
fn window_addr(addr: SocketAddr) -> SocketAddr {
    if addr.ip().is_unspecified() {
        let ip = if addr.is_ipv4() {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
        };
        SocketAddr::new(ip, addr.port())
    } else {
        addr
    }
}

/// How long a stop waits for requests still being answered, such as a large
/// download or a client that stopped reading. Event streams end at once and
/// do not use it up.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// How long a start waits for the server before it, which may still be using
/// up [`STOP_WAIT`], plus time to close the database.
const HANDOVER: Duration = STOP_WAIT.saturating_add(Duration::from_secs(2));

/// Opens the data folder for a server, or fails with
/// [`rt_store::StoreError::InUse`] when another one has it. Blocks: a
/// migration can take a while.
pub fn open(data_dir: &Path, safe_mode: bool) -> anyhow::Result<(Store, SafeMode)> {
    // First, so a start that is refused touches no data and does not count
    // toward safe mode.
    let lock = ServerLock::take(data_dir, HANDOVER)?;
    // Counted before the database opens, so a start that fails there still
    // counts toward safe mode.
    let safe = SafeMode::begin(data_dir, safe_mode);
    let store = Store::open_for_server(lock)
        .with_context(|| format!("could not open the database in {}", data_dir.display()))?;
    Ok((store, safe))
}

/// A bound, ready server. Split from serving so the desktop window can learn
/// the address before it opens, and stop the server when it closes.
pub struct Server {
    listener: Bound,
    /// The desktop window's own listener, when the public one speaks HTTPS.
    window: Option<tokio::net::TcpListener>,
    state: AppState,
}

/// Where and how to listen, from the command line.
pub struct Listen {
    pub host: IpAddr,
    pub port: u16,
    /// Certificate and key files; HTTPS when present.
    pub tls: Option<(PathBuf, PathBuf)>,
    pub trust_proxy: bool,
}

enum Bound {
    Plain(tokio::net::TcpListener),
    Tls(TlsListener),
}

impl Server {
    pub async fn bind(
        store: Store,
        listen: &Listen,
        window: crate::window::Start,
        safe: SafeMode,
    ) -> anyhow::Result<Server> {
        let transport = Transport {
            tls: listen.tls.is_some(),
            trust_proxy: listen.trust_proxy,
            window: false,
        };
        let mode = AuthMode::for_listener(listen.host, transport);
        auth::prepare(&store, mode).await?;
        // Something to go back to if a setting changed in this run breaks
        // the app.
        store
            .write(Durability::Full, |tx| {
                rt_store::settings_snapshots::take_all(tx, rt_store::settings_snapshots::START)
            })
            .await
            .context("could not snapshot settings")?;
        // Read the certificate before taking the port, so a bad file is the
        // error the user sees.
        let tls = match &listen.tls {
            Some((cert, key)) => Some(tls::load_config(cert, key)?),
            None => None,
        };

        let addr = SocketAddr::new(listen.host, listen.port);
        let tcp = tokio::net::TcpListener::bind(addr)
            .await
            .inspect_err(|_| safe.refused())
            .with_context(|| {
                format!(
                    "could not listen on {addr}; is another program using that port? Try --port"
                )
            })?;
        let addr = tcp.local_addr()?;
        let (listener, scheme) = match tls {
            Some(config) => (Bound::Tls(TlsListener::new(tcp, config)?), "https"),
            None => (Bound::Plain(tcp), "http"),
        };
        tracing::info!(
            %addr,
            scheme,
            ?mode,
            trust_proxy = transport.trust_proxy,
            version = rt_core::VERSION,
            "RustyTavern listening"
        );
        log_reach(addr, scheme, mode);
        let window = window.with_setting(&store).await?;
        let mut state = AppState::new(store, mode);
        state.window = window;
        state.transport = transport;
        state.safe = safe;
        state.listen = Some(addr);
        Ok(Server {
            listener,
            window: None,
            state,
        })
    }

    /// The address the desktop window loads. The window goes through
    /// loopback, and no certificate the user holds is valid for 127.0.0.1,
    /// so with HTTPS this opens a second listener for it.
    #[cfg(feature = "desktop")]
    pub async fn open_for_window(&mut self) -> anyhow::Result<SocketAddr> {
        let public = self.local_addr()?;
        if !self.state.transport.tls {
            return Ok(public);
        }
        let listener = crate::window::listen(public.port())
            .await
            .context("could not open a local port for the desktop window; try --headless")?;
        let addr = listener.local_addr()?;
        self.window = Some(listener);
        Ok(addr)
    }

    /// How the desktop window was asked to open.
    pub fn window(&self) -> &crate::window::Start {
        &self.state.window
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        use axum::serve::Listener;
        match &self.listener {
            Bound::Plain(l) => l.local_addr(),
            Bound::Tls(l) => l.local_addr(),
        }
    }

    /// True while a reply or another model job runs, for a host that must
    /// keep the device awake meanwhile.
    pub fn busy(&self) -> tokio::sync::watch::Receiver<bool> {
        self.state.engine.watch_busy()
    }

    pub async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        crate::spawn_maintenance(self.state.clone());
        crate::engine::spawn(&self.state);
        crate::ext_server::spawn(&self.state);
        crate::updates::spawn_watcher(self.state.clone());
        crate::ext_catalog::spawn_watcher(self.state.clone());
        crate::engine::spawn_auto_summaries(&self.state);
        crate::inbox::spawn_importer(self.state.clone());
        crate::drop::spawn_watcher(self.state.clone());
        crate::jsonl::spawn_writer(self.state.clone());
        crate::card_folder::spawn_writer(self.state.clone());
        crate::search::spawn_indexer(self.state.clone());
        crate::safemode::spawn_quiet_start(self.state.safe.clone());
        let safe = self.state.safe.clone();
        let events = self.state.events.clone();
        let shutdown = async move {
            shutdown.await;
            events.close();
        }
        .shared();
        let waited = {
            let shutdown = shutdown.clone();
            async move {
                shutdown.await;
                tokio::time::sleep(STOP_WAIT).await;
            }
        };
        let for_window = {
            let mut state = self.state.clone();
            state.transport.window = true;
            let shutdown = shutdown.clone();
            async move {
                let Some(l) = self.window else { return Ok(()) };
                axum::serve(
                    l,
                    router(state).into_make_service_with_connect_info::<Peer>(),
                )
                .with_graceful_shutdown(shutdown)
                .await
            }
        };
        // The peer address feeds the access log.
        let app = router(self.state);
        let public = async move {
            match self.listener {
                Bound::Plain(l) => {
                    axum::serve(l, app.into_make_service_with_connect_info::<Peer>())
                        .with_graceful_shutdown(shutdown)
                        .await
                }
                Bound::Tls(l) => {
                    axum::serve(l, app.into_make_service_with_connect_info::<Peer>())
                        .with_graceful_shutdown(shutdown)
                        .await
                }
            }
        };
        tokio::select! {
            served = async { tokio::try_join!(public, for_window) } => {
                served.context("server stopped with an error")?;
            }
            // Their tasks end with the runtime, which every host drops next.
            () = waited => tracing::warn!(
                "stopped without waiting longer for requests that were still open"
            ),
        }
        safe.ran_cleanly();
        Ok(())
    }
}
