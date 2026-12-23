// SPDX-License-Identifier: AGPL-3.0-or-later

//! The name variables `{{user}}` and `{{char}}`, and the older `<USER>` and
//! `<BOT>`. Stored text keeps them, so a chat follows a renamed or switched
//! persona; whatever shows or sends the text fills them in. The web client
//! has a twin in `web/src/lib/chat/names.ts`; other macros run only in the
//! prompt (`rt_prompt::macros`).

use std::borrow::Cow;

/// The variable `text` starts with: its length and whether it is the user.
/// Looks no further than the variable, so a text full of `{` or `<` stays
/// cheap.
fn at_start(text: &str) -> Option<(usize, bool)> {
    let starts = |s: &str, with: &str| {
        s.get(..with.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(with))
    };
    if let Some(rest) = text.strip_prefix("{{") {
        let name = rest.trim_start();
        let user = starts(name, "user");
        if !user && !starts(name, "char") {
            return None;
        }
        let after = name.get(4..)?.trim_start().strip_prefix("}}")?;
        return Some((text.len() - after.len(), user));
    }
    if starts(text, "<user>") {
        return Some((6, true));
    }
    starts(text, "<bot>").then_some((5, false))
}

/// `text` with the names filled in. Borrowed when it has no variable.
pub fn fill<'a>(text: &'a str, char_name: &str, user_name: &str) -> Cow<'a, str> {
    let mut out = String::new();
    let mut copied = 0;
    let mut from = 0;
    while let Some(pos) = text[from..].find(['{', '<']) {
        let at = from + pos;
        if let Some((len, user)) = at_start(&text[at..]) {
            out.push_str(&text[copied..at]);
            out.push_str(if user { user_name } else { char_name });
            copied = at + len;
            from = copied;
        } else {
            from = at + 1;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// Whether [`fill`] would change `text`.
pub fn has(text: &str) -> bool {
    text.match_indices(['{', '<'])
        .any(|(at, _)| at_start(&text[at..]).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_filled_in_any_spelling() {
        let f = |t| fill(t, "Sera", "Rin").into_owned();
        assert_eq!(
            f("{{Char}} sees {{ user }}, <BOT> and <User>."),
            "Sera sees Rin, Sera and Rin."
        );
        assert_eq!(f("{{{user}}}"), "{Rin}");
        assert_eq!(f("{{random::{{user}}::é}}"), "{{random::Rin::é}}");
        assert_eq!(f("{{setvar::who::{{char}}}}"), "{{setvar::who::Sera}}");
    }

    #[test]
    fn other_text_stays_and_names_are_not_filled_twice() {
        for t in ["", "a < b > c", "<b>{{time}}", "{{user", "{{users}}", "<é"] {
            assert!(!has(t), "{t}");
            assert!(matches!(fill(t, "A", "B"), Cow::Borrowed(s) if s == t));
        }
        assert!(!has(&"<{{".repeat(300_000)), "linear, or this never ends");
        assert!(has("x {{USER}}"));
        assert_eq!(fill("{{user}}{{char}}", "C", "{{char}}"), "{{char}}C");
    }
}
