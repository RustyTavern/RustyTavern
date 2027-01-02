// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_store::chats::{self, AuthorKind, ChatKind, NewChat, NewMessage, Part, PartKind};
use rt_store::connections::{self, NewConnection, With};
use rt_store::library::{self, NewVersion};
use rt_store::rusqlite::{Connection, params};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError};

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn rev(c: &Connection, table: &str, id: i64) -> i64 {
    c.query_row(
        &format!("SELECT rev FROM {table} WHERE id = ?1"),
        [id],
        |r| r.get(0),
    )
    .unwrap()
}

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    user: i64,
    other: i64,
    character: i64,
    chat: i64,
    tag: i64,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (user, other, character, chat, tag) = store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let other = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            let (character, version) = library::create_character(
                tx,
                user,
                false,
                &NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: b"{}",
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            library::add_version(
                tx,
                character,
                &NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: b"{\"v\":2}",
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "edit",
                },
            )?;
            let tag = library::ensure_tag(tx, user, "fantasy", false, None, None)?;
            library::tag_character(tx, character, tag)?;
            let chat = chats::create_chat(
                tx,
                &NewChat {
                    user_id: user,
                    kind: ChatKind::Solo,
                    group_id: None,
                    title: "First meeting",
                    metadata: None,
                    created_at: 1,
                },
            )?;
            chats::add_member(tx, chat, character, Some(version), 0, false)?;
            for i in 0..3 {
                chats::append_message(
                    tx,
                    chat,
                    &NewMessage {
                        author_kind: AuthorKind::User,
                        author_id: None,
                        author_name: "me",
                        hidden: false,
                        swipes: vec![vec![Part {
                            kind: PartKind::Text,
                            content: format!("m{i}"),
                        }]],
                        active_swipe: 0,
                        extra: None,
                        import_raw: None,
                        created_at: i,
                    },
                )?;
            }
            Ok((user, other, character, chat, tag))
        })
        .await
        .unwrap();
    World {
        _dir: dir,
        store,
        user,
        other,
        character,
        chat,
        tag,
    }
}

#[tokio::test]
async fn delete_and_restore_keep_everything() {
    let w = world().await;
    let (user, chat) = (w.user, w.chat);
    let rev = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, user, Kind::Chat, chat, rev(tx, "chats", chat))
        })
        .await
        .unwrap();
    assert!(rev > 1);
    let items = w.store.read(move |c| trash::list(c, user)).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "First meeting");

    w.store
        .write(Durability::Full, move |tx| {
            trash::restore(tx, user, Kind::Chat, chat)
        })
        .await
        .unwrap();
    let (items, messages) = w
        .store
        .read(move |c| {
            Ok((
                trash::list(c, user)?,
                count(c, "SELECT count(*) FROM messages"),
            ))
        })
        .await
        .unwrap();
    assert!(items.is_empty());
    assert_eq!(messages, 3);
}

#[tokio::test]
async fn stale_delete_and_other_users_are_refused() {
    let w = world().await;
    let (user, other, chat) = (w.user, w.other, w.chat);
    let stale = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, user, Kind::Chat, chat, 7)
        })
        .await;
    assert!(matches!(stale, Err(StoreError::Conflict { .. })));
    let foreign = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, other, Kind::Chat, chat, 1)
        })
        .await;
    assert!(matches!(foreign, Err(StoreError::NotFound(_))));
}

#[tokio::test]
async fn a_character_with_chats_is_never_purged() {
    let w = world().await;
    let (user, character) = (w.user, w.character);
    let purged = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(
                tx,
                user,
                Kind::Character,
                character,
                rev(tx, "characters", character),
            )?;
            tx.execute("UPDATE characters SET deleted_at = 1", params![])?;
            trash::purge_expired(tx, 60)
        })
        .await
        .unwrap();
    assert_eq!(purged.1, 0, "its chat still needs it");
    let alive = w
        .store
        .read(|c| Ok(count(c, "SELECT count(*) FROM characters")))
        .await
        .unwrap();
    assert_eq!(alive, 1);
}

