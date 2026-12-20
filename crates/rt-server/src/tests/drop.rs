// SPDX-License-Identifier: AGPL-3.0-or-later

//! The drop folder (LIB-05): a dropped card is imported and the file
//! moved; the same card again is matched, and a changed one waits as an
//! update for the character it matches.

use serde_json::{Value, json};

use super::*;

fn card(description: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "spec": "chara_card_v2",
        "spec_version": "2.0",
        "data": {"name": "Aria", "creator": "someone", "description": description, "first_mes": "Hello there."}
    }))
    .unwrap()
}

async fn inbox(h: &Harness) -> Vec<Value> {
    let (_, _, j) = send(&h.app, get("/api/inbox", None)).await;
    j["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn dropped_cards_are_imported_matched_or_offered_as_updates() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let handle = h
        .store
        .read(move |c| Ok(rt_store::users::by_id(c, me)?.unwrap().handle))
        .await
        .unwrap();
    let dir = crate::drop::folder(h.store.data_dir(), &handle).unwrap();
    assert!(crate::drop::folder(h.store.data_dir(), "..").is_none());
    let (_, _, j) = send(&h.app, get("/api/inbox", None)).await;
    assert_eq!(
        j["drop_folder"],
        json!(dir.display().to_string()),
        "the page shows where to drop"
    );

    // Nothing there yet: the folder is made.
    assert_eq!(
        crate::drop::scan_once(&h.state, std::time::Duration::ZERO).await,
        0
    );
    assert!(dir.is_dir());
    std::fs::write(dir.join("aria.json"), card("A traveling bard.")).unwrap();
    std::fs::write(dir.join("notes.txt"), "not a card").unwrap();
    std::fs::write(dir.join("broken.json"), "{not json").unwrap();
    // Still being copied, as far as the watcher can tell.
    assert_eq!(
        crate::drop::scan_once(&h.state, std::time::Duration::from_secs(3600)).await,
        0
    );
    assert_eq!(
        crate::drop::scan_once(&h.state, std::time::Duration::ZERO).await,
        2
    );
    assert!(dir.join("imported").join("aria.json").is_file());
    assert!(
        dir.join("notes.txt").is_file(),
        "other files are left alone"
    );
    crate::inbox::drain(&h.state).await;
    let items = inbox(&h).await;
    let aria = items.iter().find(|i| i["url"] == "drop:aria.json").unwrap();
    assert_eq!(aria["status"], "imported", "{items:?}");
    let character = aria["character_id"].as_i64().unwrap();
    let broken = items
        .iter()
        .find(|i| i["url"] == "drop:broken.json")
        .unwrap();
    assert_eq!(broken["status"], "failed");
    assert!(
        broken["message"]
            .as_str()
            .unwrap()
            .contains("not a character card")
    );

    // The same card again: matched, nothing new.
    std::fs::write(dir.join("aria.json"), card("A traveling bard.")).unwrap();
    crate::drop::scan_once(&h.state, std::time::Duration::ZERO).await;
    assert!(dir.join("imported").join("aria (2).json").is_file());
    crate::inbox::drain(&h.state).await;
    let items = inbox(&h).await;
    assert_eq!(items[0]["status"], "existing", "{items:?}");
    assert_eq!(items[0]["character_id"], character);
    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{character}/remote-update"), None),
    )
    .await;
    assert!(u["update"].is_null());

    // A changed copy: offered as an update, which can be accepted.
    std::fs::write(
        dir.join("aria v2.json"),
        card("A traveling bard, now retired."),
    )
    .unwrap();
    crate::drop::scan_once(&h.state, std::time::Duration::ZERO).await;
    crate::inbox::drain(&h.state).await;
    let items = inbox(&h).await;
    assert_eq!(items[0]["status"], "existing");
    assert!(items[0]["message"].as_str().unwrap().contains("update"));
    let (s, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{character}/remote-update"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{u}");
    assert_eq!(u["update"]["changes"][0]["field"], "description", "{u}");
    let (_, _, c) = send(&h.app, get(&format!("/api/characters/{character}"), None)).await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{character}/remote-update/accept"),
            json!({"op_id": "op-drop-acc1", "base_rev": c["rev"], "update_id": u["update"]["id"]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, c) = send(&h.app, get(&format!("/api/characters/{character}"), None)).await;
    assert!(c.to_string().contains("now retired"), "{c}");

    // Deleting instead of keeping, when the user asks for it.
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/settings",
            json!({"op_id": "op-set-drop1", "changes": [{"scope": "user", "key": "library.drop_after", "value": "delete", "base_rev": 0}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    std::fs::write(dir.join("other.json"), card("Another.")).unwrap();
    crate::drop::scan_once(&h.state, std::time::Duration::ZERO).await;
    assert!(!dir.join("other.json").exists());
    assert!(!dir.join("imported").join("other.json").exists());
}
