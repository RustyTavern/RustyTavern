// SPDX-License-Identifier: AGPL-3.0-or-later

//! Using the desktop window with a server on another computer (OPS-15): the
//! saved address, the check an address must pass, and the small loopback
//! server behind the page that asks for it (`web/connect.html`).
//!
//! The choice is a file and not a database row, because with another server
//! chosen this computer's database is never opened.
//!
//! The page has its own origin and a random token, which it gets in the part
//! of its address that is never sent. The connected server's pages run on
//! this computer but are not trusted, so they must not be able to read or
//! change the choice.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::window::Engine;

/// How long a server may take to answer the check.
const CHECK_TIMEOUT: Duration = Duration::from_secs(6);
/// Far more than a health answer; the address may be anything.
const MAX_ANSWER: usize = 16 * 1024;
/// Where the choice is kept, in the data folder.
pub const FILE: &str = "desktop/connect.json";
const TOKEN_HEADER: &str = "x-rt-connect-token";

/// What this computer remembers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Open `address` instead of starting a server here.
    pub connect: bool,
    /// The last address, kept to fill in the page after going back.
    pub address: Option<String>,
    /// This computer's engine setting when the address was saved. The
    /// setting itself is in the database.
    pub engine: Option<Engine>,
}

impl Saved {
    fn path(data_dir: &Path) -> PathBuf {
        data_dir.join(FILE)
    }

    /// A missing file means nothing was chosen. One that cannot be read
    /// means the same, so it can never keep the app from starting.
    pub fn load(data_dir: &Path) -> Saved {
        let path = Saved::path(data_dir);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Saved::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "could not read the saved server address");
                return Saved::default();
            }
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(path = %path.display(), error = %e, "the saved server address is damaged");
            Saved::default()
        })
    }

    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let path = Saved::path(data_dir);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.sync_all()?;
        std::fs::rename(&tmp, &path)
    }

    /// The server to open at start, when one is chosen.
    pub fn server(&self) -> Option<Url> {
        let address = self.address.as_deref().filter(|_| self.connect)?;
        // The file can be edited by hand, so it gets the same checks.
        parse_address(address).ok()
    }
}

/// Why an address or a choice was refused. The page has a sentence for each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Problem {
    /// Not an http or https address.
    Invalid,
    /// Holds a user name or password.
    Credentials,
    /// Nothing answered.
    Unreachable {
        address: String,
    },
    Timeout {
        address: String,
    },
    /// The certificate is not one this computer trusts for the address.
    Certificate {
        address: String,
    },
    /// This computer has no list of authorities to check certificates with.
    NoAuthorities {
        address: String,
    },
    /// Something answered, but not with HTTPS.
    NoHttps {
        address: String,
    },
    /// The server lives at another address.
    Redirected {
        address: String,
        to: String,
    },
    /// Another program answered.
    NotRustytavern {
        address: String,
    },
    /// The choice could not be written to disk.
    NotSaved {
        reason: String,
    },
    /// This computer's own server did not start.
    LocalFailed {
        reason: String,
    },
}

/// Reads an address as a person types it, and keeps only its origin.
///
/// Without `http://` or `https://`, an address with a port is taken as http,
/// which is what `rustytavern` serves on its own port, and one without a port
/// as https, which is what a proxy in front of it serves.
pub fn parse_address(typed: &str) -> Result<Url, Problem> {
    let typed = typed.trim();
    let full = if typed.contains("://") {
        typed.to_string()
    } else {
        // Any parse as http tells whether a port was given, IPv6 included.
        let http = format!("http://{typed}");
        let authority = typed.split(['/', '?', '#']).next().unwrap_or_default();
        let has_port = authority
            .rsplit_once(':')
            .is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        if has_port {
            http
        } else {
            format!("https://{typed}")
        }
    };
    let mut url = Url::parse(&full).map_err(|_| Problem::Invalid)?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err(Problem::Invalid);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Problem::Credentials);
    }
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// Asks the address whether it is a RustyTavern server.
pub async fn check(server: &Url) -> Result<(), Problem> {
    let client = rt_http::client_builder()
        .timeout(CHECK_TIMEOUT)
        // A redirect is reported: the window stays on the address it was
        // given, so following one here would accept an address that then
        // opens in the browser.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Problem::LocalFailed {
            reason: e.to_string(),
        })?;
    check_with(&client, server).await
}