#[tokio::test]
async fn expired_trash_purges_chat_then_character() {
    let w = world().await;
    let (user, chat, character, tag) = (w.user, w.chat, w.character, w.tag);
    let (users_changed, purged) = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, user, Kind::Chat, chat, rev(tx, "chats", chat))?;
            trash::delete(
                tx,
                user,
                Kind::Character,
                character,
                rev(tx, "characters", character),
            )?;
            trash::delete(tx, user, Kind::Tag, tag, rev(tx, "tags", tag))?;
            tx.execute("UPDATE chats SET deleted_at = 1", params![])?;
            tx.execute("UPDATE characters SET deleted_at = 1", params![])?;
            tx.execute("UPDATE tags SET deleted_at = 1", params![])?;
            trash::purge_expired(tx, 60)
        })
        .await
        .unwrap();
    assert_eq!(purged, 3);
    assert_eq!(users_changed, vec![user]);
    let left = w
        .store
        .read(|c| {
            Ok([
                "chats",
                "messages",
                "message_parts",
                "chat_members",
                "characters",
                "card_versions",
                "tags",
                "character_tags",
            ]
            .map(|t| count(c, &format!("SELECT count(*) FROM {t}"))))
        })
        .await
        .unwrap();
    assert_eq!(left, [0; 8]);
}

#[tokio::test]
async fn purging_a_character_forgets_its_dialogue_color() {
    use rt_core::settings::Scope;
    let w = world().await;
    let (user, chat, character) = (w.user, w.chat, w.character);
    let keys = w
        .store
        .write(Durability::Full, move |tx| {
            for id in [character, character + 1] {
                let key = format!("dialogue.color.{id}");
                let color = serde_json::json!("#d02040");
                rt_store::settings::set(tx, user, Scope::User, &key, Some(&color), 0)?;
            }
            trash::delete(tx, user, Kind::Chat, chat, rev(tx, "chats", chat))?;
            trash::purge(tx, user, Kind::Chat, chat)?;
            let base = rev(tx, "characters", character);
            trash::delete(tx, user, Kind::Character, character, base)?;
            let kept = rt_store::settings::scope(tx, user, Scope::User)?.len();
            assert_eq!(kept, 2, "it can still be restored");
            assert!(trash::purge(tx, user, Kind::Character, character)?);
            let left = rt_store::settings::scope(tx, user, Scope::User)?;
            Ok(left.into_keys().collect::<Vec<_>>())
        })
        .await
        .unwrap();
    assert_eq!(keys, [format!("dialogue.color.{}", character + 1)]);
}

#[tokio::test]
async fn recent_trash_is_kept_and_purge_needs_trash_first() {
    let w = world().await;
    let (user, chat) = (w.user, w.chat);
    let not_trashed = w
        .store
        .write(Durability::Full, move |tx| {
            trash::purge(tx, user, Kind::Chat, chat)
        })
        .await;
    assert!(matches!(not_trashed, Err(StoreError::Invalid(_))));
    let purged = w
        .store
        .write(Durability::Full, move |tx| {
            trash::delete(tx, user, Kind::Chat, chat, rev(tx, "chats", chat))?;
            trash::purge_expired(tx, trash::RETENTION_SECS)
        })
        .await
        .unwrap();
    assert_eq!(purged.1, 0);
}

#[tokio::test]
async fn rotating_snapshot_only_when_something_changed() {
    let w = world().await;
    let first = w.store.rotate_snapshots().await.unwrap();
    assert!(first.is_some(), "the setup wrote data");
    let idle = w.store.rotate_snapshots().await.unwrap();
    assert!(idle.is_none(), "nothing changed since");
    let user = w.user;
    w.store
        .write(Durability::Full, move |tx| {
            library::ensure_tag(tx, user, "new", false, None, None)?;
            Ok(())
        })
        .await
        .unwrap();
    let after = w.store.rotate_snapshots().await.unwrap();
    assert!(after.is_some());
    // Both were taken this hour, so rotation keeps only the newest.
    let snaps = w.store.snapshots().unwrap();
    assert_eq!(snaps.len(), 1);
    assert!(snaps.iter().all(|s| s.label == rt_store::AUTO_SNAPSHOT));
    // Auto snapshots are zstd compressed; unpack to open it.
    let plain = snaps[0].path.with_extension("");
    let mut out = std::fs::File::create(&plain).unwrap();
    zstd::stream::copy_decode(std::fs::File::open(&snaps[0].path).unwrap(), &mut out).unwrap();
    drop(out);
    let snap = Connection::open(&plain).unwrap();
    assert_eq!(count(&snap, "SELECT count(*) FROM tags"), 2);
}

