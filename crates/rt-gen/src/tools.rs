// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tool calling (EXT-03). Chat APIs take the tools and return the calls in
//! fields of their own. Backends that take one prompt get both as text: the
//! prompt explains the tools ([`instructions`]) and [`read_text`] picks the
//! calls out of the reply. The `<tool_call>` tags are the ones many open
//! models are trained on.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{BackendError, Chunk, TokenStream};

/// The most calls one reply can ask for at once.
pub const MAX_CALLS: usize = 16;
/// The most text the arguments of one reply's calls can take.
pub const MAX_ARGUMENT_BYTES: usize = 256 * 1024;

/// The [`ToolCall::signature`] of a call the model did not make. Gemini 3
/// refuses a call without a signature and documents this value for calls it
/// did not write; the other services never see it.
pub const NOT_FROM_THE_MODEL: &str = "skip_thought_signature_validator";

const OPEN: &str = "<tool_call>";
const CLOSE: &str = "</tool_call>";

/// A tool as the model sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments, an object.
    pub parameters: Value,
}

/// One call, complete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// The backend's name for the call; empty when it gives none.
    pub id: String,
    pub name: String,
    /// The arguments as the model wrote them, normally a JSON object.
    pub arguments: String,
    /// Gemini signs its calls and wants the signature back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

impl ToolCall {
    /// The arguments, when they are a JSON object. None at all is an empty
    /// one.
    pub fn object(&self) -> Option<Map<String, Value>> {
        if self.arguments.trim().is_empty() {
            return Some(Map::new());
        }
        match serde_json::from_str(&self.arguments) {
            Ok(Value::Object(m)) => Some(m),
            _ => None,
        }
    }

    fn input(&self) -> Value {
        Value::Object(self.object().unwrap_or_default())
    }
}

/// A piece of a call as it streams. Pieces with the same `index` belong
/// together; [`Calls`] joins them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallPiece {
    pub index: usize,
    pub id: Option<String>,
    pub name: Option<String>,
    /// More of the arguments.
    pub arguments: String,
    pub signature: Option<String>,
}

/// Joins the pieces of a reply's calls.
#[derive(Debug, Default)]
pub struct Calls {
    list: Vec<(usize, ToolCall)>,
    bytes: usize,
}

impl Calls {
    /// False when the reply asks for more than the limits allow.
    pub fn push(&mut self, p: CallPiece) -> bool {
        self.bytes += p.arguments.len();
        if self.bytes > MAX_ARGUMENT_BYTES {
            return false;
        }
        let at = match self.list.iter().position(|(i, _)| *i == p.index) {
            Some(at) => at,
            None if self.list.len() >= MAX_CALLS => return false,
            None => {
                self.list.push((p.index, ToolCall::default()));
                self.list.len() - 1
            }
        };
        let call = &mut self.list[at].1;
        // Some services repeat the id and name on every piece.
        if let Some(id) = p.id.filter(|s| !s.is_empty()) {
            call.id = id;
        }
        if let Some(name) = p.name.filter(|s| !s.is_empty()) {
            call.name = name;
        }
        call.arguments.push_str(&p.arguments);
        call.signature = p.signature.or(call.signature.take());
        true
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The calls in the order they came, leaving none.
    pub fn take(&mut self) -> Vec<ToolCall> {
        self.bytes = 0;
        std::mem::take(&mut self.list)
            .into_iter()
            .map(|(_, c)| c)
            .collect()
    }
}

/// One round of a reply: what the model wrote, the calls it made and what
/// came back.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub text: String,
    /// The thinking before the calls, for services that want it back.
    pub thinking: String,
    /// Each call with its result.
    pub calls: Vec<(ToolCall, String)>,
}

/// Explains the tools to a model that gets one prompt.
pub fn instructions(tools: &[ToolSpec]) -> String {
    let list: Vec<String> = tools
        .iter()
        .map(|t| {
            json!({ "name": t.name, "description": t.description, "parameters": t.parameters })
                .to_string()
        })
        .collect();
    format!(
        "You can call tools while you write your reply. The tools, one JSON object per line:\n\
         <tools>\n{}\n</tools>\n\
         To call one, write this and then stop:\n\
         {OPEN}{{\"name\": \"<tool name>\", \"arguments\": {{<arguments as JSON>}}}}{CLOSE}\n\
         The result comes back in <tool_response> tags. Then carry on with your reply. Call a \
         tool only when the reply needs it, and never write a result yourself.",
        list.join("\n")
    )
}

