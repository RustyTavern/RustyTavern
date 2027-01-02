// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use base64::Engine;
use rt_interop::st::{StFolder, import_all};
use rt_store::{Durability, Store, chats, users};

fn card(name: &str) -> Vec<u8> {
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
    let json =
        format!(r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}"}}}}"#);
    let b64 = base64::engine::general_purpose::STANDARD.encode(json);
    rt_core::png::with_text_chunk(&png, "chara", b64.as_bytes()).unwrap()
}

const HEADER: &str = r#"{"user_name":"You","character_name":"Ada","chat_metadata":{"note_prompt":"","unknown_ext":{"k":1}}}"#;
const M1: &str = r#"{"name":"Ada","is_user":false,"is_system":false,"send_date":"2024-01-01T00:00:00.000Z","mes":"Hello.","extra":{"api":"x","zz":1,"aa":2}}"#;
const M2: &str = r#"{"name":"You","is_user":true,"is_system":false,"send_date":"2024-01-01T00:01:00.000Z","mes":"Hi!","extra":{}}"#;
const M3: &str = r#"{"name":"Ada","is_user":false,"is_system":true,"send_date":"2024-01-01T00:02:00.000Z","mes":"two","swipes":["one","two"],"swipe_id":1,"swipe_info":[{},{}],"extra":{}}"#;
const M4: &str = r#"{"name":"You","is_user":true,"is_system":false,"send_date":"2024-01-01T00:03:00.000Z","mes":"more","extra":{}}"#;

fn jsonl(lines: &[&str]) -> String {
    lines.join("\n") + "\n"
}

