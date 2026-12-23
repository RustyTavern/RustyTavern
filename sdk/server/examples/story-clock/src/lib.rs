// SPDX-License-Identifier: MIT OR Apache-2.0

//! A clock for the story. Each reply moves it on, every prompt says what
//! time it is, and the panel (main.js) shows and sets it.

use serde_json::{Value, json};

wit_bindgen::generate!({ path: "../../wit" });

use rustytavern::extension::host;

const DAY: i64 = 24 * 60;
/// How far a reply moves the clock, in minutes.
const STEP: i64 = 10;

struct Clock;
export!(Clock);

impl Guest for Clock {
    fn handle(event: String, input: String) -> Result<String, Failure> {
        let input: Value = serde_json::from_str(&input).map_err(|e| bad(&e.to_string()))?;
        let answer = match event.as_str() {
            "before-prompt" => {
                let (minutes, _) = read(chat(&input)?)?;
                json!({ "add": [{
                    "text": format!("It is {} in the story.", clock(minutes)),
                    "depth": 2,
                }] })
            }
            "after-reply" => {
                let chat = chat(&input)?;
                change(chat, |minutes| (minutes + STEP) % DAY)?;
                Value::Null
            }
            "route" => route(&input)?,
            _ => Value::Null,
        };
        Ok(answer.to_string())
    }
}

/// `rt.server.call('time')` and `rt.server.call('set', { time: '21:30' })`.
fn route(input: &Value) -> Result<Value, Failure> {
    let chat = chat(input)?;
    let minutes = match input["name"].as_str() {
        Some("time") => read(chat)?.0,
        Some("set") => {
            let time = input["input"]["time"].as_str().and_then(minutes_of);
            let time = time.ok_or_else(|| bad("Enter a time such as 21:30."))?;
            change(chat, |_| time)?
        }
        _ => return Err(bad("There is no such route.")),
    };
    Ok(json!({ "time": clock(minutes) }))
}

fn chat(input: &Value) -> Result<i64, Failure> {
    input["chat_id"]
        .as_i64()
        .ok_or_else(|| bad("No chat is open."))
}

fn key(chat: i64) -> String {
    format!("chat.{chat}")
}

/// The time in a chat, in minutes since midnight, and its revision. A story
/// starts at eight in the morning.
fn read(chat: i64) -> Result<(i64, i64), Failure> {
    let key = key(chat);
    // The prefix also matches the chats 12 and 123 when this one is 1.
    let found = host::values(&key)?.into_iter().find(|e| e.key == key);
    Ok(found.map_or((8 * 60, 0), |e| (e.value.parse().unwrap_or(0), e.rev)))
}

/// Saves the clock. Another call can have changed it since it was read; then
/// it is read again.
fn change(chat: i64, to: impl Fn(i64) -> i64) -> Result<i64, Failure> {
    loop {
        let (minutes, rev) = read(chat)?;
        let new = to(minutes);
        match host::set_value(&key(chat), Some(&new.to_string()), rev, None) {
            Err(e) if e.code == "conflict" => continue,
            Err(e) => return Err(e),
            Ok(_) => return Ok(new),
        }
    }
}

fn clock(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn minutes_of(time: &str) -> Option<i64> {
    let (h, m) = time.trim().split_once(':')?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

fn bad(message: &str) -> Failure {
    Failure {
        code: "bad-input".into(),
        message: message.into(),
    }
}
