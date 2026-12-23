// SPDX-License-Identifier: AGPL-3.0-or-later

//! Chat folders, collections and the chat index (CHAT-11).

use rt_store::chats::{self, AuthorKind, ChatKind, NewChat, NewMessage, Part, PartKind};
use serde_json::{Value, json};

use super::*;

/// Chats titled `Chat 0`, `Chat 1`, ..., each a second newer than the last,
/// with `messages` messages.
async fn seed(h: &Harness, chats: i64, messages: i64) -> Vec<i64> {
    let me = local_user_id(&h.store).await;
    h.store
        .write(Durability::Full, move |tx| {
            (0..chats)
                .map(|i| {
                    let id = chats::create_chat(
                        tx,
                        &NewChat {
                            user_id: me,
                            kind: ChatKind::Solo,
                            group_id: None,
                            title: &format!("Chat {i}"),
                            metadata: None,
                            created_at: 1000 + i,
                        },
                    )?;
                    for m in 0..messages {
                        chats::append_message(
                            tx,
                            id,
                            &NewMessage {
                                author_kind: AuthorKind::User,
                                author_id: None,
                                author_name: "me",
                                hidden: false,
                                swipes: vec![vec![Part {
                                    kind: PartKind::Text,
                                    content: "å long line of talk ".repeat(40),
                                }]],
                                active_swipe: 0,
                                extra: None,
                                import_raw: None,
                                created_at: 1000 + i + m,
                            },
                        )?;
                    }
                    Ok(id)
                })
                .collect()
        })
        .await
        .unwrap()
}

async fn post(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    let (s, _, j) = send(&h.app, post_local(path, body)).await;
    (s, j)
}

async fn ok(h: &Harness, path: &str, body: Value) -> Value {
    let (s, j) = post(h, path, body).await;
    assert_eq!(s, StatusCode::OK, "{path}: {j}");
    j
}

async fn index(h: &Harness) -> Value {
    let (s, _, j) = send(&h.app, get("/api/chats/index", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

fn chat(index: &Value, id: i64) -> Value {
    index["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("chat {id} is not in the index"))
        .clone()
}

fn at(chats: &[(i64, i64)]) -> Value {
    chats
        .iter()
        .map(|(id, rev)| json!({"id": id, "base_rev": rev}))
        .collect()
}

#[tokio::test]
async fn chats_go_in_one_folder_and_any_number_of_collections() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 3, 1).await;
    let before = index(&h).await;
    let folder = |op: &str, name: &str| json!({"op_id": op, "name": name});
    let a = ok(&h, "/api/chat-folders", folder("op-cs-f1", " Sea ")).await;
    assert_eq!(a["name"], "Sea");
    let b = ok(&h, "/api/chat-folders", folder("op-cs-f2", "Land")).await;
    let x = ok(&h, "/api/chat-collections", folder("op-cs-c1", "Best")).await;
    let y = ok(&h, "/api/chat-collections", folder("op-cs-c2", "Long")).await;

    let body = json!({"op_id": "op-cs-move-1", "chats": at(&[(c[0], 0), (c[1], 0), (c[0], 0)]), "change": {"op": "move", "folder_id": a["id"]}});
    let first = ok(&h, "/api/chats/organize", body.clone()).await;
    assert_eq!(first["places"].as_array().unwrap().len(), 2);
    // The answer was lost and the client sends it again.
    assert_eq!(ok(&h, "/api/chats/organize", body).await, first);

    for (i, shelf) in [&x, &y].into_iter().enumerate() {
        ok(&h, "/api/chats/organize", json!({"op_id": format!("op-cs-collect-{i}"), "chats": at(&[(c[0], 1 + i as i64)]), "change": {"op": "collect", "collection_id": shelf["id"]}})).await;
    }
    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-move-2", "chats": at(&[(c[0], 3)]), "change": {"op": "move", "folder_id": b["id"]}})).await;

    let now = index(&h).await;
    let moved = chat(&now, c[0]);
    assert_eq!(moved["folder_id"], b["id"], "a chat is in one folder");
    assert_eq!(moved["collection_ids"], json!([x["id"], y["id"]]));
    assert_eq!(moved["place_rev"], 4);
    // Filing a chat is not activity in it.
    for k in ["rev", "updated_at"] {
        assert_eq!(moved[k], chat(&before, c[0])[k], "{k}");
    }
    assert_eq!(chat(&now, c[2]), chat(&before, c[2]));
    let names = |k: &str| -> Vec<Value> {
        now[k]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].clone())
            .collect()
    };
    assert_eq!(names("folders"), ["Land", "Sea"]);
    assert_eq!(names("collections"), ["Best", "Long"]);

    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-drop", "chats": at(&[(c[0], 4)]), "change": {"op": "uncollect", "collection_id": x["id"]}})).await;
    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-out", "chats": at(&[(c[0], 5)]), "change": {"op": "move", "folder_id": null}})).await;
    let out = chat(&index(&h).await, c[0]);
    assert_eq!(
        (&out["folder_id"], &out["collection_ids"]),
        (&Value::Null, &json!([y["id"]]))
    );

    // Another device learns all of it from the event log.
    let (_, _, j) = send(&h.app, get("/api/sync?since=0", None)).await;
    let events = j["events"].as_array().unwrap();
    let last = events.iter().rfind(|e| e["kind"] == "chat_places").unwrap();
    assert_eq!(last["payload"]["places"][0]["place_rev"], 6);
    assert_eq!(last["payload"]["places"][0]["chat_id"], c[0]);
    assert!(
        events
            .iter()
            .any(|e| e["kind"] == "chat_folder" && e["payload"]["shelf"]["name"] == "Land")
    );
}