/// The calls of a round, the way the model writes them.
pub fn calls_text(round: &Round) -> String {
    round
        .calls
        .iter()
        .map(|(c, _)| {
            let call = json!({ "name": c.name, "arguments": c.input() });
            format!("{OPEN}{call}{CLOSE}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The results of a round, as [`instructions`] promises them.
pub fn results_text(round: &Round) -> String {
    round
        .calls
        .iter()
        .map(|(c, result)| {
            format!(
                "<tool_response name=\"{}\">\n{result}\n</tool_response>",
                c.name
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Told to a model that gets one prompt when it may not call again.
pub const CLOSED: &str = "No more tool calls for this reply. Write the rest of it now.";

/// Adds the tools and the rounds so far to an OpenAI-style chat request.
/// `thinking` sends the thinking back too, which DeepSeek requires.
pub(crate) fn openai(
    body: &mut Map<String, Value>,
    tools: &[ToolSpec],
    closed: bool,
    rounds: &[Round],
    thinking: bool,
) {
    if tools.is_empty() && rounds.is_empty() {
        return;
    }
    if !tools.is_empty() {
        let list: Vec<Value> = tools
            .iter()
            .map(|t| json!({ "type": "function", "function": t }))
            .collect();
        body.insert("tools".into(), Value::Array(list));
        if closed {
            body.insert("tool_choice".into(), json!("none"));
        }
    }
    let Some(Value::Array(messages)) = body.get_mut("messages") else {
        return;
    };
    if thinking {
        // It refuses a request with tools in which any reply lacks this.
        for m in messages.iter_mut().filter(|m| m["role"] == "assistant") {
            m["reasoning_content"] = json!("");
        }
    }
    for r in rounds {
        let calls: Vec<Value> = r
            .calls
            .iter()
            .map(|(c, _)| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.input().to_string() },
                })
            })
            .collect();
        let text = r.text.trim();
        let mut m = json!({
            "role": "assistant",
            "content": (!text.is_empty()).then_some(text),
            "tool_calls": calls,
        });
        if thinking {
            m["reasoning_content"] = json!(r.thinking);
        }
        messages.push(m);
        messages.extend(
            r.calls.iter().map(
                |(c, result)| json!({ "role": "tool", "tool_call_id": c.id, "content": result }),
            ),
        );
    }
}

/// The pieces of calls in one streamed OpenAI-style `delta`.
pub(crate) fn openai_pieces(delta: &Value) -> Vec<CallPiece> {
    let Some(list) = delta.get("tool_calls").and_then(Value::as_array) else {
        return Vec::new();
    };
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    list.iter()
        .enumerate()
        .map(|(i, c)| CallPiece {
            index: c
                .get("index")
                .and_then(Value::as_u64)
                .map_or(i, |n| n as usize),
            id: text(c.get("id")),
            name: text(c.pointer("/function/name")),
            arguments: match c.pointer("/function/arguments") {
                Some(Value::String(s)) => s.clone(),
                // Some servers send the object itself.
                Some(v @ Value::Object(_)) => v.to_string(),
                _ => String::new(),
            },
            signature: None,
        })
        .collect()
}

/// Adds the tools and the rounds so far to an Anthropic request.
pub(crate) fn anthropic(
    body: &mut Map<String, Value>,
    tools: &[ToolSpec],
    closed: bool,
    rounds: &[Round],
) {
    if !tools.is_empty() {
        let list: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({ "name": t.name, "description": t.description, "input_schema": t.parameters })
            })
            .collect();
        body.insert("tools".into(), Value::Array(list));
        if closed {
            body.insert("tool_choice".into(), json!({ "type": "none" }));
        }
    }
    let Some(Value::Array(messages)) = body.get_mut("messages") else {
        return;
    };
    for r in rounds {
        let mut said = Vec::new();
        if !r.text.trim().is_empty() {
            said.push(json!({ "type": "text", "text": r.text.trim() }));
        }
        said.extend(r.calls.iter().map(
            |(c, _)| json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": c.input() }),
        ));
        let results: Vec<Value> = r
            .calls
            .iter()
            .map(|(c, result)| {
                json!({ "type": "tool_result", "tool_use_id": c.id, "content": result })
            })
            .collect();
        messages.push(json!({ "role": "assistant", "content": said }));
        messages.push(json!({ "role": "user", "content": results }));
    }
}

/// Adds the tools and the rounds so far to a Gemini request.
pub(crate) fn gemini(
    body: &mut Map<String, Value>,
    tools: &[ToolSpec],
    closed: bool,
    rounds: &[Round],
) {
    if !tools.is_empty() {
        let list: Vec<Value> = tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parametersJsonSchema": t.parameters,
                })
            })
            .collect();
        body.insert("tools".into(), json!([{ "functionDeclarations": list }]));
        if closed {
            body.insert(
                "toolConfig".into(),
                json!({ "functionCallingConfig": { "mode": "NONE" } }),
            );
        }
    }
    let Some(Value::Array(contents)) = body.get_mut("contents") else {
        return;
    };
    // Gemini wants a call to answer the user, and the history can end with
    // a character (a greeting, or another member of a group).
    if !rounds.is_empty() && contents.last().is_some_and(|c| c["role"] == "model") {
        contents.push(json!({ "role": "user", "parts": [{ "text": "[Continue]" }] }));
    }
    for r in rounds {
        let mut said = Vec::new();
        if !r.text.trim().is_empty() {
            said.push(json!({ "text": r.text.trim() }));
        }
        said.extend(r.calls.iter().map(|(c, _)| {
            let mut part = json!({ "functionCall": { "name": c.name, "args": c.input() } });
            if let Some(s) = &c.signature {
                part["thoughtSignature"] = json!(s);
            }
            part
        }));
        let results: Vec<Value> = r
            .calls
            .iter()
            .map(|(c, result)| {
                json!({ "functionResponse": { "name": c.name, "response": { "result": result } } })
            })
            .collect();
        contents.push(json!({ "role": "model", "parts": said }));
        contents.push(json!({ "role": "user", "parts": results }));
    }
}

