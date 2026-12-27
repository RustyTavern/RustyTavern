// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stopping the server while clients are connected (#607).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::*;
use crate::serve::{Listen, Server};

struct Running {
    _dir: tempfile::TempDir,
    addr: SocketAddr,
    stop: tokio::sync::oneshot::Sender<()>,
    serving: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Running {
    async fn start() -> Running {
        let dir = tempfile::tempdir().unwrap();
        let listen = Listen {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 0,
            tls: None,
            trust_proxy: false,
        };
        let store = Store::open(dir.path()).unwrap();
        let server = Server::bind(store, &listen, Default::default(), Default::default())
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let serving = tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        Running {
            _dir: dir,
            addr,
            stop,
            serving,
        }
    }

    /// Stops the server and returns how long that took.
    async fn stop(self) -> Duration {
        let asked = Instant::now();
        self.stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(30), self.serving)
            .await
            .expect("the server did not stop")
            .unwrap()
            .unwrap();
        asked.elapsed()
    }
}

/// Opens an event stream and returns once its first bytes arrived.
async fn listen_for_events(addr: SocketAddr) -> TcpStream {
    let mut client = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET /api/events?since=0 HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    client.write_all(request.as_bytes()).await.unwrap();
    let mut seen = Vec::new();
    while !String::from_utf8_lossy(&seen).contains(": open") {
        let n = client.read_buf(&mut seen).await.unwrap();
        assert_ne!(n, 0, "closed early: {}", String::from_utf8_lossy(&seen));
    }
    client
}

#[tokio::test]
async fn open_event_streams_end_when_the_server_stops() {
    let server = Running::start().await;
    let mut phone = listen_for_events(server.addr).await;
    let _browser = listen_for_events(server.addr).await;

    let took = server.stop().await;
    assert!(took < Duration::from_secs(3), "took {took:?}");

    // A finished response, not a cut connection: the last chunk is empty.
    let mut rest = Vec::new();
    phone.read_to_end(&mut rest).await.unwrap();
    assert!(rest.ends_with(b"0\r\n\r\n"), "{rest:?}");
}

#[tokio::test]
async fn a_request_that_never_finishes_only_delays_the_stop() {
    let server = Running::start().await;
    let addr = server.addr;
    let mut client = TcpStream::connect(addr).await.unwrap();
    // The body never comes, so the request stays open.
    let request = format!(
        "POST /api/auth/login HTTP/1.1\r\nHost: {addr}\r\nx-rt-csrf: 1\r\n\
         Content-Type: application/json\r\nContent-Length: 100\r\n\r\n{{"
    );
    client.write_all(request.as_bytes()).await.unwrap();
    // A second client answered after it shows the first request was taken.
    listen_for_events(addr).await;

    let took = server.stop().await;
    assert!(took >= Duration::from_secs(4), "did not wait: {took:?}");
    assert!(took < Duration::from_secs(10), "took {took:?}");
}
