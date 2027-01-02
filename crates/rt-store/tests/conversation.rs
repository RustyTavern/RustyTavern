// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_store::chats::{AuthorKind, Part, PartKind};
use rt_store::conversation::{self as conv, Edit, ListQuery, NewTurn};
use rt_store::groups;
use rt_store::library::{self, NewVersion};
use rt_store::message_versions as versions;
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, sync};

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    user: i64,
    other: i64,
    character: i64,
}

const CARD: &str = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Seraphina","first_mes":"Welcome, traveler.","alternate_greetings":["You again?",""],"description":"A guardian."}}"#;

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (user, other, character) = store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let other = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            let (character, _) = library::create_character(
                tx,
                user,
                false,
                &NewVersion {
                    spec: "v2",
                    name: "Seraphina",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: CARD.as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok((user, other, character))
        })
        .await
        .unwrap();
    World {
        _dir: dir,
        store,
        user,
        other,
        character,
    }
}

impl World {
    async fn w<R: Send + 'static>(
        &self,
        f: impl FnOnce(&rt_store::rusqlite::Transaction<'_>) -> rt_store::Result<R> + Send + 'static,
    ) -> rt_store::Result<R> {
        self.store.write(Durability::Full, f).await
    }

    async fn new_chat(&self) -> i64 {
        let (u, c) = (self.user, self.character);
        self.w(move |tx| conv::create_chat(tx, u, c, None))
            .await
            .unwrap()
            .chat_id
    }

    async fn say(&self, chat: i64, text: &'static str) -> conv::MessageView {
        let u = self.user;
        self.w(move |tx| {
            conv::append(
                tx,
                u,
                chat,
                &NewTurn {
                    images: &[],
                    author: AuthorKind::User,
                    author_id: None,
                    author_name: "Alice",
                    text,
                    parent_id: None,
                    heard_by: &[],
                    extra: None,
                },
            )
        })
        .await
        .unwrap()
        .message
    }

    async fn texts(&self, chat: i64) -> Vec<String> {
        let u = self.user;
        self.store
            .read(move |c| conv::chat(c, u, chat, 100, None))
            .await
            .unwrap()
            .messages
            .iter()
            .map(|m| {
                m.parts
                    .iter()
                    .filter(|p| p.kind == "text")
                    .map(|p| p.content.as_str())
                    .collect()
            })
            .collect()
    }
}

#[tokio::test]
async fn new_chat_opens_with_greetings_as_swipes() {
    let w = world().await;
    let chat = w.new_chat().await;
    let u = w.user;
    let view = w
        .store
        .read(move |c| conv::chat(c, u, chat, 50, None))
        .await
        .unwrap();
    assert_eq!(view.title, "Seraphina");
    assert_eq!(view.members[0].name, "Seraphina");
    assert_eq!(view.messages.len(), 1);
    let greeting = &view.messages[0];
    assert_eq!(greeting.swipe_count, 2, "empty alternates are skipped");
    assert_eq!(greeting.parts[0].content, "Welcome, traveler.");
    assert_eq!(view.head_message_id, Some(greeting.id));
    let other = w
        .store
        .read(move |c| conv::swipe(c, u, greeting_id(&view), 1))
        .await
        .unwrap();
    assert_eq!(other[0].content, "You again?");
}

fn greeting_id(view: &conv::ChatView) -> i64 {
    view.messages[0].id
}