#[tokio::test]
async fn purging_a_lorebook_takes_its_attachments_and_deleted_entries_with_it() {
    use rt_core::settings::Scope;
    use rt_store::books::{self, LinkMode};
    use rt_store::lore_entries::{self, BookAt};

    let w = world().await;
    let (user, other, character) = (w.user, w.other, w.character);
    let left = w
        .store
        .write(Durability::Full, move |tx| {
            let data = serde_json::json!({"entries": {"0": {"uid": 0}, "1": {"uid": 1}}});
            let book = books::create_book(tx, user, "Isles", Some(data))?.id;
            books::set_link(
                tx,
                user,
                book,
                Scope::Character(character),
                0,
                LinkMode::On,
                None,
            )?;
            let at = BookAt {
                id: book,
                base_rev: 1,
            };
            let gone = lore_entries::delete(tx, user, at, &["0".into()])?;
            // Another account can neither see nor restore it.
            assert!(trash::list(tx, other)?.is_empty());
            assert!(matches!(
                lore_entries::restore(tx, other, &gone.trash_ids),
                Err(StoreError::NotFound(_))
            ));
            trash::delete(tx, user, Kind::Lorebook, book, gone.rev)?;
            assert!(trash::purge(tx, user, Kind::Lorebook, book)?);
            Ok(["lorebooks", "lorebook_links", "lore_entry_trash"]
                .map(|t| count(tx, &format!("SELECT count(*) FROM {t}"))))
        })
        .await
        .unwrap();
    assert_eq!(left, [0; 3]);
}

#[tokio::test]
async fn a_deleted_lore_entry_expires_with_the_rest_of_the_trash() {
    use rt_store::books;
    use rt_store::lore_entries::{self, BookAt};

    let w = world().await;
    let user = w.user;
    let (kept, purged, entries) = w
        .store
        .write(Durability::Full, move |tx| {
            let data = serde_json::json!({"entries": {"0": {"uid": 0}, "1": {"uid": 1}}});
            let id = books::create_book(tx, user, "Isles", Some(data))?.id;
            lore_entries::delete(tx, user, BookAt { id, base_rev: 1 }, &["0".into()])?;
            let kept = trash::purge_expired(tx, trash::RETENTION_SECS)?.1;
            tx.execute("UPDATE lore_entry_trash SET deleted_at = 1", [])?;
            let purged = trash::purge_expired(tx, trash::RETENTION_SECS)?.1;
            Ok((kept, purged, books::list_books(tx, user)?[0].entries))
        })
        .await
        .unwrap();
    assert_eq!((kept, purged, entries), (0, 1, 1));
}

/// Everything that can point at a trashed record, filled in as a used
/// library has it. Returns the connection the chat's reply used.
fn used_everywhere(tx: &Connection, w: (i64, i64, i64, i64)) -> rt_store::Result<i64> {
    let (user, character, chat, tag) = w;
    let kobold = NewConnection {
        name: "Kobold",
        kind: "koboldcpp",
        base_url: "http://127.0.0.1:5001",
        caps: &serde_json::json!({}),
    };
    let with = With {
        key: Some("secret"),
        admin_password: Some("open"),
        ..With::default()
    };
    let connection = connections::create_with(tx, user, &kobold, &with)?.id;
    tx.execute(
        "INSERT INTO generations (user_id, chat_id, message_id, connection_id, kind, status,
                                  position, request, summary_to, created_at)
         SELECT ?1, ?2, max(id), ?3, 'new', 'done', 1.0, '{}', max(id), 1
         FROM messages WHERE chat_id = ?2",
        [user, chat, connection],
    )?;
    let job = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO generation_steps (generation_id, round, call_id, tool, label, arguments,
                                       state, created_at)
         VALUES (?1, 0, 'c', 'roll_dice', 'Roll dice', '{}', 'done', 1)",
        [job],
    )?;
    tx.execute(
        "INSERT INTO generation_requests (generation_id, chat_id, sent, created_at)
         VALUES (?1, ?2, x'00', 1)",
        [job, chat],
    )?;
    tx.execute(
        "INSERT INTO jsonl_files (chat_id, path, written_at) VALUES (?1, '/tmp/a.jsonl', 1)",
        [chat],
    )?;
    tx.execute(
        "INSERT INTO sources (character_id, kind, remote_id, url, created_at)
         VALUES (?1, 'chub', 'a/b', 'https://example.com/a/b', 1)",
        [character],
    )?;
    tx.execute(
        "INSERT INTO card_updates (character_id, spec, name, card_json, remote_hash, found_at,
                                   status, version_id)
         SELECT ?1, 'v2', 'Seraphina', x'00', 'h', 1, 'accepted', current_version_id
         FROM characters WHERE id = ?1",
        [character],
    )?;
    tx.execute(
        "INSERT INTO inbox (user_id, url, kind, remote_id, status, character_id, created_at,
                            updated_at)
         VALUES (?1, 'https://example.com/a/b', 'chub', 'a/b', 'imported', ?2, 1, 1)",
        [user, character],
    )?;
    tx.execute(
        "INSERT INTO tag_rules (user_id, key, name, action, target_tag_id, created_at)
         VALUES (?1, 'fantasies', 'Fantasies', 'merge', ?2, 1)",
        [user, tag],
    )?;
    Ok(connection)
}

