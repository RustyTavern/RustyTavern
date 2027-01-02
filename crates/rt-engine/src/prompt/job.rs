// SPDX-License-Identifier: AGPL-3.0-or-later

//! A prepared job: the request for the backend, and what the inspector
//! and the stored request say about it.

use std::collections::HashSet;

use rt_core::knowledge::History;
use rt_gen::{Kind, TextRequest};
use rt_store::hearing::Telling;
use rt_store::lore_uses::LoreUse;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sent::Sent;

/// Everything needed to call the backend, read in one go.
pub struct Job {
    pub kind: Kind,
    pub target: rt_gen::Target,
    pub request: TextRequest,
    pub prompt_tokens: usize,
    /// The messages the history was built from, oldest first, whether or
    /// not they fit. Not those a summary or memory stands in for.
    pub shown: Vec<i64>,
    /// The messages of the chat whose words it may not have (#1155), as the
    /// lists were when the prompt was built.
    pub unheard: HashSet<i64>,
    /// What its memories tell of, in any chat, and who heard that (#1250).
    pub telling: Telling,
    pub built: rt_prompt::Built,
    /// The lore entries in the prompt; `None` when the prompt was edited by
    /// hand, since nothing says which entries the edit kept.
    pub lore: Option<Vec<LoreUse>>,
    /// The regex scripts for this chat, run on the reply when it ends.
    pub scripts: Vec<rt_prompt::scripts::Keyed>,
    /// Prompt-only scripts that were stopped while the prompt was built.
    pub regex_skipped: Vec<rt_prompt::scripts::Skipped>,
    /// Summary jobs: what the draft covers (see `summary::prepare`).
    pub summary: Option<SummaryRange>,
    /// What the speaker's setting kept out of the prompt (GRP-07).
    pub left_out: Option<LeftOut>,
    /// Memories that applied and are not in the prompt (MEM-01).
    pub memories_left_out: Vec<super::MemoryLeftOut>,
    /// Earlier messages brought back (MEM-12), in the chat's order.
    pub recalled: Vec<super::RecalledMessage>,
    /// For a job that can call tools (EXT-03).
    pub tools: Option<super::Toolset>,
}

/// What a group member's setting kept out of their prompt (GRP-07), for
/// the inspector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    /// The speaker. When the user's own message is continued, a member who
    /// hears it and did not hear the rest.
    pub name: String,
    pub history: History,
    /// History messages they were not there for.
    pub messages: usize,
    /// Messages they did not hear (#1155): the prompt only says that they
    /// were whispered.
    #[serde(default)]
    pub unheard: usize,
    /// The chat summary was left out because it covers something they
    /// may not know.
    pub summary: bool,
}

/// What a summary job's prompt reaches.
#[derive(Debug, Clone)]
pub struct SummaryRange {
    pub to: i64,
    pub left: i64,
    pub rev: i64,
    pub read: rt_store::memory::SummaryRead,
}

impl Job {
    /// The JSON body the backend receives, with each image's data
    /// replaced by a short note: the inspector shows the request, and a
    /// stored request should not hold megabytes of base64.
    pub fn body(&self) -> Value {
        let mut req = self.request.clone();
        for i in &mut req.images {
            i.data = format!(
                "<{} image {}, {} base64 bytes>",
                i.mime,
                i.hash,
                i.data.len()
            );
        }
        rt_gen::request_body(&self.target, self.kind, &req)
    }

    /// The request for the inspector and for storage, secrets removed.
    pub fn sent(&self, connection_id: i64) -> Sent {
        Sent {
            connection_id,
            backend: self.kind,
            segments: self.built.segments.clone(),
            tokens: self.built.tokens,
            dropped: self.built.dropped,
            context_length: self.request.context_length,
            max_tokens: self.request.max_tokens,
            stop: self.request.stop.clone(),
            messages: self.built.messages.clone(),
            body: self.body(),
            lore: self.lore.clone().unwrap_or_default(),
            regex_skipped: self.regex_skipped.clone(),
            left_out: self.left_out.clone(),
            memories_left_out: self.memories_left_out.clone(),
            recalled: if super::recall::has_block(&self.built.segments) {
                self.recalled.clone()
            } else {
                Vec::new()
            },
        }
        .redacted(self.target.key.as_deref())
    }
}
