// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern's book bindings become attachments (PRM-09).

use std::path::Path;

use base64::Engine;
use rt_core::settings::Scope;
use rt_interop::st::{StFolder, import_all};
use rt_store::books::{self, LinkMode};
use rt_store::{Durability, Store, users};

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
    let ext = world.map_or(String::new(), |w| {
        format!(r#","extensions":{{"world":"{w}"}}"#)
    });
    let json = format!(
        r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}"{ext}}}}}"#
    );
    let b64 = base64::engine::general_purpose::STANDARD.encode(json);
    rt_core::png::with_text_chunk(&png, "chara", b64.as_bytes()).unwrap()
}

const BOOK: &str = r#"{"entries":{"0":{"key":["castle"],"content":"A castle."}}}"#;
const LINE: &str = r#"{"name":"Ada","is_user":false,"is_system":false,"send_date":"2024-01-01T00:00:00.000Z","mes":"Hello.","extra":{}}"#;

fn header(world: Option<&str>) -> String {
    let w = world.map_or(String::new(), |w| format!(r#""world_info":"{w}""#));
    format!(r#"{{"user_name":"You","character_name":"Ada","chat_metadata":{{{w}}}}}"#)
}

fn st_folder(dir: &Path) {
    let chars = dir.join("characters");
    std::fs::create_dir_all(&chars).unwrap();
    std::fs::write(chars.join("Ada.png"), card("Ada", Some("Ada Lore"))).unwrap();
    std::fs::write(chars.join("Bo.png"), card("Bo", None)).unwrap();
    std::fs::write(chars.join("Cy.png"), card("Cy", Some("Not There"))).unwrap();
    std::fs::create_dir_all(dir.join("worlds")).unwrap();
    for name in ["Ada Lore", "Extra", "Scene", "Unused"] {
        std::fs::write(dir.join("worlds").join(format!("{name}.json")), BOOK).unwrap();
    }
    std::fs::create_dir_all(dir.join("chats").join("Ada")).unwrap();
    std::fs::write(
        dir.join("chats").join("Ada").join("bound.jsonl"),
        format!("{}\n{LINE}\n", header(Some("Scene"))),
    )
    .unwrap();
    std::fs::write(
        dir.join("chats").join("Ada").join("plain.jsonl"),
        format!("{}\n{LINE}\n", header(None)),
    )
    .unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"world_info_settings":{"world_info":{"globalSelect":[],
            "charLore":[{"name":"Bo","extraBooks":["Extra","Ada Lore"]},
                        {"name":"Nobody","extraBooks":["Extra"]}]}}}"#,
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

/// Every attachment as `(book name, scope kind, name of the scope)`.
async fn attachments(store: &Store) -> Vec<(String, String, String)> {
    store
        .read(|c| {
            let mut st = c.prepare(
                "SELECT b.name, l.scope_kind,
                        CASE l.scope_kind
                          WHEN 'character' THEN (SELECT v.name FROM characters ch
                               JOIN card_versions v ON v.id = ch.current_version_id
                               WHERE ch.id = l.scope_id)
                          ELSE (SELECT title FROM chats WHERE id = l.scope_id) END
                 FROM lorebook_links l JOIN lorebooks b ON b.id = l.lorebook_id
                 WHERE l.mode = 'on' ORDER BY 2, 3, 1",
            )?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn linked_and_bound_books_become_attachments() {
    let (_st, _data, store, user, folder) = setup().await;
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.lorebooks.imported, 4);
    assert_eq!(report.lore_attachments, 4);
    let got = attachments(&store).await;
    let want = [
        ("Ada Lore", "character", "Ada"),
        ("Ada Lore", "character", "Bo"),
        ("Extra", "character", "Bo"),
        ("Scene", "chat", "bound"),
    ];
    let got: Vec<(&str, &str, &str)> = got
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    assert_eq!(got, want);
    assert!(
        report.notes.iter().any(|n| n
            .reason
            .contains("1 characters or chats name a World Info book")),
        "{:?}",
        report.notes
    );
}

#[tokio::test]
async fn a_rerun_adds_nothing_and_keeps_the_users_changes() {
    let (_st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();

    // The user detaches one book and gives another a priority.
    let (ada, ada_lore, bo, extra) = store
        .read(|c| {
            let id = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
            Ok((
                id("SELECT character_id FROM card_versions WHERE name = 'Ada'")?,
                id("SELECT id FROM lorebooks WHERE name = 'Ada Lore'")?,
                id("SELECT character_id FROM card_versions WHERE name = 'Bo'")?,
                id("SELECT id FROM lorebooks WHERE name = 'Extra'")?,
            ))
        })
        .await
        .unwrap();
    store
        .write(Durability::Full, move |tx| {
            books::set_link(
                tx,
                user,
                ada_lore,
                Scope::Character(ada),
                1,
                LinkMode::None,
                None,
            )?;
            books::set_link(
                tx,
                user,
                extra,
                Scope::Character(bo),
                1,
                LinkMode::On,
                Some(9),
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let again = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(again.lore_attachments, 0);
    let got = attachments(&store).await;
    assert_eq!(got.len(), 3, "the detached book stays detached: {got:?}");
    let links = store
        .read(move |c| books::links_for_scope(c, user, Scope::Character(bo)))
        .await
        .unwrap();
    let extra_link = links.iter().find(|l| l.lorebook_id == extra).unwrap();
    assert_eq!(extra_link.priority, Some(9));
    assert_eq!(extra_link.rev, 2);
}
