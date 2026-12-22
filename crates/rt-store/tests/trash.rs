// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_store::chats::{self, AuthorKind, ChatKind, NewChat, NewMessage, Part, PartKind};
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
