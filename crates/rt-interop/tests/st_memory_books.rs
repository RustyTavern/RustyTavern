// SPDX-License-Identifier: AGPL-3.0-or-later

//! Books made with the MemoryBooks extension arrive as memory books
//! (MEM-11). Every book here is made up.

use std::path::Path;

use base64::Engine;
use rt_core::settings::Scope;
use rt_interop::st::{self, Report, StFolder, import_all, memory_books};
use rt_store::memory::books::{self as mbooks, FullBook};
use rt_store::memory::combine;
use rt_store::memory::entries::{
    self, MadeFrom, Memory, MemoryPatch, Mode, NewMemory, Place, Voice,
};
use rt_store::trash::{self, Kind};
use rt_store::{Durability, Store, StoreError, books, settings, users};
use serde_json::{Value, json};

fn card(name: &str, world: Option<&str>) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (&b"IHDR"[..], &[0u8, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0][..]),
        (b"IDAT", name.as_bytes()),
        (b"IEND", &[]),
    ] {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&[0, 0, 0, 0]);
    }
    let json = json!({"spec": "chara_card_v2", "spec_version": "2.0",
        "data": {"name": name, "extensions": {"world": world.unwrap_or_default()}}});
    let b64 = base64::engine::general_purpose::STANDARD.encode(json.to_string());
    rt_core::png::with_text_chunk(&png, "chara", b64.as_bytes()).unwrap()
}

fn scene(uid: i64, chat: &str, first: i64, last: i64) -> Value {
    json!({
        "uid": uid, "key": ["lantern", "harbor"], "keysecondary": ["fog"],
        "comment": format!("Scene {uid}"), "content": format!("They met, part {uid}."),
        "constant": true, "disable": false, "order": 100 + uid, "position": 0, "depth": 4,
        "stmemorybooks": true, "STMB_chatId": chat, "STMB_start": first, "STMB_end": last,
    })
}

/// An arc as the extension writes it: it names its scenes and no messages.
fn arc(uid: i64, tier: i64, sources: &[&str]) -> Value {
    json!({
        "uid": uid, "key": ["harbor"], "comment": format!("[ARC 00{uid}] - Arc {uid}"),
        "content": format!("The story so far, {uid}."), "constant": true, "disable": false,
        "order": 1, "position": 0, "stmemorybooks": true, "stmbSummary": true,
        "stmbSummaryTier": tier, "type": "arc", "stmbSourceEntryUids": sources,
    })
}

fn plain(uid: i64) -> Value {
    json!({"uid": uid, "key": ["castle"], "comment": "Castle", "content": "A castle.",
           "order": 5, "position": 0})
}

/// `entry` with some fields set.
fn with(mut entry: Value, fields: Value) -> Value {
    for (k, v) in fields.as_object().unwrap() {
        entry[k] = v.clone();
    }
    entry
}

struct Env {
    st: tempfile::TempDir,
    _data: tempfile::TempDir,
    store: Store,
    user: i64,
}

impl Env {
    async fn new() -> Env {
        let st = tempfile::tempdir().unwrap();
        for d in ["characters", "worlds", "chats/Ada"] {
            std::fs::create_dir_all(st.path().join(d)).unwrap();
        }
        std::fs::write(st.path().join("settings.json"), "{}").unwrap();
        let data = tempfile::tempdir().unwrap();
        let store = Store::open(data.path()).unwrap();
        let user = store
            .write(Durability::Full, |tx| {
                Ok(users::create(tx, "default", None, users::Role::Admin)?.unwrap())
            })
            .await
            .unwrap()
            .id;
        let env = Env {
            st,
            _data: data,
            store,
            user,
        };
        env.character(None);
        env
    }

    fn path(&self) -> &Path {
        self.st.path()
    }

    fn character(&self, world: Option<&str>) {
        std::fs::write(self.path().join("characters/Ada.png"), card("Ada", world)).unwrap();
    }

    fn book(&self, name: &str, entries: &[Value]) {
        let map: serde_json::Map<String, Value> = entries
            .iter()
            .map(|e| (e["uid"].to_string(), e.clone()))
            .collect();
        std::fs::write(
            self.path().join(format!("worlds/{name}.json")),
            json!({ "entries": map }).to_string(),
        )
        .unwrap();
    }

