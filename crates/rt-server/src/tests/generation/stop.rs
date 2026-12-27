// SPDX-License-Identifier: AGPL-3.0-or-later

//! Stop at the moments a job changes hands between the store and the queue.

use super::*;

/// The route asks the engine first and the store second. A job that starts
/// in between is running when the second step looks at it (#914), so that
/// step is called here on a reply that runs.
#[tokio::test]
async fn a_stop_ends_a_reply_that_started_while_it_arrived() {
    let words: Vec<String> = (0..500).map(|i| format!("w{i} ")).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let g = setup(&words, 20).await;
    g.say("op-say-st01", "Tell me everything").await;
    let (s, j) = g.generate("op-gen-st01", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    g.wait(id, |j| j["status"] == "running").await;

    let headers = axum::http::HeaderMap::new();
    let op_id = "op-stop-st01".to_string();
    let stopped = crate::generate::cancel_waiting(&g.h.state, g.me, &headers, op_id, id).await;
    let answer = stopped.unwrap().0;
    assert_eq!(answer["status"], "running", "its task ends it: {answer}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled", "{done}");
}
