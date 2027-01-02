// SPDX-License-Identifier: AGPL-3.0-or-later

//! Copying characters and chats to another server (OPS-14): what goes
//! along, copying again, and copies that cannot be trusted.

use std::collections::HashMap;

use rt_core::group::GroupGreeting;
use rt_core::settings::Scope as SettingScope;
use rt_store::character_shelves::{self, CharacterAt};
use rt_store::chat_shelves::{self as shelves, Change, ChatAt, ShelfKind};
use rt_store::chats::AuthorKind;
use rt_store::connections::{self, NewConnection};
use rt_store::conversation::{self as conv, Edit, NewTurn};
use rt_store::copy::{self, Pick, Raw, Records, Report};
use rt_store::generations::{self as gens, Enqueue, GenKind};
use rt_store::library::{self, NewVersion};
use rt_store::lore_uses::{self, LoreUse, LoreWhy};
use rt_store::memory::entries::{self as memories, MadeFrom, MemoryPatch, NewMemory};
use rt_store::memory::{self, NewSummary, Range, Source, Told, books as memory_books};
use rt_store::personas::{self, Patch};
use rt_store::rusqlite::{Connection, Transaction, params};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, books, settings, tag_rules};
use serde_json::{Value, json};

struct Server {
    _dir: tempfile::TempDir,
    store: Store,
    user: i64,
}

impl Server {
    async fn new() -> Server {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let user = store
            .write(Durability::Full, |tx| {
                Ok(users::create(tx, "alice", None, Role::User)?.unwrap().id)
            })
            .await
            .unwrap();
        Server {
            _dir: dir,
            store,
            user,
        }
    }

