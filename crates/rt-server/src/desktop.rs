// SPDX-License-Identifier: AGPL-3.0-or-later

//! Runs the desktop window (UI-01, UI-15) and the server behind it, unless
//! the window shows a server on another computer (OPS-15).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Context;
use rt_desktop::{Engine, Kind, Options, Page, Url, WindowHandle};
use rt_server::connect::{self, ChoosePage, Problem, Saved, Status, Using};
use rt_server::safemode::SafeMode;
use rt_server::window::{self, Override, Source};
use rt_store::Store;

use rt_server::serve::{Listen, Server};

#[derive(Debug, clap::Args)]
pub struct WindowArgs {
    /// Engine for the desktop window: "servo" (the default when installed)
    /// or "system" (the operating system's webview). Wins over the choice
    /// in Settings.
    #[arg(long, env = "RUSTYTAVERN_WEBVIEW", value_parser = parse_engine)]
    webview: Option<Engine>,

    /// Open the window on the RustyTavern server at this address, and start
    /// none on this computer. For this start only; "Change server..." in the
    /// tray menu saves a choice.
    #[arg(
        long,
        env = "RUSTYTAVERN_CONNECT",
        value_name = "ADDRESS",
        value_parser = parse_server
    )]
    connect: Option<Url>,

    /// Ask which server to open, as "Change server..." in the tray menu does.
    #[arg(long)]
    choose_server: bool,

    /// Start with only the tray icon; open the window from there.
    #[arg(long)]
    start_hidden: bool,

    /// Install the system libraries the desktop window needs and this
    /// computer lacks. Shows the command and asks first. Starts nothing.
    #[cfg(target_os = "linux")]
    #[arg(long)]
    pub install_libraries: bool,

    /// Show the window without taking keyboard focus. For tests and scripts.
    #[arg(long, hide = true)]
    no_focus: bool,

    /// Servo window only: save a PNG of the first page once it has loaded.
    /// For smoke tests.
    #[arg(long, hide = true)]
    screenshot: Option<PathBuf>,
}

impl WindowArgs {
    /// What the command line and environment say about the engine. The
    /// setting is added once the database is open.
    pub fn start(&self, matches: &clap::ArgMatches) -> window::Start {
        let source = match matches.value_source("webview") {
            Some(clap::parser::ValueSource::EnvVariable) => Source::Variable,
            _ => Source::Flag,
        };
        window::Start {
            forced: self.webview.map(|e| Override {
                engine: match e {
                    Engine::Servo => window::Engine::Servo,
                    Engine::System => window::Engine::System,
                },
                source,
            }),
            servo_installed: Engine::Servo.is_installed(),
            setting: None,
        }
    }
}

/// The engine to ask the shell for. `None` lets it pick Servo when
/// installed and the system webview otherwise: a saved choice of Servo is a
/// preference, so a copy without Servo still opens a window. Only a flag or
/// variable insists.
fn engine_for(start: &window::Start) -> Option<Engine> {
    match (start.forced, start.setting) {
        (Some(o), _) => Some(match o.engine {
            window::Engine::Servo => Engine::Servo,
            window::Engine::System => Engine::System,
        }),
        (None, Some(window::Engine::System)) => Some(Engine::System),
        (None, Some(window::Engine::Servo) | None) => None,
    }
}

fn parse_server(s: &str) -> Result<Url, String> {
    connect::parse_address(s).map_err(|p| match p {
        Problem::Credentials => {
            "leave the user name and password out; sign in inside the window".to_string()
        }
        _ => "use an address such as http://192.168.1.20:8800".to_string(),
    })
}

fn parse_engine(s: &str) -> Result<Engine, String> {
    s.parse()
}

/// How to start this computer's own server.
pub struct Local {
    pub data_dir: PathBuf,
    pub listen: Listen,
    pub window: window::Start,
    pub safe_mode: bool,
}

