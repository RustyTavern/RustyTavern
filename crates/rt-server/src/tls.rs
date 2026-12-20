// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTPS with a certificate the user supplies (OPS-06).
//!
//! The certificate and key are read once at startup. A problem with either
//! file stops startup with a message that names the file, because a server
//! that silently falls back to plain HTTP is worse than one that does not
//! start.

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

/// A client that connects and then says nothing must not hold a slot open.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Reads a PEM certificate chain and its private key into a server
/// configuration. Errors say which file is wrong and what to do about it.
pub fn load_config(cert_path: &Path, key_path: &Path) -> anyhow::Result<Arc<ServerConfig>> {
    let cert_pem = read(cert_path, "certificate", "--tls-cert")?;
    let key_pem = read(key_path, "private key", "--tls-key")?;

    let certs = CertificateDer::pem_slice_iter(&cert_pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            anyhow::anyhow!(
                "the certificate file {} is not valid PEM ({e}). It must hold the certificate \
                 followed by any intermediates, each between -----BEGIN CERTIFICATE----- and \
                 -----END CERTIFICATE----- lines.",
                cert_path.display()
            )
        })?;
    anyhow::ensure!(
        !certs.is_empty(),
        "the certificate file {} holds no certificate. It must be a PEM file with at least one \
         -----BEGIN CERTIFICATE----- block; check that --tls-cert and --tls-key are not swapped.",
        cert_path.display()
    );

    let key = PrivateKeyDer::from_pem_slice(&key_pem).map_err(|e| {
        anyhow::anyhow!(
            "the private key file {} holds no usable key ({e}). It must be an unencrypted PEM \
             key (-----BEGIN PRIVATE KEY-----, RSA PRIVATE KEY or EC PRIVATE KEY); check that \
             --tls-cert and --tls-key are not swapped, and remove any passphrase from the key.",
            key_path.display()
        )
    })?;

    // The provider is named because both ring and aws-lc-rs can end up in
    // the build, and rustls refuses to guess between them at run time.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("could not set up TLS")?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| {
            anyhow::anyhow!(
                "the certificate {} and the private key {} cannot be used together ({e}). Check \
                 that the key belongs to this certificate and that the certificate comes first \
                 in its file.",
                cert_path.display(),
                key_path.display()
            )
        })?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

fn read(path: &Path, what: &str, flag: &str) -> anyhow::Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| {
        anyhow::anyhow!(
            "could not read the {what} file {} ({e}). Check the path given to {flag} and that \
             RustyTavern is allowed to read it.",
            path.display()
        )
    })
}

/// A listener that hands out connections after their TLS handshake.
///
/// Handshakes run in their own tasks, so a slow or silent client never
/// delays the next one.
pub struct TlsListener {
    local_addr: SocketAddr,
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
}

impl TlsListener {
    pub fn new(tcp: TcpListener, config: Arc<ServerConfig>) -> io::Result<Self> {
        let local_addr = tcp.local_addr()?;
        let (tx, ready) = mpsc::channel(64);
        tokio::spawn(accept_loop(tcp, TlsAcceptor::from(config), tx));
        Ok(TlsListener { local_addr, ready })
    }
}

async fn accept_loop(
    tcp: TcpListener,
    acceptor: TlsAcceptor,
    tx: mpsc::Sender<(TlsStream<TcpStream>, SocketAddr)>,
) {
    loop {
        let accepted = tokio::select! {
            // The server stopped and dropped the listener.
            () = tx.closed() => return,
            accepted = tcp.accept() => accepted,
        };
        let (stream, peer) = match accepted {
            Ok(pair) => pair,
            Err(e) => {
                // Usually out of file descriptors: wait for some to free up
                // instead of spinning.
                tracing::warn!(error = %e, "could not accept a connection; retrying");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let acceptor = acceptor.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                Ok(Ok(tls)) => {
                    let _ = tx.send((tls, peer)).await;
                }
                // Port scans, plain HTTP sent to the HTTPS port and clients
                // that reject the certificate all end here.
                Ok(Err(e)) => tracing::debug!(%peer, error = %e, "TLS handshake failed"),
                Err(_) => tracing::debug!(%peer, "TLS handshake timed out"),
            }
        });
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(conn) => conn,
            // The accept task is gone; nothing more will arrive.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.local_addr)
    }
}