#[tokio::test]
async fn a_request_that_cannot_finish_moves_no_chat() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 2, 1).await;
    let f = ok(
        &h,
        "/api/chat-folders",
        json!({"op_id": "op-cs-folder", "name": "Sea"}),
    )
    .await;
    let to = json!({"op": "move", "folder_id": f["id"]});
    ok(
        &h,
        "/api/chats/organize",
        json!({"op_id": "op-cs-other", "chats": at(&[(c[1], 0)]), "change": to}),
    )
    .await;
    let before = index(&h).await;
    let cases = [
        // The second chat was moved elsewhere since.
        (
            at(&[(c[0], 0), (c[1], 0)]),
            to.clone(),
            StatusCode::CONFLICT,
        ),
        (
            at(&[(c[0], 0), (999, 0)]),
            to.clone(),
            StatusCode::NOT_FOUND,
        ),
        (json!([]), to, StatusCode::BAD_REQUEST),
        (
            at(&[(c[0], 0)]),
            json!({"op": "move", "folder_id": 99}),
            StatusCode::NOT_FOUND,
        ),
        // A folder is not a collection, whatever its id.
        (
            at(&[(c[0], 0)]),
            json!({"op": "collect", "collection_id": f["id"]}),
            StatusCode::NOT_FOUND,
        ),
    ];
    for (i, (chats, change, want)) in cases.into_iter().enumerate() {
        let (s, j) = post(
            &h,
            "/api/chats/organize",
            json!({"op_id": format!("op-cs-bad-{i}"), "chats": chats, "change": change}),
        )
        .await;
        assert_eq!(s, want, "case {i}: {j}");
        assert_eq!(index(&h).await, before, "case {i}");
    }
}