#[tokio::test]
async fn edits_need_the_current_revision() {
    let w = world().await;
    let chat = w.new_chat().await;
    let m = w.say(chat, "Hello").await;
    let (u, id) = (w.user, m.id);
    let edited = w
        .w(move |tx| {
            conv::edit(
                tx,
                u,
                id,
                1,
                &Edit {
                    text: Some("Hello there".into()),
                    reasoning: Some("be polite".into()),
                    ..Edit::default()
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(edited.message.rev, 2);
    assert_eq!(edited.message.parts[0].kind, "reasoning");
    assert_eq!(edited.message.parts[1].content, "Hello there");

    let stale = w
        .w(move |tx| {
            conv::edit(
                tx,
                u,
                id,
                1,
                &Edit {
                    text: Some("from an old phone".into()),
                    ..Edit::default()
                },
            )
        })
        .await;
    match stale {
        Err(StoreError::Conflict {
            current_rev,
            current,
            ..
        }) => {
            assert_eq!(current_rev, 2);
            let current = current.unwrap();
            assert_eq!(current["parts"][1]["content"], "Hello there");
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(w.texts(chat).await[1], "Hello there");
}

#[tokio::test]
async fn swipes_add_select_and_delete() {
    let w = world().await;
    let chat = w.new_chat().await;
    let m = w.say(chat, "first").await;
    let (u, id) = (w.user, m.id);
    let (index, c) = w
        .w(move |tx| {
            conv::add_swipe(
                tx,
                u,
                id,
                &[Part {
                    kind: PartKind::Text,
                    content: "second".into(),
                }],
            )
        })
        .await
        .unwrap();
    assert_eq!(index, 1);
    assert_eq!(c.message.active_swipe, 1);
    assert_eq!(c.message.swipe_count, 2);
    let rev = c.message.rev;
    let c = w
        .w(move |tx| conv::select_swipe(tx, u, id, 0, rev))
        .await
        .unwrap();
    assert_eq!(c.message.parts[0].content, "first");
    let rev = c.message.rev;
    let c = w
        .w(move |tx| conv::delete_swipe(tx, u, id, 0, rev))
        .await
        .unwrap()
        .changed;
    assert_eq!(c.message.swipe_count, 1);
    assert_eq!(c.message.active_swipe, 0);
    assert_eq!(c.message.parts[0].content, "second");
    let rev = c.message.rev;
    let last = w.w(move |tx| conv::delete_swipe(tx, u, id, 0, rev)).await;
    assert!(matches!(last, Err(StoreError::Invalid(_))));
    let out_of_range = w.w(move |tx| conv::select_swipe(tx, u, id, 5, rev)).await;
    assert!(matches!(out_of_range, Err(StoreError::Invalid(_))));
}

#[tokio::test]
async fn deleting_hides_and_undelete_restores() {
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "a").await;
    let b = w.say(chat, "b").await;
    let u = w.user;
    // Delete the middle one and the head.
    let items = vec![(a.id, a.rev), (b.id, b.rev)];
    w.w(move |tx| conv::delete_messages(tx, u, chat, &items))
        .await
        .unwrap();
    assert_eq!(w.texts(chat).await, ["Welcome, traveler."]);
    let ids = vec![a.id, b.id];
    w.w(move |tx| conv::undelete_messages(tx, u, chat, &ids))
        .await
        .unwrap();
    // The head moved back when b was deleted; going to the branch shows b.
    let a_id = a.id;
    w.w(move |tx| conv::switch_head(tx, u, chat, a_id, false))
        .await
        .unwrap();
    assert_eq!(w.texts(chat).await, ["Welcome, traveler.", "a", "b"]);

    // Deleting only the middle keeps the later message on the path.
    let a_rev = w
        .store
        .read(move |c| conv::message(c, u, a_id))
        .await
        .unwrap()
        .rev;
    let items = vec![(a_id, a_rev)];
    w.w(move |tx| conv::delete_messages(tx, u, chat, &items))
        .await
        .unwrap();
    assert_eq!(w.texts(chat).await, ["Welcome, traveler.", "b"]);
}

#[tokio::test]
async fn branch_from_a_message_and_switch_back() {
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "a").await;
    let _b = w.say(chat, "b").await;
    let u = w.user;
    let greeting = a.parent_id.unwrap();
    // Branch from the greeting: the next message starts a second branch.
    w.w(move |tx| conv::switch_head(tx, u, chat, greeting, true))
        .await
        .unwrap();
    let alt = w.say(chat, "a2").await;
    assert_eq!(alt.siblings, 2);
    assert_eq!(alt.sibling_index, 1);
    assert_eq!(w.texts(chat).await, ["Welcome, traveler.", "a2"]);

    let a_id = a.id;
    w.w(move |tx| conv::switch_head(tx, u, chat, a_id, false))
        .await
        .unwrap();
    assert_eq!(w.texts(chat).await, ["Welcome, traveler.", "a", "b"]);
    let tree = w.store.read(move |c| conv::tree(c, u, chat)).await.unwrap();
    assert_eq!(tree.len(), 4);
}

#[tokio::test]
async fn duplicate_whole_chat_or_up_to_a_message() {
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "a").await;
    w.say(chat, "b").await;
    let u = w.user;
    let copy = w
        .w(move |tx| conv::duplicate(tx, u, chat, None))
        .await
        .unwrap();
    assert_eq!(
        w.texts(copy.chat_id).await,
        ["Welcome, traveler.", "a", "b"]
    );
    let a_id = a.id;
    let upto = w
        .w(move |tx| conv::duplicate(tx, u, chat, Some(a_id)))
        .await
        .unwrap();
    assert_eq!(w.texts(upto.chat_id).await, ["Welcome, traveler.", "a"]);
    let view = w
        .store
        .read(move |c| conv::chat(c, u, upto.chat_id, 10, None))
        .await
        .unwrap();
    assert_eq!(view.title, "Seraphina (copy)");
    assert_eq!(view.members.len(), 1);
}

/// A group of Seraphina and Bram where Bram has left after message "b".
async fn group_with_a_leaver(w: &World) -> (i64, i64, i64, conv::MessageView, conv::MessageView) {
    let u = w.user;
    let (bram, _) = w
        .w(move |tx| {
            library::create_character(
                tx,
                u,
                false,
                &NewVersion {
                    spec: "v2",
                    name: "Bram",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: CARD.replace("Seraphina", "Bram").as_bytes(),
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )
        })
        .await
        .unwrap();
    let sera = w.character;
    let chat = w
        .w(move |tx| groups::create_group_chat(tx, u, &[sera, bram], None, &Default::default()))
        .await
        .unwrap()
        .chat_id;
    let a = w.say(chat, "a").await;
    let b = w.say(chat, "b").await;
    let rev = w
        .store
        .read(move |c| conv::chat_rev(c, u, chat))
        .await
        .unwrap();
    w.w(move |tx| groups::remove_member(tx, u, chat, bram, rev))
        .await
        .unwrap();
    (chat, bram, sera, a, b)
}

#[tokio::test]
async fn duplicate_keeps_who_left_and_remaps_to_copied_messages() {
    let w = world().await;
    let (chat, bram, _, _, b) = group_with_a_leaver(&w).await;
    let u = w.user;
    let copy = w
        .w(move |tx| conv::duplicate(tx, u, chat, None))
        .await
        .unwrap()
        .chat_id;
    let view = w
        .store
        .read(move |c| conv::chat(c, u, copy, 100, None))
        .await
        .unwrap();
    let left = view
        .members
        .iter()
        .find(|m| m.character_id == bram)
        .unwrap();
    let copied_b = view
        .messages
        .iter()
        .find(|m| m.parts.iter().any(|p| p.content == "b"))
        .unwrap();
    assert_ne!(copied_b.id, b.id);
    assert_eq!(left.left_at_message_id, Some(copied_b.id));
    assert_eq!(
        view.members
            .iter()
            .filter(|m| m.left_at_message_id.is_none())
            .count(),
        1
    );
}

#[tokio::test]
async fn path_copy_keeps_who_left_even_without_the_leave_message() {
    let w = world().await;
    let (chat, bram, _, a, _) = group_with_a_leaver(&w).await;
    let u = w.user;
    // Up to "a": the message Bram left at ("b") is not in the copy.
    let a_id = a.id;
    let copy = w
        .w(move |tx| conv::duplicate(tx, u, chat, Some(a_id)))
        .await
        .unwrap()
        .chat_id;
    let view = w
        .store
        .read(move |c| conv::chat(c, u, copy, 100, None))
        .await
        .unwrap();
    let left = view
        .members
        .iter()
        .find(|m| m.character_id == bram)
        .unwrap();
    let last = view.messages.last().unwrap().id;
    assert_eq!(left.left_at_message_id, Some(last));
}

#[tokio::test]
async fn list_filters_and_pages() {
    let w = world().await;
    let first = w.new_chat().await;
    let second = w.new_chat().await;
    w.say(first, "most recent words").await;
    let u = w.user;
    let rev = w
        .store
        .read(move |c| conv::chat_rev(c, u, second))
        .await
        .unwrap();
    w.w(move |tx| conv::rename(tx, u, second, "Picnic", rev))
        .await
        .unwrap();
    let all = w
        .store
        .read(move |c| {
            conv::list(
                c,
                u,
                &ListQuery {
                    limit: 10,
                    ..ListQuery::default()
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
    let found = w
        .store
        .read(move |c| {
            conv::list(
                c,
                u,
                &ListQuery {
                    search: Some("picn".into()),
                    limit: 10,
                    ..ListQuery::default()
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, second);
    let by_name = w
        .store
        .read(move |c| {
            conv::list(
                c,
                u,
                &ListQuery {
                    search: Some("seraph".into()),
                    limit: 10,
                    ..ListQuery::default()
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(by_name.len(), 2);
    let with_words = by_name.iter().find(|c| c.id == first).unwrap();
    assert_eq!(
        with_words.last_preview.as_deref(),
        Some("most recent words")
    );
    assert_eq!(with_words.members, ["Seraphina"]);
    let page = w
        .store
        .read(move |c| {
            conv::list(
                c,
                u,
                &ListQuery {
                    limit: 1,
                    ..ListQuery::default()
                },
            )
        })
        .await
        .unwrap();
    let cursor = (page[0].updated_at, page[0].id);
    let rest = w
        .store
        .read(move |c| {
            conv::list(
                c,
                u,
                &ListQuery {
                    limit: 10,
                    before: Some(cursor),
                    ..ListQuery::default()
                },
            )
        })
        .await
        .unwrap();
    assert_eq!(rest.len(), 1);
    assert_ne!(rest[0].id, page[0].id);
}

#[tokio::test]
async fn paging_back_through_a_long_chat() {
    let w = world().await;
    let chat = w.new_chat().await;
    for _ in 0..5 {
        w.say(chat, "x").await;
    }
    let u = w.user;
    let last = w
        .store
        .read(move |c| conv::chat(c, u, chat, 2, None))
        .await
        .unwrap();
    assert_eq!(last.messages.len(), 2);
    assert!(last.has_more);
    let before = last.messages[0].id;
    let older = w
        .store
        .read(move |c| conv::chat(c, u, chat, 10, Some(before)))
        .await
        .unwrap();
    assert_eq!(older.messages.len(), 4);
    assert!(!older.has_more);
}

#[tokio::test]
async fn other_users_see_nothing() {
    let w = world().await;
    let chat = w.new_chat().await;
    let (o, c) = (w.other, w.character);
    let read = w
        .store
        .read(move |conn| conv::chat(conn, o, chat, 10, None))
        .await;
    assert!(matches!(read, Err(StoreError::NotFound(_))));
    let start = w.w(move |tx| conv::create_chat(tx, o, c, None)).await;
    assert!(matches!(start, Err(StoreError::NotFound(_))));
}

#[tokio::test]
async fn every_change_is_in_the_sync_log() {
    let w = world().await;
    let chat = w.new_chat().await;
    w.say(chat, "hi").await;
    let u = w.user;
    let log = w
        .store
        .read(move |c| sync::since(c, u, 0, 100))
        .await
        .unwrap();
    let ops: Vec<_> = log
        .events
        .iter()
        .map(|e| e.payload["op"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ops, ["created", "message_added"]);
    assert_eq!(
        log.events[1].payload["message"]["parts"][0]["content"],
        "hi"
    );
}

/// LIB-06: a chat keeps the card version it started with until moved, and
/// the follow policy decides what new chats get.
#[tokio::test]
async fn chats_pin_versions_until_moved() {
    let w = world().await;
    let (u, c) = (w.user, w.character);
    let pinned = |chat: i64| {
        let store = w.store.clone();
        async move {
            store
                .read(move |conn| conv::chat(conn, u, chat, 10, None))
                .await
                .unwrap()
                .members[0]
                .clone()
        }
    };
    let chat = w.new_chat().await;
    let first = pinned(chat).await;
    assert!(first.card_version_id.is_some());
    assert_eq!(first.card_version_id, first.current_version_id);

    let rev = w
        .store
        .read(move |conn| library::character(conn, u, c))
        .await
        .unwrap()
        .rev;
    w.w(move |tx| {
        let mut patch = serde_json::Map::new();
        patch.insert("description".into(), "changed".into());
        library::edit(tx, u, c, rev, &patch)
    })
    .await
    .unwrap();
    let after = pinned(chat).await;
    assert_eq!(
        after.card_version_id, first.card_version_id,
        "the pin holds"
    );
    assert_ne!(
        after.current_version_id, after.card_version_id,
        "an update is available"
    );

    // Move to the new version; a stale revision or another card's version is refused.
    let chat_rev = w
        .store
        .read(move |conn| conv::chat(conn, u, chat, 1, None))
        .await
        .unwrap()
        .rev;
    let newest = after.current_version_id;
    assert!(matches!(
        w.w(move |tx| rt_store::groups::pin_member(tx, u, chat, c, chat_rev - 1, newest))
            .await,
        Err(StoreError::Conflict { .. })
    ));
    assert!(matches!(
        w.w(move |tx| rt_store::groups::pin_member(tx, u, chat, c, chat_rev, Some(999_999)))
            .await,
        Err(StoreError::NotFound(_))
    ));
    w.w(move |tx| rt_store::groups::pin_member(tx, u, chat, c, chat_rev, newest))
        .await
        .unwrap();
    assert_eq!(pinned(chat).await.card_version_id, newest);

    // Follow policy: the user default, then the character's own setting wins.
    w.w(move |tx| {
        rt_store::settings::set_latest(
            tx,
            u,
            rt_core::settings::Scope::User,
            library::FOLLOW_LATEST_KEY,
            &serde_json::json!(true),
        )
    })
    .await
    .unwrap();
    let follows = w.new_chat().await;
    assert_eq!(pinned(follows).await.card_version_id, None);
    let rev = w
        .store
        .read(move |conn| library::character(conn, u, c))
        .await
        .unwrap()
        .rev;
    assert!(matches!(
        w.w(move |tx| library::set_follow_policy(tx, u, c, rev, Some("sometimes")))
            .await,
        Err(StoreError::Invalid(_))
    ));
    w.w(move |tx| library::set_follow_policy(tx, u, c, rev, Some("pin")))
        .await
        .unwrap();
    let pins = w.new_chat().await;
    assert!(pinned(pins).await.card_version_id.is_some());
    let view = w
        .store
        .read(move |conn| library::character(conn, u, c))
        .await
        .unwrap();
    assert_eq!(view.follow_policy.as_deref(), Some("pin"));
}

impl World {
    async fn edit_text(&self, id: i64, rev: i64, swipe: Option<i64>, text: &str) -> conv::Changed {
        let (u, text) = (self.user, text.to_string());
        self.w(move |tx| {
            conv::edit(
                tx,
                u,
                id,
                rev,
                &Edit {
                    swipe,
                    text: Some(text),
                    ..Edit::default()
                },
            )
        })
        .await
        .unwrap()
    }

    async fn history(&self, id: i64, swipe: Option<i64>) -> Vec<(String, String)> {
        let u = self.user;
        self.store
            .read(move |c| versions::for_swipe(c, u, id, swipe))
            .await
            .unwrap()
            .versions
            .into_iter()
            .map(|v| (v.kind, v.content))
            .collect()
    }
}

#[tokio::test]
async fn edits_keep_earlier_versions_per_swipe() {
    let w = world().await;
    let chat = w.new_chat().await;
    let m = w.say(chat, "one").await;
    let (u, id) = (w.user, m.id);
    assert_eq!(m.version_count, None);
    let c = w.edit_text(id, m.rev, None, "two").await;
    assert_eq!(c.message.version_count, Some(1));
    // Saving the same text again keeps nothing new.
    let c = w.edit_text(id, c.message.rev, None, "two").await;
    let c = w.edit_text(id, c.message.rev, None, "three").await;
    assert_eq!(c.message.version_count, Some(2));
    // Adding reasoning where there was none keeps nothing; changing it does.
    let rev = c.message.rev;
    let c = w
        .w(move |tx| {
            conv::edit(
                tx,
                u,
                id,
                rev,
                &Edit {
                    reasoning: Some("first thought".into()),
                    ..Edit::default()
                },
            )
        })
        .await
        .unwrap();
    let rev = c.message.rev;
    w.w(move |tx| {
        conv::edit(
            tx,
            u,
            id,
            rev,
            &Edit {
                reasoning: Some(String::new()),
                ..Edit::default()
            },
        )
    })
    .await
    .unwrap();
    assert_eq!(
        w.history(id, None).await,
        [
            ("reasoning".into(), "first thought".into()),
            ("text".into(), "two".into()),
            ("text".into(), "one".into()),
        ]
    );

    // A second swipe has its own history.
    let (_, c) = w
        .w(move |tx| {
            conv::add_swipe(
                tx,
                u,
                id,
                &[Part {
                    kind: PartKind::Text,
                    content: "alt".into(),
                }],
            )
        })
        .await
        .unwrap();
    assert_eq!(c.message.version_count, None);
    let c = w.edit_text(id, c.message.rev, Some(1), "alt edited").await;
    assert_eq!(
        w.history(id, Some(1)).await,
        [("text".into(), "alt".into())]
    );

    // Removing swipe 0 drops its history and moves swipe 1's down.
    let rev = c.message.rev;
    w.w(move |tx| conv::delete_swipe(tx, u, id, 0, rev))
        .await
        .unwrap();
    assert_eq!(
        w.history(id, Some(0)).await,
        [("text".into(), "alt".into())]
    );
    assert!(w.history(id, Some(1)).await.is_empty());
}

#[tokio::test]
async fn restoring_a_version_is_a_new_version() {
    let w = world().await;
    let chat = w.new_chat().await;
    let m = w.say(chat, "original").await;
    let (u, id) = (w.user, m.id);
    let c = w.edit_text(id, m.rev, None, "rewritten").await;
    let old = w
        .store
        .read(move |c| versions::for_swipe(c, u, id, None))
        .await
        .unwrap()
        .versions[0]
        .id;
    let rev = c.message.rev;
    let restored = w
        .w(move |tx| versions::restore(tx, u, id, old, rev))
        .await
        .unwrap();
    assert_eq!(restored.message.parts[0].content, "original");
    assert_eq!(restored.message.rev, rev + 1);
    assert_eq!(
        w.history(id, None).await,
        [
            ("text".into(), "rewritten".into()),
            ("text".into(), "original".into()),
        ]
    );
    // A stale revision is a conflict and keeps nothing.
    let stale = w.w(move |tx| versions::restore(tx, u, id, old, rev)).await;
    assert!(
        matches!(stale, Err(StoreError::Conflict { .. })),
        "{stale:?}"
    );
    assert_eq!(w.history(id, None).await.len(), 2);
    // Another user cannot read or restore it.
    let other = w.other;
    let theirs = w
        .store
        .read(move |c| versions::for_swipe(c, other, id, None))
        .await;
    assert!(theirs.is_err());
    let missing = w
        .w(move |tx| versions::restore(tx, u, id, old + 100, rev + 1))
        .await;
    assert!(matches!(missing, Err(StoreError::NotFound(_))));
}

#[tokio::test]
async fn versions_survive_copies_and_branches() {
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "draft").await;
    let (u, id) = (w.user, a.id);
    w.edit_text(id, a.rev, None, "final").await;
    // A branch from the edited message keeps it in the same chat.
    w.w(move |tx| {
        conv::append(
            tx,
            u,
            chat,
            &NewTurn {
                images: &[],
                author: AuthorKind::User,
                author_id: None,
                author_name: "Alice",
                text: "other way",
                parent_id: Some(id),
                heard_by: &[],
                extra: None,
            },
        )
    })
    .await
    .unwrap();
    assert_eq!(w.history(id, None).await, [("text".into(), "draft".into())]);
    for upto in [None, Some(id)] {
        let copy = w
            .w(move |tx| conv::duplicate(tx, u, chat, upto))
            .await
            .unwrap()
            .chat_id;
        let view = w
            .store
            .read(move |c| conv::chat(c, u, copy, 100, None))
            .await
            .unwrap();
        let copied = view
            .messages
            .iter()
            .find(|m| m.parts.iter().any(|p| p.content == "final"))
            .unwrap();
        assert_eq!(copied.version_count, Some(1));
        assert_eq!(
            w.history(copied.id, None).await,
            [("text".into(), "draft".into())]
        );
    }
}

impl World {
    /// A message with swipes "a", "b", "c", "d", the third edited once and
    /// `active` on screen. Returns its id and revision.
    async fn four_swipes(&self, chat: i64, active: i64) -> (i64, i64) {
        let id = self.say(chat, "a").await.id;
        let u = self.user;
        for text in ["b", "c0", "d"] {
            self.w(move |tx| {
                let part = Part {
                    kind: PartKind::Text,
                    content: text.into(),
                };
                conv::add_swipe(tx, u, id, &[part])
            })
            .await
            .unwrap();
        }
        let rev = self.edit_text(id, 4, Some(2), "c").await.message.rev;
        let c = self
            .w(move |tx| conv::select_swipe(tx, u, id, active, rev))
            .await
            .unwrap();
        (id, c.message.rev)
    }

    async fn overview(&self, id: i64) -> conv::SwipeList {
        let u = self.user;
        self.store
            .read(move |c| conv::swipes(c, u, id))
            .await
            .unwrap()
    }

    /// The previews in order, and which one is on screen.
    async fn swipe_texts(&self, id: i64) -> (Vec<String>, i64) {
        let l = self.overview(id).await;
        (l.swipes.into_iter().map(|s| s.preview).collect(), l.active)
    }
}

#[tokio::test]
async fn keeping_one_swipe_can_be_undone_exactly() {
    let w = world().await;
    let chat = w.new_chat().await;
    let u = w.user;
    for (shown, keep) in [(0, 2), (3, 0), (1, 1), (2, 3)] {
        let (id, rev) = w.four_swipes(chat, shown).await;
        w.w(move |tx| {
            rt_store::lore_uses::record(tx, id, 3, &[], false)?;
            Ok(())
        })
        .await
        .unwrap();
        let before = w.swipe_texts(id).await;
        let done = w
            .w(move |tx| conv::keep_swipe(tx, u, id, keep, rev))
            .await
            .unwrap();
        assert_eq!(done.changed.message.swipe_count, 1);
        assert_eq!(done.removed.len(), 3);
        assert_eq!(
            w.swipe_texts(id).await,
            (vec![before.0[keep as usize].clone()], 0)
        );
        assert_eq!(w.overview(id).await.removed.len(), 3);
        assert_eq!(w.history(id, Some(0)).await.len(), usize::from(keep == 2));

        let (rev, ids) = (done.changed.message.rev, done.removed);
        w.w(move |tx| conv::restore_swipes(tx, u, id, &ids, rev))
            .await
            .unwrap();
        assert_eq!(w.swipe_texts(id).await, before, "shown {shown} keep {keep}");
        assert!(w.overview(id).await.removed.is_empty());
        assert_eq!(
            w.history(id, Some(2)).await,
            [("text".to_string(), "c0".to_string())]
        );
        let lore = w
            .store
            .read(move |c| rt_store::lore_uses::for_swipe(c, u, id, Some(3)))
            .await
            .unwrap();
        assert!(lore.recorded, "the lore record came back too");
    }
}

#[tokio::test]
async fn swipes_removed_one_by_one_come_back_in_place() {
    let w = world().await;
    let chat = w.new_chat().await;
    let u = w.user;
    let (id, mut rev) = w.four_swipes(chat, 1).await;
    let mut ids = Vec::new();
    // "b" (on screen), then "a", then "d".
    for index in [1, 0, 1] {
        let done = w
            .w(move |tx| conv::delete_swipe(tx, u, id, index, rev))
            .await
            .unwrap();
        rev = done.changed.message.rev;
        ids.extend(done.removed);
    }
    assert_eq!(w.swipe_texts(id).await, (vec!["c".into()], 0));
    // One on its own first: "a" does not take over the screen.
    let a = ids.remove(1);
    let c = w
        .w(move |tx| conv::restore_swipes(tx, u, id, &[a], rev))
        .await
        .unwrap();
    assert_eq!(w.swipe_texts(id).await, (vec!["a".into(), "c".into()], 1));
    let rev = c.message.rev;
    w.w(move |tx| conv::restore_swipes(tx, u, id, &ids, rev))
        .await
        .unwrap();
    assert_eq!(
        w.swipe_texts(id).await,
        (["a", "b", "c", "d"].map(String::from).to_vec(), 1)
    );
}

#[tokio::test]
async fn swipe_changes_check_revision_owner_and_message() {
    let w = world().await;
    let chat = w.new_chat().await;
    let (u, other) = (w.user, w.other);
    let (id, rev) = w.four_swipes(chat, 0).await;
    let stale = w.w(move |tx| conv::keep_swipe(tx, u, id, 0, rev - 1)).await;
    assert!(matches!(stale, Err(StoreError::Conflict { .. })));
    let missing = w.w(move |tx| conv::keep_swipe(tx, u, id, 9, rev)).await;
    assert!(matches!(missing, Err(StoreError::NotFound(_))));
    let theirs = w.w(move |tx| conv::keep_swipe(tx, other, id, 0, rev)).await;
    assert!(matches!(theirs, Err(StoreError::NotFound(_))));
    assert_eq!(w.swipe_texts(id).await.0.len(), 4, "nothing was removed");

    let done = w
        .w(move |tx| conv::keep_swipe(tx, u, id, 0, rev))
        .await
        .unwrap();
    let (rev, ids) = (done.changed.message.rev, done.removed);
    let nothing_left = w.w(move |tx| conv::keep_swipe(tx, u, id, 0, rev)).await;
    assert!(matches!(nothing_left, Err(StoreError::Invalid(_))));
    let again = ids.clone();
    let stale = w
        .w(move |tx| conv::restore_swipes(tx, u, id, &again, rev - 1))
        .await;
    assert!(matches!(stale, Err(StoreError::Conflict { .. })));
    // A trash id of another message is not found, and nothing changes.
    let second = w.say(chat, "x").await;
    let (sid, srev, again) = (second.id, second.rev, ids.clone());
    let wrong = w
        .w(move |tx| conv::restore_swipes(tx, u, sid, &again, srev))
        .await;
    assert!(matches!(wrong, Err(StoreError::NotFound(_))));
    assert_eq!(w.overview(id).await.removed.len(), 3);
}

#[tokio::test]
async fn removed_swipes_expire_and_go_with_their_chat() {
    let w = world().await;
    let chat = w.new_chat().await;
    let u = w.user;
    let (id, rev) = w.four_swipes(chat, 0).await;
    w.w(move |tx| conv::keep_swipe(tx, u, id, 0, rev))
        .await
        .unwrap();
    w.w(|tx| rt_store::trash::purge_expired(tx, 60))
        .await
        .unwrap();
    assert_eq!(w.overview(id).await.removed.len(), 3, "still kept");
    w.w(move |tx| {
        tx.execute(
            "UPDATE removed_swipes SET removed_at = 1
             WHERE id = (SELECT max(id) FROM removed_swipes)",
            [],
        )?;
        rt_store::trash::purge_expired(tx, 60)?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(w.overview(id).await.removed.len(), 2, "one was too old");
    let left: i64 = w
        .w(move |tx| {
            use rt_store::trash::{self, Kind};
            let rev = conv::chat_rev(tx, u, chat)?;
            trash::delete(tx, u, Kind::Chat, chat, rev)?;
            assert!(trash::purge(tx, u, Kind::Chat, chat)?);
            Ok(tx.query_row("SELECT count(*) FROM removed_swipes", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_removed_swipe_keeps_every_character() {
    let w = world().await;
    let chat = w.new_chat().await;
    let u = w.user;
    let id = w.say(chat, "a").await.id;
    let odd = "\u{0}nul \u{1}\u{1f} \"quoted\" \\u0041 \u{2028} \u{1f3f0}\r\n\ttab ";
    let rev = w
        .w(move |tx| {
            let part = |kind, content: &str| Part {
                kind,
                content: content.into(),
            };
            let parts = [part(PartKind::Reasoning, "why"), part(PartKind::Text, odd)];
            conv::add_swipe(tx, u, id, &parts)
        })
        .await
        .unwrap()
        .1
        .message
        .rev;
    let read = |index| w.store.read(move |c| conv::swipe(c, u, id, index));
    let before = read(1).await.unwrap();
    let done = w
        .w(move |tx| conv::keep_swipe(tx, u, id, 0, rev))
        .await
        .unwrap();
    let rev = done.changed.message.rev;
    w.w(move |tx| conv::restore_swipes(tx, u, id, &done.removed, rev))
        .await
        .unwrap();
    assert_eq!(read(1).await.unwrap(), before);
    assert_eq!(before[1].content, odd);
}

/// Reads a page and gives the ids, with `prev`, `next` and `rev`.
async fn history(w: &World, chat: i64, q: conv::HistoryQuery) -> (Vec<i64>, conv::HistoryPage) {
    let u = w.user;
    let page = w
        .store
        .read(move |c| conv::page(c, u, chat, &q))
        .await
        .unwrap();
    (page.messages.iter().map(|m| m.id).collect(), page)
}

fn query(from: Option<i64>, dir: conv::Direction, limit: usize) -> conv::HistoryQuery {
    conv::HistoryQuery {
        from,
        dir,
        limit,
        ..Default::default()
    }
}

#[tokio::test]
async fn history_pages_both_ways_without_gaps() {
    use conv::Direction::{After, Before};
    let w = world().await;
    let chat = w.new_chat().await;
    for text in ["1", "2", "3", "4", "5", "6"] {
        w.say(chat, text).await;
    }
    let (all, page) = history(&w, chat, query(None, Before, 200)).await;
    assert_eq!(all.len(), 7);
    assert_eq!((page.prev, page.next), (None, None));

    for size in 1..=8 {
        let (mut back, mut at) = (Vec::new(), None);
        loop {
            let (ids, page) = history(&w, chat, query(at, Before, size)).await;
            assert_eq!(page.next.is_some(), at.is_some());
            back.splice(0..0, ids);
            at = page.prev;
            if at.is_none() {
                break;
            }
        }
        assert_eq!(back, all, "backwards by {size}");
        let (mut forth, mut at) = (Vec::new(), None);
        loop {
            let (ids, page) = history(&w, chat, query(at, After, size)).await;
            assert_eq!(page.prev.is_some(), at.is_some());
            forth.extend(ids);
            at = page.next;
            if at.is_none() {
                break;
            }
        }
        assert_eq!(forth, all, "forwards by {size}");
    }

    // Nothing past either end.
    let (ids, page) = history(&w, chat, query(Some(all[0]), Before, 5)).await;
    assert_eq!((ids.len(), page.prev, page.next), (0, None, None));
    let (ids, page) = history(&w, chat, query(all.last().copied(), After, 5)).await;
    assert_eq!((ids.len(), page.prev, page.next), (0, None, None));
}

#[tokio::test]
async fn history_reads_the_shown_branch_or_a_named_one() {
    use conv::Direction::{After, Before};
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "a").await.id;
    let old = w.say(chat, "old way").await.id;
    let old_end = w.say(chat, "old end").await.id;
    let u = w.user;
    w.w(move |tx| conv::switch_head(tx, u, chat, a, true))
        .await
        .unwrap();
    let new = w.say(chat, "new way").await.id;

    let (ids, _) = history(&w, chat, query(Some(a), After, 10)).await;
    assert_eq!(ids, [new]);
    let mut q = query(Some(a), After, 1);
    q.head = Some(old_end);
    let (ids, page) = history(&w, chat, q.clone()).await;
    assert_eq!((ids, page.next), (vec![old], Some(old)));
    q.from = page.next;
    assert_eq!(history(&w, chat, q).await.0, [old_end]);

    // A message of the other branch is refused, not read around.
    let other_chat = w.new_chat().await;
    let elsewhere = w.say(other_chat, "x").await.id;
    for dir in [Before, After] {
        for from in [old, elsewhere, 999_999] {
            let q = query(Some(from), dir, 10);
            let e = w.store.read(move |c| conv::page(c, u, chat, &q)).await;
            assert!(matches!(e, Err(StoreError::Invalid(_))), "{from}: {e:?}");
        }
    }
    let mut q = query(None, Before, 10);
    q.head = Some(elsewhere);
    let e = w.store.read(move |c| conv::page(c, u, chat, &q)).await;
    assert!(matches!(e, Err(StoreError::Invalid(_))), "{e:?}");
    let other = w.other;
    let e = w
        .store
        .read(move |c| conv::page(c, other, chat, &query(None, Before, 10)))
        .await;
    assert!(matches!(e, Err(StoreError::NotFound(_))), "{e:?}");
}

#[tokio::test]
async fn history_between_two_pages_shows_changes() {
    use conv::Direction::{After, Before};
    let w = world().await;
    let chat = w.new_chat().await;
    let a = w.say(chat, "a").await;
    let b = w.say(chat, "b").await;
    let c = w.say(chat, "c").await;
    let (ids, first) = history(&w, chat, query(None, Before, 2)).await;
    assert_eq!(ids, [b.id, c.id]);

    // An edit to a message on the next page: it comes with the new text and
    // a revision that tells the caller something changed.
    let u = w.user;
    let (id, rev) = (a.id, a.rev);
    w.w(move |tx| {
        conv::edit(
            tx,
            u,
            id,
            rev,
            &Edit {
                text: Some("a, edited".into()),
                ..Default::default()
            },
        )
    })
    .await
    .unwrap();
    let (_, second) = history(&w, chat, query(first.prev, Before, 1)).await;
    assert_eq!(second.messages[0].parts[0].content, "a, edited");
    assert!(second.rev > first.rev);

    // The message a page starts at may be deleted meanwhile; paging goes on.
    let items = vec![(b.id, b.rev)];
    w.w(move |tx| conv::delete_messages(tx, u, chat, &items))
        .await
        .unwrap();
    let (ids, page) = history(&w, chat, query(first.prev, Before, 1)).await;
    assert_eq!((ids, page.next), (vec![a.id], Some(a.id)));
    let (ids, page) = history(&w, chat, query(Some(b.id), After, 5)).await;
    assert_eq!((ids, page.prev), (vec![c.id], Some(c.id)));

    // Trashed messages only when asked for, and marked.
    let (ids, _) = history(&w, chat, query(Some(a.id), After, 5)).await;
    assert_eq!(ids, [c.id]);
    let mut q = query(Some(a.id), After, 5);
    q.trashed = true;
    let (ids, page) = history(&w, chat, q).await;
    assert_eq!(ids, [b.id, c.id]);
    assert!(page.messages[0].trashed);
    assert!(!page.messages[1].trashed);
}
