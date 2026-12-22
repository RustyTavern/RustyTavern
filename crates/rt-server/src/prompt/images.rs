// SPDX-License-Identifier: AGPL-3.0-or-later

//! Images in the prompt: what they cost and the files the backend gets.

use crate::AppState;
use crate::error::{ApiError, ApiResult};

/// About what one image costs a vision model, in tokens. Models differ
/// (Gemma 3 uses 256, LLaVA 576); this keeps the history fitting on most.
const IMAGE_TOKENS: usize = 512;

/// Longest side of an image sent to a model, in pixels.
const IMAGE_MAX_PX: u32 = 2048;

/// Token estimate that counts an image marker as an image, not as text.
pub(super) fn count_with_images(text: &str) -> usize {
    let marks = text.matches('\u{FFFC}').count() / 2;
    rt_prompt::estimate_tokens(text) + marks * IMAGE_TOKENS
}

/// The images the built prompt shows, each once, ready for the backend.
pub(super) async fn load(
    state: &AppState,
    built: &rt_prompt::Built,
) -> ApiResult<Vec<rt_gen::Image>> {
    let mut hashes: Vec<String> = Vec::new();
    let texts = std::iter::once(built.prompt.as_str())
        .chain(built.messages.iter().map(|m| m.content.as_str()));
    for t in texts {
        for p in t.split('\u{FFFC}').skip(1).step_by(2) {
            if !hashes.iter().any(|h| h == p) {
                hashes.push(p.to_string());
            }
        }
    }
    if hashes.is_empty() {
        return Ok(Vec::new());
    }
    let blobs = state.store.blobs();
    tokio::task::spawn_blocking(move || -> ApiResult<Vec<rt_gen::Image>> {
        use base64::Engine as _;
        let mut out = Vec::with_capacity(hashes.len());
        for hash in hashes {
            let Ok(h) = hash.parse::<rt_store::blobs::BlobHash>() else {
                continue;
            };
            // An image whose file is gone is left out rather than failing
            // the reply; the text still goes.
            let Some(bytes) = blobs.get(&h)? else {
                tracing::warn!(%hash, "attached image missing from the blob store");
                continue;
            };
            match crate::images::for_model(&bytes, IMAGE_MAX_PX) {
                Ok((mime, data)) => out.push(rt_gen::Image {
                    hash,
                    mime: mime.to_string(),
                    data: base64::engine::general_purpose::STANDARD.encode(data),
                }),
                Err(e) => tracing::warn!(%hash, error = %e, "attached image could not be read"),
            }
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)?
}