/// Reads calls out of text. Whatever could still be the start of a tag, and
/// space that may come right before one, waits for the next piece.
#[derive(Default)]
struct TextCalls {
    buf: String,
    /// Inside a call: everything after its opening tag is in `buf`.
    inside: bool,
    found: usize,
    /// The model went on after a call, making up what comes next.
    over: bool,
}

impl TextCalls {
    fn push(&mut self, t: &str) -> Vec<Chunk> {
        self.buf.push_str(t);
        let mut out = Vec::new();
        while !self.over {
            if self.inside {
                let Some(end) = self.buf.find(CLOSE) else {
                    break;
                };
                let body = self.buf[..end].to_string();
                self.buf.drain(..end + CLOSE.len());
                self.inside = false;
                out.push(self.call(&body));
                continue;
            }
            if let Some(at) = self.buf.find(OPEN) {
                let before = self.buf[..at].trim_end().to_string();
                self.buf.drain(..at + OPEN.len());
                if self.found > 0 && !before.trim().is_empty() {
                    self.over = true;
                    break;
                }
                if !before.is_empty() {
                    out.push(Chunk::Text(before));
                }
                self.inside = true;
                continue;
            }
            let keep = held(&self.buf);
            let ready: String = self.buf.drain(..self.buf.len() - keep).collect();
            if !ready.is_empty() {
                if self.found > 0 {
                    self.over = true;
                } else {
                    out.push(Chunk::Text(ready));
                }
            }
            break;
        }
        out
    }

    /// The text ended: what was held back is text after all, and a call
    /// without its closing tag (a stop string can eat it) still counts.
    fn end(&mut self) -> Option<Chunk> {
        let rest = std::mem::take(&mut self.buf);
        if self.over {
            return None;
        }
        if std::mem::take(&mut self.inside) {
            return Some(self.call(&rest));
        }
        (self.found == 0 && !rest.is_empty()).then_some(Chunk::Text(rest))
    }

