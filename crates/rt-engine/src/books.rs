// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which lorebooks a chat uses (PRM-09).

use rt_core::settings::Scope;
use rt_prompt::lore::{self, BookLink, BookScope, BookSource};
use rt_store::books::{self, LinkMode};
use serde::Serialize;

/// A book as one chat sees it (PRM-09).
#[derive(Debug, Clone, Serialize)]
pub struct ChatBook {
    pub id: i64,
    pub name: String,
    /// The priority in this chat: the narrowest attachment that sets one,
    /// else the book's own.
    pub priority: i64,
    /// What brings the book in: `global`, `character:<id>`, `group:<id>`
    /// or `chat`.
    pub source: String,
    /// `false` when this chat turned the book off.
    pub active: bool,
    #[serde(skip)]
    pub data: String,
}

/// The books that apply to a chat, highest priority first: `globals` (the
/// `lorebooks` setting) and the books attached to its characters, its
/// group or the chat, with the ones the chat turned off marked inactive.
pub fn for_chat(
    c: &rt_store::rusqlite::Connection,
    user_id: i64,
    chat_id: i64,
    globals: &[i64],
) -> rt_store::Result<Vec<ChatBook>> {
    let scopes = books::chat_scopes(c, user_id, chat_id)?;
    let links: Vec<BookLink> = books::links_for_chat(c, user_id, &scopes)?
        .iter()
        .filter_map(|l| {
            Some(BookLink {
                book: l.lorebook_id,
                scope: match l.scope {
                    Scope::Character(id) => BookScope::Character(id),
                    Scope::Group(id) => BookScope::Group(id),
                    Scope::Chat(id) => BookScope::Chat(id),
                    _ => return None,
                },
                on: l.mode == LinkMode::On,
                priority: l.priority,
            })
        })
        .collect();
    let mut ids: Vec<i64> = globals.to_vec();
    ids.extend(links.iter().map(|l| l.book));
    ids.sort_unstable();
    ids.dedup();
    // Trashed and missing books drop out here.
    let rows = books::book_rows(c, user_id, &ids)?;
    let globals: Vec<i64> = globals
        .iter()
        .copied()
        .filter(|g| rows.iter().any(|r| r.0 == *g))
        .collect();
    let resolved = lore::resolve_books(
        &globals,
        &links,
        &|id| rows.iter().find(|r| r.0 == id).map_or(0, |r| r.2),
        &lore::ChatScopes {
            chat: scopes.chat_id,
            group: scopes.group_id,
            characters: scopes.characters,
        },
    );
    Ok(resolved
        .into_iter()
        .filter_map(|b| {
            let (_, name, _, data) = rows.iter().find(|r| r.0 == b.book)?;
            Some(ChatBook {
                id: b.book,
                name: name.clone(),
                priority: b.priority,
                source: match b.source {
                    BookSource::Global => "global".into(),
                    BookSource::Character(id) => format!("character:{id}"),
                    BookSource::Group(id) => format!("group:{id}"),
                    BookSource::Chat => "chat".into(),
                },
                active: b.active,
                data: data.clone(),
            })
        })
        .collect())
}