    /// A chat with Ada of `n` messages that has the book `world` bound.
    fn chat(&self, name: &str, world: Option<&str>, n: usize) {
        let mut meta = json!({});
        if let Some(w) = world {
            meta["world_info"] = w.into();
        }
        let mut lines = vec![
            json!({"user_name": "You", "character_name": "Ada", "chat_metadata": meta}).to_string(),
        ];
        lines.extend((0..n).map(|i| {
            json!({"name": "Ada", "is_user": false, "is_system": false,
                   "mes": format!("{name} {i}"), "extra": {}})
            .to_string()
        }));
        std::fs::write(
            self.path().join(format!("chats/Ada/{name}.jsonl")),
            lines.join("\n") + "\n",
        )
        .unwrap();
    }

    async fn import(&self) -> Report {
        let folder = StFolder::locate(self.path()).unwrap();
        import_all(&self.store, self.user, &folder).await.unwrap()
    }

    async fn memory_books(&self) -> Vec<FullBook> {
        let user = self.user;
        self.store
            .read(move |c| {
                mbooks::list(c, user)?
                    .iter()
                    .map(|b| mbooks::full(c, user, b.id))
                    .collect()
            })
            .await
            .unwrap()
    }

    async fn only_book(&self) -> FullBook {
        let mut all = self.memory_books().await;
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    /// The lorebooks by name, with the titles of their entries.
    async fn lorebooks(&self) -> Vec<(i64, String, Vec<String>)> {
        let user = self.user;
        self.store
            .read(move |c| {
                books::list_books(c, user)?
                    .iter()
                    .map(|b| {
                        let v = books::book(c, user, b.id)?;
                        let titles = v.data["entries"].as_object().unwrap().values();
                        let titles = titles.map(|e| e["comment"].as_str().unwrap().to_string());
                        Ok((v.id, v.name, titles.collect()))
                    })
                    .collect()
            })
            .await
            .unwrap()
    }

    async fn messages(&self, title: &str) -> (i64, Vec<i64>) {
        let title = title.to_string();
        self.store
            .read(move |c| {
                let chat: i64 =
                    c.query_row("SELECT id FROM chats WHERE title = ?1", [&title], |r| {
                        r.get(0)
                    })?;
                let mut st = c.prepare("SELECT id FROM messages WHERE chat_id = ?1 ORDER BY id")?;
                let ids = st.query_map([chat], |r| r.get(0))?;
                Ok((chat, ids.collect::<Result<_, _>>()?))
            })
            .await
            .unwrap()
    }

    async fn convert(&self, lorebook: i64) -> rt_store::Result<memory_books::Made> {
        let user = self.user;
        self.store
            .write(Durability::Full, move |tx| {
                let rev = books::book(tx, user, lorebook)?.rev;
                memory_books::convert(tx, user, lorebook, rev)
            })
            .await
    }

    async fn trash(&self, kind: Kind, id: i64) {
        let user = self.user;
        self.store
            .write(Durability::Full, move |tx| {
                let rev = match kind {
                    Kind::Memory => entries::memory(tx, user, id)?.rev,
                    Kind::MemoryBook => mbooks::book(tx, user, id)?.rev,
                    _ => books::book(tx, user, id)?.rev,
                };
                trash::delete(tx, user, kind, id, rev)
            })
            .await
            .unwrap();
    }

    /// Runs `f` in one write, with the user's id.
    async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&rt_store::rusqlite::Transaction<'_>, i64) -> rt_store::Result<T>
        + Send
        + 'static,
    ) -> T {
        let user = self.user;
        self.store
            .write(Durability::Full, move |tx| f(tx, user))
            .await
            .unwrap()
    }

    /// What is stored with a memory of its SillyTavern entry.
    async fn st_entry(&self, id: i64) -> Value {
        let extra: Option<String> = self
            .store
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT extra FROM memory_entries WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        let extra: Value = extra.map_or(Value::Null, |x| serde_json::from_str(&x).unwrap());
        extra["st_entry"].clone()
    }

