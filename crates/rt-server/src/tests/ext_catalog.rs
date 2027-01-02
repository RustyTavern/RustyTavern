// SPDX-License-Identifier: AGPL-3.0-or-later

//! The extension catalog and installing from an address, against a site on
//! this machine: only what was reviewed or shown gets installed, checks
//! only notify, and an update that needs more waits for each user.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rt_ext::catalog::sha256;
use rt_ext::manifest::MAX_SERVER_BYTES;
use serde_json::{Value, json};

use super::*;
use crate::ext_catalog::{Catalog, watch_once};
use crate::net::Pace;

/// Sends a file in pieces, with a pause before each.
#[derive(Clone, Copy)]
struct Drip {
    piece: usize,
    pause: Duration,
    /// Then it sends nothing more, and keeps the connection open.
    stops_after: usize,
}

impl Drip {
    /// Nothing at all when it stops before the first byte.
    async fn answer(self, file: Vec<u8>) -> Body {
        if self.stops_after == 0 {
            std::future::pending::<()>().await;
        }
        self.body(file)
    }

    fn body(self, file: Vec<u8>) -> Body {
        Body::from_stream(futures_util::stream::unfold(0, move |sent| {
            let end = file.len().min(sent + self.piece);
            let piece = axum::body::Bytes::copy_from_slice(&file[sent..end]);
            async move {
                if piece.is_empty() {
                    return None;
                }
                if sent >= self.stops_after {
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(self.pause).await;
                Some((Ok::<_, std::io::Error>(piece), end))
            }
        }))
    }
}

/// A site whose files a test can change; also counts what was asked for.
#[derive(Clone, Default)]
struct Site {
    files: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    slow: Arc<Mutex<BTreeMap<String, Drip>>>,
    asked: Arc<Mutex<Vec<String>>>,
    url: String,
}

impl Site {
    async fn start() -> Site {
        let mut site = Site::default();
        let (files, asked) = (site.files.clone(), site.asked.clone());
        let slow = site.slow.clone();
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            let path = uri.path().to_string();
            asked.lock().unwrap().push(path.clone());
            let file = files.lock().unwrap().get(&path).cloned();
            let slow = slow.lock().unwrap().get(&path).copied();
            async move {
                let file = file.ok_or(StatusCode::NOT_FOUND)?;
                Ok::<_, StatusCode>(match slow {
                    Some(drip) => drip.answer(file).await,
                    None => file.into(),
                })
            }
        });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        site.url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        site
    }

    fn put(&self, path: &str, text: impl ToString) {
        self.put_bytes(path, text.to_string().as_bytes());
    }

    fn put_bytes(&self, path: &str, bytes: &[u8]) {
        let mut files = self.files.lock().unwrap();
        files.insert(path.into(), bytes.to_vec());
    }

    /// Sends this file slowly from now on, or at once again.
    fn drip(&self, path: &str, drip: Option<Drip>) {
        let mut slow = self.slow.lock().unwrap();
        match drip {
            Some(drip) => slow.insert(path.into(), drip),
            None => slow.remove(path),
        };
    }

    fn remove(&self, path: &str) {
        self.files.lock().unwrap().remove(path);
    }

    fn asked(&self, path: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|p| *p == path).count()
    }

    /// Lists `notes` at this version in the catalog, with its module.
    fn list(&self, version: &str, code: &str, permissions: &[&str]) {
        self.put("/notes.js", code);
        let entry = json!({"manifest": manifest("notes", version, permissions),
                           "module": "notes.js", "sha256": sha256(code.as_bytes())});
        self.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    }

    /// Lists `clock` in the catalog, with a module and this server part.
    fn list_clock(&self, version: &str, wasm: &[u8], permissions: &[&str]) {
        self.put("/clock.js", "export default 1;");
        self.put_bytes("/clock.wasm", wasm);
        let entry = json!({"manifest": clock(version, "clock.wasm", permissions),
                           "module": "clock.js", "sha256": sha256(b"export default 1;"),
                           "server": "clock.wasm", "server_sha256": sha256(wasm)});
        self.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    }

    async fn harness(&self, mode: AuthMode) -> Harness {
        self.harness_at(mode, Pace::BY_SIZE).await
    }

    /// With other limits on the time a download may take.
    async fn harness_at(&self, mode: AuthMode, pace: Pace) -> Harness {
        let mut catalog = Catalog::at(&format!("{}/index.json", self.url));
        catalog.pace = pace;
        harness_with(mode, |s| s.catalog = Arc::new(catalog)).await
    }
}

