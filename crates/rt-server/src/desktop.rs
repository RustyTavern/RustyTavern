// SPDX-License-Identifier: AGPL-3.0-or-later

//! Runs the server behind the desktop window (UI-01, UI-15).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::Context;
use rt_desktop::{Engine, Options, QuitHandle, Url};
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

    /// Start with only the tray icon; open the window from there.
    #[arg(long)]
    start_hidden: bool,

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

fn parse_engine(s: &str) -> Result<Engine, String> {
    s.parse()
}

pub fn run(
    rt: &tokio::runtime::Runtime,
    store: Store,
    listen: &Listen,
    data_dir: &Path,
    args: WindowArgs,
    start: window::Start,
    safe: rt_server::safemode::SafeMode,
) -> anyhow::Result<()> {
    let (server, addr) = rt.block_on(async {
        let mut server = Server::bind(store, listen, start, safe).await?;
        let addr = server.open_for_window().await?;
        anyhow::Ok((server, addr))
    })?;
    let engine = engine_for(server.window());
    let url = window_url(addr);
    let quit = QuitHandle::new();

    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let mut serving = {
        let quit = quit.clone();
        rt.spawn(async move {
            let result = server
                .serve(async {
                    let _ = stop_rx.await;
                })
                .await;
            // The window shows nothing without the server.
            quit.quit();
            result
        })
    };
    {
        let quit = quit.clone();
        rt.spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                quit.quit();
            }
        });
    }

    let options = Options {
        url: url.clone(),
        engine,
        title: "RustyTavern".into(),
        profile_dir: data_dir.join("desktop"),
        start_hidden: args.start_hidden,
        no_focus: args.no_focus,
        screenshot: args.screenshot,
    };
    match rt_desktop::run(&options, &quit) {
        Ok(()) => {}
        Err(e @ rt_desktop::Error::NotInstalled(_)) => {
            let _ = stop_tx.send(());
            let _ = rt.block_on(serving);
            return Err(e.into());
        }
        Err(e) if quit.is_requested() => {
            tracing::warn!(error = %e, "the desktop window ended while shutting down");
        }
        Err(e) => {
            // The browser is always the fallback: keep serving.
            tracing::error!(error = %e, %url, "no desktop window; still serving for browsers");
            rt_desktop::show_message(&format!(
                "{e}\n\nRustyTavern is still running: open {url} in a browser. \
                 Stop it with Ctrl+C in its terminal."
            ));
            let ended = rt.block_on(async {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => None,
                    r = &mut serving => Some(r),
                }
            });
            if let Some(r) = ended {
                return joined(r);
            }
        }
    }

    let _ = stop_tx.send(());
    joined(rt.block_on(serving))
}

fn joined(r: Result<anyhow::Result<()>, tokio::task::JoinError>) -> anyhow::Result<()> {
    r.context("the server task failed")?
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
    use clap::{CommandFactory, FromArgMatches};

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
