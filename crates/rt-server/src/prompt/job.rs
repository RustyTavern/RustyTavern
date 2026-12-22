// SPDX-License-Identifier: AGPL-3.0-or-later

//! A prepared job: the request for the backend, and what the inspector
//! and the stored request say about it.

use rt_core::knowledge::History;
use rt_gen::{Kind, TextRequest};
use rt_store::lore_uses::LoreUse;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::inspector::Sent;

/// Everything needed to call the backend, read in one go.
pub(crate) struct Job {
    pub(crate) kind: Kind,
    pub(crate) target: rt_gen::Target,
    pub(crate) request: TextRequest,
    pub(crate) prompt_tokens: usize,
    pub(crate) built: rt_prompt::Built,
    /// The lore entries in the prompt; `None` when the prompt was edited by
    /// hand, since nothing says which entries the edit kept.
    pub(crate) lore: Option<Vec<LoreUse>>,
    /// The regex scripts for this chat, run on the reply when it ends.
    pub(crate) scripts: Vec<rt_prompt::scripts::Keyed>,
    /// Prompt-only scripts that were stopped while the prompt was built.
    pub(crate) regex_skipped: Vec<rt_prompt::scripts::Skipped>,
    /// Summary jobs: what the draft covers (see `summary::prepare`).
    pub(crate) summary: Option<SummaryRange>,
    /// What the speaker's setting kept out of the prompt (GRP-07).
    pub(crate) left_out: Option<LeftOut>,
}

/// What a group member's setting kept out of their prompt (GRP-07), for
/// the inspector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeftOut {
    /// The speaker.
    pub name: String,
    pub history: History,
    /// History messages they were not there for.
    pub messages: usize,
    /// The chat summary was left out because it covers something they
    /// may not know.
    pub summary: bool,
}

/// What a summary job's prompt reaches.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SummaryRange {
    pub(crate) to: i64,
    pub(crate) left: i64,
    pub(crate) rev: i64,
}

impl Job {
    /// The JSON body the backend receives, with each image's data
    /// replaced by a short note: the inspector shows the request, and a
    /// stored request should not hold megabytes of base64.
    pub(crate) fn body(&self) -> Value {
        let mut req = self.request.clone();
        for i in &mut req.images {
            i.data = format!(
                "<{} image {}, {} base64 bytes>",
                i.mime,
                i.hash,
                i.data.len()
            );
        }
        match self.kind {
            Kind::Koboldcpp => rt_gen::kobold::request_body(&req),
            Kind::Ollama => rt_gen::ollama::request_body(&req),
            Kind::Llamacpp => {
                rt_gen::llamacpp::request_body(&req, rt_gen::llamacpp::DEFAULT_MEDIA_MARKER)
            }
            Kind::Openai => rt_gen::openai::request_body(&req),
            Kind::OpenaiChat => rt_gen::openai::chat_body(
                &req,
                self.target.api.host_str() == Some("api.openai.com"),
            ),
            Kind::Anthropic => rt_gen::anthropic::request_body(&req),
            Kind::Gemini => rt_gen::gemini::request_body(&req),
        }
    }

    /// The request for the inspector and for storage, secrets removed.
    pub(crate) fn sent(&self, connection_id: i64) -> Sent {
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
        }
        .redacted(self.target.key.as_deref())
    }
}