fn manifest(id: &str, version: &str, permissions: &[&str]) -> Value {
    json!({"id": id, "name": "Notes", "version": version, "sdk": "^0.1", "main": "main.js",
           "permissions": permissions})
}

/// The server part of `rt-ext`'s tests.
const GUEST: &[u8] = include_bytes!("../../../rt-ext/tests/guest/guest.wasm");

/// Another file that works the same: a custom section named `x` at the end.
fn other_guest() -> Vec<u8> {
    [GUEST, &[0, 2, 1, b'x']].concat()
}

fn clock(version: &str, file: &str, permissions: &[&str]) -> Value {
    json!({"id": "clock", "name": "Clock", "version": version, "sdk": "^0.1.1",
           "main": "clock.js", "server": {"file": file}, "permissions": permissions})
}

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (s, j) = post(h, path, body).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

/// The offer as the catalog page has it.
async fn offered(h: &Harness) -> Value {
    let (s, _, j) = send(&h.app, get("/api/extension-catalog?fresh=true", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["offers"][0].clone()
}

fn install_body(op: &str, from: Value, pin: &Value, base_rev: i64) -> Value {
    json!({"op_id": op, "from": from, "pin": pin, "base_rev": base_rev})
}

async fn installed(h: &Harness) -> Value {
    let (_, _, j) = send(&h.app, get("/api/extensions", None)).await;
    j[0].clone()
}

const INSTALL: &str = "/api/extension-offers/install";
const LOOK: &str = "/api/extension-offers";
const CHECK: &str = "/api/extension-updates/check";

#[tokio::test]
async fn a_catalog_extension_is_installed_as_shown() {
    let site = Site::start().await;
    site.list("1.0.0", "export default 1;", &["storage", "generate"]);
    let h = site.harness(AuthMode::Local).await;
    let offer = offered(&h).await;
    assert_eq!(offer["needs"], json!(["storage", "generate"]));
    assert_eq!(site.asked("/notes.js"), 0, "browsing downloads no module");

    let from = json!({"catalog": "notes"});
    let body = install_body("op-cat-0001", from.clone(), &offer["pin"], 0);
    let e = ok(&h, INSTALL, body.clone()).await;
    assert_eq!(e["version"], "1.0.0");
    assert_eq!(e["enabled"], false, "nobody has turned it on yet");
    assert_eq!(e["source"]["url"], Value::Null);

    // A retry gets the same answer, also when the site is gone by then.
    site.remove("/notes.js");
    site.remove("/index.json");
    assert_eq!(ok(&h, INSTALL, body).await, e);

    // Installing from files over it forgets the catalog.
    let files = json!({"op_id": "op-cat-0002", "manifest": manifest("notes", "1.0.0", &[]),
                       "code": "export default 2;", "base_rev": e["rev"]});
    let e = ok(&h, "/api/extensions", files).await;
    assert_eq!(e["source"], Value::Null);
}

#[tokio::test]
async fn a_file_that_is_not_the_reviewed_one_is_refused() {
    let site = Site::start().await;
    site.list("1.0.0", "export default 1;", &[]);
    let h = site.harness(AuthMode::Local).await;
    let offer = offered(&h).await;
    site.put("/notes.js", "export default 'other';");
    let from = json!({"catalog": "notes"});
    let body = install_body("op-cat-0001", from.clone(), &offer["pin"], 0);
    let (s, j) = post(&h, INSTALL, body).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["error"], "extension_download");
    assert_eq!(j["details"]["variant"], "hash");
    assert_eq!(installed(&h).await, Value::Null);

    // The catalog now lists something else than what was on screen.
    site.list("1.0.0", "export default 'other';", &["chat:read"]);
    let body = install_body("op-cat-0002", from, &offer["pin"], 0);
    let (s, j) = post(&h, INSTALL, body).await;
    assert_eq!((s, &j["error"]), (StatusCode::CONFLICT, &json!("conflict")));
    assert_eq!(installed(&h).await, Value::Null);
}

#[tokio::test]
async fn updates_only_notify_and_more_access_needs_a_new_grant() {
    let site = Site::start().await;
    site.list("1.0.0", "export default 1;", &["storage"]);
    let h = site.harness(AuthMode::Local).await;
    let from = json!({"catalog": "notes"});
    let pin = offered(&h).await["pin"].clone();
    let e = ok(
        &h,
        INSTALL,
        install_body("op-cat-0001", from.clone(), &pin, 0),
    )
    .await;
    let on =
        json!({"op_id": "op-cat-0002", "enabled": true, "granted": ["storage"], "base_rev": 0});
    ok(&h, "/api/extensions/notes/enabled", on).await;
    assert_eq!(
        ok(&h, CHECK, json!({})).await[0]["source"]["update"],
        Value::Null
    );

    site.list("1.1.0", "export default 2;", &["storage", "chat:write"]);
    // The weekly check has nothing to do yet.
    let asked = site.asked("/index.json");
    watch_once(&h.state).await;
    assert_eq!(site.asked("/index.json"), asked);
    h.store
        .write(Durability::Full, |c| {
            c.execute("UPDATE extension_sources SET checked_at = 0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let mut told = h.events.subscribe();
    watch_once(&h.state).await;
    assert!(told.try_recv().is_ok(), "open pages hear of it");
    let now = installed(&h).await;
    assert_eq!(now["version"], "1.0.0", "a check installs nothing");
    assert_eq!(now["allowed"], true);
    let update = json!({"version": "1.1.0", "adds": ["chat:write"]});
    assert_eq!(now["source"]["update"], update);

    // Finding the same again tells nobody; a site that is down keeps it.
    ok(&h, CHECK, json!({})).await;
    assert!(told.try_recv().is_err());
    site.put("/index.json", "<html>");
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["update"], update);
    assert!(
        j[0]["source"]["error"]
            .as_str()
            .unwrap()
            .contains("not a catalog")
    );

    site.list("1.1.0", "export default 2;", &["storage", "chat:write"]);
    let pin = offered(&h).await["pin"].clone();
    let stale = install_body("op-cat-0003", from.clone(), &pin, 1);
    assert_eq!(post(&h, INSTALL, stale).await.0, StatusCode::CONFLICT);
    let rev = e["rev"].as_i64().unwrap();
    let e = ok(&h, INSTALL, install_body("op-cat-0004", from, &pin, rev)).await;
    assert_eq!(e["source"]["update"], Value::Null);
    assert_eq!(
        (&e["enabled"], &e["allowed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(e["missing"], json!(["chat:write"]));
    let (s, _, _) = send(&h.app, get("/api/extensions/notes/code", None)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    site.put("/index.json", json!({"format": 1, "extensions": []}));
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["gone"], true);
}

#[tokio::test]
async fn a_server_part_from_the_catalog_is_installed_and_updated() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &["storage"]);
    let h = site.harness(AuthMode::Local).await;
    let offer = offered(&h).await;
    assert_eq!(offer["needs"], json!(["storage", "server"]));
    assert_eq!(site.asked("/clock.wasm"), 0, "browsing downloads no file");
    let from = json!({"catalog": "clock"});
    let body = install_body("op-srv-0001", from.clone(), &offer["pin"], 0);
    let e = ok(&h, INSTALL, body).await;
    assert_eq!((&e["ui"], &e["server"]), (&json!(true), &json!(true)));
    let stored: Vec<u8> = h
        .store
        .read(|c| Ok(c.query_row("SELECT server_code FROM extensions", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(stored == GUEST);
    let on = json!({"op_id": "op-srv-0002", "enabled": true, "granted": e["needs"],
                    "base_rev": 0});
    ok(&h, "/api/extensions/clock/enabled", on).await;
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["update"], Value::Null);

    // Only the server part is another one: that is an update too.
    site.list_clock("1.0.0", &other_guest(), &["storage"]);
    let j = ok(&h, CHECK, json!({})).await;
    let same = json!({"version": "1.0.0", "adds": []});
    assert_eq!(j[0]["source"]["update"], same);

    let more = ["storage", "hook:before-prompt"];
    site.list_clock("1.1.0", &other_guest(), &more);
    let j = ok(&h, CHECK, json!({})).await;
    let update = json!({"version": "1.1.0", "adds": ["hook:before-prompt"]});
    assert_eq!(j[0]["source"]["update"], update);
    assert_eq!(j[0]["allowed"], true, "a check installs nothing");
    let pin = offered(&h).await["pin"].clone();
    let rev = e["rev"].as_i64().unwrap();
    let e = ok(&h, INSTALL, install_body("op-srv-0003", from, &pin, rev)).await;
    assert_eq!(e["allowed"], false, "it waits for the user");
    assert_eq!(e["missing"], json!(["hook:before-prompt"]));
}

#[tokio::test]
async fn another_interval_is_shown_and_reported_as_an_update() {
    let site = Site::start().await;
    let list_every = |minutes: i64| {
        let mut manifest = clock("1.0.0", "clock.wasm", &["hook:schedule"]);
        manifest["server"]["every_minutes"] = json!(minutes);
        site.put("/clock.js", "export default 1;");
        site.put_bytes("/clock.wasm", GUEST);
        let entry = json!({"manifest": manifest,
                           "module": "clock.js", "sha256": sha256(b"export default 1;"),
                           "server": "clock.wasm", "server_sha256": sha256(GUEST)});
        site.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    };
    list_every(1440);
    let h = site.harness(AuthMode::Local).await;
    let offer = offered(&h).await;
    let from = json!({"catalog": "clock"});
    let body = install_body("op-int-0001", from.clone(), &offer["pin"], 0);
    let e = ok(&h, INSTALL, body).await;
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["update"], Value::Null);

    list_every(5);
    let j = ok(&h, CHECK, json!({})).await;
    let same = json!({"version": "1.0.0", "adds": []});
    assert_eq!(j[0]["source"]["update"], same);
    assert_eq!(j[0]["every_minutes"], 1440, "a check installs nothing");
    assert_eq!(offer["every_minutes"], 1440);
    let offer = offered(&h).await;
    assert_eq!(offer["every_minutes"], 5);

    let body = install_body(
        "op-int-0002",
        from,
        &offer["pin"],
        e["rev"].as_i64().unwrap(),
    );
    assert_eq!(ok(&h, INSTALL, body).await["every_minutes"], 5);
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["update"], Value::Null);
}

#[tokio::test]
async fn a_server_part_that_is_not_the_reviewed_one_stops_the_install() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &[]);
    let h = site.harness(AuthMode::Local).await;
    let pin = offered(&h).await["pin"].clone();
    let from = json!({"catalog": "clock"});
    let refused = async |op: &str| {
        let r = post(&h, INSTALL, install_body(op, from.clone(), &pin, 0)).await;
        assert_eq!(
            installed(&h).await,
            Value::Null,
            "nothing of it is installed"
        );
        r
    };

    site.put_bytes("/clock.wasm", &other_guest());
    let (s, j) = refused("op-srv-0001").await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["details"]["variant"], "hash");

    // The other way round, the module is the wrong one.
    site.put_bytes("/clock.wasm", GUEST);
    site.put("/clock.js", "export default 'other';");
    let (_, j) = refused("op-srv-0002").await;
    assert_eq!(j["details"]["variant"], "hash");

    site.put("/clock.js", "export default 1;");
    site.put_bytes("/clock.wasm", &vec![0; MAX_SERVER_BYTES + 1]);
    let (s, j) = refused("op-srv-0003").await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    let why = j["details"]["reason"].as_str().unwrap();
    assert!(why.contains("larger than 16384 KB"), "{why}");

    site.remove("/clock.wasm");
    assert_eq!(refused("op-srv-0004").await.0, StatusCode::NOT_FOUND);

    // Reviewed, but not something this server can run.
    site.list_clock("1.0.1", b"not wasm", &[]);
    let pin = offered(&h).await["pin"].clone();
    let body = install_body("op-srv-0005", from.clone(), &pin, 0);
    let (s, j) = post(&h, INSTALL, body).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("not a WASM file"));
    assert_eq!(installed(&h).await, Value::Null);
}