    /// Empties what is stored with a memory, as saves used to do. The
    /// versions from before the save keep it.
    async fn lose_entry(&self, title: &'static str) {
        self.write(move |tx, _| {
            let n = tx.execute(
                "UPDATE memory_entries SET extra = NULL WHERE title = ?1",
                [title],
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .await;
    }

    /// The places of the memory books that have a memory with this in its
    /// title, and how many ranges it covers there.
    async fn found_in(&self, title: &str) -> Vec<(Scope, usize)> {
        let mut out = Vec::new();
        for b in self.memory_books().await {
            let fitting = b.memories.iter().filter(|m| m.title.contains(title));
            out.extend(fitting.map(|m| (b.book.scope, m.ranges.len())));
        }
        out
    }

    async fn setting(&self, key: &'static str) -> Option<Value> {
        let user = self.user;
        self.store
            .read(move |c| settings::value(c, user, Scope::User, key))
            .await
            .unwrap()
    }
}

fn titles(b: &FullBook) -> Vec<&str> {
    b.memories.iter().map(|m| m.title.as_str()).collect()
}

fn noted(r: &Report, text: &str) -> bool {
    r.notes.iter().any(|n| n.reason.contains(text))
}

#[tokio::test]
async fn a_mixed_book_is_split_and_every_field_arrives() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 6);
    env.book(
        "Mem",
        &[
            scene(0, "one", 1, 3),
            plain(1),
            with(
                scene(2, "one", 4, 4),
                json!({"constant": false, "disable": true, "position": 4, "depth": 2, "role": 1,
                       "stmbSummaryTier": 1}),
            ),
            with(scene(3, "one", 5, 5), json!({"position": 1})),
            with(scene(4, "one", 5, 5), json!({"position": 6})),
            // An entry with the mark switched off is a plain one.
            with(plain(5), json!({"stmemorybooks": false, "comment": "Off"})),
        ],
    );
    let r = env.import().await;
    assert_eq!((r.memories, r.memory_books), (4, 1), "{:?}", r.notes);
    assert!(noted(&r, "1 memory moved to after the card"));
    assert_eq!(env.lorebooks().await[0].2, ["Castle", "Off"]);

    let (chat, ids) = env.messages("one").await;
    let b = env.only_book().await;
    assert_eq!(
        (b.book.name.as_str(), b.book.scope),
        ("Mem", Scope::Chat(chat))
    );
    assert_eq!(titles(&b), ["Scene 0", "Scene 2", "Scene 3", "Scene 4"]);
    let m = &b.memories[0];
    assert_eq!(m.content, "They met, part 0.");
    assert_eq!(m.keywords, ["lantern", "harbor"]);
    assert_eq!(
        (m.mode, m.enabled, m.order, m.tier),
        (Mode::Always, true, 100, 1)
    );
    assert_eq!(m.place, Place::BeforeCard);
    assert_eq!(m.chat_id, Some(chat));
    // Counted from 0, the header line of the file left out.
    assert_eq!((m.ranges[0].first, m.ranges[0].last), (ids[1], ids[3]));
    let m = &b.memories[1];
    assert_eq!((m.mode, m.enabled, m.tier), (Mode::Keyword, false, 2));
    assert_eq!((m.place, m.depth, m.role), (Place::Depth, 2, Voice::User));
    assert_eq!(b.memories[2].place, Place::AfterCard);
    assert_eq!(b.memories[3].place, Place::AfterCard);

    // What a memory has no field for is kept with it.
    let rest = env.st_entry(b.memories[0].id).await;
    assert_eq!(rest["keysecondary"], json!(["fog"]));
}

#[tokio::test]
async fn an_arc_covers_what_its_scenes_cover() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 9);
    let off = json!({"disable": true, "disabledBySummaryId": 2});
    let lost = arc(4, 1, &["0", "77"]);
    // What the extension writes without its mark stays: clips and trackers.
    let clip = with(plain(5), json!({"comment": "Dock [STMB Clip]"}));
    let tracker = with(
        plain(6),
        json!({"comment": "Cast (STMB SidePrompt)", "STMB_tracker_lastMsgId": 4}),
    );
    env.book(
        "Mem",
        &[
            with(scene(0, "one", 5, 6), off.clone()),
            with(scene(1, "one", 1, 3), off),
            arc(2, 1, &["0", "1"]),
            lost,
            clip,
            tracker,
        ],
    );
    let r = env.import().await;
    assert_eq!(r.memories, 4);
    assert!(noted(&r, "1 memory kept the text"), "{:?}", r.notes);
    assert_eq!(
        env.lorebooks().await[0].2,
        ["Dock [STMB Clip]", "Cast (STMB SidePrompt)"]
    );
    let (chat, ids) = env.messages("one").await;
    let b = env.only_book().await;
    let named = |title: &str| b.memories.iter().find(|m| m.title.contains(title)).unwrap();
    let pairs = |title: &str| {
        let ranges = &named(title).ranges;
        ranges.iter().map(|r| (r.first, r.last)).collect::<Vec<_>>()
    };
    assert!(!named("Scene 0").enabled && !named("Scene 1").enabled);
    let m = named("Arc 2");
    assert_eq!((m.enabled, m.tier, m.chat_id), (true, 2, Some(chat)));
    assert_eq!(pairs("Arc 2"), [(ids[1], ids[3]), (ids[5], ids[6])]);
    // One of its scenes is not in the book.
    assert_eq!(pairs("Arc 4"), []);
}

