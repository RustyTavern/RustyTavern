// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTPS with a supplied certificate, Secure cookies and proxy headers
//! (OPS-06).

use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;

use super::*;
use crate::tls::{TlsListener, load_config};

/// A self-signed certificate for `localhost`, written as PEM files the way
/// a user would supply them.
struct SelfSigned {
    dir: tempfile::TempDir,
    cert_der: Vec<u8>,
}

impl SelfSigned {
    fn new() -> Self {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cert.pem"), made.cert.pem()).unwrap();
        std::fs::write(dir.path().join("key.pem"), made.signing_key.serialize_pem()).unwrap();
        SelfSigned {
            dir,
            cert_der: made.cert.der().to_vec(),
        }
    }

    fn cert(&self) -> PathBuf {
        self.dir.path().join("cert.pem")
    }

    fn key(&self) -> PathBuf {
        self.dir.path().join("key.pem")
    }
}

/// Serves the harness over HTTPS on a free port and returns the port.
async fn serve_https(h: &Harness, files: &SelfSigned) -> u16 {
    let config = load_config(&files.cert(), &files.key()).unwrap();
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = tcp.local_addr().unwrap().port();
    let listener = TlsListener::new(tcp, config).unwrap();
    let app = h.app.clone();
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

/// A client that trusts only the test certificate, so a passing request
/// proves the server presented it.
fn client(files: &SelfSigned) -> reqwest::Client {
    let cert = reqwest::Certificate::from_der(&files.cert_der).unwrap();
    reqwest::Client::builder()
        .tls_certs_only([cert])
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

#[tokio::test]
async fn health_and_event_stream_work_over_https() {
    let files = SelfSigned::new();
    let h = harness(AuthMode::Local).await;
    let user = local_user_id(&h.store).await;
    emit(&h.store, user, 1).await;
    let port = serve_https(&h, &files).await;
    let client = client(&files);
    let base = format!("https://localhost:{port}");

    let res = client
        .get(format!("{base}/api/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let health: serde_json::Value = res.json().await.unwrap();
    assert_eq!(health["status"], "ok");

    let res = client
        .get(format!("{base}/api/events?since=0"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["content-type"], "text/event-stream");
    assert_eq!(res.headers()["x-accel-buffering"], "no");
    let mut body = res.bytes_stream();
    let mut seen = String::new();
    // One stored event, then one emitted while the stream is open: both the
    // catch-up and the live path cross the TLS connection.
    while !seen.contains("\"n\":1") {
        seen.push_str(std::str::from_utf8(&body.next().await.unwrap().unwrap()).unwrap());
    }
    emit(&h.store, user, 2).await;
    h.events.notify(user);
    while !seen.contains("\"n\":2") {
        seen.push_str(std::str::from_utf8(&body.next().await.unwrap().unwrap()).unwrap());
    }
}

#[tokio::test]
async fn plain_http_on_the_https_port_does_not_stop_the_server() {
    let files = SelfSigned::new();
    let h = harness(AuthMode::Local).await;
    let port = serve_https(&h, &files).await;

    let plain = reqwest::Client::new()
        .get(format!("http://localhost:{port}/api/health"))
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    assert!(plain.is_err(), "plain HTTP must not be answered");

    let res = client(&files)
        .get(format!("https://localhost:{port}/api/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
}

#[test]
fn a_missing_certificate_file_is_named_with_the_fix() {
    let files = SelfSigned::new();
    let missing = files.dir.path().join("nope.pem");
    let err = load_config(&missing, &files.key()).unwrap_err().to_string();
    assert!(
        err.contains("nope.pem") && err.contains("--tls-cert"),
        "{err}"
    );

    let err = load_config(&files.cert(), &missing)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("nope.pem") && err.contains("--tls-key"),
        "{err}"
    );
}

#[test]
fn invalid_certificate_files_are_named_with_the_fix() {
    let files = SelfSigned::new();
    let junk = files.dir.path().join("junk.pem");
    std::fs::write(&junk, "not a certificate").unwrap();

    let err = load_config(&junk, &files.key()).unwrap_err().to_string();
    assert!(
        err.contains("junk.pem") && err.contains("BEGIN CERTIFICATE"),
        "{err}"
    );

    let err = load_config(&files.cert(), &junk).unwrap_err().to_string();
    assert!(
        err.contains("junk.pem") && err.contains("PRIVATE KEY"),
        "{err}"
    );

    // The two files given the wrong way round.
    let err = load_config(&files.key(), &files.cert())
        .unwrap_err()
        .to_string();
    assert!(err.contains("key.pem") && err.contains("swapped"), "{err}");

    // A valid key that belongs to another certificate.
    let other = SelfSigned::new();
    let err = load_config(&files.cert(), &other.key())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cert.pem") && err.contains("key.pem") && err.contains("belongs"),
        "{err}"
    );
}

async fn login_cookie(transport: Transport, forwarded_proto: Option<&str>) -> String {
    let h = harness_with(AuthMode::Required, |s| s.transport = transport).await;
    add_user(&h.store, "rin", "pw").await;
    let mut req = post_json(
        "/api/auth/login",
        serde_json::json!({"handle": "rin", "password": "pw"}),
        true,
        None,
    );
    if let Some(proto) = forwarded_proto {
        req.headers_mut()
            .insert("x-forwarded-proto", proto.parse().unwrap());
    }
    let (status, headers, _) = send(&h.app, req).await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();

    // Logging out must clear the cookie with the same attributes, or the
    // browser keeps the Secure one.
    let session = cookie.split(';').next().unwrap();
    let mut req = post_json(
        "/api/auth/logout",
        serde_json::json!({}),
        true,
        Some(session),
    );
    if let Some(proto) = forwarded_proto {
        req.headers_mut()
            .insert("x-forwarded-proto", proto.parse().unwrap());
    }
    let (_, headers, _) = send(&h.app, req).await;
    let cleared = headers[header::SET_COOKIE].to_str().unwrap();
    assert_eq!(cleared.contains("; Secure"), cookie.contains("; Secure"));
    cookie
}

#[tokio::test]
async fn session_cookie_is_secure_with_tls() {
    let tls = Transport {
        tls: true,
        trust_proxy: false,
        ..Transport::default()
    };
    assert!(login_cookie(tls, None).await.contains("; Secure"));
    assert!(
        !login_cookie(Transport::default(), None)
            .await
            .contains("Secure")
    );
}

#[tokio::test]
async fn the_windows_listener_never_marks_the_cookie_secure() {
    // Not with a certificate on the public port, and not on the word of a
    // proxy header, which can only reach this listener from this machine.
    let window = Transport {
        tls: true,
        trust_proxy: true,
        window: true,
    };
    assert!(!login_cookie(window, None).await.contains("Secure"));
    assert!(!login_cookie(window, Some("https")).await.contains("Secure"));
}

#[tokio::test]
async fn the_windows_listener_answers_only_to_loopback_names() {
    // The public port takes any name once passwords are required; the
    // window's listener has no reason to.
    let h = harness_with(AuthMode::Required, |s| s.transport.window = true).await;
    let (status, _, _) = send(&h.app, get_with("/api/auth/me", "host", "evil.example")).await;
    assert_eq!(status, StatusCode::MISDIRECTED_REQUEST);
    let (status, _, _) = send(&h.app, get_with("/api/auth/me", "host", "127.0.0.1:8801")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_pairing_code_made_in_the_window_uses_the_https_address() {
    let h = harness_with(AuthMode::Required, |s| {
        s.transport.tls = true;
        s.transport.window = true;
        s.listen = Some("10.0.0.5:8800".parse().unwrap());
    })
    .await;
    add_user(&h.store, "rin", "pw").await;
    let (_, rin) = login(&h.app, "rin", "pw").await;
    let req = post_json(
        "/api/devices/pair",
        serde_json::json!({}),
        true,
        rin.as_deref(),
    );
    let (status, _, made) = send(&h.app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        made["reach"]["origins"],
        serde_json::json!(["https://10.0.0.5:8800"])
    );
}

#[tokio::test]
async fn forwarded_headers_count_only_when_trusted() {
    // The default trusts nothing a client sends.
    let cookie = login_cookie(Transport::default(), Some("https")).await;
    assert!(!cookie.contains("Secure"), "{cookie}");

    let trusted = Transport {
        tls: false,
        trust_proxy: true,
        ..Transport::default()
    };
    assert!(
        login_cookie(trusted, Some("https"))
            .await
            .contains("; Secure")
    );
    assert!(
        login_cookie(trusted, Some("https, http"))
            .await
            .contains("; Secure")
    );
    assert!(!login_cookie(trusted, Some("http")).await.contains("Secure"));
    assert!(!login_cookie(trusted, None).await.contains("Secure"));
}

#[test]
fn a_trusted_proxy_requires_passwords_even_on_localhost() {
    let localhost = "127.0.0.1".parse().unwrap();
    let trusted = Transport {
        tls: false,
        trust_proxy: true,
        ..Transport::default()
    };
    assert_eq!(
        AuthMode::for_listener(localhost, trusted),
        AuthMode::Required
    );
    assert_eq!(
        AuthMode::for_listener(localhost, Transport::default()),
        AuthMode::Local
    );
    // HTTPS does not relax the rule for other addresses.
    let tls = Transport {
        tls: true,
        trust_proxy: false,
        ..Transport::default()
    };
    assert_eq!(
        AuthMode::for_listener("0.0.0.0".parse().unwrap(), tls),
        AuthMode::Required
    );
}

fn get_with(path: &str, name: &'static str, value: &str) -> Request<Body> {
    let mut req = get(path, None);
    req.headers_mut().insert(name, value.parse().unwrap());
    req
}

#[tokio::test]
async fn an_untrusted_proxy_closes_the_passwordless_account() {
    let h = harness(AuthMode::Local).await;
    // Straight from this machine: open, as a desktop install expects.
    let (status, _, _) = send(&h.app, get("/api/auth/me", None)).await;
    assert_eq!(status, StatusCode::OK);

    for (name, value) in [
        ("x-forwarded-for", "203.0.113.7"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-host", "tavern.example.com"),
        ("forwarded", "for=203.0.113.7;proto=https"),
        ("x-real-ip", "203.0.113.7"),
        ("via", "1.1 proxy"),
        // A proxy may forward for a browser on the same machine; the header
        // alone decides, because its value is not trusted here.
        ("x-forwarded-for", "127.0.0.1"),
    ] {
        let (status, _, json) = send(&h.app, get_with("/api/auth/me", name, value)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
        assert_eq!(json["error"], "proxy_untrusted", "{name}");
        let message = json["message"].as_str().unwrap();
        assert!(message.contains("--trust-proxy"), "{message}");
        assert!(message.contains("user passwd"), "{message}");
    }

    // Data routes and writes are closed the same way.
    let (status, _, json) = send(
        &h.app,
        get_with("/api/characters", "x-forwarded-for", "203.0.113.7"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["error"], "proxy_untrusted");
    let mut req = post_json("/api/auth/logout", serde_json::json!({}), true, None);
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
    let (status, _, _) = send(&h.app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Health stays open so a proxy's own checks keep working.
    let (status, _, _) = send(
        &h.app,
        get_with("/api/health", "x-forwarded-for", "203.0.113.7"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_password_session_works_through_an_untrusted_proxy() {
    // The proxy only closes the passwordless path: once the account has a
    // password, logging in through the proxy works without --trust-proxy.
    let h = harness(AuthMode::Local).await;
    set_password(&h.store, LOCAL_USER, "pw").await;
    let (status, _, json) = send(
        &h.app,
        get_with("/api/auth/me", "x-forwarded-for", "203.0.113.7"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["error"], "auth_required");

    let (status, cookie) = login(&h.app, LOCAL_USER, "pw").await;
    assert_eq!(status, StatusCode::OK);
    let mut req = get("/api/auth/me", cookie.as_deref());
    req.headers_mut()
        .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
    let (status, _, json) = send(&h.app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["handle"], LOCAL_USER);
}

#[tokio::test]
async fn pairing_over_https_gives_https_addresses_and_a_secure_cookie() {
    let h = harness_with(AuthMode::Required, |s| {
        s.transport.tls = true;
        s.listen = Some("10.0.0.5:8800".parse().unwrap());
    })
    .await;
    add_user(&h.store, "rin", "pw").await;
    let (_, rin) = login(&h.app, "rin", "pw").await;
    let (status, _, made) = send(
        &h.app,
        post_json(
            "/api/devices/pair",
            serde_json::json!({}),
            true,
            rin.as_deref(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        made["reach"]["origins"],
        serde_json::json!(["https://10.0.0.5:8800"])
    );

    let (status, headers, _) = send(
        &h.app,
        post_json(
            "/api/auth/pair",
            serde_json::json!({"code": made["code"], "name": "phone"}),
            true,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("; Secure"), "{cookie}");
}
