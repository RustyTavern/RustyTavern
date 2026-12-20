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

#[derive(Debug, Deserialize)]
struct ChubMeta {
    node: ChubNode,
}

#[derive(Debug, Deserialize)]
struct ChubNode {
    #[serde(rename = "lastActivityAt")]
    last_activity_at: Option<String>,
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
        let remote_updated = match source.kind {
            SourceKind::Chub => self.chub_updated(f, &source.remote_id).await?,
            _ => None,
        };
        match f.get(&self.card_url(source)?, etag).await? {
            Fetched::NotModified => Ok(None),
            Fetched::Body { bytes, etag, .. } => Ok(Some(CardFile {
                bytes,
                etag,
                remote_updated,
            })),
        }
    }

    /// Chub's `lastActivityAt`. Also confirms the card still exists before
    /// the PNG is requested, so a removed card reads as not found rather
    /// than as a stale CDN copy.
    async fn chub_updated(&self, f: &Fetcher, path: &str) -> Result<Option<String>> {
        let url = Self::join(&self.chub_api, &format!("api/characters/{path}"))?;
        match f.get(&url, None).await? {
            Fetched::Body { bytes, .. } => {
                let meta: ChubMeta = serde_json::from_slice(&bytes).map_err(|e| {
                    FetchError::Invalid(format!("Chub sent an unexpected answer ({e})"))
                })?;
                Ok(meta.node.last_activity_at)
            }
            Fetched::NotModified => Ok(None),
        }
    }
}
