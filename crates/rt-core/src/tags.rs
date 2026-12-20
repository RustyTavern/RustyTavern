// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag names compared the way people mean them (ARCHITECTURE.md 9).

use unicode_normalization::UnicodeNormalization;

/// The key two tag names fold on: NFKC, lowercase, with spaces, hyphens,
/// underscores, dots, slashes, apostrophes and backticks removed (the same
/// folding Tag Merger uses, so its saved rules line up). "Cat Girl", "cat-girl" and
/// "CATGIRL" share a key; "cat" and "cats" do not (plurals are only ever
/// suggested).
pub fn key(name: &str) -> String {
    name.nfkc()
        .flat_map(char::to_lowercase)
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '-' | '_' | '.' | '/' | '\\' | '\'' | '`' | '\u{b7}' | '\u{2019}' | '\u{2010}'
                        ..='\u{2015}'
                )
        })
        .collect()
}

/// The singular a plural key most likely comes from, for suggestions:
/// `cats` to `cat`, `foxes` to `fox`, `stories` to `story`. `None` when
/// the key does not look plural.
pub fn singular(key: &str) -> Option<String> {
    let n = key.chars().count();
    if n < 4
        || !key.ends_with('s')
        || key.ends_with("ss")
        || key.ends_with("us")
        || key.ends_with("is")
    {
        return None;
    }
    if let Some(stem) = key.strip_suffix("ies") {
        return Some(format!("{stem}y"));
    }
    for end in ["ches", "shes", "xes", "zes", "sses"] {
        if key.ends_with(end) {
            return Some(key[..key.len() - 2].to_string());
        }
    }
    Some(key[..key.len() - 1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_fold_spelling_not_meaning() {
        assert_eq!(key("Cat Girl"), "catgirl");
        assert_eq!(key("cat-girl"), "catgirl");
        assert_eq!(key("CAT_GIRL"), "catgirl");
        assert_eq!(key("Ｃａｔ　Ｇｉｒｌ"), "catgirl");
        assert_eq!(key("Sci-Fi / Space"), "scifispace");
        assert_ne!(key("cat"), key("cats"));
        assert_eq!(key("Don\u{2019}t\u{b7}Stop"), "dontstop");
    }

    #[test]
    fn plurals() {
        assert_eq!(singular("cats").as_deref(), Some("cat"));
        assert_eq!(singular("foxes").as_deref(), Some("fox"));
        assert_eq!(singular("stories").as_deref(), Some("story"));
        assert_eq!(singular("witches").as_deref(), Some("witch"));
        assert_eq!(singular("boss"), None);
        assert_eq!(singular("succubus"), None);
        assert_eq!(singular("bus"), None);
        assert_eq!(singular("cat"), None);
    }
}