    async fn w<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>, i64) -> rt_store::Result<R> + Send + 'static,
    ) -> R {
        let user = self.user;
        self.store
            .write(Durability::Full, move |tx| f(tx, user))
            .await
            .unwrap()
    }

    async fn count(&self, table: &'static str) -> i64 {
        self.w(move |c, _| {
            Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
        })
        .await
    }

    async fn send(&self, pick: Pick) -> (String, Records, HashMap<String, u64>) {
        let plan = self
            .w(move |c, user| {
                let plan = copy::plan(c, user, &pick)?;
                copy::assign_uids(c, user, &plan)?;
                Ok(plan)
            })
            .await;
        let user = self.user;
        self.store
            .read(move |c| {
                // As the other server reads it.
                let text = serde_json::to_string(&copy::gather(c, user, &plan)?).unwrap();
                Ok((
                    copy::server_id(c)?,
                    serde_json::from_str(&text).unwrap(),
                    plan.blobs.iter().cloned().collect(),
                ))
            })
            .await
            .unwrap()
    }

    async fn receive(
        &self,
        (from, records, images): (String, Records, HashMap<String, u64>),
    ) -> rt_store::Result<Report> {
        let user = self.user;
        self.store
            .write(Durability::Full, move |tx| {
                copy::apply(tx, user, &from, &records, &images)
            })
            .await
    }

    /// The id here of a record, by the uid both servers share.
    async fn by_uid(&self, uid: String) -> i64 {
        self.w(move |c, _| {
            Ok(c.query_row(
                "SELECT local_id FROM copied_records WHERE uid = ?1",
                params![uid],
                |r| r.get(0),
            )?)
        })
        .await
    }

    async fn head(&self, chat: i64) -> (i64, String) {
        self.w(move |c, _| {
            Ok(c.query_row(
                "SELECT m.id, p.content FROM chats c JOIN messages m ON m.id = c.head_message_id
                 JOIN message_parts p ON p.message_id = m.id AND p.kind = 'text'
                 WHERE c.id = ?1 AND p.swipe_index = m.active_swipe",
                params![chat],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await
    }
}

fn card(name: &str) -> String {
    json!({"spec": "chara_card_v2", "spec_version": "2.0",
           "data": {"name": name, "first_mes": format!("{name} waves."),
                    "alternate_greetings": ["Again?"], "description": "A guide."}})
    .to_string()
}

fn character(c: &Connection, user: i64, name: &str, image: Option<&str>) -> i64 {
    if let Some(hash) = image {
        c.execute(
            "INSERT OR IGNORE INTO blobs (hash, size, created_at) VALUES (?1, 1000, 1)",
            params![hash],
        )
        .unwrap();
    }
    version(c, user, name, image, None)
}

fn version(c: &Connection, user: i64, name: &str, image: Option<&str>, of: Option<i64>) -> i64 {
    let json = card(name);
    let v = NewVersion {
        spec: "v2",
        name,
        creator: Some("me"),
        image_hash: image,
        image_animated: false,
        card_json: json.as_bytes(),
        v2_companion: Some(b"\xff\x00raw"),
        assets: None,
        source_ref: None,
        reason: "test",
    };
    match of {
        Some(id) => {
            library::add_version(c, id, &v).unwrap();
            id
        }
        None => library::create_character(c, user, true, &v).unwrap().0,
    }
}

fn say(c: &Connection, user: i64, chat: i64, text: &str, persona: Option<i64>) -> i64 {
    conv::append(
        c,
        user,
        chat,
        &NewTurn {
            images: &[],
            author: AuthorKind::User,
            author_id: None,
            author_name: "Alice",
            text,
            parent_id: None,
            heard_by: &[],
            extra: persona.map(|p| json!({ "persona_id": p })),
        },
    )
    .unwrap()
    .message
    .id
}

fn memory(c: &Connection, user: i64, book: i64, text: &str, ranges: &[Range]) -> i64 {
    let new = NewMemory {
        content: text.into(),
        ranges: ranges.to_vec(),
        ..NewMemory::default()
    };
    memories::create(c, user, book, &new).unwrap().id
}

struct World {
    server: Server,
    mira: i64,
    chat: i64,
    group_chat: i64,
    other: i64,
}

const FACE: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";
const PHOTO: &str = "bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22";

/// One of everything a chat can need, and one character nobody picks.
async fn world() -> World {
    let server = Server::new().await;
    let (mira, chat, group_chat, other) = server
        .w(|c, u| {
            let other = character(c, u, "Unpicked", None);
            conv::create_chat(c, u, other, None)?;
            let mira = character(c, u, "Mira", Some(FACE));
            version(c, u, "Mira II", Some(FACE), Some(mira));
            let borin = character(c, u, "Borin", None);
            for (name, who) in [("fantasy", mira), ("dwarf", borin), ("unused", other)] {
                let tag = library::ensure_tag(c, u, name, false, Some("#fff"), None)?;
                library::tag_character(c, who, tag)?;
            }
            c.execute(
                "INSERT INTO sources (character_id, kind, remote_id, url, created_at)
                 VALUES (?1, 'chub', 'a/mira', 'https://chub.ai/characters/a/mira', 1)",
                params![mira],
            )?;
            let persona = personas::create(
                c,
                u,
                &Patch {
                    name: Some("Alice".into()),
                    ..Patch::default()
                },
            )?
            .id;
            let pirate = personas::create(
                c,
                u,
                &Patch {
                    name: Some("Pirate".into()),
                    ..Patch::default()
                },
            )?
            .id;
            assert_ne!(persona, pirate);
            let lore = books::create_book(c, u, "Harbor", Some(json!({"entries": {}})))?.id;
            let world_book = books::create_book(c, u, "World", None)?.id;
            books::create_book(c, u, "Unused", None)?;
            let preset = books::create_preset(c, u, "Calm", None)?.id;
            let chat = conv::create_chat(c, u, mira, Some("Harbor at night"))?.chat_id;
            let set = |scope, key: &str, value: Value| {
                settings::set(c, u, scope, key, Some(&value), 0).unwrap();
            };
            set(SettingScope::Chat(chat), "persona", json!(pirate));
            set(SettingScope::Chat(chat), "preset", json!(preset));
            set(SettingScope::Chat(chat), "connection", json!(7));
            set(SettingScope::Chat(chat), "note", json!("stay calm"));
            set(SettingScope::Character(mira), "lorebooks", json!([lore]));
            set(SettingScope::Preset(preset), "temperature", json!(0.5));
            set(SettingScope::User, "lorebooks", json!([world_book]));
            set(SettingScope::User, "theme", json!("dark"));
            books::set_link(
                c,
                u,
                lore,
                SettingScope::Chat(chat),
                0,
                books::LinkMode::On,
                Some(3),
            )?;
            let first = say(c, u, chat, "Hello", Some(pirate));
            c.execute(
                "INSERT INTO blobs (hash, size, created_at) VALUES (?1, 2000, 1)",
                params![PHOTO],
            )?;
            c.execute(
                "INSERT INTO attachments (user_id, hash, mime, width, height, size, created_at)
                 VALUES (?1, ?2, 'image/png', 4, 4, 2000, 1)",
                params![u, PHOTO],
            )?;
            c.execute(
                "INSERT INTO message_parts (message_id, swipe_index, idx, kind, content)
                 VALUES (?1, 0, 1, 'image', ?2)",
                params![first, PHOTO],
            )?;
            lore_uses::record(
                c,
                first,
                0,
                &[LoreUse {
                    book: "Harbor".into(),
                    book_id: Some(lore),
                    character_id: Some(mira),
                    memory_id: None,
                    entry: "Pier".into(),
                    entry_id: "0".into(),
                    why: LoreWhy::Keyword,
                    key: Some("pier".into()),
                    via: None,
                }],
                false,
            )?;
            let last = say(c, u, chat, "And again", None);
            memory::save_summary(
                c,
                u,
                chat,
                0,
                &NewSummary {
                    content: "They met at the harbor.",
                    last_message_id: first,
                    source: Source::Generated,
                    connection_id: Some(7),
                    prompt: Some("Sum up"),
                },
            )?;
            // A branch, and an edit that keeps the old text.
            let branch = conv::append(
                c,
                u,
                chat,
                &NewTurn {
                    images: &[],
                    author: AuthorKind::Character,
                    author_id: Some(mira),
                    author_name: "Mira",
                    text: "Another way",
                    parent_id: Some(first),
                    heard_by: &[],
                    extra: None,
                },
            )?
            .message;
            c.execute(
                "INSERT INTO message_versions (message_id, swipe_index, kind, content, replaced_at)
                 VALUES (?1, 0, 'text', 'Older', 5)",
                params![branch.id],
            )?;
            conv::switch_head(c, u, chat, last, false)?;
            for (scope, name) in [
                (SettingScope::Chat(chat), "Scenes"),
                (SettingScope::Character(mira), "Mira's"),
                (SettingScope::Character(other), "Not picked"),
            ] {
                let book = memory_books::create(c, u, name, scope, 2)?.id;
                let range = Range {
                    first,
                    last: branch.id,
                };
                let scene = memory(c, u, book, "They went another way.", &[range]);
                let text = MemoryPatch {
                    content: Some("They took another way.".into()),
                    ..MemoryPatch::default()
                };
                memories::update(c, u, scene, 1, &text)?;
                let arc = NewMemory {
                    content: "A long night.".into(),
                    keywords: vec!["night".into()],
                    tier: 2,
                    made_from: vec![MadeFrom {
                        id: scene,
                        rev: 2,
                        turned_off: true,
                    }],
                    connection_id: Some(7),
                    prompt: Some("Sum up".into()),
                    source: Source::Generated,
                    ..NewMemory::default()
                };
                memories::create(c, u, book, &arc)?;
            }
            let folder = shelves::create(c, u, ShelfKind::Folder, "Trips")?.id;
            let liked = shelves::create(c, u, ShelfKind::Collection, "Liked")?.id;
            let at = [ChatAt {
                id: chat,
                base_rev: 0,
            }];
            let place = shelves::organize(
                c,
                u,
                &at,
                Change::Move {
                    folder_id: Some(folder),
                },
            )?;
            let at = [ChatAt {
                id: chat,
                base_rev: place[0].place_rev,
            }];
            shelves::organize(
                c,
                u,
                &at,
                Change::Collect {
                    collection_id: liked,
                },
            )?;
            let heroes = shelves::create(c, u, ShelfKind::CharacterCollection, "Heroes")?.id;
            let at = [CharacterAt {
                id: mira,
                base_rev: 0,
            }];
            character_shelves::collect(c, u, &at, heroes, true)?;
            character_shelves::set_note(c, u, mira, "Knows the ferry man", 0)?;
            let group_chat = rt_store::groups::create_group_chat(
                c,
                u,
                &[mira, borin],
                None,
                &GroupGreeting::Member {
                    character_id: borin,
                },
            )?
            .chat_id;
            Ok((mira, chat, group_chat, other))
        })
        .await;
    World {
        server,
        mira,
        chat,
        group_chat,
        other,
    }
}

impl World {
    fn pick(&self) -> Pick {
        Pick {
            characters: vec![self.mira],
            chats: vec![],
            character_chats: true,
        }
    }

    fn one_chat(&self) -> Pick {
        Pick {
            chats: vec![self.chat],
            ..Pick::default()
        }
    }
}

/// The records with every row id replaced by the uid it stands for, so two
/// servers' records can be compared.
fn neutral(r: &Records) -> Value {
    let mut uids: HashMap<(&str, i64), &str> = HashMap::new();
    for t in &r.tags {
        uids.insert(("tag", t.meta.id), &t.meta.uid);
    }
    for c in &r.characters {
        uids.insert(("character", c.meta.id), &c.meta.uid);
        for v in &c.versions {
            uids.insert(("version", v.id), &v.uid);
        }
    }
    for g in &r.groups {
        uids.insert(("group", g.meta.id), &g.meta.uid);
    }
    for b in &r.lorebooks {
        uids.insert(("lorebook", b.meta.id), &b.meta.uid);
    }
    for p in &r.personas {
        uids.insert(("persona", p.meta.id), &p.meta.uid);
    }
    for p in &r.presets {
        uids.insert(("preset", p.meta.id), &p.meta.uid);
    }
    for f in &r.folders {
        uids.insert(("folder", f.meta.id), &f.meta.uid);
    }
    for c in &r.collections {
        uids.insert(("collection", c.meta.id), &c.meta.uid);
    }
    for c in &r.character_collections {
        uids.insert(("collected", c.meta.id), &c.meta.uid);
    }
    for c in &r.chats {
        uids.insert(("chat", c.meta.id), &c.meta.uid);
        for m in &c.messages {
            uids.insert(("message", m.id), &m.uid);
        }
    }
    for m in r.memory_books.iter().flat_map(|b| &b.memories) {
        uids.insert(("memory", m.meta.id), &m.meta.uid);
    }
    let mut v = serde_json::to_value(r).unwrap();
    walk(&mut v, &uids);
    v
}

fn walk(v: &mut Value, uids: &HashMap<(&str, i64), &str>) {
    fn swap(v: &mut Value, kind: &str, uids: &HashMap<(&str, i64), &str>) {
        match v {
            Value::Array(items) => items.iter_mut().for_each(|i| swap(i, kind, uids)),
            Value::Number(n) => {
                let id = n.as_i64().unwrap();
                let uid = uids.get(&(kind, id));
                *v = json!(uid.unwrap_or_else(|| panic!("{kind} {id} is not in the copy")));
            }
            _ => {}
        }
    }
    match v {
        Value::Array(items) => items.iter_mut().for_each(|i| walk(i, uids)),
        Value::Object(map) => {
            if map.len() == 2 && map.contains_key("id") && map.contains_key("rev") {
                swap(&mut map["id"], "memory", uids);
                return;
            }
            map.remove("id");
            let is_version = map.contains_key("spec");
            let key = map.get("key").and_then(Value::as_str).map(str::to_string);
            if let Some(scope) = map.get("scope").cloned() {
                let kind = scope["kind"].as_str().unwrap();
                let id = scope["id"].as_i64().unwrap();
                map.insert("scope".into(), json!([kind, uids[&(kind, id)]]));
            }
            for (name, v) in map.iter_mut() {
                let kind = match name.as_str() {
                    "tags" if v[0].is_number() => "tag",
                    "current_version" | "version" => "version",
                    "parent" if is_version => "version",
                    "parent" | "head" | "joined" | "left" | "first" | "last" => "message",
                    "author" | "character" | "present" | "heard_by" => "character",
                    "group" => "group",
                    "chat" => "chat",
                    "folder" => "folder",
                    "collections" if v[0].is_number() => "collection",
                    "collected" => "collected",
                    "lorebook" => "lorebook",
                    "lorebooks" if v[0].is_number() => "lorebook",
                    "persona" => "persona",
                    "preset" => "preset",
                    "value" => match key.as_deref() {
                        Some(k @ ("persona" | "preset")) => k,
                        Some("lorebooks") => "lorebook",
                        Some("group_greeting") => {
                            swap(&mut v["character_id"], "character", uids);
                            continue;
                        }
                        _ => continue,
                    },
                    "extra" | "entries" => {
                        if let Some(text) = v.as_str() {
                            let mut inner: Value = serde_json::from_str(text).unwrap();
                            for (field, kind) in [
                                ("persona_id", "persona"),
                                ("book_id", "lorebook"),
                                ("character_id", "character"),
                            ] {
                                let items = match &mut inner {
                                    Value::Array(items) => items.iter_mut().collect(),
                                    one => vec![one],
                                };
                                for item in items {
                                    if let Some(id) = item.get_mut(field) {
                                        swap(id, kind, uids);
                                    }
                                }
                            }
                            *v = inner;
                        }
                        continue;
                    }
                    _ => {
                        walk(v, uids);
                        continue;
                    }
                };
                swap(v, kind, uids);
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn both_sides_hold_the_same_records() {
    let a = world().await;
    // Older than the copy, so a date that is not taken along shows.
    a.server
        .w(|c, _| {
            for table in ["chat_folders", "chat_collections", "character_collections"] {
                c.execute(&format!("UPDATE {table} SET created_at = 1600000000"), [])?;
            }
            Ok(())
        })
        .await;
    let b = Server::new().await;
    // Different row ids on the other side.
    b.w(|c, u| {
        for name in ["One", "Two", "Three"] {
            let id = character(c, u, name, None);
            conv::create_chat(c, u, id, None)?;
        }
        Ok(())
    })
    .await;

    let sent = a.server.send(a.pick()).await;
    let r = &sent.1;
    assert_eq!(r.characters.len(), 2, "the group chat brings Borin");
    assert_eq!(r.chats.len(), 2);
    assert_eq!(r.tags.len(), 2);
    assert_eq!(r.lorebooks.len(), 2, "the character's and the default one");
    assert_eq!(r.personas.len(), 2);
    assert_eq!(r.presets.len(), 1);
    assert_eq!(r.folders.len() + r.collections.len(), 2);
    assert_eq!(r.character_collections.len(), 1);
    assert_eq!(r.characters[0].collected.len(), 1);
    assert!(r.characters[0].note.is_some());
    assert_eq!(r.attachments.len(), 1);
    assert_eq!(r.chats[0].memory.len(), 1);
    assert_eq!(r.memory_books.len(), 2, "not the unpicked character's");
    assert_eq!(r.memory_books[0].memories.len(), 2);
    assert_eq!(r.memory_books[0].memories[0].versions.len(), 2);
    assert_eq!(sent.2.len(), 2);
    assert!(matches!(
        r.characters[0].versions[0].v2_companion,
        Some(Raw::Hex(_))
    ));
    // A connection is never named.
    let text = serde_json::to_string(r).unwrap();
    assert!(!text.contains("connection"), "{text}");

    let report = b.receive(sent.clone()).await.unwrap();
    assert_eq!(report.characters, 2);
    assert_eq!(report.chats, 2);
    assert_eq!(
        report.existing + report.different + report.missing_images,
        0
    );

    let mira = b.by_uid(r.characters[0].meta.uid.clone()).await;
    assert_ne!(mira, r.characters[0].meta.id);
    let back = b
        .send(Pick {
            characters: vec![mira],
            chats: vec![],
            character_chats: true,
        })
        .await;
    assert_eq!(neutral(&sent.1), neutral(&back.1));
    assert_eq!(sent.2, back.2);
}

#[tokio::test]
async fn a_copied_record_knows_where_it_came_from() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let chat = &sent.1.chats[0];
    let here = b.by_uid(chat.meta.uid.clone()).await;
    let origin = b
        .w(move |c, _| copy::origin(c, "chat", here))
        .await
        .unwrap();
    assert_eq!(
        origin,
        (
            chat.meta.uid.clone(),
            Some(sent.0),
            Some(chat.meta.rev),
            Some(chat.meta.rev)
        )
    );
}

#[tokio::test]
async fn copying_again_adds_nothing() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.pick()).await;
    b.receive(sent.clone()).await.unwrap();
    let again = a.server.send(a.pick()).await;
    assert_eq!(sent.1, again.1, "the ids stay the same");
    let user = b.user;
    let records = again.1.clone();
    let new = b
        .store
        .read(move |c| copy::has_new(c, user, &records))
        .await
        .unwrap();
    assert!(!new);

    let mut before = Vec::new();
    let tables = [
        "characters",
        "card_versions",
        "chats",
        "messages",
        "message_parts",
        "message_versions",
        "memory_entries",
        "lorebooks",
        "personas",
        "presets",
        "tags",
        "settings",
        "lorebook_links",
        "chat_folders",
        "chat_collections",
        "character_collections",
        "character_collection_items",
        "character_notes",
        "copied_records",
    ];
    for t in tables {
        before.push(b.count(t).await);
    }
    let report = b.receive(again).await.unwrap();
    assert_eq!(
        report,
        Report {
            existing: 4,
            ..Report::default()
        }
    );
    for (t, n) in tables.iter().zip(before) {
        assert_eq!(b.count(t).await, n, "{t}");
    }
}

#[tokio::test]
async fn new_messages_continue_the_copied_chat() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let here = b.by_uid(sent.1.chats[0].meta.uid.clone()).await;

    let chat = a.chat;
    a.server
        .w(move |c, u| {
            say(c, u, chat, "Three", None);
            say(c, u, chat, "Four", None);
            Ok(())
        })
        .await;
    let more = a.server.send(a.one_chat()).await;
    let rev = more.1.chats[0].meta.rev;
    let report = b.receive(more).await.unwrap();
    assert_eq!((report.messages, report.extended, report.chats), (2, 1, 0));
    assert_eq!(b.head(here).await.1, "Four");
    let origin = b
        .w(move |c, _| copy::origin(c, "chat", here))
        .await
        .unwrap();
    assert_eq!(origin.2, Some(rev));

    // Written on both sides: the chat here stays where it is, and the new
    // message is another branch.
    b.w(move |c, u| Ok(say(c, u, here, "Mine", None))).await;
    a.server
        .w(move |c, u| Ok(say(c, u, chat, "Theirs", None)))
        .await;
    let report = b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert_eq!(report.messages, 1);
    assert_eq!(b.head(here).await.1, "Mine");
    let origin = b
        .w(move |c, _| copy::origin(c, "chat", here))
        .await
        .unwrap();
    assert_eq!(origin.2, Some(rev), "changed here, so it is not in step");
}

#[tokio::test]
async fn nothing_here_is_overwritten() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let here = b.by_uid(sent.1.chats[0].meta.uid.clone()).await;
    let mira = b.by_uid(sent.1.characters[0].meta.uid.clone()).await;
    let (last, _) = b.head(here).await;
    b.w(move |c, u| {
        conv::rename(c, u, here, "My name", conv::chat_rev(c, u, here)?)?;
        Ok(())
    })
    .await;
    // The other side edits the message, the card and the summary.
    let (chat, from_mira) = (a.chat, a.mira);
    a.server
        .w(move |c, u| {
            let head: i64 = c.query_row(
                "SELECT head_message_id FROM chats WHERE id = ?1",
                params![chat],
                |r| r.get(0),
            )?;
            let rev = conv::message(c, u, head)?.rev;
            conv::edit(
                c,
                u,
                head,
                rev,
                &Edit {
                    text: Some("Changed there".into()),
                    ..Edit::default()
                },
            )?;
            version(c, u, "Mira III", None, Some(from_mira));
            Ok(())
        })
        .await;
    let report = b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert_eq!(report.versions, 1);
    assert_eq!(report.different, 2, "the message and the character");
    assert_eq!(b.head(here).await, (last, "And again".to_string()));
    let (title, name) = b
        .w(move |c, _| {
            Ok((
                c.query_row(
                    "SELECT title FROM chats WHERE id = ?1",
                    params![here],
                    |r| r.get::<_, String>(0),
                )?,
                library::current_version(c, mira)?.unwrap().name,
            ))
        })
        .await;
    assert_eq!((title.as_str(), name.as_str()), ("My name", "Mira II"));
}

/// Filed on the sending side after the copy: nothing here uses the new
/// folder, tag or collection, so none is made.
#[tokio::test]
async fn no_empty_folders_on_a_second_copy() {
    let a = world().await;
    let b = Server::new().await;
    b.receive(a.server.send(a.pick()).await).await.unwrap();
    let mira = a.mira;
    let group_chat = a.group_chat;
    a.server
        .w(move |c, u| {
            let folder = shelves::create(c, u, ShelfKind::Folder, "Later")?.id;
            let at = [ChatAt {
                id: group_chat,
                base_rev: 0,
            }];
            let to = Some(folder);
            shelves::organize(c, u, &at, Change::Move { folder_id: to })?;
            let later = shelves::create(c, u, ShelfKind::CharacterCollection, "Later")?.id;
            let at = [CharacterAt {
                id: mira,
                base_rev: 1,
            }];
            character_shelves::collect(c, u, &at, later, true)?;
            Ok(())
        })
        .await;
    b.receive(a.server.send(a.pick()).await).await.unwrap();
    assert_eq!(b.count("chat_folders").await, 1);
    assert_eq!(b.count("character_collections").await, 1);
}

#[tokio::test]
async fn trash_and_purge() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let here = b.by_uid(sent.1.chats[0].meta.uid.clone()).await;
    b.w(move |c, u| {
        let rev = conv::chat_rev(c, u, here)?;
        trash::delete(c, u, Kind::Chat, here, rev)
    })
    .await;
    // In the trash: it stays there, untouched.
    let report = b.receive(sent.clone()).await.unwrap();
    assert_eq!((report.in_trash, report.chats), (1, 0));
    // Deleted for good: copying brings it back, under a uid that was freed.
    b.w(move |c, u| trash::purge(c, u, Kind::Chat, here)).await;
    let left: i64 = b
        .w(|c, _| {
            Ok(c.query_row(
                "SELECT count(*) FROM copied_records WHERE kind IN ('chat', 'message', 'memory')",
                [],
                |r| r.get(0),
            )?)
        })
        .await;
    assert_eq!(left, 2, "the memories in Mira's own book stay");
    let report = b.receive(sent).await.unwrap();
    assert_eq!(report.chats, 1);
}

#[tokio::test]
async fn tag_rules_here_decide() {
    let a = world().await;
    let b = Server::new().await;
    let adventure = b
        .w(|c, u| {
            let adventure = library::ensure_tag(c, u, "adventure", false, None, None)?;
            let fantasy = library::ensure_tag(c, u, "Fantasy", false, None, None)?;
            tag_rules::merge(c, u, &[fantasy], adventure)?;
            Ok(adventure)
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let mira = b.by_uid(sent.1.characters[0].meta.uid.clone()).await;
    let tags: Vec<i64> = b
        .w(move |c, _| {
            Ok(
                c.prepare("SELECT tag_id FROM character_tags WHERE character_id = ?1")?
                    .query_map(params![mira], |r| r.get(0))?
                    .collect::<Result<_, _>>()?,
            )
        })
        .await;
    assert_eq!(tags, vec![adventure]);
}

#[tokio::test]
async fn defaults_here_are_kept() {
    let a = world().await;
    let b = Server::new().await;
    let mine = b
        .w(|c, u| {
            Ok(personas::create(
                c,
                u,
                &Patch {
                    name: Some("Me".into()),
                    ..Patch::default()
                },
            )?
            .id)
        })
        .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    let (default, books): (i64, Option<Value>) = b
        .w(|c, u| {
            Ok((
                c.query_row("SELECT id FROM personas WHERE is_default = 1", [], |r| {
                    r.get(0)
                })?,
                settings::value(c, u, SettingScope::User, "lorebooks")?,
            ))
        })
        .await;
    assert_eq!(default, mine);
    // Nothing was set here, so the lorebook used everywhere is taken over.
    assert_eq!(books.unwrap().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn only_the_owners_records_can_be_picked() {
    let a = world().await;
    let bob = a
        .server
        .w(|c, _| Ok(users::create(c, "bob", None, Role::User)?.unwrap().id))
        .await;
    let (one, all) = (a.one_chat(), a.pick());
    for pick in [one, all, Pick::default()] {
        let err = a
            .server
            .store
            .read(move |c| copy::plan(c, bob, &pick))
            .await
            .unwrap_err();
        assert!(matches!(err, StoreError::Invalid(_)), "{err}");
    }
}

#[tokio::test]
async fn a_reply_being_written_waits_for_the_next_copy() {
    let a = world().await;
    let chat = a.chat;
    let id = a
        .server
        .w(move |c, u| {
            let id = say(c, u, chat, "Half", None);
            c.execute(
                "UPDATE messages SET status = 'streaming' WHERE id = ?1",
                params![id],
            )?;
            Ok(id)
        })
        .await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    assert!(sent.1.chats[0].messages.iter().all(|m| m.id != id));
    b.receive(sent.clone()).await.unwrap();
    let here = b.by_uid(sent.1.chats[0].meta.uid.clone()).await;
    assert_eq!(b.head(here).await.1, "And again");
    a.server
        .w(move |c, _| {
            c.execute(
                "UPDATE messages SET status = 'complete', rev = rev + 1 WHERE id = ?1",
                params![id],
            )?;
            Ok(())
        })
        .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert_eq!(b.head(here).await.1, "Half");
}

#[tokio::test]
async fn memory_books_follow_the_rules_of_a_copy() {
    let a = world().await;
    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    let books = sent.1.memory_books.clone();
    b.receive(sent).await.unwrap();
    let scenes = b.by_uid(books[0].meta.uid.clone()).await;
    let arc = b.by_uid(books[0].memories[1].meta.uid.clone()).await;
    let scene = b.by_uid(books[0].memories[0].meta.uid.clone()).await;
    let first = b
        .w(move |c, u| {
            let made = memories::memory(c, u, arc)?.made_from;
            assert_eq!(
                made,
                [MadeFrom {
                    id: scene,
                    rev: 2,
                    turned_off: true
                }]
            );
            // A text from before the copy can be brought back.
            let m = memories::restore(c, u, scene, 1, 2)?;
            assert_eq!(m.content, "They went another way.");
            Ok(m.ranges)
        })
        .await;
    assert_eq!(first.len(), 1);

    // Copying again adds the new memory and leaves the changed one.
    let chat = a.chat;
    a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let m = memory_books::full(c, u, book)?.memories[1].id;
            let text = MemoryPatch {
                content: Some("Changed there.".into()),
                ..MemoryPatch::default()
            };
            memories::update(c, u, m, 1, &text)?;
            memory(c, u, book, "New there.", &[]);
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    b.receive(sent.clone()).await.unwrap();
    let texts = b
        .w(move |c, u| {
            let all = memory_books::full(c, u, scenes)?.memories;
            Ok(all.into_iter().map(|m| m.content).collect::<Vec<_>>())
        })
        .await;
    assert_eq!(
        texts,
        ["They went another way.", "A long night.", "New there."]
    );

    // One in the trash here stays there, and gets nothing.
    b.w(move |c, u| trash::delete(c, u, Kind::MemoryBook, scenes, 1))
        .await;
    let before = b.count("memory_entries").await;
    a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            memory(c, u, book, "Later.", &[]);
            Ok(())
        })
        .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert_eq!(b.count("memory_entries").await, before);
    assert_eq!(b.count("memory_books").await, 2);
}

#[tokio::test]
async fn a_copied_version_stays_out_of_date() {
    let a = world().await;
    let scene = a.server.send(a.one_chat()).await.1.memory_books[0].memories[0]
        .meta
        .id;
    a.server
        .w(move |c, _| {
            c.execute(
                "UPDATE memory_entry_versions SET stale = 1 WHERE entry_id = ?1 AND rev = 1",
                [scene],
            )?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.memory_books[0].memories[0].meta.uid.clone();

    let b = Server::new().await;
    b.receive(sent).await.unwrap();
    let here = b.by_uid(uid).await;
    let back = b
        .w(move |c, u| {
            let rev = memories::memory(c, u, here)?.rev;
            memories::restore(c, u, here, 1, rev)
        })
        .await;
    assert!(back.stale);
}

/// The reply has messages after it, so it goes along half written.
#[tokio::test]
async fn a_copy_made_while_a_covered_reply_is_written_is_marked() {
    for text in ["More", ""] {
        let a = world().await;
        let chat = a.chat;
        a.server
            .w(move |c, u| {
                let turn = NewTurn {
                    images: &[],
                    author: AuthorKind::Character,
                    author_id: None,
                    author_name: "Mira",
                    text: "Reply.",
                    parent_id: None,
                    heard_by: &[],
                    extra: None,
                };
                let reply = conv::append(c, u, chat, &turn)?.message.id;
                let last = say(c, u, chat, "Afterwards", None);
                let rev = memory::summary(c, u, chat)?.unwrap().rev;
                let n = NewSummary {
                    content: "Sum.",
                    last_message_id: last,
                    source: Source::Manual,
                    connection_id: None,
                    prompt: None,
                };
                memory::save_summary(c, u, chat, rev, &n)?;
                let book = memory_books::create(c, u, "Scenes", SettingScope::Chat(chat), 0)?.id;
                let range = Range {
                    first: reply,
                    last: reply,
                };
                memory(c, u, book, "Told.", &[range]);
                let new = NewConnection {
                    name: "Test",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:1",
                    caps: &json!({}),
                };
                let job = Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::Swipe,
                    target: Some(reply),
                    connection_id: connections::create(c, u, &new)?.id,
                    request: json!({}),
                    priority: 0,
                    revise: None,
                    owner: gens::OWNER_CHAT.into(),
                    label: String::new(),
                    detail: Value::Null,
                };
                let job = gens::enqueue(c, u, &job)?.id;
                gens::start(c, job, None, None)?;
                gens::flush(c, job, text)
            })
            .await;
        let b = Server::new().await;
        b.receive(a.server.send(a.one_chat()).await).await.unwrap();
        let stale = b
            .w(|c, _| {
                Ok(["Sum.", "Told."].map(|text| {
                    let sql = "SELECT stale FROM memory_entries WHERE content = ?1";
                    c.query_row(sql, [text], |r| r.get::<_, bool>(0)).unwrap()
                }))
            })
            .await;
        assert_eq!(stale, [!text.is_empty(); 2], "{text:?}");
    }
}

/// The other server knows which alternate reply failed, and indexes the good
/// one (#1290).
#[tokio::test]
async fn a_failed_alternate_reply_is_known_on_the_other_server() {
    let a = world().await;
    let chat = a.chat;
    let good = "A good reply.";
    a.server
        .w(move |c, u| {
            let reply = c.query_row(
                "INSERT INTO messages (chat_id, parent_id, author_kind, author_name, created_at)
                 SELECT id, head_message_id, 'character', 'Mira', 1 FROM chats WHERE id = ?1
                 RETURNING id",
                [chat],
                |r| r.get(0),
            )?;
            c.execute(
                "INSERT INTO message_parts VALUES (?1, 0, 0, 'text', ?2)",
                params![reply, good],
            )?;
            let new = NewConnection {
                name: "Test",
                kind: "koboldcpp",
                base_url: "http://127.0.0.1:1",
                caps: &json!({}),
            };
            let job = Enqueue {
                chat_id: Some(chat),
                kind: GenKind::Swipe,
                target: Some(reply),
                connection_id: connections::create(c, u, &new)?.id,
                request: json!({}),
                priority: 0,
                revise: None,
                owner: gens::OWNER_CHAT.into(),
                label: String::new(),
                detail: Value::Null,
            };
            let job = gens::enqueue(c, u, &job)?.id;
            gens::start(c, job, None, None)?;
            gens::finish(c, job, gens::End::Error, "half a reply", None)
        })
        .await;
    let texts = |c: &Transaction<'_>, u: i64| {
        let mut out: Vec<String> = rt_store::search::unembedded(c, &[u], "m", 1000)
            .unwrap()
            .into_iter()
            .map(|t| t.text)
            .collect();
        out.sort();
        out
    };
    let b = Server::new().await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    let there = b.w(move |c, u| Ok(texts(c, u))).await;
    assert!(there.iter().any(|t| t == good), "{there:?}");
    assert!(!there.iter().any(|t| t == "half a reply"), "{there:?}");
}

#[tokio::test]
async fn a_copied_summary_version_stays_out_of_date() {
    let a = world().await;
    let id = a.server.send(a.one_chat()).await.1.chats[0].memory[0]
        .meta
        .id;
    a.server
        .w(move |c, _| {
            c.execute(
                "UPDATE memory_entry_versions SET stale = 1 WHERE entry_id = ?1 AND rev = 1",
                [id],
            )?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.chats[0].memory[0].meta.uid.clone();

    let b = Server::new().await;
    b.receive(sent).await.unwrap();
    let here = b.by_uid(uid).await;
    let (before, after) = b
        .w(move |c, u| {
            let chat = c.query_row(
                "SELECT chat_id FROM memory_entries WHERE id = ?1",
                [here],
                |r| r.get(0),
            )?;
            let s = memory::summary(c, u, chat)?.unwrap();
            let back = memory::restore_summary(c, u, chat, 1, s.rev)?;
            Ok((s.stale, back.stale))
        })
        .await;
    assert!(!before && after);
}

/// Messages deleted before a text was saved stay noted on the other server:
/// a group member who missed them must not be told there either (#1063).
#[tokio::test]
async fn what_a_text_tells_of_deleted_messages_goes_along() {
    let a = world().await;
    let chat = a.chat;
    a.server
        .w(move |c, u| {
            let kept = say(c, u, chat, "Kept", None);
            let gone = say(c, u, chat, "Gone", None);
            let rev = memory::summary(c, u, chat)?.unwrap().rev;
            let n = NewSummary {
                content: "Sum.",
                last_message_id: gone,
                source: Source::Manual,
                connection_id: None,
                prompt: None,
            };
            let rev = memory::save_summary(c, u, chat, rev, &n)?.rev;
            let at = c.query_row("SELECT rev FROM messages WHERE id = ?1", [gone], |r| {
                r.get(0)
            })?;
            conv::delete_messages(c, u, chat, &[(gone, at)])?;
            let s = memory::save_summary(c, u, chat, rev, &n)?;
            assert_eq!(s.last_message_id, kept);
            let told = Told {
                chat_id: chat,
                range: Range {
                    first: gone,
                    last: gone,
                },
                source: false,
                apart: false,
            };
            assert_eq!(s.tells_of, [told]);
            let book = memory_books::create(c, u, "Scenes", SettingScope::Chat(chat), 0)?.id;
            let new = NewMemory {
                content: "Told.".into(),
                ranges: vec![Range {
                    first: kept,
                    last: kept,
                }],
                tells_of: vec![told],
                ..NewMemory::default()
            };
            memories::create(c, u, book, &new).map(|_| ())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;

    let b = Server::new().await;
    b.receive(sent).await.unwrap();
    b.w(|c, u| {
        let told = with_text(c, u, "Told.");
        let chat = told.chat_id.unwrap();
        let s = memory::summary(c, u, chat)?.unwrap();
        let versions = memory::summary_versions(c, u, chat)?;
        assert_eq!(versions[0].tells_of, s.tells_of);
        assert!(versions[1].tells_of.is_empty());
        for list in [&s.tells_of, &told.tells_of] {
            let ids = memory::told_ids(c, chat, list)?;
            assert_eq!(ids.len(), 1);
            let (text, deleted): (String, bool) = c.query_row(
                "SELECT p.content, m.deleted_at IS NOT NULL
                 FROM messages m JOIN message_parts p ON p.message_id = m.id WHERE m.id = ?1",
                [ids[0]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!((text.as_str(), deleted), ("Gone", true));
        }
        Ok(())
    })
    .await;
}

/// What a memory and its versions, oldest first, keep from a World Info entry.
async fn st_entries(s: &Server, id: i64) -> Vec<Value> {
    s.w(move |c, _| {
        let mut st = c.prepare(
            "SELECT extra -> '$.st_entry' FROM memory_entries WHERE id = ?1
             UNION ALL
             SELECT * FROM (SELECT extra -> '$.st_entry' FROM memory_entry_versions
                 WHERE entry_id = ?1 ORDER BY rev)",
        )?;
        let rows = st.query_map(params![id], |r| r.get::<_, Option<String>>(0))?;
        Ok(rows
            .map(|t| {
                t.unwrap()
                    .map_or(Value::Null, |t| serde_json::from_str(&t).unwrap())
            })
            .collect())
    })
    .await
}

#[tokio::test]
async fn an_imported_memory_keeps_the_rest_of_its_entry() {
    let a = world().await;
    let scene = a.server.send(a.one_chat()).await.1.memory_books[0].memories[0]
        .meta
        .id;
    let entry = |n: i64| json!({ "keysecondary": ["ash"], "probability": n, "delay": 0.1 });
    let (now, first) = (entry(40), entry(60));
    let (n, f) = (now.clone(), first.clone());
    a.server
        .w(move |c, _| {
            // Beside what a memory has there of its own.
            c.execute(
                "UPDATE memory_entries SET extra = json_object('tells_of', json_array(),
                    'st_entry', json(?2)) WHERE id = ?1",
                params![scene, n.to_string()],
            )?;
            c.execute(
                "UPDATE memory_entry_versions SET extra = json_object('st_entry', json(?2))
                 WHERE entry_id = ?1 AND rev = 1",
                params![scene, f.to_string()],
            )?;
            Ok(())
        })
        .await;

    let b = Server::new().await;
    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.memory_books[0].memories[0].meta.uid.clone();
    b.receive(sent.clone()).await.unwrap();
    let here = b.by_uid(uid).await;
    let all = [now.clone(), first, Value::Null];
    assert_eq!(st_entries(&a.server, scene).await, all);
    assert_eq!(st_entries(&b, here).await, all);

    // It stays through a change here.
    b.w(move |c, u| {
        let m = memories::memory(c, u, here)?;
        let text = MemoryPatch {
            content: Some("Changed here.".into()),
            ..MemoryPatch::default()
        };
        memories::update(c, u, here, m.rev, &text)
    })
    .await;
    assert_eq!(st_entries(&b, here).await[0], now);

    // A copy from an older server has none.
    let old = serde_json::to_value(&sent.1).unwrap();
    let old = old.to_string().replace("\"st_entry\"", "\"unknown\"");
    let c = Server::new().await;
    c.receive((sent.0, serde_json::from_str(&old).unwrap(), sent.2))
        .await
        .unwrap();
    let there = c
        .by_uid(sent.1.memory_books[0].memories[0].meta.uid.clone())
        .await;
    assert_eq!(
        st_entries(&c, there).await,
        [Value::Null, Value::Null, Value::Null]
    );
}

#[tokio::test]
async fn a_topic_stays_one_and_knows_what_it_read() {
    let a = world().await;
    let b = Server::new().await;
    let chat = a.chat;
    a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let scene = memory(c, u, book, "The ferry left.", &[]);
            let last = say(c, u, chat, "Off it goes.", None);
            let told = |first, last| memory::Told {
                chat_id: chat,
                range: Range { first, last },
                source: false,
                apart: false,
            };
            let new = NewMemory {
                title: "The ferry".into(),
                content: "It left.".into(),
                tells_of: vec![told(last, last)],
                ..NewMemory::default()
            };
            let read = vec![MadeFrom {
                id: scene,
                rev: 1,
                turned_off: false,
            }];
            memory::topic::create(c, u, book, read, new)?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let mut old = sent.1.clone();
    let books = old.memory_books.clone();
    b.receive(sent).await.unwrap();
    let topic = b.by_uid(books[0].memories[3].meta.uid.clone()).await;
    let scene = b.by_uid(books[0].memories[2].meta.uid.clone()).await;
    b.w(move |c, u| {
        let m = memories::memory(c, u, topic)?;
        assert_eq!(m.kind, memories::MemoryKind::Topic);
        assert_eq!(m.made_from[0].id, scene);
        let text = |id: i64| -> rt_store::Result<String> {
            Ok(c.query_row(
                "SELECT content FROM message_parts WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )?)
        };
        let told = m.tells_of[0];
        assert_eq!(
            (m.tells_of.len(), text(told.range.last)?),
            (1, "Off it goes.".into())
        );
        assert_eq!(memories::versions(c, u, topic)?[0].tells_of, m.tells_of);
        let new = memory::topic::unread(c, u, chat, m.book_id, &m.made_from)?;
        assert!(new.iter().all(|m| m.id != scene), "read before the copy");
        Ok(())
    })
    .await;
    // From a server that knew one kind only.
    let mut json = serde_json::to_value(&old.memory_books[0].memories[0]).unwrap();
    json.as_object_mut().unwrap().remove("kind");
    old.memory_books[0].memories[0] = serde_json::from_value(json).unwrap();
    assert_eq!(old.memory_books, books);
}

/// It says where a source that was deleted for good belonged (#1255).
#[tokio::test]
async fn what_a_memory_tells_of_apart_stays_so_in_the_copy() {
    let a = world().await;
    let b = Server::new().await;
    let chat = a.chat;
    a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let last = say(c, u, chat, "Off it goes.", None);
            let new = NewMemory {
                content: "The whole day.".into(),
                tells_of: vec![memory::Told {
                    chat_id: chat,
                    range: Range { first: last, last },
                    source: false,
                    apart: true,
                }],
                ..NewMemory::default()
            };
            memories::create(c, u, book, &new)?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.memory_books[0]
        .memories
        .iter()
        .find(|m| m.now.content == "The whole day.")
        .unwrap()
        .meta
        .uid
        .clone();
    b.receive(sent).await.unwrap();
    let id = b.by_uid(uid).await;
    b.w(move |c, u| {
        assert!(memories::memory(c, u, id)?.tells_of[0].apart);
        Ok(())
    })
    .await;
}

/// The other server has no way to a source in the trash (#1260).
#[tokio::test]
async fn an_early_copy_there_leaves_an_arc_behind_whose_source_was_in_the_trash_here() {
    let a = world().await;
    let b = Server::new().await;
    let chat = a.chat;
    a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let [one, _, last] = ["Early.", "Later.", "Last."].map(|t| say(c, u, chat, t, None));
            let early = Range {
                first: one,
                last: one,
            };
            let first = memory(c, u, book, "Scene early.", &[early]);
            let all = NewMemory {
                content: "Scene all.".into(),
                tells_of: vec![memory::Told {
                    chat_id: chat,
                    range: Range { first: one, last },
                    source: false,
                    apart: false,
                }],
                ..NewMemory::default()
            };
            let all = memories::create(c, u, book, &all)?.id;
            let source = |id| MadeFrom {
                id,
                rev: 1,
                turned_off: false,
            };
            let read = memory::combine::Read {
                sources: &[source(first), source(all)],
                covers: Some((chat, vec![early])),
                told: &[],
                at: i64::MAX,
                changed: false,
            };
            let new = NewMemory {
                content: "Arc.".into(),
                ..NewMemory::default()
            };
            memory::combine::create(c, u, book, &read, new)?;
            edit(c, u, "Arc.", "Arc, edited.");
            delete(c, u, "Scene all.");
            Ok(())
        })
        .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    b.w(move |c, u| {
        let (there, one): (i64, i64) = c.query_row(
            "SELECT m.chat_id, m.id FROM messages m JOIN message_parts p ON p.message_id = m.id
             WHERE p.content = 'Early.'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let arc = with_text(c, u, "Arc, edited.");
        for restored in [false, true] {
            if restored {
                let old = memories::versions(c, u, arc.id)?.last().unwrap().rev;
                memories::restore(c, u, arc.id, old, arc.rev)?;
            }
            let copy = conv::duplicate(c, u, there, Some(one))?.chat_id;
            let count = |sql: &str| c.query_row(sql, [copy], |r| r.get::<_, i64>(0));
            let after = count(
                "SELECT count(*) FROM messages m JOIN message_parts p ON p.message_id = m.id
                 WHERE m.chat_id = ?1 AND p.content IN ('Later.', 'Last.')",
            )?;
            assert_eq!(after, 0, "restored: {restored}");
            let arcs = count(
                "SELECT count(*) FROM memory_entries e JOIN memory_books b ON b.id = e.book_id
                 WHERE b.scope_kind = 'chat' AND b.scope_id = ?1 AND e.content LIKE 'Arc%'",
            )?;
            assert_eq!(arcs, 0, "restored: {restored}");
        }
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn an_item_goes_along_with_its_character_and_messages() {
    let a = world().await;
    let b = Server::new().await;
    let (chat, mira) = (a.chat, a.mira);
    let last = a
        .server
        .w(move |c, u| {
            let last = say(c, u, chat, "I cannot swim.", None);
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let new = NewMemory {
                kind: memories::MemoryKind::Fact,
                content: "cannot swim".into(),
                character_id: Some(mira),
                tells_of: vec![memory::Told {
                    chat_id: chat,
                    range: Range { first: last, last },
                    source: true,
                    apart: false,
                }],
                ..NewMemory::default()
            };
            let m = memory::item::create(c, u, book, new)?;
            let at = memories::MessageRef {
                chat_id: chat,
                message_id: last,
            };
            memory::item::end(c, u, (m.id, m.rev), at.into())?;
            c.execute(
                "UPDATE messages SET status = 'streaming' WHERE id = ?1",
                params![last],
            )?;
            Ok(last)
        })
        .await;
    let items = |r: &Records| {
        let all = r.memory_books.iter().flat_map(|b| &b.memories);
        all.filter(|m| m.kind.is_item())
            .cloned()
            .collect::<Vec<_>>()
    };
    let sent = a.server.send(a.one_chat()).await;
    assert!(items(&sent.1).is_empty(), "it waits for its message");
    b.receive(sent).await.unwrap();
    a.server
        .w(move |c, _| {
            c.execute(
                "UPDATE messages SET status = 'complete' WHERE id = ?1",
                params![last],
            )?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let item = items(&sent.1).remove(0);
    let end = item.ended[0].message_id;
    let at = sent.1.chats[0].messages.iter().position(|m| m.id == end);
    let at = at.unwrap();
    let who = sent
        .1
        .characters
        .iter()
        .find(|c| Some(c.meta.id) == item.character);
    let who = who.unwrap().meta.uid.clone();
    b.receive(sent).await.unwrap();
    let (id, who) = (b.by_uid(item.meta.uid).await, b.by_uid(who).await);
    b.w(move |c, u| {
        let m = memories::memory(c, u, id)?;
        assert_eq!(m.character_id, Some(who));
        let from = m.learned_from.unwrap();
        let text: String = c.query_row(
            "SELECT content FROM message_parts WHERE message_id = ?1",
            [from.message_id],
            |r| r.get(0),
        )?;
        assert_eq!(text, "I cannot swim.");
        let ended = &m.ended[0];
        assert_eq!(ended.chat_id, from.chat_id);
        let before: i64 = c.query_row(
            "SELECT count(*) FROM messages WHERE chat_id = ?1 AND id < ?2",
            [ended.chat_id, ended.message_id],
            |r| r.get(0),
        )?;
        assert_eq!((before, m.enabled), (at as i64, true));
        Ok(())
    })
    .await;

    // In her own book, without the chat it ended in: off, or it would count.
    a.server
        .w(move |c, u| {
            let book = &memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0];
            let patch = memory_books::BookPatch {
                scope: Some(SettingScope::Character(mira)),
                ..memory_books::BookPatch::default()
            };
            memory_books::update(c, u, book.id, book.rev, &patch)?;
            Ok(())
        })
        .await;
    let alone = Pick {
        characters: vec![mira],
        ..Pick::default()
    };
    let sent = a.server.send(alone).await;
    let item = items(&sent.1).remove(0);
    assert_eq!((item.enabled, item.ended.len()), (false, 0));
}

#[tokio::test]
async fn a_memory_goes_along_with_the_messages_it_covers() {
    let a = world().await;
    let (chat, mira) = (a.chat, a.mira);
    let half = a
        .server
        .w(move |c, u| {
            let half = say(c, u, chat, "Half", None);
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let range = Range {
                first: half,
                last: half,
            };
            memory(c, u, book, "Still being written.", &[range]);
            c.execute(
                "UPDATE messages SET status = 'streaming' WHERE id = ?1",
                params![half],
            )?;
            Ok(half)
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    assert_eq!(sent.1.memory_books[0].memories.len(), 2, "it waits");
    a.server
        .w(move |c, _| {
            c.execute(
                "UPDATE messages SET status = 'complete' WHERE id = ?1",
                params![half],
            )?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    assert_eq!(sent.1.memory_books[0].memories.len(), 3);

    // Without the chat her book comes along, covering nothing.
    let alone = Pick {
        characters: vec![mira],
        ..Pick::default()
    };
    let sent = a.server.send(alone).await;
    assert!(sent.1.chats.is_empty());
    assert_eq!(sent.1.memory_books.len(), 1);
    let m = &sent.1.memory_books[0].memories[0];
    assert_eq!((m.now.chat, m.now.ranges.len()), (None, 0));
    let b = Server::new().await;
    b.receive(sent).await.unwrap();
    assert_eq!(b.count("memory_entries").await, 2);
}

#[tokio::test]
async fn a_damaged_copy_adds_nothing() {
    let a = world().await;
    let (from, good, images) = a.server.send(a.pick()).await;
    let b = Server::new().await;
    type Break = fn(&mut Records);
    let breaks: [(&str, Break); 21] = [
        ("a parent that is not there", |r| {
            r.chats[0].messages[1].parent = Some(999_999);
        }),
        ("a parent from another chat", |r| {
            let other = r.chats[1].messages[0].id;
            r.chats[0].messages.reverse();
            r.chats[0].messages[0].parent = Some(other);
        }),
        ("a message twice", |r| {
            let again = r.chats[0].messages[0].clone();
            r.chats[1].messages.push(again);
        }),
        ("a bad uid", |r| r.chats[0].meta.uid = "x".into()),
        ("a uid of another kind", |r| {
            r.chats[0].meta.uid = r.characters[0].meta.uid.clone();
        }),
        ("a card that is not one", |r| {
            r.characters[0].versions[0].card = Raw::Text("[]".into());
        }),
        ("half a byte", |r| {
            r.characters[0].versions[0].card = Raw::Hex("7".into());
        }),
        ("no versions", |r| r.characters[1].versions.clear()),
        ("a link that runs code", |r| {
            r.characters[0].source.as_mut().unwrap().url = "javascript:alert(1)".into();
        }),
        ("a page as an image", |r| {
            r.attachments[0].mime = "text/html".into();
        }),
        ("an unknown status", |r| {
            r.chats[0].messages[0].status = "odd".into();
        }),
        ("a revision that cannot go up", |r| {
            r.chats[0].meta.rev = i64::MAX;
        }),
        ("a setting name that is not one", |r| {
            r.settings[0].key = "Not A Key".into();
        }),
        ("a memory without text", |r| {
            r.memory_books[0].memories[0].now.content = " ".into();
        }),
        ("a memory with imported data that is no entry", |r| {
            r.memory_books[0].memories[0].now.st_entry = Some(json!("x"));
        }),
        ("a memory over two branches", |r| {
            let messages = &r.chats[0].messages;
            let range = Range {
                first: messages[2].id,
                last: messages[3].id,
            };
            r.memory_books[0].memories[0].now.ranges = vec![range];
        }),
        ("a memory of another chat's messages", |r| {
            r.memory_books[0].memories[0].now.chat = Some(r.chats[1].meta.id);
        }),
        ("a memory with a later version than itself", |r| {
            r.memory_books[0].memories[0].versions[0].rev = 99;
        }),
        ("a memory with one version twice", |r| {
            let again = r.memory_books[0].memories[0].versions[0].clone();
            r.memory_books[0].memories[0].versions.push(again);
        }),
        ("a memory book in a preset", |r| {
            r.memory_books[0].scope = copy::Scope::Preset(r.presets[0].meta.id);
        }),
        ("a memory among the summaries", |r| {
            r.chats[0].memory[0].kind = "memory".into();
        }),
    ];
    for (what, damage) in breaks {
        let mut records = good.clone();
        damage(&mut records);
        let err = b
            .receive((from.clone(), records, images.clone()))
            .await
            .expect_err(what);
        assert!(
            matches!(&err, StoreError::Invalid(m) if m.contains("damaged")),
            "{what}: {err}"
        );
        for t in [
            "characters",
            "chats",
            "messages",
            "tags",
            "copied_records",
            "memory_books",
        ] {
            assert_eq!(b.count(t).await, 0, "{what}: {t}");
        }
    }
    b.receive((from, good, images)).await.unwrap();
}

#[tokio::test]
async fn an_image_that_did_not_come_is_left_out() {
    let a = world().await;
    let b = Server::new().await;
    let (from, records, mut images) = a.server.send(a.one_chat()).await;
    images.remove(FACE);
    // Someone else's image here, by the same hash, is not handed over.
    b.w(|c, _| {
        c.execute(
            "INSERT INTO blobs (hash, size, created_at) VALUES (?1, 1, 1)",
            params![FACE],
        )?;
        Ok(())
    })
    .await;
    let mira = records.characters[0].meta.uid.clone();
    let report = b.receive((from, records, images)).await.unwrap();
    assert_eq!(report.missing_images, 1);
    let mira = b.by_uid(mira).await;
    let image = b
        .w(move |c, _| Ok(library::current_version(c, mira)?.unwrap().image_hash))
        .await;
    assert_eq!(image, None);
}

#[tokio::test]
async fn size_counts_what_goes_along() {
    let a = world().await;
    let (user, pick) = (a.server.user, a.pick());
    let size = a
        .server
        .store
        .read(move |c| Ok(copy::plan(c, user, &pick)?.size))
        .await
        .unwrap();
    assert_eq!((size.characters, size.chats, size.images), (2, 2, 2));
    assert!(size.messages >= 5);
    assert!(size.bytes > 3000);
    let (other, group) = (a.other, a.group_chat);
    let small = a
        .server
        .store
        .read(move |c| {
            Ok((
                copy::plan(
                    c,
                    user,
                    &Pick {
                        characters: vec![other],
                        ..Pick::default()
                    },
                )?
                .size,
                copy::plan(
                    c,
                    user,
                    &Pick {
                        chats: vec![group],
                        ..Pick::default()
                    },
                )?
                .size,
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        (small.0.characters, small.0.chats, small.0.images),
        (1, 0, 0)
    );
    assert_eq!((small.1.characters, small.1.chats), (2, 1));
}

/// A fact is copied, then changed at home, then the chat is copied again.
#[tokio::test]
async fn copying_again_does_not_leave_the_old_fact_beside_the_new() {
    let a = world().await;
    let b = Server::new().await;
    let (chat, mira) = (a.chat, a.mira);
    let (id, rev) = a
        .server
        .w(move |c, u| {
            let at = say(c, u, chat, "I cannot swim.", None);
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let new = NewMemory {
                kind: memories::MemoryKind::Fact,
                content: "cannot swim".into(),
                character_id: Some(mira),
                tells_of: vec![memory::Told {
                    chat_id: chat,
                    range: Range {
                        first: at,
                        last: at,
                    },
                    source: true,
                    apart: false,
                }],
                ..NewMemory::default()
            };
            let m = memory::item::create(c, u, book, new)?;
            Ok((m.id, m.rev))
        })
        .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    a.server
        .w(move |c, u| {
            let at = say(c, u, chat, "I learned to swim.", None);
            let r = memory::item::Rewrite {
                content: "swims well".into(),
                tells_of: vec![memory::Told {
                    chat_id: chat,
                    range: Range {
                        first: at,
                        last: at,
                    },
                    source: true,
                    apart: false,
                }],
                connection_id: None,
                prompt: None,
                changed: false,
            };
            let end = memories::MessageRef {
                chat_id: chat,
                message_id: at,
            };
            memory::item::replace(c, u, (id, rev), end.into(), r)?;
            Ok(())
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let (cu, mu) = {
        let r = &sent.1;
        let of = |id: i64| {
            r.characters
                .iter()
                .find(|c| c.meta.id == id)
                .unwrap()
                .meta
                .uid
                .clone()
        };
        (r.chats[0].meta.uid.clone(), of(mira))
    };
    b.receive(sent).await.unwrap();
    let texts = |chat: i64, who: i64| {
        move |c: &Transaction<'_>, u: i64| {
            let end = c.query_row(
                "SELECT head_message_id FROM chats WHERE id = ?1",
                [chat],
                |r| r.get(0),
            )?;
            let all = memory::books_for_prompt(c, u, chat, Some(who), false, end)?;
            let all = all.into_iter().filter(|f| f.memory.kind.is_item());
            Ok(all.map(|f| f.memory.content).collect::<Vec<_>>())
        }
    };
    assert_eq!(
        a.server.w(texts(chat, mira)).await,
        ["swims well"],
        "sender"
    );
    let (c2, m2) = (b.by_uid(cu).await, b.by_uid(mu).await);
    assert_eq!(b.w(texts(c2, m2)).await, ["swims well"], "receiver");
    // Once more changes nothing, and what a person took back stays so.
    let fact = |c: &Transaction<'_>, u: i64| -> rt_store::Result<memories::Memory> {
        let id = c.query_row(
            "SELECT id FROM memory_entries WHERE content = 'cannot swim'",
            [],
            |r| r.get(0),
        )?;
        memories::memory(c, u, id)
    };
    let before = b.w(fact).await;
    assert_eq!(before.ended.len(), 1);
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert_eq!(b.w(fact).await, before);
    b.w(move |c, u| {
        let patch = memories::MemoryPatch {
            ended: Some(Vec::new()),
            ..memories::MemoryPatch::default()
        };
        memories::update(c, u, before.id, before.rev, &patch)?;
        Ok(())
    })
    .await;
    b.receive(a.server.send(a.one_chat()).await).await.unwrap();
    assert!(b.w(fact).await.ended.is_empty(), "taken back here");
}

/// A fact made here is changed on the other server, and the chat comes back.
#[tokio::test]
async fn a_fact_changed_on_the_other_server_ends_here_too() {
    let a = world().await;
    let b = Server::new().await;
    let (chat, mira) = (a.chat, a.mira);
    let id = a
        .server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let new = NewMemory {
                kind: memories::MemoryKind::Fact,
                content: "cannot swim".into(),
                character_id: Some(mira),
                ..NewMemory::default()
            };
            Ok(memory::item::create(c, u, book, new)?.id)
        })
        .await;
    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.chats[0].meta.uid.clone();
    b.receive(sent).await.unwrap();
    let there = b.by_uid(uid).await;
    b.w(move |c, u| {
        let missed = say(c, u, there, "I took lessons.", None);
        let at = say(c, u, there, "I learned to swim.", None);
        let old: (i64, i64) = c.query_row(
            "SELECT id, rev FROM memory_entries WHERE content = 'cannot swim'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        // The model did not say which of the two it was.
        let at = memories::End {
            chat_id: there,
            message_id: at,
            read: vec![missed],
        };
        memory::item::end(c, u, old, at)?;
        Ok(())
    })
    .await;
    let back = Pick {
        chats: vec![there],
        ..Pick::default()
    };
    a.server.receive(b.send(back).await).await.unwrap();
    a.server
        .w(move |c, u| {
            let m = memories::memory(c, u, id)?;
            assert_eq!((m.ended.len(), m.ended[0].chat_id), (1, chat));
            let text = |id: i64| -> rusqlite::Result<String> {
                c.query_row(
                    "SELECT content FROM message_parts WHERE message_id = ?1",
                    [id],
                    |r| r.get(0),
                )
            };
            assert_eq!(text(m.ended[0].message_id)?, "I learned to swim.");
            assert_eq!(m.ended[0].read.len(), 1);
            assert_eq!(text(m.ended[0].read[0])?, "I took lessons.");
            Ok(())
        })
        .await;
}

#[tokio::test]
async fn trackers_go_along_with_the_states_of_the_messages() {
    use rt_store::trackers::{self, Seen};
    let a = world().await;
    let b = Server::new().await;
    let chat = a.chat;
    let field = |name: &str| rt_core::tracker::Field {
        id: 0,
        name: name.into(),
        kind: rt_core::tracker::FieldKind::Text,
        min: None,
        max: None,
        fields: Vec::new(),
    };
    let values = |id: &str, v: &str| -> serde_json::Map<String, Value> {
        [(id.to_string(), json!(v))].into_iter().collect()
    };
    let (tracker, off) = {
        let (place, mood) = (field("Place"), field("Mood"));
        a.server
            .w(move |c, u| {
                let t = trackers::create(c, u, "Scene", vec![place])?;
                trackers::turn(c, u, chat, t.id, true, 0)?;
                trackers::edit(c, u, chat, t.id, None, &values("1", "a lake"))?;
                // Not used in this chat, so it is nobody's business.
                let off = trackers::create(c, u, "Moods", vec![mood])?;
                Ok((t.id, off.id))
            })
            .await
    };
    let sent = a.server.send(a.one_chat()).await;
    assert_eq!(sent.1.trackers.len(), 1);
    assert_ne!(tracker, off);
    let uids = (
        sent.1.trackers[0].meta.uid.clone(),
        sent.1.chats[0].meta.uid.clone(),
    );
    b.receive(sent.clone()).await.unwrap();
    let (here, chat_b) = (b.by_uid(uids.0).await, b.by_uid(uids.1).await);
    let state = b
        .w(move |c, u| Ok(trackers::of_chat(c, u, chat_b)?.remove(0)))
        .await;
    assert!(state.on);
    let state = state.state.unwrap();
    assert_eq!(state.values["1"], "a lake");
    assert!(state.edited);

    // A second copy keeps what was changed here and adds the new message's.
    let seen = Seen {
        id: state.id,
        rev: state.rev,
    };
    b.w(move |c, u| trackers::edit(c, u, chat_b, here, Some(seen), &values("1", "a hill")))
        .await;
    b.receive(sent.clone()).await.unwrap();
    assert_eq!(b.count("trackers").await, 1);
    let now = b
        .w(move |c, u| Ok(trackers::of_chat(c, u, chat_b)?.remove(0).state.unwrap()))
        .await;
    assert_eq!(now.values["1"], "a hill");

    // What no server of ours would send is refused as a whole.
    let c = Server::new().await;
    for damage in [
        (|r: &mut Records| r.trackers[0].fields[0].name = String::new()) as fn(&mut Records),
        |r| r.trackers[0].last_field = 0,
        |r| r.trackers[0].last_field = i64::MAX,
        |r| r.trackers[0].name = "x".repeat(500),
        |r| r.chats[0].tracker_states[0].tracker = 999,
        |r| r.chats[0].tracker_states[0].message = 999,
    ] {
        let mut bad = sent.clone();
        damage(&mut bad.1);
        assert!(c.receive(bad).await.is_err());
        assert_eq!(c.count("trackers").await, 0);
    }
}

#[tokio::test]
async fn a_character_dropped_from_a_tracker_is_known_in_the_copy_too() {
    read_again_in_a_copy(json!({"Ash": null}), json!({})).await;
}

#[tokio::test]
async fn a_number_changed_by_hand_is_known_in_the_copy_after_an_answer_changed_it() {
    let now = json!({"5": {"Ash": {"1": 6}}});
    read_again_in_a_copy(json!({"Ash": {"Health": 6}}), now).await;
}

/// Ash was added by hand with Health 7, and the message is read with this
/// answer, which leaves `now`. Reading it again starts from the 7 here and in
/// a copy on another server.
async fn read_again_in_a_copy(answer: Value, now: Value) {
    use rt_core::tracker::{Values, templates};
    use rt_store::trackers::{self, Seen, TrackerJob};
    /// What the model gets when it reads the newest message again.
    fn again(c: &Connection, u: i64, chat: i64) -> rt_store::Result<trackers::Plan> {
        Ok(trackers::plan(c, u, chat, None, true, None)?.unwrap())
    }
    let a = world().await;
    let b = Server::new().await;
    let chat = a.chat;
    let from = a
        .server
        .w(move |c, u| {
            let stats = templates().into_iter().find(|t| t.key == "stats").unwrap();
            let t = trackers::create(c, u, "stats", stats.fields)?.id;
            trackers::turn(c, u, chat, t, true, 0)?;
            let connection = connections::create(
                c,
                u,
                &connections::NewConnection {
                    name: "k",
                    kind: "koboldcpp",
                    base_url: "http://127.0.0.1:9/",
                    caps: &json!({}),
                },
            )?
            .id;
            let edit = |values: Value| {
                let s = trackers::of_chat(c, u, chat).unwrap().remove(0).state;
                let seen = s.map(|s| Seen {
                    id: s.id,
                    rev: s.rev,
                });
                let values: &Values = values.as_object().unwrap();
                trackers::edit(c, u, chat, t, seen, values).unwrap();
            };
            edit(json!({"5": {"Ash": {"1": 7}}}));
            let plan = again(c, u, chat)?;
            let job = TrackerJob {
                message_id: plan.message_id,
                swipe_index: Some(plan.swipe_index),
                read: plan.read,
                trackers: plan.trackers,
                cast: plan.cast,
                then: plan.then,
                again: false,
                left: 0,
                auto: false,
                cut: false,
                failed: None,
            };
            let g = gens::enqueue(
                c,
                u,
                &Enqueue {
                    chat_id: Some(chat),
                    kind: GenKind::Text,
                    target: None,
                    connection_id: connection,
                    request: json!({}),
                    priority: gens::BACKGROUND_PRIORITY,
                    revise: None,
                    owner: gens::OWNER_TRACKER.into(),
                    label: job.names(),
                    detail: job.to_detail(),
                },
            )?;
            gens::start(c, g.id, None, None)?;
            let answer = json!({"stats": {"Characters": answer}}).to_string();
            gens::finish(c, g.id, gens::End::Done, &answer, None)?;
            let state = trackers::of_chat(c, u, chat)?.remove(0).state.unwrap();
            assert_eq!(json!(state.values), now);
            Ok(again(c, u, chat)?.trackers.remove(0).values)
        })
        .await;
    assert_eq!(json!(from), json!({"5": {"Ash": {"1": 7}}}));

    let sent = a.server.send(a.one_chat()).await;
    let uid = sent.1.chats[0].meta.uid.clone();
    b.receive(sent).await.unwrap();
    let there = b.by_uid(uid).await;
    let copied = b
        .w(move |c, u| Ok(again(c, u, there)?.trackers.remove(0).values))
        .await;
    assert_eq!(copied, from);
}

/// Combines memories of the chat's first book into one that says `text`.
fn combine(c: &Connection, user: i64, chat: i64, ids: &[i64], text: &str) -> i64 {
    let book = memory_books::in_scope(c, user, SettingScope::Chat(chat)).unwrap()[0].id;
    let source = |&id: &i64| MadeFrom {
        id,
        rev: memories::memory(c, user, id).unwrap().rev,
        turned_off: false,
    };
    let read = memory::combine::Read {
        sources: &ids.iter().map(source).collect::<Vec<_>>(),
        covers: None,
        told: &[],
        at: 0,
        changed: false,
    };
    let new = NewMemory {
        content: text.into(),
        ..NewMemory::default()
    };
    let made = memory::combine::create(c, user, book, &read, new);
    made.unwrap().id
}

/// The memory outside the trash with this text.
fn with_text(c: &Connection, user: i64, text: &str) -> memories::Memory {
    let id = c
        .query_row(
            "SELECT id FROM memory_entries WHERE content = ?1 AND deleted_at IS NULL",
            [text],
            |r| r.get(0),
        )
        .unwrap();
    memories::memory(c, user, id).unwrap()
}

/// A chat with two scenes that is on two servers.
struct Twice {
    a: World,
    b: Server,
    /// The chat on `b`.
    there: i64,
    scenes: [i64; 2],
}

impl Twice {
    async fn new() -> Twice {
        let a = world().await;
        let b = Server::new().await;
        let chat = a.chat;
        let scenes = a
            .server
            .w(move |c, u| {
                let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
                Ok(["Scene 1.", "Scene 2."].map(|t| memory(c, u, book, t, &[])))
            })
            .await;
        let sent = a.server.send(a.one_chat()).await;
        let uid = sent.1.chats[0].meta.uid.clone();
        b.receive(sent).await.unwrap();
        let there = b.by_uid(uid).await;
        Twice {
            a,
            b,
            there,
            scenes,
        }
    }

    async fn again(&self) {
        let sent = self.a.server.send(self.a.one_chat()).await;
        self.b.receive(sent).await.unwrap();
    }

    async fn back(&self) {
        let pick = Pick {
            chats: vec![self.there],
            ..Pick::default()
        };
        let sent = self.b.send(pick).await;
        self.a.server.receive(sent).await.unwrap();
    }

    /// The scenes and arcs in a prompt of the sender.
    async fn here(&self) -> Vec<String> {
        in_prompt(&self.a.server, self.a.chat).await
    }

    async fn there(&self) -> Vec<String> {
        in_prompt(&self.b, self.there).await
    }
}

async fn in_prompt(s: &Server, chat: i64) -> Vec<String> {
    s.w(move |c, u| {
        let all = memory::books_for_prompt(c, u, chat, None, false, None)?;
        let mut all: Vec<_> = all.into_iter().map(|f| f.memory.content).collect();
        all.retain(|t| t.starts_with("Scene") || t.starts_with("Arc"));
        all.sort();
        Ok(all)
    })
    .await
}

fn switch(c: &Connection, user: i64, text: &str, on: bool) {
    let m = with_text(c, user, text);
    let patch = MemoryPatch {
        enabled: Some(on),
        ..MemoryPatch::default()
    };
    memories::update(c, user, m.id, m.rev, &patch).unwrap();
}

fn edit(c: &Connection, user: i64, text: &str, new: &str) {
    let m = with_text(c, user, text);
    let patch = MemoryPatch {
        content: Some(new.into()),
        ..MemoryPatch::default()
    };
    memories::update(c, user, m.id, m.rev, &patch).unwrap();
}

/// Moves it to the trash and gives its id.
fn delete(c: &Connection, user: i64, text: &str) -> i64 {
    let m = with_text(c, user, text);
    trash::delete(c, user, Kind::Memory, m.id, m.rev).unwrap();
    m.id
}

fn undo(c: &Connection, user: i64, text: &str) {
    let m = with_text(c, user, text);
    memory::combine::undo(c, user, m.id, m.rev).unwrap();
}

#[tokio::test]
async fn an_arc_takes_the_place_of_scenes_that_were_copied_before() {
    let t = Twice::new().await;
    let (chat, scenes) = (t.a.chat, t.scenes);
    t.a.server
        .w(move |c, u| Ok(combine(c, u, chat, &scenes, "Arc.")))
        .await;
    t.again().await;
    assert_eq!(t.here().await, ["Arc."]);
    assert_eq!(t.there().await, ["Arc."]);

    // Once more changes nothing.
    let state = |c: &Transaction<'_>, u: i64| {
        Ok(["Scene 1.", "Scene 2.", "Arc."].map(|t| with_text(c, u, t)))
    };
    let before = t.b.w(state).await;
    t.again().await;
    assert_eq!(t.b.w(state).await, before);

    // One more arc on top of it, with a scene that is new there.
    t.a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
            let third = memory(c, u, book, "Scene 3.", &[]);
            let arc = with_text(c, u, "Arc.").id;
            Ok(combine(c, u, chat, &[arc, third], "Arc of arcs."))
        })
        .await;
    t.again().await;
    assert_eq!(t.there().await, ["Arc of arcs."]);

    // Undoing them there, from the top.
    t.b.w(|c, u| {
        undo(c, u, "Arc of arcs.");
        Ok(())
    })
    .await;
    assert_eq!(t.there().await, ["Arc.", "Scene 3."]);
    t.b.w(|c, u| {
        undo(c, u, "Arc.");
        Ok(())
    })
    .await;
    assert_eq!(t.there().await, ["Scene 1.", "Scene 2.", "Scene 3."]);
    // They stay undone.
    t.again().await;
    assert_eq!(t.there().await, ["Scene 1.", "Scene 2.", "Scene 3."]);
}

#[tokio::test]
async fn an_arc_does_not_stand_beside_a_scene_that_was_changed_there() {
    // Edited there, moved in the order, turned off, deleted.
    type Change = fn(&Connection, i64);
    let changes: [(&str, Change, &[&str]); 5] = [
        (
            "edited",
            |c, u| edit(c, u, "Scene 1.", "Scene 1, my way."),
            &["Scene 1, my way.", "Scene 2.", "Scene 3."],
        ),
        (
            "moved",
            |c, u| {
                let m = with_text(c, u, "Scene 1.");
                let patch = MemoryPatch {
                    order: Some(7),
                    ..MemoryPatch::default()
                };
                memories::update(c, u, m.id, m.rev, &patch).unwrap();
            },
            &["Scene 1.", "Scene 2.", "Scene 3."],
        ),
        (
            "in another book",
            |c, u| {
                let m = with_text(c, u, "Scene 1.");
                let at = memory_books::book(c, u, m.book_id).unwrap().scope;
                let book = memory_books::create(c, u, "Other", at, 0).unwrap().id;
                let patch = MemoryPatch {
                    book_id: Some(book),
                    ..MemoryPatch::default()
                };
                memories::update(c, u, m.id, m.rev, &patch).unwrap();
            },
            &["Scene 1.", "Scene 2.", "Scene 3."],
        ),
        (
            "turned off",
            |c, u| switch(c, u, "Scene 1.", false),
            &["Scene 2.", "Scene 3."],
        ),
        (
            "deleted",
            |c, u| {
                delete(c, u, "Scene 1.");
            },
            &["Scene 2.", "Scene 3."],
        ),
    ];
    for (what, change, left) in changes {
        let t = Twice::new().await;
        t.b.w(move |c, u| {
            change(c, u);
            Ok(())
        })
        .await;
        let (chat, [one, two]) = (t.a.chat, t.scenes);
        // The third scene is new there and comes turned off, for the arc.
        t.a.server
            .w(move |c, u| {
                let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
                let third = memory(c, u, book, "Scene 3.", &[]);
                Ok(combine(c, u, chat, &[one, two, third], "Arc."))
            })
            .await;
        for _ in 0..2 {
            t.again().await;
            assert_eq!(t.there().await, left, "{what}");
        }
        // The arc is there, and taking it away leaves them as they are.
        t.b.w(|c, u| {
            assert!(!with_text(c, u, "Arc.").enabled);
            undo(c, u, "Arc.");
            Ok(())
        })
        .await;
        assert_eq!(t.there().await, left, "{what}, undone");
    }
}

/// The scenes went to another book with the arc, but stay where they are on
/// the server that has them already.
#[tokio::test]
async fn an_arc_in_another_book_than_the_scenes_there_arrives_off() {
    let t = Twice::new().await;
    let (chat, scenes) = (t.a.chat, t.scenes);
    t.a.server
        .w(move |c, u| {
            let arc = combine(c, u, chat, &scenes, "Arc.");
            let other = memory_books::create(c, u, "Other", SettingScope::Chat(chat), 0)?.id;
            let patch = MemoryPatch {
                book_id: Some(other),
                ..MemoryPatch::default()
            };
            let rev = memories::memory(c, u, arc)?.rev;
            memories::update(c, u, arc, rev, &patch)
        })
        .await;
    t.again().await;
    assert_eq!(t.here().await, ["Arc."]);
    assert_eq!(t.there().await, ["Scene 1.", "Scene 2."]);
}

#[tokio::test]
async fn arcs_of_arcs_that_arrive_together() {
    for changed in [false, true] {
        let t = Twice::new().await;
        let (chat, scenes) = (t.a.chat, t.scenes);
        t.a.server
            .w(move |c, u| {
                let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
                let arc = combine(c, u, chat, &scenes, "Arc 1.");
                let new = ["Scene 3.", "Scene 4."].map(|t| memory(c, u, book, t, &[]));
                let other = combine(c, u, chat, &new, "Arc 2.");
                Ok(combine(c, u, chat, &[arc, other], "Arc of arcs."))
            })
            .await;
        if changed {
            t.b.w(|c, u| {
                switch(c, u, "Scene 1.", false);
                switch(c, u, "Scene 1.", true);
                Ok(())
            })
            .await;
        }
        t.again().await;
        if changed {
            // Only the arc over the changed scene gives way.
            assert_eq!(t.there().await, ["Arc 2.", "Scene 1.", "Scene 2."]);
            t.b.w(|c, u| {
                undo(c, u, "Arc of arcs.");
                Ok(())
            })
            .await;
            assert_eq!(t.there().await, ["Arc 2.", "Scene 1.", "Scene 2."]);
        } else {
            assert_eq!(t.there().await, ["Arc of arcs."]);
            t.b.w(|c, u| {
                undo(c, u, "Arc of arcs.");
                undo(c, u, "Arc 1.");
                Ok(())
            })
            .await;
            assert_eq!(t.there().await, ["Arc 2.", "Scene 1.", "Scene 2."]);
        }
    }
}

/// Scenes made here are combined on the other server, and the chat comes
/// back.
#[tokio::test]
async fn an_arc_made_on_the_other_server_replaces_the_scenes_here() {
    for changed in [false, true] {
        let t = Twice::new().await;
        let there = t.there;
        t.b.w(move |c, u| {
            let ids = ["Scene 1.", "Scene 2."].map(|t| with_text(c, u, t).id);
            Ok(combine(c, u, there, &ids, "Arc."))
        })
        .await;
        if changed {
            t.a.server
                .w(|c, u| {
                    switch(c, u, "Scene 1.", false);
                    Ok(())
                })
                .await;
            t.back().await;
            assert_eq!(t.here().await, ["Scene 2."]);
            continue;
        }
        t.back().await;
        assert_eq!(t.here().await, ["Arc."]);

        // One made here from that arc goes there, and one made there comes
        // back, over arcs that both have.
        let chat = t.a.chat;
        t.a.server
            .w(move |c, u| {
                let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
                let ids = [
                    with_text(c, u, "Arc.").id,
                    memory(c, u, book, "Scene 3.", &[]),
                ];
                Ok(combine(c, u, chat, &ids, "Arc 2."))
            })
            .await;
        t.again().await;
        assert_eq!(t.there().await, ["Arc 2."]);
        t.b.w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Chat(there))?[0].id;
            let ids = [
                with_text(c, u, "Arc 2.").id,
                memory(c, u, book, "Scene 4.", &[]),
            ];
            Ok(combine(c, u, there, &ids, "Arc 3."))
        })
        .await;
        t.back().await;
        assert_eq!(t.here().await, ["Arc 3."]);
        t.a.server
            .w(|c, u| {
                undo(c, u, "Arc 3.");
                undo(c, u, "Arc 2.");
                undo(c, u, "Arc.");
                Ok(())
            })
            .await;
        let all = ["Scene 1.", "Scene 2.", "Scene 3.", "Scene 4."];
        assert_eq!(t.here().await, all);
    }
}

#[tokio::test]
async fn an_arc_replaces_a_scene_that_was_deleted_at_the_sender() {
    for for_good in [false, true] {
        let t = Twice::new().await;
        let (chat, scenes) = (t.a.chat, t.scenes);
        t.a.server
            .w(move |c, u| {
                combine(c, u, chat, &scenes, "Arc.");
                let id = delete(c, u, "Scene 1.");
                if for_good {
                    trash::purge(c, u, Kind::Memory, id)?;
                }
                Ok(())
            })
            .await;
        t.again().await;
        assert_eq!(t.there().await, ["Arc."], "for good: {for_good}");
        t.b.w(|c, u| {
            undo(c, u, "Arc.");
            Ok(())
        })
        .await;
        assert_eq!(t.there().await, ["Scene 1.", "Scene 2."]);
    }
}

/// The person removed what the first arc tells of, so it was held back. One
/// made from it at the sender would bring that back.
#[tokio::test]
async fn an_arc_over_one_that_was_held_back_is_held_back_too() {
    for deleted in [false, true] {
        let t = Twice::new().await;
        t.b.w(move |c, u| {
            for scene in ["Scene 1.", "Scene 2."] {
                if deleted {
                    delete(c, u, scene);
                } else {
                    switch(c, u, scene, false);
                }
            }
            Ok(())
        })
        .await;
        let (chat, scenes) = (t.a.chat, t.scenes);
        t.a.server
            .w(move |c, u| Ok(combine(c, u, chat, &scenes, "Arc.")))
            .await;
        t.again().await;
        assert!(t.there().await.is_empty());
        t.a.server
            .w(move |c, u| {
                let book = memory_books::in_scope(c, u, SettingScope::Chat(chat))?[0].id;
                let third = memory(c, u, book, "Scene 3.", &[]);
                let arc = with_text(c, u, "Arc.").id;
                Ok(combine(c, u, chat, &[arc, third], "Arc 2."))
            })
            .await;
        t.again().await;
        assert_eq!(t.there().await, ["Scene 3."], "deleted: {deleted}");
    }
}

/// Scenes about one chat in a character's book, which comes along with
/// another chat of theirs. The arc has no messages to stand for there.
#[tokio::test]
async fn an_arc_without_its_messages_leaves_the_scenes_on() {
    let t = Twice::new().await;
    let (chat, mira) = (t.a.chat, t.a.mira);
    let second =
        t.a.server
            .w(move |c, u| {
                let second = conv::create_chat(c, u, mira, Some("Second"))?.chat_id;
                let book = memory_books::in_scope(c, u, SettingScope::Character(mira))?[0].id;
                for n in ["one", "two"] {
                    let at = say(c, u, chat, n, None);
                    let range = Range {
                        first: at,
                        last: at,
                    };
                    memory(c, u, book, &format!("Her {n}."), &[range]);
                }
                Ok(second)
            })
            .await;
    t.again().await;
    t.a.server
        .w(move |c, u| {
            let book = memory_books::in_scope(c, u, SettingScope::Character(mira))?[0].id;
            let from = ["Her one.", "Her two."].map(|t| with_text(c, u, t));
            let read = memory::combine::Read {
                sources: &from.each_ref().map(|m| MadeFrom {
                    id: m.id,
                    rev: m.rev,
                    turned_off: false,
                }),
                covers: Some((chat, from.iter().flat_map(|m| m.ranges.clone()).collect())),
                told: &[],
                at: i64::MAX,
                changed: false,
            };
            let new = NewMemory {
                content: "Her arc.".into(),
                ..NewMemory::default()
            };
            assert_eq!(
                memory::combine::create(c, u, book, &read, new)?.chat_id,
                Some(chat)
            );
            Ok(())
        })
        .await;
    let pick = Pick {
        chats: vec![second],
        ..Pick::default()
    };
    let sent = t.a.server.send(pick).await;
    t.b.receive(sent).await.unwrap();
    for _ in 0..2 {
        t.b.w(|c, u| {
            assert!(!with_text(c, u, "Her arc.").enabled);
            for scene in ["Her one.", "Her two."] {
                let m = with_text(c, u, scene);
                assert_eq!((m.enabled, m.ranges.len()), (true, 1), "{scene}");
            }
            Ok(())
        })
        .await;
        t.again().await;
    }
}

/// Only the other server changed the scene, before combining it.
#[tokio::test]
async fn a_scene_edited_on_the_other_server_still_gives_way_here() {
    for edited_here in [false, true] {
        let t = Twice::new().await;
        let there = t.there;
        if edited_here {
            t.a.server
                .w(|c, u| {
                    edit(c, u, "Scene 1.", "Scene 1, my way.");
                    Ok(())
                })
                .await;
        }
        t.b.w(move |c, u| {
            edit(c, u, "Scene 1.", "Scene 1, fixed.");
            let ids = ["Scene 1, fixed.", "Scene 2."].map(|t| with_text(c, u, t).id);
            Ok(combine(c, u, there, &ids, "Arc."))
        })
        .await;
        t.back().await;
        if edited_here {
            assert_eq!(t.here().await, ["Scene 1, my way.", "Scene 2."]);
        } else {
            assert_eq!(t.here().await, ["Arc."]);
        }
    }
}

/// The other server still has the arc that was undone, and it is on.
#[tokio::test]
async fn an_arc_made_again_does_not_stand_beside_the_old_one() {
    let t = Twice::new().await;
    let (chat, scenes) = (t.a.chat, t.scenes);
    t.a.server
        .w(move |c, u| Ok(combine(c, u, chat, &scenes, "Arc.")))
        .await;
    t.again().await;
    t.a.server
        .w(move |c, u| {
            undo(c, u, "Arc.");
            Ok(combine(c, u, chat, &scenes, "Arc, again."))
        })
        .await;
    t.again().await;
    assert_eq!(t.here().await, ["Arc, again."]);
    assert_eq!(t.there().await, ["Arc."]);
}

/// A person turned a scene on again beside its arc, at the sender.
#[tokio::test]
async fn a_scene_that_is_on_beside_its_arc_stays_on() {
    let t = Twice::new().await;
    let (chat, scenes) = (t.a.chat, t.scenes);
    t.a.server
        .w(move |c, u| {
            combine(c, u, chat, &scenes, "Arc.");
            switch(c, u, "Scene 1.", true);
            Ok(())
        })
        .await;
    t.again().await;
    assert_eq!(t.here().await, ["Arc.", "Scene 1."]);
    assert_eq!(t.there().await, ["Arc.", "Scene 1."]);
}

/// Who hears a message (#1155) goes along, and a memory of it does not become
/// public on a server that does not have the message.
#[tokio::test]
async fn who_hears_a_message_goes_along() {
    let a = world().await;
    let (chat, mira) = (a.group_chat, a.mira);
    let borin = a
        .server
        .w(move |c, u| {
            let members = conv::members(c, chat)?;
            let borin = members.iter().find(|m| m.character_id != mira);
            let borin = borin.unwrap().character_id;
            let secret = say(c, u, chat, "The locket opens the crypt.", None);
            let list = Edit {
                heard_by: Some(vec![borin]),
                ..Edit::default()
            };
            conv::edit(c, u, secret, 1, &list)?;
            for who in [mira, borin] {
                let scope = SettingScope::Character(who);
                let book = memory_books::create(c, u, "Notes", scope, 0)?.id;
                let range = Range {
                    first: secret,
                    last: secret,
                };
                memory(c, u, book, "The crypt has a lock.", &[range]);
            }
            Ok(borin)
        })
        .await;
    let notes = |r: &Records| {
        let all = r.memory_books.iter().filter(|b| b.name == "Notes");
        all.map(|b| b.memories[0].enabled).collect::<Vec<_>>()
    };
    let sent = a
        .server
        .send(Pick {
            chats: vec![chat],
            ..Pick::default()
        })
        .await;
    assert!(sent.1.has_private());
    assert_eq!(notes(&sent.1), [true, true]);
    let who = sent.1.characters.iter().find(|c| c.meta.id == borin);
    let who = who.unwrap().meta.uid.clone();
    let there = sent.1.chats[0].meta.uid.clone();
    let b = Server::new().await;
    b.receive(sent).await.unwrap();
    let (who, there) = (b.by_uid(who).await, b.by_uid(there).await);
    let secret = b.head(there).await.0;
    b.w(move |c, u| {
        assert_eq!(conv::message(c, u, secret)?.heard_by, [who]);
        Ok(())
    })
    .await;

    // Without the chat, each has only their own notes.
    let sent = a
        .server
        .send(Pick {
            characters: vec![mira, borin],
            ..Pick::default()
        })
        .await;
    assert!(!sent.1.has_private());
    let own = |who: i64| {
        let mut books = sent.1.memory_books.iter();
        let book = books.find(|b| b.name == "Notes" && b.scope == copy::Scope::Character(who));
        book.unwrap().memories[0].enabled
    };
    assert_eq!((own(mira), own(borin)), (false, true));
}

/// Moves the chat on the other server to the trash and, on the sender,
/// writes a message with a scene about it.
async fn a_new_scene_for_a_chat_in_the_trash() -> Twice {
    let t = Twice::new().await;
    let (chat, there) = (t.a.chat, t.there);
    t.b.w(move |c, u| {
        let rev = conv::chat_rev(c, u, there)?;
        trash::delete(c, u, Kind::Chat, there, rev)
    })
    .await;
    t.a.server.w(move |c, u| Ok(new_scene(c, u, chat))).await;
    t
}

/// A new message, and "Scene 3." that covers it.
fn new_scene(c: &Connection, user: i64, chat: i64) -> i64 {
    let said = say(c, user, chat, "We sailed.", None);
    let book = memory_books::in_scope(c, user, SettingScope::Chat(chat)).unwrap()[0].id;
    let covers = Range {
        first: said,
        last: said,
    };
    memory(c, user, book, "Scene 3.", &[covers])
}

#[tokio::test]
async fn a_chat_in_the_trash_gets_no_memories() {
    let t = a_new_scene_for_a_chat_in_the_trash().await;
    let before = t.b.count("memory_entries").await;
    for _ in 0..2 {
        let sent = t.a.server.send(t.a.one_chat()).await;
        let report = t.b.receive(sent).await.unwrap();
        assert_eq!(
            (report.in_trash, report.messages, report.memories),
            (1, 0, 0)
        );
        assert_eq!(t.b.count("memory_entries").await, before);
    }
}

#[tokio::test]
async fn a_memory_that_waited_for_a_chat_in_the_trash_comes_with_its_messages() {
    let t = a_new_scene_for_a_chat_in_the_trash().await;
    let there = t.there;
    t.again().await;
    t.b.w(move |c, u| trash::restore(c, u, Kind::Chat, there))
        .await;
    let sent = t.a.server.send(t.a.one_chat()).await;
    let report = t.b.receive(sent).await.unwrap();
    assert_eq!((report.messages, report.memories), (1, 1));
    let head = t.b.head(there).await;
    assert_eq!(head.1, "We sailed.");
    let m = t.b.w(|c, u| Ok(with_text(c, u, "Scene 3."))).await;
    let covers = Range {
        first: head.0,
        last: head.0,
    };
    assert_eq!((m.chat_id, m.ranges), (Some(there), vec![covers]));
}

/// The book is about that chat at the sender, so its new memories are too.
#[tokio::test]
async fn a_book_moved_away_from_a_chat_in_the_trash_gets_none_of_its_memories() {
    let t = a_new_scene_for_a_chat_in_the_trash().await;
    let there = t.there;
    t.b.w(move |c, u| {
        let (book, rev, who) = c.query_row(
            "SELECT b.id, b.rev, m.character_id FROM memory_books b
             JOIN chat_members m ON m.chat_id = b.scope_id
             WHERE b.scope_kind = 'chat' AND b.scope_id = ?1",
            [there],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let patch = memory_books::BookPatch {
            scope: Some(SettingScope::Character(who)),
            ..memory_books::BookPatch::default()
        };
        memory_books::update(c, u, book, rev, &patch)
    })
    .await;
    let before = t.b.count("memory_entries").await;
    t.again().await;
    assert_eq!(t.b.count("memory_entries").await, before);
}

#[tokio::test]
async fn a_book_moved_to_a_chat_in_the_trash_gets_no_memories() {
    let t = Twice::new().await;
    let (chat, there) = (t.a.chat, t.there);
    t.b.w(move |c, u| {
        let book = memory_books::in_scope(c, u, SettingScope::Chat(there))?.remove(0);
        let who = c.query_row(
            "SELECT character_id FROM chat_members WHERE chat_id = ?1",
            [there],
            |r| r.get(0),
        )?;
        let other = conv::create_chat(c, u, who, None)?.chat_id;
        let patch = memory_books::BookPatch {
            scope: Some(SettingScope::Chat(other)),
            ..memory_books::BookPatch::default()
        };
        memory_books::update(c, u, book.id, book.rev, &patch)?;
        let rev = conv::chat_rev(c, u, other)?;
        trash::delete(c, u, Kind::Chat, other, rev)
    })
    .await;
    t.a.server.w(move |c, u| Ok(new_scene(c, u, chat))).await;
    let before = t.b.count("memory_entries").await;
    t.again().await;
    assert_eq!(t.b.count("memory_entries").await, before);
}

/// Her book gets the arc, which still knows that it was made from a scene in
/// the book of the chat.
#[tokio::test]
async fn an_arc_in_her_book_finds_its_scene_of_a_chat_in_the_trash() {
    let t = a_new_scene_for_a_chat_in_the_trash().await;
    let (chat, mira, scenes) = (t.a.chat, t.a.mira, t.scenes);
    t.a.server
        .w(move |c, u| {
            let arc = combine(c, u, chat, &scenes, "Arc.");
            let own = memories::memory(c, u, arc)?.book_id;
            let hers = memory_books::in_scope(c, u, SettingScope::Character(mira))?[0].id;
            let move_to = |id, book| {
                let patch = MemoryPatch {
                    book_id: Some(book),
                    ..MemoryPatch::default()
                };
                let rev = memories::memory(c, u, id)?.rev;
                memories::update(c, u, id, rev, &patch)
            };
            // The scenes go along with the arc. One can go back while the
            // arc is in the trash.
            move_to(arc, hers)?;
            delete(c, u, "Arc.");
            move_to(scenes[0], own)?;
            trash::restore(c, u, Kind::Memory, arc)
        })
        .await;
    t.again().await;
    let arc = t.b.w(|c, u| Ok(with_text(c, u, "Arc."))).await;
    assert_eq!(arc.made_from.len(), 2);
}

/// The id of her own book on the sender.
fn her_book(c: &Connection, user: i64, mira: i64) -> i64 {
    memory_books::in_scope(c, user, SettingScope::Character(mira)).unwrap()[0].id
}

fn only(id: i64) -> Range {
    Range {
        first: id,
        last: id,
    }
}

fn told_of(chat_id: i64, message: i64) -> Told {
    Told {
        chat_id,
        range: only(message),
        source: true,
        apart: false,
    }
}

/// Moves the chat on the other server to the trash and goes on with it on the
/// sender. `add` writes into her own book there, with its id and the ids of
/// the chat, her, the message copied last and the new one.
async fn her_book_goes_on<R: Send + 'static>(
    add: impl FnOnce(&Connection, i64, [i64; 5]) -> rt_store::Result<R> + Send + 'static,
) -> (Twice, R) {
    let t = Twice::new().await;
    let (chat, mira, there) = (t.a.chat, t.a.mira, t.there);
    t.b.w(move |c, u| {
        let rev = conv::chat_rev(c, u, there)?;
        trash::delete(c, u, Kind::Chat, there, rev)
    })
    .await;
    let (old, _) = t.a.server.head(chat).await;
    let made =
        t.a.server
            .w(move |c, u| {
                let said = say(c, u, chat, "We sailed.", None);
                add(c, u, [her_book(c, u, mira), chat, mira, old, said])
            })
            .await;
    (t, made)
}

impl Twice {
    async fn copy(&self) -> Report {
        let sent = self.a.server.send(self.a.one_chat()).await;
        self.b.receive(sent).await.unwrap()
    }

    async fn restore_there(&self) {
        let there = self.there;
        self.b
            .w(move |c, u| trash::restore(c, u, Kind::Chat, there))
            .await;
    }

    /// Those of `texts` that the other server has, and whether they are on.
    async fn has(&self, texts: &'static [&'static str]) -> Vec<(&'static str, bool)> {
        self.b
            .w(move |c, _| {
                let on = |text: &str| {
                    c.query_row(
                        "SELECT enabled FROM memory_entries WHERE content = ?1",
                        [text],
                        |r| r.get(0),
                    )
                };
                Ok(texts
                    .iter()
                    .filter_map(|t| Some((*t, on(t).ok()?)))
                    .collect())
            })
            .await
    }

    async fn text_there(&self, text: &'static str) -> memories::Memory {
        self.b.w(move |c, u| Ok(with_text(c, u, text))).await
    }
}

#[tokio::test]
async fn a_memory_in_her_book_waits_for_a_chat_in_the_trash() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        memory(c, u, book, "They sailed.", &[only(said)]);
        memory(c, u, book, "She likes tea.", &[]);
        Ok(())
    })
    .await;
    for added in [1, 0] {
        let report = t.copy().await;
        assert_eq!((report.in_trash, report.memories), (1, added));
        assert_eq!(
            t.has(&["They sailed.", "She likes tea."]).await,
            [("She likes tea.", true)]
        );
    }
    t.restore_there().await;
    let report = t.copy().await;
    assert_eq!((report.messages, report.memories), (1, 1));
    let (said, _) = t.b.head(t.there).await;
    let m = t.text_there("They sailed.").await;
    assert_eq!((m.chat_id, m.ranges), (Some(t.there), vec![only(said)]));
}

#[tokio::test]
async fn a_memory_in_her_book_comes_with_a_chat_that_was_deleted_for_good() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        memory(c, u, book, "They sailed.", &[only(said)]);
        Ok(())
    })
    .await;
    t.copy().await;
    let there = t.there;
    t.b.w(move |c, u| trash::purge(c, u, Kind::Chat, there))
        .await;
    let report = t.copy().await;
    assert_eq!(report.chats, 1);
    let m = t.text_there("They sailed.").await;
    assert!(m.chat_id.is_some());
    assert_eq!(m.ranges.len(), 1);
}

/// An older version of a memory and a topic lose as much as a scene does.
#[tokio::test]
async fn whatever_points_at_a_chat_in_the_trash_waits() {
    let (t, ()) = her_book_goes_on(|c, u, [book, chat, _, _, said]| {
        let old = memory(c, u, book, "They sailed.", &[only(said)]);
        let patch = MemoryPatch {
            content: Some("It was long ago.".into()),
            ranges: Some(Vec::new()),
            ..MemoryPatch::default()
        };
        memories::update(c, u, old, 1, &patch)?;
        let topic = NewMemory {
            kind: memories::MemoryKind::Topic,
            title: "The sea".into(),
            content: "All about the sea.".into(),
            tells_of: vec![Told {
                source: false,
                ..told_of(chat, said)
            }],
            ..NewMemory::default()
        };
        memories::create(c, u, book, &topic)?;
        Ok(())
    })
    .await;
    assert_eq!(t.copy().await.memories, 0);
    let texts = &["It was long ago.", "All about the sea."];
    assert_eq!(t.has(texts).await, []);
    t.restore_there().await;
    assert_eq!(t.copy().await.memories, 2);
    let (said, _) = t.b.head(t.there).await;
    let old = t.text_there("It was long ago.").await.id;
    let first: Option<i64> =
        t.b.w(move |c, _| {
            Ok(c.query_row(
                "SELECT first_message_id FROM memory_entry_versions WHERE entry_id = ?1",
                [old],
                |r| r.get(0),
            )?)
        })
        .await;
    assert_eq!(first, Some(said));
    let topic = t.text_there("All about the sea.").await;
    assert_eq!(topic.tells_of.len(), 1);
    assert_eq!(topic.tells_of[0].range, only(said));
}

#[tokio::test]
async fn a_fact_waits_for_the_chat_it_was_learned_from_or_ended_in() {
    let (t, ()) = her_book_goes_on(|c, u, [book, chat, mira, _, said]| {
        let fact = |text: &str, tells_of| NewMemory {
            kind: memories::MemoryKind::Fact,
            content: text.into(),
            character_id: Some(mira),
            tells_of,
            ..NewMemory::default()
        };
        memory::item::create(c, u, book, fact("can sail", vec![told_of(chat, said)]))?;
        // Written by hand, so only its end points at the chat. One with an
        // end gets into her books with its whole book.
        let more = memory_books::create(c, u, "More", SettingScope::Chat(chat), 0)?;
        let old = memory::item::create(c, u, more.id, fact("cannot sail", vec![]))?;
        let at = memories::MessageRef {
            chat_id: chat,
            message_id: said,
        };
        memory::item::end(c, u, (old.id, old.rev), at.into())?;
        let patch = memory_books::BookPatch {
            scope: Some(SettingScope::Character(mira)),
            ..memory_books::BookPatch::default()
        };
        memory_books::update(c, u, more.id, more.rev, &patch)?;
        Ok(())
    })
    .await;
    let texts = &["can sail", "cannot sail"];
    assert_eq!(t.copy().await.memories, 0);
    assert_eq!(t.has(texts).await, []);
    t.restore_there().await;
    assert_eq!(t.copy().await.memories, 2);
    let (said, _) = t.b.head(t.there).await;
    let new = t.text_there("can sail").await;
    let from = new.learned_from.unwrap();
    assert_eq!((from.chat_id, from.message_id), (t.there, said));
    let old = t.text_there("cannot sail").await;
    assert!(old.enabled);
    assert_eq!(old.ended.len(), 1);
    assert_eq!(
        (old.ended[0].chat_id, old.ended[0].message_id),
        (t.there, said)
    );
}

fn combine_in(c: &Connection, user: i64, book: i64, ids: &[i64], text: &str) -> i64 {
    let source = |&id: &i64| MadeFrom {
        id,
        rev: memories::memory(c, user, id).unwrap().rev,
        turned_off: false,
    };
    let read = memory::combine::Read {
        sources: &ids.iter().map(source).collect::<Vec<_>>(),
        covers: None,
        told: &[],
        at: 0,
        changed: false,
    };
    let new = NewMemory {
        content: text.into(),
        ..NewMemory::default()
    };
    memory::combine::create(c, user, book, &read, new)
        .unwrap()
        .id
}

/// Its source that does not wait is not lost from the prompt meanwhile.
#[tokio::test]
async fn an_arc_waits_with_its_scene_and_the_other_scene_stays_on() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        let waits = memory(c, u, book, "Scene 3.", &[only(said)]);
        let free = memory(c, u, book, "Scene 4.", &[]);
        combine_in(c, u, book, &[waits, free], "Arc.");
        Ok(())
    })
    .await;
    let texts = &["Scene 3.", "Scene 4.", "Arc."];
    for added in [1, 0] {
        assert_eq!(t.copy().await.memories, added);
        assert_eq!(t.has(texts).await, [("Scene 4.", true)]);
    }
    t.restore_there().await;
    assert_eq!(t.copy().await.memories, 2);
    let after = [("Scene 3.", false), ("Scene 4.", false), ("Arc.", true)];
    assert_eq!(t.has(texts).await, after);
    let arc = t.text_there("Arc.").await;
    assert_eq!(arc.made_from.len(), 2);
    assert!(arc.made_from.iter().all(|f| f.turned_off));
}

#[tokio::test]
async fn an_arc_of_an_arc_that_waits_leaves_the_scenes_on_too() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        let waits = memory(c, u, book, "Scene 3.", &[only(said)]);
        let [four, five, six] =
            ["Scene 4.", "Scene 5.", "Scene 6."].map(|s| memory(c, u, book, s, &[]));
        let first = combine_in(c, u, book, &[waits, four], "Arc 1.");
        let second = combine_in(c, u, book, &[five, six], "Arc 2.");
        combine_in(c, u, book, &[first, second], "Arc 3.");
        Ok(())
    })
    .await;
    t.copy().await;
    let texts = &[
        "Scene 3.", "Scene 4.", "Scene 5.", "Scene 6.", "Arc 1.", "Arc 2.", "Arc 3.",
    ];
    // The second arc is whole, so it goes on standing for its scenes.
    let waiting = [
        ("Scene 4.", true),
        ("Scene 5.", false),
        ("Scene 6.", false),
        ("Arc 2.", true),
    ];
    assert_eq!(t.has(texts).await, waiting);
    t.restore_there().await;
    t.copy().await;
    let on: Vec<_> = t.has(texts).await;
    assert_eq!(on.len(), texts.len());
    let on: Vec<_> = on.into_iter().filter(|m| m.1).collect();
    assert_eq!(on, [("Arc 3.", true)]);
}