/// A site may be silent for a second, and the largest server part gets this
/// much longer in all.
fn short(more: Duration) -> Pace {
    let speed = MAX_SERVER_BYTES as u128 / more.as_millis() * 1000;
    Pace {
        silence: Duration::from_secs(1),
        bytes_per_sec: NonZeroU32::new(speed as u32),
    }
}

#[tokio::test]
async fn a_slow_download_that_keeps_moving_finishes() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &[]);
    let pace = short(Duration::from_secs(60));
    let h = site.harness_at(AuthMode::Local, pace).await;
    let pin = offered(&h).await["pin"].clone();
    let drip = Drip {
        piece: GUEST.len().div_ceil(12),
        pause: Duration::from_millis(150),
        stops_after: usize::MAX,
    };
    site.drip("/clock.wasm", Some(drip));

    let started = Instant::now();
    let body = install_body("op-slow-0001", json!({"catalog": "clock"}), &pin, 0);
    let e = ok(&h, INSTALL, body).await;
    assert_eq!(e["server"], true);
    assert!(started.elapsed() > pace.silence, "the test was not slow");
}

#[tokio::test]
async fn a_download_that_stops_halfway_fails_and_can_be_retried() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &[]);
    let pace = short(Duration::from_secs(600));
    let h = site.harness_at(AuthMode::Local, pace).await;
    let pin = offered(&h).await["pin"].clone();
    let drip = Drip {
        piece: GUEST.len().div_ceil(4),
        pause: Duration::ZERO,
        stops_after: GUEST.len() / 2,
    };
    site.drip("/clock.wasm", Some(drip));

    let body = install_body("op-slow-0001", json!({"catalog": "clock"}), &pin, 0);
    let (s, j) = tokio::time::timeout(Duration::from_secs(60), post(&h, INSTALL, body.clone()))
        .await
        .expect("it ends long before the limit on the total time");
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["details"]["reason"], "the site stopped sending the file");
    assert_eq!(installed(&h).await, Value::Null);

    site.drip("/clock.wasm", None);
    let e = ok(&h, INSTALL, body).await;
    assert_eq!(installed(&h).await["rev"], e["rev"]);
}

