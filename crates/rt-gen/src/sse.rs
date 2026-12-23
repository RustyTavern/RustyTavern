// SPDX-License-Identifier: AGPL-3.0-or-later

//! A minimal server-sent events reader: enough for backends that stream
//! `data:` lines. Bytes arrive in arbitrary pieces, so events are only
//! returned once their blank-line terminator has arrived.

use serde_json::Value;

use crate::{BackendError, Chunk, Finish, TokenStream};

#[derive(Debug, Default)]
pub struct SseReader {
    /// Bytes, because a chunk can end in the middle of a character.
    buf: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

impl SseReader {
    /// Feeds a chunk and returns every event completed by it.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        // A lone `\r` at the end may be half of a `\r\n`.
        if self.buf.contains(&b'\r') {
            let mut clean = Vec::with_capacity(self.buf.len());
            for (i, b) in self.buf.iter().enumerate() {
                match (b, self.buf.get(i + 1)) {
                    (b'\r', Some(b'\n')) => {}
                    (b'\r', Some(_)) => clean.push(b'\n'),
                    _ => clean.push(*b),
                }
            }
            self.buf = clean;
        }
        let mut out = Vec::new();
        while let Some(end) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let block: Vec<u8> = self.buf.drain(..end + 2).collect();
            let block = String::from_utf8_lossy(&block);
            let mut event = None;
            let mut data: Vec<&str> = Vec::new();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v));
                } else if let Some(v) = line.strip_prefix("event:") {
                    event = Some(v.trim().to_string());
                }
            }
            if !data.is_empty() {
                out.push(SseEvent {
                    event,
                    data: data.join("\n"),
                });
            }
        }
        out
    }
}

/// The reply of a streamed request as tokens: each `data:` event is JSON,
/// `token` picks the text out of it (`None` skips the event) and `finish`
/// the reason the backend stopped, when the event carries one. A `[DONE]`
/// event ends nothing early; the stream ends with the body.
pub(crate) async fn json_tokens(
    url: url::Url,
    res: reqwest::Response,
    token: fn(&Value) -> Option<Result<String, BackendError>>,
    finish: fn(&Value) -> Option<Finish>,
) -> Result<TokenStream, BackendError> {
    json_chunks(url, res, move |v| {
        let mut out = Vec::new();
        match token(v) {
            Some(Ok(t)) if !t.is_empty() => out.push(Ok(Chunk::Text(t))),
            Some(Err(e)) => out.push(Err(e)),
            _ => {}
        }
        out.extend(finish(v).map(|f| Ok(Chunk::Finish(f))));
        out
    })
    .await
}

/// Like [`json_tokens`], for services whose events hold more than text:
/// `read` turns each event into chunks.
pub(crate) async fn json_chunks(
    url: url::Url,
    res: reqwest::Response,
    mut read: impl FnMut(&Value) -> Vec<Result<Chunk, BackendError>> + Send + 'static,
) -> Result<TokenStream, BackendError> {
    use futures_util::StreamExt;
    if !res.status().is_success() {
        return Err(crate::http_error(res).await);
    }
    let mut reader = SseReader::default();
    let tokens = res.bytes_stream().flat_map(move |chunk| {
        let items: Vec<Result<Chunk, BackendError>> = match chunk {
            Err(e) => vec![Err(BackendError::from_reqwest(&url, e))],
            Ok(chunk) => reader
                .push(&chunk)
                .into_iter()
                .flat_map(|ev| {
                    let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                        return Vec::new();
                    };
                    if let Some(msg) = v.get("error").filter(|e| !e.is_null()) {
                        let m = msg
                            .get("message")
                            .and_then(Value::as_str)
                            .map_or_else(|| msg.to_string(), str::to_string);
                        return vec![Err(BackendError::BadResponse(m))];
                    }
                    read(&v)
                })
                .collect(),
        };
        futures_util::stream::iter(items)
    });
    Ok(Box::pin(tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_and_line_ends_split_across_chunks() {
        let mut r = SseReader::default();
        let mut got = Vec::new();
        for b in "data: caf\u{e9} \u{1f3ee}\r\n\r\ndata: b\n\n".bytes() {
            got.extend(r.push(&[b]));
        }
        let data: Vec<&str> = got.iter().map(|e| e.data.as_str()).collect();
        assert_eq!(data, ["caf\u{e9} \u{1f3ee}", "b"]);
    }

    #[test]
    fn events_split_across_chunks() {
        let mut r = SseReader::default();
        assert!(r.push(b"event: message\ndata: {\"tok").is_empty());
        let got = r.push(b"en\": \"Hi\"}\n\ndata: x\r\n\r\n: comment\n\n");
        assert_eq!(
            got,
            vec![
                SseEvent {
                    event: Some("message".into()),
                    data: "{\"token\": \"Hi\"}".into()
                },
                SseEvent {
                    event: None,
                    data: "x".into()
                }
            ]
        );
    }
}
