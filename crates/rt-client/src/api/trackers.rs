// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: trackers.

pub use rt_core::tracker::{
    Field as TrackerField, FieldKind as TrackerFieldKind, Template as TrackerTemplate,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use super::Generation;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Tracker {
    pub id: i64,
    pub name: String,
    pub fields: Vec<TrackerField>,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What a tracker held after one alternate reply of a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrackerState {
    pub id: i64,
    /// The message it was written after, which can be before the last one.
    pub message_id: i64,
    pub swipe_index: i64,
    /// By field id; an empty field has no entry. A number field has a
    /// number, a list its items, and a `characters` field an object by
    /// name with the values of each.
    #[ts(type = "Record<string, unknown>")]
    pub values: Map<String, Value>,
    /// Somebody changed it by hand.
    pub edited: bool,
    /// Another one whenever the values change. Only good to compare: a later
    /// one can be lower.
    pub rev: i64,
    pub updated_at: i64,
}

/// A tracker as one chat has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatTracker {
    pub tracker: Tracker,
    pub on: bool,
    /// Of the switch; 0 when it was never used in this chat.
    pub rev: i64,
    /// Null when the tracker is off or has no state on this branch.
    pub state: Option<TrackerState>,
}

/// An update of a chat's trackers. Stop it with the generation's cancel; a
/// failed one is put away by marking the generation used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TrackerUpdate {
    /// A failed one says why in `error`.
    pub generation: Generation,
    /// The message it reads up to.
    pub message_id: i64,
    /// The ids of the trackers it updates.
    pub trackers: Vec<i64>,
    /// The ids of trackers that are behind too, but have read up to another
    /// message. They are updated next when somebody asked, except where
    /// `needs_a_person`: there it takes one more request.
    pub then: Vec<i64>,
    /// How many older messages had no room.
    pub left: usize,
    /// It started by itself.
    pub auto: bool,
    /// The answer stopped at the token limit.
    pub cut: bool,
}

/// `GET /api/chats/{id}/trackers`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ChatTrackers {
    /// All of the user's, oldest first.
    pub trackers: Vec<ChatTracker>,
    /// The update that waits or runs, or the last one when it failed.
    pub update: Option<TrackerUpdate>,
    /// Messages between automatic updates; 0 for only by hand.
    #[ts(type = "number")]
    pub every: u64,
    /// The service wants a person to start each request, so trackers are
    /// updated only by hand.
    pub needs_a_person: bool,
}

/// `POST /api/trackers`. Answers with the [`Tracker`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateTracker {
    pub op_id: String,
    pub name: String,
    pub fields: Vec<TrackerField>,
}

/// `POST /api/trackers/{id}/update`. Answers with the [`Tracker`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateTracker {
    pub op_id: String,
    pub base_rev: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// All of them. A field that was there keeps its values by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fields: Option<Vec<TrackerField>>,
}

/// `POST /api/chats/{id}/trackers/{tracker}/turn`. Answers with the
/// [`ChatTracker`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TurnTracker {
    pub op_id: String,
    pub on: bool,
    pub base_rev: i64,
}

/// The state a change was made to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SeenState {
    pub id: i64,
    pub rev: i64,
}

/// `POST /api/chats/{id}/trackers/{tracker}/state`. Answers with the
/// [`TrackerState`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EditTrackerState {
    pub op_id: String,
    /// Null when the tracker had no state.
    pub seen: Option<SeenState>,
    /// The new value of each field that changes, by field id; null empties
    /// one. A `characters` field takes only the characters that change, and
    /// null for one removes them.
    #[ts(type = "Record<string, unknown>")]
    pub values: Map<String, Value>,
}

/// `POST /api/chats/{id}/trackers/update`. Answers with the
/// [`Generation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RunTrackers {
    pub op_id: String,
    /// Also write a state that is up to date anew.
    #[serde(default)]
    pub again: bool,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg;
        TrackerFieldKind, TrackerField, TrackerTemplate, Tracker, TrackerState, ChatTracker,
        TrackerUpdate, ChatTrackers, CreateTracker, UpdateTracker, TurnTracker, SeenState,
        EditTrackerState, RunTrackers,
    ]
}