#[tokio::test]
async fn a_site_that_never_answers_does_not_get_the_time_of_a_large_file() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &[]);
    let pace = short(Duration::from_secs(600));
    let h = site.harness_at(AuthMode::Local, pace).await;
    let pin = offered(&h).await["pin"].clone();
    let drip = Drip {
        piece: 1,
        pause: Duration::ZERO,
        stops_after: 0,
    };
    site.drip("/clock.wasm", Some(drip));

    let body = install_body("op-slow-0001", json!({"catalog": "clock"}), &pin, 0);
    let (s, j) = tokio::time::timeout(Duration::from_secs(30), post(&h, INSTALL, body))
        .await
        .expect("it ends long before the limit on the total time");
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["details"]["reason"], "it took too long");
}

#[tokio::test]
async fn a_download_that_would_take_forever_ends_at_the_total_limit() {
    let site = Site::start().await;
    site.list_clock("1.0.0", GUEST, &[]);
    let pace = short(Duration::from_secs(1));
    let h = site.harness_at(AuthMode::Local, pace).await;
    let pin = offered(&h).await["pin"].clone();
    let drip = Drip {
        piece: 1,
        pause: Duration::from_millis(50),
        stops_after: usize::MAX,
    };
    site.drip("/clock.wasm", Some(drip));

    let started = Instant::now();
    let body = install_body("op-slow-0001", json!({"catalog": "clock"}), &pin, 0);
    let (s, j) = tokio::time::timeout(Duration::from_secs(60), post(&h, INSTALL, body))
        .await
        .expect("there is a limit on the total time");
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert_eq!(j["details"]["reason"], "it took too long");
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "the size counts"
    );
    assert_eq!(installed(&h).await, Value::Null);
}

