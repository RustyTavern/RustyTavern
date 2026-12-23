// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Model Context Protocol, the client's side of what tools need. Two
//! eras of it are in use: since 2026-07-28 every request says which version
//! it speaks, before that a session began with `initialize`. The transports
//! find out which one a server speaks and use the same requests after that.

use std::collections::HashSet;

use base64::Engine as _;
use rt_store::mcp_servers::McpTool;
use serde_json::{Map, Value, json};

use crate::tools::Outcome;

pub const MODERN: &str = "2026-07-28";
/// Versions with an `initialize` handshake, newest first.
pub const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const UNSUPPORTED_VERSION: i64 = -32022;

/// The most of one answer that is read.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOOLS: usize = 200;
const MAX_DESCRIPTION_CHARS: usize = 4000;
const MAX_SCHEMA_BYTES: usize = 32 * 1024;

/// How a server is spoken to, once that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Era {
    Modern,
    /// The version agreed on.
    Legacy(String),
}

/// Why a request has no result.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// It never reached the server.
    NotSent(String),
    /// It was sent and the answer never came, so it may have run.
    Lost(String),
    /// The server wants a key, or another one.
    Key,
    /// The server forgot the session; a new one may work.
    SessionGone,
    /// The server refused it before doing anything.
    Refused(String),
    /// The server answered with an error.
    Rpc { code: i64, message: String },
}

impl Fault {
    pub fn text(&self) -> String {
        match self {
            Fault::NotSent(t) | Fault::Lost(t) | Fault::Refused(t) => t.clone(),
            Fault::Key => "it wants an API key, or does not accept this one".into(),
            Fault::SessionGone => "it ended the session".into(),
            Fault::Rpc { message, .. } => message.clone(),
        }
    }
}

pub fn request(id: u64, method: &str, params: Map<String, Value>, era: &Era) -> Value {
    let mut params = params;
    if *era == Era::Modern {
        params.insert(
            "_meta".into(),
            json!({
                "io.modelcontextprotocol/protocolVersion": MODERN,
                "io.modelcontextprotocol/clientInfo": client_info(),
                "io.modelcontextprotocol/clientCapabilities": {},
            }),
        );
    }
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn client_info() -> Value {
    json!({ "name": "RustyTavern", "version": rt_core::VERSION })
}

pub fn initialize_params() -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("protocolVersion".into(), json!(LEGACY[0]));
    p.insert("capabilities".into(), json!({}));
    p.insert("clientInfo".into(), client_info());
    p
}

/// The result in an answer.
pub fn result_of(answer: Value) -> Result<Value, Fault> {
    let Value::Object(mut o) = answer else {
        return Err(Fault::Lost("the answer is not a JSON-RPC message".into()));
    };
    if let Some(e) = o.get("error") {
        return Err(Fault::Rpc {
            code: e.get("code").and_then(Value::as_i64).unwrap_or_default(),
            message: match e.get("message").and_then(Value::as_str) {
                Some(m) if !m.is_empty() => cut(m, 500),
                _ => "it answered with an error and no reason".into(),
            },
        });
    }
    o.remove("result")
        .ok_or_else(|| Fault::Lost("the answer has no result".into()))
}

/// What a server's answer to `server/discover` says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Modern,
    /// It needs the `initialize` handshake.
    Legacy,
    /// It speaks only versions this client does not know.
    Neither(Vec<String>),
}

pub fn discovered(answer: &Value) -> Found {
    let error = answer.get("error");
    let versions = match error {
        None => answer.pointer("/result/supportedVersions"),
        Some(e) if e.get("code").and_then(Value::as_i64) == Some(UNSUPPORTED_VERSION) => {
            e.pointer("/data/supported")
        }
        Some(_) => None,
    };
    let Some(versions) = versions.and_then(Value::as_array) else {
        return Found::Legacy;
    };
    let versions: Vec<&str> = versions.iter().filter_map(Value::as_str).collect();
    if error.is_none() && versions.contains(&MODERN) {
        Found::Modern
    } else if versions.iter().any(|v| LEGACY.contains(v)) {
        Found::Legacy
    } else {
        Found::Neither(versions.into_iter().map(str::to_string).collect())
    }
}

/// The era after a server's answer to `initialize`.
pub fn initialized(result: &Value) -> Result<Era, Fault> {
    let version = result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if LEGACY.contains(&version) {
        Ok(Era::Legacy(version.into()))
    } else {
        Err(Fault::Refused(format!(
            "it speaks version {version:?} of the protocol, which RustyTavern does not know"
        )))
    }
}