/// This computer's server while it runs.
struct Running {
    url: Url,
    store: Store,
    stop: tokio::sync::oneshot::Sender<()>,
    serving: tokio::task::JoinHandle<anyhow::Result<()>>,
    runtime: ServerRuntime,
}

impl Running {
    /// Returns once nothing of the server runs and its database is closed.
    async fn stop(self) -> anyhow::Result<()> {
        let _ = self.stop.send(());
        let result = self.serving.await.context("the server task failed");
        drop(self.store);
        self.runtime.end().await;
        result?
    }
}

/// The server's own runtime. The reply queue, the watchers and what they
/// start run until their runtime ends, so on the window's runtime they would
/// outlive the server, keep its database open and work next to a second
/// server started later (#734).
struct ServerRuntime(Option<tokio::runtime::Runtime>);

impl ServerRuntime {
    fn new() -> anyhow::Result<ServerRuntime> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .thread_name("rt-server")
            .enable_all()
            .build()
            .context("could not start the server's threads")?;
        Ok(ServerRuntime(Some(runtime)))
    }

    fn spawn<F>(&self, task: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future<Output: Send> + Send + 'static,
    {
        let runtime = self.0.as_ref().expect("only `end` and drop take it");
        runtime.spawn(task)
    }

    /// Drops every task and waits until they are gone.
    async fn end(mut self) {
        let runtime = self.0.take();
        // Dropping a runtime blocks, which async code must not do.
        let _ = tokio::task::spawn_blocking(move || drop(runtime)).await;
    }
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        // After a failed start this drops in async code, where waiting for
        // the threads panics.
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Decides what the window shows: this computer's server, another one, or
/// the page that asks.
struct Shell {
    local: Local,
    handle: WindowHandle,
    /// Kept running when the window moves to another server, so phones and
    /// replies being written are not cut off. The next start leaves it off.
    /// The lock also makes choices wait for each other.
    running: tokio::sync::Mutex<Option<Running>>,
    /// Whether the window shows `running` and so is useless without it.
    shows_local: AtomicBool,
    chosen: Mutex<Chosen>,
    /// The page that asks, once it was needed.
    asking: tokio::sync::Mutex<Option<Url>>,
}

struct Chosen {
    saved: Saved,
    /// The other server in use or tried by this start, which `--connect`
    /// can make differ from the saved one.
    server: Option<Url>,
    problem: Option<Problem>,
}

impl Shell {
    fn new(local: Local, handle: WindowHandle) -> Arc<Shell> {
        let saved = Saved::load(&local.data_dir);
        Arc::new(Shell {
            local,
            handle,
            running: Default::default(),
            shows_local: AtomicBool::new(false),
            chosen: Mutex::new(Chosen {
                saved,
                server: None,
                problem: None,
            }),
            asking: Default::default(),
        })
    }

    fn chosen(&self) -> MutexGuard<'_, Chosen> {
        self.chosen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The first page. Only fails when this computer's server cannot start.
    async fn first_page(self: &Arc<Self>, args: &WindowArgs) -> anyhow::Result<Page> {
        if args.choose_server {
            return self.ask_page().await;
        }
        let server = args
            .connect
            .clone()
            .or_else(|| self.chosen().saved.server());
        let Some(server) = server else {
            return self.local_page().await;
        };
        let checked = connect::check(&server).await;
        self.chosen().server = Some(server.clone());
        match checked {
            Ok(()) => Ok(self.server_page(&server)),
            Err(problem) => {
                tracing::warn!(?problem, "the chosen server cannot be used; asking again");
                self.chosen().problem = Some(problem);
                self.ask_page().await
            }
        }
    }

    fn server_page(&self, server: &Url) -> Page {
        self.shows_local.store(false, Ordering::SeqCst);
        let origin = server.origin().ascii_serialization();
        let id = blake3::hash(origin.as_bytes()).to_hex();
        Page {
            url: server.clone(),
            kind: Kind::Remote,
            profile_dir: self.profiles().join("servers").join(&id[..16]),
        }
    }

    fn profiles(&self) -> PathBuf {
        self.local.data_dir.join("desktop")
    }

    /// Starts this computer's server unless it runs already.
    async fn local_page(self: &Arc<Self>) -> anyhow::Result<Page> {
        let mut running = self.running.lock().await;
        if let Some(ended) = running.take_if(|r| r.serving.is_finished())
            && let Err(e) = ended.stop().await
        {
            tracing::warn!(error = %e, "this computer's server had stopped; starting it again");
        }
        let url = match &*running {
            Some(r) => r.url.clone(),
            None => {
                let r = self.start_local().await?;
                running.insert(r).url.clone()
            }
        };
        self.shows_local.store(true, Ordering::SeqCst);
        Ok(Page {
            url,
            kind: Kind::Local,
            profile_dir: self.profiles(),
        })
    }

    async fn start_local(self: &Arc<Self>) -> anyhow::Result<Running> {
        let Local {
            data_dir,
            safe_mode,
            ..
        } = &self.local;
        // Counted before the database opens, so a start that fails there
        // still counts toward safe mode.
        let safe = SafeMode::begin(data_dir, *safe_mode);
        let dir = data_dir.clone();
        // Migrations can take a while.
        let store = tokio::task::spawn_blocking(move || Store::open(&dir))
            .await
            .context("could not open the database")?
            .with_context(|| format!("could not open the database in {}", data_dir.display()))?;
        let runtime = ServerRuntime::new()?;
        // Bound there too: a listener stops with the runtime it was made on.
        let bound = runtime.spawn({
            let (shell, store) = (self.clone(), store.clone());
            async move {
                let Local { listen, window, .. } = &shell.local;
                let mut server = Server::bind(store, listen, *window, safe).await?;
                let addr = server.open_for_window().await?;
                anyhow::Ok((server, window_url(addr)))
            }
        });
        let (server, url) = bound.await.context("the server task failed")??;
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let shell = Arc::downgrade(self);
        let serving = runtime.spawn(async move {
            let result = server
                .serve(async {
                    let _ = stopped.await;
                })
                .await;
            // The window shows nothing without its server.
            if let Some(s) = shell.upgrade()
                && s.shows_local.load(Ordering::SeqCst)
            {
                s.handle.quit();
            }
            result
        });
        Ok(Running {
            url,
            store,
            stop,
            serving,
            runtime,
        })
    }

    /// The page that asks which server to use.
    async fn ask_page(self: &Arc<Self>) -> anyhow::Result<Page> {
        let mut asking = self.asking.lock().await;
        let url = match &*asking {
            Some(url) => url.clone(),
            None => {
                let page = ChoosePage::bind()
                    .await
                    .context("could not open a local port to ask for the server address")?;
                let url = page.url.clone();
                tokio::spawn(page.serve(self.clone()));
                asking.insert(url).clone()
            }
        };
        Ok(Page {
            url,
            kind: Kind::Choose,
            profile_dir: self.profiles().join("choose"),
        })
    }

    /// The user asked to choose, from the tray or a page.
    async fn ask(self: &Arc<Self>) {
        self.chosen().problem = None;
        match self.ask_page().await {
            Ok(page) => self.handle.open(page),
            Err(e) => tracing::error!(error = %e, "could not show the server choice"),
        }
    }

    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<(), Problem> {
        let mut chosen = self.chosen();
        let mut saved = chosen.saved.clone();
        change(&mut saved);
        saved
            .save(&self.local.data_dir)
            .map_err(|e| Problem::NotSaved {
                reason: e.to_string(),
            })?;
        chosen.saved = saved;
        Ok(())
    }
}

impl connect::Desktop for Shell {
    fn status(&self) -> Status {
        let chosen = self.chosen();
        let tried = chosen
            .server
            .as_ref()
            .map(|u| u.origin().ascii_serialization());
        Status {
            address: tried.or_else(|| chosen.saved.address.clone()),
            using: if chosen.server.is_some() {
                Using::Remote
            } else {
                Using::Local
            },
            problem: chosen.problem.clone(),
        }
    }

    async fn use_server(self: Arc<Self>, server: Url) -> Result<(), Problem> {
        let running = self.running.lock().await;
        // Starts without a database cannot read the engine setting, so they
        // use this copy.
        let engine = match &*running {
            Some(r) => window::stored(&r.store).await.ok().map(|(e, _)| e),
            None => None,
        };
        self.save(|s| {
            s.connect = true;
            s.address = Some(server.origin().ascii_serialization());
            if let Some(engine) = engine {
                s.engine = engine;
            }
        })?;
        {
            let mut chosen = self.chosen();
            chosen.server = Some(server.clone());
            chosen.problem = None;
        }
        self.handle.open(self.server_page(&server));
        Ok(())
    }

    async fn use_local(self: Arc<Self>) -> Result<(), Problem> {
        let page = self.local_page().await.map_err(|e| Problem::LocalFailed {
            reason: format!("{e:#}"),
        })?;
        self.save(|s| s.connect = false)?;
        {
            let mut chosen = self.chosen();
            chosen.server = None;
            chosen.problem = None;
        }
        self.handle.open(page);
        Ok(())
    }
}

pub fn run(rt: &tokio::runtime::Runtime, local: Local, args: WindowArgs) -> anyhow::Result<()> {
    let handle = WindowHandle::new();
    let shell = Shell::new(local, handle.clone());
    {
        let (shell, rt) = (Arc::downgrade(&shell), rt.handle().clone());
        handle.on_choose_server(move || {
            if let Some(shell) = shell.upgrade() {
                rt.spawn(async move { shell.ask().await });
            }
        });
    }
    let page = rt.block_on(shell.first_page(&args))?;
    let engine = rt.block_on(async {
        let mut start = shell.local.window;
        start.setting = match &*shell.running.lock().await {
            Some(r) => window::stored(&r.store).await?.0,
            None => shell.chosen().saved.engine,
        };
        anyhow::Ok(engine_for(&start))
    })?;
    {
        let handle = handle.clone();
        let stop = {
            let _runtime = rt.enter();
            crate::stop_signal()?
        };
        rt.spawn(async move {
            stop.await;
            handle.quit();
        });
    }

    let options = Options {
        page,
        engine,
        title: "RustyTavern".into(),
        start_hidden: args.start_hidden,
        no_focus: args.no_focus,
        screenshot: args.screenshot,
    };
    let result = rt_desktop::run(&options, &handle);
    #[cfg(target_os = "linux")]
    let result = {
        let mut result = result;
        while let Err(rt_desktop::Error::Libraries(missing)) = &result {
            let url =
                rt.block_on(async { shell.running.lock().await.as_ref().map(|r| r.url.clone()) });
            if !libraries_installed(missing, url, &options, &handle) {
                break;
            }
            result = rt_desktop::run(&options, &handle);
        }
        result
    };
    let running = rt.block_on(async { shell.running.lock().await.take() });
    match (result, running) {
        (Ok(()), None) => Ok(()),
        (Ok(()), Some(r)) => rt.block_on(r.stop()),
        (Err(e @ rt_desktop::Error::NotInstalled(_)), running) => {
            if let Some(r) = running {
                let _ = rt.block_on(r.stop());
            }
            Err(e.into())
        }
        (Err(e), running) if handle.is_requested() => {
            if !is_said(&e) {
                tracing::warn!(error = %e, "the desktop window ended while shutting down");
            }
            running.map_or(Ok(()), |r| rt.block_on(r.stop()))
        }
        (Err(e), Some(mut r)) => {
            // The browser is always the fallback: keep serving.
            let url = &r.url;
            let said = is_said(&e);
            if !said {
                tracing::error!(error = %e, %url, "no desktop window; still serving for browsers");
            }
            // Scripted runs (no_focus) must not pop up a dialog that takes
            // focus. Aside, because the user may be at their phone, and an
            // open dialog must not hold up a stop.
            if !said && !options.no_focus {
                rt_desktop::show_message_aside(format!("{e}\n\n{}", still_running(url)));
            }
            let ended = rt.block_on(async {
                let stop = crate::stop_signal()?;
                // Asked to stop before that was listening.
                if handle.is_requested() {
                    return Ok(None);
                }
                anyhow::Ok(tokio::select! {
                    () = stop => None,
                    r = &mut r.serving => Some(r),
                })
            })?;
            match ended {
                Some(result) => result.context("the server task failed")?,
                None => rt.block_on(r.stop()),
            }
        }
        (Err(e), None) => {
            // Nothing runs here, so there is nothing to stay for.
            if is_said(&e) {
                return Err(e.into());
            }
            let mut text = e.to_string();
            if let (rt_desktop::Error::Stopped(_), Some(server)) = (&e, &shell.chosen().server) {
                text += &format!("\n\nStart RustyTavern again, or open {server} in a browser.");
            }
            rt_desktop::show_message(&text);
            Err(e.into())
        }
    }
}

/// Whether [`libraries_installed`] has told the user about it.
fn is_said(e: &rt_desktop::Error) -> bool {
    #[cfg(target_os = "linux")]
    return matches!(e, rt_desktop::Error::Libraries(_));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = e;
        false
    }
}