#[test]
fn the_largest_server_part_arrives_at_one_megabit_per_second() {
    let needed = Duration::from_secs(MAX_SERVER_BYTES as u64 * 8 / 1_000_000);
    let total = Pace::BY_SIZE.total(MAX_SERVER_BYTES);
    assert!(total > needed, "{total:?} for what needs {needed:?}");
    assert!(total < Duration::from_secs(10 * 60), "{total:?}");
    let small = Pace::BY_SIZE.total(rt_ext::catalog::MAX_MANIFEST_BYTES);
    assert!(small <= Duration::from_secs(61), "{small:?}");
}

#[tokio::test]
async fn an_entry_without_the_hash_of_its_server_part_is_unusable() {
    let site = Site::start().await;
    let entry = json!({"manifest": clock("1.0.0", "clock.wasm", &[]), "module": "clock.js",
                       "sha256": sha256(b""), "server": "clock.wasm"});
    site.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    let h = site.harness(AuthMode::Local).await;
    let (_, _, j) = send(&h.app, get("/api/extension-catalog", None)).await;
    assert_eq!(j["offers"], json!([]));
    let why = j["unusable"][0]["reason"].as_str().unwrap();
    assert!(why.contains("server_sha256"), "{why}");
}

#[tokio::test]
async fn a_server_part_at_an_address_comes_from_the_same_site() {
    let (site, other) = (Site::start().await, Site::start().await);
    let h = harness_with(AuthMode::Local, |s| {
        s.catalog = Arc::new(Catalog::at("off"))
    })
    .await;
    // Both may be contacted, so only the rule about the site is left.
    for (op, url) in [("op-srv-0001", &site.url), ("op-srv-0002", &other.url)] {
        let approve = json!({"op_id": op, "url": url});
        ok(&h, "/api/endpoints/approve", approve).await;
    }
    let look = json!({"from": {"url": format!("{}/x/", site.url)}});
    site.put("/x/clock.js", "export default 1;");
    other.put_bytes("/x/part.wasm", GUEST);
    let elsewhere = format!("{}/x/part.wasm", other.url);
    site.put("/x/manifest.json", clock("1.0.0", &elsewhere, &[]));
    let (s, j) = post(&h, LOOK, look.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(j["message"].as_str().unwrap().contains("server.file"));
    assert_eq!(other.asked("/x/part.wasm"), 0);
    assert_eq!(site.asked("/x/clock.js"), 0);

    site.put("/x/manifest.json", clock("1.0.0", "part.wasm", &[]));
    site.put_bytes("/x/part.wasm", &vec![0; MAX_SERVER_BYTES + 1]);
    let (s, j) = post(&h, LOOK, look.clone()).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
    assert!(j["message"].as_str().unwrap().contains("larger than"));

    site.put_bytes("/x/part.wasm", GUEST);
    let offer = ok(&h, LOOK, look.clone()).await;
    // The server part changed after the admin looked.
    site.put_bytes("/x/part.wasm", &other_guest());
    let body = install_body("op-srv-0003", look["from"].clone(), &offer["pin"], 0);
    assert_eq!(post(&h, INSTALL, body).await.0, StatusCode::CONFLICT);
    assert_eq!(installed(&h).await, Value::Null);
    site.put_bytes("/x/part.wasm", GUEST);
    let body = install_body("op-srv-0004", look["from"].clone(), &offer["pin"], 0);
    assert_eq!(ok(&h, INSTALL, body).await["server"], true);

    site.put_bytes("/x/part.wasm", &other_guest());
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["update"]["version"], "1.0.0");
}

