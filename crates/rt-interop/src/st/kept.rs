// SPDX-License-Identifier: AGPL-3.0-or-later

//! The fields of a message's `extra` that RustyTavern has no use for, for
//! an export to write back (OPS-03). A SillyTavern file has an `extra` for
//! each swipe. RustyTavern stores the one of the swipe that was on screen
//! at the import, and the others only in the source line, so each swipe is
//! first matched to the swipe of the file that it came from.

use serde_json::{Map, Value};

use super::chats::{self, Source};
use super::export::{ExportPart, reasoning_of, text_of};

/// What RustyTavern itself keeps in a message's `extra`. It means nothing
/// outside this database.
const OWN_KEYS: [&str; 2] = ["persona_id", "group_greeting"];

/// A message as it is stored now.
#[derive(Debug, Clone, Copy)]
pub struct Stored<'a> {
    /// The line it was imported from. A copy of a chat does not have it.
    pub raw: Option<&'a str>,
    pub extra: Option<&'a Value>,
    pub swipes: &'a [Vec<ExportPart>],
    /// The texts each swipe had before it was edited.
    pub earlier: &'a [Vec<String>],
    pub active: usize,
}

/// The kept fields of every swipe, in order.
pub fn fields(m: &Stored<'_>) -> Vec<Map<String, Value>> {
    let mut out = vec![Map::new(); m.swipes.len()];
    let line: Option<Value> = m.raw.and_then(|r| serde_json::from_str(r).ok());
    if let Some(line) = &line {
        let (sources, _) = chats::sources(line);
        for (i, source) in origins(m, &sources).into_iter().enumerate() {
            if let Some(s) = source
                && let Some(extra) = s.extra.and_then(Value::as_object)
            {
                out[i] = extra.clone();
                drop_stale(&mut out[i], &m.swipes[i], text_of(&m.swipes[i]) != s.text);
            }
        }
    }
    let (Some(shown), Some(now)) = (out.get_mut(m.active), m.extra.and_then(Value::as_object))
    else {
        return out;
    };
    // The stored `extra` is of the whole message, so what changed in it
    // since the import, such as an extension's data, goes with the swipe on
    // screen.
    let then = line
        .as_ref()
        .and_then(|l| l.get("extra"))
        .and_then(Value::as_object);
    for (k, v) in now {
        if !OWN_KEYS.contains(&k.as_str()) && then.and_then(|t| t.get(k)) != Some(v) {
            shown.insert(k.clone(), v.clone());
        }
    }
    for k in then.into_iter().flat_map(Map::keys) {
        if !now.contains_key(k) {
            shown.shift_remove(k);
        }
    }
    if line.is_none() {
        let edited = m.earlier.get(m.active).is_some_and(|e| !e.is_empty());
        drop_stale(shown, &m.swipes[m.active], edited);
    }
    out
}

