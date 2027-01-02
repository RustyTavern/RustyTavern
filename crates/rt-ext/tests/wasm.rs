// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions in the server, run for real: `guest/guest.wasm` tries what a
//! broken or hostile extension would (`scripts/build-guests` builds it).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures_util::future::{BoxFuture, join_all};

use rt_ext::mcp::Endpoint;
use rt_ext::wasm::{Call, Fault, For, Outside, Runner};
use rt_store::chats::AuthorKind;
use rt_store::conversation::{self as conv, NewTurn};
use rt_store::extensions::{self, NewExtension};
use rt_store::library::{self, NewVersion};
use rt_store::server_extensions::{self as rows, ProblemKind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};
use serde_json::{Value, json};

const GUEST: &[u8] = include_bytes!("guest/guest.wasm");
const ID: &str = "tester";

/// Lets everything through but `forbidden.test`: what the server refuses is
/// tested with the server.
#[derive(Default)]
struct Net {
    asked: AtomicUsize,
}

impl Outside for Net {
    fn client(&self, _: i64, url: url::Url) -> BoxFuture<'_, Result<Endpoint, String>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if url.host_str() == Some("forbidden.test") {
                return Err("the server says no".into());
            }
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap();
            Ok(Endpoint { client, url })
        })
    }

    fn notify(&self, _: i64) {}
}

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    runner: Arc<Runner>,
    net: Arc<Net>,
    alice: i64,
    bob: i64,
}

/// A server where Alice and Bob run the tester with these permissions.
async fn world(permissions: &[&str]) -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (alice, bob) = store
        .write(Durability::Full, |tx| {
            Ok((
                users::create(tx, "alice", None, Role::User)?.unwrap().id,
                users::create(tx, "bob", None, Role::User)?.unwrap().id,
            ))
        })
        .await
        .unwrap();
    let net = Arc::new(Net::default());
    let runner = Runner::new(store.clone(), net.clone()).unwrap();
    let w = World {
        _dir: dir,
        store,
        runner,
        net,
        alice,
        bob,
    };
    w.install(permissions, GUEST).await;
    w.runner.load(ID).await.unwrap();
    w
}

impl World {
    async fn install(&self, permissions: &[&str], wasm: &[u8]) {
        let mut needs: Vec<String> = permissions.iter().map(|p| p.to_string()).collect();
        needs.push(rows::SERVER.into());
        let new = NewExtension {
            id: ID.into(),
            name: "Tester".into(),
            version: "1.0.0".into(),
            description: String::new(),
            author: String::new(),
            needs,
            code: String::new(),
            server: Some(wasm.to_vec()),
            every_minutes: None,
            st: None,
        };
        let users = [self.alice, self.bob];
        self.store
            .write(Durability::Full, move |tx| {
                let old = extensions::get(tx, users[0], ID).map_or(0, |e| e.rev);
                extensions::install(tx, users[0], &new, old)?;
                for u in users {
                    let rev = extensions::get(tx, u, ID)?.user_rev;
                    extensions::set_enabled(tx, u, ID, true, &new.needs, rev)?;
                }
                Ok(())
            })
            .await
            .unwrap();
    }

    fn call(&self, what_for: For, plan: Value) -> Call {
        Call {
            user_id: self.alice,
            extension: ID.into(),
            permission: rows::SERVER,
            event: "route".into(),
            input: json!({ "input": plan }),
            chat_id: None,
            what_for,
        }
    }

    async fn run(&self, plan: Value) -> Result<Value, Fault> {
        self.runner.run(self.call(For::Route, plan)).await
    }

    async fn ok(&self, plan: Value) -> Value {
        self.run(plan).await.unwrap()
    }

    /// Runs what has to fail as the extension's fault.
    async fn wrong(&self, call: Call) -> (ProblemKind, String) {
        match self.runner.run(call).await {
            Err(Fault::Problem(p)) => (p.kind, p.detail),
            other => panic!("{other:?}"),
        }
    }

    /// What the extension got back from a function that refused it.
    async fn refused(&self, call: Call) -> String {
        let (kind, detail) = self.wrong(call).await;
        assert_eq!(kind, ProblemKind::Said, "{detail}");
        detail
    }

    async fn paused(&self) -> bool {
        let u = self.alice;
        let e = self.store.read(move |c| extensions::get(c, u, ID)).await;
        e.unwrap().paused
    }