#[tokio::test]
async fn an_address_works_like_the_catalog_once_it_may_be_contacted() {
    let site = Site::start().await;
    // No catalog, and so nothing the operator vouches for.
    let h = harness_with(AuthMode::Local, |s| {
        s.catalog = Arc::new(Catalog::at("off"))
    })
    .await;
    let (_, _, j) = send(&h.app, get("/api/extension-catalog", None)).await;
    assert_eq!(j, json!({"off": true, "offers": [], "unusable": []}));

    site.put("/x/manifest.json", manifest("notes", "1.0.0", &["storage"]));
    site.put("/x/main.js", "export default 1;");
    let from = json!({"url": format!("{}/x/", site.url)});
    let look = json!({"from": from});
    let (s, j) = post(&h, LOOK, look.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["error"], "endpoint_not_approved");
    assert_eq!(site.asked("/x/manifest.json"), 0);
    let approve = json!({"op_id": "op-cat-0000", "url": site.url});
    ok(&h, "/api/endpoints/approve", approve).await;

    let offer = ok(&h, LOOK, look).await;
    assert_eq!(offer["version"], "1.0.0");
    // The module changed after the admin looked.
    site.put("/x/main.js", "export default 'other';");
    let body = install_body("op-cat-0001", from.clone(), &offer["pin"], 0);
    assert_eq!(post(&h, INSTALL, body).await.0, StatusCode::CONFLICT);
    site.put("/x/main.js", "export default 1;");
    let body = install_body("op-cat-0002", from, &offer["pin"], 0);
    let e = ok(&h, INSTALL, body).await;
    assert_eq!(e["source"]["url"], format!("{}/x/manifest.json", site.url));

    site.put("/x/main.js", "export default 3;");
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(
        j[0]["source"]["update"],
        json!({"version": "1.0.0", "adds": []})
    );
    // Another extension at that address is not an update of this one.
    site.put("/x/manifest.json", manifest("other", "9.0.0", &[]));
    let j = ok(&h, CHECK, json!({})).await;
    assert_eq!(j[0]["source"]["gone"], true);
    assert_eq!(j[0]["source"]["update"], Value::Null);
}

