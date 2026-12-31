// SPDX-License-Identifier: AGPL-3.0-or-later

//! Wire types: memory books.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::*;

/// What a memory is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    /// What happened, in a scene or an arc.
    Memory,
    /// Everything about one topic, its title. It covers no messages.
    Topic,
    /// One lasting fact about a character, without a title.
    Fact,
    /// How a character stands with somebody, the title.
    Relationship,
}

/// When a memory is in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    Always,
    /// When one of its keywords is in the recent messages.
    Keyword,
}

/// Where a memory goes in the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPlace {
    BeforeCard,
    AfterCard,
    /// `depth` messages from the end of the history, as `role`.
    Depth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryRole {
    System,
    User,
    Assistant,
}

/// The messages from `first` to `last` on one branch, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MessageRange {
    pub first: i64,
    pub last: i64,
}

/// A message that an item about a character came from or ended at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MessageRef {
    pub chat_id: i64,
    pub message_id: i64,
}

/// A memory another one was made from, and the revision that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MadeFrom {
    pub id: i64,
    pub rev: i64,
    /// Making this memory turned that one off, so undoing it turns it on.
    pub turned_off: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MemoryBook {
    pub id: i64,
    pub name: String,
    /// Higher priority books, lorebooks included, keep their entries first
    /// when the lore budget is short.
    pub priority: i64,
    /// Where it applies: `chat:<id>`, `character:<id>` or `group:<id>`.
    pub scope: String,
    /// How many memories it holds.
    pub memories: i64,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Memory {
    pub id: i64,
    pub book_id: i64,
    pub kind: MemoryKind,
    /// Can be empty.
    pub title: String,
    pub content: String,
    /// World Info keys: plain text or `/regex/`.
    pub keywords: Vec<String>,
    pub mode: MemoryMode,
    pub enabled: bool,
    /// Lower goes first in the prompt; higher is kept first when the lore
    /// budget is short.
    pub order: i64,
    /// 1 is a scene, 2 an arc made from scenes, and so on.
    pub tier: i64,
    pub place: MemoryPlace,
    pub depth: i64,
    pub role: MemoryRole,
    /// The chat whose messages it covers; null when it covers none.
    pub chat_id: Option<i64>,
    /// The messages it covers, oldest first. Usually one range.
    pub ranges: Vec<MessageRange>,
    /// The memories it was made from. For a topic, all that were read for it.
    pub made_from: Vec<MadeFrom>,
    /// Whom a fact or relationship is about: only their replies get it. Null
    /// for other kinds, and once that character is gone for good.
    pub character_id: Option<i64>,
    /// The message a fact or relationship is from, when there is one.
    pub learned_from: Option<MessageRef>,
    /// Where a fact or relationship stopped holding: it does not count on a
    /// branch with one of these messages, and goes on counting on the others.
    pub ended: Vec<MessageRef>,
    pub source: SummarySource,
    /// The connection and prompt that wrote it; null when a person did.
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    /// A covered message was edited, deleted or shown again since the text was
    /// saved, or a memory it was made from was edited.
    pub stale: bool,
    pub rev: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// `GET /api/memory/books/{id}`, and one item of
/// `GET /api/chats/{id}/memory`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FullMemoryBook {
    pub book: MemoryBook,
    /// In order.
    pub memories: Vec<Memory>,
}

/// One row of `GET /api/memory/entries/{id}/versions`, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MemoryVersion {
    pub rev: i64,
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
    pub chat_id: Option<i64>,
    pub ranges: Vec<MessageRange>,
    pub made_from: Vec<MadeFrom>,
    pub source: SummarySource,
    pub connection_id: Option<i64>,
    pub prompt: Option<String>,
    pub created_at: i64,
}

/// `POST /api/memory/books`. Answers with the [`MemoryBook`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateMemoryBook {
    pub op_id: String,
    pub name: String,
    /// `chat:<id>`, `character:<id>` or `group:<id>`.
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub priority: Option<i64>,
}