#[tokio::test]
async fn records_that_were_used_expire_too() {
    let w = world().await;
    let ids = (w.user, w.character, w.chat, w.tag);
    let left = w
        .store
        .write(Durability::Full, move |tx| {
            let (user, character, chat, tag) = ids;
            let connection = used_everywhere(tx, ids)?;
            for (kind, table, id) in [
                (Kind::Chat, "chats", chat),
                (Kind::Character, "characters", character),
                (Kind::Tag, "tags", tag),
                (Kind::Connection, "connections", connection),
            ] {
                trash::delete(tx, user, kind, id, rev(tx, table, id))?;
                tx.execute(&format!("UPDATE {table} SET deleted_at = 1"), [])?;
            }
            assert_eq!(trash::purge_expired(tx, 60)?.1, 4);
            assert_eq!(
                count(tx, "SELECT count(*) FROM inbox WHERE character_id IS NULL"),
                1,
                "the inbox keeps its history"
            );
            Ok([
                "chats",
                "generations",
                "generation_requests",
                "generation_steps",
                "jsonl_files",
                "characters",
                "sources",
                "card_updates",
                "tags",
                "tag_rules",
                "connections",
                "api_servers",
                "api_server_keys",
                "api_server_passwords",
            ]
            .map(|t| count(tx, &format!("SELECT count(*) FROM {t}"))))
        })
        .await
        .unwrap();
    assert_eq!(left, [0; 14]);
}

