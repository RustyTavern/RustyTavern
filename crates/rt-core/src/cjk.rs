// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chinese, Japanese and Korean text. Chinese and Japanese have no spaces
//! and Korean glues words together, so whatever looks for words in a text
//! looks for these in the text itself (#181).

/// Whether text with this character cannot be split into words at spaces
/// and punctuation.
pub fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x11FF        // Hangul Jamo
        | 0x2E80..=0x2FDF      // Radicals
        | 0x3005..=0x3007      // Iteration mark, closing mark, zero
        | 0x3040..=0x31FF      // Kana, Bopomofo, Hangul Compatibility Jamo
        | 0x3400..=0x4DBF      // Han extension A
        | 0x4E00..=0x9FFF      // Han
        | 0xA960..=0xA97F      // Hangul Jamo extended A
        | 0xAC00..=0xD7FF      // Hangul
        | 0xF900..=0xFAFF      // Han compatibility
        | 0xFF66..=0xFFDC      // Half-width kana and Hangul
        | 0x1AFF0..=0x1B16F    // Kana supplements
        | 0x20000..=0x3FFFF    // Han extensions B and later
    )
}
