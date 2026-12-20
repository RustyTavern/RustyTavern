// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_interop::st::{StFolder, import_all};
use rt_store::{Durability, Store, users};

const WORLD: &str =
    r#"{"entries":{"0":{"key":["castle"],"content":"A castle.","zz_unknown":1}},"name":"Lore"}"#;
const OAI: &str = r#"{"temperature":0.8,"reverse_proxy":"https://proxy.example","proxy_password":"hunter2","prompts":[]}"#;
const INSTRUCT: &str = r#"{"name":"Plain","input_sequence":"User: "}"#;

fn st_folder(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("characters")).unwrap();
    for (d, f, body) in [
        ("worlds", "Lore.json", WORLD),
        ("worlds", "broken.json", "{nope"),
        ("OpenAI Settings", "Default.json", OAI),
        ("instruct", "Plain.json", INSTRUCT),
    ] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
        std::fs::write(dir.join(d).join(f), body).unwrap();
    }
    std::fs::create_dir_all(dir.join("User Avatars")).unwrap();
    std::fs::write(dir.join("User Avatars").join("me.png"), b"avatar bytes").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"power_user":{"personas":{"me.png":"Me","alt.png":"Alt"},
            "persona_descriptions":{"me.png":{"description":"A traveler.","position":0,"depth":2}},
            "default_persona":"me.png"}}"#,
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

#[tokio::test]
async fn imports_lore_presets_and_personas() {
    let (_st, _data, store, user, folder) = setup().await;
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.lorebooks.imported, 1);
    assert_eq!(report.presets.imported, 2);
    assert_eq!(report.personas.imported, 2);
    assert!(
        report
            .skipped
            .iter()
            .any(|s| s.path == "worlds/broken.json")
    );
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.reason.contains("proxy_password"))
    );

    let (world, oai, kind, persona) = store
        .read(|c| {
            Ok((
                c.query_row("SELECT data FROM lorebooks WHERE name = 'Lore'", [], |r| r.get::<_, String>(0))?,
                c.query_row("SELECT data FROM presets WHERE name = 'Default'", [], |r| r.get::<_, String>(0))?,
                c.query_row("SELECT kind FROM presets WHERE name = 'Plain'", [], |r| r.get::<_, String>(0))?,
                c.query_row(
                    "SELECT description, is_default, avatar_hash IS NOT NULL, settings FROM personas WHERE name = 'Me'",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?)),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(world, WORLD, "World Info kept byte for byte");
    assert!(!oai.contains("hunter2"), "credentials are never imported");
    assert!(oai.contains("reverse_proxy"));
    assert_eq!(kind, "instruct");
    assert_eq!(persona.0, "A traveler.");
    assert!(persona.1 && persona.2);
    assert_eq!(persona.3, r#"{"position":0,"depth":2}"#);
}

#[tokio::test]
async fn changed_source_updates_unedited_records_and_keeps_edited_ones() {
    let (st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();
    let again = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(again.lorebooks.unchanged, 1);
    assert_eq!(again.presets.unchanged, 2);
    assert_eq!(again.personas.unchanged, 2);

    // Edited in RustyTavern: the instruct preset. Changed in ST: both files.
    store
        .write(Durability::Full, |tx| {
            tx.execute("UPDATE presets SET rev = rev + 1 WHERE name = 'Plain'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    std::fs::write(
        st.path().join("worlds").join("Lore.json"),
        WORLD.replace("A castle.", "A ruin."),
    )
    .unwrap();
    std::fs::write(
        st.path().join("instruct").join("Plain.json"),
        INSTRUCT.replace("User", "Human"),
    )
    .unwrap();

    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.lorebooks.updated, 1);
    assert_eq!(
        report.presets.imported, 1,
        "the edited preset gets a separate copy"
    );
    let (books, plains) = store
        .read(|c| {
            Ok((
                c.query_row("SELECT COUNT(*) FROM lorebooks", [], |r| r.get::<_, i64>(0))?,
                c.query_row(
                    "SELECT COUNT(*) FROM presets WHERE name = 'Plain'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(books, 1);
    assert_eq!(plains, 2);
}
