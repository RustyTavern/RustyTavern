// SPDX-License-Identifier: AGPL-3.0-or-later

//! Clients on a Linux system without a list of certificate authorities
//! (#1101).
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use rt_http::{NO_AUTHORITIES, client_builder, is_no_authorities, reason};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// Set in the process that has no list. The list is found through the
/// environment, which a test cannot safely change in its own process.
const CHILD: &str = "RT_HTTP_TEST_NO_LIST";

/// The file for the list, empty, in a process of its own for `test`. `None`
/// in the outer process, once the inner one has passed.
fn empty_list(test: &str) -> Option<PathBuf> {
    if std::env::var_os(CHILD).is_some() {
        return std::env::var_os("SSL_CERT_FILE").map(PathBuf::from);
    }
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("list.pem");
    std::fs::write(&list, "").unwrap();
    let no_certs = dir.path().join("empty");
    std::fs::create_dir(&no_certs).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .env("SSL_CERT_FILE", &list)
        .env("SSL_CERT_DIR", &no_certs)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    None
}

async fn answer(mut stream: impl AsyncRead + AsyncWrite + Unpin) {
    let mut request = [0; 4096];
    let _ = stream.read(&mut request).await;
    let _ = stream
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
        .await;
    let _ = stream.shutdown().await;
}

async fn http_server() -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = l.accept().await {
            tokio::spawn(answer(stream));
        }
    });
    url
}

/// An https server on `localhost`, and its certificate as PEM.
async fn https_server() -> (String, String) {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(made.cert.der().to_vec())],
        PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap(),
    )
    .unwrap();
    let tls = TlsAcceptor::from(Arc::new(config));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://localhost:{}/", l.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((stream, _)) = l.accept().await {
            let tls = tls.clone();
            tokio::spawn(async move {
                if let Ok(stream) = tls.accept(stream).await {
                    answer(stream).await;
                }
            });
        }
    });
    (url, made.cert.pem())
}

#[tokio::test]
async fn http_works_and_https_says_what_is_missing() {
    if empty_list("http_works_and_https_says_what_is_missing").is_none() {
        return;
    }
    assert!(
        reqwest::Client::builder().no_proxy().build().is_err(),
        "this process has a list after all"
    );
    let client = client_builder().no_proxy().build().unwrap();

    let res = client.get(http_server().await).send().await.unwrap();
    assert_eq!(res.text().await.unwrap(), "ok");

    let (https, _) = https_server().await;
    let refused = client.get(&https).send().await.unwrap_err();
    assert!(refused.is_connect(), "{refused:?}");
    assert!(is_no_authorities(&refused), "{refused:?}");
    assert_eq!(reason(&refused), NO_AUTHORITIES);
}

/// Installing the package is enough: a client made before starts to work,
/// and it trusts what the list holds and nothing else.
#[tokio::test]
async fn https_works_once_the_list_is_there() {
    let Some(list) = empty_list("https_works_once_the_list_is_there") else {
        return;
    };
    let client = client_builder().no_proxy().build().unwrap();
    let (listed, cert) = https_server().await;
    let (stranger, _) = https_server().await;
    let refused = client.get(&listed).send().await.unwrap_err();
    assert!(is_no_authorities(&refused), "{refused:?}");

    std::fs::write(list, cert).unwrap();
    let res = client.get(&listed).send().await.unwrap();
    assert_eq!(res.text().await.unwrap(), "ok");

    let refused = client.get(&stranger).send().await.unwrap_err();
    assert!(!is_no_authorities(&refused), "{refused:?}");
    let why = reason(&refused);
    assert!(why.contains("invalid peer certificate"), "{why}");
}
