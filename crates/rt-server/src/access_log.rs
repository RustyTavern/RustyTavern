// SPDX-License-Identifier: AGPL-3.0-or-later

//! Logs who reaches the server.
//!
//! The first request from each address on another machine is logged at
//! info, so the console shows a phone arriving. When a phone times out and
//! no such line appears, the request never got here: a firewall or the
//! network dropped it (docs/troubleshooting.md). Every request is logged at
//! debug (`RUST_LOG=rt_server=debug`), by path only: query strings can carry
//! tokens, and the pairing code travels in the fragment, which browsers do
//! not send.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::Instant;

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::Next;
use axum::response::Response;
use axum::serve::IncomingStream;

/// The address a connection came from, for both plain and TLS listeners.
#[derive(Debug, Clone, Copy)]
pub struct Peer(pub SocketAddr);

impl Connected<IncomingStream<'_, tokio::net::TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, tokio::net::TcpListener>) -> Self {
        Peer(*stream.remote_addr())
    }
}

impl Connected<IncomingStream<'_, crate::tls::TlsListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, crate::tls::TlsListener>) -> Self {
        Peer(*stream.remote_addr())
    }
}

/// Enough for a household; past it, new addresses are no longer announced.
const MAX_SEEN: usize = 1024;

static SEEN: Mutex<Option<HashSet<IpAddr>>> = Mutex::new(None);

/// Whether this is the first request from `ip` since the server started.
fn first_from(ip: IpAddr) -> bool {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashSet::new);
    seen.len() < MAX_SEEN && seen.insert(ip)
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

pub async fn log(req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<Peer>>()
        .map(|c| unmap(c.0.0.ip()));
    if let Some(ip) = peer
        && !ip.is_loopback()
        && first_from(ip)
    {
        tracing::info!(peer = %ip, "first request from a new address");
    }
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return next.run(req).await;
    }
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let started = Instant::now();
    let res = next.run(req).await;
    tracing::debug!(
        peer = ?peer,
        %method,
        path,
        status = res.status().as_u16(),
        ms = started.elapsed().as_millis() as u64,
        "request"
    );
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_is_announced_once() {
        let ip: IpAddr = "192.0.2.77".parse().unwrap();
        assert!(first_from(ip));
        assert!(!first_from(ip));
        assert_eq!(unmap("::ffff:192.0.2.77".parse().unwrap()), ip);
    }
}