#[tokio::test]
async fn a_catalog_entry_cannot_lead_the_server_into_the_local_network() {
    let (site, inside) = (Site::start().await, Site::start().await);
    inside.put("/secret.js", "export default 1;");
    let entry = json!({"manifest": manifest("notes", "1.0.0", &[]),
                       "module": format!("{}/secret.js", inside.url),
                       "sha256": sha256(b"export default 1;")});
    site.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    let h = site.harness(AuthMode::Local).await;
    let pin = offered(&h).await["pin"].clone();
    let body = install_body("op-cat-0001", json!({"catalog": "notes"}), &pin, 0);
    let (s, j) = post(&h, INSTALL, body).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("endpoint_internal"))
    );
    assert_eq!(inside.asked("/secret.js"), 0);

    // Nor can its server part, when the module is on the catalog's own site.
    site.list_clock("1.0.0", GUEST, &[]);
    inside.put_bytes("/clock.wasm", GUEST);
    let entry = json!({"manifest": clock("1.0.0", "clock.wasm", &[]), "module": "clock.js",
                       "sha256": sha256(b"export default 1;"),
                       "server": format!("{}/clock.wasm", inside.url),
                       "server_sha256": sha256(GUEST)});
    site.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    let pin = offered(&h).await["pin"].clone();
    let body = install_body("op-cat-0002", json!({"catalog": "clock"}), &pin, 0);
    let (s, j) = post(&h, INSTALL, body).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("endpoint_internal"))
    );
    assert_eq!(inside.asked("/clock.wasm"), 0);
}

#[tokio::test]
async fn only_an_admin_browses_and_installs() {
    let site = Site::start().await;
    site.list("1.0.0", "export default 1;", &[]);
    let h = site.harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    let rin = rin.as_deref();
    let from = json!({"catalog": "notes"});
    let install = install_body("op-cat-0001", from.clone(), &json!("x"), 0);
    for req in [
        get("/api/extension-catalog", rin),
        post_json(LOOK, json!({"from": from}), true, rin),
        post_json(INSTALL, install, true, rin),
        post_json(CHECK, json!({}), true, rin),
    ] {
        let (s, _, j) = send(&h.app, req).await;
        assert_eq!(
            (s, &j["error"]),
            (StatusCode::FORBIDDEN, &json!("admin_only"))
        );
    }
    assert_eq!(site.asked("/index.json"), 0);

    // Others see what an admin installed, but not where it came from.
    set_password(&h.store, LOCAL_USER, "admin password").await;
    let (_, admin) = login(&h.app, LOCAL_USER, "admin password").await;
    let admin = admin.as_deref();
    let (_, _, j) = send(&h.app, get("/api/extension-catalog", admin)).await;
    let install = install_body(
        "op-cat-0002",
        json!({"catalog": "notes"}),
        &j["offers"][0]["pin"],
        0,
    );
    let (s, _, e) = send(&h.app, post_json(INSTALL, install, true, admin)).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert!(e["source"].is_object());
    let (_, _, j) = send(&h.app, get("/api/extensions", rin)).await;
    assert_eq!(j[0]["id"], "notes");
    assert_eq!(j[0]["source"], Value::Null);
}