/// `POST /api/memory/books/{id}/update`. What is left out stays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(optional_fields)]
pub struct UpdateMemoryBook {
    pub op_id: String,
    pub base_rev: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<i64>,
    /// Moves the book to another place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// `POST /api/memory/books/{id}/memories`. Answers with the [`Memory`].
/// What is left out takes the default: always in the prompt, after the
/// card, last in its book, covering no messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(optional_fields)]
pub struct CreateMemory {
    pub op_id: String,
    pub content: String,
    /// `memory` by default, or `fact` or `relationship`, which take no
    /// keywords, place or ranges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MemoryKind>,
    /// Whom a fact or relationship is about. Not needed in the book of a
    /// character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<MemoryMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<MemoryPlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<MemoryRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges: Option<Vec<MessageRange>>,
}

/// `POST /api/memory/entries/{id}/update`. What is left out stays. Sending
/// `content` or `ranges` clears `stale`, also when they did not change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(optional_fields)]
pub struct UpdateMemory {
    pub op_id: String,
    pub base_rev: i64,
    /// Moves it to another book. A combined memory that is on takes those it
    /// was made from along; one of those cannot move alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<MemoryMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<MemoryPlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<MemoryRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges: Option<Vec<MessageRange>>,
    /// Where a fact or relationship goes on not holding. Can only leave out
    /// some of its `ended`, which makes it count there again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Vec<MessageRef>>,
}

/// `POST /api/memory/entries/{id}/restore`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RestoreMemory {
    pub op_id: String,
    pub base_rev: i64,
    /// The version to bring back, by its `rev`.
    pub rev: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MemoryLeftOutWhy {
    /// The lore budget was used up.
    Budget,
    /// It tells of messages the speaker was not there for.
    NotThere,
    /// It tells of messages the speaker did not hear.
    NotHeard,
}

/// A memory that applied but is not in the prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MemoryLeftOut {
    pub memory_id: i64,
    /// The names when the prompt was built.
    pub book: String,
    pub memory: String,
    pub why: MemoryLeftOutWhy,
}

/// One item of `GET /api/chats/{id}/memory/drafts`, oldest first: a memory
/// the model writes, or wrote and that waits for review. One that ended
/// without text failed; the job says why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MemoryDraft {
    /// Its id names the draft.
    pub generation: Generation,
    /// The messages it is about; null when it combines memories or is about
    /// a topic.
    pub range: Option<MessageRange>,
    /// How many of them the model read; hidden ones are left out.
    pub messages: usize,
    /// The memories it combines, or that were read for its topic, in order;
    /// empty for one about messages.
    pub sources: Vec<MadeFrom>,
    /// Set when it is about a topic.
    pub topic: Option<TopicDraft>,
    /// Set when it looks for facts about a character. It has no text to
    /// save then.
    pub facts: Option<FactsDraft>,
    /// The book it is for; null for the chat's own, made when it is saved
    /// if there is none.
    pub book_id: Option<i64>,
    /// Empty when the answer was not in the form asked for.
    pub title: String,
    /// Empty until the job has ended.
    pub content: String,
    pub keywords: Vec<String>,
    /// The answer stopped at the token limit, so its end is missing.
    pub cut: bool,
}

/// What a [`MemoryDraft`] about a topic has besides its text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TopicDraft {
    /// The topic when it was asked for.
    pub name: String,
    /// The entry it updates; null for a new one.
    pub entry_id: Option<i64>,
    /// How many memories had no room, and are left for the next update.
    pub left: usize,
    /// The model found nothing about the topic in the memories it read, so
    /// there is nothing to save.
    pub nothing: bool,
}

/// What a [`MemoryDraft`] about a character has instead of a text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FactsDraft {
    pub character_id: i64,
    /// Their name when it was asked.
    pub character: String,
    /// Empty until the job has ended, and when it found nothing.
    pub proposals: Vec<FactProposal>,
    /// The model's answer could be read. True while it is being written.
    pub readable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FactAction {
    Add,
    Change,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FactState {
    Open,
    Accepted,
    Dismissed,
}

/// One change the model proposes. Nothing is stored until it is accepted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FactProposal {
    /// Its place in the answer, which names it to accept or dismiss it.
    pub index: usize,
    pub action: FactAction,
    /// `fact` or `relationship`.
    pub kind: MemoryKind,
    /// Whom a relationship is with; empty for a fact.
    pub title: String,
    /// The new text; empty to remove one.
    pub content: String,
    /// The stored item it changes or removes, as the model read it.
    pub item: Option<FactItem>,
    /// That item is another one by now, so accepting this is a conflict.
    pub changed: bool,
    /// The message it was found in, when the model named one.
    pub message_id: Option<i64>,
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FactItem {
    pub id: i64,
    pub rev: i64,
    pub content: String,
}

/// `POST /api/chats/{id}/memory/facts`: queue a job that looks for facts
/// and relationships of a character in these messages. Answers with the
/// [`Generation`]. Uses the connection and length of [`StartMemoryDraft`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FindFacts {
    pub op_id: String,
    pub range: MessageRange,
    /// Needed in a group.
    pub character_id: Option<i64>,
}

