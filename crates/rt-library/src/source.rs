// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which site a link points to, and the card's id there.

use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Botbooru,
    Chub,
    Risu,
    /// A direct link to a PNG, JSON or CHARX card anywhere else.
    Url,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Botbooru => "botbooru",
            SourceKind::Chub => "chub",
            SourceKind::Risu => "risu",
            SourceKind::Url => "url",
        }
    }

    pub fn parse(s: &str) -> Option<SourceKind> {
        Some(match s {
            "botbooru" => SourceKind::Botbooru,
            "chub" => SourceKind::Chub,
            "risu" => SourceKind::Risu,
            "url" => SourceKind::Url,
            _ => return None,
        })
    }
}

/// A card on a site: the kind and the id that stays the same across
/// updates (Botbooru post id, Chub `creator/slug`, RisuRealm uuid, or the
/// URL itself).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRef {
    pub kind: SourceKind,
    pub remote_id: String,
}

impl SourceRef {
    /// Recognizes a link the way people paste it: a card page, a download
    /// link or a CDN image. Anything else on http(s) is a generic card URL.
    pub fn from_url(raw: &str) -> Option<SourceRef> {
        let url = Url::parse(raw.trim()).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let host = url.host_str()?.to_ascii_lowercase();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let segs: Vec<&str> = url
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let found = match host {
            "botbooru.com" => match segs.as_slice() {
                ["character" | "post", id, ..] | ["download", "png", id, ..] => {
                    numeric(id).map(|id| (SourceKind::Botbooru, id))
                }
                _ => None,
            },
            "chub.ai" | "characterhub.org" | "venus.chub.ai" => match segs.as_slice() {
                ["characters", creator, slug, ..] => chub_path(creator, slug),
                _ => None,
            },
            "avatars.charhub.io" => match segs.as_slice() {
                ["avatars", creator, slug, ..] => chub_path(creator, slug),
                _ => None,
            },
            "api.chub.ai" => match segs.as_slice() {
                ["api", "characters", creator, slug, ..] => chub_path(creator, slug),
                _ => None,
            },
            "realm.risuai.net" => match segs.as_slice() {
                ["character", id, ..] if is_risu_id(id) => {
                    Some((SourceKind::Risu, id.to_ascii_lowercase()))
                }
                _ => None,
            },
            _ => None,
        };
        Some(match found {
            Some((kind, remote_id)) => SourceRef { kind, remote_id },
            None => SourceRef {
                kind: SourceKind::Url,
                remote_id: url.to_string(),
            },
        })
    }

    /// The page people open for this card.
    pub fn page_url(&self) -> String {
        match self.kind {
            SourceKind::Botbooru => format!("https://botbooru.com/character/{}", self.remote_id),
            SourceKind::Chub => format!("https://chub.ai/characters/{}", self.remote_id),
            SourceKind::Risu => format!("https://realm.risuai.net/character/{}", self.remote_id),
            SourceKind::Url => self.remote_id.clone(),
        }
    }
}

/// The sources a card names itself, best first: ids that importers write
/// into `extensions` (Chub's `full_path`, Botbooru's `post_id`, RisuRealm
/// links), then any card link in the V3 `source` list. Chub comes first
/// because it can be watched; Botbooru cannot (ARCHITECTURE.md 11.2).
pub fn from_card(fields: &serde_json::Map<String, serde_json::Value>) -> Vec<SourceRef> {
    use serde_json::Value;
    let ext = fields.get("extensions").and_then(Value::as_object);
    let ext_str = |site: &str, key: &str| -> Option<String> {
        let v = ext?.get(site)?.get(key)?;
        match v {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let mut out: Vec<SourceRef> = Vec::new();
    let mut push = |s: Option<SourceRef>| {
        if let Some(s) = s
            && !out.contains(&s)
        {
            out.push(s);
        }
    };
    push(
        ext_str("chub", "full_path")
            .and_then(|p| SourceRef::from_url(&format!("https://chub.ai/characters/{p}")))
            .filter(|s| s.kind == SourceKind::Chub),
    );
    push(
        ext_str("botbooru", "post_id")
            .and_then(|id| numeric(&id))
            .map(|remote_id| SourceRef {
                kind: SourceKind::Botbooru,
                remote_id,
            }),
    );
    let mut links: Vec<String> = fields
        .get("source")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    links.sort_by_key(|l| !l.contains("risuai.net"));
    for l in links {
        push(SourceRef::from_url(&l).filter(|s| s.kind != SourceKind::Url));
    }
    out
}

fn numeric(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_string())
}

fn slug_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && s != "."
        && s != ".."
}

