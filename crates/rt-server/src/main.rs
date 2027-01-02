// SPDX-License-Identifier: AGPL-3.0-or-later

// GUI subsystem on Windows: Explorer opens no console window. console.rs
// attaches to the parent terminal when there is one.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::{BufRead, IsTerminal};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use anyhow::Context;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use rt_server::auth::{self, AuthMode};
use rt_server::serve::{Listen, Server};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};

mod console;
#[cfg(feature = "desktop")]
mod desktop;

/// RustyTavern: the server, and a desktop window onto it. With --headless (or
/// in a build without the desktop window) it runs the server only.
#[derive(Debug, Parser)]
#[command(name = "rustytavern", version, about)]
struct Args {
    /// Folder for the database, images and backups. Without it, `data` in
    /// the current folder is used if it holds a RustyTavern library, and
    /// otherwise %LOCALAPPDATA%\RustyTavern on Windows,
    /// ~/Library/Application Support/RustyTavern on macOS and
    /// ~/.local/share/rustytavern on Linux.
    #[arg(long, env = "RUSTYTAVERN_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,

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
    // Before the log and the database: this touches no data.
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    if args.window.install_libraries {
        std::process::exit(i32::from(!rt_desktop::install_libraries()));
    }
    let data_dir = rt_server::data_folder::choose(args.data_dir)?;
    // A window launch has no console to read, so it also keeps a log file.
    rt_server::logging::init(
        &data_dir,
        has_terminal,
        args.command.is_none() && !args.headless,
    );
    tracing::info!("data folder: {}", data_dir.display());
    // Built by hand rather than with #[tokio::main]: the desktop window needs
    // the main thread (macOS allows windows nowhere else), so the server runs
    // on the runtime's worker threads.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("could not start the async runtime")?;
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

    // Opens the database itself, and only if the window shows this
    // computer's server.
    #[cfg(feature = "desktop")]
    if args.command.is_none() && !args.headless {
        return desktop::run(
            &rt,
            desktop::Local {
                data_dir,
                listen,
                window,
                safe_mode: args.safe_mode,
            },
            args.window,
        );
    }

    // Counted before the database opens, so a start that fails there
    // still counts toward safe mode. Commands are not starts.
    let safe = if args.command.is_none() {
        rt_server::safemode::SafeMode::begin(&data_dir, args.safe_mode)
    } else {
        Default::default()
    };
    let store = Store::open(&data_dir)
        .with_context(|| format!("could not open the database in {}", data_dir.display()))?;

    match args.command {
        Some(Command::User(cmd)) => rt.block_on(user_command(&store, cmd)),
        Some(Command::ImportSt { path, user }) => rt.block_on(import_st(&store, &path, &user)),
        None => rt.block_on(async {
            // Before the port opens, so a stop asked right after is not lost.
            let stop = stop_signal()?;
            let server = Server::bind(store, &listen, window, safe).await?;
            server.serve(stop).await
        }),
    }
}

/// Resolves when the system asks the program to stop: Ctrl+C, and on Linux
/// and macOS also SIGTERM, which `docker stop` and service managers send.
/// Linux drops a SIGTERM to process 1, as in the Docker image, unless the
/// program listens for it. Listens from this call on, not from the first
/// poll; needs a runtime.
fn stop_signal() -> anyhow::Result<impl Future<Output = ()> + Send + 'static> {
    #[cfg(unix)]
    let (mut interrupt, mut terminate) = {
        use tokio::signal::unix::{SignalKind, signal};
        let listen = |kind| signal(kind).context("could not listen for stop signals");
        (
            listen(SignalKind::interrupt())?,
            listen(SignalKind::terminate())?,
        )
    };
    Ok(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    })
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
        "SillyTavern support is turned off for \"{}\". Turn it on in Settings, Files and SillyTavern, then run this again.",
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
