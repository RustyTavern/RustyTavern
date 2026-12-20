// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_core::settings::Scope;
use rt_interop::st::{StFolder, import_all};
use rt_store::{Durability, Store, settings, users};
use serde_json::json;

const SET: &str = r#"{"version":2,"name":"Scene tools","qrList":[
    {"id":1,"label":"Wave","message":"*waves*"},
    {"id":2,"label":"Dice","message":"/setvar key=hp {{roll:d20}} | /echo {{getvar::hp}}","executeOnStartup":true},
    {"id":3,"label":"Go on","message":"/continue"}]}"#;

async fn setup() -> (tempfile::TempDir, tempfile::TempDir, Store, i64, StFolder) {
    let st = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(st.path().join("characters")).unwrap();
    let dir = st.path().join("QuickReplies");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Scene tools.json"), SET).unwrap();
    std::fs::write(dir.join("broken.json"), "{nope").unwrap();
    std::fs::write(dir.join("other.json"), r#"{"name":"not a set"}"#).unwrap();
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
async fn quick_reply_sets_become_global_buttons_and_scripts_are_kept() {
    let (st, _data, store, user, folder) = setup().await;
    let before = std::fs::read(st.path().join("QuickReplies/Scene tools.json")).unwrap();
    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.quick_replies.imported, 3);
    assert_eq!(report.quick_reply_commands, 2);
    for bad in ["QuickReplies/broken.json", "QuickReplies/other.json"] {
        assert!(report.skipped.iter().any(|s| s.path == bad), "{bad}");
    }

    let entries = store
        .read(move |c| settings::scope(c, user, Scope::User))
        .await
        .unwrap();
    let mut buttons: Vec<_> = entries
        .iter()
        .filter(|(k, _)| k.starts_with("quick_reply."))
        .map(|(_, e)| e.value.clone())
        .collect();
    buttons.sort_by_key(|v| v["order"].as_i64());
    assert_eq!(buttons.len(), 3);
    assert_eq!(buttons[0]["label"], "Wave");
    // The script is stored whole with its SillyTavern switch; nothing ran it.
    assert_eq!(
        buttons[1]["text"],
        "/setvar key=hp {{roll:d20}} | /echo {{getvar::hp}}"
    );
    assert_eq!(buttons[1]["st"]["executeOnStartup"], true);
    assert_eq!(buttons[1]["origin"], "st");
    assert_eq!(buttons[2]["set"], "Scene tools");

    // The SillyTavern folder is only read.
    let after = std::fs::read(st.path().join("QuickReplies/Scene tools.json")).unwrap();
    assert_eq!(before, after);
}

#[tokio::test]
async fn a_second_import_keeps_edits_made_since() {
    let (_st, _data, store, user, folder) = setup().await;
    import_all(&store, user, &folder).await.unwrap();
    let (key, entry) = store
        .read(move |c| settings::scope(c, user, Scope::User))
        .await
        .unwrap()
        .into_iter()
        .find(|(_, e)| e.value["label"] == "Wave")
        .unwrap();
    let mut edited = entry.value.clone();
    edited["text"] = json!("*waves twice*");
    let k = key.clone();
    store
        .write(Durability::Full, move |tx| {
            settings::set(tx, user, Scope::User, &k, Some(&edited), entry.rev)
        })
        .await
        .unwrap();

    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.quick_replies.imported, 0);
    assert_eq!(report.quick_replies.unchanged, 3);
    let now = store
        .read(move |c| settings::scope(c, user, Scope::User))
        .await
        .unwrap();
    assert_eq!(now[&key].value["text"], "*waves twice*");
    assert_eq!(now[&key].rev, 2);
}