/// A scene that was off without the arc, and an arc that is off itself.
#[tokio::test]
async fn an_arc_that_waits_turns_on_only_what_it_turned_off() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        let waits = memory(c, u, book, "Scene 3.", &[only(said)]);
        let off = memory(c, u, book, "Scene 4.", &[]);
        switch(c, u, "Scene 4.", false);
        combine_in(c, u, book, &[waits, off], "Arc 1.");
        let waits = memory(c, u, book, "Scene 5.", &[only(said)]);
        let free = memory(c, u, book, "Scene 6.", &[]);
        combine_in(c, u, book, &[waits, free], "Arc 2.");
        switch(c, u, "Arc 2.", false);
        Ok(())
    })
    .await;
    t.copy().await;
    let texts = &["Scene 4.", "Arc 1.", "Scene 6.", "Arc 2."];
    assert_eq!(
        t.has(texts).await,
        [("Scene 4.", false), ("Scene 6.", false)]
    );
}

/// The scene is in the book of the chat, which waits as a whole.
#[tokio::test]
async fn an_arc_in_her_book_waits_for_a_new_scene_of_a_chat_in_the_trash() {
    let t = a_new_scene_for_a_chat_in_the_trash().await;
    let (chat, mira, [one, two]) = (t.a.chat, t.a.mira, t.scenes);
    t.a.server
        .w(move |c, u| {
            let scene = with_text(c, u, "Scene 3.").id;
            let arc = combine(c, u, chat, &[one, two, scene], "Arc.");
            let own = memories::memory(c, u, arc)?.book_id;
            let hers = her_book(c, u, mira);
            let move_to = |id, book| {
                let patch = MemoryPatch {
                    book_id: Some(book),
                    ..MemoryPatch::default()
                };
                let rev = memories::memory(c, u, id)?.rev;
                memories::update(c, u, id, rev, &patch)
            };
            move_to(arc, hers)?;
            delete(c, u, "Arc.");
            move_to(scene, own)?;
            trash::restore(c, u, Kind::Memory, arc)
        })
        .await;
    t.copy().await;
    assert_eq!(t.has(&["Arc.", "Scene 3."]).await, []);
    t.restore_there().await;
    t.copy().await;
    assert_eq!(t.text_there("Arc.").await.made_from.len(), 3);
}

