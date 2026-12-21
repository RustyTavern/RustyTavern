// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_core::settings::Scope;
use rt_interop::st::{StFolder, import_all};
use rt_store::{Durability, Store, settings, users};

const SETTINGS: &str = r#"{"extension_settings":{"regex":[
    {"id":"one","scriptName":"Strip OOC","findRegex":"/\\(OOC:[^)]*\\)/g","replaceString":"","placement":[1,2],"disabled":false,"promptOnly":true},
    {"id":"two","scriptName":"Look ahead","findRegex":"/a(?=b)/g","placement":[2]},
    {"id":"three","scriptName":"Off","findRegex":"/x/","replaceString":"y","placement":[2],"disabled":true,"runOnEdit":true}
]}}"#;

#[tokio::test]
async fn global_scripts_import_from_settings_once_and_the_file_is_not_changed() {
    let st = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(st.path().join("characters")).unwrap();
    std::fs::write(st.path().join("settings.json"), SETTINGS).unwrap();
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let user = store
        .write(Durability::Full, |tx| {
            Ok(users::create(tx, "default", None, users::Role::Admin)?.unwrap())
        })
        .await
        .unwrap()
        .id;
    let folder = StFolder::locate(st.path()).unwrap();

    let report = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(report.regex_scripts.imported, 2);
    // The look-ahead cannot run here, so it is listed with the reason.
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.reason.starts_with("Look ahead: The pattern is not valid")),
        "{:?}",
        report.notes
    );
    let entries = store
        .read(move |c| settings::scope(c, user, Scope::User))
        .await
        .unwrap();
    let one = &entries["regex_script.one"].value;
    assert_eq!(one["pattern"], "\\(OOC:[^)]*\\)");
    assert_eq!(one["prompt_only"], true);
    assert_eq!(one["origin"], "st");
    let three = &entries["regex_script.three"].value;
    assert_eq!(three["enabled"], false);
    assert_eq!(three["st"]["runOnEdit"], true);
    assert!(three["order"].as_i64() > one["order"].as_i64());

    let again = import_all(&store, user, &folder).await.unwrap();
    assert_eq!(again.regex_scripts.imported, 0);
    assert_eq!(again.regex_scripts.unchanged, 2);
    assert_eq!(
        std::fs::read_to_string(st.path().join("settings.json")).unwrap(),
        SETTINGS
    );
}