async fn check_with(client: &reqwest::Client, server: &Url) -> Result<(), Problem> {
    let address = server.origin().ascii_serialization();
    let other = || Problem::NotRustytavern {
        address: address.clone(),
    };
    let url = server.join("api/health").map_err(|_| Problem::Invalid)?;
    let mut res = client
        .get(url)
        .send()
        .await
        .map_err(|e| refused(&e, address.clone()))?;
    if res.status().is_redirection() {
        let to = res
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|l| server.join(l).ok())
            .filter(|u| u.origin() != server.origin());
        return Err(match to {
            Some(u) => Problem::Redirected {
                address,
                to: u.origin().ascii_serialization(),
            },
            None => other(),
        });
    }
    if !res.status().is_success() {
        return Err(other());
    }
    let mut body = Vec::new();
    while let Some(part) = res
        .chunk()
        .await
        .map_err(|e| refused(&e, address.clone()))?
    {
        body.extend_from_slice(&part);
        if body.len() > MAX_ANSWER {
            return Err(other());
        }
    }
    #[derive(Deserialize)]
    struct Health {
        status: String,
        #[serde(rename = "version")]
        _version: String,
        /// Few other programs' health answers have this.
        #[serde(rename = "safe_mode")]
        _safe_mode: bool,
    }
    match serde_json::from_slice::<Health>(&body) {
        Ok(h) if h.status == "ok" => Ok(()),
        _ => Err(other()),
    }
}

fn refused(e: &reqwest::Error, address: String) -> Problem {
    tracing::info!(%address, error = ?e, "the server address did not answer the check");
    if e.is_timeout() {
        return Problem::Timeout { address };
    }
    if rt_http::is_no_authorities(e) {
        return Problem::NoAuthorities { address };
    }
    let mut cause: Option<&dyn std::error::Error> = Some(e);
    while let Some(c) = cause {
        // rustls's own wording; its error is wrapped differently per layer.
        let text = c.to_string();
        if text.contains("invalid peer certificate") {
            return Problem::Certificate { address };
        }
        if text.contains("InvalidContentType") {
            return Problem::NoHttps { address };
        }
        cause = c.source();
    }
    Problem::Unreachable { address }
}

/// What the page shows.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// Fills in the box.
    pub address: Option<String>,
    /// The server the app uses now, or tried to use.
    pub using: Using,
    /// Why the page opened by itself.
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Using {
    Local,
    Remote,
}

/// The program side of the page.
pub trait Desktop: Send + Sync + 'static {
    fn status(&self) -> Status;
    /// Remembers the server and opens it. It already passed [`check`].
    fn use_server(self: Arc<Self>, server: Url)
    -> impl Future<Output = Result<(), Problem>> + Send;
    /// Goes back to this computer's own server, starting it if needed.
    fn use_local(self: Arc<Self>) -> impl Future<Output = Result<(), Problem>> + Send;
}

/// The page's own server, bound to loopback.
pub struct ChoosePage {
    listener: tokio::net::TcpListener,
    token: Arc<str>,
    /// Where the window finds the page.
    pub url: Url,
}

impl ChoosePage {
    pub async fn bind() -> anyhow::Result<ChoosePage> {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let mut random = [0u8; 32];
        getrandom::fill(&mut random)
            .map_err(|e| anyhow::anyhow!("could not make a random token: {e}"))?;
        let token = blake3::Hash::from_bytes(random).to_hex().to_string();
        let addr = listener.local_addr()?;
        let url = Url::parse(&format!("http://{addr}/connect.html#{token}"))?;
        Ok(ChoosePage {
            listener,
            token: token.into(),
            url,
        })
    }

    pub async fn serve<D: Desktop>(self, desktop: Arc<D>) -> std::io::Result<()> {
        axum::serve(self.listener, router(desktop, self.token)).await
    }
}

fn router<D: Desktop>(desktop: Arc<D>, token: Arc<str>) -> Router {
    let api = Router::new()
        .route("/api/connect", get(status::<D>))
        .route("/api/connect/server", post(use_server::<D>))
        .route("/api/connect/local", post(use_local::<D>))
        .with_state(desktop)
        .layer(axum::middleware::from_fn_with_state(token, needs_token));
    Router::new().merge(api).fallback(get(files))
}

/// A header a page on another origin cannot send without a CORS answer,
/// which this server never gives.
async fn needs_token(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    let given = req.headers().get(TOKEN_HEADER).map(|v| v.as_bytes());
    // Compared as hashes, which takes the same time wherever they differ.
    if given.is_none_or(|g| blake3::hash(g) != blake3::hash(token.as_bytes())) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

/// Only the page and what it loads: the app itself has no server here.
async fn files(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    let ours = path == "connect.html" || path == "icon.svg" || path.starts_with("assets/");
    let found = ours
        .then(|| crate::web::asset(path, &headers))
        .flatten()
        .unwrap_or_else(|| {
            let text = if path == "connect.html" {
                "This build has no web interface, so it cannot ask for a server address. \
                 Start it with --connect and the address instead."
            } else {
                ""
            };
            (StatusCode::NOT_FOUND, text).into_response()
        });
    ([(header::REFERRER_POLICY, "no-referrer")], found).into_response()
}

fn answer(result: Result<(), Problem>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(p) => (StatusCode::UNPROCESSABLE_ENTITY, Json(p)).into_response(),
    }
}

