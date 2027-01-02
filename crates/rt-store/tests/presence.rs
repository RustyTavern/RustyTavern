// SPDX-License-Identifier: AGPL-3.0-or-later

//! Who was there for each message of a group chat (GRP-07).

use rt_core::knowledge::History;
use rt_store::chats::AuthorKind;
use rt_store::conversation::{self as conv, NewTurn};
use rt_store::groups::{self, MemberPatch};
use rt_store::library::{self, NewVersion};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, presence};

struct World {
    _dir: tempfile::TempDir,
    store: Store,
    user: i64,
    sera: i64,
    bram: i64,
}

fn card(name: &str) -> String {
    format!(
        r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}","first_mes":"Hello from {name}."}}}}"#
    )
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (user, sera, bram) = store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let mut ids = Vec::new();
            for name in ["Seraphina", "Bram"] {
                let json = card(name);
                let (id, _) = library::create_character(
                    tx,
                    user,
                    false,
                    &NewVersion {
                        spec: "v2",
                        name,
                        creator: None,
                        image_hash: None,
                        image_animated: false,
                        card_json: json.as_bytes(),
                        v2_companion: None,
                        assets: None,
                        source_ref: None,
                        reason: "test",
                    },
                )?;
                ids.push(id);
            }
            Ok((user, ids[0], ids[1]))
        })
        .await
        .unwrap();
    World {
        _dir: dir,
        store,
        user,
        sera,
        bram,
    }
}

impl World {
    async fn w<R: Send + 'static>(
        &self,
        f: impl FnOnce(&rt_store::rusqlite::Transaction<'_>) -> rt_store::Result<R> + Send + 'static,
    ) -> rt_store::Result<R> {
        self.store.write(Durability::Full, f).await
    }

    async fn say_after(&self, chat: i64, text: &'static str, parent: Option<i64>) -> i64 {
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
                    parent_id: parent,
                    heard_by: &[],
                    extra: None,
                },
            )
        })
        .await
        .unwrap()
        .message
        .id
    }

    async fn say(&self, chat: i64, text: &'static str) -> i64 {
        self.say_after(chat, text, None).await
    }

    async fn rev(&self, chat: i64) -> i64 {
        let u = self.user;
        self.store
            .read(move |c| conv::chat_rev(c, u, chat))
            .await
            .unwrap()
    }

    async fn add(&self, chat: i64, who: i64) {
        let (u, rev) = (self.user, self.rev(chat).await);
        self.w(move |tx| groups::add_member(tx, u, chat, who, rev))
            .await
            .unwrap();
    }

    async fn remove(&self, chat: i64, who: i64) {
        let (u, rev) = (self.user, self.rev(chat).await);
        self.w(move |tx| groups::remove_member(tx, u, chat, who, rev))
            .await
            .unwrap();
    }

    async fn seen(&self, who: i64, ids: Vec<i64>) -> Vec<i64> {
        let mut seen: Vec<i64> = self
            .store
            .read(move |c| presence::seen_by(c, who, &ids))
            .await
            .unwrap()
            .into_iter()
            .collect();
        seen.sort_unstable();
        seen
    }

    async fn listed(&self, message: i64) -> Vec<i64> {
        self.store
            .read(move |c| presence::of(c, message))
            .await
            .unwrap()
    }

    async fn solo(&self) -> (i64, i64) {
        let (u, s) = (self.user, self.sera);
        let chat = self
            .w(move |tx| conv::create_chat(tx, u, s, None))
            .await
            .unwrap()
            .chat_id;
        let head = self
            .store
            .read(move |c| conv::chat(c, u, chat, 10, None))
            .await
            .unwrap()
            .head_message_id
            .unwrap();
        (chat, head)
    }
}

#[tokio::test]
async fn a_late_joiner_was_not_there_for_earlier_messages() {
    let w = world().await;
    let (chat, greeting) = w.solo().await;
    let before = w.say(chat, "before").await;
    assert!(
        w.listed(before).await.is_empty(),
        "solo chats keep no lists"
    );
    w.add(chat, w.bram).await;
    let after = w.say(chat, "after").await;
    assert_eq!(w.listed(before).await, vec![w.sera]);
    assert_eq!(w.listed(greeting).await, vec![w.sera]);
    let mut both = vec![w.sera, w.bram];
    both.sort_unstable();
    assert_eq!(w.listed(after).await, both);
    assert_eq!(
        w.seen(w.bram, vec![greeting, before, after]).await,
        vec![after]
    );
    assert_eq!(
        w.seen(w.sera, vec![greeting, before, after]).await,
        vec![greeting, before, after]
    );
}

#[tokio::test]
async fn leaving_and_rejoining_leaves_a_gap() {
    let w = world().await;
    let (s, b, u) = (w.sera, w.bram, w.user);
    let chat = w
        .w(move |tx| groups::create_group_chat(tx, u, &[s, b], None, &Default::default()))
        .await
        .unwrap()
        .chat_id;
    let one = w.say(chat, "one").await;
    w.remove(chat, b).await;
    let gap = w.say(chat, "while away").await;
    w.add(chat, b).await;
    let back = w.say(chat, "back").await;
    assert_eq!(w.seen(b, vec![one, gap, back]).await, vec![one, back]);
}

