// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine;
use rt_interop::st::{StFolder, import_characters};
use rt_store::library;
use rt_store::{Store, users};

/// A structurally valid PNG; pixel data and CRCs are not checked by the
/// chunk walker, so `art` just makes images differ.
fn png(art: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (&b"IHDR"[..], &[0u8, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0][..]),
        (b"IDAT", art),
        (b"IEND", &[]),
    ] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0, 0, 0, 0]);
    }
    out
}

fn card(name: &str, fav: bool, art: &[u8]) -> Vec<u8> {
    let json = format!(
        r#"{{"spec":"chara_card_v2","spec_version":"2.0","data":{{"name":"{name}","creator":"c","tags":[],"extensions":{{"fav":{fav}}}}}}}"#
    );
    let b64 = base64::engine::general_purpose::STANDARD.encode(json);
    rt_core::png::with_text_chunk(&png(art), "chara", b64.as_bytes()).unwrap()
}

fn st_folder(dir: &Path) {
    let chars = dir.join("characters");
    std::fs::create_dir_all(&chars).unwrap();
    std::fs::write(chars.join("Ada.png"), card("Ada", true, b"art-a")).unwrap();
    std::fs::write(chars.join("Bea.png"), card("Bea", false, b"art-shared")).unwrap();
    std::fs::write(chars.join("Cy.png"), card("Cy", false, b"art-shared")).unwrap();
    std::fs::write(chars.join("broken.png"), b"not a png").unwrap();
    std::fs::write(chars.join("notes.txt"), b"hello").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r##"{"tags":[{"id":"t1","name":"Fantasy","folder_type":"NONE","color":"#f00","color2":""},
                    {"id":"t2","name":"Favorites","folder_type":"OPEN"}],
            "tag_map":{"Ada.png":["t1","t2"],"Bea.png":["t1","missing"]},
            "proxies":[{"name":"p","url":"u","password":"should not be read"}]}"##,
    )
    .unwrap();
}

/// File name to (size, modified) for everything under `dir`.
fn listing(dir: &Path) -> BTreeMap<String, (u64, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            let m = e.metadata().unwrap();
            if m.is_dir() {
                stack.push(e.path());
            } else {
                out.insert(
                    e.path().display().to_string(),
                    (m.len(), m.modified().unwrap()),
                );
            }
        }
    }
    out
}

async fn setup() -> (tempfile::TempDir, tempfile::TempDir, Store, i64) {
    let st = tempfile::tempdir().unwrap();
    st_folder(st.path());
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let user = store
        .write(rt_store::Durability::Full, |tx| {
            Ok(users::create(tx, "default", None, users::Role::Admin)?.unwrap())
        })
        .await
        .unwrap();
    (st, data, store, user.id)
}