fn still_running(url: &Url) -> String {
    format!(
        "RustyTavern is still running: open {url} in a browser. Stop it with Ctrl+C in its \
         terminal."
    )
}

/// Says once what the window lacks, and offers to install it. True when the
/// window can open now. `url` is this computer's server, if it runs.
#[cfg(target_os = "linux")]
fn libraries_installed(
    missing: &rt_desktop::Missing,
    url: Option<Url>,
    options: &Options,
    handle: &WindowHandle,
) -> bool {
    let note = url.as_ref().map(still_running).unwrap_or_default();
    // Without a server the program ends with this message.
    if url.is_some() {
        tracing::error!("{missing}\n\n{note}");
    }
    !options.no_focus && rt_desktop::offer_libraries(missing, &note, handle)
}

/// The address the window loads. A server listening on every interface is
/// reached locally through loopback.
fn window_url(addr: SocketAddr) -> Url {
    let ip = match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    Url::parse(&format!("http://{}/", SocketAddr::new(ip, addr.port())))
        .expect("a socket address always forms a valid URL")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use clap::{CommandFactory, FromArgMatches, Parser};

    use super::*;

    /// Set for the copy of this test program that
    /// `flag_wins_over_variable` starts; holds the arguments to parse.
    const CHILD_ARGS: &str = "RT_TEST_WINDOW_ARGS";

    /// Prints what this process's environment and `CHILD_ARGS` choose.
    #[test]
    #[ignore = "started by flag_wins_over_variable with its own environment"]
    fn print_override() {
        let args = std::env::var(CHILD_ARGS).unwrap_or_default();
        let argv = std::iter::once("rustytavern").chain(args.split_whitespace());
        let m = crate::Args::command().get_matches_from(argv);
        let args = crate::Args::from_arg_matches(&m).unwrap();
        println!("chose {:?}", args.window.start(&m).forced);
    }

    /// Changing this process's own environment would race other tests, so
    /// each case runs in a child.
    #[test]
    fn flag_wins_over_variable() {
        let chosen = |args: &str, variable: Option<&str>| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "desktop::tests::print_override"])
                .args(["--ignored", "--nocapture"])
                .env(CHILD_ARGS, args)
                .env_remove("RUSTYTAVERN_WEBVIEW");
            if let Some(v) = variable {
                c.env("RUSTYTAVERN_WEBVIEW", v);
            }
            let out = c.output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let expect = |out: String, engine, source| {
            let want = format!("chose {:?}", Some(Override { engine, source }));
            assert!(out.contains(&want), "wanted {want}, got: {out}");
        };
        use window::Engine::{Servo, System};
        expect(
            chosen("--webview=servo", Some("system")),
            Servo,
            Source::Flag,
        );
        expect(chosen("", Some("system")), System, Source::Variable);
        assert!(chosen("", None).contains("chose None"));
    }

    #[test]
    fn override_wins_then_setting_then_default() {
        use window::Engine::{Servo, System};
        let pick = |forced: Option<window::Engine>, setting| {
            engine_for(&window::Start {
                forced: forced.map(|engine| Override {
                    engine,
                    source: Source::Variable,
                }),
                servo_installed: false,
                setting,
            })
        };
        assert_eq!(pick(Some(Servo), Some(System)), Some(Engine::Servo));
        assert_eq!(pick(Some(System), Some(Servo)), Some(Engine::System));
        assert_eq!(pick(None, Some(System)), Some(Engine::System));
        // A preference, not a demand: the shell may fall back.
        assert_eq!(pick(None, Some(Servo)), None);
        assert_eq!(pick(None, None), None);
    }

    #[test]
    fn window_url_uses_loopback_for_wildcard_listeners() {
        let u = |s: &str| window_url(s.parse().unwrap()).to_string();
        assert_eq!(u("127.0.0.1:8800"), "http://127.0.0.1:8800/");
        assert_eq!(u("0.0.0.0:8800"), "http://127.0.0.1:8800/");
        assert_eq!(u("[::]:9000"), "http://[::1]:9000/");
        assert_eq!(u("192.168.1.20:8800"), "http://192.168.1.20:8800/");
    }

    fn shell(data_dir: &Path) -> Arc<Shell> {
        let local = Local {
            data_dir: data_dir.to_path_buf(),
            listen: Listen {
                host: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port: 0,
                tls: None,
                trust_proxy: false,
            },
            window: Default::default(),
            safe_mode: false,
        };
        Shell::new(local, WindowHandle::new())
    }

    fn args(line: &[&str]) -> WindowArgs {
        let argv = std::iter::once("rustytavern").chain(line.iter().copied());
        crate::Args::parse_from(argv).window
    }

    async fn answers(url: &Url) -> bool {
        connect::check(url).await.is_ok()
    }

    async fn stop(shell: &Shell) {
        let running = shell.running.lock().await.take();
        running.expect("the server runs").stop().await.unwrap();
        assert!(closed(&shell.local.data_dir), "the database is still open");
    }

    /// Whether no connection to the database is left. Only Windows refuses
    /// to delete an open file, but SQLite refuses to leave WAL mode on every
    /// system while another connection exists.
    fn closed(data_dir: &Path) -> bool {
        let path = data_dir.join(rt_store::DB_FILE);
        let conn = rt_store::rusqlite::Connection::open(path).unwrap();
        conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        conn.pragma_update_and_check(None, "journal_mode", "delete", |r| r.get::<_, String>(0))
            .is_ok_and(|mode| mode == "delete")
    }

    /// The choice in full: this computer, another server, a start with that
    /// server, one without it, and back.
    #[tokio::test]
    async fn another_server_is_used_until_the_user_goes_back() {
        use connect::Desktop;
        let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let other = shell(there.path());
        let server = other.first_page(&args(&[])).await.unwrap().url;

        let first = shell(here.path());
        let page = first.first_page(&args(&[])).await.unwrap();
        assert_eq!(page.kind, Kind::Local);
        assert_eq!(first.status().using, Using::Local);
        let mine = page.url;
        {
            let running = first.running.lock().await;
            let engine = Some(serde_json::json!("system"));
            let store = &running.as_ref().unwrap().store;
            store
                .write(rt_store::Durability::Full, move |tx| {
                    let key = rt_store::server_settings::WINDOW_ENGINE;
                    rt_store::server_settings::set(tx, key, engine.as_ref(), 0)
                })
                .await
                .unwrap();
        }
        first.clone().use_server(server.clone()).await.unwrap();
        // Phones may still be using it.
        assert!(answers(&mine).await);
        assert!(!first.shows_local.load(Ordering::SeqCst));
        stop(&first).await;

        // A start with the server chosen leaves this computer's data alone.
        let database = here.path().join("rustytavern.db");
        assert!(database.exists(), "the test looks for the wrong file");
        std::fs::remove_file(&database).unwrap();
        let second = shell(here.path());
        let page = second.first_page(&args(&[])).await.unwrap();
        assert_eq!((page.kind, &page.url), (Kind::Remote, &server));
        assert!(
            page.profile_dir
                .starts_with(here.path().join("desktop/servers"))
        );
        assert!(second.running.lock().await.is_none());
        assert!(!database.exists());
        assert_eq!(second.chosen().saved.engine, Some(window::Engine::System));

        stop(&other).await;
        let third = shell(here.path());
        let page = third.first_page(&args(&[])).await.unwrap();
        assert_eq!(page.kind, Kind::Choose);
        assert!(!database.exists());
        let status = third.status();
        assert_eq!(status.using, Using::Remote);
        assert_eq!(status.address, Some(server.origin().ascii_serialization()));
        assert!(matches!(status.problem, Some(Problem::Unreachable { .. })));

        third.clone().use_local().await.unwrap();
        assert!(third.shows_local.load(Ordering::SeqCst));
        assert!(third.status().problem.is_none());
        stop(&third).await;
        let fourth = shell(here.path());
        let page = fourth.first_page(&args(&[])).await.unwrap();
        assert_eq!(page.kind, Kind::Local);
        // Going back keeps the address for next time.
        assert_eq!(fourth.status().address, status.address);
        stop(&fourth).await;
    }

    #[tokio::test]
    async fn options_decide_for_one_start() {
        let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let other = shell(there.path());
        let server = other.first_page(&args(&[])).await.unwrap().url;

        let flagged = shell(here.path());
        let page = flagged
            .first_page(&args(&["--connect", server.as_str()]))
            .await
            .unwrap();
        assert_eq!(page.kind, Kind::Remote);
        assert_eq!(Saved::load(here.path()), Saved::default());

        let asked = shell(here.path());
        let page = asked.first_page(&args(&["--choose-server"])).await.unwrap();
        assert_eq!(page.kind, Kind::Choose);
        assert!(asked.running.lock().await.is_none());
        stop(&other).await;

        let bad = ["rustytavern", "--connect", "file:///etc/passwd"];
        assert!(crate::Args::try_parse_from(bad).is_err());
    }

    #[tokio::test]
    async fn each_server_gets_its_own_profile() {
        let dir = tempfile::tempdir().unwrap();
        let shell = shell(dir.path());
        let profile = |a: &str| {
            shell
                .server_page(&connect::parse_address(a).unwrap())
                .profile_dir
        };
        // Cookies ignore ports, so these would share a sign-in.
        assert_ne!(
            profile("http://127.0.0.1:9000"),
            profile("http://127.0.0.1:9001")
        );
        assert_eq!(
            profile("https://a.example"),
            profile("https://a.example:443/x")
        );
        assert!(
            !shell
                .profiles()
                .starts_with(profile("http://127.0.0.1:9000"))
        );
    }

    /// A running server with a certificate and a window, as `run` starts it.
    struct Running {
        public: SocketAddr,
        window: SocketAddr,
        stop: tokio::sync::oneshot::Sender<()>,
        serving: tokio::task::JoinHandle<anyhow::Result<()>>,
    }

    impl Running {
        async fn start(dir: &Path, port: u16) -> Running {
            let listen = Listen {
                host: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                port,
                tls: Some((dir.join("cert.pem"), dir.join("key.pem"))),
                trust_proxy: false,
            };
            let store = Store::open(dir.join("data")).unwrap();
            let mut server = Server::bind(store, &listen, Default::default(), Default::default())
                .await
                .unwrap();
            let window = server.open_for_window().await.unwrap();
            let public = server.local_addr().unwrap();
            let (stop, stopped) = tokio::sync::oneshot::channel();
            let serving = tokio::spawn(server.serve(async {
                let _ = stopped.await;
            }));
            Running {
                public,
                window,
                stop,
                serving,
            }
        }

        async fn stop(self) {
            let _ = self.stop.send(());
            self.serving.await.unwrap().unwrap();
        }
    }

    /// Logs in and returns the whole `Set-Cookie` value.
    async fn login(client: &reqwest::Client, base: &str) -> String {
        let res = client
            .post(format!("{base}/api/auth/login"))
            .header("x-rt-csrf", "1")
            .json(&serde_json::json!({"handle": "default", "password": "pw"}))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        res.headers()["set-cookie"].to_str().unwrap().to_string()
    }

    /// Issue #336: with a certificate the window gets its own loopback
    /// listener and stays signed in across a restart, while the public port
    /// speaks only HTTPS.
    #[tokio::test]
    async fn a_certificate_leaves_the_window_a_loopback_listener() {
        let dir = tempfile::tempdir().unwrap();
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        std::fs::write(dir.path().join("cert.pem"), made.cert.pem()).unwrap();
        std::fs::write(dir.path().join("key.pem"), made.signing_key.serialize_pem()).unwrap();
        {
            let store = Store::open(dir.path().join("data")).unwrap();
            crate::auth::prepare(&store, crate::AuthMode::Local)
                .await
                .unwrap();
            let hash = crate::auth::hash_password("pw").unwrap();
            store
                .write(rt_store::Durability::Full, move |tx| {
                    let user = rt_store::users::by_handle(tx, "default")?.unwrap();
                    rt_store::users::set_password(tx, user.id, &hash)
                })
                .await
                .unwrap();
        }
        let client = reqwest::Client::builder()
            .tls_certs_only([reqwest::Certificate::from_der(made.cert.der()).unwrap()])
            .no_proxy()
            // A kept connection would hold the graceful shutdown open.
            .pool_max_idle_per_host(0)
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap();

        let first = Running::start(dir.path(), 0).await;
        assert_eq!(first.window.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_ne!(first.window.port(), first.public.port());
        let https = format!("https://localhost:{}", first.public.port());
        assert!(login(&client, &https).await.contains("; Secure"));
        let plain = format!("http://127.0.0.1:{}/api/health", first.public.port());
        assert!(client.get(plain).send().await.is_err());

        let cookie = login(&client, &format!("http://{}", first.window)).await;
        assert!(!cookie.contains("Secure"), "{cookie}");
        let session = cookie.split(';').next().unwrap().to_string();
        let port = first.public.port();
        first.stop().await;

        let second = Running::start(dir.path(), port).await;
        let me = client
            .get(format!("http://{}/api/auth/me", second.window))
            .header("cookie", &session)
            .send()
            .await
            .unwrap();
        assert_eq!(me.status(), 200);
        second.stop().await;
    }

    #[tokio::test]
    async fn the_windows_port_follows_the_public_one_when_free() {
        // Holding the next port forces the fallback.
        let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = taken.local_addr().unwrap().port();
        let other = window::listen(port - 1).await.unwrap();
        assert_ne!(other.local_addr().unwrap().port(), port);
        assert!(other.local_addr().unwrap().ip().is_loopback());
        drop(taken);
        // Anything on this machine can take a port that was just let go, so
        // a few of them get a try.
        let mut follows = false;
        for _ in 0..20 {
            let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = free.local_addr().unwrap().port();
            drop(free);
            let usual = window::listen(port - 1).await.unwrap();
            follows |= usual.local_addr().unwrap().port() == port;
        }
        assert!(follows, "never took the port after the public one");
        // No port follows the last one.
        window::listen(u16::MAX).await.unwrap();
    }
}
