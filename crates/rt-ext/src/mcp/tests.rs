// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io::{BufRead, Write};
use std::sync::atomic::AtomicUsize;

use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_core::settings::Scope;
use rt_store::mcp_servers::Draft;
use rt_store::{Durability, settings, trash};

use super::*;
use crate::tools::{Permission, Toolbox};

/// Answers a request as an MCP server would. `None` for a notification.
fn answer(m: &Value, legacy: bool) -> Option<Value> {
    let id = m.get("id")?;
    let ok = |r: Value| json!({ "jsonrpc": "2.0", "id": id, "result": r });
    let no = |code: i64| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": "No." } });
    let modern = m.pointer("/params/_meta/io.modelcontextprotocol~1protocolVersion")
        == Some(&json!(protocol::MODERN));
    Some(match m["method"].as_str()? {
        "server/discover" if !legacy => ok(json!({ "supportedVersions": [protocol::MODERN] })),
        "initialize" if legacy => {
            ok(json!({ "protocolVersion": "2025-06-18", "capabilities": {} }))
        }
        "tools/list" | "tools/call" if legacy == modern => no(-32600),
        "tools/list" => match m.pointer("/params/cursor") {
            None => ok(json!({ "nextCursor": "2", "tools": [{
                "name": "getWeather", "title": "Weather", "description": "Tells the weather.",
                "inputSchema": { "type": "object", "properties": {
                    "city": { "type": "string", "x-mcp-header": "City" } } } }] })),
            Some(_) => ok(json!({ "tools": [{ "name": "fail", "inputSchema": {} }] })),
        },
        "tools/call" if m["params"]["name"] == "getWeather" => ok(json!({ "content": [
            { "type": "text", "text": format!("Rain in {}", m["params"]["arguments"]["city"]) }] })),
        "tools/call" => no(-32602),
        _ => no(-32601),
    })
}

#[derive(Default)]
struct Web {
    legacy: bool,
    key: Option<&'static str>,
    hang: AtomicBool,
    /// Legacy: goes up when the server forgets its sessions.
    session: AtomicUsize,
    calls: AtomicUsize,
    requests: AtomicUsize,
    /// Headers of the last call.
    seen: Mutex<HeaderMap>,
}