fn chub_path(creator: &str, slug: &str) -> Option<(SourceKind, String)> {
    (slug_ok(creator) && slug_ok(slug)).then(|| (SourceKind::Chub, format!("{creator}/{slug}")))
}

fn is_risu_id(s: &str) -> bool {
    (8..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(url: &str) -> (SourceKind, String) {
        let s = SourceRef::from_url(url).unwrap();
        (s.kind, s.remote_id)
    }

    #[test]
    fn recognizes_card_links() {
        assert_eq!(
            r("https://botbooru.com/character/24821"),
            (SourceKind::Botbooru, "24821".into())
        );
        assert_eq!(
            r("https://botbooru.com/download/png/7?lorebook=false"),
            (SourceKind::Botbooru, "7".into())
        );
        for u in [
            "https://chub.ai/characters/ann/cat-girl-1a2b",
            "https://www.chub.ai/characters/ann/cat-girl-1a2b?tab=x",
            "https://characterhub.org/characters/ann/cat-girl-1a2b",
            "https://venus.chub.ai/characters/ann/cat-girl-1a2b",
            "https://avatars.charhub.io/avatars/ann/cat-girl-1a2b/chara_card_v2.png",
            "https://api.chub.ai/api/characters/ann/cat-girl-1a2b?full=true",
        ] {
            assert_eq!(r(u), (SourceKind::Chub, "ann/cat-girl-1a2b".into()), "{u}");
        }
        assert_eq!(
            r("https://realm.risuai.net/character/7ADB0ED8-d818-55c8-20b3-506980fb40f0"),
            (
                SourceKind::Risu,
                "7adb0ed8-d818-55c8-20b3-506980fb40f0".into()
            )
        );
    }

    #[test]
    fn anything_else_is_a_plain_url() {
        assert_eq!(r("https://example.com/cards/a.png").0, SourceKind::Url);
        assert_eq!(r("https://botbooru.com/profile/12").0, SourceKind::Url);
        assert_eq!(r("https://chub.ai/characters/ann").0, SourceKind::Url);
        assert_eq!(r("https://chub.ai/characters/../x/y").0, SourceKind::Url);
        assert!(SourceRef::from_url("ftp://example.com/a.png").is_none());
        assert!(SourceRef::from_url("not a url").is_none());
    }

    #[test]
    fn cards_name_their_sources() {
        let fields = serde_json::json!({
            "extensions": {
                "botbooru": {"post_id": 24821, "full_path": "ignored"},
                "chub": {"full_path": "ann/cat-girl-1a2b", "id": 5}
            },
            "source": ["https://realm.risuai.net/character/7adb0ed8-d818-55c8-20b3-506980fb40f0", "lettuceai:x", "https://example.com/a.png"]
        });
        let found: Vec<(SourceKind, String)> = from_card(fields.as_object().unwrap())
            .into_iter()
            .map(|s| (s.kind, s.remote_id))
            .collect();
        assert_eq!(
            found,
            [
                (SourceKind::Chub, "ann/cat-girl-1a2b".into()),
                (SourceKind::Botbooru, "24821".into()),
                (
                    SourceKind::Risu,
                    "7adb0ed8-d818-55c8-20b3-506980fb40f0".into()
                ),
            ]
        );
        let odd = serde_json::json!({"extensions": {"chub": {"full_path": "../x"}, "botbooru": {"post_id": "abc"}}});
        assert!(from_card(odd.as_object().unwrap()).is_empty());
        assert!(from_card(&serde_json::Map::new()).is_empty());
    }

    #[test]
    fn kinds_round_trip_and_pages_point_home() {
        for k in [
            SourceKind::Botbooru,
            SourceKind::Chub,
            SourceKind::Risu,
            SourceKind::Url,
        ] {
            assert_eq!(SourceKind::parse(k.as_str()), Some(k));
        }
        let s = SourceRef::from_url("https://avatars.charhub.io/avatars/ann/cat/chara_card_v2.png")
            .unwrap();
        assert_eq!(s.page_url(), "https://chub.ai/characters/ann/cat");
    }
}