async fn status<D: Desktop>(State(desktop): State<Arc<D>>) -> Json<Status> {
    Json(desktop.status())
}

#[derive(Deserialize)]
struct AddressBody {
    address: String,
}

async fn use_server<D: Desktop>(
    State(desktop): State<Arc<D>>,
    Json(b): Json<AddressBody>,
) -> Response {
    let checked = async {
        let server = parse_address(&b.address)?;
        check(&server).await?;
        Ok(server)
    };
    match checked.await {
        Ok(server) => answer(desktop.use_server(server).await),
        Err(p) => answer(Err(p)),
    }
}

async fn use_local<D: Desktop>(State(desktop): State<Arc<D>>) -> Response {
    answer(desktop.use_local().await)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn parsed(typed: &str) -> String {
        parse_address(typed).unwrap().to_string()
    }

    #[test]
    fn reads_addresses_as_people_type_them() {
        assert_eq!(parsed(" 192.168.1.20:8800 "), "http://192.168.1.20:8800/");
        assert_eq!(parsed("tavern.example"), "https://tavern.example/");
        assert_eq!(parsed("tavern.example/x:1"), "https://tavern.example/");
        assert_eq!(parsed("[::1]:8800"), "http://[::1]:8800/");
        assert_eq!(parsed("[fd00::1]"), "https://[fd00::1]/");
        assert_eq!(
            parsed("https://a.example:8443/chat/1?window=servo#/x"),
            "https://a.example:8443/"
        );
    }

    #[test]
    fn refuses_addresses_a_window_must_not_open() {
        for bad in [
            "",
            "  ",
            "http://",
            "file:///etc/passwd",
            "ftp://a.example",
            "a b",
        ] {
            assert_eq!(parse_address(bad), Err(Problem::Invalid), "{bad}");
        }
        for bad in ["http://me:pw@a.example", "me@a.example:8800"] {
            assert_eq!(parse_address(bad), Err(Problem::Credentials), "{bad}");
        }
    }

    #[test]
    fn the_choice_survives_a_restart_and_damage_means_no_choice() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Saved::load(dir.path()), Saved::default());
        let mut saved = Saved {
            connect: true,
            address: Some("https://a.example".into()),
            engine: Some(Engine::System),
        };
        saved.save(dir.path()).unwrap();
        assert_eq!(Saved::load(dir.path()), saved);
        assert!(saved.server().is_some());
        saved.connect = false;
        saved.save(dir.path()).unwrap();
        assert_eq!(Saved::load(dir.path()).server(), None);
        std::fs::write(Saved::path(dir.path()), "{").unwrap();
        assert_eq!(Saved::load(dir.path()), Saved::default());
    }

    /// Answers every request with `response` and returns the address.
    async fn answering(response: impl Fn() -> Response + Clone + Send + Sync + 'static) -> Url {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", l.local_addr().unwrap())).unwrap();
        let app = Router::new().fallback(move || {
            let r = response();
            async move { r }
        });
        tokio::spawn(async move { axum::serve(l, app).await });
        url
    }

    fn healthy() -> Response {
        Json(serde_json::json!({"status": "ok", "version": "9.9.9", "safe_mode": false}))
            .into_response()
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    async fn problem(server: &Url) -> Problem {
        check_with(&client(), server).await.unwrap_err()
    }

    #[tokio::test]
    async fn accepts_only_a_rustytavern_server() {
        let good = answering(healthy).await;
        assert_eq!(check_with(&client(), &good).await, Ok(()));

        // The real answer, so a change to it cannot break connecting.
        let dir = tempfile::tempdir().unwrap();
        let store = rt_store::Store::open(dir.path()).unwrap();
        let app = crate::router(crate::AppState::new(store, crate::AuthMode::Local));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let real = Url::parse(&format!("http://{}/", l.local_addr().unwrap())).unwrap();
        tokio::spawn(async move { axum::serve(l, app).await });
        assert_eq!(check_with(&client(), &real).await, Ok(()));

        for other in [
            answering(|| "hello".into_response()).await,
            answering(|| StatusCode::NOT_FOUND.into_response()).await,
            answering(|| Json(serde_json::json!({"status": "ok"})).into_response()).await,
            answering(|| "x".repeat(MAX_ANSWER + 1).into_response()).await,
        ] {
            assert!(matches!(
                problem(&other).await,
                Problem::NotRustytavern { .. }
            ));
        }
    }

    #[tokio::test]
    async fn says_where_a_moved_server_is() {
        let moved = answering(|| {
            let to = [(header::LOCATION, "https://tavern.example/api/health")];
            (StatusCode::MOVED_PERMANENTLY, to).into_response()
        })
        .await;
        assert_eq!(
            problem(&moved).await,
            Problem::Redirected {
                address: moved.origin().ascii_serialization(),
                to: "https://tavern.example".into(),
            }
        );
    }

    /// A healthy server with a certificate nobody vouches for.
    async fn secure() -> (Url, tempfile::TempDir) {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (cert, key) = (dir.path().join("c.pem"), dir.path().join("k.pem"));
        std::fs::write(&cert, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        let config = crate::tls::load_config(&cert, &key).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let l = crate::tls::TlsListener::new(l, config).unwrap();
        tokio::spawn(async move {
            axum::serve(l, Router::new().fallback(|| async { healthy() })).await
        });
        let url = Url::parse(&format!("https://localhost:{port}/")).unwrap();
        (url, dir)
    }

    #[tokio::test]
    async fn tells_connection_problems_apart() {
        let plain = answering(healthy).await;
        let mut https = plain.clone();
        https.set_scheme("https").unwrap();
        assert!(matches!(problem(&https).await, Problem::NoHttps { .. }));

        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = Url::parse(&format!("http://{}/", l.local_addr().unwrap())).unwrap();
        drop(l);
        assert!(matches!(
            problem(&closed).await,
            Problem::Unreachable { .. }
        ));

        let (untrusted, _files) = secure().await;
        assert!(matches!(
            problem(&untrusted).await,
            Problem::Certificate { .. }
        ));
    }

    /// Without a list of authorities, no certificate can be checked. The list
    /// is found through the environment, so this needs its own process.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn says_when_this_computer_has_no_authorities() {
        const CHILD: &str = "RT_CONNECT_TEST_NO_LIST";
        if std::env::var_os(CHILD).is_some() {
            let (server, _files) = secure().await;
            let said = check(&server).await.unwrap_err();
            assert!(matches!(said, Problem::NoAuthorities { .. }), "{said:?}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("list.pem");
        std::fs::write(&list, "").unwrap();
        let no_certs = dir.path().join("empty");
        std::fs::create_dir(&no_certs).unwrap();
        let test = std::thread::current().name().unwrap().to_string();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(CHILD, "1")
            .env("NO_PROXY", "localhost")
            .env("SSL_CERT_FILE", list)
            .env("SSL_CERT_DIR", no_certs)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && said.contains("1 passed"),
            "{said}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Desktop for Fake {
        fn status(&self) -> Status {
            Status {
                address: Some("https://a.example".into()),
                using: Using::Remote,
                problem: Some(Problem::Unreachable {
                    address: "https://a.example".into(),
                }),
            }
        }
        async fn use_server(self: Arc<Self>, server: Url) -> Result<(), Problem> {
            self.0.lock().unwrap().push(server.to_string());
            Ok(())
        }
        async fn use_local(self: Arc<Self>) -> Result<(), Problem> {
            self.0.lock().unwrap().push("local".into());
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_page_needs_its_token_and_saves_only_checked_addresses() {
        let desktop = Arc::new(Fake::default());
        let page = ChoosePage::bind().await.unwrap();
        let url = page.url.clone();
        tokio::spawn(page.serve(desktop.clone()));
        let token = url.fragment().unwrap().to_string();
        let to = |path: &str| url.join(path).unwrap();
        let post = |path: &str, address: &str| {
            client()
                .post(to(path))
                .json(&serde_json::json!({ "address": address }))
        };

        let good = answering(healthy).await;
        for req in [
            client().get(to("/api/connect")),
            post("/api/connect/server", good.as_str()),
            post("/api/connect/local", "").header(TOKEN_HEADER, "guess"),
        ] {
            assert_eq!(req.send().await.unwrap().status(), 403);
        }
        assert!(desktop.0.lock().unwrap().is_empty());

        let status: serde_json::Value = client()
            .get(to("/api/connect"))
            .header(TOKEN_HEADER, &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(status["using"], "remote");
        assert_eq!(status["problem"]["code"], "unreachable");

        let bad = answering(|| "hello".into_response()).await;
        let res = post("/api/connect/server", bad.as_str())
            .header(TOKEN_HEADER, &token)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 422);
        let body: serde_json::Value = res.json().await.unwrap();
        assert_eq!(body["code"], "not_rustytavern");
        assert!(desktop.0.lock().unwrap().is_empty());

        for (path, address) in [
            ("/api/connect/server", good.as_str()),
            ("/api/connect/local", ""),
        ] {
            let res = post(path, address)
                .header(TOKEN_HEADER, &token)
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), 204);
        }
        assert_eq!(
            *desktop.0.lock().unwrap(),
            [good.to_string(), "local".to_string()]
        );

        // The app's own page is not served here.
        for path in ["/", "/index.html", "/api/health"] {
            assert_eq!(client().get(to(path)).send().await.unwrap().status(), 404);
        }
    }
}
