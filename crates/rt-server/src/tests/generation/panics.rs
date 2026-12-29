// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply whose task panics, as a client sees it (#610).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use futures_util::future::BoxFuture;
use rt_ext::tools::{Caller, Outcome, Tool, Toolbox};
use rt_gen::tools::ToolSpec;
use serde_json::Map;

use super::*;

/// Panics while the first prompt is built.
struct BreaksOnce(AtomicBool);

impl Tool for BreaksOnce {
    fn spec(&self) -> ToolSpec {
        assert!(self.0.swap(true, SeqCst), "the tool broke");
        ToolSpec {
            name: "probe".into(),
            description: "Nothing.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }

    fn label(&self) -> String {
        "Probe".into()
    }

    fn call(&self, _: Caller, _: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        unreachable!()
    }
}

#[tokio::test]
async fn a_reply_that_panics_says_so_and_frees_its_connection() {
    let fake = FakeKobold::start(&["Fine."], Duration::from_millis(1)).await;
    let url = fake.url();
    let tools = Toolbox::new(vec![Arc::new(BreaksOnce(AtomicBool::new(false)))]);
    let g = setup_tools(fake, &url, json!({}), Some(tools)).await;
    g.say("op-say-pn01", "Hello").await;
    let (s, j) = g.generate("op-gen-pn01", json!({"kind": "new"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let broken = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(broken["status"], "error", "{broken}");
    let why = broken["error"].as_str().unwrap();
    assert!(why.contains("Try again"), "{why}");
    g.idle().await;

    // The reply can be asked for again on the same connection.
    let (s, j) = g.generate("op-gen-pn02", json!({"kind": "swipe"})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Fine.");
}
