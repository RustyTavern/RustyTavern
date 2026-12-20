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
