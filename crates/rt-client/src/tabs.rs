// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tab model (UI-02, SYS-06, ARCHITECTURE.md 6.3).
//!
//! A tab is a view of something the server owns, so the model only records
//! which views are open and which one is in front. Closing a tab drops the
//! view; it never touches data. Opening something already open focuses the
//! existing tab instead of making a second view of it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a tab shows. Serialized as a short key such as `chat:12`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TabTarget {
    Chat {
        id: i64,
    },
    Library,
    Settings,
    Trash,
    Endpoints,
    Connections,
    /// The editor for one character.
    Character {
        id: i64,
    },
    /// Rename, color and delete library tags.
    Tags,
    /// Every waiting and running reply, across chats.
    Queue,
    /// Link imported cards to the sites they came from.
    LinkLibrary,
    /// Cards sent from card sites by the userscript.
    Inbox,
    WorldInfo,
    Generation,
    PromptFormat,
    Personas,
    /// Find and replace scripts on input, output and the prompt.
    Regex,
    /// Import, group, edit and export presets.
    Presets,
    /// Search across all chats.
    Search,
    /// Review empty, tiny and duplicate chats and characters.
    Cleanup,
    /// Accounts, storage, backups and background work (admins).
    Admin,
    /// Pair a phone by QR code and unpair devices.
    Devices,
}

impl TabTarget {
    pub fn key(&self) -> String {
        match self {
            TabTarget::Chat { id } => format!("chat:{id}"),
            TabTarget::Library => "library".into(),
            TabTarget::Settings => "settings".into(),
            TabTarget::Trash => "trash".into(),
            TabTarget::Endpoints => "endpoints".into(),
            TabTarget::Connections => "connections".into(),
            TabTarget::Character { id } => format!("character:{id}"),
            TabTarget::Tags => "tags".into(),
            TabTarget::Queue => "queue".into(),
            TabTarget::LinkLibrary => "link_library".into(),
            TabTarget::Inbox => "inbox".into(),
            TabTarget::WorldInfo => "world_info".into(),
            TabTarget::Generation => "generation".into(),
            TabTarget::PromptFormat => "prompt_format".into(),
            TabTarget::Personas => "personas".into(),
            TabTarget::Regex => "regex".into(),
            TabTarget::Presets => "presets".into(),
            TabTarget::Search => "search".into(),
            TabTarget::Cleanup => "cleanup".into(),
            TabTarget::Admin => "admin".into(),
            TabTarget::Devices => "devices".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TabSet {
    pub tabs: Vec<TabTarget>,
    /// Index into `tabs`, or `None` when no tab is open.
    pub active: Option<usize>,
    /// Keys in the order they were last in front, most recent last, so
    /// closing the front tab returns to the one used before it.
    pub history: Vec<String>,
}

impl TabSet {
    pub fn active_target(&self) -> Option<&TabTarget> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    /// Opens `target`, or focuses it when it is already open.
    pub fn open(&mut self, target: TabTarget) -> usize {
        let key = target.key();
        let idx = match self.tabs.iter().position(|t| t.key() == key) {
            Some(i) => i,
            None => {
                let at = self.active.map_or(self.tabs.len(), |i| i + 1);
                self.tabs.insert(at, target);
                at
            }
        };
        self.focus(idx);
        idx
    }

    pub fn focus(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else { return };
        let key = t.key();
        self.history.retain(|k| *k != key);
        self.history.push(key);
        self.active = Some(idx);
    }

    /// Closes a tab. If it was in front, the tab used before it comes back.
    pub fn close(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let key = self.tabs.remove(idx).key();
        self.history.retain(|k| *k != key);
        if self.tabs.is_empty() {
            self.active = None;
            return;
        }
        let was_active = self.active == Some(idx);
        if was_active {
            let back = self
                .history
                .last()
                .and_then(|k| self.tabs.iter().position(|t| t.key() == *k))
                .unwrap_or(idx.min(self.tabs.len() - 1));
            self.focus(back);
        } else if let Some(a) = self.active
            && a > idx
        {
            self.active = Some(a - 1);
        }
    }

    /// Moves a tab, keeping the same tab in front.
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active_key = self.active_target().map(TabTarget::key);
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = active_key.and_then(|k| self.tabs.iter().position(|t| t.key() == k));
    }

    /// Drops chat tabs whose chat no longer exists (deleted elsewhere).
    pub fn retain_chats(&mut self, exists: impl Fn(i64) -> bool) {
        let mut i = 0;
        while i < self.tabs.len() {
            match self.tabs[i] {
                TabTarget::Chat { id } if !exists(id) => self.close(i),
                _ => i += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(id: i64) -> TabTarget {
        TabTarget::Chat { id }
    }

    #[test]
    fn open_twice_focuses_the_same_tab() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        assert_eq!(t.open(chat(1)), 0);
        assert_eq!(t.tabs.len(), 2);
        assert_eq!(t.active, Some(0));
    }

    #[test]
    fn new_tab_opens_next_to_the_active_one() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.focus(0);
        t.open(chat(3));
        assert_eq!(t.tabs, [chat(1), chat(3), chat(2)]);
    }

    #[test]
    fn closing_front_tab_returns_to_previous() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.open(chat(3));
        t.focus(0);
        t.focus(2);
        t.close(2);
        assert_eq!(t.active_target(), Some(&chat(1)));
    }

    #[test]
    fn closing_other_tab_keeps_front() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.open(chat(3));
        t.close(0);
        assert_eq!(t.active_target(), Some(&chat(3)));
        t.close(0);
        t.close(0);
        assert_eq!(t.active, None);
    }

    #[test]
    fn reorder_keeps_front() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.open(chat(3));
        t.reorder(2, 0);
        assert_eq!(t.tabs, [chat(3), chat(1), chat(2)]);
        assert_eq!(t.active_target(), Some(&chat(3)));
    }

    #[test]
    fn deleted_chats_lose_their_tabs() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(TabTarget::Settings);
        t.open(chat(2));
        t.retain_chats(|id| id != 2);
        assert_eq!(t.tabs, [chat(1), TabTarget::Settings]);
        assert_eq!(t.active_target(), Some(&TabTarget::Settings));
    }
}
