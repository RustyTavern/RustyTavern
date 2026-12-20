// SPDX-License-Identifier: AGPL-3.0-or-later

//! The name macros cards rely on: `{{char}}`, `{{user}}` and the older
//! `<BOT>` and `<USER>`, case-insensitively. The full macro language comes
//! with the prompt engine; this covers what cards use most.

pub fn apply(text: &str, char_name: &str, user_name: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(['{', '<']) {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let lower = rest.get(..8).unwrap_or(rest).to_ascii_lowercase();
        let hit = [
            ("{{char}}", char_name),
            ("{{user}}", user_name),
            ("<bot>", char_name),
            ("<user>", user_name),
        ]
        .into_iter()
        .find(|(pat, _)| lower.starts_with(pat));
        match hit {
            Some((pat, value)) => {
                out.push_str(value);
                rest = &rest[pat.len()..];
            }
            None => {
                let ch = rest.chars().next().unwrap_or_default();
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_replaced() {
        assert_eq!(
            super::apply(
                "{{Char}} waves at {{user}}. <BOT> and <user>, {x} <b>",
                "Sera",
                "Rin"
            ),
            "Sera waves at Rin. Sera and Rin, {x} <b>"
        );
        assert_eq!(super::apply("héllo {{char}}", "Ö", "U"), "héllo Ö");
    }
}