/// `POST /api/memory/drafts/{id}/accept` and `/dismiss`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettleFact {
    pub op_id: String,
    /// The proposal's `index`.
    pub index: usize,
}

/// The answer to [`SettleFact`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SettledFact {
    /// The item added, also in place of the one it changes, which ends; null
    /// when one was removed or the proposal was dismissed.
    pub memory: Option<Memory>,
    /// How many proposals are still open. With none left the draft is done
    /// with.
    pub open: usize,
}

/// `POST /api/memory/entries/{id}/to-character`: move a fact or relationship
/// to its character's own book, so it counts in every chat with them.
/// Answers with the [`Memory`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MoveToCharacter {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/chats/{id}/memory/drafts`: queue a job that writes a memory
/// of these messages. Answers with the [`Generation`]. Uses the settings
/// `memory_prompt`, `memory_connection` and `memory_max_tokens`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StartMemoryDraft {
    pub op_id: String,
    pub range: MessageRange,
    /// A book that applies to the chat; null for the chat's own.
    pub book_id: Option<i64>,
}

/// `POST /api/chats/{id}/memory/combine`: queue a job that writes one memory
/// of the next tier from two or more of one book. Answers with the
/// [`Generation`]. Uses the setting `memory_combine_prompt`, and the
/// connection and length of [`StartMemoryDraft`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CombineMemories {
    pub op_id: String,
    /// A book that applies to the chat.
    pub book_id: i64,
    pub memories: Vec<i64>,
}

/// `POST /api/chats/{id}/memory/topics`: queue a job that writes an entry
/// about a topic from the scene memories of a book. Answers with the
/// [`Generation`]. `/topics/{entry}/update` takes a [`MemoryDraftOp`] and
/// answers with null when there is nothing new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StartTopic {
    pub op_id: String,
    /// A book that applies to the chat.
    pub book_id: i64,
    /// Becomes the title.
    pub topic: String,
    pub keywords: Vec<String>,
}

/// `POST /api/memory/entries/{id}/uncombine`: turn on what combining turned
/// off and move the combined memory to the trash. Answers with the
/// [`Memory`] list that was turned on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UncombineMemory {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/memory/drafts/{id}/save`, with the text as the user left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SaveMemoryDraft {
    pub op_id: String,
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
    pub mode: MemoryMode,
    /// A book that applies to the chat; null for the chat's own. Not read
    /// for a combined memory or a topic, which go into the book of their
    /// sources.
    pub book_id: Option<i64>,
    /// The revision of the entry that a topic's update is based on.
    pub base_rev: Option<i64>,
    /// Save although the messages, the memories or the entry to update
    /// changed since the model read them.
    pub changed_ok: bool,
    /// Save although other memories of the book cover some of them.
    pub overlap_ok: bool,
}

/// The answer to [`SaveMemoryDraft`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavedMemoryDraft {
    /// Null when nothing was saved, for the reasons below.
    pub memory: Option<Memory>,
    /// The messages, the memories or the entry to update changed since the
    /// model read them.
    pub changed: bool,
    /// Memories of the book that cover some of the messages.
    pub overlaps: Vec<Memory>,
}

/// `POST /api/memory/drafts/{id}/rewrite` and `/continue`, for a topic whose
/// draft found nothing, (answer with the new [`Generation`]) and `/discard` (with the old one).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MemoryDraftOp {
    pub op_id: String,
}

#[cfg(test)]
pub(crate) fn decls(cfg: &ts_rs::Config) -> Vec<String> {
    crate::typescript::decls![cfg; MemoryKind, MemoryMode, MemoryPlace, MemoryRole, MessageRange, MessageRef, MadeFrom, MemoryBook, Memory, FullMemoryBook, MemoryVersion, CreateMemoryBook, UpdateMemoryBook, CreateMemory, UpdateMemory, RestoreMemory, MemoryLeftOutWhy, MemoryLeftOut, MemoryDraft, TopicDraft, FactsDraft, FactAction, FactState, FactProposal, FactItem, FindFacts, SettleFact, SettledFact, MoveToCharacter, StartMemoryDraft, CombineMemories, StartTopic, UncombineMemory, SaveMemoryDraft, SavedMemoryDraft, MemoryDraftOp]
}
