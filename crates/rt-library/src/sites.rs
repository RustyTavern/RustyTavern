// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where each site keeps its card files.
//!
//! - Botbooru: `/download/png/<post id>` (its robots.txt keeps automated
//!   clients out of `/api/` and `/post/`, so nothing else is used).
//! - Chub: the public character API for metadata, then the card PNG on its
//!   avatar CDN, which answers `If-None-Match`.
//! - RisuRealm: the public PNG download.

use serde::Deserialize;
use url::Url;

use crate::fetch::{FetchError, Fetched, Fetcher, Result};
use crate::source::{SourceKind, SourceRef};

/// Site base URLs; tests point them at a local server.
#[derive(Debug, Clone)]
pub struct Sites {
    pub botbooru: Url,
    pub chub_api: Url,
    pub chub_avatars: Url,
    pub risu: Url,
}

impl Default for Sites {
    fn default() -> Self {
        let u = |s: &str| Url::parse(s).expect("static url");
        Sites {
            botbooru: u("https://botbooru.com/"),
            chub_api: u("https://api.chub.ai/"),
            chub_avatars: u("https://avatars.charhub.io/"),
            risu: u("https://realm.risuai.net/"),
        }
    }
}

/// A card file as downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardFile {
    pub bytes: Vec<u8>,
    /// For the next conditional request.
    pub etag: Option<String>,
    /// The site's own "last changed" stamp, where it has one (Chub).
    pub remote_updated: Option<String>,
}

/// One Chub search result.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct ChubHit {
    pub name: String,
    /// `creator/slug`, the source id.
    #[serde(rename = "fullPath")]
    pub full_path: String,
    #[serde(default)]
    pub tagline: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default, rename = "starCount")]
    pub stars: Option<u64>,
}

impl ChubHit {
    pub fn creator(&self) -> &str {
        self.full_path.split('/').next().unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
struct ChubSearch {
    data: ChubNodes,
}

#[derive(Debug, Deserialize)]
struct ChubNodes {
    nodes: Vec<ChubHit>,
}

#[derive(Debug, Deserialize)]
struct ChubMeta {
    node: ChubNode,
}

#[derive(Debug, Deserialize)]
struct ChubNode {
    #[serde(rename = "lastActivityAt")]
    last_activity_at: Option<String>,
    /// Where the card PNG really is. The CDN folder is not always the
    /// `creator/slug` path (it can be `creator_<n>/slug`).
    #[serde(default)]
    max_res_url: Option<String>,
}

impl Sites {
    fn join(base: &Url, path: &str) -> Result<Url> {
        base.join(path)
            .map_err(|e| FetchError::Invalid(format!("bad site address: {e}")))
    }

    /// Where the card file for `source` lives. Generic URLs are their own.
    pub fn card_url(&self, source: &SourceRef) -> Result<Url> {
        let id = &source.remote_id;
        match source.kind {
            SourceKind::Botbooru => Self::join(&self.botbooru, &format!("download/png/{id}")),
            SourceKind::Chub => Self::join(
                &self.chub_avatars,
                &format!("avatars/{id}/chara_card_v2.png"),
            ),
            SourceKind::Risu => Self::join(
                &self.risu,
                &format!("api/v1/download/png-v3/{id}?non_commercial=true"),
            ),
            SourceKind::Url => Url::parse(id).map_err(|e| FetchError::Invalid(e.to_string())),
        }
    }

    /// Downloads the card for a known site. `None` means unchanged since
    /// `etag`. Generic URLs go through the caller's own guarded client.
    pub async fn download(
        &self,
        f: &Fetcher,
        source: &SourceRef,
        etag: Option<&str>,
    ) -> Result<Option<CardFile>> {
        if source.kind == SourceKind::Url {
            return Err(FetchError::Invalid(
                "plain card URLs are fetched by the caller".into(),
            ));
        }
        let (remote_updated, url) = match source.kind {
            SourceKind::Chub => {
                let (updated, file) = self.chub_meta(f, &source.remote_id).await?;
                (updated, file.map_or_else(|| self.card_url(source), Ok)?)
            }
            _ => (None, self.card_url(source)?),
        };
        match f.get(&url, etag).await? {
            Fetched::NotModified => Ok(None),
            Fetched::Body { bytes, etag, .. } => Ok(Some(CardFile {
                bytes,
                etag,
                remote_updated,
            })),
        }
    }

    /// Searches Chub's public character list by name: one paced request.
    pub async fn chub_search(&self, f: &Fetcher, query: &str, first: u32) -> Result<Vec<ChubHit>> {
        let mut url = Self::join(&self.chub_api, "search")?;
        url.query_pairs_mut()
            .append_pair("search", query)
            .append_pair("first", &first.to_string())
            .append_pair("page", "1")
            .append_pair("namespace", "characters")
            .append_pair("nsfw", "true")
            .append_pair("nsfl", "true")
            .append_pair("include_forks", "true");
        match f.get(&url, None).await? {
            Fetched::Body { bytes, .. } => {
                let found: ChubSearch = serde_json::from_slice(&bytes).map_err(|e| {
                    FetchError::Invalid(format!("Chub sent an unexpected search answer ({e})"))
                })?;
                Ok(found.data.nodes)
            }
            Fetched::NotModified => Ok(Vec::new()),
        }
    }

    /// Chub's `lastActivityAt` and the card file's address, when it names
    /// one on the avatar CDN. Also confirms the card still exists before
    /// the PNG is requested, so a removed card reads as not found rather
    /// than as a stale CDN copy.
    async fn chub_meta(&self, f: &Fetcher, path: &str) -> Result<(Option<String>, Option<Url>)> {
        let url = Self::join(&self.chub_api, &format!("api/characters/{path}"))?;
        match f.get(&url, None).await? {
            Fetched::Body { bytes, .. } => {
                let meta: ChubMeta = serde_json::from_slice(&bytes).map_err(|e| {
                    FetchError::Invalid(format!("Chub sent an unexpected answer ({e})"))
                })?;
                // Only the CDN is trusted as a download address.
                let file = meta
                    .node
                    .max_res_url
                    .and_then(|u| Url::parse(&u).ok())
                    .filter(|u| {
                        u.host_str() == self.chub_avatars.host_str()
                            && u.port_or_known_default()
                                == self.chub_avatars.port_or_known_default()
                    });
                Ok((meta.node.last_activity_at, file))
            }
            Fetched::NotModified => Ok((None, None)),
        }
    }
}