async fn serve(web: Arc<Web>) -> String {
    let app = axum::Router::new().route(
        "/mcp",
        axum::routing::post(move |h: HeaderMap, body: String| {
            let web = web.clone();
            async move { web.handle(h, &body).await }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    url
}

impl Web {
    async fn handle(&self, h: HeaderMap, body: &str) -> Response {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let auth = h.get("authorization").and_then(|v| v.to_str().ok());
        if let Some(key) = self.key
            && auth != Some(&format!("Bearer {key}"))
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        let m: Value = serde_json::from_str(body).unwrap();
        let method = m["method"].as_str().unwrap();
        let session = format!("s{}", self.session.load(Ordering::SeqCst));
        if self.legacy && !matches!(method, "initialize" | "server/discover") {
            match h.get("mcp-session-id") {
                None => return StatusCode::BAD_REQUEST.into_response(),
                Some(s) if *s != session => return StatusCode::NOT_FOUND.into_response(),
                _ => {}
            }
        }
        if method == "tools/call" {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.seen.lock().unwrap() = h;
            if self.hang.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
        }
        if self.legacy && method == "server/discover" {
            return (StatusCode::BAD_REQUEST, "Missing session ID").into_response();
        }
        match answer(&m, self.legacy) {
            None => StatusCode::ACCEPTED.into_response(),
            // The old one answers with events and says something else first.
            Some(a) if self.legacy => {
                let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress" });
                (
                    [
                        (header::CONTENT_TYPE, "text/event-stream".to_string()),
                        ("mcp-session-id".parse().unwrap(), session),
                    ],
                    format!("data: {note}\n\nid: 1\ndata: {a}\n\n"),
                )
                    .into_response()
            }
            Some(a) => axum::Json(a).into_response(),
        }
    }
}

/// Allows every address.
struct Open;

impl Reach for Open {
    fn http(&self, _: i64, url: String, _: bool) -> BoxFuture<'_, Result<Endpoint, String>> {
        Box::pin(async move {
            Ok(Endpoint {
                client: reqwest::Client::builder().no_proxy().build().unwrap(),
                url: url.parse().unwrap(),
            })
        })
    }
}

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    hub: Arc<Hub>,
    tools: Toolbox,
    admin: i64,
    user: i64,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (admin, user) = store
        .write(Durability::Full, |tx| {
            let a = users::create(tx, "root", None, Role::Admin)?.unwrap().id;
            let b = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            Ok((a, b))
        })
        .await
        .unwrap();
    let hub = Hub::new(store.clone(), Arc::new(Open));
    World {
        _dir: dir,
        tools: Toolbox::default().with(Arc::new(McpTools(hub.clone()))),
        store,
        hub,
        admin,
        user,
    }
}

impl World {
    async fn add(&self, target: Target, secrets: Secrets) -> Server {
        let tools = self.hub.check(self.admin, &target, &secrets).await.unwrap();
        let (draft, owner) = (
            Draft {
                name: "Sky".into(),
                target,
                secrets,
            },
            self.admin,
        );
        self.store
            .write(Durability::Full, move |tx| {
                store::create(tx, owner, &draft, &tools)
            })
            .await
            .unwrap()
    }

    async fn call(&self, name: &str) -> Outcome {
        let caller = Caller {
            user_id: self.admin,
            chat_id: 1,
        };
        let args = json!({ "city": "Oslo" }).as_object().unwrap().clone();
        self.tools.call(&self.store, caller, name, args).await
    }

    async fn sql(&self, sql: &'static str) {
        self.store
            .write(Durability::Full, move |tx| Ok(tx.execute(sql, [])?))
            .await
            .unwrap();
    }

    async fn session(&self, id: i64) -> Option<Arc<Session>> {
        self.hub.slot(id).lock().await.session.clone()
    }
}

fn http(url: String) -> Target {
    Target::Http { url }
}

fn key(k: &str) -> Secrets {
    Secrets {
        key: Some(k.into()),
        ..Secrets::default()
    }
}

fn rain() -> Outcome {
    Outcome::Done("Rain in \"Oslo\"".into())
}

/// This test program again, being an MCP server.
fn program(mode: &str) -> (Target, Secrets) {
    let target = Target::Program {
        command: std::env::current_exe().unwrap().display().to_string(),
        args: ["--exact", "mcp::tests::be_a_program", "--nocapture"]
            .map(String::from)
            .to_vec(),
    };
    let secrets = Secrets {
        env: [("RT_FAKE_MCP".to_string(), mode.to_string())].into(),
        ..Secrets::default()
    };
    (target, secrets)
}

/// Not a test: what [`program`] runs. Does nothing in a normal test run.
#[test]
fn be_a_program() {
    let Ok(mode) = std::env::var("RT_FAKE_MCP") else {
        return;
    };
    if mode == "broken" {
        eprintln!("Set WEATHER_KEY first.");
        std::process::exit(3);
    }
    // The variables of the server are not a program's business.
    assert!(std::env::var("CARGO_MANIFEST_DIR").is_err());
    let mut helper = mode.ends_with("helper").then(|| {
        std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .unwrap()
    });
    for line in std::io::stdin().lock().lines() {
        let m: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let mut a = answer(&m, mode == "legacy");
        if m["method"] == "tools/call" {
            match mode.as_str() {
                "crash" => std::process::exit(1),
                "hang" => a = None,
                "helper" | "polite helper" => {
                    let id = helper.as_mut().unwrap().id().to_string();
                    a = Some(json!({ "jsonrpc": "2.0", "id": m["id"], "result": {
                        "content": [{ "type": "text", "text": id }] } }));
                }
                _ => {}
            }
        }
        if let Some(a) = a {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{a}").unwrap();
            out.flush().unwrap();
        }
    }
    if mode == "helper" {
        // Does not end when asked to.
        std::thread::sleep(Duration::from_secs(600));
    }
}

#[tokio::test]
async fn tools_of_both_eras_can_be_called_over_http() {
    for legacy in [false, true] {
        let w = world().await;
        let web = Arc::new(Web {
            legacy,
            key: Some("k1"),
            ..Web::default()
        });
        let url = serve(web.clone()).await;
        assert_eq!(
            w.hub.check(w.admin, &http(url.clone()), &key("bad")).await,
            Err(Problem::Key)
        );
        let s = w.add(http(url), key("k1")).await;
        assert_eq!(s.tools.len(), 2, "both pages");

        let listed = w.tools.list(&w.store, w.admin).await.unwrap();
        let mine: Vec<_> = listed.iter().filter(|t| t.server == Some(s.id)).collect();
        assert_eq!(mine[0].name, format!("mcp{}_getweather", s.id));
        assert_eq!(mine[0].label, "Sky: Weather");
        assert_eq!(mine[0].permission, Permission::Off);
        // Another account neither sees nor reaches them.
        let theirs = w.tools.list(&w.store, w.user).await.unwrap();
        assert!(theirs.iter().all(|t| t.server.is_none()));

        assert_eq!(w.call(&mine[0].name).await, rain(), "legacy: {legacy}");
        {
            let seen = web.seen.lock().unwrap();
            let get = |n: &str| seen.get(n).map(|v| v.to_str().unwrap().to_string());
            if legacy {
                assert_eq!(get("mcp-protocol-version").unwrap(), "2025-06-18");
                assert_eq!(get("mcp-method"), None);
            } else {
                assert_eq!(get("mcp-protocol-version").unwrap(), protocol::MODERN);
                assert_eq!(get("mcp-method").unwrap(), "tools/call");
                assert_eq!(get("mcp-name").unwrap(), "getWeather");
                assert_eq!(get("mcp-param-city").unwrap(), "Oslo");
            }
        }
        // An old server that forgot the session gets a new one.
        web.session.fetch_add(1, Ordering::SeqCst);
        assert_eq!(w.call(&mine[0].name).await, rain());
        assert!(matches!(w.call(&mine[1].name).await, Outcome::Failed(_)));
    }
}

#[tokio::test]
async fn a_server_that_is_down_fails_fast_and_only_when_called() {
    let w = world().await;
    let web = Arc::new(Web::default());
    let url = serve(web.clone()).await;
    let s = w.add(http(url), Secrets::default()).await;
    // Nothing listens there any more.
    w.sql("UPDATE mcp_servers SET url = 'http://127.0.0.1:1/mcp', rev = rev + 1")
        .await;
    let before = web.requests.load(Ordering::SeqCst);
    let name = format!("mcp{}_getweather", s.id);
    w.store
        .write(Durability::Full, {
            let (user, key) = (w.admin, format!("tool.{name}"));
            move |tx| settings::set_latest(tx, user, Scope::User, &key, &json!("always"))
        })
        .await
        .unwrap();
    let offered = w.tools.offered(&w.store, w.admin).await.unwrap();
    assert_eq!(offered.len(), 1);
    assert_eq!(web.requests.load(Ordering::SeqCst), before);

    let Outcome::Failed(first) = w.call(&name).await else {
        panic!("it did not happen");
    };
    assert!(first.starts_with("Sky could not be used"), "{first}");
    // The next one does not even try.
    let slot = w.hub.slot(s.id);
    assert!(slot.lock().await.down.is_some());
    assert_eq!(w.call(&name).await, Outcome::Failed(first));
    w.hub.is_up(s.id).await;
    assert!(slot.lock().await.down.is_none());
}

#[tokio::test]
async fn a_call_that_got_no_answer_may_have_run() {
    let w = world().await;
    let web = Arc::new(Web::default());
    let s = w
        .add(http(serve(web.clone()).await), Secrets::default())
        .await;
    let name = format!("mcp{}_getweather", s.id);
    web.hang.store(true, Ordering::SeqCst);
    // The engine gives up on a call by dropping it.
    let gave_up = tokio::time::timeout(Duration::from_millis(300), w.call(&name)).await;
    assert!(gave_up.is_err());
    web.hang.store(false, Ordering::SeqCst);
    assert_eq!(w.call(&name).await, rain());
    assert_eq!(web.calls.load(Ordering::SeqCst), 2, "no call was repeated");

    let (target, secrets) = program("crash");
    let s = w.add(target, secrets).await;
    let name = format!("mcp{}_getweather", s.id);
    assert!(matches!(w.call(&name).await, Outcome::Unknown(_)));
    // It is started again for the next call.
    assert!(matches!(w.call(&name).await, Outcome::Unknown(_)));
}

#[tokio::test]
async fn programs_keep_running_and_can_be_called_side_by_side() {
    for mode in ["modern", "legacy"] {
        let w = world().await;
        let (target, secrets) = program(mode);
        let s = w.add(target, secrets).await;
        let name = format!("mcp{}_getweather", s.id);
        let (a, b, c) = tokio::join!(w.call(&name), w.call(&name), w.call(&name));
        assert_eq!([a, b, c], [rain(), rain(), rain()], "{mode}");
        let first = w.session(s.id).await.unwrap();
        w.call(&name).await;
        assert!(Arc::ptr_eq(&first, &w.session(s.id).await.unwrap()));
    }
}

#[tokio::test]
async fn a_call_given_up_on_leaves_the_program_usable() {
    let w = world().await;
    let (target, secrets) = program("hang");
    let s = w.add(target, secrets).await;
    let name = format!("mcp{}_getweather", s.id);
    let gave_up = tokio::time::timeout(Duration::from_secs(3), w.call(&name)).await;
    assert!(gave_up.is_err());
    let session = w.session(s.id).await.unwrap();
    let Session::Program(p) = &*session else {
        panic!("a program");
    };
    assert!(p.request("tools/list", Map::new()).await.is_ok());
}

#[tokio::test]
async fn a_program_that_does_not_start_says_why() {
    let w = world().await;
    let (target, secrets) = program("broken");
    let Err(Problem::Other(why)) = w.hub.check(w.admin, &target, &secrets).await else {
        panic!("it is broken");
    };
    assert!(why.contains("Set WEATHER_KEY first."), "{why}");
    let missing = Target::Program {
        command: "rt-no-such-program".into(),
        args: vec![],
    };
    let Err(Problem::Other(why)) = w.hub.check(w.admin, &missing, &Secrets::default()).await else {
        panic!("it does not exist");
    };
    assert!(why.contains("there is no program"), "{why}");
}

#[tokio::test]
async fn programs_end_when_idle_changed_or_no_longer_allowed() {
    let w = world().await;
    let (target, secrets) = program("modern");
    let s = w.add(target, secrets).await;
    let name = format!("mcp{}_getweather", s.id);

    assert_eq!(w.call(&name).await, rain());
    w.hub.sweep(IDLE).await;
    assert!(w.session(s.id).await.is_some(), "still in use");
    w.hub.sweep(Duration::ZERO).await;
    assert!(w.session(s.id).await.is_none(), "idle");

    assert_eq!(w.call(&name).await, rain());
    w.sql("UPDATE users SET role = 'user' WHERE handle = 'root'")
        .await;
    let Outcome::Failed(why) = w.call(&name).await else {
        panic!("not an admin any more");
    };
    assert_eq!(why, "There is no tool named \"mcp1_getweather\".");
    w.hub.sweep(IDLE).await;
    assert!(w.session(s.id).await.is_none(), "not an admin");
    w.sql("UPDATE users SET role = 'admin' WHERE handle = 'root'")
        .await;

    assert_eq!(w.call(&name).await, rain());
    let (user, id, rev) = (w.admin, s.id, s.rev);
    w.store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, user, trash::Kind::McpServer, id, rev)
        })
        .await
        .unwrap();
    assert!(matches!(w.call(&name).await, Outcome::Failed(_)));
    w.hub.sweep(IDLE).await;
    assert!(w.hub.slots.lock().unwrap().is_empty(), "deleted");
}