    fn call(&mut self, body: &str) -> Chunk {
        let index = self.found;
        self.found += 1;
        let body = body.trim();
        let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let name = v.get("name").and_then(Value::as_str);
        let arguments = match v.get("arguments").or_else(|| v.get("parameters")) {
            Some(Value::String(s)) => s.clone(),
            Some(a) => a.to_string(),
            None if name.is_some() => String::new(),
            // Not a call that can be read. Kept as it is, so the model can
            // be told.
            None => body.to_string(),
        };
        Chunk::ToolCall(CallPiece {
            index,
            name: name.map(str::to_string),
            arguments,
            ..CallPiece::default()
        })
    }
}

/// How many bytes at the end of `text` may belong to a tag to come.
fn held(text: &str) -> usize {
    let tag = (1..OPEN.len())
        .rev()
        .find(|n| text.ends_with(&OPEN[..*n]))
        .unwrap_or(0);
    let body = &text[..text.len() - tag];
    text.len() - body.trim_end().len()
}

/// Reads the calls out of a reply written as text. Ends the stream once the
/// model writes on after its calls.
pub(crate) fn read_text(stream: TokenStream) -> TokenStream {
    let state = (stream, TextCalls::default(), false);
    let out = futures_util::stream::unfold(state, |(mut stream, mut calls, done)| async move {
        if done || calls.over {
            return None;
        }
        let mut done = false;
        let items: Vec<Result<Chunk, BackendError>> = match stream.next().await {
            Some(Ok(Chunk::Text(t))) => calls.push(&t).into_iter().map(Ok).collect(),
            // Held text goes before the reason the reply ended.
            Some(Ok(Chunk::Finish(f))) => calls
                .end()
                .into_iter()
                .chain([Chunk::Finish(f)])
                .map(Ok)
                .collect(),
            Some(other) => vec![other],
            None => {
                done = true;
                calls.end().into_iter().map(Ok).collect()
            }
        };
        Some((futures_util::stream::iter(items), (stream, calls, done)))
    });
    Box::pin(out.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Finish;

    fn spec() -> ToolSpec {
        ToolSpec {
            name: "roll_dice".into(),
            description: "Rolls dice.".into(),
            parameters: json!({ "type": "object" }),
        }
    }

    fn call(id: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: "roll_dice".into(),
            arguments: arguments.into(),
            signature: Some("sig".into()),
        }
    }

    fn round() -> Round {
        Round {
            text: " I roll. ".into(),
            thinking: "hm".into(),
            calls: vec![(call("c1", r#"{"dice":"1d20"}"#), "17".into())],
        }
    }

    /// Reads `text` in pieces of `size` bytes: the text left and the calls.
    async fn read(text: &str, size: usize) -> (String, Vec<ToolCall>) {
        let pieces: Vec<Result<Chunk, BackendError>> = text
            .as_bytes()
            .chunks(size)
            .map(|b| Ok(Chunk::Text(String::from_utf8(b.to_vec()).unwrap())))
            .chain([Ok(Chunk::Finish(Finish::Stop))])
            .collect();
        let mut out = read_text(Box::pin(futures_util::stream::iter(pieces)));
        let (mut text, mut calls) = (String::new(), Calls::default());
        while let Some(c) = out.next().await {
            match c.unwrap() {
                Chunk::Text(t) => text.push_str(&t),
                Chunk::ToolCall(p) => assert!(calls.push(p)),
                _ => {}
            }
        }
        (text, calls.take())
    }

    #[tokio::test]
    async fn calls_are_read_out_of_text_however_it_is_split() {
        let two = "I roll.\n<tool_call>{\"name\":\"a\",\"arguments\":{\"n\":1}}</tool_call>\n\
                   <tool_call>\n{\"name\":\"b\"}\n</tool_call>\nThe result is 20!";
        for size in [1, 3, 7, 500] {
            let (text, calls) = read(two, size).await;
            assert_eq!(text, "I roll.", "size {size}");
            assert_eq!(calls.len(), 2);
            assert_eq!(
                (calls[0].name.as_str(), calls[0].arguments.as_str()),
                ("a", "{\"n\":1}")
            );
            assert_eq!(calls[1].object(), Some(Map::new()));

            let plain = "1 < 2, <b>bold</b> and <tool_box> \n";
            let (text, calls) = read(plain, size).await;
            assert_eq!(text, plain, "size {size}");
            assert!(calls.is_empty());
        }
    }

    #[tokio::test]
    async fn a_call_cut_off_or_broken_is_still_a_call() {
        let (_, calls) = read("<tool_call>{\"name\":\"a\",\"arguments\":{}}", 4).await;
        assert_eq!(calls[0].name, "a");
        let (_, calls) = read("<tool_call>{\"name\":\"a\",\"argu", 4).await;
        assert_eq!(calls[0].name, "");
        assert_eq!(calls[0].object(), None);
    }

    #[test]
    fn pieces_join_by_index_within_limits() {
        let mut c = Calls::default();
        for (i, name, args) in [
            (0, Some("a"), "{\"x\""),
            (1, Some("b"), "{}"),
            (0, None, ":1}"),
        ] {
            assert!(c.push(CallPiece {
                index: i,
                name: name.map(str::to_string),
                arguments: args.into(),
                ..CallPiece::default()
            }));
        }
        let got = c.take();
        assert_eq!(got[0].arguments, "{\"x\":1}");
        assert_eq!(got[1].name, "b");
        assert!(c.is_empty());
        assert!(!c.push(CallPiece {
            arguments: "x".repeat(MAX_ARGUMENT_BYTES + 1),
            ..CallPiece::default()
        }));
        for index in 0..MAX_CALLS {
            c.bytes = 0;
            assert!(
                c.push(CallPiece {
                    index,
                    ..CallPiece::default()
                }) || index > 0
            );
        }
    }

    fn body(key: &str, last: Value) -> Map<String, Value> {
        Map::from_iter([(key.to_string(), json!([last]))])
    }

    #[test]
    fn openai_messages_carry_the_rounds() {
        let user = json!({ "role": "user", "content": "Hi" });
        let mut b = body("messages", user.clone());
        openai(&mut b, &[spec()], false, &[round()], false);
        assert_eq!(b["tools"][0]["function"]["name"], "roll_dice");
        assert!(!b.contains_key("tool_choice"));
        let m = &b["messages"];
        assert_eq!(m[1]["content"], "I roll.");
        assert_eq!(
            m[1]["tool_calls"][0]["function"]["arguments"],
            r#"{"dice":"1d20"}"#
        );
        assert!(m[1].get("reasoning_content").is_none());
        assert_eq!(
            m[2],
            json!({ "role": "tool", "tool_call_id": "c1", "content": "17" })
        );

        let mut b = body("messages", json!({ "role": "assistant", "content": "Hi" }));
        openai(&mut b, &[spec()], true, &[round()], true);
        assert_eq!(b["tool_choice"], "none");
        assert_eq!(b["messages"][0]["reasoning_content"], "");
        assert_eq!(b["messages"][1]["reasoning_content"], "hm");

        // Without tools nothing changes.
        let mut b = body("messages", user);
        let before = b.clone();
        openai(&mut b, &[], false, &[], true);
        assert_eq!(b, before);
    }

    #[test]
    fn anthropic_and_gemini_use_their_own_shapes() {
        let mut b = body("messages", json!({ "role": "user", "content": "Hi" }));
        anthropic(&mut b, &[spec()], true, &[round()]);
        assert_eq!(b["tools"][0]["input_schema"], json!({ "type": "object" }));
        assert_eq!(b["tool_choice"]["type"], "none");
        assert_eq!(b["messages"][1]["content"][1]["input"]["dice"], "1d20");
        assert_eq!(b["messages"][2]["content"][0]["tool_use_id"], "c1");

        let mut b = body("contents", json!({ "role": "model", "parts": [] }));
        gemini(&mut b, &[spec()], false, &[round()]);
        assert_eq!(
            b["tools"][0]["functionDeclarations"][0]["name"],
            "roll_dice"
        );
        let c = &b["contents"];
        assert_eq!(c[1]["role"], "user", "a call must follow the user");
        assert_eq!(c[2]["parts"][1]["thoughtSignature"], "sig");
        assert_eq!(c[2]["parts"][1]["functionCall"]["args"]["dice"], "1d20");
        assert_eq!(
            c[3]["parts"][0]["functionResponse"]["response"]["result"],
            "17"
        );
    }
}