#[tokio::test]
async fn an_included_extension_needs_no_site_and_waits_for_an_update() {
    let site = Site::start().await;
    let h = site.harness(AuthMode::Local).await;
    let (s, _, offers) = send(&h.app, get(LOOK, None)).await;
    assert_eq!(s, StatusCode::OK, "{offers}");
    let offer = &offers[0];
    assert_eq!(
        (&offer["id"], &offer["site"]),
        (&json!("card-creator"), &json!(""))
    );
    let from = json!({"catalog": "card-creator"});
    let body = install_body("op-inc-0001", from.clone(), &offer["pin"], 0);
    let e = ok(&h, INSTALL, body).await;
    assert_eq!(e["enabled"], false, "nobody has turned it on yet");
    ok(&h, CHECK, json!({})).await;
    crate::ext_catalog::check_included(&h.state).await;
    assert_eq!(installed(&h).await["source"]["update"], Value::Null);

    // As an older version of the program installed it.
    h.store
        .write(Durability::Full, |c| {
            c.execute_batch(
                "UPDATE extensions SET version = '0.0.1';
                 UPDATE extension_sources SET sha256 = 'old';",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    crate::ext_catalog::check_included(&h.state).await;
    let now = installed(&h).await;
    assert_eq!(now["version"], "0.0.1", "a check installs nothing");
    assert_eq!(now["source"]["update"]["version"], offer["version"]);
    assert_eq!(
        site.asked("/index.json"),
        0,
        "nothing of this asks the catalog"
    );
}

#[tokio::test]
async fn an_update_shows_what_changed_since_the_installed_version() {
    const LOG: &str = "## 1.2.0\n- two\n## 1.1.0\n- one\n## 1.0.0\n- first\n";
    let site = Site::start().await;
    let h = site.harness(AuthMode::Local).await;
    let lists = |version: &str, hash: &str| {
        let code = "export default 1;";
        site.put("/notes.js", code);
        let entry = json!({"manifest": manifest("notes", version, &[]),
                           "module": "notes.js", "sha256": sha256(code.as_bytes()),
                           "changelog": "CHANGELOG.md", "changelog_sha256": hash});
        site.put("/index.json", json!({"format": 1, "extensions": [entry]}));
    };
    site.put("/CHANGELOG.md", LOG);
    lists("1.0.0", &sha256(LOG.as_bytes()));
    let from = json!({"catalog": "notes"});
    let look = json!({"from": from.clone()});
    let offer = offered(&h).await;
    assert_eq!(
        ok(&h, LOOK, look.clone()).await["changes"],
        json!([]),
        "not installed"
    );
    let body = install_body("op-log-0001", from, &offer["pin"], 0);
    ok(&h, INSTALL, body).await;

    lists("1.2.0", &sha256(LOG.as_bytes()));
    offered(&h).await;
    assert_eq!(
        ok(&h, LOOK, look.clone()).await["changes"],
        json!([{"version": "1.2.0", "text": "- two"}, {"version": "1.1.0", "text": "- one"}])
    );
    // Not the reviewed file, then none at all: no notes, and no error.
    site.put("/CHANGELOG.md", "## 1.2.0\nother\n");
    assert_eq!(ok(&h, LOOK, look.clone()).await["changes"], json!([]));
    site.remove("/CHANGELOG.md");
    assert_eq!(ok(&h, LOOK, look).await["changes"], json!([]));
}

#[tokio::test]
async fn an_address_shows_the_notes_next_to_the_manifest() {
    let site = Site::start().await;
    let h = site.harness(AuthMode::Local).await;
    let at = |version: &str| {
        site.put("/mine/manifest.json", manifest("notes", version, &[]));
        site.put("/mine/main.js", "export default 1;");
    };
    at("1.0.0");
    let url = format!("{}/mine/", site.url);
    let approve = json!({"op_id": "op-log-0000", "url": site.url});
    ok(&h, "/api/endpoints/approve", approve).await;
    let look = json!({"from": {"url": url.clone()}});
    let offer = ok(&h, LOOK, look.clone()).await;
    let body = install_body("op-log-0001", json!({"url": url.clone()}), &offer["pin"], 0);
    let e = ok(&h, INSTALL, body).await;

    at("1.1.0");
    // Without the file, and with one that is too large, the update works.
    let offer = ok(&h, LOOK, look.clone()).await;
    assert_eq!(offer["changes"], json!([]));
    site.put("/mine/CHANGELOG.md", "## 1.1.0\n".repeat(40_000));
    assert_eq!(ok(&h, LOOK, look.clone()).await["changes"], json!([]));
    site.put("/mine/CHANGELOG.md", "## 1.1.0\n<b>bold</b>\n");
    let offer = ok(&h, LOOK, look).await;
    assert_eq!(
        offer["changes"],
        json!([{"version": "1.1.0", "text": "<b>bold</b>"}])
    );
    let body = install_body(
        "op-log-0002",
        json!({"url": url}),
        &offer["pin"],
        e["rev"].as_i64().unwrap(),
    );
    assert_eq!(ok(&h, INSTALL, body).await["version"], "1.1.0");
}