/// "Secret." in her book covers a message of the group chat that only the
/// other one heard. "Arc." is made from it and `of`, and covers nothing, so
/// it may be in her prompt.
fn arc_with_a_secret(c: &Connection, u: i64, group_chat: i64, mira: i64, of: i64) {
    let other: i64 = c
        .query_row(
            "SELECT character_id FROM chat_members WHERE chat_id = ?1 AND character_id != ?2",
            [group_chat, mira],
            |r| r.get(0),
        )
        .unwrap();
    let whisper = NewTurn {
        images: &[],
        author: AuthorKind::User,
        author_id: None,
        author_name: "Alice",
        text: "Do not tell her.",
        parent_id: None,
        heard_by: &[other],
        extra: None,
    };
    let said = conv::append(c, u, group_chat, &whisper).unwrap().message.id;
    let book = her_book(c, u, mira);
    let secret = memory(c, u, book, "Secret.", &[only(said)]);
    combine_in(c, u, book, &[of, secret], "Arc.");
}

/// The chat of the whisper is not in the copy, so nothing there would say
/// that she did not hear it.
#[tokio::test]
async fn a_secret_stays_off_while_its_arc_waits_and_when_that_is_undone() {
    let (t, ()) = her_book_goes_on(|c, u, [book, chat, mira, _, said]| {
        let about = NewMemory {
            content: "Scene 3.".into(),
            tells_of: vec![told_of(chat, said)],
            ..NewMemory::default()
        };
        let scene = memories::create(c, u, book, &about)?.id;
        let group_chat = c.query_row("SELECT id FROM chats WHERE kind = 'group'", [], |r| {
            r.get(0)
        })?;
        arc_with_a_secret(c, u, group_chat, mira, scene);
        Ok(())
    })
    .await;
    let texts = &["Scene 3.", "Secret.", "Arc."];
    t.copy().await;
    assert_eq!(t.has(texts).await, [("Secret.", false)]);
    t.restore_there().await;
    t.copy().await;
    let after = [("Scene 3.", false), ("Secret.", false), ("Arc.", true)];
    assert_eq!(t.has(texts).await, after);
    t.b.w(|c, u| {
        undo(c, u, "Arc.");
        Ok(())
    })
    .await;
    let undone = [("Scene 3.", true), ("Secret.", false), ("Arc.", false)];
    assert_eq!(t.has(texts).await, undone);
}

