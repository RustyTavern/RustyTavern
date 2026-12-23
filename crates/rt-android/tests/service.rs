// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server as the Android app runs it: started, stopped and started again
//! in one process. One test, because the process holds one server.

use std::time::{Duration, Instant};

use rt_android::service::{Activity, next_activity, start, stop};
use rt_gen::fake::FakeKobold;
use serde_json::{Value, json};

struct Api {
    http: reqwest::Client,
    base: String,
    ops: std::cell::Cell<u32>,
}

impl Api {
    async fn get(&self, path: &str) -> Value {
        let r = self.http.get(format!("{}{path}", self.base)).send().await;
        r.unwrap().error_for_status().unwrap().json().await.unwrap()
    }

    async fn post(&self, path: &str, mut body: Value) -> Value {
        self.ops.set(self.ops.get() + 1);
        body["op_id"] = json!(format!("android-op-{}", self.ops.get()));
        let r = self
            .http
            .post(format!("{}{path}", self.base))
            .header("x-rt-csrf", "1")
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = r.status();
        let text = r.text().await.unwrap();
        assert!(status.is_success(), "{path} answered {status}: {text}");
        serde_json::from_str(&text).unwrap_or_default()
    }
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// Waits for `want` from `last`, on a thread of its own like the app's.
fn wait_for(last: Activity, want: Activity) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut now = last;
        while now != want {
            now = next_activity(now);
        }
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(20))
        .unwrap_or_else(|_| panic!("never became {want:?}"));
}

#[test]
fn starts_reports_replies_stops_and_keeps_partial_text() {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let api = Api {
        http: reqwest::Client::new(),
        base: format!("http://127.0.0.1:{port}"),
        ops: Default::default(),
    };

    // A taken port is explained, and leaves nothing half started.
    let taken = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let error = start(dir.path(), port).unwrap_err();
    assert!(error.contains("Another app is using port"), "{error}");
    drop(taken);

    start(dir.path(), port).unwrap();
    // Asking twice is harmless.
    start(dir.path(), port).unwrap();

    let tokens: Vec<String> = (0..600).map(|i| format!(" w{i}")).collect();
    let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let (chat, events) = rt.block_on(async {
        let fake = FakeKobold::start(&tokens, Duration::from_millis(50)).await;
        api.get("/api/health").await;
        let url = fake.url();
        api.post("/api/endpoints/approve", json!({ "url": url }))
            .await;
        api.post("/api/connections", json!({ "url": url })).await;
        let who = api
            .post("/api/characters", json!({ "fields": { "name": "Mira" } }))
            .await;
        let chat = api
            .post("/api/chats", json!({ "character_id": who["id"] }))
            .await["chat_id"]
            .as_i64()
            .unwrap();
        api.post(
            &format!("/api/chats/{chat}/messages"),
            json!({ "text": "Hello." }),
        )
        .await;
        api.post(
            &format!("/api/chats/{chat}/generate"),
            json!({ "kind": "new" }),
        )
        .await;
        // An open page holds its event stream; a stop must not wait for it.
        let events = api
            .http
            .get(format!("{}/api/events", api.base))
            .send()
            .await;
        (chat, events.unwrap())
    });
    wait_for(Activity::Idle, Activity::Busy);
    std::thread::sleep(Duration::from_millis(1200));

    let begun = Instant::now();
    stop();
    assert!(
        begun.elapsed() < Duration::from_secs(8),
        "{:?}",
        begun.elapsed()
    );
    assert_eq!(next_activity(Activity::Busy), Activity::Stopped);
    drop(events);
    // Stopping what is stopped is harmless.
    stop();

    start(dir.path(), port).unwrap();
    let saved = rt
        .block_on(api.get(&format!("/api/chats/{chat}")))
        .to_string();
    assert!(saved.contains("w3"), "the partial reply is gone: {saved}");
    stop();
}
