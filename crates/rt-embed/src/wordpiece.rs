// SPDX-License-Identifier: AGPL-3.0-or-later

//! BERT's uncased WordPiece tokenizer, written from the published
//! algorithm: clean and lowercase the text, strip accents, split on
//! whitespace and punctuation (CJK characters stand alone), then take the
//! longest vocabulary piece at each step, `##` marking a continuation.
//! Small enough to keep here instead of pulling in a tokenizer framework.

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

pub struct WordPiece {
    vocab: HashMap<String, u32>,
    pub cls: u32,
    pub sep: u32,
    pub pad: u32,
    unk: u32,
}

/// Words longer than this become `[UNK]`, as in the reference.
const MAX_WORD_CHARS: usize = 100;

pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

/// ASCII symbols count as punctuation for BERT, as do Unicode P* classes.
pub(crate) fn is_punct(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_punctuation()
    } else {
        unicode_punct(c)
    }
}

/// A close approximation of Unicode general category P without a table
/// crate: the punctuation blocks and the common punctuation characters.
fn unicode_punct(c: char) -> bool {
    matches!(c as u32,
        0x00A1 | 0x00A7 | 0x00AB | 0x00B6 | 0x00B7 | 0x00BB | 0x00BF
        | 0x2010..=0x2027 | 0x2030..=0x205E | 0x3001..=0x3003 | 0x3008..=0x3011
        | 0x3014..=0x301F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40
        | 0xFF5B..=0xFF65 | 0xFE10..=0xFE19 | 0xFE30..=0xFE52 | 0xFE54..=0xFE6B)
}

impl WordPiece {
    /// Reads `vocab.txt`: one piece per line, the line number is its id.
    pub fn from_vocab(text: &str) -> Option<WordPiece> {
        let vocab: HashMap<String, u32> = text
            .lines()
            .enumerate()
            .map(|(i, l)| (l.to_string(), i as u32))
            .collect();
        Some(WordPiece {
            cls: *vocab.get("[CLS]")?,
            sep: *vocab.get("[SEP]")?,
            pad: *vocab.get("[PAD]")?,
            unk: *vocab.get("[UNK]")?,
            vocab,
        })
    }

    fn normalize(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if c == '\0' || c == '\u{FFFD}' || (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            {
                continue;
            }
            if c.is_whitespace() {
                out.push(' ');
            } else if is_cjk(c) {
                out.push(' ');
                out.push(c);
                out.push(' ');
            } else {
                out.push(c);
            }
        }
        out.to_lowercase()
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .collect()
    }

    fn words(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        for c in text.chars() {
            if c.is_whitespace() {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            } else if is_punct(c) {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    fn pieces(&self, word: &str, out: &mut Vec<u32>) {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() > MAX_WORD_CHARS {
            out.push(self.unk);
            return;
        }
        let mut ids = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let mut end = chars.len();
            let mut found = None;
            while start < end {
                let mut piece: String = chars[start..end].iter().collect();
                if start > 0 {
                    piece.insert_str(0, "##");
                }
                if let Some(&id) = self.vocab.get(&piece) {
                    found = Some(id);
                    break;
                }
                end -= 1;
            }
            match found {
                Some(id) => {
                    ids.push(id);
                    start = end;
                }
                None => {
                    out.push(self.unk);
                    return;
                }
            }
        }
        out.extend(ids);
    }

    /// How many ids `text` is, without `[CLS]` and `[SEP]`.
    pub fn count(&self, text: &str) -> usize {
        let mut ids = Vec::new();
        for w in Self::words(&Self::normalize(text)) {
            self.pieces(&w, &mut ids);
        }
        ids.len()
    }

    /// `[CLS] pieces [SEP]`, cut to `max_len` ids in all.
    pub fn encode(&self, text: &str, max_len: usize) -> Vec<u32> {
        let mut ids = vec![self.cls];
        for w in Self::words(&Self::normalize(text)) {
            self.pieces(&w, &mut ids);
            if ids.len() >= max_len - 1 {
                ids.truncate(max_len - 1);
                break;
            }
        }
        ids.push(self.sep);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> WordPiece {
        let vocab = [
            "[PAD]", "[UNK]", "[CLS]", "[SEP]", "cat", "##girl", "girl", "-", "cafe", "!",
        ]
        .join("\n");
        WordPiece::from_vocab(&vocab).unwrap()
    }

    #[test]
    fn splits_lowercases_and_strips_accents() {
        let t = tiny();
        assert_eq!(t.encode("Cat-Girl!", 512), [2, 4, 7, 6, 9, 3]);
        assert_eq!(t.encode("catgirl CAFÉ", 512), [2, 4, 5, 8, 3]);
        assert_eq!(t.encode("dog", 512), [2, 1, 3]);
        assert_eq!(t.encode("cat cat cat cat", 4), [2, 4, 4, 3]);
    }
}