#[tokio::test]
async fn an_arc_made_later_finds_the_scenes_imported_before() {
    let env = Env::new().await;
    // Attached to nothing, so the scenes name the chat for the arcs too.
    env.chat("one", None, 9);
    let scenes = [scene(0, "one", 0, 2), scene(1, "one", 2, 4)];
    env.book("Mem", &scenes);
    env.import().await;
    // Its scene is deleted here meanwhile. The arc's text still covers it.
    let id = env.only_book().await.memories[0].id;
    env.trash(Kind::Memory, id).await;
    let [a, b] = scenes;
    env.book("Mem", &[a, b, arc(2, 1, &["0", "1"])]);
    let r = env.import().await;
    assert_eq!(r.memories, 1, "{:?}", r.notes);
    // Arcs that name each other cover nothing and do not hang.
    let loop_a = arc(4, 2, &["5"]);
    let loop_b = arc(5, 2, &["4"]);
    let [a, b] = [scene(0, "one", 0, 2), scene(1, "one", 2, 4)];
    env.book(
        "Mem",
        &[
            a,
            b,
            arc(2, 1, &["0", "1"]),
            arc(3, 2, &["2"]),
            loop_a,
            loop_b,
        ],
    );
    let r = env.import().await;
    assert_eq!(r.memories, 3);
    assert!(noted(&r, "2 memories kept the text"), "{:?}", r.notes);

    let (_, ids) = env.messages("one").await;
    let b = env.only_book().await;
    for (title, tier) in [("Arc 2", 2), ("Arc 3", 3)] {
        let m = b.memories.iter().find(|m| m.title.contains(title)).unwrap();
        assert_eq!(m.tier, tier);
        // Scenes that overlap become one range.
        assert_eq!(m.ranges.len(), 1, "{title}");
        assert_eq!((m.ranges[0].first, m.ranges[0].last), (ids[0], ids[4]));
    }
}

#[tokio::test]
async fn every_change_to_a_memory_keeps_the_rest_of_its_entry() {
    let env = Env::new().await;
    env.chat("one", None, 9);
    let scenes = [scene(0, "one", 0, 2), scene(1, "one", 2, 4)];
    env.book("Mem", &scenes);
    env.import().await;
    let book = env.only_book().await;
    let (book_id, a) = (book.book.id, book.memories[0].clone());
    let (id, first) = (a.id, a.rev);
    let rest = env.st_entry(id).await;
    assert_eq!(rest["keysecondary"], json!(["fog"]));

    let change = |rev: i64, p: MemoryPatch| {
        env.write(move |tx, user| entries::update(tx, user, id, rev, &p))
    };
    let text = MemoryPatch {
        content: Some("They met at the harbor.".into()),
        ..MemoryPatch::default()
    };
    let m = change(first, text).await;
    assert_eq!(env.st_entry(id).await, rest, "saved");
    let off = MemoryPatch {
        enabled: Some(false),
        ..MemoryPatch::default()
    };
    let m = change(m.rev, off).await;
    assert_eq!(env.st_entry(id).await, rest, "switched off");
    let on = MemoryPatch {
        enabled: Some(true),
        ..MemoryPatch::default()
    };
    let m = change(m.rev, on).await;
    let m = env
        .write(move |tx, user| entries::restore(tx, user, id, first, m.rev))
        .await;
    assert_eq!(m.content, a.content);
    assert_eq!(env.st_entry(id).await, rest, "restored");

    // Combining turns the scenes off, and undoing it turns them on.
    let made: Memory = env
        .write(move |tx, user| {
            let sources = [MadeFrom {
                id,
                rev: m.rev,
                turned_off: false,
            }];
            let read = combine::Read {
                sources: &sources,
                covers: None,
                told: &[],
                at: 0,
                changed: false,
            };
            let new = NewMemory {
                content: "Both scenes.".into(),
                ..NewMemory::default()
            };
            combine::create(tx, user, book_id, &read, new)
        })
        .await;
    assert!(!env.only_book().await.memories[0].enabled);
    assert_eq!(env.st_entry(id).await, rest, "combined");
    env.write(move |tx, user| combine::undo(tx, user, made.id, made.rev))
        .await;
    assert!(env.only_book().await.memories[0].enabled);
    assert_eq!(env.st_entry(id).await, rest, "taken apart");

    // So an arc that arrives now still finds what its scenes cover.
    let [a, b] = scenes;
    env.book("Mem", &[a, b, arc(2, 1, &["0", "1"])]);
    let r = env.import().await;
    assert_eq!(r.memories, 1, "{:?}", r.notes);
    let (_, ids) = env.messages("one").await;
    let b = env.only_book().await;
    let arc = b.memories.iter().find(|m| m.title.contains("Arc 2"));
    let ranges = &arc.unwrap().ranges;
    assert_eq!(ranges.len(), 1);
    assert_eq!((ranges[0].first, ranges[0].last), (ids[0], ids[4]));
}

