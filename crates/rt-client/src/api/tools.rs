// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: the tools a model can call while it writes (EXT-03).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// What the user lets a tool do. Saved as the setting `tool.<name>`; a tool
/// without one is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ToolPermission {
    /// Runs without asking.
    Always,
    /// Each call waits for the user's answer.
    Ask,
    /// The model never sees it.
    Off,
}

/// `GET /api/tools`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Tool {
    pub name: String,
    /// The name people read.
    pub label: String,
    /// What the model is told it does.
    pub description: String,
    pub permission: ToolPermission,
    /// The MCP server it belongs to.
    pub server: Option<i64>,
    /// Each call is a question to the user, so the tool is only on or off:
    /// `always` and `ask` mean the same.
    pub question: bool,
}

/// `POST /api/tools/calls/{step}/answer`: whether a call may run. Answers
/// with the generation. A call that was answered differently before is a
/// conflict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AnswerToolCall {
    pub op_id: String,
    pub allow: bool,
    /// The user's answer when the call has a `question`; required then,
    /// with `allow` true. `allow` false skips the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub answer: Option<String>,
}

/// What a call asks the user (EXT-05).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolQuestion {
    pub text: String,
    /// Answers to pick from. The user can always write their own.
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallState {
    /// Waits for the user's answer.
    Asking,
    /// Will run.
    Allowed,
    /// The user said no, or the reply was stopped first. It never ran.
    Refused,
    Running,
    Done,
    /// It did not work; the result says why.
    Failed,
    /// It was started and nobody knows how it ended. It is never tried
    /// again.
    MayHaveRun,
}

/// The JSON in a `tool_call` part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolCallPart {
    /// What to answer with `POST /api/tools/calls/{step}/answer`.
    pub step: i64,
    /// The model's own id for the call.
    pub id: String,
    pub tool: String,
    pub label: String,
    /// An object, or the text as the model wrote it when it is not JSON.
    #[ts(type = "unknown")]
    pub arguments: Value,
    pub state: ToolCallState,
    /// Set when the call is a question. Its result is the user's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub question: Option<ToolQuestion>,
}

/// The JSON in a `tool_result` part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolResultPart {
    /// The call it belongs to.
    pub step: i64,
    pub id: String,
    pub tool: String,
    pub text: String,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; ToolPermission, Tool, AnswerToolCall, ToolQuestion, ToolCallState, ToolCallPart, ToolResultPart]
}
