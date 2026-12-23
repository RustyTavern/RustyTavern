// SPDX-License-Identifier: AGPL-3.0-or-later

// GUI subsystem on Windows: Explorer opens no console window. console.rs
// attaches to the parent terminal when there is one.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::{BufRead, IsTerminal};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use futures_util::FutureExt;
use rt_core::net::NetKind;
use rt_server::access_log::Peer;
use rt_server::auth::{self, AuthMode, Transport};
use rt_server::tls::{self, TlsListener};
use rt_server::{AppState, router};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};

mod console;
#[cfg(feature = "desktop")]
mod desktop;
mod logging;

/// RustyTavern: the server, and a desktop window onto it. With --headless (or
/// in a build without the desktop window) it runs the server only.
#[derive(Debug, Parser)]
#[command(name = "rustytavern", version, about)]
struct Args {
    /// Folder for the database, images and backups.
    #[arg(
        long,
        env = "RUSTYTAVERN_DATA_DIR",
        default_value = "data",
        global = true
    )]
    data_dir: PathBuf,

    /// Address to listen on. Anything other than localhost requires every
    /// account to have a password.
    #[arg(long, env = "RUSTYTAVERN_HOST", default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
    host: IpAddr,

    #[arg(long, env = "RUSTYTAVERN_PORT", default_value_t = 8800)]
    port: u16,

    /// Answer HTTPS with this certificate: a PEM file holding the
    /// certificate followed by any intermediates. Needs --tls-key.
    #[arg(
        long,
        env = "RUSTYTAVERN_TLS_CERT",
        value_name = "FILE",
        requires = "tls_key"
    )]
    tls_cert: Option<PathBuf>,

    /// The certificate's private key: an unencrypted PEM file.
    #[arg(
        long,
        env = "RUSTYTAVERN_TLS_KEY",
        value_name = "FILE",
        requires = "tls_cert"
    )]
    tls_key: Option<PathBuf>,

    /// Believe X-Forwarded-Proto from a reverse proxy in front of
    /// RustyTavern (Caddy, nginx, Tailscale Serve). Only turn this on when
    /// every request comes through that proxy. Requires every account to
    /// have a password, even on localhost.
    #[arg(long, env = "RUSTYTAVERN_TRUST_PROXY", value_parser = clap::builder::FalseyValueParser::new())]
    trust_proxy: bool,

    /// Run the server without a window (Docker, home servers). Open the
    /// address in any browser.
    #[arg(long, env = "RUSTYTAVERN_HEADLESS", value_parser = clap::builder::FalseyValueParser::new())]
    headless: bool,

    /// Start in safe mode: extensions and custom CSS stay off, so a
    /// setting that broke the app can be undone. Turns on by itself after
    /// three starts in a row that never finished loading.
    #[arg(long, env = "RUSTYTAVERN_SAFE_MODE", value_parser = clap::builder::FalseyValueParser::new())]
    safe_mode: bool,

    #[cfg(feature = "desktop")]
    #[command(flatten)]
    window: desktop::WindowArgs,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Manage accounts.
    #[command(subcommand)]
    User(UserCommand),
    /// Import characters, tags, chats, group chats, World Info, personas and
    /// presets from a SillyTavern data folder. Only reads
    /// that folder. Safe to run again: unchanged cards are skipped and
    /// changed ones get a new version.
    ImportSt {
        /// The SillyTavern folder, its `data` folder or a user folder such as
        /// `data/default-user`.
        path: PathBuf,
        /// Account to import into.
        #[arg(long, default_value = auth::LOCAL_USER)]
        user: String,
    },
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// Create an account. The password is read from the terminal, or from
    /// the first line of standard input when it is piped.
    Add {
        name: String,
        #[arg(long)]
        admin: bool,
    },
    /// Set or change an account's password. Ends its existing sessions.
    Passwd { name: String },
}

