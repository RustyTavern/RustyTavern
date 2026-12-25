// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tab model (UI-02, SYS-06, ARCHITECTURE.md 6.3).
//!
//! A tab is a view of something the server owns, so the model only records
//! which views are open and which one is in front. Closing a tab drops the
//! view; it never touches data. Opening something already open focuses the
//! existing tab instead of making a second view of it.
//!
//! On wide screens a second tab can be docked in a side pane beside the
//! front one (ARCHITECTURE.md 13.1). `active` is the main pane's tab and
//! `side` the side pane's; they are never the same tab. Tab actions such as
//! close, next and previous act on the focused pane.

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
    /// Every card by one creator.
    Creator {
        name: String,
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
    /// Every memory book.
    Memory,
    /// The summary settings for all chats.
    Summaries,
    Generation,
    /// What a model may do while it writes a reply.
    Tools,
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
    /// Copy characters and chats to another server.
    Copy,
    /// Theme, fonts and custom CSS.
    Appearance,
    /// Install extensions and turn them on.
    Extensions,
    /// A panel an extension added.
    Extension {
        extension: String,
        panel: String,
    },
}

impl TabTarget {
    /// Pages reached from the Settings page. They open beside the front tab
    /// and reuse the side pane when it already shows one of them.
    pub fn is_settings_page(&self) -> bool {
        matches!(
            self,
            TabTarget::Connections
                | TabTarget::Endpoints
                | TabTarget::Generation
                | TabTarget::Tools
                | TabTarget::Presets
                | TabTarget::PromptFormat
                | TabTarget::WorldInfo
                | TabTarget::Memory
                | TabTarget::Summaries
                | TabTarget::Personas
                | TabTarget::Regex
                | TabTarget::Search
                | TabTarget::Cleanup
                | TabTarget::Appearance
                | TabTarget::Extensions
                | TabTarget::Admin
                | TabTarget::Devices
                | TabTarget::Copy
        )
    }

    pub fn key(&self) -> String {
        match self {
            TabTarget::Chat { id } => format!("chat:{id}"),
            TabTarget::Library => "library".into(),
            TabTarget::Settings => "settings".into(),
            TabTarget::Trash => "trash".into(),
            TabTarget::Endpoints => "endpoints".into(),
            TabTarget::Connections => "connections".into(),
            TabTarget::Character { id } => format!("character:{id}"),
            // The same creator however the card spells it.
            TabTarget::Creator { name } => format!("creator:{}", name.trim().to_lowercase()),
            TabTarget::Tags => "tags".into(),
            TabTarget::Queue => "queue".into(),
            TabTarget::LinkLibrary => "link_library".into(),
            TabTarget::Inbox => "inbox".into(),
            TabTarget::WorldInfo => "world_info".into(),
            TabTarget::Memory => "memory".into(),
            TabTarget::Summaries => "summaries".into(),
            TabTarget::Generation => "generation".into(),
            TabTarget::Tools => "tools".into(),
            TabTarget::PromptFormat => "prompt_format".into(),
            TabTarget::Personas => "personas".into(),
            TabTarget::Regex => "regex".into(),
            TabTarget::Presets => "presets".into(),
            TabTarget::Search => "search".into(),
            TabTarget::Cleanup => "cleanup".into(),
            TabTarget::Admin => "admin".into(),
            TabTarget::Devices => "devices".into(),
            TabTarget::Copy => "copy".into(),
            TabTarget::Appearance => "appearance".into(),
            TabTarget::Extensions => "extensions".into(),
            TabTarget::Extension { extension, panel } => format!("extension:{extension}/{panel}"),
        }
    }
}

/// One of the two panes of the split view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    #[default]
    Main,
    Side,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TabSet {
    pub tabs: Vec<TabTarget>,
    /// Index into `tabs` of the main pane's tab, or `None` when no tab is open.
    pub active: Option<usize>,
    /// Keys in the order they were last in front, most recent last, so
    /// closing the front tab returns to the one used before it.
    pub history: Vec<String>,
    /// Index into `tabs` of the tab docked in the side pane.
    #[serde(default)]
    pub side: Option<usize>,
    /// The pane that tab actions act on.
    #[serde(default)]
    pub focused: Pane,
}

