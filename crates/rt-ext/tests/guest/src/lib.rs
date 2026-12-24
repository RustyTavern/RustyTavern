// SPDX-License-Identifier: AGPL-3.0-or-later

//! The server extension the tests run: `input.do` says what it tries, so one
//! file covers what a good, a broken and a hostile extension do.

use std::io::Write;

use serde_json::{Value, json};

wit_bindgen::generate!({ path: "../../../../sdk/server/wit" });

use rustytavern::extension::host;

struct Tester;
export!(Tester);

/// Kept to show that no call sees the memory of another.
static mut CALLS: u32 = 0;

fn said(e: impl std::fmt::Display) -> Failure {
    Failure {
        code: "guest".into(),
        message: e.to_string(),
    }
}

impl Guest for Tester {
    fn handle(event: String, input: String) -> Result<String, Failure> {
        let input: Value = serde_json::from_str(&input).map_err(said)?;
        // SAFETY: a component has one thread.
        let calls = unsafe {
            CALLS += 1;
            CALLS
        };
        // A route brings its instructions along; for a hook they are in the
        // storage, under the name of the hook.
        let plan = match event.as_str() {
            "route" => input["input"].clone(),
            _ => host::values(&event)?
                .into_iter()
                .find(|e| e.key == event)
                .and_then(|e| serde_json::from_str(&e.value).ok())
                .unwrap_or(Value::Null),
        };
        if event != "route" {
            let key = format!("ran.{event}");
            let rev = host::values(&key)?.first().map_or(0, |e| e.rev);
            host::set_value(&key, Some(&input.to_string()), rev, None)?;
        }
        let text = |name: &str| plan[name].as_str().unwrap_or_default().to_string();
        let answer = match plan["do"].as_str().unwrap_or_default() {
            "" => Value::Null,
            "answer" => plan["answer"].clone(),
            "echo" => json!({ "event": event, "input": input, "calls": calls }),
            "garbage" => return Ok("not json".into()),
            "fail" => return Err(said(text("message"))),
            "loop" => loop {
                std::hint::black_box(calls);
            },
            "sleep" => {
                std::thread::sleep(std::time::Duration::from_secs(3600));
                Value::Null
            }
            "panic" => panic!("the test guest panicked"),
            "fill" => {
                let mut all: Vec<Vec<u8>> = Vec::new();
                loop {
                    all.push(vec![1; 1 << 20]);
                    std::hint::black_box(&all);
                }
            }
            "recurse" => json!(deep(1)),
            "shout" => {
                for _ in 0..100_000 {
                    let _ = std::io::stderr().write_all(&[b'x'; 1000]);
                    host::log(&"y".repeat(1000));
                }
                json!("done")
            }
            "values" => {
                let all = host::values(&text("prefix"))?;
                json!(
                    all.iter()
                        .map(|e| json!([e.key, e.value, e.rev]))
                        .collect::<Vec<_>>()
                )
            }
            "set" => {
                let value = plan["value"].as_str();
                json!(host::set_value(
                    &text("key"),
                    value,
                    plan["rev"].as_i64().unwrap_or(0),
                    None
                )?)
            }
            "history" => {
                let page = host::history(plan["before"].as_i64(), 2)?;
                let all: Vec<Value> = page
                    .messages
                    .iter()
                    .map(|m| json!([m.id, m.rev, m.author, m.text]))
                    .collect();
                json!({ "messages": all, "older": page.older })
            }
            "edit" => {
                host::edit_message(
                    plan["id"].as_i64().unwrap_or(0),
                    plan["rev"].as_i64().unwrap_or(0),
                    &text("text"),
                )?;
                Value::Null
            }
            "character" => {
                serde_json::from_str(&host::character(plan["id"].as_i64().unwrap_or(0))?)
                    .map_err(said)?
            }
            "fetch" => {
                let headers = plan["headers"].as_object().into_iter().flatten();
                let r = host::fetch(&host::Request {
                    method: plan["method"].as_str().unwrap_or("GET").into(),
                    url: text("url"),
                    headers: headers
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().into()))
                        .collect(),
                    body: plan["body"].as_str().map(|b| b.as_bytes().to_vec()),
                })?;
                json!({ "status": r.status, "body": String::from_utf8_lossy(&r.body) })
            }
            "system" => system(&text("addr")),
            other => return Err(said(format!("unknown: {other}"))),
        };
        Ok(answer.to_string())
    }
}

/// What the system interface gives it: each entry should be 0 or `null`.
fn system(addr: &str) -> Value {
    use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
    json!({
        "env": std::env::vars().count(),
        "args": std::env::args().count(),
        "list": std::fs::read_dir("/").ok().map(Iterator::count),
        "read": std::fs::read("/etc/passwd").ok().map(|s| s.len()),
        "write": std::fs::write("/tmp/rt-guest", "x").ok(),
        "tcp": TcpStream::connect(addr).ok().map(|_| "connected"),
        "udp": UdpSocket::bind("127.0.0.1:0").and_then(|s| s.send_to(b"x", addr)).ok(),
        "dns": "localhost:80".to_socket_addrs().ok().map(Iterator::count),
    })
}

#[inline(never)]
fn deep(n: u64) -> u64 {
    let local = std::hint::black_box([n; 64]);
    if n == 0 { 0 } else { deep(n + 1) + local[3] }
}