fn main() -> anyhow::Result<()> {
    let has_terminal = console::attach_parent();
    // Kept apart from the parsed values: only the matches know whether a
    // value came from a flag or an environment variable.
    let matches = Args::command().get_matches();
    let args = Args::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // A window launch has no console to read, so it also keeps a log file.
    logging::init(
        &args.data_dir,
        has_terminal,
        args.command.is_none() && !args.headless,
    );
    // Built by hand rather than with #[tokio::main]: the desktop window needs
    // the main thread (macOS allows windows nowhere else), so the server runs
    // on the runtime's worker threads.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("could not start the async runtime")?;
    // Counted before the database opens, so a start that fails there
    // still counts toward safe mode. Commands are not starts.
    let safe = if args.command.is_none() {
        rt_server::safemode::SafeMode::begin(&args.data_dir, args.safe_mode)
    } else {
        Default::default()
    };
    let store = Store::open(&args.data_dir)
        .with_context(|| format!("could not open the database in {}", args.data_dir.display()))?;

    let listen = Listen {
        host: args.host,
        port: args.port,
        tls: args.tls_cert.zip(args.tls_key),
        trust_proxy: args.trust_proxy,
    };

    #[cfg(feature = "desktop")]
    let window = args.window.start(&matches);
    #[cfg(not(feature = "desktop"))]
    let window = rt_server::window::Start::default();

    match args.command {
        Some(Command::User(cmd)) => rt.block_on(user_command(&store, cmd)),
        Some(Command::ImportSt { path, user }) => rt.block_on(import_st(&store, &path, &user)),
        #[cfg(feature = "desktop")]
        None if !args.headless => desktop::run(
            &rt,
            store,
            &listen,
            &args.data_dir,
            args.window,
            window,
            safe,
        ),
        None => rt.block_on(async {
            let server = Server::bind(store, &listen, window, safe).await?;
            server
                .serve(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
        }),
    }
}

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
    let origins = rt_server::devices::origins_for(addr, scheme == "https");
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

/// A bound, ready server. Split from serving so the desktop window can learn
/// the address before it opens, and stop the server when it closes.
struct Server {
    listener: Bound,
    /// The desktop window's own listener, when the public one speaks HTTPS.
    window: Option<tokio::net::TcpListener>,
    state: AppState,
}

/// Where and how to listen, from the command line.
struct Listen {
    host: IpAddr,
    port: u16,
    /// Certificate and key files; HTTPS when present.
    tls: Option<(PathBuf, PathBuf)>,
    trust_proxy: bool,
}

enum Bound {
    Plain(tokio::net::TcpListener),
    Tls(TlsListener),
}

impl Server {
    async fn bind(
        store: Store,
        listen: &Listen,
        window: rt_server::window::Start,
        safe: rt_server::safemode::SafeMode,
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
        let tcp = tokio::net::TcpListener::bind(addr).await.with_context(|| {
            format!("could not listen on {addr}; is another program using that port? Try --port")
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
    async fn open_for_window(&mut self) -> anyhow::Result<SocketAddr> {
        let public = self.local_addr()?;
        if !self.state.transport.tls {
            return Ok(public);
        }
        let listener = rt_server::window::listen(public.port())
            .await
            .context("could not open a local port for the desktop window; try --headless")?;
        let addr = listener.local_addr()?;
        self.window = Some(listener);
        Ok(addr)
    }

    #[cfg(feature = "desktop")]
    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        use axum::serve::Listener;
        match &self.listener {
            Bound::Plain(l) => l.local_addr(),
            Bound::Tls(l) => l.local_addr(),
        }
    }

    async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        rt_server::spawn_maintenance(self.state.clone());
        rt_server::engine::spawn(&self.state);
        rt_server::updates::spawn_watcher(self.state.clone());
        rt_server::engine::spawn_auto_summaries(&self.state);
        rt_server::inbox::spawn_importer(self.state.clone());
        rt_server::drop::spawn_watcher(self.state.clone());
        rt_server::jsonl::spawn_writer(self.state.clone());
        rt_server::card_folder::spawn_writer(self.state.clone());
        rt_server::search::spawn_indexer(self.state.clone());
        rt_server::safemode::spawn_quiet_start(self.state.safe.clone());
        let safe = self.state.safe.clone();
        let shutdown = shutdown.shared();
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
        tokio::try_join!(public, for_window).context("server stopped with an error")?;
        safe.ran_cleanly();
        Ok(())
    }
}

async fn user_command(store: &Store, cmd: UserCommand) -> anyhow::Result<()> {
    // Make sure the `default` account exists before adding others, so the
    // first account created by hand never becomes the only admin by accident.
    auth::prepare(store, AuthMode::Local).await?;
    match cmd {
        UserCommand::Add { name, admin } => {
            let name = name.to_ascii_lowercase();
            anyhow::ensure!(
                auth::valid_handle(&name),
                "\"{name}\" is not a valid account name: use 1 to 32 lowercase letters, digits, \
                 '_', '-' or '.', starting with a letter or digit"
            );
            let hash = read_new_password()?;
            let role = if admin { Role::Admin } else { Role::User };
            let created = store
                .write(Durability::Full, move |tx| {
                    users::create(tx, &name, Some(&hash), role)
                })
                .await?;
            let user = created.context("an account with that name already exists")?;
            println!("Created account \"{}\".", user.handle);
        }
        UserCommand::Passwd { name } => {
            let name = name.to_ascii_lowercase();
            let user = store
                .read({
                    let name = name.clone();
                    move |c| users::by_handle(c, &name)
                })
                .await?
                .with_context(|| format!("there is no account named \"{name}\""))?;
            let hash = read_new_password()?;
            store
                .write(Durability::Full, move |tx| {
                    users::set_password(tx, user.id, &hash)
                })
                .await?;
            println!("Password changed for \"{name}\". Its sessions were signed out.");
        }
    }
    Ok(())
}

fn read_new_password() -> anyhow::Result<String> {
    let password = if std::io::stdin().is_terminal() {
        let first = rpassword::prompt_password("New password: ")?;
        let second = rpassword::prompt_password("Repeat it: ")?;
        anyhow::ensure!(
            first == second,
            "the two passwords did not match; nothing was changed"
        );
        first
    } else {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        line.trim_end_matches(['\r', '\n']).to_string()
    };
    anyhow::ensure!(
        !password.is_empty(),
        "the password is empty; nothing was changed"
    );
    auth::hash_password(&password)
}

async fn import_st(store: &Store, path: &std::path::Path, user: &str) -> anyhow::Result<()> {
    use rt_server::interop::{self, Interop, SILLYTAVERN};

    auth::prepare(store, AuthMode::Local).await?;
    let handle = user.to_ascii_lowercase();
    let account = store
        .read({
            let handle = handle.clone();
            move |c| users::by_handle(c, &handle)
        })
        .await?
        .with_context(|| {
            format!("there is no account named \"{handle}\"; create it with `rustytavern user add`")
        })?;
    let uid = account.id;
    let on = store
        .read(move |c| interop::enabled(c, uid, &SILLYTAVERN))
        .await?;
    anyhow::ensure!(
        on,
        "SillyTavern support is turned off for \"{}\". Turn it on in Settings, under SillyTavern, then run this again.",
        account.handle
    );
    let source = SILLYTAVERN.import();
    let preview = source.scan(path).map_err(anyhow::Error::msg)?;
    println!(
        "Importing from {} into \"{}\"...",
        preview.root.display(),
        account.handle
    );
    let found: Vec<String> = preview
        .counts
        .iter()
        .map(|(what, n)| format!("{n} {what}"))
        .collect();
    println!("Found {}.", found.join(", "));

    let started = std::time::Instant::now();
    let done = source
        .import_folder(store, uid, path)
        .await
        .map_err(anyhow::Error::msg)?;
    if let Some(snapshot) = &done.snapshot {
        println!("Snapshot before import: {}", snapshot.display());
    }
    for line in &done.lines {
        println!("{line}");
    }
    println!("Took {:.1} s.", started.elapsed().as_secs_f64());
    Ok(())
}
