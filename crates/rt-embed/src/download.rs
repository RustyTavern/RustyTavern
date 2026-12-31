// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fetching model files once, checked against pinned SHA-256 hashes, so a
//! changed or tampered file is never loaded.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{EmbedError, Result};

/// One file of a model, pinned by content.
#[derive(Debug, Clone, Copy)]
pub struct ModelFile {
    /// Where it is in the model's repository.
    pub path: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

pub const USER_AGENT: &str = concat!(
    "RustyTavern/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/RustyTavern/RustyTavern)"
);

/// A client for model downloads. Hugging Face answers with a redirect to
/// its CDN, so redirects are followed, but only to https.
pub fn client() -> Result<reqwest::Client> {
    rt_http::client_builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() >= 5 {
                a.error("too many redirects")
            } else if a.url().scheme() != "https" {
                a.error("redirect away from https")
            } else {
                a.follow()
            }
        }))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| EmbedError::Download(e.to_string()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    // sha2 0.11 hashers no longer implement io::Write, so feed them by hand.
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn local_name(f: &ModelFile) -> String {
    f.path.replace('/', "_")
}

/// The local copy of `file` under `dir`, downloading it from `base` (the
/// repository at a pinned revision, ending in `/`) when it is missing or
/// does not match its hash. Writes to a `.part` file and renames, so an
/// interrupted download never looks complete.
pub async fn ensure(
    client: &reqwest::Client,
    base: &url::Url,
    dir: &Path,
    file: &ModelFile,
) -> Result<PathBuf> {
    let dest = dir.join(local_name(file));
    if let Ok(meta) = tokio::fs::metadata(&dest).await
        && meta.len() == file.size
    {
        let path = dest.clone();
        let digest = tokio::task::spawn_blocking(move || sha256_file(&path))
            .await
            .map_err(|e| EmbedError::Download(e.to_string()))??;
        if digest == file.sha256 {
            return Ok(dest);
        }
    }
    tokio::fs::create_dir_all(dir).await?;
    let url = base
        .join(file.path)
        .map_err(|e| EmbedError::Download(e.to_string()))?;
    let res = client.get(url).send().await.map_err(|e| {
        EmbedError::Download(if rt_http::is_no_authorities(&e) {
            rt_http::NO_AUTHORITIES.into()
        } else {
            e.to_string()
        })
    })?;
    if !res.status().is_success() {
        return Err(EmbedError::Download(format!(
            "{} answered {}",
            res.url().host_str().unwrap_or("the model host"),
            res.status()
        )));
    }
    let part = dir.join(format!("{}.part", local_name(file)));
    let mut out = tokio::fs::File::create(&part).await?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| EmbedError::Download(e.to_string()))?;
        got += chunk.len() as u64;
        if got > file.size {
            drop(out);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(EmbedError::Download(format!(
                "{} is larger than expected",
                file.path
            )));
        }
        hash.update(&chunk);
        out.write_all(&chunk).await?;
    }
    out.flush().await?;
    out.sync_all().await?;
    drop(out);
    let digest = hex(&hash.finalize());
    if got != file.size || digest != file.sha256 {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(EmbedError::Download(format!(
            "{} does not match its pinned hash; it was not used",
            file.path
        )));
    }
    tokio::fs::rename(&part, &dest).await?;
    Ok(dest)
}