fn st_folder(dir: &Path) {
    let chars = dir.join("characters");
    std::fs::create_dir_all(&chars).unwrap();
    std::fs::write(chars.join("Ada.png"), card("Ada")).unwrap();
    std::fs::write(chars.join("Bo.png"), card("Bo")).unwrap();
    std::fs::create_dir_all(dir.join("chats").join("Ada")).unwrap();
    std::fs::write(
        dir.join("chats").join("Ada").join("first.jsonl"),
        jsonl(&[HEADER, M1, M2, M3]),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("chats").join("Gone")).unwrap();
    std::fs::write(
        dir.join("chats").join("Gone").join("x.jsonl"),
        jsonl(&[HEADER, M1]),
    )
    .unwrap();

    std::fs::create_dir_all(dir.join("groups")).unwrap();
    std::fs::write(
        dir.join("groups").join("g1.json"),
        r#"{"id":"g1","name":"Party","members":["Ada.png","Bo.png","Missing.png"],"disabled_members":["Bo.png"],"chats":["gc1"],"fav":true}"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("group chats")).unwrap();
    std::fs::write(
        dir.join("group chats").join("gc1.jsonl"),
        jsonl(&[
            HEADER,
            r#"{"name":"Bo","is_user":false,"is_system":false,"original_avatar":"Bo.png","mes":"I am Bo","extra":{}}"#,
            r#"{"name":"Ada","is_user":false,"is_system":false,"original_avatar":"Ada.png","mes":"I am Ada","extra":{}}"#,
        ]),
    )
    .unwrap();
}

async fn setup() -> (tempfile::TempDir, tempfile::TempDir, Store, i64, StFolder) {
    let st = tempfile::tempdir().unwrap();
    st_folder(st.path());
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let user = store
        .write(Durability::Full, |tx| {
            Ok(users::create(tx, "default", None, users::Role::Admin)?.unwrap())
        })
        .await
        .unwrap();
    let folder = StFolder::locate(st.path()).unwrap();
    (st, data, store, user.id, folder)
}

async fn chat_id(store: &Store, title: &'static str) -> i64 {
    store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT id FROM chats WHERE title = ?1 ORDER BY id DESC",
                [title],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn imports_solo_and_group_chats() {
    let (_st, _data, store, user, folder) = setup().await;
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.chats.imported, 2);
    assert_eq!(report.messages, 5);
    assert_eq!(report.groups, 1);
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert!(report.skipped[0].path.starts_with("chats/Gone/"));
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.reason.contains("Missing.png"))
    );

    let solo = chat_id(&store, "first").await;
    let texts = store
        .read(move |c| chats::active_texts(c, solo))
        .await
        .unwrap();
    assert_eq!(texts, vec!["Hello.", "Hi!", "two"]);

    let (metadata, raw, hidden, swipes) = store
        .read(move |c| {
            Ok((
                c.query_row("SELECT metadata FROM chats WHERE id = ?1", [solo], |r| r.get::<_, String>(0))?,
                c.query_row(
                    "SELECT import_raw FROM messages WHERE chat_id = ?1 ORDER BY id LIMIT 1",
                    [solo],
                    |r| r.get::<_, String>(0),
                )?,
                c.query_row(
                    "SELECT COUNT(*) FROM messages WHERE chat_id = ?1 AND hidden = 1",
                    [solo],
                    |r| r.get::<_, i64>(0),
                )?,
                c.query_row(
                    "SELECT COUNT(DISTINCT swipe_index) FROM message_parts p JOIN messages m ON m.id = p.message_id
                     WHERE m.chat_id = ?1",
                    [solo],
                    |r| r.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(metadata, HEADER, "header kept byte for byte");
    assert_eq!(raw, M1, "message line kept byte for byte");
    assert_eq!(hidden, 1);
    assert_eq!(swipes, 2);

    let group = chat_id(&store, "gc1").await;
    let (members, muted, speakers) = store
        .read(move |c| {
            let q = |sql: &str| c.query_row(sql, [group], |r| r.get::<_, i64>(0));
            Ok((
                q("SELECT COUNT(*) FROM chat_members WHERE chat_id = ?1")?,
                q("SELECT COUNT(*) FROM chat_members WHERE chat_id = ?1 AND muted = 1")?,
                q("SELECT COUNT(DISTINCT author_id) FROM messages WHERE chat_id = ?1")?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(members, 2);
    assert_eq!(muted, 1);
    assert_eq!(speakers, 2, "each group message is linked to its speaker");
}

#[tokio::test]
async fn rerun_is_unchanged_and_appends_new_messages() {
    let (st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();
    let again = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(again.chats.unchanged, 2);
    assert_eq!(again.messages, 0);
    assert_eq!(again.groups, 1);

    std::fs::write(
        st.path().join("chats").join("Ada").join("first.jsonl"),
        jsonl(&[HEADER, M1, M2, M3, M4]),
    )
    .unwrap();
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.chats.updated, 1);
    assert_eq!(report.messages, 1);
    let solo = chat_id(&store, "first").await;
    let texts = store
        .read(move |c| chats::active_texts(c, solo))
        .await
        .unwrap();
    assert_eq!(texts, vec!["Hello.", "Hi!", "two", "more"]);
}

#[tokio::test]
async fn edits_on_both_sides_import_a_separate_chat() {
    let (st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();
    // Simulate an edit in RustyTavern.
    store
        .write(Durability::Full, |tx| {
            tx.execute("UPDATE messages SET rev = 2 WHERE import_raw = ?1", [M2])?;
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(
        st.path().join("chats").join("Ada").join("first.jsonl"),
        jsonl(&[HEADER, M1, M2, M3, M4]),
    )
    .unwrap();
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.chats.imported, 1);
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.reason.contains("separate chat"))
    );
    let count = store
        .read(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM chats WHERE title = 'first'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(count, 2, "the edited chat is kept and the new one is added");
}

// The Summarize extension keeps the summary in `extra.memory` of the message
// it was written at; a later run writes a newer text on a later message.
const S1: &str = r#"{"name":"Ada","is_user":false,"is_system":false,"mes":"Hello.","extra":{"memory":"Ada greeted you."}}"#;
const S2: &str = r#"{"name":"You","is_user":true,"is_system":false,"mes":"Hi!","extra":{}}"#;
const S3: &str = r#"{"name":"Ada","is_user":false,"is_system":true,"mes":"two","swipes":["one","two"],"swipe_id":1,"swipe_info":[{},{}],"extra":{"memory":"You and Ada said hello."}}"#;
const S4: &str = r#"{"name":"You","is_user":true,"is_system":false,"mes":"more","extra":{}}"#;

async fn summary_of(store: &Store, user: i64, chat: i64) -> Option<rt_store::memory::Summary> {
    store
        .read(move |c| rt_store::memory::summary(c, user, chat))
        .await
        .unwrap()
}

fn write_first(st: &Path, lines: &[&str]) {
    std::fs::write(
        st.join("chats").join("Ada").join("first.jsonl"),
        jsonl(lines),
    )
    .unwrap();
}

#[tokio::test]
async fn imports_the_newest_summary_and_keeps_earlier_ones() {
    let (st, _data, store, user, folder) = setup().await;
    write_first(st.path(), &[HEADER, S1, S2, S3, S4]);
    let before = std::fs::read(st.path().join("chats/Ada/first.jsonl")).unwrap();
    import_all(&store, user, &folder).await.unwrap();
    let chat = chat_id(&store, "first").await;

    let s = summary_of(&store, user, chat).await.unwrap();
    assert_eq!(s.content, "You and Ada said hello.");
    assert_eq!(s.rev, 2);
    assert!(!s.cleared);
    let (third,): (i64,) = store
        .read(move |c| {
            Ok((c.query_row(
                "SELECT id FROM messages WHERE chat_id = ?1 ORDER BY id LIMIT 1 OFFSET 2",
                [chat],
                |r| r.get(0),
            )?,))
        })
        .await
        .unwrap();
    assert_eq!(
        s.last_message_id, third,
        "covers through the message that carries it"
    );
    let versions = store
        .read(move |c| rt_store::memory::summary_versions(c, user, chat))
        .await
        .unwrap();
    let texts: Vec<_> = versions.iter().map(|v| v.content.as_str()).collect();
    assert_eq!(texts, ["You and Ada said hello.", "Ada greeted you."]);

    // The prompt leaves out the covered messages on this branch.
    let head = store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT head_message_id FROM chats WHERE id = ?1",
                [chat],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    let (_, covered) = store
        .read(move |c| rt_store::memory::for_prompt(c, chat, Some(head)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(covered.len(), 3);
    assert_eq!(
        std::fs::read(st.path().join("chats/Ada/first.jsonl")).unwrap(),
        before,
        "the SillyTavern file is only read"
    );
}

#[tokio::test]
async fn a_second_import_adds_a_missing_summary_but_never_overwrites() {
    let (st, _data, store, user, folder) = setup().await;
    write_first(st.path(), &[HEADER, S1, S2, S3]);
    import_all(&store, user, &folder).await.unwrap();
    let chat = chat_id(&store, "first").await;
    // A chat imported before summaries were read has none.
    store
        .write(Durability::Full, |tx| {
            tx.execute("DELETE FROM memory_entry_versions", [])?;
            tx.execute("DELETE FROM memory_entries", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let chats_before: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM chats", [], |r| r.get(0))?))
        .await
        .unwrap();

    let again = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(again.chats.unchanged, 2);
    let s = summary_of(&store, user, chat).await.unwrap();
    assert_eq!(s.content, "You and Ada said hello.");
    let chats_after: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM chats", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(chats_before, chats_after, "no chat was duplicated");

    // An edit made in RustyTavern is kept by the next import.
    let id = s.last_message_id;
    store
        .write(Durability::Full, move |tx| {
            rt_store::memory::save_summary(
                tx,
                user,
                chat,
                s.rev,
                &rt_store::memory::NewSummary {
                    content: "My own words.",
                    last_message_id: id,
                    source: rt_store::memory::Source::Manual,
                    connection_id: None,
                    prompt: None,
                },
            )?;
            Ok(())
        })
        .await
        .unwrap();
    import_all(&store, user, &folder).await.unwrap();
    assert_eq!(
        summary_of(&store, user, chat).await.unwrap().content,
        "My own words."
    );
}

#[tokio::test]
async fn a_chat_without_a_summary_has_none() {
    let (_st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();
    let count: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM memory_entries", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(count, 0);
}

const TRACKED: &str = r#"{"user_name":"U","character_name":"Ada","chat_metadata":{"rustytavern_trackers":[{"name":"Stats","fields":[{"name":"Health","kind":"number","min":0,"max":100}]},{"name":"Broken","fields":"no"}]}}"#;
const TRACKED_REPLY: &str = r#"{"name":"Ada","is_user":false,"is_system":false,"mes":"b","swipes":["a","b"],"swipe_id":1,"swipe_info":[{"extra":{"rustytavern_trackers":{"Stats":{"Health":90}}}},{"extra":{}}],"extra":{"rustytavern_trackers":{"Stats":{"Health":40,"Mood":"odd"},"Broken":{"x":1},"Unknown":{}}}}"#;

/// The ids of the messages the next update would read, newest first.
async fn unread(store: &Store, user: i64, chat: i64) -> Vec<i64> {
    use rt_store::trackers;
    store
        .read(move |c| Ok(trackers::plan(c, user, chat, None, false, None)?.map(|p| p.messages)))
        .await
        .unwrap()
        .unwrap_or_default()
}

#[tokio::test]
async fn an_update_reads_what_only_a_person_tracked_before_the_export() {
    use rt_store::trackers;
    const BY_HAND: &str = r#"{"name":"U","is_user":true,"is_system":false,"mes":"c","extra":{"rustytavern_trackers":{"Stats":{"Health":30}},"rustytavern_trackers_by_hand":["Stats"]}}"#;
    const LATER: &str = r#"{"name":"U","is_user":true,"is_system":false,"mes":"d","extra":{"rustytavern_trackers":{"Stats":{"Health":20}},"rustytavern_trackers_by_hand":["Stats"]}}"#;
    let (st, _data, store, user, folder) = setup().await;
    write_first(st.path(), &[TRACKED, TRACKED_REPLY, BY_HAND]);
    import_all(&store, user, &folder).await.unwrap();
    let chat = chat_id(&store, "first").await;
    store
        .write(Durability::Full, move |tx| {
            let id = trackers::of_chat(tx, user, chat)?[0].tracker.id;
            let on = trackers::turn(tx, user, chat, id, true, 0)?.state.unwrap();
            assert_eq!((on.edited, &on.values["1"]), (true, &30.into()));
            Ok(())
        })
        .await
        .unwrap();
    let ids = |n: usize| {
        let store = store.clone();
        async move {
            let all: Vec<i64> = store
                .read(move |c| {
                    let mut st =
                        c.prepare("SELECT id FROM messages WHERE chat_id = ?1 ORDER BY id DESC")?;
                    let ids = st.query_map([chat], |r| r.get(0))?;
                    Ok(ids.collect::<Result<_, _>>()?)
                })
                .await
                .unwrap();
            all[..n].to_vec()
        }
    };
    assert_eq!(unread(&store, user, chat).await, ids(1).await);

    // A longer file starts from the states of the messages that are here.
    write_first(st.path(), &[TRACKED, TRACKED_REPLY, BY_HAND, LATER]);
    import_all(&store, user, &folder).await.unwrap();
    assert_eq!(unread(&store, user, chat).await, ids(2).await);
    let rows: Vec<(i64, Option<i64>)> = store
        .read(move |c| {
            let mut st = c.prepare(
                "SELECT value ->> '1', edited ->> '1' FROM tracker_states
                 WHERE chat_id = ?1 ORDER BY message_id, swipe_index",
            )?;
            let rows = st.query_map([chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        rows,
        [(90, None), (40, None), (40, Some(30)), (30, Some(20))]
    );
}

#[tokio::test]
async fn trackers_in_a_file_come_along_switched_off() {
    use rt_store::trackers;
    let (st, _data, store, user, folder) = setup().await;
    write_first(st.path(), &[TRACKED, TRACKED_REPLY]);
    import_all(&store, user, &folder).await.unwrap();
    let chat = chat_id(&store, "first").await;
    let (id, one, two) = store
        .write(Durability::Full, move |tx| {
            let all = trackers::of_chat(tx, user, chat)?;
            assert_eq!(all.len(), 1, "{all:?}");
            assert!(!all[0].on, "a file never makes the server ask a model");
            let id = all[0].tracker.id;
            let on = trackers::turn(tx, user, chat, id, true, 0)?;
            let two = on.state.unwrap();
            let shown: i64 = tx.query_row(
                "SELECT value ->> '1' FROM tracker_states WHERE message_id = ?1 AND swipe_index = 0",
                [two.message_id],
                |r| r.get(0),
            )?;
            Ok((id, shown, two))
        })
        .await
        .unwrap();
    assert_eq!(one, 90);
    assert_eq!((two.swipe_index, &two.values["1"]), (1, &40.into()));
    assert_eq!(two.values.len(), 1, "what does not fit is left out");

    // A longer file adds to the same tracker; a state edited here stays.
    let seen = trackers::Seen {
        id: two.id,
        rev: two.rev,
    };
    store
        .write(Durability::Full, move |tx| {
            let change = [("1".to_string(), 5.into())].into_iter().collect();
            trackers::edit(tx, user, chat, id, Some(seen), &change)
        })
        .await
        .unwrap();
    let more = r#"{"name":"U","is_user":true,"is_system":false,"mes":"c","extra":{"rustytavern_trackers":{"Stats":{"Health":30}}}}"#;
    write_first(st.path(), &[TRACKED, TRACKED_REPLY, more]);
    import_all(&store, user, &folder).await.unwrap();
    let (edited, now) = store
        .read(move |c| {
            let edited: i64 = c.query_row(
                "SELECT edited ->> '1' FROM tracker_states WHERE id = ?1",
                [two.id],
                |r| r.get(0),
            )?;
            Ok((edited, trackers::of_chat(c, user, chat)?))
        })
        .await
        .unwrap();
    assert_eq!(edited, 5);
    assert_eq!(now.len(), 1);
    assert_eq!(now[0].state.as_ref().unwrap().values["1"], 30);
}

#[tokio::test]
async fn values_outside_a_narrowed_range_come_along_with_a_persons_changes() {
    const NARROWED: &str = r#"{"user_name":"U","character_name":"Ada","chat_metadata":{"rustytavern_trackers":[{"name":"Stats","fields":[{"name":"Health","kind":"number","min":0,"max":50}]}]}}"#;
    const CHANGED: &str = r#"{"name":"U","is_user":true,"is_system":false,"mes":"b","extra":{"rustytavern_trackers":{"Stats":{"Health":80}},"rustytavern_trackers_changed":{"Stats":{"Health":90}}}}"#;
    let (st, _data, store, user, folder) = setup().await;
    write_first(st.path(), &[NARROWED, CHANGED]);
    import_all(&store, user, &folder).await.unwrap();
    let row: (Option<i64>, Option<i64>) = store
        .read(|c| {
            let sql = "SELECT value ->> '1', edited ->> '1' FROM tracker_states";
            Ok(c.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
        })
        .await
        .unwrap();
    assert_eq!(row, (Some(90), Some(80)));
}