/// Saves used to empty the memory's column; its first version still has it.
#[tokio::test]
async fn an_arc_finds_a_scene_that_lost_its_entry() {
    // With the book bound to the chat, and attached to nothing.
    for world in [Some("Mem"), None] {
        let env = Env::new().await;
        env.chat("one", world, 9);
        let scenes = [scene(0, "one", 0, 2), scene(1, "one", 2, 4)];
        env.book("Mem", &scenes);
        env.import().await;
        env.lose_entry("Scene 0").await;

        let [a, b] = scenes;
        env.book("Mem", &[a, b, arc(2, 1, &["0", "1"])]);
        let r = env.import().await;
        assert_eq!(r.memories, 1, "{world:?} {:?}", r.notes);
        let (_, ids) = env.messages("one").await;
        let b = env.only_book().await;
        let arc = b.memories.iter().find(|m| m.title.contains("Arc 2"));
        let ranges = &arc.unwrap().ranges;
        assert_eq!(ranges.len(), 1, "{world:?}");
        assert_eq!((ranges[0].first, ranges[0].last), (ids[0], ids[4]));
    }
}

#[tokio::test]
async fn a_scene_with_no_entry_at_all_does_not_stop_an_import() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 9);
    let scenes = [scene(0, "one", 0, 2), scene(1, "one", 2, 4)];
    env.book("Mem", &scenes);
    env.import().await;
    env.lose_entry("Scene 0").await;
    env.write(|tx, _| {
        tx.execute("UPDATE memory_entry_versions SET extra = NULL", [])?;
        Ok(())
    })
    .await;

    let [a, b] = scenes;
    env.book("Mem", &[a, b, arc(2, 1, &["0", "1"])]);
    // The settings come after the books, so they show it went on.
    let own = json!({"moduleSettings": {"autoHideMode": "none"}});
    std::fs::write(
        env.path().join("settings.json"),
        json!({"extension_settings": {"STMemoryBooks": own}}).to_string(),
    )
    .unwrap();
    let r = env.import().await;
    assert_eq!(r.memories, 1, "{:?}", r.notes);
    assert!(noted(&r, "1 memory kept the text"), "{:?}", r.notes);
    assert_eq!(env.setting("memory_hide").await, Some(json!(false)));
    let b = env.only_book().await;
    let arc = b.memories.iter().find(|m| m.title.contains("Arc 2"));
    let arc = arc.unwrap();
    assert_eq!(arc.content, "The story so far, 2.");
    assert_eq!((arc.chat_id, arc.ranges.len()), (None, 0));
}