/// Which swipe of the file each swipe came from. Removing a swipe moves the
/// ones after it, so the text decides, then a text from before an edit, and
/// only then the place.
fn origins<'s, 'v>(m: &Stored<'_>, sources: &'s [Source<'v>]) -> Vec<Option<&'s Source<'v>>> {
    let texts: Vec<String> = m.swipes.iter().map(|s| text_of(s)).collect();
    let had = |i: usize, text: &str| {
        m.earlier
            .get(i)
            .is_some_and(|e| e.iter().any(|t| t == text))
    };
    let tests: [&dyn Fn(usize, usize) -> bool; 4] = [
        &|i, s| i == s && texts[i] == sources[s].text,
        &|i, s| texts[i] == sources[s].text,
        &|i, s| had(i, &sources[s].text),
        &|i, s| i == s,
    ];
    let mut found = vec![None; texts.len()];
    let mut taken = vec![false; sources.len()];
    for test in tests {
        for (i, slot) in found.iter_mut().enumerate() {
            if slot.is_none()
                && let Some(s) = (0..sources.len()).find(|&s| !taken[s] && test(i, s))
            {
                taken[s] = true;
                *slot = Some(&sources[s]);
            }
        }
    }
    found
}

/// Takes out what no longer fits what the swipe says. SillyTavern shows
/// `display_text` in place of the message, so a translation of the old text
/// would hide an edit, and a signature belongs to the exact thinking text.
fn drop_stale(extra: &mut Map<String, Value>, parts: &[ExportPart], edited: bool) {
    if edited {
        extra.shift_remove("display_text");
    }
    let had = extra.get("reasoning").and_then(Value::as_str);
    if had.unwrap_or_default() != reasoning_of(parts).unwrap_or_default() {
        extra.retain(|k, _| !k.starts_with("reasoning"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(t: &str) -> Vec<ExportPart> {
        vec![ExportPart {
            kind: "text".into(),
            content: t.into(),
        }]
    }

    /// Three swipes, the second on screen.
    fn line() -> Value {
        json!({
            "name": "Ada", "is_user": false, "mes": "b", "extra": {"memory": "m", "of": "b"},
            "swipes": ["a", "b", "c"], "swipe_id": 1,
            "swipe_info": [{"extra": {"of": "a"}}, {"extra": {"of": "old"}}, {"extra": {"of": "c"}}],
        })
    }

    fn of(swipes: &[&str], earlier: &[&[&str]], active: usize, extra: &Value) -> Vec<Value> {
        let swipes: Vec<_> = swipes.iter().map(|s| text(s)).collect();
        let earlier: Vec<Vec<String>> = earlier
            .iter()
            .map(|e| e.iter().map(ToString::to_string).collect())
            .collect();
        fields(&Stored {
            raw: Some(&line().to_string()),
            extra: Some(extra),
            swipes: &swipes,
            earlier: &earlier,
            active,
        })
        .into_iter()
        .map(Value::Object)
        .collect()
    }

    #[test]
    fn fields_stay_with_the_swipe_they_came_with() {
        let extra = line()["extra"].clone();
        let (a, b, c) = (json!({"of": "a"}), extra.clone(), json!({"of": "c"}));
        let all = [a.clone(), b.clone(), c.clone()];
        assert_eq!(of(&["a", "b", "c"], &[], 1, &extra), all);
        // Another swipe on screen, and a new one that came with nothing.
        assert_eq!(of(&["a", "b", "c"], &[], 0, &extra), all);
        assert_eq!(of(&["a", "b", "c", "new"], &[], 3, &extra)[3], json!({}));
        // The first is removed and the one after it edited.
        assert_eq!(of(&["B!", "c"], &[&["b"]], 0, &extra), [b.clone(), c]);
        // Longer without a kept version, as when a reply is continued.
        assert_eq!(of(&["a", "b and on", "c"], &[], 1, &extra)[1], b);
    }

    #[test]
    fn changes_since_the_import_go_with_the_swipe_on_screen() {
        let now = json!({"of": "b", "WTracker": {"value": 1}, "persona_id": 7});
        let got = of(&["a", "b", "c"], &[], 0, &now);
        assert_eq!(got[0], json!({"of": "a", "WTracker": {"value": 1}}));
        assert_eq!(got[1], line()["extra"]);
        let got = of(&["a", "b", "c"], &[], 1, &now);
        assert_eq!(got[1], json!({"of": "b", "WTracker": {"value": 1}}));
    }

    #[test]
    fn what_was_made_from_a_replaced_text_is_left_out() {
        let extra = json!({"display_text": "Hallo", "reasoning": "hm", "reasoning_signature": "s",
            "group_greeting": true, "bias": "x"});
        let raw = json!({"mes": "Hello", "extra": extra}).to_string();
        let mut parts = text("Hello");
        parts.push(ExportPart {
            kind: "reasoning".into(),
            content: "hm".into(),
        });
        let get = |raw: Option<&str>, parts: &[ExportPart], earlier: &[&str]| {
            let earlier = [earlier.iter().map(ToString::to_string).collect()];
            let mut f = fields(&Stored {
                raw,
                extra: Some(&extra),
                swipes: &[parts.to_vec()],
                earlier: &earlier,
                active: 0,
            });
            Value::Object(f.remove(0))
        };
        assert_eq!(get(Some(&raw), &parts, &[]), extra);
        let edited = text("Hi");
        assert_eq!(
            get(Some(&raw), &edited, &["Hello"]),
            json!({"group_greeting": true, "bias": "x"})
        );
        // A copy of the chat has no source line.
        let copy = get(None, &parts, &[]);
        assert_eq!(copy["display_text"], "Hallo");
        assert_eq!(copy["reasoning_signature"], "s");
        assert_eq!(get(None, &edited, &["Hello"]), json!({"bias": "x"}));
    }
}