impl TabSet {
    pub fn active_target(&self) -> Option<&TabTarget> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    pub fn side_target(&self) -> Option<&TabTarget> {
        self.side.and_then(|i| self.tabs.get(i))
    }

    /// The index of the focused pane's tab.
    pub fn focused_index(&self) -> Option<usize> {
        match self.focused {
            Pane::Side if self.side.is_some() => self.side,
            _ => self.active,
        }
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.key() == key)
    }

    /// The index of `target`, adding it next to the focused tab when it is not open.
    fn find_or_insert(&mut self, target: TabTarget) -> usize {
        if let Some(i) = self.position(&target.key()) {
            return i;
        }
        let at = self.focused_index().map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, target);
        for i in [&mut self.active, &mut self.side].into_iter().flatten() {
            if *i >= at {
                *i += 1;
            }
        }
        at
    }

    fn touch(&mut self, idx: usize) {
        let Some(t) = self.tabs.get(idx) else { return };
        let key = t.key();
        self.history.retain(|k| *k != key);
        self.history.push(key);
    }

    /// Opens `target` in the focused pane, or focuses it when it is already open.
    pub fn open(&mut self, target: TabTarget) -> usize {
        let idx = self.find_or_insert(target);
        self.focus(idx);
        idx
    }

    /// Shows a tab in the focused pane. A tab already showing in the other
    /// pane is not moved; that pane takes the focus instead.
    pub fn focus(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.touch(idx);
        if self.side == Some(idx) {
            self.focused = Pane::Side;
        } else if self.active == Some(idx) || self.side.is_none() {
            self.active = Some(idx);
            self.focused = Pane::Main;
        } else if self.focused == Pane::Side {
            self.side = Some(idx);
        } else {
            self.active = Some(idx);
        }
    }

    /// Moves the focus to a pane without changing what it shows.
    pub fn focus_pane(&mut self, pane: Pane) {
        let idx = match pane {
            Pane::Main => self.active,
            Pane::Side => self.side,
        };
        if let Some(i) = idx {
            self.focused = pane;
            self.touch(i);
        }
    }

    /// The tab that comes back to the main pane when its tab leaves:
    /// the one used most recently that is not in the side pane.
    fn previous(&self, besides: Option<usize>) -> Option<usize> {
        self.history
            .iter()
            .rev()
            .filter_map(|k| self.position(k))
            .find(|i| Some(*i) != self.side && Some(*i) != besides)
            .or_else(|| (0..self.tabs.len()).find(|i| Some(*i) != self.side && Some(*i) != besides))
    }

    /// Docks `target` in the side pane, opening it if needed, and focuses
    /// it. With nothing else to show in the main pane it opens there instead.
    pub fn open_beside(&mut self, target: TabTarget) -> usize {
        let idx = self.find_or_insert(target);
        self.dock(idx);
        idx
    }

    /// Docks an open tab in the side pane and focuses it. The tab that was
    /// in the side pane stays open as a normal tab.
    pub fn dock(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.active == Some(idx) {
            match self.previous(Some(idx)) {
                Some(p) => self.active = Some(p),
                None => return self.focus(idx),
            }
        }
        if self.active.is_none() {
            return self.focus(idx);
        }
        self.side = Some(idx);
        self.focused = Pane::Side;
        self.touch(idx);
    }

    /// Opens `target` in the main pane and focuses it, leaving the side pane as it is.
    pub fn open_main(&mut self, target: TabTarget) -> usize {
        let idx = self.find_or_insert(target);
        if self.side == Some(idx) {
            self.swap();
        } else {
            self.active = Some(idx);
        }
        self.focused = Pane::Main;
        self.touch(idx);
        idx
    }

    /// Puts `target` where the tab at `idx` is, in the same pane, and closes
    /// that tab. Used to reuse a pane instead of piling up tabs.
    pub fn replace(&mut self, idx: usize, target: TabTarget) -> usize {
        if idx >= self.tabs.len() {
            return self.open(target);
        }
        let pane = if self.side == Some(idx) {
            Pane::Side
        } else {
            Pane::Main
        };
        if self.tabs[idx].key() == target.key() {
            self.focus_pane(pane);
            return idx;
        }
        if self.position(&target.key()).is_some() {
            // Already open elsewhere: drop the old tab and show that one here.
            self.close(idx);
            return match pane {
                Pane::Side => self.open_beside(target),
                Pane::Main => self.open_main(target),
            };
        }
        let old = std::mem::replace(&mut self.tabs[idx], target).key();
        self.history.retain(|k| *k != old);
        self.focused = pane;
        self.touch(idx);
        idx
    }

    /// Returns the side pane's tab to the tab bar as a normal tab.
    pub fn undock(&mut self) {
        self.side = None;
        self.focused = Pane::Main;
    }

    /// Exchanges the tabs of the two panes; the focus follows its tab.
    pub fn swap(&mut self) {
        if self.side.is_none() {
            return;
        }
        std::mem::swap(&mut self.active, &mut self.side);
        self.focused = match self.focused {
            Pane::Main => Pane::Side,
            Pane::Side => Pane::Main,
        };
    }

    /// Closes a tab. If it was in the main pane, the tab used before it comes
    /// back; if it was in the side pane, the side pane closes.
    pub fn close(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let was_main = self.active == Some(idx);
        let was_side = self.side == Some(idx);
        // Pick the main pane's next tab while indexes still match.
        let next_main = if was_main {
            self.previous(Some(idx))
        } else {
            self.active
        };
        let key = self.tabs.remove(idx).key();
        self.history.retain(|k| *k != key);
        let shift = |i: usize| if i > idx { i - 1 } else { i };
        if was_side {
            self.side = None;
            self.focused = Pane::Main;
        }
        let touch_main = was_main || was_side;
        self.side = self.side.map(shift);
        self.active = next_main.map(shift);
        if self.tabs.is_empty() {
            self.active = None;
            self.side = None;
            self.focused = Pane::Main;
            return;
        }
        if self.active.is_none() {
            // Only the side pane's tab is left: it becomes the main tab.
            self.active = self.side.take().or(Some(0));
            self.focused = Pane::Main;
        }
        if touch_main {
            if self.focused == Pane::Main {
                if let Some(a) = self.active {
                    self.touch(a);
                }
            } else if let Some(s) = self.side {
                // Keep the focused side tab most recent.
                self.touch(s);
            }
        }
    }

    /// Moves a tab, keeping the same tabs in both panes.
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active_key = self.active_target().map(TabTarget::key);
        let side_key = self.side_target().map(TabTarget::key);
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = active_key.and_then(|k| self.position(&k));
        self.side = side_key.and_then(|k| self.position(&k));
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

    fn split() -> TabSet {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.open_beside(TabTarget::Connections);
        t
    }

    #[test]
    fn open_beside_docks_and_focuses_the_side_pane() {
        let t = split();
        assert_eq!(t.active_target(), Some(&chat(2)));
        assert_eq!(t.side_target(), Some(&TabTarget::Connections));
        assert_eq!(t.focused, Pane::Side);
        assert_eq!(t.focused_index(), t.side);
    }

    #[test]
    fn docking_the_front_tab_brings_back_the_previous_one() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open(chat(2));
        t.dock(1);
        assert_eq!(t.active_target(), Some(&chat(1)));
        assert_eq!(t.side_target(), Some(&chat(2)));
    }

    #[test]
    fn a_lone_tab_cannot_be_docked() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.dock(0);
        assert_eq!(t.active, Some(0));
        assert_eq!(t.side, None);
    }

    #[test]
    fn tabs_open_in_the_focused_pane() {
        let mut t = split();
        t.open(TabTarget::Presets);
        assert_eq!(t.side_target(), Some(&TabTarget::Presets));
        assert_eq!(t.active_target(), Some(&chat(2)));
        // Connections stays open as a normal tab.
        assert!(t.tabs.contains(&TabTarget::Connections));
        t.focus_pane(Pane::Main);
        t.open(chat(3));
        assert_eq!(t.active_target(), Some(&chat(3)));
        assert_eq!(t.side_target(), Some(&TabTarget::Presets));
    }

    #[test]
    fn focusing_the_other_panes_tab_moves_focus_not_the_tab() {
        let mut t = split();
        let main = t.active.unwrap();
        t.focus(main);
        assert_eq!(t.focused, Pane::Main);
        assert_eq!(t.side_target(), Some(&TabTarget::Connections));
    }

    #[test]
    fn closing_the_side_tab_closes_the_side_pane() {
        let mut t = split();
        t.close(t.side.unwrap());
        assert_eq!(t.side, None);
        assert_eq!(t.focused, Pane::Main);
        assert_eq!(t.active_target(), Some(&chat(2)));
    }

    #[test]
    fn closing_the_main_tab_keeps_the_side_pane() {
        let mut t = split();
        t.close(t.active.unwrap());
        assert_eq!(t.active_target(), Some(&chat(1)));
        assert_eq!(t.side_target(), Some(&TabTarget::Connections));
    }

    #[test]
    fn closing_the_last_main_tab_moves_the_side_tab_to_main() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open_beside(chat(2));
        t.close(0);
        assert_eq!(t.tabs, [chat(2)]);
        assert_eq!(t.active, Some(0));
        assert_eq!(t.side, None);
        assert_eq!(t.focused, Pane::Main);
    }

    #[test]
    fn closing_an_earlier_tab_keeps_both_panes() {
        let mut t = split();
        t.focus_pane(Pane::Main);
        t.open(chat(3));
        t.close(0);
        assert_eq!(t.active_target(), Some(&chat(3)));
        assert_eq!(t.side_target(), Some(&TabTarget::Connections));
    }

    #[test]
    fn swap_exchanges_the_panes() {
        let mut t = split();
        t.swap();
        assert_eq!(t.active_target(), Some(&TabTarget::Connections));
        assert_eq!(t.side_target(), Some(&chat(2)));
        assert_eq!(t.focused, Pane::Main);
    }

    #[test]
    fn undock_keeps_the_tab_open() {
        let mut t = split();
        t.undock();
        assert_eq!(t.side, None);
        assert_eq!(t.focused, Pane::Main);
        assert!(t.tabs.contains(&TabTarget::Connections));
        assert_eq!(t.active_target(), Some(&chat(2)));
    }

    #[test]
    fn replace_reuses_the_side_pane() {
        let mut t = split();
        let n = t.tabs.len();
        t.replace(t.side.unwrap(), TabTarget::Presets);
        assert_eq!(t.side_target(), Some(&TabTarget::Presets));
        assert_eq!(t.tabs.len(), n);
        assert!(!t.tabs.contains(&TabTarget::Connections));
        assert!(!t.history.contains(&"connections".to_string()));
    }

    #[test]
    fn replace_with_an_open_tab_drops_the_old_one() {
        let mut t = split();
        t.replace(t.side.unwrap(), chat(1));
        assert_eq!(t.side_target(), Some(&chat(1)));
        assert_eq!(t.active_target(), Some(&chat(2)));
        assert!(!t.tabs.contains(&TabTarget::Connections));
    }

    #[test]
    fn open_main_leaves_the_side_pane() {
        let mut t = TabSet::default();
        t.open(chat(1));
        t.open_beside(TabTarget::Settings);
        t.open_main(TabTarget::Presets);
        assert_eq!(t.active_target(), Some(&TabTarget::Presets));
        assert_eq!(t.side_target(), Some(&TabTarget::Settings));
        assert_eq!(t.focused, Pane::Main);
    }

    #[test]
    fn reorder_keeps_both_panes() {
        let mut t = split();
        t.reorder(0, 2);
        assert_eq!(t.active_target(), Some(&chat(2)));
        assert_eq!(t.side_target(), Some(&TabTarget::Connections));
    }

    #[test]
    fn a_tab_set_saved_before_split_view_loads() {
        let t: TabSet = serde_json::from_str(
            r#"{"tabs":[{"kind":"chat","id":1}],"active":0,"history":["chat:1"]}"#,
        )
        .unwrap();
        assert_eq!(t.side, None);
        assert_eq!(t.focused, Pane::Main);
    }

    #[test]
    fn a_creator_has_one_tab_however_it_is_spelled() {
        let creator = |n: &str| TabTarget::Creator { name: n.into() };
        let mut t = TabSet::default();
        t.open(creator("Mira"));
        t.open(creator(" MIRA "));
        t.open(creator("Bo"));
        assert_eq!(t.tabs, [creator("Mira"), creator("Bo")]);
    }

    #[test]
    fn settings_pages() {
        assert!(TabTarget::WorldInfo.is_settings_page());
        assert!(!TabTarget::Settings.is_settings_page());
        assert!(!chat(1).is_settings_page());
    }
}