/// The lorebook is attached to nothing in all of these.
#[tokio::test]
async fn an_arc_never_goes_to_a_chat_its_scenes_do_not_name() {
    // The memory book of the right chat is in the trash.
    let env = Env::new().await;
    env.chat("one", None, 6);
    env.chat("two", None, 6);
    let (a, b) = (scene(0, "one", 0, 2), scene(1, "two", 0, 2));
    env.book("Mem", std::slice::from_ref(&a));
    env.import().await;
    env.book("Mem", &[a.clone(), b.clone()]);
    env.import().await;
    let (two, _) = env.messages("two").await;
    let two = Scope::Chat(two);
    env.lose_entry("Scene 1").await;
    let books = env.memory_books().await;
    let of_two = books.iter().find(|b| b.book.scope == two).unwrap();
    env.trash(Kind::MemoryBook, of_two.book.id).await;
    env.book("Mem", &[a.clone(), b, arc(2, 1, &["1"])]);
    env.import().await;
    assert_eq!(env.found_in("Arc 2").await, [(two, 1)]);

    // A new scene in the file names another chat than the arc's scene.
    let env = Env::new().await;
    env.chat("one", None, 6);
    env.chat("two", None, 6);
    env.book("Mem", std::slice::from_ref(&a));
    env.import().await;
    env.lose_entry("Scene 0").await;
    env.book(
        "Mem",
        &[a.clone(), arc(1, 1, &["0"]), scene(2, "two", 0, 2)],
    );
    let r = env.import().await;
    assert_eq!(env.found_in("Arc 1").await, []);
    assert!(noted(&r, "attach this lorebook"), "{:?}", r.notes);

    // A new scene names no chat.
    let nameless = with(scene(3, "", 3, 4), json!({"STMB_chatId": null}));
    env.book("Mem", &[a, nameless]);
    let r = env.import().await;
    assert_eq!(env.found_in("Scene 3").await, []);
    assert!(noted(&r, "attach this lorebook"), "{:?}", r.notes);
}

#[tokio::test]
async fn an_unclear_chat_or_range_keeps_the_text_and_covers_nothing() {
    let env = Env::new().await;
    env.character(Some("Mem"));
    env.chat("one", None, 3);
    env.chat("two", None, 3);
    let no_chat = with(scene(3, "", 0, 1), json!({"STMB_chatId": null}));
    env.book(
        "Mem",
        &[
            scene(0, "two", 0, 2),
            scene(1, "two", 1, 3),       // past the end
            scene(2, "elsewhere", 0, 1), // not one of its chats
            no_chat,                     // could be either
            scene(4, "two", 2, 1),       // backwards
            with(scene(5, "two", 0, 1), json!({"STMB_start": "x"})),
            with(scene(6, "two", -1, 1), json!({})),
        ],
    );
    let r = env.import().await;
    assert_eq!(r.memories, 7);
    assert!(noted(&r, "6 memories kept the text"), "{:?}", r.notes);
    let (two, ids) = env.messages("two").await;
    let b = env.only_book().await;
    assert!(matches!(b.book.scope, Scope::Character(_)));
    assert_eq!(b.memories[0].chat_id, Some(two));
    assert_eq!(b.memories[0].ranges[0].last, ids[2]);
    for m in &b.memories[1..] {
        assert_eq!((m.chat_id, m.ranges.len()), (None, 0), "{}", m.title);
        assert!(!m.content.is_empty());
    }
}

#[tokio::test]
async fn the_one_chat_that_uses_a_book_needs_no_name() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 3);
    env.book(
        "Mem",
        &[with(scene(0, "", 0, 1), json!({"STMB_chatId": null}))],
    );
    let r = env.import().await;
    assert!(!noted(&r, "kept the text"));
    let (chat, _) = env.messages("one").await;
    assert_eq!(env.only_book().await.memories[0].chat_id, Some(chat));
}

#[tokio::test]
async fn each_chat_of_a_shared_book_gets_its_own_and_none_counts_twice() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 3);
    env.chat("two", Some("Mem"), 3);
    env.book("Mem", &[scene(0, "one", 0, 1)]);
    let r = env.import().await;
    assert_eq!((r.memories, r.memory_books), (1, 2));
    let (one, _) = env.messages("one").await;
    for b in env.memory_books().await {
        let covers = (b.book.scope == Scope::Chat(one)).then_some(one);
        assert_eq!(b.memories[0].chat_id, covers);
    }

    // Attached to the character too, the chat would read it twice.
    let env = Env::new().await;
    env.character(Some("Mem"));
    env.chat("one", Some("Mem"), 3);
    env.book("Mem", &[scene(0, "one", 0, 1)]);
    let r = env.import().await;
    assert!(noted(&r, "got no memory book of its own"));
    let b = env.only_book().await;
    assert!(matches!(b.book.scope, Scope::Character(_)));
    assert!(b.memories[0].chat_id.is_some());
}