    /// A chat of `user` with one message; the character, the chat and the
    /// message.
    async fn chat(&self, user: i64) -> (i64, i64, conv::MessageView) {
        self.store
            .write(Durability::Full, move |tx| {
                let card = json!({"spec": "chara_card_v2", "spec_version": "2.0",
                    "data": {"name": "Seraphina", "first_mes": "Welcome."}})
                .to_string();
                let new = NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: card.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                };
                let (character, _) = library::create_character(tx, user, false, &new)?;
                let chat = conv::create_chat(tx, user, character, None)?.chat_id;
                let turn = NewTurn {
                    images: &[],
                    author: AuthorKind::User,
                    author_id: None,
                    author_name: "Alice",
                    text: "Hello.",
                    parent_id: None,
                    heard_by: &[],
                    extra: None,
                };
                let said = conv::append(tx, user, chat, &turn)?.message;
                Ok((character, chat, said))
            })
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_call_gets_its_input_and_nothing_of_the_call_before() {
    let w = world(&[]).await;
    for _ in 0..2 {
        let j = w.ok(json!({"do": "echo", "n": 1})).await;
        assert_eq!(j["event"], "route");
        assert_eq!(j["input"]["input"]["n"], 1);
        assert_eq!(j["calls"], 1, "each call starts with fresh memory");
    }
}

#[tokio::test]
async fn code_that_never_ends_is_stopped_and_the_rest_goes_on() {
    let w = world(&[]).await;
    let start = Instant::now();
    // More loops than a small machine has cores.
    let stuck = ["loop", "loop", "loop", "sleep"].map(|what| {
        let call = w.call(For::Prompt, json!({ "do": what }));
        w.wrong(call)
    });
    // Bob's, because the calls that hang pause it for Alice.
    let mut fine = w.call(For::Route, json!({"do": "answer", "answer": 5}));
    fine.user_id = w.bob;
    let others = async {
        let mut slowest = Duration::ZERO;
        for _ in 0..20 {
            let start = Instant::now();
            assert_eq!(w.runner.run(fine.clone()).await.unwrap(), 5);
            slowest = slowest.max(start.elapsed());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        slowest
    };
    let (stuck, slowest) = tokio::join!(join_all(stuck), others);
    for (kind, detail) in stuck {
        assert_eq!((kind, detail.as_str()), (ProblemKind::Timeout, "3 seconds"));
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(8), "{took:?}");
    assert!(slowest < Duration::from_secs(2), "{slowest:?}");
}

#[tokio::test]
async fn a_crash_ends_one_call_and_says_why() {
    let w = world(&[]).await;
    let (kind, detail) = w.wrong(w.call(For::Route, json!({"do": "panic"}))).await;
    assert_eq!(kind, ProblemKind::Crashed);
    assert!(detail.contains("the test guest panicked"), "{detail}");
    assert_eq!(w.ok(json!({"do": "answer", "answer": 1})).await, 1);

    let (kind, detail) = w.wrong(w.call(For::Route, json!({"do": "fill"}))).await;
    assert_eq!((kind, detail.as_str()), (ProblemKind::Memory, "64 MB"));
    let (kind, _) = w.wrong(w.call(For::Route, json!({"do": "recurse"}))).await;
    assert_eq!(kind, ProblemKind::Crashed);
    let (kind, detail) = w.wrong(w.call(For::Route, json!({"do": "garbage"}))).await;
    assert_eq!(kind, ProblemKind::BadAnswer);
    assert!(detail.contains("not JSON"), "{detail}");
    let long = "x".repeat(rt_ext::wasm::MAX_ANSWER_BYTES);
    let plan = json!({"do": "answer", "answer": long});
    let (kind, _) = w.wrong(w.call(For::Route, plan)).await;
    assert_eq!(kind, ProblemKind::BadAnswer);
    // Neither the log nor what it writes to its error output grows forever.
    assert_eq!(w.ok(json!({"do": "shout"})).await, "done");
}

#[tokio::test]
async fn failures_in_a_row_pause_it_until_it_is_started_again() {
    let w = world(&[]).await;
    let crash = || w.wrong(w.call(For::Route, json!({"do": "panic"})));
    crash().await;
    crash().await;
    // One that works starts the count again.
    w.ok(json!({"do": "echo"})).await;
    crash().await;
    crash().await;
    assert!(!w.paused().await);
    crash().await;
    assert!(w.paused().await);
    match w.run(json!({"do": "echo"})).await {
        Err(Fault::Store(e)) => assert!(e.user_message().contains("Tester"), "{e}"),
        other => panic!("{other:?}"),
    }
    // For the one whose calls failed only.
    let mut call = w.call(For::Route, json!({"do": "answer", "answer": 1}));
    call.user_id = w.bob;
    assert_eq!(w.runner.run(call).await.unwrap(), 1);

    let u = w.alice;
    w.store
        .write(Durability::Full, move |tx| rows::restart(tx, u, ID))
        .await
        .unwrap();
    w.ok(json!({"do": "echo"})).await;

    // Saying no is an answer, and a broken one costs nobody time.
    for _ in 0..5 {
        w.refused(w.call(For::Route, json!({"do": "fail", "message": "No."})))
            .await;
        w.wrong(w.call(For::Route, json!({"do": "garbage"}))).await;
    }
    assert!(!w.paused().await);
}

#[tokio::test]
async fn the_system_interface_reaches_nothing() {
    static ADDR: OnceLock<String> = OnceLock::new();
    let w = world(&[]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = ADDR.get_or_init(|| listener.local_addr().unwrap().to_string());
    let j = w.ok(json!({"do": "system", "addr": addr})).await;
    let nothing = json!({"env": 0, "args": 0, "list": null, "read": null, "write": null,
        "tcp": null, "udp": null, "dns": null});
    assert_eq!(j, nothing);
    let came = tokio::time::timeout(Duration::from_millis(50), listener.accept()).await;
    assert!(came.is_err(), "it connected");
}

#[tokio::test]
async fn storage_is_its_own_and_needs_the_grant() {
    let w = world(&["storage"]).await;
    let set = |rev: i64| json!({"do": "set", "key": "k", "value": "[1]", "rev": rev});
    let rev = w.ok(set(0)).await.as_i64().unwrap();
    assert!(rev > 0);
    let stale = w.refused(w.call(For::Route, set(0))).await;
    assert!(stale.contains("changed"), "{stale}");
    let values = json!({"do": "values", "prefix": ""});
    assert_eq!(w.ok(values.clone()).await, json!([["k", "[1]", rev]]));
    let mut bobs = w.call(For::Route, values.clone());
    bobs.user_id = w.bob;
    assert_eq!(w.runner.run(bobs).await.unwrap(), json!([]));
    let plan = json!({"do": "set", "key": "k", "value": "{", "rev": rev});
    let bad = w.refused(w.call(For::Route, plan)).await;
    assert!(bad.contains("not JSON"), "{bad}");

    let w = world(&[]).await;
    for plan in [values, set(0)] {
        let why = w.refused(w.call(For::Route, plan)).await;
        assert!(why.contains("storage"), "{why}");
    }
}

#[tokio::test]
async fn chats_and_characters_need_grants_and_belong_to_the_user() {
    let w = world(&["chat:read", "chat:write", "characters:read"]).await;
    let (character, chat, said) = w.chat(w.alice).await;
    let (_, other_chat, other) = w.chat(w.alice).await;
    let (bobs_character, bobs_chat, _) = w.chat(w.bob).await;
    let on = |chat: i64, plan: Value| Call {
        chat_id: Some(chat),
        ..w.call(For::Route, plan)
    };
    let history = json!({"do": "history"});
    let page = w.runner.run(on(chat, history.clone())).await.unwrap();
    let text = |n: usize| page["messages"][n][3].clone();
    assert_eq!((text(0), text(1)), (json!("Welcome."), json!("Hello.")));
    w.refused(on(bobs_chat, history.clone())).await;
    let why = w.refused(w.call(For::Route, history.clone())).await;
    assert!(why.contains("no chat"), "{why}");

    let edit = |m: &conv::MessageView, rev: i64| json!({"do": "edit", "id": m.id, "rev": rev, "text": "Bye."});
    w.runner.run(on(chat, edit(&said, said.rev))).await.unwrap();
    let page = w.runner.run(on(chat, history.clone())).await.unwrap();
    assert_eq!(page["messages"][1][3], "Bye.");
    let stale = w.refused(on(chat, edit(&said, said.rev))).await;
    assert!(stale.contains("changed"), "{stale}");
    // Another chat of the same user is out of reach too.
    w.refused(on(chat, edit(&other, other.rev))).await;
    let page = w.runner.run(on(other_chat, history.clone())).await.unwrap();
    assert_eq!(page["messages"][1][3], "Hello.");

    let card = |id: i64| json!({"do": "character", "id": id});
    assert_eq!(w.ok(card(character)).await["data"]["name"], "Seraphina");
    w.refused(w.call(For::Route, card(bobs_character))).await;

    let w = world(&[]).await;
    let (character, chat, said) = w.chat(w.alice).await;
    for (plan, needs) in [
        (history, "chat:read"),
        (edit(&said, said.rev), "chat:write"),
        (card(character), "characters:read"),
    ] {
        let call = Call {
            chat_id: Some(chat),
            ..w.call(For::Route, plan)
        };
        let why = w.refused(call).await;
        assert!(why.contains(needs), "{why}");
    }
}

#[tokio::test]
async fn a_prompt_hook_cannot_change_the_chat_it_is_built_from() {
    let w = world(&["storage", "chat:write", rows::BEFORE_PROMPT]).await;
    let (_, chat, said) = w.chat(w.alice).await;
    let plan = json!({"do": "edit", "id": said.id, "rev": said.rev, "text": "Bye."});
    let set = json!({"do": "set", "key": "before-prompt", "value": plan.to_string()});
    w.ok(set).await;
    let call = Call {
        permission: rows::BEFORE_PROMPT,
        event: "before-prompt".into(),
        input: json!({}),
        chat_id: Some(chat),
        ..w.call(For::Prompt, Value::Null)
    };
    let why = w.refused(call).await;
    assert!(why.contains("while a prompt is being built"), "{why}");
}

#[tokio::test]
async fn only_granted_hosts_are_reached() {
    use axum::routing::any;
    let app = axum::Router::new()
        .route(
            "/hello",
            any(|h: axum::http::HeaderMap, body: String| async move {
                format!("{} {body}", h["x-key"].to_str().unwrap())
            }),
        )
        .route(
            "/away",
            any(|| async { axum::response::Redirect::to("http://elsewhere.test/") }),
        )
        .route("/big", any(|| async { "x".repeat(5 << 20) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let granted = format!("net:127.0.0.1:{port}");
    let w = world(&[&granted, "net:forbidden.test"]).await;
    let to = |path: &str| json!({"do": "fetch", "url": format!("http://127.0.0.1:{port}{path}")});
    let mut hello = to("/hello");
    hello["method"] = json!("POST");
    hello["headers"] = json!({"x-key": "k"});
    hello["body"] = json!("hi");
    assert_eq!(w.ok(hello).await, json!({"status": 200, "body": "k hi"}));
    // It sees the redirect and has to ask for the new address itself.
    assert_eq!(w.ok(to("/away")).await["status"], 303);
    let why = w.refused(w.call(For::Route, to("/big"))).await;
    assert!(why.contains("4 MB"), "{why}");
    let mut plan = to("/hello");
    plan["headers"] = json!({"Host": "internal.test"});
    let why = w.refused(w.call(For::Route, plan)).await;
    assert!(why.contains("host"), "{why}");
    let plan = json!({"do": "fetch", "url": "https://forbidden.test/"});
    let why = w.refused(w.call(For::Route, plan)).await;
    assert!(why.contains("the server says no"), "{why}");

    let before = w.net.asked.load(Ordering::SeqCst);
    for url in [
        "http://127.0.0.1/hello".to_string(),
        format!("http://localhost:{port}/hello"),
        "https://sub.forbidden.test/".into(),
        "https://forbidden.test:8443/".into(),
        "https://forbidden.test@elsewhere.test/".into(),
        "file:///etc/passwd".into(),
    ] {
        w.refused(w.call(For::Route, json!({"do": "fetch", "url": url})))
            .await;
    }
    assert_eq!(w.net.asked.load(Ordering::SeqCst), before);
}

#[tokio::test]
async fn turning_it_off_and_updating_it_count_at_once() {
    let w = world(&[]).await;
    w.ok(json!({"do": "echo"})).await;
    // The new file is broken, so the old one must not answer any more.
    w.install(&[], b"\0asm broken").await;
    let (kind, _) = w.wrong(w.call(For::Route, json!({"do": "echo"}))).await;
    assert_eq!(kind, ProblemKind::Unusable);
    w.install(&[], GUEST).await;
    w.ok(json!({"do": "echo"})).await;

    let u = w.alice;
    w.store
        .write(Durability::Full, move |tx| {
            let rev = extensions::get(tx, u, ID)?.user_rev;
            extensions::set_enabled(tx, u, ID, false, &[], rev)
        })
        .await
        .unwrap();
    assert!(matches!(
        w.run(json!({"do": "echo"})).await,
        Err(Fault::Store(_))
    ));
}

#[tokio::test]
async fn a_file_that_cannot_run_is_found_before_it_is_installed() {
    let w = world(&[]).await;
    w.runner.check(GUEST.to_vec()).await.unwrap();
    let clock = include_bytes!("../../../sdk/server/examples/story-clock/server.wasm");
    w.runner.check(clock.to_vec()).await.unwrap();
    for bad in [&b"(component)"[..], b"\0asm\x01\0\0\0", b"\0asm broken"] {
        let why = w.runner.check(bad.to_vec()).await.unwrap_err();
        assert!(!why.is_empty());
    }
}
