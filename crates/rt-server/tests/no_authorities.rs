// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real program starts and works on a Linux system without a list of
//! certificate authorities (#1101). Only https fails there, and the error says
//! what to install.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// Kills the server when the test ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts a headless server without a list. Returns its address and the rest
/// of its log once it listens.
fn start(dir: &std::path::Path) -> (Server, String, mpsc::Receiver<String>) {
    let list = dir.join("list.pem");
    std::fs::write(&list, "").unwrap();
    let no_certs = dir.join("empty");
    std::fs::create_dir(&no_certs).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustytavern"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("RUSTYTAVERN_") {
            command.env_remove(name);
        }
    }
    let mut server = Server(
        command
            .args(["--headless", "--port", "0", "--data-dir"])
            .arg(dir.join("data"))
            .env("SSL_CERT_FILE", list)
            .env("SSL_CERT_DIR", no_certs)
            .env("RUST_LOG", "info")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let log = BufReader::new(server.0.stdout.take().unwrap());
    let (send, lines) = mpsc::channel();
    // Reads to the end, so the server never blocks or fails on its log.
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    let mut said = String::new();
    loop {
        let line = lines
            .recv_timeout(Duration::from_secs(60))
            .unwrap_or_else(|e| panic!("the server did not start ({e}): {said}"));
        said.push_str(&line);
        said.push('\n');
        if line.contains("RustyTavern listening") {
            let at = line.find("127.0.0.1:").expect("an address in the log");
            let addr = line[at..].split_whitespace().next().unwrap();
            return (server, format!("http://{addr}"), lines);
        }
    }
}

/// Accepts https connections with a certificate nobody vouches for.
async fn https_server() -> String {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![made.cert.der().to_vec().into()],
            made.signing_key.serialize_der().try_into().unwrap(),
        )
        .unwrap();
    let tls = TlsAcceptor::from(Arc::new(config));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((stream, _)) = l.accept().await {
            let _ = tls.accept(stream).await;
        }
    });
    url
}

#[tokio::test]
async fn serves_and_reaches_a_local_model_and_names_what_https_needs() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, base, log) = start(dir.path());
    let warned = |line: &String| line.contains("ca-certificates");
    while !warned(&log.recv_timeout(Duration::from_secs(60)).unwrap()) {}

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let post = async |path: &str, body: Value| {
        let res = client
            .post(format!("{base}{path}"))
            .header("x-rt-csrf", "1")
            .json(&body)
            .send()
            .await
            .unwrap();
        (res.status().as_u16(), res.text().await.unwrap())
    };
    let page = client.get(&base).send().await.unwrap();
    assert!(page.status().is_success(), "{page:?}");

    let model = rt_gen::fake::FakeKobold::start(&["hi"], Duration::ZERO).await;
    let model = format!("http://{}", model.addr);
    let secure = https_server().await;
    for (op, url) in [("allow-http", &model), ("allow-https", &secure)] {
        let (status, said) = post("/api/endpoints/approve", json!({"op_id": op, "url": url})).await;
        assert_eq!(status, 200, "{said}");
    }

    let (status, said) = post("/api/connections/probe", json!({"url": model})).await;
    assert_eq!(status, 200, "{said}");

    let (status, said) = post("/api/connections/probe", json!({"url": secure})).await;
    assert_eq!(status, 502, "{said}");
    assert!(said.contains(rt_http::NO_AUTHORITIES), "{said}");
    assert!(!log.try_iter().any(|line| warned(&line)), "it warned twice");
}
