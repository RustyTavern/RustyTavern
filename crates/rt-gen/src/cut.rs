// SPDX-License-Identifier: AGPL-3.0-or-later

//! Ends a reply at a stop sequence here, for models that refuse to be sent
//! any.

use futures_util::StreamExt;

use crate::{BackendError, Chunk, Finish, TokenStream};

struct Cut {
    stops: Vec<String>,
    /// Text that may be the start of a stop sequence.
    held: String,
    over: bool,
}

impl Cut {
    fn push(&mut self, t: &str) -> Vec<Chunk> {
        self.held.push_str(t);
        if let Some(at) = self.stops.iter().filter_map(|s| self.held.find(s)).min() {
            self.held.truncate(at);
            self.over = true;
            let mut out = self.end();
            out.push(Chunk::Finish(Finish::Stop));
            return out;
        }
        let keep = self
            .stops
            .iter()
            .flat_map(|s| s.char_indices().map(move |(n, _)| &s[..n]))
            .filter(|start| self.held.ends_with(start))
            .map(str::len)
            .max()
            .unwrap_or(0);
        let send: String = self.held.drain(..self.held.len() - keep).collect();
        text(send)
    }

    /// What was held back when no stop sequence came of it.
    fn end(&mut self) -> Vec<Chunk> {
        text(std::mem::take(&mut self.held))
    }
}

fn text(t: String) -> Vec<Chunk> {
    if t.is_empty() {
        Vec::new()
    } else {
        vec![Chunk::Text(t)]
    }
}

/// `stream` up to the first of `stops` in the reply's text, which is left
/// out. The stream is dropped there, so the service stops writing. Thinking
/// is not searched.
pub(crate) fn at_stops(stream: TokenStream, stops: &[String]) -> TokenStream {
    let stops: Vec<String> = stops.iter().filter(|s| !s.is_empty()).cloned().collect();
    if stops.is_empty() {
        return stream;
    }
    let cut = Cut {
        stops,
        held: String::new(),
        over: false,
    };
    let state = (stream, cut, false);
    let out = futures_util::stream::unfold(state, |(mut stream, mut cut, done)| async move {
        if done || cut.over {
            return None;
        }
        let next = stream.next().await;
        let done = next.is_none();
        let items: Vec<Result<Chunk, BackendError>> = match next {
            Some(Ok(Chunk::Text(t))) => cut.push(&t).into_iter().map(Ok).collect(),
            // Held text goes before the reason the reply ended.
            Some(last @ (Ok(Chunk::Finish(_)) | Err(_))) => {
                cut.end().into_iter().map(Ok).chain([last]).collect()
            }
            Some(other) => vec![other],
            None => cut.end().into_iter().map(Ok).collect(),
        };
        Some((futures_util::stream::iter(items), (stream, cut, done)))
    });
    Box::pin(out.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(items: Vec<Result<Chunk, BackendError>>) -> Vec<Result<Chunk, String>> {
        let stops = [String::new(), "<end>".into(), "\nZoë:".into()];
        at_stops(Box::pin(futures_util::stream::iter(items)), &stops)
            .map(|c| c.map_err(|e| e.to_string()))
            .collect()
            .await
    }

    /// `reply` in pieces of `size` characters: the text left and the reason.
    async fn read(reply: &str, size: usize) -> (String, Option<Finish>) {
        let chars: Vec<char> = reply.chars().collect();
        let items = chars
            .chunks(size)
            .map(|c| Ok(Chunk::Text(c.iter().collect())))
            .chain([Ok(Chunk::Finish(Finish::Length))])
            .collect();
        let chunks: Vec<Chunk> = run(items).await.into_iter().map(Result::unwrap).collect();
        let why = chunks.iter().find_map(|c| match c {
            Chunk::Finish(f) => Some(*f),
            _ => None,
        });
        (crate::text_of(&chunks), why)
    }

    #[tokio::test]
    async fn a_reply_ends_where_a_stop_sequence_starts() {
        for size in 1..30 {
            for (reply, want, why) in [
                ("Hé.\nZoë: Hi\nZoë: x", "Hé.", Finish::Stop),
                ("Hé.<end>\nZoë: Hi", "Hé.", Finish::Stop),
                ("\nZoë: Hi", "", Finish::Stop),
                // Only a name that starts a line counts.
                ("Ask Zoë: she knows", "Ask Zoë: she knows", Finish::Length),
                ("a\n\nZo went\nZo", "a\n\nZo went\nZo", Finish::Length),
                ("a <en", "a <en", Finish::Length),
                ("a\n\nZoë: b", "a\n", Finish::Stop),
            ] {
                let got = read(reply, size).await;
                assert_eq!(got, (want.to_string(), Some(why)), "{reply:?} by {size}");
            }
        }
    }

    #[tokio::test]
    async fn nothing_is_read_after_the_cut() {
        let text = |t: &str| Ok(Chunk::Text(t.into()));
        let got = run(vec![
            text("a\nZoë: b"),
            text("c"),
            Err(BackendError::BadResponse("late".into())),
        ])
        .await;
        let want = [Ok(Chunk::Text("a".into())), Ok(Chunk::Finish(Finish::Stop))];
        assert_eq!(got, want);
    }

    #[tokio::test]
    async fn thinking_passes_and_an_error_loses_no_text() {
        let thought = Chunk::Reasoning("\nZoë: hm".into());
        let got = run(vec![
            Ok(thought.clone()),
            Ok(Chunk::Text("a\nZ".into())),
            Err(BackendError::BadResponse("gone".into())),
        ])
        .await;
        assert_eq!(got[0], Ok(thought));
        assert_eq!(got[1], Ok(Chunk::Text("a".into())));
        assert_eq!(got[2], Ok(Chunk::Text("\nZ".into())));
        assert!(got[3].is_err() && got.len() == 4);
    }
}