#[tokio::test]
async fn deleting_a_folder_or_collection_keeps_its_chats() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 2, 1).await;
    for (n, (path, kind, key)) in [
        ("/api/chat-folders", "chat_folder", "folder_id"),
        ("/api/chat-collections", "chat_collection", "collection_ids"),
    ]
    .into_iter()
    .enumerate()
    {
        let shelf = ok(
            &h,
            path,
            json!({"op_id": format!("op-cs-new-{n}"), "name": "Sea"}),
        )
        .await;
        let id = &shelf["id"];
        let change = if n == 0 {
            json!({"op": "move", "folder_id": id})
        } else {
            json!({"op": "collect", "collection_id": id})
        };
        let rev = chat(&index(&h).await, c[0])["place_rev"].as_i64().unwrap();
        ok(&h, "/api/chats/organize", json!({"op_id": format!("op-cs-put-{n}"), "chats": at(&[(c[0], rev)]), "change": change})).await;
        let kept = chat(&index(&h).await, c[0]);

        let rename = |op: String, rev: i64| json!({"op_id": op, "name": "Ocean", "base_rev": rev});
        let url = format!("{path}/{id}/rename");
        ok(&h, &url, rename(format!("op-cs-ren-{n}"), 1)).await;
        let (s, _) = post(&h, &url, rename(format!("op-cs-stale-{n}"), 1)).await;
        assert_eq!(s, StatusCode::CONFLICT);

        let target =
            |op: String, rev: i64| json!({"op_id": op, "kind": kind, "id": id, "base_rev": rev});
        let (s, _) = post(&h, "/api/trash/delete", target(format!("op-cs-old-{n}"), 1)).await;
        assert_eq!(s, StatusCode::CONFLICT);
        ok(&h, "/api/trash/delete", target(format!("op-cs-del-{n}"), 2)).await;
        let gone = index(&h).await;
        assert_eq!(gone["chats"].as_array().unwrap().len(), 2);
        assert_ne!(chat(&gone, c[0])[key], kept[key]);
        let (s, _) = post(&h, &url, rename(format!("op-cs-gone-{n}"), 3)).await;
        assert_eq!(s, StatusCode::NOT_FOUND);

        ok(
            &h,
            "/api/trash/restore",
            target(format!("op-cs-back-{n}"), 0),
        )
        .await;
        assert_eq!(
            chat(&index(&h).await, c[0]),
            kept,
            "restoring brings its chats back"
        );

        ok(
            &h,
            "/api/trash/delete",
            target(format!("op-cs-del2-{n}"), 4),
        )
        .await;
        let j = ok(
            &h,
            "/api/trash/purge",
            target(format!("op-cs-purge-{n}"), 0),
        )
        .await;
        assert_eq!(j["purged"], true);
        assert_eq!(index(&h).await["chats"].as_array().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn several_chats_go_to_the_trash_together_or_not_at_all() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 3, 1).await;
    let revs = index(&h).await;
    let rev = |id: i64| chat(&revs, id)["rev"].as_i64().unwrap();
    let f = ok(
        &h,
        "/api/chat-folders",
        json!({"op_id": "op-cs-folder", "name": "Sea"}),
    )
    .await;
    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-move", "chats": at(&[(c[0], 0)]), "change": {"op": "move", "folder_id": f["id"]}})).await;

    let (s, _) = post(
        &h,
        "/api/chats/trash",
        json!({"op_id": "op-cs-t1", "chats": at(&[(c[0], rev(c[0])), (c[1], 77)])}),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(index(&h).await["chats"].as_array().unwrap().len(), 3);

    let body = json!({"op_id": "op-cs-t2", "chats": at(&[(c[0], rev(c[0])), (c[1], rev(c[1]))])});
    for _ in 0..2 {
        assert_eq!(ok(&h, "/api/chats/trash", body.clone()).await["trashed"], 2);
    }
    assert_eq!(index(&h).await["chats"].as_array().unwrap().len(), 1);
    ok(
        &h,
        "/api/trash/restore",
        json!({"op_id": "op-cs-t3", "kind": "chat", "id": c[0]}),
    )
    .await;
    assert_eq!(chat(&index(&h).await, c[0])["folder_id"], f["id"]);
}

#[tokio::test]
async fn a_copy_of_a_chat_stays_in_its_folder_and_collections() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 1, 2).await;
    let f = ok(
        &h,
        "/api/chat-folders",
        json!({"op_id": "op-cs-folder", "name": "Sea"}),
    )
    .await;
    let k = ok(
        &h,
        "/api/chat-collections",
        json!({"op_id": "op-cs-coll", "name": "Best"}),
    )
    .await;
    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-m1", "chats": at(&[(c[0], 0)]), "change": {"op": "move", "folder_id": f["id"]}})).await;
    ok(&h, "/api/chats/organize", json!({"op_id": "op-cs-m2", "chats": at(&[(c[0], 1)]), "change": {"op": "collect", "collection_id": k["id"]}})).await;
    let copy = ok(
        &h,
        &format!("/api/chats/{}/duplicate", c[0]),
        json!({"op_id": "op-cs-dup"}),
    )
    .await;
    let copy = chat(&index(&h).await, copy["chat_id"].as_i64().unwrap());
    assert_eq!(copy["folder_id"], f["id"]);
    assert_eq!(copy["collection_ids"], json!([k["id"]]));
}

#[tokio::test]
async fn another_account_sees_and_changes_none_of_it() {
    let h = harness(AuthMode::Required).await;
    add_user(&h.store, "ann", "pw-ann-long-1").await;
    add_user(&h.store, "bob", "pw-bob-long-1").await;
    let (_, ann) = login(&h.app, "ann", "pw-ann-long-1").await;
    let (_, bob) = login(&h.app, "bob", "pw-bob-long-1").await;
    let as_user =
        |path: &str, body: Value, who: &Option<String>| post_json(path, body, true, who.as_deref());
    let (s, _, f) = send(
        &h.app,
        as_user(
            "/api/chat-folders",
            json!({"op_id": "op-cs-ann", "name": "Private"}),
            &ann,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{f}");
    let (_, _, j) = send(&h.app, get("/api/chats/index", bob.as_deref())).await;
    assert_eq!(j["folders"], json!([]));
    let url = format!("/api/chat-folders/{}/rename", f["id"]);
    let (s, _, _) = send(
        &h.app,
        as_user(
            &url,
            json!({"op_id": "op-cs-bob", "name": "Mine", "base_rev": 1}),
            &bob,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_index_stays_small_with_many_chats() {
    let h = harness(AuthMode::Local).await;
    let c = seed(&h, 600, 2).await;
    let j = index(&h).await;
    let rows = j["chats"].as_array().unwrap();
    assert_eq!(rows.len(), 600, "no page limit");
    assert_eq!(rows[0]["id"], *c.last().unwrap(), "most recent first");
    assert_eq!(rows[0]["message_count"], 2);
    assert_eq!(
        rows[0]["last_preview"].as_str().unwrap().chars().count(),
        80
    );
    let bytes = j.to_string().len();
    assert!(bytes < 600 * 320, "{bytes} bytes for 600 chats");
}
