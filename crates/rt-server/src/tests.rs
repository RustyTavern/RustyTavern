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
}

async fn harness(mode: AuthMode) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    auth::prepare(&store, AuthMode::Local).await.unwrap();
    let app = router(AppState {
        store: store.clone(),
        auth: mode,
    });
    Harness {
        _dir: dir,
        store,
        app,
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
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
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