#[tokio::test]
async fn a_book_attached_to_nothing_goes_to_the_chat_it_names() {
    let env = Env::new().await;
    env.chat("one", None, 3);
    env.book("Mem", &[scene(0, "one", 0, 1)]);
    env.book("Lost", &[scene(0, "gone", 0, 1)]);
    let r = env.import().await;
    let (chat, _) = env.messages("one").await;
    let b = env.only_book().await;
    assert_eq!(b.book.scope, Scope::Chat(chat));
    // The other stays a lorebook and says what to do.
    assert!(noted(&r, "attach this lorebook"), "{:?}", r.notes);
    let lore = env.lorebooks().await;
    assert_eq!(lore[0].1, "Lost");
    assert_eq!(lore[0].2, ["Scene 0"]);
}

#[tokio::test]
async fn importing_again_adds_only_new_memories() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 6);
    env.book(
        "Mem",
        &[
            scene(0, "one", 0, 0),
            scene(1, "one", 1, 1),
            scene(2, "one", 2, 2),
            plain(3),
        ],
    );
    env.import().await;
    let r = env.import().await;
    assert_eq!((r.memories, r.lorebooks.unchanged), (0, 1));

    // The person edits one, deletes one and empties one from the trash.
    let b = env.only_book().await;
    let (user, edit, gone) = (env.user, b.memories[0].id, b.memories[2].id);
    env.store
        .write(Durability::Full, move |tx| {
            let patch = entries::MemoryPatch {
                title: Some("Mine".into()),
                content: Some("My words.".into()),
                ..Default::default()
            };
            entries::update(tx, user, edit, 1, &patch)
        })
        .await
        .unwrap();
    env.trash(Kind::Memory, b.memories[1].id).await;
    env.trash(Kind::Memory, gone).await;
    env.store
        .write(Durability::Full, move |tx| {
            trash::purge(tx, user, Kind::Memory, gone)
        })
        .await
        .unwrap();

    // SillyTavern has edited the same scenes, one new one, and another new
    // one under the number of a deleted entry.
    env.book(
        "Mem",
        &[
            with(scene(0, "one", 0, 0), json!({"content": "Edited there."})),
            with(
                scene(1, "one", 5, 5),
                json!({"comment": "Reused", "content": "Another scene."}),
            ),
            scene(2, "one", 2, 2),
            plain(3),
            scene(4, "one", 3, 4),
        ],
    );
    let r = env.import().await;
    assert_eq!((r.memories, r.lorebooks.updated), (2, 1), "{:?}", r.notes);
    let b = env.only_book().await;
    assert_eq!(titles(&b), ["Mine", "Reused", "Scene 4"]);
    assert_eq!(b.memories[0].content, "My words.");
    assert_eq!(env.lorebooks().await[0].2, ["Castle"]);
    assert_eq!(env.import().await.memories, 0);
}

#[tokio::test]
async fn a_deleted_memory_book_does_not_come_back() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 6);
    env.book("Mem", &[scene(0, "one", 0, 0)]);
    env.import().await;
    env.trash(Kind::MemoryBook, env.only_book().await.book.id)
        .await;
    env.book("Mem", &[scene(0, "one", 0, 0), scene(1, "one", 1, 1)]);
    env.import().await;
    // Only the scene that is new since.
    assert_eq!(titles(&env.only_book().await), ["Scene 1"]);
}

