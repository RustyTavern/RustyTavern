// SPDX-License-Identifier: AGPL-3.0-or-later

//! Settings scopes (SYS-17, ARCHITECTURE.md 6.4).
//!
//! A setting is one key in one scope. The value a chat uses is found by
//! walking the scopes from the most general to the most specific; the last
//! scope that has the key wins. Nothing here saves a whole settings object,
//! so two tabs that change different keys never overwrite each other.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a setting lives, from most general to most specific. Per-tab
/// overrides are not stored: the tab sends them with each generation
/// (`overrides`), they apply over every scope here, and they stay in the
/// tab until the user saves them into one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    User,
    Connection(i64),
    Preset(i64),
    Character(i64),
    Group(i64),
    Chat(i64),
}

impl Scope {
    /// Lower ranks are overridden by higher ones.
    pub fn rank(self) -> u8 {
        match self {
            Scope::User => 0,
            Scope::Connection(_) => 1,
            Scope::Preset(_) => 2,
            Scope::Character(_) | Scope::Group(_) => 3,
            Scope::Chat(_) => 4,
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scope::User => f.write_str("user"),
            Scope::Connection(id) => write!(f, "connection:{id}"),
            Scope::Preset(id) => write!(f, "preset:{id}"),
            Scope::Character(id) => write!(f, "character:{id}"),
            Scope::Group(id) => write!(f, "group:{id}"),
            Scope::Chat(id) => write!(f, "chat:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "unknown settings scope {0:?}; use user, connection:<id>, preset:<id>, character:<id>, group:<id> or chat:<id>"
)]
pub struct BadScope(pub String);

impl FromStr for Scope {
    type Err = BadScope;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "user" {
            return Ok(Scope::User);
        }
        let bad = || BadScope(s.to_string());
        let (kind, id) = s.split_once(':').ok_or_else(bad)?;
        let id: i64 = id.parse().map_err(|_| bad())?;
        if id <= 0 {
            return Err(bad());
        }
        Ok(match kind {
            "connection" => Scope::Connection(id),
            "preset" => Scope::Preset(id),
            "character" => Scope::Character(id),
            "group" => Scope::Group(id),
            "chat" => Scope::Chat(id),
            _ => return Err(bad()),
        })
    }
}

impl Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Keys are short dotted names such as `sampler.temperature`: 1 to 200 of
/// a-z, 0-9, `_`, `-` and `.`.
pub fn valid_key(key: &str) -> bool {
    (1..=200).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
}

/// Largest stored value, so one key cannot hold a whole chat.
pub const MAX_VALUE_BYTES: usize = 1 << 20;

/// One stored setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub value: Value,
    pub rev: i64,
}

/// A resolved value and the scope it came from, so the UI can show
/// "from preset" or "overridden in this chat".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resolved {
    pub value: Value,
    pub from: Scope,
    pub rev: i64,
}

/// Merges layers by scope rank. Layers may come in any order; two layers of
/// the same rank (a character and a group) apply in the order given.
pub fn resolve<'a>(
    layers: impl IntoIterator<Item = (Scope, &'a BTreeMap<String, Entry>)>,
) -> BTreeMap<String, Resolved> {
    let mut layers: Vec<_> = layers.into_iter().collect();
    layers.sort_by_key(|(scope, _)| scope.rank());
    let mut out = BTreeMap::new();
    for (scope, entries) in layers {
        for (key, entry) in entries {
            out.insert(
                key.clone(),
                Resolved {
                    value: entry.value.clone(),
                    from: scope,
                    rev: entry.rev,
                },
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layer(pairs: &[(&str, Value)]) -> BTreeMap<String, Entry> {
        pairs
            .iter()
            .map(|(k, v)| {
                (
                    k.to_string(),
                    Entry {
                        value: v.clone(),
                        rev: 1,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn scopes_round_trip() {
        for s in [
            "user",
            "connection:1",
            "preset:2",
            "character:3",
            "group:4",
            "chat:5",
        ] {
            assert_eq!(s.parse::<Scope>().unwrap().to_string(), s);
        }
        for bad in [
            "", "chat", "chat:", "chat:x", "chat:0", "chat:-1", "tab:1", "User",
        ] {
            assert!(bad.parse::<Scope>().is_err(), "{bad}");
        }
    }

    #[test]
    fn most_specific_scope_wins_regardless_of_order() {
        let user = layer(&[("temp", json!(1.0)), ("max", json!(200))]);
        let preset = layer(&[("temp", json!(0.7))]);
        let chat = layer(&[("temp", json!(1.2))]);
        let r = resolve([
            (Scope::Chat(9), &chat),
            (Scope::User, &user),
            (Scope::Preset(3), &preset),
        ]);
        assert_eq!(r["temp"].value, json!(1.2));
        assert_eq!(r["temp"].from, Scope::Chat(9));
        assert_eq!(r["max"].from, Scope::User);
    }

    #[test]
    fn keys() {
        assert!(valid_key("sampler.temperature"));
        assert!(valid_key("a-b_c.1"));
        assert!(!valid_key(""));
        assert!(!valid_key("Temp"));
        assert!(!valid_key("a b"));
        assert!(!valid_key(&"a".repeat(201)));
    }
}
