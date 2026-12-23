// SPDX-License-Identifier: AGPL-3.0-or-later

//! Token counts that stay cheap to ask for (PRM-17). A chat's count is
//! kept per chat revision, so a client that redraws its context meter on
//! every event costs one map lookup until the chat changes. Exact counts
//! from the backend are kept per connection and prompt text, since each
//! one is a network request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, State};
use rt_store::generations as gens;
use serde::Serialize;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new().route("/api/chats/{id}/tokens", routing::get(chat_tokens))
}

/// Entries kept before the oldest half is dropped.
const MAX_CHATS: usize = 512;
const MAX_EXACT: usize = 1024;

#[derive(Debug, Clone, Serialize)]
pub struct ChatTokens {
    pub chat_id: i64,
    pub rev: i64,
    /// Estimated tokens of the visible messages on the current branch.
    pub total: usize,
    /// `(message id, estimated tokens)`, oldest first.
    pub messages: Vec<(i64, usize)>,
}

/// A connection and the BLAKE3 hash of the prompt text.
type ExactKey = (i64, [u8; 32]);

#[derive(Default)]
pub struct TokenCache {
    chats: Mutex<HashMap<i64, (u64, Arc<ChatTokens>)>>,
    exact: Mutex<HashMap<ExactKey, (u64, u32)>>,
    tick: std::sync::atomic::AtomicU64,
}

fn trim<K: Clone + Eq + std::hash::Hash, V>(map: &mut HashMap<K, (u64, V)>, max: usize) {
    if map.len() < max {
        return;
    }
    let mut ages: Vec<u64> = map.values().map(|(t, _)| *t).collect();
    ages.sort_unstable();
    let cutoff = ages[ages.len() / 2];
    map.retain(|_, (t, _)| *t > cutoff);
}

impl TokenCache {
    fn now(&self) -> u64 {
        self.tick.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    pub fn chat(&self, chat_id: i64, rev: i64) -> Option<Arc<ChatTokens>> {
        let mut map = self.chats.lock().expect("token cache lock");
        let t = self.now();
        let entry = map.get_mut(&chat_id)?;
        if entry.1.rev != rev {
            return None;
        }
        entry.0 = t;
        Some(entry.1.clone())
    }

    pub fn put_chat(&self, tokens: ChatTokens) -> Arc<ChatTokens> {
        let tokens = Arc::new(tokens);
        let mut map = self.chats.lock().expect("token cache lock");
        trim(&mut map, MAX_CHATS);
        map.insert(tokens.chat_id, (self.now(), tokens.clone()));
        tokens
    }

    pub fn exact(&self, connection_id: i64, prompt: &str) -> Option<u32> {
        let key = (connection_id, *blake3::hash(prompt.as_bytes()).as_bytes());
        let mut map = self.exact.lock().expect("token cache lock");
        let t = self.now();
        map.get_mut(&key).map(|e| {
            e.0 = t;
            e.1
        })
    }

    pub fn put_exact(&self, connection_id: i64, prompt: &str, count: u32) {
        let key = (connection_id, *blake3::hash(prompt.as_bytes()).as_bytes());
        let mut map = self.exact.lock().expect("token cache lock");
        trim(&mut map, MAX_EXACT);
        map.insert(key, (self.now(), count));
    }

    #[cfg(test)]
    pub fn cached_chats(&self) -> usize {
        self.chats.lock().unwrap().len()
    }
}

/// `GET /api/chats/{id}/tokens`: estimated tokens of the current branch,
/// per message and in total.
pub async fn chat_tokens(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<ChatTokens>> {
    let rev = state
        .store
        .read(move |c| rt_store::conversation::chat_rev(c, user.id, id))
        .await?;
    if let Some(hit) = state.tokens.chat(id, rev) {
        return Ok(Json((*hit).clone()));
    }
    let (rev, history) = state
        .store
        .read(move |c| {
            // Read the rev again with the history, so the pair matches even
            // if the chat changed in between.
            let view = rt_store::conversation::chat(c, user.id, id, 1, None)?;
            Ok((view.rev, gens::history(c, id, view.head_message_id)?))
        })
        .await?;
    let messages: Vec<(i64, usize)> = history
        .iter()
        .filter(|t| !t.hidden)
        .map(|t| (t.id, rt_prompt::estimate_tokens(&t.text)))
        .collect();
    let total = messages.iter().map(|(_, n)| n).sum();
    let tokens = state.tokens.put_chat(ChatTokens {
        chat_id: id,
        rev,
        total,
        messages,
    });
    Ok(Json((*tokens).clone()))
}