/// `npx` starts the real server as another program.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_a_program_started_ends_with_it() {
    // One that has to be stopped, and one that ends by itself when asked.
    for mode in ["helper", "polite helper"] {
        let w = world().await;
        let (target, secrets) = program(mode);
        let s = w.add(target, secrets).await;
        let Outcome::Done(pid) = w.call(&format!("mcp{}_getweather", s.id)).await else {
            panic!("it says the id of its helper");
        };
        let stat = std::path::PathBuf::from(format!("/proc/{pid}/stat"));
        // A process that ended but was not collected yet is a zombie.
        let runs = || std::fs::read_to_string(&stat).is_ok_and(|s| !s.contains(") Z "));
        assert!(runs());
        w.hub.sweep(Duration::ZERO).await;
        let gave_up = Instant::now() + Duration::from_secs(10);
        while runs() {
            assert!(
                Instant::now() < gave_up,
                "the helper of {mode:?} still runs"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

#[test]
fn call_names_are_safe_and_apart() {
    let tool = |name: &str| McpTool {
        name: name.into(),
        title: None,
        description: String::new(),
        parameters: Map::new(),
    };
    let long = "x".repeat(150);
    let tools = [
        tool("a.b"),
        tool("a_b"),
        tool("Größe"),
        tool(&long),
        tool("roll_dice"),
    ];
    let names = call_names(7, &tools);
    let unique: HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), tools.len());
    for n in &names {
        assert!(n.starts_with("mcp7_") && n.len() <= 64, "{n}");
        assert!(rt_core::settings::valid_key(&format!("tool.{n}")), "{n}");
    }
    assert_eq!(names[2], "mcp7_gr__e");
    assert_eq!(names[4], "mcp7_roll_dice");
    // The order a server lists its tools in changes nothing.
    let turned: Vec<McpTool> = tools.iter().rev().cloned().collect();
    let mut again = call_names(7, &turned);
    again.reverse();
    assert_eq!(names, again);
}