#[tokio::test]
async fn a_used_connection_is_kept_without_its_key() {
    let w = world().await;
    let ids = (w.user, w.character, w.chat, w.tag);
    w.store
        .write(Durability::Full, move |tx| {
            let id = used_everywhere(tx, ids)?;
            trash::delete(tx, ids.0, Kind::Connection, id, 1)?;
            assert!(!trash::purge(tx, ids.0, Kind::Connection, id)?);
            assert_eq!(count(tx, "SELECT count(*) FROM connections"), 1);
            assert_eq!(count(tx, "SELECT count(*) FROM api_server_keys"), 0);
            assert_eq!(count(tx, "SELECT count(*) FROM api_server_passwords"), 0);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_chat_with_a_reply_still_being_written_is_kept() {
    let w = world().await;
    let ids = (w.user, w.character, w.chat, w.tag);
    w.store
        .write(Durability::Full, move |tx| {
            let (user, _, chat, _) = ids;
            used_everywhere(tx, ids)?;
            trash::delete(tx, user, Kind::Chat, chat, rev(tx, "chats", chat))?;
            for status in ["queued", "running"] {
                tx.execute("UPDATE generations SET status = ?1", [status])?;
                assert!(!trash::purge(tx, user, Kind::Chat, chat)?, "{status}");
            }
            tx.execute("UPDATE generations SET status = 'interrupted'", [])?;
            assert!(trash::purge(tx, user, Kind::Chat, chat)?);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_attached_lorebook_can_be_purged() {
    use rt_core::settings::Scope;
    use rt_store::books::{self, LinkMode};

    let w = world().await;
    let (user, character) = (w.user, w.character);
    w.store
        .write(Durability::Full, move |tx| {
            let book = books::create_book(tx, user, "Isles", None)?.id;
            let scope = Scope::Character(character);
            books::set_link(tx, user, book, scope, 0, LinkMode::On, None)?;
            trash::delete(tx, user, Kind::Lorebook, book, 1)?;
            assert!(trash::purge(tx, user, Kind::Lorebook, book)?);
            assert_eq!(count(tx, "SELECT count(*) FROM lorebook_links"), 0);
            Ok(())
        })
        .await
        .unwrap();
}

/// Its key goes too, and what the user let its tools do.
#[tokio::test]
async fn an_mcp_server_and_a_skill_can_be_purged() {
    use rt_core::settings::Scope;
    use rt_store::mcp_servers::{self, Draft, Secrets, Target};
    use rt_store::{settings, skills};

    let w = world().await;
    let user = w.user;
    w.store
        .write(Durability::Full, move |tx| {
            let draft = Draft {
                name: "Weather".into(),
                target: Target::Http {
                    url: "https://example.com/mcp".into(),
                },
                secrets: Secrets {
                    key: Some("k".into()),
                    ..Secrets::default()
                },
            };
            let server = mcp_servers::create(tx, user, &draft, &[])?.id;
            for key in [format!("tool.mcp{server}_rain"), "tool.roll_dice".into()] {
                settings::set(tx, user, Scope::User, &key, Some(&"ask".into()), 0)?;
            }
            let new = skills::NewSkill {
                name: "haiku".into(),
                description: "Short poems.".into(),
                files: vec![(skills::MAIN.into(), "5, 7, 5".into())],
            };
            let skill = skills::add(tx, user, &new)?.0.id;
            for (kind, id) in [(Kind::McpServer, server), (Kind::Skill, skill)] {
                trash::delete(tx, user, kind, id, 1)?;
                assert!(trash::purge(tx, user, kind, id)?);
            }
            for table in ["mcp_servers", "mcp_secrets", "skills", "skill_files"] {
                assert_eq!(count(tx, &format!("SELECT count(*) FROM {table}")), 0);
            }
            let left = settings::scope(tx, user, Scope::User)?;
            assert_eq!(left.keys().collect::<Vec<_>>(), ["tool.roll_dice"]);
            Ok(())
        })
        .await
        .unwrap();
}

/// A new table that points at a record in the trash makes purging it fail,
/// and with it the whole cleanup pass, unless `trash::purge` knows about it.
#[tokio::test]
async fn purge_knows_every_reference_to_what_it_deletes() {
    const HANDLED: &[&str] = &[
        "card_updates.character_id",
        "card_updates.version_id",
        "card_versions.character_id",
        "card_versions.parent_version_id",
        "character_collection_items.character_id",
        "character_collection_items.collection_id",
        "character_notes.character_id",
        "character_places.character_id",
        "character_tags.character_id",
        "character_tags.tag_id",
        "chat_collection_items.chat_id",
        "chat_collection_items.collection_id",
        "chat_members.card_version_id",
        "chat_members.character_id",
        "chat_members.chat_id",
        "chat_places.chat_id",
        "chat_places.folder_id",
        "chat_trackers.chat_id",
        "chat_trackers.tracker_id",
        "chats.group_id",
        "ext_docs.space_id",
        "ext_values.space_id",
        "generation_requests.chat_id",
        "generation_requests.generation_id",
        "generation_steps.generation_id",
        "generations.chat_id",
        "generations.connection_id",
        "generations.message_id",
        "generations.summary_to",
        "inbox.character_id",
        "jsonl_files.chat_id",
        "lore_entry_trash.lorebook_id",
        "lorebook_links.lorebook_id",
        "mcp_secrets.server_id",
        "memory_entries.book_id",
        "memory_entries.chat_id",
        "memory_entries.first_message_id",
        "memory_entries.last_message_id",
        "memory_entry_versions.entry_id",
        "message_listeners.character_id",
        "message_listeners.message_id",
        "message_lore.message_id",
        "message_parts.message_id",
        "message_presence.character_id",
        "message_presence.message_id",
        "message_versions.message_id",
        "messages.author_id",
        "messages.chat_id",
        "messages.parent_id",
        "preset_keys.preset_id",
        "removed_swipes.message_id",
        "skill_files.skill_id",
        "sources.character_id",
        "tag_rules.target_tag_id",
        "tracker_states.chat_id",
        "tracker_states.message_id",
        "tracker_states.tracker_id",
    ];
    let w = world().await;
    let found = w
        .store
        .read(|c| {
            let mut st = c.prepare(
                "SELECT m.name || '.' || f.\"from\"
                 FROM sqlite_schema m JOIN pragma_foreign_key_list(m.name) f
                 WHERE m.type = 'table' AND f.on_delete = 'NO ACTION' AND f.\"table\" IN
                    ('chats', 'chat_groups', 'characters', 'tags', 'lorebooks', 'personas',
                     'presets', 'connections', 'messages', 'card_versions', 'generations',
                     'ext_spaces', 'chat_folders', 'chat_collections',
                     'character_collections', 'mcp_servers', 'skills', 'memory_books',
                     'memory_entries', 'trackers')
                 ORDER BY 1",
            )?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<rt_store::rusqlite::Result<Vec<_>>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        found, HANDLED,
        "handle the new reference in trash::purge, test it, then list it here"
    );
}