#[tokio::test]
async fn a_secret_stays_off_when_its_arc_is_held_back() {
    let t = Twice::new().await;
    let (mira, group_chat) = (t.a.mira, t.a.group_chat);
    let scene =
        t.a.server
            .w(move |c, u| Ok(memory(c, u, her_book(c, u, mira), "Scene 5.", &[])))
            .await;
    t.copy().await;
    t.b.w(|c, u| {
        edit(c, u, "Scene 5.", "Scene 5, changed.");
        Ok(())
    })
    .await;
    t.a.server
        .w(move |c, u| {
            arc_with_a_secret(c, u, group_chat, mira, scene);
            Ok(())
        })
        .await;
    t.copy().await;
    let texts = &["Scene 5, changed.", "Secret.", "Arc."];
    let after = [
        ("Scene 5, changed.", true),
        ("Secret.", false),
        ("Arc.", false),
    ];
    assert_eq!(t.has(texts).await, after);
}

/// A server from before it was said which ones are private.
#[tokio::test]
async fn a_copy_that_does_not_say_what_is_private_still_works() {
    let a = world().await;
    let b = Server::new().await;
    let (from, records, images) = a.server.send(a.one_chat()).await;
    let mut old = serde_json::to_value(&records).unwrap();
    for book in old["memory_books"].as_array_mut().unwrap() {
        for m in book["memories"].as_array_mut().unwrap() {
            m.as_object_mut().unwrap().remove("private");
        }
    }
    let old: Records = serde_json::from_value(old).unwrap();
    let report = b.receive((from, old, images)).await.unwrap();
    assert!(report.memories > 0);
}

#[tokio::test]
async fn a_scene_that_another_arc_stands_for_stays_off_while_one_waits() {
    let (t, ()) = her_book_goes_on(|c, u, [book, _, _, _, said]| {
        let waits = memory(c, u, book, "Scene 3.", &[only(said)]);
        let [four, five] = ["Scene 4.", "Scene 5."].map(|s| memory(c, u, book, s, &[]));
        let first = combine_in(c, u, book, &[waits, four], "Arc 1.");
        delete(c, u, "Arc 1.");
        combine_in(c, u, book, &[four, five], "Arc 2.");
        trash::restore(c, u, Kind::Memory, first)?;
        switch(c, u, "Arc 1.", true);
        Ok(())
    })
    .await;
    t.copy().await;
    let texts = &["Scene 3.", "Scene 4.", "Scene 5.", "Arc 1.", "Arc 2."];
    let waiting = [("Scene 4.", false), ("Scene 5.", false), ("Arc 2.", true)];
    assert_eq!(t.has(texts).await, waiting);
}