#[tokio::test]
async fn branches_follow_who_was_there_when_written() {
    let w = world().await;
    let (chat, greeting) = w.solo().await;
    let old = w.say(chat, "old").await;
    w.add(chat, w.bram).await;
    // A new branch from the greeting, written after Bram joined.
    let branch = w.say_after(chat, "branch", Some(greeting)).await;
    assert_eq!(
        w.seen(w.bram, vec![greeting, old, branch]).await,
        vec![branch]
    );
}

#[tokio::test]
async fn copies_keep_the_lists() {
    let w = world().await;
    let (chat, _) = w.solo().await;
    let before = w.say(chat, "before").await;
    w.add(chat, w.bram).await;
    let after = w.say(chat, "after").await;
    let u = w.user;
    for upto in [None, Some(after)] {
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
        let ids: Vec<i64> = view.messages.iter().map(|m| m.id).collect();
        assert!(!ids.contains(&before) && !ids.contains(&after));
        // Greeting and "before" without Bram, "after" with him.
        assert_eq!(
            w.seen(w.bram, ids.clone()).await,
            vec![*ids.last().unwrap()]
        );
    }
}

#[tokio::test]
async fn the_setting_defaults_to_all_and_saves() {
    let w = world().await;
    let (chat, _) = w.solo().await;
    w.add(chat, w.bram).await;
    let u = w.user;
    let members = w.store.read(move |c| conv::members(c, chat)).await.unwrap();
    assert!(members.iter().all(|m| m.history == History::All));
    let (b, rev) = (w.bram, w.rev(chat).await);
    let patch = MemberPatch {
        history: Some(History::Summary),
        ..MemberPatch::default()
    };
    let p2 = patch.clone();
    w.w(move |tx| groups::update_member(tx, u, chat, b, rev, &p2))
        .await
        .unwrap();
    // A stale revision is refused.
    let err = w
        .w(move |tx| groups::update_member(tx, u, chat, b, rev, &patch))
        .await
        .unwrap_err();
    assert!(
        matches!(err, rt_store::StoreError::Conflict { .. }),
        "{err:?}"
    );
    let members = w.store.read(move |c| conv::members(c, chat)).await.unwrap();
    let bram = members.iter().find(|m| m.character_id == b).unwrap();
    assert_eq!(bram.history, History::Summary);
}

#[tokio::test]
async fn migration_reads_old_join_and_leave_points() {
    let w = world().await;
    let (s, b, u) = (w.sera, w.bram, w.user);
    let chat = w
        .w(move |tx| groups::create_group_chat(tx, u, &[s, b], None, &Default::default()))
        .await
        .unwrap()
        .chat_id;
    let one = w.say(chat, "one").await;
    w.remove(chat, b).await;
    let gap = w.say(chat, "while away").await;
    // A join point set the old way, with no lists for anything.
    let backfill = rt_store::migrate::MIGRATIONS
        .iter()
        .find(|m| m.name == "message_presence")
        .unwrap()
        .sql;
    let backfill = backfill[backfill.find("INSERT OR IGNORE").unwrap()..].to_string();
    w.w(move |tx| {
        tx.execute("DELETE FROM message_presence", [])?;
        tx.execute_batch(&backfill)?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(w.seen(b, vec![one, gap]).await, vec![one]);
    assert_eq!(w.listed(gap).await, vec![s]);
}

/// A list names who hears a message (#1155). Were one of them purged, it could
/// end up empty, and the message would be for everybody.
#[tokio::test]
async fn who_is_on_a_list_is_not_purged() {
    use rt_store::trash::{self, Kind};
    let w = world().await;
    let (u, sera, bram) = (w.user, w.sera, w.bram);
    let chat = w
        .w(move |tx| {
            use rt_core::group::GroupGreeting;
            let made = groups::create_group_chat(
                tx,
                u,
                &[sera, bram],
                None,
                &GroupGreeting::Member { character_id: sera },
            )?;
            Ok(made.chat_id)
        })
        .await
        .unwrap();
    let id = w.say(chat, "Only for you.").await;
    let list = async |who: Vec<i64>, rev| {
        w.w(move |tx| {
            let edit = conv::Edit {
                heard_by: Some(who),
                ..conv::Edit::default()
            };
            conv::edit(tx, u, id, rev, &edit).map(|c| c.message.heard_by)
        })
        .await
    };
    assert_eq!(list(vec![bram], 1).await.unwrap(), [bram]);
    assert!(list(vec![sera], 1).await.is_err(), "a stale revision");
    let purged = w
        .w(move |tx| {
            // As if nothing else named him.
            tx.execute("DELETE FROM message_presence", [])?;
            tx.execute("DELETE FROM chat_members WHERE character_id = ?1", [bram])?;
            let rev = tx.query_row("SELECT rev FROM characters WHERE id = ?1", [bram], |r| {
                r.get(0)
            })?;
            trash::delete(tx, u, Kind::Character, bram, rev)?;
            trash::purge(tx, u, Kind::Character, bram)
        })
        .await
        .unwrap();
    assert!(!purged);
}
