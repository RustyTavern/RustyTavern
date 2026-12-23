// SPDX-License-Identifier: AGPL-3.0-or-later

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};
use tower::ServiceExt;

use super::*;
use crate::auth::{CSRF_HEADER, LOCAL_USER};

struct Harness {
    _dir: tempfile::TempDir,
    store: Store,
    app: Router,
    events: EventHub,
    tokens: std::sync::Arc<crate::tokens::TokenCache>,
    /// For driving background work (the watcher) directly.
    state: AppState,
}

impl Harness {
    fn state_tokens(&self) -> &crate::tokens::TokenCache {
        &self.tokens
    }
}

async fn harness(mode: AuthMode) -> Harness {
    harness_with(mode, |_| {}).await
}

/// A harness whose state can be adjusted first (for example, card sites
/// pointed at a local stand-in).
async fn harness_with(mode: AuthMode, adjust: impl FnOnce(&mut AppState)) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let mut state = AppState::new(store.clone(), mode);
    adjust(&mut state);
    let events = state.events.clone();
    let tokens = state.tokens.clone();
    let app = router(state.clone());
    Harness {
        _dir: dir,
        store,
        app,
        events,
        tokens,
        state,
    }
}

async fn add_user(store: &Store, handle: &'static str, password: &'static str) {
    let hash = auth::hash_password(password).unwrap();
    store
        .write(Durability::Full, move |tx| {
            users::create(tx, handle, Some(&hash), Role::User)?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn set_password(store: &Store, handle: &'static str, password: &'static str) {
    let hash = auth::hash_password(password).unwrap();
    store
        .write(Durability::Full, move |tx| {
            let user = users::by_handle(tx, handle)?.unwrap();
            users::set_password(tx, user.id, &hash)?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn send(
    app: &Router,
    req: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json = if body.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (status, headers, json)
}

fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::get(path);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::empty()).unwrap()
}

fn post_json(
    path: &str,
    body: serde_json::Value,
    csrf: bool,
    cookie: Option<&str>,
) -> Request<Body> {
    let mut b = Request::post(path).header(header::CONTENT_TYPE, "application/json");
    if csrf {
        b = b.header(CSRF_HEADER, "1");
    }
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

async fn login(app: &Router, handle: &str, password: &str) -> (StatusCode, Option<String>) {
    let (status, headers, _) = send(
        app,
        post_json(
            "/api/auth/login",
            serde_json::json!({"handle": handle, "password": password}),
            true,
            None,
        ),
    )
    .await;
    let cookie = headers
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    (status, cookie)
}

#[tokio::test]
async fn health_needs_no_login() {
    let h = harness(AuthMode::Required).await;
    let (status, _, json) = send(&h.app, get("/api/health", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ok");
    assert_eq!(json["version"], rt_core::VERSION);
}

#[tokio::test]
async fn first_start_creates_the_local_account() {
    let h = harness(AuthMode::Local).await;
    let (status, _, json) = send(&h.app, get("/api/auth/me", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["handle"], LOCAL_USER);
    assert_eq!(json["admin"], true);
}

#[tokio::test]
async fn local_account_with_a_password_must_log_in() {
    let h = harness(AuthMode::Local).await;
    set_password(&h.store, LOCAL_USER, "pw").await;
    let (status, _, json) = send(&h.app, get("/api/auth/me", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["error"], "auth_required");
    let (status, cookie) = login(&h.app, LOCAL_USER, "pw").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = send(&h.app, get("/api/auth/me", cookie.as_deref())).await;
    assert_eq!(status, StatusCode::OK);
}

fn with_host(mut req: Request<Body>, host: &str) -> Request<Body> {
    req.headers_mut()
        .insert(header::HOST, host.parse().unwrap());
    req
}

#[tokio::test]
async fn local_mode_refuses_foreign_host_names() {
    // DNS rebinding: a website's name resolving to 127.0.0.1 must not get
    // the passwordless default account.
    let h = harness(AuthMode::Local).await;
    for host in [
        "evil.example:8800",
        "evil.example",
        "192.168.1.5:8800",
        "localhost.evil.example",
    ] {
        let (status, _, json) = send(&h.app, with_host(get("/api/auth/me", None), host)).await;
        assert_eq!(status, StatusCode::MISDIRECTED_REQUEST, "{host}");
        assert_eq!(json["error"], "host_not_allowed", "{host}");
        let (status, _, _) = send(
            &h.app,
            with_host(
                post_json("/api/tags", serde_json::json!({}), true, None),
                host,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::MISDIRECTED_REQUEST, "write via {host}");
        // The page itself is the same public file for everyone, so it is
        // served; only the API, which holds the data, refuses.
        let res = h
            .app
            .clone()
            .oneshot(with_host(get("/api/characters", None), host))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::MISDIRECTED_REQUEST,
            "read via {host}"
        );
    }
}

#[tokio::test]
async fn local_mode_answers_its_own_names() {
    let h = harness(AuthMode::Local).await;
    for host in [
        "127.0.0.1:8800",
        "localhost:8800",
        "LOCALHOST",
        "[::1]:8800",
    ] {
        let (status, _, json) = send(&h.app, with_host(get("/api/auth/me", None), host)).await;
        assert_eq!(status, StatusCode::OK, "{host}");
        assert_eq!(json["handle"], LOCAL_USER);
    }
    // No Host header at all: not a browser.
    let (status, _, _) = send(&h.app, get("/api/auth/me", None)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn required_mode_serves_any_host_name() {
    // Phones, LAN names and proxies use many names; sessions protect this
    // mode, so the guard stays out of the way.
    let h = harness(AuthMode::Required).await;
    let (status, _, json) = send(
        &h.app,
        with_host(get("/api/auth/me", None), "rusty.lan:8800"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["error"], "auth_required");
}

#[tokio::test]
async fn remote_mode_requires_a_session() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "correct horse").await;

    let (status, _, _) = send(&h.app, get("/api/auth/me", None)).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "no local auto-login when remote"
    );

    let (status, cookie) = login(&h.app, "RIN", "correct horse").await;
    assert_eq!(status, StatusCode::OK);
    let cookie = cookie.unwrap();
    let (status, _, json) = send(&h.app, get("/api/auth/me", Some(&cookie))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["handle"], "rin");
    assert_eq!(json["admin"], false);
}

#[tokio::test]
async fn wrong_password_and_unknown_user_fail_the_same_way() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "right").await;
    let (a, cookie_a) = login(&h.app, "rin", "wrong").await;
    let (b, cookie_b) = login(&h.app, "nobody", "wrong").await;
    let (c, _) = login(&h.app, LOCAL_USER, "").await;
    assert_eq!(a, StatusCode::UNAUTHORIZED);
    assert_eq!(b, StatusCode::UNAUTHORIZED);
    assert_eq!(
        c,
        StatusCode::UNAUTHORIZED,
        "a passwordless account never logs in remotely"
    );
    assert!(cookie_a.is_none() && cookie_b.is_none());
}

#[tokio::test]
async fn state_changes_need_the_csrf_header() {
    let h = harness(AuthMode::Local).await;
    let (status, _, json) = send(
        &h.app,
        post_json(
            "/api/auth/login",
            serde_json::json!({"handle": "x", "password": "y"}),
            false,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "csrf");
}

#[tokio::test]
async fn logout_ends_the_session() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "pw").await;
    let (_, cookie) = login(&h.app, "rin", "pw").await;
    let cookie = cookie.unwrap();
    let (status, headers, _) = send(
        &h.app,
        post_json(
            "/api/auth/logout",
            serde_json::json!({}),
            true,
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let (status, _, _) = send(&h.app, get("/api/auth/me", Some(&cookie))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn session_cookie_is_http_only() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "pw").await;
    let (status, headers, _) = send(
        &h.app,
        post_json(
            "/api/auth/login",
            serde_json::json!({"handle": "rin", "password": "pw"}),
            true,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
}

#[tokio::test]
async fn remote_start_is_refused_while_an_account_has_no_password() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let err = auth::prepare(&store, AuthMode::Required).await.unwrap_err();
    assert!(err.to_string().contains("default"));
    set_password(&store, LOCAL_USER, "pw").await;
    auth::prepare(&store, AuthMode::Required).await.unwrap();
}

#[test]
fn handles() {
    assert!(auth::valid_handle("rin"));
    assert!(auth::valid_handle("a.b-c_1"));
    assert!(!auth::valid_handle(""));
    assert!(!auth::valid_handle("Rin"));
    assert!(!auth::valid_handle(".hidden"));
    assert!(!auth::valid_handle("../x"));
    assert!(!auth::valid_handle(&"a".repeat(33)));
}

#[test]
fn listen_address_picks_the_mode() {
    assert_eq!(
        AuthMode::for_listen_addr("127.0.0.1".parse().unwrap()),
        AuthMode::Local
    );
    assert_eq!(
        AuthMode::for_listen_addr("::1".parse().unwrap()),
        AuthMode::Local
    );
    assert_eq!(
        AuthMode::for_listen_addr("0.0.0.0".parse().unwrap()),
        AuthMode::Required
    );
    assert_eq!(
        AuthMode::for_listen_addr("192.168.1.5".parse().unwrap()),
        AuthMode::Required
    );
}

async fn emit(store: &Store, user: i64, n: i64) {
    store
        .write(Durability::Full, move |tx| {
            rt_store::sync::emit(
                tx,
                user,
                "test",
                "t/1",
                Some(n),
                &serde_json::json!({ "n": n }),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn local_user_id(store: &Store) -> i64 {
    store
        .read(|c| users::by_handle(c, LOCAL_USER))
        .await
        .unwrap()
        .unwrap()
        .id
}

/// Reads SSE frames until `n` data lines arrived, or fails after 5 s.
async fn read_sse(body: &mut Body, n: usize) -> Vec<String> {
    let mut data = Vec::new();
    let mut buf = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while data.len() < n {
        let frame = tokio::time::timeout_at(deadline, body.frame())
            .await
            .expect("event arrived in time")
            .unwrap()
            .unwrap();
        if let Ok(bytes) = frame.into_data() {
            buf.push_str(std::str::from_utf8(&bytes).unwrap());
            while let Some(end) = buf.find("\n\n") {
                let block: String = buf.drain(..end + 2).collect();
                data.extend(
                    block
                        .lines()
                        .filter_map(|l| l.strip_prefix("data: ").or(l.strip_prefix("data:")))
                        .map(str::to_string),
                );
            }
        }
    }
    data
}

#[tokio::test]
async fn sync_returns_missed_events() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    for n in 1..=3 {
        emit(&h.store, me, n).await;
    }
    let (status, _, json) = send(&h.app, get("/api/sync?since=1", None)).await;
    assert_eq!(status, StatusCode::OK);
    let events = json["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["payload"]["n"], 2);
    assert_eq!(json["resync"], false);
}

#[tokio::test]
async fn event_stream_replays_then_goes_live() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    emit(&h.store, me, 1).await;
    emit(&h.store, me, 2).await;

    let res = h
        .app
        .clone()
        .oneshot(get("/api/events?since=1", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut body = res.into_body();
    let first = read_sse(&mut body, 1).await;
    let ev: serde_json::Value = serde_json::from_str(&first[0]).unwrap();
    assert_eq!(ev["payload"]["n"], 2, "replays only what the client missed");

    emit(&h.store, me, 3).await;
    h.events.notify(me);
    let live = read_sse(&mut body, 1).await;
    let ev: serde_json::Value = serde_json::from_str(&live[0]).unwrap();
    assert_eq!(ev["payload"]["n"], 3);
}

// #437: a proxy that holds a response until body bytes arrive must get some
// at once, before any event exists.
#[tokio::test]
async fn event_stream_sends_bytes_before_any_event() {
    let h = harness(AuthMode::Local).await;
    let res = h
        .app
        .clone()
        .oneshot(get("/api/events?since=999999", None))
        .await
        .unwrap();
    let mut body = res.into_body();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
        .await
        .expect("first bytes arrive at once")
        .unwrap()
        .unwrap();
    let bytes = frame.into_data().unwrap();
    assert!(std::str::from_utf8(&bytes).unwrap().starts_with(':'));
}

#[tokio::test]
async fn event_stream_resumes_from_last_event_id() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    for n in 1..=3 {
        emit(&h.store, me, n).await;
    }
    let req = Request::get("/api/events?since=0")
        .header("last-event-id", "2")
        .body(Body::empty())
        .unwrap();
    let res = h.app.clone().oneshot(req).await.unwrap();
    let mut body = res.into_body();
    let got = read_sse(&mut body, 1).await;
    let ev: serde_json::Value = serde_json::from_str(&got[0]).unwrap();
    assert_eq!(ev["payload"]["n"], 3);
}

#[test]
fn store_errors_map_to_codes_and_outcomes() {
    use crate::error::{ApiError, Outcome};
    let e = ApiError::from(rt_store::StoreError::Conflict {
        what: "chat 1".into(),
        current_rev: 5,
        current: Some(serde_json::json!({"title": "x"})),
    });
    assert_eq!(e.status, StatusCode::CONFLICT);
    assert_eq!(e.error, "conflict");
    assert_eq!(e.current_rev, Some(5));
    assert_eq!(e.outcome, Outcome::NotApplied);
    let e = ApiError::from(rt_store::StoreError::WriterGone);
    assert_eq!(e.outcome, Outcome::MayHaveRun);
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["outcome"], "may_have_run");
    assert_eq!(
        ApiError::from(rt_store::StoreError::NotFound("chat 9".into())).status,
        StatusCode::NOT_FOUND
    );
}

fn post_local(path: &str, body: serde_json::Value) -> Request<Body> {
    post_json(path, body, true, None)
}

#[tokio::test]
async fn settings_save_per_key_and_conflict_on_stale_rev() {
    let h = harness(AuthMode::Local).await;
    let set = |op: &str, key: &str, value: serde_json::Value, base: i64| {
        post_local(
            "/api/settings",
            serde_json::json!({
                "op_id": op,
                "changes": [{"scope": "preset:1", "key": key, "value": value, "base_rev": base}]
            }),
        )
    };
    let (s, _, j) = send(
        &h.app,
        set("op-set-0001", "temp", serde_json::json!(0.7), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["revs"], serde_json::json!([1]));
    // Retrying the same op is a no-op that returns the first answer.
    let (s, _, j) = send(
        &h.app,
        set("op-set-0001", "temp", serde_json::json!(0.7), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["revs"], serde_json::json!([1]));
    // A stale tab gets 409 with the current value.
    let (s, _, j) = send(
        &h.app,
        set("op-set-0002", "temp", serde_json::json!(2.0), 0),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["error"], "conflict");
    assert_eq!(j["current_rev"], 1);
    assert_eq!(j["current"], serde_json::json!(0.7));

    let (s, _, j) = send(&h.app, get("/api/settings?scope=preset:1", None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["entries"]["temp"]["value"], serde_json::json!(0.7));

    let (s, _, j) = send(
        &h.app,
        get("/api/settings/resolve?scopes=user,preset:1", None),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["temp"]["from"], "preset:1");

    let (s, _, j) = send(&h.app, get("/api/settings?scope=tab:1", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(j["outcome"], "not_applied");
}

#[tokio::test]
async fn a_failed_change_applies_none_of_the_batch() {
    let h = harness(AuthMode::Local).await;
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/settings",
            serde_json::json!({
                "op_id": "op-batch-001",
                "changes": [
                    {"scope": "user", "key": "a", "value": 1, "base_rev": 0},
                    {"scope": "user", "key": "b", "value": 2, "base_rev": 5}
                ]
            }),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, _, j) = send(&h.app, get("/api/settings?scope=user", None)).await;
    assert_eq!(j["entries"], serde_json::json!({}));
}

#[tokio::test]
async fn extension_state_round_trips() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/ext/memory/state",
            serde_json::json!({"op_id": "op-ext-0001", "key": "job.1", "value": {"chunk": 3}, "base_rev": 0, "ttl_secs": 3600}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(j["rev"], 1);
    let (_, _, j) = send(&h.app, get("/api/ext/memory/state", None)).await;
    assert_eq!(j["job.1"]["value"]["chunk"], 3);
}

#[tokio::test]
async fn trash_delete_restore_and_purge() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let chat = h
        .store
        .write(Durability::Full, move |tx| {
            rt_store::chats::create_chat(
                tx,
                &rt_store::chats::NewChat {
                    user_id: me,
                    kind: rt_store::chats::ChatKind::Solo,
                    group_id: None,
                    title: "Tavern night",
                    metadata: None,
                    created_at: 1,
                },
            )
        })
        .await
        .unwrap();
    let body = |op: &str, base: Option<i64>| serde_json::json!({"op_id": op, "kind": "chat", "id": chat, "base_rev": base});
    let (s, _, j) = send(
        &h.app,
        post_local("/api/trash/delete", body("op-trash-001", None)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, _, j) = send(
        &h.app,
        post_local("/api/trash/delete", body("op-trash-002", Some(1))),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, j) = send(&h.app, get("/api/trash", None)).await;
    assert_eq!(j[0]["name"], "Tavern night");
    assert_eq!(j[0]["kind"], "chat");
    let (s, _, _) = send(
        &h.app,
        post_local("/api/trash/restore", body("op-trash-003", None)),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, _, j) = send(&h.app, get("/api/trash", None)).await;
    assert_eq!(j, serde_json::json!([]));
    // Purging something not in the trash is refused.
    let (s, _, _) = send(
        &h.app,
        post_local("/api/trash/purge", body("op-trash-004", None)),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn maintenance_pass_runs_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let state = AppState::new(store.clone(), AuthMode::Local);
    maintain(&state).await;
    assert_eq!(
        store.snapshots().unwrap().len(),
        1,
        "first start wrote the local account"
    );
    maintain(&state).await;
    assert_eq!(
        store.snapshots().unwrap().len(),
        1,
        "idle database is not copied again"
    );

    // An old op record for the pass to prune: its own cleanup is not a
    // reason to copy the database next hour (issue #424).
    store
        .write(Durability::Full, |tx| {
            tx.execute(
                "INSERT INTO ops (op_id, result, applied_at) VALUES ('op-old-0001', '{}', 0)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let newest = || store.snapshots().unwrap()[0].path.clone();
    let before = newest();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    maintain(&state).await;
    let after_insert = newest();
    assert_ne!(after_insert, before, "the op record was a change");
    maintain(&state).await;
    maintain(&state).await;
    assert_eq!(newest(), after_insert, "pruning alone takes no snapshot");
}

/// A tiny HTTP server on 127.0.0.1 standing in for a model backend.
async fn backend() -> std::net::SocketAddr {
    use axum::response::Redirect;
    let app = Router::new()
        .route("/ok", axum::routing::get(|| async { "pong" }))
        .route(
            "/redir",
            axum::routing::get(|| async { Redirect::temporary("http://169.254.169.254/") }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn outgoing_requests_need_approval_and_are_pinned() {
    let h = harness(AuthMode::Local).await;
    let addr = backend().await;
    let url = format!("http://{addr}/ok");
    let state = AppState::new(h.store.clone(), AuthMode::Local);
    let admin = h
        .store
        .read(|c| users::by_handle(c, LOCAL_USER))
        .await
        .unwrap()
        .unwrap();

    let err = net::guard(&state, &admin, &url).await.err().unwrap();
    assert_eq!(err.error, "endpoint_not_approved");
    assert_eq!(err.details.unwrap()["origin"], format!("http://{addr}"));

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-1", "url": url}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let g = net::guard(&state, &admin, &url).await.unwrap();
    let body = g
        .client
        .get(g.url.clone())
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(body, "pong");

    // Redirects are returned, never followed (here: to cloud metadata).
    let g = net::guard(&state, &admin, &format!("http://{addr}/redir"))
        .await
        .unwrap();
    let res = g.client.get(g.url.clone()).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);

    let (_, _, j) = send(&h.app, get("/api/endpoints", None)).await;
    assert_eq!(j[0]["by_admin"], true);
}

#[tokio::test]
async fn link_local_is_never_allowed() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-2", "url": "http://169.254.169.254/latest/meta-data"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["error"], "endpoint_forbidden");
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-3", "url": "file:///etc/passwd"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
}

#[tokio::test]
async fn non_admins_cannot_reach_internal_addresses() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "rin", "pw").await;
    let (_, cookie) = login(&h.app, "rin", "pw").await;
    let cookie = cookie.unwrap();
    let addr = backend().await;

    let (s, _, j) = send(
        &h.app,
        post_json(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-4", "url": format!("http://{addr}/")}),
            true,
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["error"], "endpoint_internal");

    let (s, _, j) = send(
        &h.app,
        post_json(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-5", "url": "https://example.com/", "all_users": true}),
            true,
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["error"], "admin_required");

    // A public-looking name the user approved that resolves to this machine
    // is caught when the request is made.
    let rin = h
        .store
        .read(|c| users::by_handle(c, "rin"))
        .await
        .unwrap()
        .unwrap();
    let origin = format!("http://localhost:{}", addr.port());
    let rin_id = rin.id;
    let o = origin.clone();
    h.store
        .write(Durability::Full, move |tx| {
            rt_store::endpoints::approve(tx, &o, Some(rin_id), rin_id, false)
        })
        .await
        .unwrap();
    let state = AppState::new(h.store.clone(), AuthMode::Required);
    let err = net::guard(&state, &rin, &format!("{origin}/ok"))
        .await
        .err()
        .unwrap();
    assert_eq!(err.error, "endpoint_internal");
}

#[tokio::test]
async fn responses_carry_security_headers() {
    let h = harness(AuthMode::Local).await;
    let (_, headers, _) = send(&h.app, get("/api/health", None)).await;
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
}

async fn add_character(store: &Store, user: i64) -> i64 {
    store
        .write(Durability::Full, move |tx| {
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: br#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Seraphina","first_mes":"Welcome."}}"#,
                    v2_companion: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn chat_flow_over_http() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/personas",
            serde_json::json!({"op_id": "op-persona-1", "name": "Rin", "pronouns": "she/her"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["is_default"], true);
    let persona = j["id"].as_i64().unwrap();

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            serde_json::json!({"op_id": "op-chat-0001", "character_id": character}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let chat = j["chat_id"].as_i64().unwrap();

    let path = format!("/api/chats/{chat}/messages");
    let (s, _, j) = send(
        &h.app,
        post_local(
            &path,
            serde_json::json!({"op_id": "op-send-0001", "text": "Hi!"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["message"]["author_name"], "Rin");
    assert_eq!(j["message"]["extra"]["persona_id"], persona);
    let msg = j["message"]["id"].as_i64().unwrap();
    // The retry of a send that timed out does not post twice.
    let (_, _, again) = send(
        &h.app,
        post_local(
            &path,
            serde_json::json!({"op_id": "op-send-0001", "text": "Hi!"}),
        ),
    )
    .await;
    assert_eq!(again["message"]["id"], msg);

    let edit = format!("/api/messages/{msg}/edit");
    let (s, _, _) = send(
        &h.app,
        post_local(
            &edit,
            serde_json::json!({"op_id": "op-edit-0001", "base_rev": 1, "text": "Hello!"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, j) = send(
        &h.app,
        post_local(
            &edit,
            serde_json::json!({"op_id": "op-edit-0002", "base_rev": 1, "text": "stale"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["current"]["parts"][0]["content"], "Hello!");

    let (s, _, j) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    assert_eq!(s, StatusCode::OK);
    let texts: Vec<_> = j["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["parts"][0]["content"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(texts, ["Welcome.", "Hello!"]);

    let (_, _, list) = send(&h.app, get("/api/chats?q=sera", None)).await;
    assert_eq!(list[0]["last_preview"], "Hello!");
    assert_eq!(list[0]["member_ids"], serde_json::json!([character]));

    let (_, _, p) = send(&h.app, get(&format!("/api/chats/{chat}/persona"), None)).await;
    assert_eq!(p["name"], "Rin");
}

/// Picking a run of messages in the middle deletes only those: later
/// messages stay on the path, a retried op_id changes nothing, a stale
/// revision is a conflict and restore brings the run back in place (#479).
#[tokio::test]
async fn delete_a_middle_range_and_restore_it() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            serde_json::json!({"op_id": "op-range-chat", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let path = format!("/api/chats/{chat}/messages");
    let mut sent = Vec::new();
    for (i, text) in ["one", "two", "three", "four"].iter().enumerate() {
        let (s, _, j) = send(
            &h.app,
            post_local(
                &path,
                serde_json::json!({"op_id": format!("op-range-send-{i}"), "text": text}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        sent.push((
            j["message"]["id"].as_i64().unwrap(),
            j["message"]["rev"].as_i64().unwrap(),
        ));
    }
    let texts = |j: &serde_json::Value| -> Vec<String> {
        j["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["parts"][0]["content"].as_str().unwrap().to_string())
            .collect()
    };

    let del = format!("/api/chats/{chat}/messages/delete");
    let body = serde_json::json!({"op_id": "op-range-del", "items": [
        {"id": sent[1].0, "base_rev": sent[1].1},
        {"id": sent[2].0, "base_rev": sent[2].1},
    ]});
    let (s, _, first) = send(&h.app, post_local(&del, body.clone())).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let (_, _, j) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    assert_eq!(texts(&j), ["Welcome.", "one", "four"]);

    // The retry of a delete that timed out answers the same and changes nothing.
    let (s, _, again) = send(&h.app, post_local(&del, body)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again, first);

    // A new delete with the revision from before is a conflict, not a silent win.
    let (s, _, _) = send(
        &h.app,
        post_local(
            &del,
            serde_json::json!({"op_id": "op-range-stale", "items": [
                {"id": sent[3].0, "base_rev": sent[3].1 - 1},
            ]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages/restore"),
            serde_json::json!({"op_id": "op-range-restore", "ids": [sent[1].0, sent[2].0]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, j) = send(&h.app, get(&format!("/api/chats/{chat}"), None)).await;
    assert_eq!(texts(&j), ["Welcome.", "one", "two", "three", "four"]);
}

#[tokio::test]
async fn persona_avatar_upload() {
    let h = harness(AuthMode::Local).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/personas",
            serde_json::json!({"op_id": "op-persona-2", "name": "Rin"}),
        ),
    )
    .await;
    let id = j["id"].as_i64().unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(b"not decoded, only stored");
    let req = Request::post(format!(
        "/api/personas/{id}/avatar?op_id=op-avatar-01&base_rev=1"
    ))
    .header(CSRF_HEADER, "1")
    .body(Body::from(png.clone()))
    .unwrap();
    let (s, _, j) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["avatar_hash"], blake3::hash(&png).to_hex().to_string());
    let req = Request::post(format!(
        "/api/personas/{id}/avatar?op_id=op-avatar-02&base_rev=2"
    ))
    .header(CSRF_HEADER, "1")
    .body(Body::from("not an image"))
    .unwrap();
    let (s, _, _) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn connections_probe_save_and_count() {
    let h = harness(AuthMode::Local).await;
    let fake = rt_gen::fake::FakeKobold::start(&["Hi"], std::time::Duration::ZERO).await;
    let url = format!("{}/api/v1", fake.url());

    let (s, _, j) = send(
        &h.app,
        post_local("/api/connections/probe", serde_json::json!({"url": url})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    assert_eq!(j["error"], "endpoint_not_approved");

    send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-k", "url": url}),
        ),
    )
    .await;
    let (s, _, j) = send(
        &h.app,
        post_local("/api/connections/probe", serde_json::json!({"url": url})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["caps"]["kind"], "koboldcpp");
    assert_eq!(j["base_url"], format!("{}/", fake.url()));

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/connections",
            serde_json::json!({"op_id": "op-conn-0001", "url": url}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["name"], "Fake-7B");
    assert_eq!(j["caps"]["context_length"], 8192);
    let id = j["id"].as_i64().unwrap();

    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/connections/{id}/update"),
            serde_json::json!({"op_id": "op-conn-0002", "base_rev": 1, "name": "My Kobold"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["rev"], 2);
    let (s, _, _) = send(
        &h.app,
        post_local(
            &format!("/api/connections/{id}/update"),
            serde_json::json!({"op_id": "op-conn-0003", "base_rev": 1, "name": "stale"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/connections/{id}/tokens"),
            serde_json::json!({"text": "a b c d"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["tokens"], 4);

    let (_, _, list) = send(&h.app, get("/api/connections", None)).await;
    assert_eq!(list[0]["name"], "My Kobold");

    // Nothing answers here once approved: the error says the backend is down.
    let dead = "http://127.0.0.1:9";
    send(
        &h.app,
        post_local(
            "/api/endpoints/approve",
            serde_json::json!({"op_id": "op-approve-d", "url": dead}),
        ),
    )
    .await;
    let (s, _, j) = send(
        &h.app,
        post_local("/api/connections/probe", serde_json::json!({"url": dead})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{j}");
    assert_eq!(j["error"], "backend_unreachable");
}

mod admin;
mod archive;
mod backends;
mod card_folder;
mod character_shelves;
mod chat_shelves;
mod cleanup;
mod copy;
mod devices;
mod drop;
mod extensions;
mod generation;
mod inbox;
mod interop;
mod jsonl;
mod library;
mod lore_entries;
mod message_versions;
mod presets;
mod quick_replies;
mod regex_scripts;
mod safemode;
mod search;
mod sources;
mod tags;
mod themes;
mod tls;
mod updates;
mod window;
