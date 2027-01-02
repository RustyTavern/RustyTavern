// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regex scripts over HTTP (PRM-07): checked on save, kept per key with
//! revisions, run on what the user sends, tested on sample text, imported
//! from SillyTavern, and taken from a card only once the user allows it.

use serde_json::{Value, json};

use super::*;

fn save(op: &str, scope: &str, key: &str, value: Value, base: i64) -> Request<Body> {
    post_local(
        "/api/settings",
        json!({"op_id": op, "changes": [{"scope": scope, "key": key, "value": value, "base_rev": base}]}),
    )
}

#[tokio::test]
async fn a_bad_pattern_is_refused_on_save_and_a_stale_save_conflicts() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        save(
            "op-rx-s0001",
            "user",
            "regex_script.a",
            json!({"pattern": "(", "on_input": true}),
            0,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .starts_with("The pattern is not valid"),
        "{j}"
    );

    let (s, _, j) = send(
        &h.app,
        save(
            "op-rx-s0002",
            "user",
            "regex_script.a",
            json!({"pattern": "a(?=b)"}),
            0,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        j["message"].as_str().unwrap().contains("look-around"),
        "{j}"
    );

    let (s, _, j) = send(
        &h.app,
        save(
            "op-rx-s0003",
            "chat:3",
            "regex_script.a",
            json!({"pattern": "a"}),
            0,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");

    let (s, _, j) = send(
        &h.app,
        save(
            "op-rx-s0004",
            "user",
            "regex_script.a",
            json!({"pattern": "a", "replacement": "b", "on_input": true}),
            0,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // Saving over revision 0 again is a conflict, never an overwrite.
    let (s, _, _) = send(
        &h.app,
        save(
            "op-rx-s0005",
            "user",
            "regex_script.a",
            json!({"pattern": "c"}),
            0,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // Removing a script needs no pattern.
    let (s, _, j) = send(
        &h.app,
        save("op-rx-s0006", "user", "regex_script.a", Value::Null, 1),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
}

#[tokio::test]
async fn input_scripts_change_the_stored_message_in_order() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = add_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-rx-c0001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let scripts = [
        (
            "user",
            "regex_script.g1",
            json!({"pattern": "cat", "flags": "gi", "replacement": "dog", "on_input": true, "order": 1}),
        ),
        (
            "user",
            "regex_script.g0",
            json!({"pattern": "dog", "flags": "g", "replacement": "wolf", "on_input": true, "order": 0}),
        ),
        // Character scripts run after every global one.
        (
            &*format!("character:{character}"),
            "regex_script.c",
            json!({"pattern": "dog", "flags": "g", "replacement": "pup", "on_input": true, "order": -9}),
        ),
        (
            "user",
            "regex_script.off",
            json!({"pattern": ".", "flags": "g", "replacement": "X", "on_input": true, "enabled": false}),
        ),
        (
            "user",
            "regex_script.out",
            json!({"pattern": ".", "flags": "g", "replacement": "X", "on_output": true}),
        ),
        (
            "user",
            "regex_script.prompt",
            json!({"pattern": ".", "flags": "g", "replacement": "X", "on_input": true, "prompt_only": true}),
        ),
    ];
    for (i, (scope, key, value)) in scripts.into_iter().enumerate() {
        let (s, _, j) = send(
            &h.app,
            save(&format!("op-rx-in{i:03}"), scope, key, value, 0),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
    }
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": "op-rx-m0001", "text": "a dog and a Cat"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // g0 runs first (dog -> wolf), then g1 (Cat -> dog), then the
    // character's script (dog -> pup).
    assert_eq!(
        j["message"]["parts"][0]["content"], "a wolf and a pup",
        "{j}"
    );
    assert!(j.get("regex_skipped").is_none());

    // Sending as the narrator is not user input.
    let (_, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": "op-rx-m0002", "text": "a cat", "send_as": "narrator"}),
        ),
    )
    .await;
    assert_eq!(j["message"]["parts"][0]["content"], "a cat");
}

#[tokio::test]
async fn the_test_box_runs_a_script_without_saving() {
    let h = harness(AuthMode::Local).await;
    let (s, _, j) = send(
        &h.app,
        post_local("/api/regex/test", json!({"pattern": "(\\w+)@(\\w+)", "flags": "g", "replacement": "$2:$1", "text": "a@b c@d"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["text"], "b:a d:c");
    let (_, _, j) = send(
        &h.app,
        post_local("/api/regex/test", json!({"pattern": "(", "text": "x"})),
    )
    .await;
    assert!(
        j["error"]
            .as_str()
            .unwrap()
            .starts_with("The pattern is not valid"),
        "{j}"
    );
    let (_, _, user) = send(&h.app, get("/api/settings?scope=user", None)).await;
    assert!(
        user["entries"]
            .as_object()
            .unwrap()
            .keys()
            .all(|k| !k.starts_with("regex_script."))
    );
}

#[tokio::test]
async fn sillytavern_scripts_import_once_with_reasons_for_the_rest() {
    let h = harness(AuthMode::Local).await;
    let file = json!([
        {"id": "s1", "scriptName": "One", "findRegex": "/a/g", "replaceString": "b", "placement": [1]},
        {"id": "s2", "scriptName": "Back ref", "findRegex": "/(a)\\1/g", "placement": [2]}
    ]);
    let body = |op: &str| {
        post_local(
            "/api/regex/import",
            json!({"op_id": op, "scope": "user", "scripts": file}),
        )
    };
    let (s, _, j) = send(&h.app, body("op-rx-i0001")).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["imported"], 1);
    assert!(
        j["skipped"][0].as_str().unwrap().starts_with("Back ref:"),
        "{j}"
    );
    let (_, _, again) = send(&h.app, body("op-rx-i0001")).await;
    assert_eq!(again, j);
    let (_, _, second) = send(&h.app, body("op-rx-i0002")).await;
    assert_eq!(second["imported"], 0);
    assert_eq!(second["unchanged"], 1);

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/regex/import",
            json!({"op_id": "op-rx-i0003", "scope": "user", "scripts": {"name": "x"}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/regex/import",
            json!({"op_id": "op-rx-i0004", "scope": "chat:1", "scripts": file}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

async fn card_character(store: &Store, user: i64) -> i64 {
    store
        .write(Durability::Full, move |tx| {
            let (id, _) = rt_store::library::create_character(
                tx,
                user,
                false,
                &rt_store::library::NewVersion {
                    spec: "v2",
                    name: "Mira",
                    creator: None,
                    image_hash: None,
                    image_animated: false,
                    card_json: br#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"Mira","first_mes":"Hi.","extensions":{"regex_scripts":[
                        {"id":"k1","scriptName":"Shout","findRegex":"/hello/g","replaceString":"HELLO","placement":[1]},
                        {"id":"k2","scriptName":"Bad","findRegex":"/(?<=x)y/"}
                    ]}}}"#,
                    v2_companion: None,
                    assets: None,
                    source_ref: None,
                    reason: "test",
                },
            )?;
            Ok(id)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn card_scripts_stay_off_until_allowed() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let character = card_character(&h.store, me).await;
    let (_, _, j) = send(
        &h.app,
        post_local(
            "/api/chats",
            json!({"op_id": "op-rx-k0001", "character_id": character}),
        ),
    )
    .await;
    let chat = j["chat_id"].as_i64().unwrap();
    let say = |op: &'static str| {
        post_local(
            &format!("/api/chats/{chat}/messages"),
            json!({"op_id": op, "text": "hello"}),
        )
    };
    let (_, _, j) = send(&h.app, say("op-rx-k0002")).await;
    assert_eq!(j["message"]["parts"][0]["content"], "hello");

    let (s, _, j) = send(&h.app, get(&format!("/api/regex/card/{character}"), None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["scripts"][0]["key"], "regex_script.k1");
    assert_eq!(j["scripts"][0]["added"], false);
    assert_eq!(j["scripts"][0]["pattern"], "hello");
    assert_eq!(j["skipped"].as_array().unwrap().len(), 1);

    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/regex/card/{character}/allow"),
            json!({"op_id": "op-rx-k0003"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["imported"], 1);
    let (_, _, j) = send(&h.app, say("op-rx-k0004")).await;
    assert_eq!(j["message"]["parts"][0]["content"], "HELLO");
    let (_, _, j) = send(&h.app, get(&format!("/api/regex/card/{character}"), None)).await;
    assert_eq!(j["scripts"][0]["added"], true);

    // Another user's character is not found.
    let (s, _, _) = send(&h.app, get("/api/regex/card/9999", None)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