#[tokio::test]
async fn a_lorebook_from_before_is_turned_over_by_hand() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 6);
    env.book("Mem", &[plain(1)]);
    env.import().await;
    let (user, id) = (env.user, env.lorebooks().await[0].0);
    // As an earlier version stored it, and edited since.
    let old = json!({"entries": {"0": scene(0, "one", 0, 2), "1": plain(1)}}).to_string();
    env.store
        .write(Durability::Full, move |tx| {
            rt_store::documents::update_lorebook(tx, id, &old)
        })
        .await
        .unwrap();
    assert_eq!(
        env.import().await.memories,
        0,
        "a changed book is left alone"
    );

    let stale = env
        .store
        .write(Durability::Full, move |tx| {
            memory_books::convert(tx, user, id, 1)
        })
        .await;
    assert!(
        matches!(stale, Err(StoreError::Conflict { .. })),
        "{stale:?}"
    );
    let made = env.convert(id).await.unwrap();
    assert_eq!((made.memories, made.uncovered), (1, 0));
    assert_eq!(env.lorebooks().await[0].2, ["Castle"]);
    let none = env.convert(id).await;
    assert!(matches!(none, Err(StoreError::Invalid(_))), "{none:?}");

    // Put back from the trash, it does not become a second memory. Once
    // that memory is deleted, asking again makes a new one.
    let restore = async || {
        env.store
            .write(Durability::Full, move |tx| {
                let item: i64 =
                    tx.query_row("SELECT max(id) FROM lore_entry_trash", [], |r| r.get(0))?;
                rt_store::lore_entries::restore(tx, user, &[item])
            })
            .await
            .unwrap();
    };
    restore().await;
    assert_eq!(env.lorebooks().await[0].2.len(), 2);
    let made = env.convert(id).await.unwrap();
    assert_eq!((made.memories, made.already), (0, 1));
    env.trash(Kind::Memory, env.only_book().await.memories[0].id)
        .await;
    restore().await;
    assert_eq!(env.convert(id).await.unwrap().memories, 1);
    assert_eq!(env.only_book().await.memories.len(), 1);
}

#[tokio::test]
async fn an_entry_that_cannot_be_a_memory_stays() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 6);
    let empty = with(scene(0, "one", 0, 0), json!({"content": " "}));
    let long = with(scene(1, "one", 0, 0), json!({"comment": "x".repeat(201)}));
    env.book("Mem", &[empty, long, scene(2, "one", 1, 1)]);
    let r = env.import().await;
    assert_eq!(r.memories, 1);
    assert!(
        noted(&r, "2 memories stayed in the lorebook"),
        "{:?}",
        r.notes
    );
    assert_eq!(env.lorebooks().await[0].2.len(), 2);
}

#[tokio::test]
async fn settings_are_taken_over_once_and_never_a_key() {
    let env = Env::new().await;
    let st = |hide: &str| {
        json!({"extension_settings": {"STMemoryBooks": {
            "moduleSettings": {"autoHideMode": hide, "showNotifications": true},
            "profiles": [{"name": "Mine", "connection": {"apiKey": "sk-made-up", "endpoint": "http://10.0.0.9"}}],
        }}})
        .to_string()
    };
    let file = env.path().join("settings.json");
    std::fs::write(&file, st("all")).unwrap();
    env.import().await;
    assert_eq!(env.setting("memory_hide").await, None);

    std::fs::write(&file, st("none")).unwrap();
    let r = env.import().await;
    assert_eq!(env.setting("memory_hide").await, Some(json!(false)));
    assert!(
        noted(&r, "not taken over: showNotifications, profiles"),
        "{:?}",
        r.notes
    );
    let said = format!("{r:?}");
    assert!(!said.contains("sk-made-up") && !said.contains("10.0.0.9"));
    let stored: i64 = env
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM settings WHERE instr(value, 'made-up') + instr(value, '10.0.0.9')",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(stored, 0);

    // The person turned it on again; that stays.
    let user = env.user;
    env.store
        .write(Durability::Full, move |tx| {
            settings::set_latest(tx, user, Scope::User, "memory_hide", &json!(true))
        })
        .await
        .unwrap();
    env.import().await;
    assert_eq!(env.setting("memory_hide").await, Some(json!(true)));
}

#[tokio::test]
async fn the_folder_is_only_read() {
    let env = Env::new().await;
    env.chat("one", Some("Mem"), 3);
    env.book("Mem", &[scene(0, "one", 0, 1), plain(1)]);
    let read = || {
        ["worlds/Mem.json", "chats/Ada/one.jsonl", "settings.json"]
            .map(|f| std::fs::read(env.path().join(f)).unwrap())
    };
    let before = read();
    let r = env.import().await;
    assert!(r.snapshot.is_some_and(|p| p.exists()));
    assert_eq!(read(), before);
    assert_eq!(
        st::memory_books::count(&json!({"entries": {"0": plain(0)}})),
        0
    );
}
