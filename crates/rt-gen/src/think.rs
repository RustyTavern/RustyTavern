// SPDX-License-Identifier: AGPL-3.0-or-later

//! Splits off thinking that a model writes inside its reply, between
//! `<think>` tags. Backends that stream plain text pass it on that way.

use futures_util::StreamExt;

use crate::{BackendError, Chunk, TokenStream};

/// Splits a reply that opens with `<think>...</think>` as it streams. Tags
/// anywhere else are part of the reply.
#[derive(Default)]
pub(crate) struct ThinkTags {
    state: ThinkState,
    /// The prompt ended with the opening tag, so the reply starts as
    /// thinking and may hold only the closing one.
    opened: bool,
    /// Text that may be the start of a tag.
    held: String,
}

#[derive(Default, PartialEq)]
enum ThinkState {
    #[default]
    Start,
    Thinking,
    Reply,
}

impl ThinkTags {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";

    /// For the reply to a text prompt, which some formats end with the
    /// opening tag, before or after the speaker's name.
    fn after(prompt: &str) -> ThinkTags {
        let opened = prompt.rsplit_once(Self::OPEN).is_some_and(|(_, rest)| {
            let rest = rest.trim();
            rest.is_empty()
                || rest
                    .strip_suffix(':')
                    .is_some_and(|name| !name.contains([':', '\n', '<']))
        });
        ThinkTags {
            opened,
            ..ThinkTags::default()
        }
    }

    pub(crate) fn push(&mut self, t: &str) -> Vec<Chunk> {
        let mut out = Vec::new();
        self.held.push_str(t);
        if self.state == ThinkState::Start {
            let seen = self.held.trim_start();
            if let Some(rest) = seen.strip_prefix(Self::OPEN) {
                self.held = rest.to_string();
                self.state = ThinkState::Thinking;
            } else if Self::OPEN.starts_with(seen) {
                return out;
            } else if self.opened {
                self.state = ThinkState::Thinking;
            } else {
                self.state = ThinkState::Reply;
            }
        }
        if self.state == ThinkState::Thinking {
            if let Some(at) = self.held.find(Self::CLOSE) {
                out.push(Chunk::Reasoning(self.held[..at].to_string()));
                self.held.drain(..at + Self::CLOSE.len());
                self.state = ThinkState::Reply;
            } else {
                // Keep back what may be the start of the closing tag.
                let keep = (1..Self::CLOSE.len())
                    .rev()
                    .find(|n| self.held.ends_with(&Self::CLOSE[..*n]))
                    .unwrap_or(0);
                let send = self.held.len() - keep;
                out.push(Chunk::Reasoning(self.held.drain(..send).collect()));
                return out;
            }
        }
        out.push(Chunk::Text(std::mem::take(&mut self.held)));
        out
    }

    /// What was held back when the stream ends.
    pub(crate) fn flush(&mut self) -> Vec<Chunk> {
        let rest = std::mem::take(&mut self.held);
        let thinking = match self.state {
            ThinkState::Start => self.opened,
            ThinkState::Thinking => true,
            ThinkState::Reply => false,
        };
        vec![if thinking {
            Chunk::Reasoning(rest)
        } else {
            Chunk::Text(rest)
        }]
    }
}