/// The tools on one page of `tools/list`. One that cannot be used is left
/// out, so it does not take the others with it.
pub fn tools_of(result: &Value, over_http: bool) -> Vec<McpTool> {
    let list = result.get("tools").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|t| {
            let name = t.get("name")?.as_str().filter(|n| !n.is_empty())?;
            let read = tool_of(name, t).and_then(|tool| {
                if over_http {
                    header_params(&tool.parameters)?;
                }
                Ok(tool)
            });
            read.inspect_err(|why| {
                tracing::warn!(tool = %cut(name, 100), why, "left out a tool of an MCP server");
            })
            .ok()
        })
        .collect()
}

fn tool_of(name: &str, t: &Value) -> Result<McpTool, &'static str> {
    if name.len() > 200 {
        return Err("its name is too long");
    }
    let mut parameters = match t.get("inputSchema") {
        Some(Value::Object(o)) => o.clone(),
        _ => return Err("it has no input schema"),
    };
    if json!(parameters).to_string().len() > MAX_SCHEMA_BYTES {
        return Err("its input schema is too large");
    }
    // Some model services refuse a schema without these.
    parameters.entry("type").or_insert_with(|| json!("object"));
    parameters.entry("properties").or_insert_with(|| json!({}));
    let title = [t.get("title"), t.pointer("/annotations/title")]
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|t| !t.is_empty());
    Ok(McpTool {
        name: name.into(),
        title: title.map(|t| cut(t, 100)),
        description: cut(
            t.get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim(),
            MAX_DESCRIPTION_CHARS,
        ),
        parameters,
    })
}

/// The first `max` characters.
pub fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.into(),
    }
}

/// Parameters that a call repeats in a header (`x-mcp-header`): the path of
/// each in the arguments, and the header's own part of the name.
fn header_params(schema: &Map<String, Value>) -> Result<Vec<(Vec<&str>, &str)>, &'static str> {
    const BAD: &str = "it marks a parameter for a header in a way the protocol does not allow";
    fn walk<'a>(
        schema: &'a Map<String, Value>,
        path: &mut Vec<&'a str>,
        out: &mut Vec<(Vec<&'a str>, &'a str)>,
    ) -> Result<(), &'static str> {
        if let Some(h) = schema.get("x-mcp-header") {
            let name = h.as_str().ok_or(BAD)?;
            let token = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            let simple = matches!(
                schema.get("type").and_then(Value::as_str),
                Some("string" | "integer" | "boolean")
            );
            if !token || !simple || path.is_empty() {
                return Err(BAD);
            }
            out.push((path.clone(), name));
        }
        for (key, v) in schema {
            if key == "properties" {
                for (name, sub) in v.as_object().into_iter().flatten() {
                    if let Value::Object(sub) = sub {
                        path.push(name);
                        walk(sub, path, out)?;
                        path.pop();
                    }
                }
            } else if marked(v)
                && !matches!(key.as_str(), "default" | "examples" | "enum" | "const")
            {
                // Somewhere a value cannot be found by its path alone.
                return Err(BAD);
            }
        }
        Ok(())
    }
    fn marked(v: &Value) -> bool {
        match v {
            Value::Object(o) => o.contains_key("x-mcp-header") || o.values().any(marked),
            Value::Array(a) => a.iter().any(marked),
            _ => false,
        }
    }
    let mut out = Vec::new();
    walk(schema, &mut Vec::new(), &mut out)?;
    let mut seen = HashSet::new();
    if !out.iter().all(|(_, n)| seen.insert(n.to_ascii_lowercase())) {
        return Err(BAD);
    }
    Ok(out)
}

/// The `Mcp-Param-*` headers of a call.
pub fn param_headers(schema: &Map<String, Value>, arguments: &Value) -> Vec<(String, String)> {
    header_params(schema)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(path, name)| {
            let v = path.iter().try_fold(arguments, |v, key| v.get(key))?;
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Bool(_) | Value::Number(_) => v.to_string(),
                _ => return None,
            };
            Some((format!("Mcp-Param-{name}"), header_value(&text)))
        })
        .collect()
}

/// A value as it may stand in a header: as it is, or as Base64.
pub fn header_value(v: &str) -> String {
    let plain = v.bytes().all(|b| (0x20..=0x7e).contains(&b) || b == b'\t')
        && v.trim_matches([' ', '\t']) == v
        && !(v.starts_with("=?base64?") && v.ends_with("?="));
    if plain {
        v.into()
    } else {
        let b64 = base64::engine::general_purpose::STANDARD.encode(v);
        format!("=?base64?{b64}?=")
    }
}

/// What the model is told about a finished call.
pub fn outcome_of(result: &Value) -> Outcome {
    if result.get("resultType").and_then(Value::as_str) == Some("input_required") {
        return Outcome::Failed(
            "This tool asks the user for more input while it runs, which is not possible here."
                .into(),
        );
    }
    let mut parts: Vec<String> = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(content_text)
        .collect();
    if parts.is_empty()
        && let Some(v) = result.get("structuredContent")
    {
        parts.push(v.to_string());
    }
    let text = if parts.is_empty() {
        "The tool answered without any text.".into()
    } else {
        parts.join("\n")
    };
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        Outcome::Failed(text)
    } else {
        Outcome::Done(text)
    }
}

