// SPDX-License-Identifier: AGPL-3.0-or-later

//! Splits a long text into pieces a model reads whole. One vector for a long
//! text either misses its end or blurs everything in it, so each piece gets
//! its own.

use std::ops::Range;

use crate::wordpiece::{is_cjk, is_punct};

/// A word, a punctuation mark or a CJK character: never cut in two.
struct Unit {
    start: usize,
    end: usize,
    tokens: usize,
    cut: Cut,
}

/// How good a place the end of a unit is to cut the text.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Cut {
    /// Inside something written without a space, such as `it's`.
    Tight,
    Word,
    Sentence,
}

fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？')
}

/// Marks that can follow the end of a sentence and belong to it.
fn closes(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '*' | '_' | '~' | ')' | ']' | '”' | '’' | '»' | '」' | '』'
    )
}

fn units(text: &str, tokens: impl Fn(&str) -> usize) -> Vec<Unit> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    let mut word: Option<usize> = None;
    for (i, c) in text.char_indices() {
        let alone = is_punct(c) || is_cjk(c);
        if alone || c.is_whitespace() {
            spans.extend(word.take().map(|s| s..i));
        } else {
            word.get_or_insert(i);
        }
        if alone {
            spans.push(i..i + c.len_utf8());
        }
    }
    spans.extend(word.map(|s| s..text.len()));

    let mut out: Vec<Unit> = Vec::with_capacity(spans.len());
    // Whether the text so far ends a sentence, closing marks included.
    let mut ended = false;
    for (i, s) in spans.iter().enumerate() {
        let first = text[s.clone()].chars().next().unwrap_or(' ');
        ended = ends_sentence(first) || (ended && closes(first));
        let gap = &text[s.end..spans.get(i + 1).map_or(text.len(), |n| n.start)];
        let cut = if gap.contains('\n') || (ended && (!gap.is_empty() || !first.is_ascii())) {
            Cut::Sentence
        } else if !gap.is_empty() || is_cjk(first) {
            Cut::Word
        } else {
            Cut::Tight
        };
        out.push(Unit {
            start: s.start,
            end: s.end,
            tokens: tokens(&text[s.clone()]),
            cut,
        });
    }
    out
}

/// Byte ranges of `text`, in order, that together hold every word of it,
/// each of at most `max` tokens as `tokens` counts one word. Pieces are of
/// similar length, so none is a stray last word, and end with a sentence
/// where one ends nearby. Always at least one.
///
/// The index of search by meaning goes on with a half indexed text by the
/// number of its pieces. A change to how texts are cut therefore needs a
/// migration that has every message indexed again.
pub fn split(text: &str, max: usize, tokens: impl Fn(&str) -> usize) -> Vec<Range<usize>> {
    let units = units(text, tokens);
    let mut left: usize = units.iter().map(|u| u.tokens).sum();
    let mut out = Vec::new();
    let mut from = 0;
    while left > max {
        let target = left / left.div_ceil(max);
        let mut size = 0;
        // The last unit that fits, unless there is a better place to cut.
        // One unit always goes in, even if it is too long by itself.
        let (mut end, mut end_size) = (from, units[from].tokens);
        let mut best: Option<(Cut, usize)> = None;
        for (i, u) in units.iter().enumerate().skip(from) {
            size += u.tokens;
            if size > max {
                break;
            }
            let off = size.abs_diff(target);
            let better = best.is_none_or(|(cut, d)| u.cut > cut || (u.cut == cut && off < d));
            if u.cut == Cut::Tight {
                if best.is_none() {
                    (end, end_size) = (i, size);
                }
            } else if size * 2 >= target && better {
                best = Some((u.cut, off));
                (end, end_size) = (i, size);
            }
        }
        out.push(units[from].start..units[end].end);
        left -= end_size;
        from = end + 1;
    }
    match (units.get(from), units.last()) {
        (Some(a), Some(b)) => out.push(a.start..b.end),
        _ if out.is_empty() => out.push(0..text.len()),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, max: usize) -> Vec<&str> {
        split(text, max, |_| 1)
            .into_iter()
            .map(|r| &text[r])
            .collect()
    }

    #[test]
    fn a_short_text_is_one_piece() {
        assert_eq!(words("  Hello there.  ", 10), ["Hello there."]);
        assert_eq!(words("", 10), [""]);
        assert_eq!(words(" \n ", 10), [" \n "]);
        assert_eq!(words("one two three", 3), ["one two three"]);
    }

    #[test]
    fn cuts_at_the_end_of_a_sentence() {
        assert_eq!(
            words("She ran. \"He *fell!*\" Then all was dark again there.", 12),
            ["She ran. \"He *fell!*\"", "Then all was dark again there."]
        );
        assert_eq!(
            words("a title\nand five more words here", 6),
            ["a title", "and five more words here"]
        );
        assert_eq!(words("古い城。竜が眠る", 6), ["古い城。", "竜が眠る"]);
        // `3.5` and `it's` stay whole.
        assert_eq!(words("aa it's 3.5 bb", 5), ["aa it's", "3.5 bb"]);
    }

    #[test]
    fn no_piece_is_too_long_or_left_over_and_no_word_is_lost() {
        for n in [11, 21, 95, 101, 1000] {
            let text = (0..n)
                .map(|i| format!("w{i}"))
                .collect::<Vec<_>>()
                .join(" ");
            let pieces = words(&text, 10);
            assert_eq!(pieces.join(" "), text);
            for p in &pieces {
                let len = p.split(' ').count();
                assert!((5..=10).contains(&len), "{n} words: {len} in {p}");
            }
        }
        // Nothing to cut at but punctuation.
        let text = "a-".repeat(50);
        let pieces = words(&text, 10);
        assert_eq!(pieces.concat(), text);
        assert!(pieces.iter().all(|p| p.len() <= 10));
    }

    #[test]
    fn a_word_over_the_limit_stands_alone() {
        let text = "aaaaaa b cccccc";
        let pieces = split(text, 3, str::len);
        assert_eq!(pieces, [0..6, 7..8, 9..15]);
    }
}
