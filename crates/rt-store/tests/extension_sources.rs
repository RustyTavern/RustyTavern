// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a check for updates records about an installed extension (EXT-06).

use rt_store::extension_sources::{self as sources, Checked, Newer, Origin};
use rt_store::extensions::{self, NewExtension};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store};

fn clock(every_minutes: i64) -> NewExtension {
    NewExtension {
        id: "clock".into(),
        name: "Clock".into(),
        version: "1.0.0".into(),
        description: String::new(),
        author: String::new(),
        every_minutes: Some(every_minutes),
        needs: vec!["server".into(), "hook:schedule".into()],
        code: String::new(),
        server: Some("wasm".into()),
        st: None,
    }
}

#[tokio::test]
async fn a_check_that_ends_after_the_new_interval_was_installed_leaves_no_update() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let source = store
        .write(Durability::Full, |tx| {
            let user = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let (old, _) = sources::install(tx, user, &clock(1440), 0, &Origin::Catalog, "ab")?;
            let read_by_check = sources::due(tx, 0)?.remove(0);
            // The same version and files, so only the interval tells them apart.
            sources::install(tx, user, &clock(5), old.rev, &Origin::Catalog, "ab")?;
            let found = Checked::Update(Newer {
                version: "1.0.0".into(),
                needs: read_by_check.needs.clone(),
                sha256: "ab".into(),
            });
            sources::record(tx, &read_by_check, &found)?;
            Ok(extensions::get(tx, user, "clock")?.source)
        })
        .await
        .unwrap();
    assert_eq!(source.unwrap().update, None);
}