fn content_text(c: &Value) -> Option<String> {
    let s = |p: &str| c.pointer(p).and_then(Value::as_str);
    match s("/type")? {
        "text" => s("/text").map(str::to_string),
        "resource" => s("/resource/text")
            .map(str::to_string)
            .or_else(|| Some(format!("[A file: {}]", s("/resource/uri")?))),
        "resource_link" => Some(format!("[A link: {}]", s("/uri")?)),
        kind => Some(format!("[{kind} content, which cannot be shown here]")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn eras_are_told_apart() {
        let answer = |v: Value| discovered(&v);
        assert_eq!(
            answer(json!({"result": {"supportedVersions": [MODERN, "2025-11-25"]}})),
            Found::Modern
        );
        let unsupported = |s: Value| json!({"error": {"code": -32022, "data": {"supported": s}}});
        assert_eq!(answer(unsupported(json!(["2025-06-18"]))), Found::Legacy);
        assert_eq!(
            answer(unsupported(json!(["2030-01-01"]))),
            Found::Neither(vec!["2030-01-01".into()])
        );
        for legacy in [
            json!({"error": {"code": -32601}}),
            json!({"error": {"code": -32602}}),
            json!({"result": {}}),
            json!("what?"),
        ] {
            assert_eq!(answer(legacy), Found::Legacy);
        }
    }

    #[test]
    fn a_broken_tool_does_not_take_the_others_with_it() {
        let many = "x".repeat(MAX_SCHEMA_BYTES);
        let page = json!({"tools": [
            {"name": "good", "annotations": {"title": " Good "}, "inputSchema": {}},
            {"name": "no_schema"},
            {"name": "", "inputSchema": {}},
            {"inputSchema": {}},
            {"name": "huge", "inputSchema": {"description": many}},
            {"name": "bad_header", "inputSchema": {"properties": {"a": {"type": "number", "x-mcp-header": "A"}}}},
        ]});
        let names = |over_http| -> Vec<String> {
            tools_of(&page, over_http)
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        assert_eq!(names(true), ["good"]);
        assert_eq!(names(false), ["good", "bad_header"]);
        let good = &tools_of(&page, true)[0];
        assert_eq!(good.title.as_deref(), Some("Good"));
        assert_eq!(
            Value::Object(good.parameters.clone()),
            json!({"type": "object", "properties": {}})
        );
    }

    #[test]
    fn marked_parameters_go_into_headers() {
        let schema = obj(json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "deep": {"type": "object", "properties": {"n": {"type": "integer", "x-mcp-header": "N"}}},
            "gone": {"type": "boolean", "x-mcp-header": "Gone"},
        }}));
        let args = json!({"region": "Zürich", "deep": {"n": 4}, "gone": null});
        assert_eq!(
            param_headers(&schema, &args),
            [
                ("Mcp-Param-Region".into(), "=?base64?WsO8cmljaA==?=".into()),
                ("Mcp-Param-N".to_string(), "4".to_string()),
            ]
        );
        for bad in [
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "a b"}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": ""}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "X"},
                                  "b": {"type": "string", "x-mcp-header": "x"}}}),
            json!({"properties": {"a": {"type": "array",
                "items": {"type": "string", "x-mcp-header": "A"}}}}),
        ] {
            assert!(header_params(&obj(bad.clone())).is_err(), "{bad}");
        }
    }

    #[test]
    fn header_values_are_safe() {
        for (v, want) in [
            ("us-west1", "us-west1"),
            (" padded ", "=?base64?IHBhZGRlZCA=?="),
            ("line1\nline2", "=?base64?bGluZTEKbGluZTI=?="),
            ("=?base64?literal?=", "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="),
        ] {
            assert_eq!(header_value(v), want);
        }
    }

    #[test]
    fn results_become_text() {
        for (r, want) in [
            (
                json!({"content": [{"type": "text", "text": "a"}, {"type": "image", "data": "x"},
                                   {"type": "resource", "resource": {"uri": "f://b", "text": "b"}}]}),
                Outcome::Done("a\n[image content, which cannot be shown here]\nb".into()),
            ),
            (
                json!({"content": [], "structuredContent": {"t": 1}}),
                Outcome::Done(r#"{"t":1}"#.into()),
            ),
            (
                json!({"content": [{"type": "text", "text": "no such city"}], "isError": true}),
                Outcome::Failed("no such city".into()),
            ),
        ] {
            assert_eq!(outcome_of(&r), want);
        }
        assert!(matches!(
            outcome_of(&json!({"resultType": "input_required"})),
            Outcome::Failed(_)
        ));
    }
}