#[tokio::test]
async fn imports_cards_tags_and_favorites() {
    let (st, _data, store, user) = setup().await;
    let report = import_characters(&store, user, &StFolder::locate(st.path()).unwrap())
        .await
        .unwrap();
    assert_eq!(report.characters.imported, 3);
    assert_eq!(report.tags, 2);
    assert_eq!(report.tag_links, 3);
    let skipped: Vec<&str> = report.skipped.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        skipped,
        vec!["characters/broken.png", "characters/notes.txt"]
    );
    assert!(report.snapshot.unwrap().exists());

    let (blobs, favs, folders) = store
        .read(|c| {
            let q = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
            Ok((
                q("SELECT COUNT(*) FROM blobs")?,
                q("SELECT COUNT(*) FROM characters WHERE favorite = 1")?,
                q("SELECT COUNT(*) FROM tags WHERE kind = 'folder'")?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(blobs, 2, "two cards with the same art share one blob");
    assert_eq!(favs, 1);
    assert_eq!(folders, 1);
}

#[tokio::test]
async fn stored_card_exports_byte_identical() {
    let (st, _data, store, user) = setup().await;
    import_characters(&store, user, &StFolder::locate(st.path()).unwrap())
        .await
        .unwrap();
    let original = card("Ada", true, b"art-a");
    let imported = rt_core::card::import(&original).unwrap();
    let id = store
        .read(|c| {
            Ok(c.query_row(
                "SELECT character_id FROM card_versions WHERE name = 'Ada'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    let v = store
        .read(move |c| library::current_version(c, id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v.card_json, imported.card.raw());
    let image = store
        .blobs()
        .get(&v.image_hash.unwrap().parse().unwrap())
        .unwrap()
        .unwrap();
    let card_json = rt_core::card::CardJson::parse(v.card_json).unwrap();
    let exported = rt_core::card::export_png(&image, &card_json, None).unwrap();
    assert_eq!(exported, original);
    let tags = store
        .read(move |c| library::character_tags(c, id))
        .await
        .unwrap();
    assert_eq!(tags, vec!["Fantasy", "Favorites"]);
}

#[tokio::test]
async fn rerun_skips_unchanged_and_versions_changed_cards() {
    let (st, _data, store, user) = setup().await;
    let folder = StFolder::locate(st.path()).unwrap();
    import_characters(&store, user, &folder).await.unwrap();

    std::fs::write(
        st.path().join("characters").join("Ada.png"),
        card("Ada v2", true, b"art-a"),
    )
    .unwrap();
    let report = import_characters(&store, user, &folder).await.unwrap();
    assert_eq!(report.characters.imported, 0);
    assert_eq!(report.characters.updated, 1);
    assert_eq!(report.characters.unchanged, 2);
    assert_eq!(
        report.tag_links, 0,
        "tags already linked are not counted again"
    );

    let (characters, versions, with_parent) = store
        .read(|c| {
            let q = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
            Ok((
                q("SELECT COUNT(*) FROM characters")?,
                q("SELECT COUNT(*) FROM card_versions")?,
                q("SELECT COUNT(*) FROM card_versions WHERE parent_version_id IS NOT NULL")?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        characters, 3,
        "a changed card is a new version, not a duplicate"
    );
    assert_eq!(versions, 4, "the old version is kept");
    assert_eq!(with_parent, 1);
}

/// The character got files from a CHARX card since (#807). SillyTavern's PNG
/// cannot hold any, so a change there says nothing about them.
#[tokio::test]
async fn a_changed_card_keeps_the_files_of_the_character() {
    let (st, _data, store, user) = setup().await;
    let folder = StFolder::locate(st.path()).unwrap();
    import_characters(&store, user, &folder).await.unwrap();
    let files =
        rt_store::card_assets::store(&store.blobs(), [("module.risum", &b"module"[..])]).unwrap();
    store
        .write(rt_store::Durability::Full, move |tx| {
            let list = files.record(tx)?;
            tx.execute("UPDATE card_versions SET asset_list_id = ?1", [list])?;
            Ok(())
        })
        .await
        .unwrap();

    std::fs::write(
        st.path().join("characters").join("Ada.png"),
        card("Ada v2", true, b"art-a"),
    )
    .unwrap();
    import_characters(&store, user, &folder).await.unwrap();
    let files = store
        .read(|c| {
            let newest = c.query_row("SELECT max(id) FROM card_versions", [], |r| r.get(0))?;
            rt_store::card_assets::of_version(c, newest)
        })
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "module.risum");
}

#[tokio::test]
async fn st_folder_is_never_written() {
    let (st, _data, store, user) = setup().await;
    let before = listing(st.path());
    import_characters(&store, user, &StFolder::locate(st.path()).unwrap())
        .await
        .unwrap();
    assert_eq!(listing(st.path()), before);
}

#[test]
fn locate_accepts_install_data_and_user_folders() {
    let st = tempfile::tempdir().unwrap();
    let user = st.path().join("data").join("default-user");
    std::fs::create_dir_all(user.join("characters")).unwrap();
    for p in [
        st.path().to_path_buf(),
        st.path().join("data"),
        user.clone(),
    ] {
        assert_eq!(StFolder::locate(&p).unwrap().root(), user);
    }
    assert!(StFolder::locate(st.path().join("nope")).is_err());
}

#[tokio::test]
async fn tag_merger_rules_and_verdicts_carry_over() {
    let (st, _data, store, user) = setup().await;
    std::fs::write(
        st.path().join("settings.json"),
        r##"{"tags":[{"id":"t1","name":"Fantasy"},{"id":"t2","name":"Neko"},{"id":"t3","name":"NSFW"},{"id":"t4","name":"cat girl","color":"#0f0"}],
            "tag_map":{"Ada.png":["t1","t2","t3"]},
            "extension_settings":{"tag_merger":{
                "rules":{"neko":{"action":"merge","to":"Cat Girl","name":"Neko"},
                         "nsfw":{"action":"delete","name":"NSFW"},
                         "dryad":{"action":"merge","to":"Nowhere","name":"Dryad"},
                         "odd":{"action":"rename"}},
                "verdicts":{"catgirl\u0001kitty":{"same":true,"by":"manual"},
                            "elf\u0001fairy":{"same":false,"by":"llm"},
                            "broken":{"same":true}}}}}"##,
    )
    .unwrap();
    let folder = StFolder::locate(st.path()).unwrap();
    let report = import_characters(&store, user, &folder).await.unwrap();
    assert_eq!((report.tag_rules, report.tag_decisions), (2, 2));
    assert!(
        report.notes[0].reason.starts_with("1 Tag Merger rule was"),
        "{:?}",
        report.notes
    );
    let ada_tags = store
        .read(move |c| {
            let id: i64 = c.query_row(
                "SELECT DISTINCT ct.character_id FROM character_tags ct
                 JOIN characters c ON c.id = ct.character_id WHERE c.user_id = ?1",
                [user],
                |r| r.get(0),
            )?;
            library::character_tags(c, id)
        })
        .await
        .unwrap();
    assert_eq!(
        ada_tags,
        ["cat girl", "Fantasy"],
        "Neko merged, NSFW dropped"
    );
    let again = import_characters(&store, user, &folder).await.unwrap();
    assert_eq!(
        (again.tag_rules, again.tag_decisions),
        (0, 0),
        "already here"
    );
    assert_eq!(again.notes.len(), 1, "only the missing target is noted");
}
