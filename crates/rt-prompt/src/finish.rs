// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finishing a reply that the token limit cut off mid-sentence (#491).
//!
//! The continuation is sent as the original prompt with the partial reply
//! after it, byte for byte, so the backend's prompt cache still holds
//! everything but the new tokens. It runs only until the first sentence
//! ends.

/// Default token budget for the continuation.
pub const DEFAULT_BUDGET: u32 = 40;
/// Smallest and largest budget a setting may ask for.
pub const MIN_BUDGET: u32 = 10;
pub const MAX_BUDGET: u32 = 100;

/// The budget from a setting, kept within range.
pub fn budget(setting: Option<u64>) -> u32 {
    setting.map_or(DEFAULT_BUDGET, |n| {
        n.clamp(MIN_BUDGET as u64, MAX_BUDGET as u64) as u32
    })
}

/// The prompt for the continuation: the original prompt with the partial
/// reply, exactly as the model wrote it, appended. Nothing before it may
/// change, or the backend has to process the whole prompt again.
pub fn continuation_prompt(prompt: &str, partial: &str) -> String {
    let mut out = String::with_capacity(prompt.len() + partial.len());
    out.push_str(prompt);
    out.push_str(partial);
    out
}

/// Ends a sentence.
fn is_stop(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\u{2026}')
}

/// May follow a sentence end and still belong to it: closing quotes,
/// brackets and the `*` or `_` that close an action.
fn is_closer(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '\u{201D}' | '\u{2019}' | '\u{00BB}' | ')' | ']' | '*' | '_' | '~'
    )
}

/// Whether the text, ignoring trailing whitespace, ends a sentence.
pub fn ends_sentence(text: &str) -> bool {
    let trimmed = text.trim_end().trim_end_matches(is_closer);
    trimmed.chars().next_back().is_some_and(is_stop)
}

/// Where the first sentence in `text` ends: the byte offset just after its
/// punctuation and any closing quotes or asterisks. Only an end followed by
/// whitespace counts, since more dots or a quote may still be on the way
/// while the text streams, and `3.5` is not a sentence end.
pub fn first_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if !is_stop(c) {
            continue;
        }
        let mut end = None;
        while let Some(&(i, n)) = chars.peek() {
            if is_stop(n) || is_closer(n) {
                chars.next();
                continue;
            }
            if n.is_whitespace() {
                end = Some(i);
            }
            break;
        }
        if end.is_some() {
            return end;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuation_prompt_is_the_prefix_plus_the_partial_reply() {
        let prompt = "### Instruction:\nBe Ann.\n### Response:\nAnn:";
        let partial = " She opened the door and";
        let out = continuation_prompt(prompt, partial);
        assert_eq!(
            out.as_bytes(),
            [prompt.as_bytes(), partial.as_bytes()].concat()
        );
        assert!(out.starts_with(prompt));
    }

    #[test]
    fn sentence_ends() {
        for t in [
            "She left.",
            "Really?!",
            "Wait...",
            "Wait\u{2026}",
            "\"Go now.\"",
            "*She smiles.*",
            "(Quietly.)  \n",
            "\u{201C}Fine.\u{201D}",
        ] {
            assert!(ends_sentence(t), "{t:?}");
        }
        for t in ["She opened the", "\"Go now", "*She smiles", "", "3.5 and"] {
            assert!(!ends_sentence(t), "{t:?}");
        }
    }

    #[test]
    fn first_end_needs_space_after() {
        assert_eq!(first_end(" the door. Then"), Some(10));
        assert_eq!(first_end(" the door.\" She"), Some(11));
        assert_eq!(first_end(" smiles.* Then"), Some(9));
        assert_eq!(first_end(" wait... no"), Some(8));
        assert_eq!(first_end(" costs 3.5 coins"), None);
        // Still streaming: a quote may follow.
        assert_eq!(first_end(" the door."), None);
        assert_eq!(first_end("Hi!\nNext"), Some(3));
    }

    #[test]
    fn budget_is_clamped() {
        assert_eq!(budget(None), 40);
        assert_eq!(budget(Some(5)), 10);
        assert_eq!(budget(Some(500)), 100);
        assert_eq!(budget(Some(60)), 60);
    }
}
