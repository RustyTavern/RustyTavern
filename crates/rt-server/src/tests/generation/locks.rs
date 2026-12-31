// SPDX-License-Identifier: AGPL-3.0-or-later

//! Connections and presets locked to a character, group or chat (GEN-07),
//! against two stand-in backends so each test can tell which one a reply
//! went to.

use super::*;

/// Two backends: "Alpha" is the first connection (the default), "Beta" the
/// second. Beta waits `beta_delay_ms` before each token.
async fn two(beta_delay_ms: u64) -> (Gen, FakeKobold, i64, i64) {
    let alpha = FakeKobold::start(&["from-alpha"], Duration::from_millis(1)).await;
    let url = alpha.url();
    let g = setup_at(alpha, &url, json!({"name": "Alpha"})).await;
    let beta = FakeKobold::start(&["from", "-beta"], Duration::from_millis(beta_delay_ms)).await;
    let b = add_connection(&g, "op-lk-beta", &beta.url(), "Beta").await;
    let a = connection_named(&g, "Alpha").await;
    (g, beta, a, b)
}

async fn add_connection(g: &Gen, op: &str, url: &str, name: &str) -> i64 {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": format!("{op}-ap"), "url": url}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/connections",
            json!({"op_id": op, "url": url, "name": name}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j["id"].as_i64().unwrap()
}

async fn connection_named(g: &Gen, name: &str) -> i64 {
    let (_, _, j) = send(&g.h.app, get("/api/connections", None)).await;
    j.as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no connection {name}: {j}"))["id"]
        .as_i64()
        .unwrap()
}

async fn set(g: &Gen, op: &str, scope: &str, key: &str, value: Value) {
    let (_, _, cur) = send(&g.h.app, get(&format!("/api/settings?scope={scope}"), None)).await;
    let base = cur["entries"][key]["rev"].as_i64().unwrap_or(0);
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/settings",
            json!({"op_id": op, "changes": [{"scope": scope, "key": key, "value": value, "base_rev": base}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

async fn shown(g: &Gen, chat: i64) -> Value {
    let (s, _, j) = send(
        &g.h.app,
        get(&format!("/api/chats/{chat}/connection"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

/// Asks for a reply and returns the finished job.
async fn reply(g: &Gen, chat: i64, op: &str) -> Value {
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{chat}/generate"),
            json!({"op_id": op, "kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.finished(j["id"].as_i64().unwrap()).await
}

async fn character_of(g: &Gen, chat: i64) -> i64 {
    let v = chat_view(g, chat).await;
    v["members"][0]["character_id"].as_i64().unwrap()
}

#[tokio::test]
async fn the_most_specific_lock_wins_and_generation_uses_it() {
    let (g, beta, a, b) = two(1).await;
    let character = character_of(&g, g.chat).await;
    let other = solo_chat(&g, "op-lk-chat2", character).await;

    // Nothing set: the first connection is the default.
    let v = shown(&g, g.chat).await;
    assert_eq!(v["connection"]["id"], a, "{v}");
    assert_eq!(v["connection"]["from"], "fallback");
    let done = reply(&g, g.chat, "op-lk-gen01").await;
    assert_eq!(done["connection_id"], a);
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (1, 0));

    // The user default.
    set(&g, "op-lk-set01", "user", "connection", json!(b)).await;
    let v = shown(&g, g.chat).await;
    assert_eq!(
        (
            v["connection"]["id"].as_i64(),
            v["connection"]["from"].as_str()
        ),
        (Some(b), Some("user"))
    );

    // A character lock beats the user default, in every chat with them.
    set(&g, "op-lk-set02", "user", "connection", json!(a)).await;
    set(
        &g,
        "op-lk-set03",
        &format!("character:{character}"),
        "connection",
        json!(b),
    )
    .await;
    for chat in [g.chat, other] {
        let v = shown(&g, chat).await;
        assert_eq!(v["connection"]["id"], b, "{v}");
        assert_eq!(v["connection"]["from"], "character");
        assert_eq!(v["connection"]["name"], "Beta");
        assert_eq!(v["connection"]["default"]["name"], "Alpha");
    }
    reply(&g, g.chat, "op-lk-gen02").await;
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (1, 1));

    // A chat lock beats the character, and changes no other chat.
    set(
        &g,
        "op-lk-set04",
        &format!("chat:{}", g.chat),
        "connection",
        json!(a),
    )
    .await;
    let v = shown(&g, g.chat).await;
    assert_eq!(
        (
            v["connection"]["id"].as_i64(),
            v["connection"]["from"].as_str()
        ),
        (Some(a), Some("chat"))
    );
    let v = shown(&g, other).await;
    assert_eq!(
        (
            v["connection"]["id"].as_i64(),
            v["connection"]["from"].as_str()
        ),
        (Some(b), Some("character"))
    );
    let done = reply(&g, g.chat, "op-lk-gen03").await;
    assert_eq!(done["connection_id"], a);
    let done = reply(&g, other, "op-lk-gen04").await;
    assert_eq!(done["connection_id"], b);
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (2, 2));
    let text = g.message(done["message_id"].as_i64().unwrap()).await;
    assert_eq!(text["parts"][0]["content"], "from-beta");

    // Clearing the chat lock falls back to the character's.
    set(
        &g,
        "op-lk-set05",
        &format!("chat:{}", g.chat),
        "connection",
        Value::Null,
    )
    .await;
    assert_eq!(shown(&g, g.chat).await["connection"]["from"], "character");
}

#[tokio::test]
async fn a_group_lock_beats_a_member_lock_and_presets_follow_the_same_order() {
    let (g, beta, a, b) = two(1).await;
    let me = g.me;
    let chat = g.chat;
    let character = character_of(&g, chat).await;
    let group =
        g.h.store
            .write(Durability::Full, move |tx| {
                tx.execute(
                    "INSERT INTO chat_groups (user_id, name, created_at) VALUES (?1, 'Party', 0)",
                    [me],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute("UPDATE chats SET group_id = ?1 WHERE id = ?2", [id, chat])?;
                Ok(id)
            })
            .await
            .unwrap();
    set(
        &g,
        "op-lg-set01",
        &format!("character:{character}"),
        "connection",
        json!(a),
    )
    .await;
    set(
        &g,
        "op-lg-set02",
        &format!("group:{group}"),
        "connection",
        json!(b),
    )
    .await;
    let v = shown(&g, chat).await;
    assert_eq!(
        (
            v["connection"]["id"].as_i64(),
            v["connection"]["from"].as_str()
        ),
        (Some(b), Some("group"))
    );
    assert_eq!(
        v["scopes"],
        json!([
            "user",
            format!("character:{character}"),
            format!("group:{group}"),
            format!("chat:{chat}")
        ])
    );
    reply(&g, chat, "op-lg-gen01").await;
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (0, 1));

    // Presets: the chat's beats the group's, which beats the user's.
    let mut ids = Vec::new();
    for (i, (name, temp)) in [("Cool", 0.2), ("Warm", 1.3), ("Hot", 1.9)]
        .into_iter()
        .enumerate()
    {
        let (_, _, p) = send(
            &g.h.app,
            post_local(
                "/api/presets",
                json!({"op_id": format!("op-lg-pre{i}"), "name": name}),
            ),
        )
        .await;
        let pid = p["id"].as_i64().unwrap();
        set(
            &g,
            &format!("op-lg-ps{i}"),
            &format!("preset:{pid}"),
            "samplers",
            json!({"temperature": temp}),
        )
        .await;
        ids.push(pid);
    }
    set(&g, "op-lg-set03", "user", "preset", json!(ids[0])).await;
    set(
        &g,
        "op-lg-set04",
        &format!("group:{group}"),
        "preset",
        json!(ids[1]),
    )
    .await;
    let v = shown(&g, chat).await;
    assert_eq!(
        (v["preset"]["name"].as_str(), v["preset"]["from"].as_str()),
        (Some("Warm"), Some("group"))
    );
    reply(&g, chat, "op-lg-gen02").await;
    assert_eq!(beta.requests()[1]["temperature"], 1.3);
    set(
        &g,
        "op-lg-set05",
        &format!("chat:{chat}"),
        "preset",
        json!(ids[2]),
    )
    .await;
    let v = shown(&g, chat).await;
    assert_eq!(
        (v["preset"]["name"].as_str(), v["preset"]["from"].as_str()),
        (Some("Hot"), Some("chat"))
    );
    reply(&g, chat, "op-lg-gen03").await;
    assert_eq!(beta.requests()[2]["temperature"], 1.9);
}

#[tokio::test]
async fn a_queued_reply_keeps_the_connection_it_was_queued_with() {
    // Beta is slow, so the second job waits behind the first.
    let (g, beta, a, b) = two(150).await;
    let character = character_of(&g, g.chat).await;
    let other = solo_chat(&g, "op-lq-chat2", character).await;
    set(
        &g,
        "op-lq-set01",
        &format!("character:{character}"),
        "connection",
        json!(b),
    )
    .await;
    let mut ids = Vec::new();
    for (i, chat) in [g.chat, other].into_iter().enumerate() {
        let (s, _, j) = send(
            &g.h.app,
            post_local(
                &format!("/api/chats/{chat}/generate"),
                json!({"op_id": format!("op-lq-gen0{i}"), "kind": "new"}),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        ids.push(j["id"].as_i64().unwrap());
    }
    assert_eq!(g.job(ids[1]).await["status"], "queued");
    // Moving the lock while it waits changes nothing for that job.
    set(
        &g,
        "op-lq-set02",
        &format!("chat:{other}"),
        "connection",
        json!(a),
    )
    .await;
    for id in &ids {
        let done = g.finished(*id).await;
        assert_eq!(done["status"], "done", "{done}");
        assert_eq!(done["connection_id"], b);
    }
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (0, 2));
    // The next reply in that chat uses the new lock.
    let done = reply(&g, other, "op-lq-gen03").await;
    assert_eq!(done["connection_id"], a);
}

#[tokio::test]
async fn a_deleted_lock_fails_with_its_name_and_the_default_and_is_never_swapped() {
    let (g, beta, a, b) = two(1).await;
    set(
        &g,
        "op-ld-set01",
        &format!("chat:{}", g.chat),
        "connection",
        json!(b),
    )
    .await;
    let (_, _, conn) = send(&g.h.app, get("/api/connections", None)).await;
    let rev = conn
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == b)
        .unwrap()["rev"]
        .clone();
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            "/api/trash/delete",
            json!({"op_id": "op-ld-del01", "kind": "connection", "id": b, "base_rev": rev}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let v = shown(&g, g.chat).await;
    assert_eq!(v["connection"]["available"], false, "{v}");
    assert_eq!(v["connection"]["name"], "Beta");
    assert_eq!(v["connection"]["default"]["id"], a);

    let (s, _, e) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/generate", g.chat),
            json!({"op_id": "op-ld-gen01", "kind": "new"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    let msg = e["message"].as_str().unwrap();
    assert!(msg.contains("\"Beta\""), "{msg}");
    assert!(msg.contains("set on this chat"), "{msg}");
    assert!(msg.contains("deleted"), "{msg}");
    assert!(msg.contains("\"Alpha\""), "{msg}");
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (0, 0));

    // The default is one request away, and only for that reply.
    let (s, _, j) = send(
        &g.h.app,
        post_local(
            &format!("/api/chats/{}/generate", g.chat),
            json!({"op_id": "op-ld-gen02", "kind": "new", "connection_id": a}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let done = g.finished(j["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(g.fake.requests().len(), 1);
    assert_eq!(shown(&g, g.chat).await["connection"]["id"], b);
}

#[tokio::test]
async fn an_unreachable_lock_fails_the_reply_with_its_name_and_the_default() {
    let (g, beta, _a, _b) = two(1).await;
    let character = character_of(&g, g.chat).await;
    let dead = add_connection(&g, "op-lu-dead", &beta.url(), "Gone box").await;
    let uid = g.me;
    // Point it where nothing listens, after the probe that saving it needs.
    g.h.store
        .write(Durability::Full, move |tx| {
            tx.execute(
                "UPDATE api_servers SET base_url = 'http://127.0.0.1:9/'
                 WHERE id = (SELECT server_id FROM connections WHERE id = ?1) AND user_id = ?2",
                [dead, uid],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    send(
        &g.h.app,
        post_local(
            "/api/endpoints/approve",
            json!({"op_id": "op-lu-ap9", "url": "http://127.0.0.1:9"}),
        ),
    )
    .await;
    set(
        &g,
        "op-lu-set01",
        &format!("character:{character}"),
        "connection",
        json!(dead),
    )
    .await;
    let done = reply(&g, g.chat, "op-lu-gen01").await;
    assert_eq!(done["status"], "error");
    let err = done["error"].as_str().unwrap();
    assert!(err.contains("\"Gone box\""), "{err}");
    assert!(err.contains("set on this character"), "{err}");
    assert!(err.contains("Could not reach"), "{err}");
    assert!(err.contains("\"Alpha\""), "{err}");
    assert_eq!(done["connection_id"], dead);
    assert_eq!((g.fake.requests().len(), beta.requests().len()), (0, 0));
}

/// The split into servers and models (#1196): what a reply is asked to use is
/// the same before and after the upgrade, for a connection set on the chat,
/// the character or nowhere.
#[tokio::test]
async fn the_api_servers_upgrade_changes_no_request() {
    // The tables as they were before migration 0068.
    const BEFORE: &str = "
        CREATE TABLE connection_keys (
            connection_id INTEGER PRIMARY KEY REFERENCES connections (id),
            key TEXT NOT NULL, updated_at INTEGER NOT NULL) STRICT;
        INSERT INTO connection_keys SELECT c.id, k.key, k.updated_at
            FROM connections c JOIN api_server_keys k ON k.server_id = c.server_id;
        ALTER TABLE connections ADD COLUMN kind TEXT NOT NULL DEFAULT '';
        ALTER TABLE connections ADD COLUMN base_url TEXT NOT NULL DEFAULT '';
        UPDATE connections SET kind = s.kind, base_url = s.base_url,
            caps = json_patch(s.facts, connections.caps)
            FROM api_servers s WHERE s.id = connections.server_id;
        DROP INDEX connections_server;
        ALTER TABLE connections DROP COLUMN server_id;
        DROP TABLE api_server_keys;
        DROP TABLE api_servers;";
    let (g, beta, a, b) = two(1).await;
    let again = add_connection(&g, "op-up-again", &beta.url(), "Beta again").await;
    let character = character_of(&g, g.chat).await;
    let other = solo_chat(&g, "op-up-chat2", character).await;
    set(&g, "op-up-s1", "user", "connection", json!(a)).await;
    set(
        &g,
        "op-up-s2",
        &format!("character:{character}"),
        "connection",
        json!(b),
    )
    .await;
    set(
        &g,
        "op-up-s3",
        &format!("chat:{other}"),
        "connection",
        json!(again),
    )
    .await;
    set(
        &g,
        "op-up-s4",
        &format!("connection:{b}"),
        "max_tokens",
        json!(111),
    )
    .await;
    set(
        &g,
        "op-up-s5",
        &format!("connection:{again}"),
        "max_tokens",
        json!(222),
    )
    .await;
    let (me, chat) = (g.me, g.chat);
    g.h.store
        .write(Durability::Full, move |tx| {
            // Beta has a key, which the second one shares.
            let key = rt_store::connections::Change {
                key: Some("k1"),
                ..Default::default()
            };
            rt_store::connections::update(tx, me, b, &key)?;
            let asked = |tx: &rt_store::rusqlite::Connection| {
                let none = serde_json::Map::new();
                [Some(chat), Some(other), None].map(|chat| {
                    let (id, request) =
                        rt_engine::request::snapshot(tx, me, chat, None, None, &none).unwrap();
                    let key = rt_store::connections::key(tx, me, id).unwrap();
                    let mut c = json!(rt_store::connections::get(tx, me, id).unwrap());
                    c.as_object_mut().unwrap().remove("server_id");
                    (id, request, key, c)
                })
            };
            let before = asked(tx);
            assert_eq!([before[0].0, before[1].0, before[2].0], [b, again, a]);
            assert_eq!(before[1].1["settings"]["max_tokens"], 222);
            assert_eq!(before[1].2.as_deref(), Some("k1"));
            tx.execute_batch(BEFORE)?;
            let split = rt_store::migrate::MIGRATIONS
                .iter()
                .find(|m| m.name.contains("api_servers"))
                .unwrap();
            tx.execute_batch(split.sql)?;
            assert_eq!(asked(tx), before);
            Ok(())
        })
        .await
        .unwrap();
}
