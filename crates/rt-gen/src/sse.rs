// SPDX-License-Identifier: AGPL-3.0-or-later

//! A minimal server-sent events reader: enough for backends that stream
//! `data:` lines. Bytes arrive in arbitrary pieces, so events are only
//! returned once their blank-line terminator has arrived.

#[derive(Debug, Default)]
pub struct SseReader {
    buf: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

impl SseReader {
    /// Feeds a chunk and returns every event completed by it.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.push_str(&String::from_utf8_lossy(chunk));
        if self.buf.contains('\r') {
            self.buf = self.buf.replace("\r\n", "\n").replace('\r', "\n");
        }
        let mut out = Vec::new();
        while let Some(end) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..end + 2).collect();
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
/// and `token` picks the text out of it (`None` skips the event). A
/// `[DONE]` event ends nothing early; the stream ends with the body.
pub(crate) async fn json_tokens(
    url: url::Url,
    res: reqwest::Response,
    token: fn(&serde_json::Value) -> Option<Result<String, crate::BackendError>>,
) -> Result<crate::TokenStream, crate::BackendError> {
    use futures_util::StreamExt;
    if !res.status().is_success() {
        return Err(crate::http_error(res).await);
    }
    let mut reader = SseReader::default();
    let tokens = res.bytes_stream().flat_map(move |chunk| {
        let items: Vec<Result<String, crate::BackendError>> = match chunk {
            Err(e) => vec![Err(crate::BackendError::from_reqwest(&url, e))],
            Ok(chunk) => reader
                .push(&chunk)
                .into_iter()
                .filter_map(|ev| {
                    let v: serde_json::Value = serde_json::from_str(&ev.data).ok()?;
                    if let Some(msg) = v.get("error") {
                        let m = msg
                            .get("message")
                            .and_then(serde_json::Value::as_str)
                            .map_or_else(|| msg.to_string(), str::to_string);
                        return Some(Err(crate::BackendError::BadResponse(m)));
                    }
                    token(&v).filter(|t| t.as_ref().map_or(true, |t| !t.is_empty()))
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
