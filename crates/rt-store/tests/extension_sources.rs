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

/// What is left of a check that read the installed `clock(1440)` and found
/// an update, when `new` was installed before it ended.
async fn update_after(new: NewExtension, origin: Origin, by_another_admin: bool) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, move |tx| {
            let alice = users::create(tx, "alice", None, Role::User)?.unwrap().id;
            let bob = users::create(tx, "bob", None, Role::User)?.unwrap().id;
            let (old, _) = sources::install(tx, alice, &clock(1440), 0, &Origin::Catalog, "ab")?;
            let read_by_check = sources::due(tx, 0)?.remove(0);
            // The files are always the same, so their hash tells nothing.
            let user = if by_another_admin { bob } else { alice };
            sources::install(tx, user, &new, old.rev, &origin, "ab")?;
            let found = Checked::Update(Newer {
                version: "1.0.0".into(),
                needs: read_by_check.needs.clone(),
                sha256: "ab".into(),
            });
            sources::record(tx, &read_by_check, &found)?;
            let source = extensions::get(tx, alice, "clock")?.source;
            Ok(source.unwrap().update.is_some())
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_check_that_ends_after_the_new_interval_was_installed_leaves_no_update() {
    assert!(!update_after(clock(5), Origin::Catalog, false).await);
}

#[tokio::test]
async fn a_check_that_ends_after_a_new_version_was_installed_leaves_no_update() {
    let mut new = clock(1440);
    new.version = "1.1.0".into();
    assert!(!update_after(new, Origin::Catalog, false).await);
}

#[tokio::test]
async fn a_check_that_ends_after_new_permissions_were_installed_leaves_no_update() {
    let mut new = clock(1440);
    new.needs.push("storage".into());
    assert!(!update_after(new, Origin::Catalog, false).await);
}

#[tokio::test]
async fn a_check_that_ends_after_an_install_from_elsewhere_leaves_no_update() {
    let url = Origin::Url("https://a.example/manifest.json".into());
    assert!(!update_after(clock(1440), url, false).await);
}

#[tokio::test]
async fn a_check_that_ends_after_another_admin_installed_leaves_no_update() {
    assert!(!update_after(clock(1440), Origin::Catalog, true).await);
}

#[tokio::test]
async fn a_check_records_its_update_when_nothing_else_was_installed() {
    assert!(update_after(clock(1440), Origin::Catalog, false).await);
}