/// `stream`, the reply to `prompt`, with the thinking in its text as
/// [`Chunk::Reasoning`].
pub(crate) fn split(stream: TokenStream, prompt: &str) -> TokenStream {
    let state = (stream, ThinkTags::after(prompt), false);
    let out = futures_util::stream::unfold(state, |(mut stream, mut tags, done)| async move {
        if done {
            return None;
        }
        let next = stream.next().await;
        let done = next.is_none();
        let (chunks, last) = match next {
            Some(Ok(Chunk::Text(t))) => (tags.push(&t), None),
            // Held text goes before the reason the reply ended.
            Some(end @ (Ok(Chunk::Finish(_)) | Err(_))) => (tags.flush(), Some(end)),
            Some(other) => (Vec::new(), Some(other)),
            None => (tags.flush(), None),
        };
        let items: Vec<Result<Chunk, BackendError>> = chunks
            .into_iter()
            .filter(|c| !matches!(c, Chunk::Text(t) | Chunk::Reasoning(t) if t.is_empty()))
            .map(Ok)
            .chain(last)
            .collect();
        Some((futures_util::stream::iter(items), (stream, tags, done)))
    });
    Box::pin(out.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Finish, Kind};

    /// `items` after `prompt`: the thinking, the text, and what came last.
    async fn read(
        prompt: &str,
        items: Vec<Result<Chunk, BackendError>>,
    ) -> (String, String, Result<Chunk, String>) {
        let got: Vec<_> = split(Box::pin(futures_util::stream::iter(items)), prompt)
            .map(|c| c.map_err(|e| e.to_string()))
            .collect()
            .await;
        let (mut thinking, mut text) = (String::new(), String::new());
        for c in &got {
            match c {
                Ok(Chunk::Reasoning(t)) => {
                    assert!(!t.is_empty() && text.is_empty(), "{got:?}");
                    thinking.push_str(t);
                }
                Ok(Chunk::Text(t)) => {
                    assert!(!t.is_empty(), "{got:?}");
                    text.push_str(t);
                }
                _ => {}
            }
        }
        (thinking, text, got.last().unwrap().clone())
    }

    fn pieces(reply: &str, size: usize) -> Vec<Result<Chunk, BackendError>> {
        let chars: Vec<char> = reply.chars().collect();
        chars
            .chunks(size)
            .map(|c| Ok(Chunk::Text(c.iter().collect())))
            .collect()
    }

    #[tokio::test]
    async fn thinking_is_split_off_however_the_text_arrives() {
        for size in 1..24 {
            for (prompt, reply, thinking, text) in [
                (
                    "Rin:",
                    "<think>Tir\u{e9}d.</think>Sit.",
                    "Tir\u{e9}d.",
                    "Sit.",
                ),
                ("Rin:", "\n<think>a < b</think>Sit.", "a < b", "Sit."),
                ("Rin:", "Sit <think>x</think>", "", "Sit <think>x</think>"),
                ("Rin:", " <3 you", "", " <3 you"),
                ("Rin:", "Sit.</think>", "", "Sit.</think>"),
                // Cut off by the length.
                ("Rin:", "<think>They met </th", "They met </th", ""),
                ("Rin:", "<thi", "", "<thi"),
                // The prompt opened the tag.
                ("AI\n<think>\n", "Tired.</think>Sit.", "Tired.", "Sit."),
                (
                    "AI\n<think>\nRin Oh:",
                    "Tired.</think>Sit.",
                    "Tired.",
                    "Sit.",
                ),
                ("AI\n<think>", "<think>Tired.</think>Sit.", "Tired.", "Sit."),
                ("AI\n<think>", "</think>Sit.", "", "Sit."),
                ("AI\n<think>", "They met", "They met", ""),
                ("AI\n<think>", "<", "<", ""),
                // It opened and closed it, or goes on with a reply.
                ("AI\n<think>\n\n</think>\n\n", "Sit.", "", "Sit."),
                ("<think>\nRin: She said", " sit.", "", " sit."),
                ("What is <think>?\nRin:", "A tag.", "", "A tag."),
            ] {
                let mut items = pieces(reply, size);
                items.push(Ok(Chunk::Finish(Finish::Length)));
                let got = read(prompt, items).await;
                let want = (
                    thinking.to_string(),
                    text.to_string(),
                    Ok(Chunk::Finish(Finish::Length)),
                );
                assert_eq!(got, want, "{prompt:?} {reply:?} by {size}");
            }
        }
    }

    /// Ollama, llama.cpp and the text API, each in its own shape.
    /// KoboldCpp is covered by the server's tests.
    #[tokio::test]
    async fn each_text_backend_is_split() {
        use axum::routing::post;
        let app = axum::Router::new()
            .route(
                "/api/generate",
                post(|| async {
                    "{\"response\":\"<think>Hm\"}\n{\"response\":\"</think>Hi\",\"done_reason\":\"stop\"}\n"
                }),
            )
            .route(
                "/completion",
                post(|| async {
                    "data: {\"content\":\"<think>Hm\"}\n\ndata: {\"content\":\"</think>Hi\",\"stop\":true}\n\n"
                }),
            )
            .route(
                "/v1/completions",
                post(|| async {
                    "data: {\"choices\":[{\"text\":\"<think>Hm\"}]}\n\n\
                     data: {\"choices\":[{\"text\":\"</think>Hi\",\"finish_reason\":\"stop\"}]}\n\n"
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let target = crate::Target::new(
            reqwest::Client::new(),
            &url::Url::parse(&url).unwrap(),
            None,
        );
        let req = crate::TextRequest {
            model: Some("m".into()),
            ..crate::TextRequest::default()
        };
        for kind in [Kind::Ollama, Kind::Llamacpp, Kind::Openai] {
            let got: Vec<Chunk> = crate::stream(&target, kind, &req)
                .await
                .unwrap()
                .map(Result::unwrap)
                .collect()
                .await;
            let want = [
                Chunk::Reasoning("Hm".into()),
                Chunk::Text("Hi".into()),
                Chunk::Finish(Finish::Stop),
            ];
            assert_eq!(got, want, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn held_text_survives_an_error_or_a_silent_end() {
        let mut items = pieces("<think>Hm </thi", 4);
        items.push(Err(BackendError::BadResponse("gone".into())));
        let (thinking, _, last) = read("", items).await;
        assert_eq!(thinking, "Hm </thi");
        assert!(last.unwrap_err().contains("gone"));

        let (_, text, _) = read("", pieces("<thi", 4)).await;
        assert_eq!(text, "<thi");
    }
}
