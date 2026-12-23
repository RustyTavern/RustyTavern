// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions over HTTP. Storage: accounts kept apart, the errors a client
//! acts on, and the trash (its rules are tested in `rt-ext`). Installing and
//! grants: who may do what, and that nothing works without a grant.

use serde_json::{Value, json};

use super::*;

async fn ok(h: &Harness, req: Request<Body>) -> Value {
    let (s, _, j) = send(&h.app, req).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    j
}

/// Installs `id` with these permissions, as an update when it is there.
async fn install(h: &Harness, id: &str, kind: &str, permissions: &[&str]) -> Value {
    static OP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = OP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let old = view(h, id).await;
    let body = json!({
        "op_id": format!("op-install-{n}"),
        "manifest": {"id": id, "name": id, "version": "1.0.0", "sdk": "^0.1", "main": "main.js",
                     "kind": kind, "permissions": permissions},
        "code": format!("export default () => {{}}; // {n}"),
        "base_rev": old["rev"].as_i64().unwrap_or(0),
    });
    ok(h, post_local("/api/extensions", body)).await
}

/// The extension as the local user's list has it; null when not installed.
async fn view(h: &Harness, id: &str) -> Value {
    let all = ok(h, get("/api/extensions", None)).await;
    let found = all.as_array().unwrap().iter().find(|e| e["id"] == id);
    found.cloned().unwrap_or(Value::Null)
}

fn enabled(id: &str, op: &str, on: bool, granted: &Value, base_rev: &Value) -> Request<Body> {
    post_local(
        &format!("/api/extensions/{id}/enabled"),
        json!({"op_id": op, "enabled": on, "granted": granted, "base_rev": base_rev}),
    )
}

/// Installs it and turns it on for the local user.
async fn running(h: &Harness, id: &str, permissions: &[&str]) {
    let e = install(h, id, "sandboxed", permissions).await;
    let op = format!("op-enable-{}", e["rev"]);
    let e = ok(h, enabled(id, &op, true, &e["needs"], &e["user_rev"])).await;
    assert_eq!(e["allowed"], true, "{e}");
}

/// Sends a request that must be refused as `extension_refused`; its variant.
async fn refused(h: &Harness, req: Request<Body>) -> Value {
    let (s, _, j) = send(&h.app, req).await;
    assert!(
        s == StatusCode::FORBIDDEN || s == StatusCode::TOO_MANY_REQUESTS,
        "{s} {j}"
    );
    assert_eq!(j["error"], "extension_refused", "{j}");
    j["details"]["variant"].clone()
}

fn docs(op: &str, key: &str, base_rev: i64, doc: Value) -> Request<Body> {
    let change = json!({"collection": "notes", "key": key, "base_rev": base_rev, "doc": doc});
    post_local(
        "/api/ext/memory/docs",
        json!({"op_id": op, "changes": [change]}),
    )
}

fn search(q: Value) -> Request<Body> {
    post_local("/api/ext/memory/search/notes", q)
}

#[tokio::test]
async fn state_round_trips() {
    let h = harness(AuthMode::Local).await;
    running(&h, "memory", &["storage"]).await;
    let change = json!({"op_id": "op-ext-0001", "key": "job.1", "value": {"chunk": 3}, "base_rev": 0, "ttl_secs": 3600});
    let j = ok(&h, post_local("/api/ext/memory/state", change)).await;
    assert_eq!(j["rev"], 1);
    let j = ok(&h, get("/api/ext/memory/state", None)).await;
    assert_eq!(j["job.1"]["value"]["chunk"], 3);
}

#[tokio::test]
async fn documents_are_saved_searched_and_conflict() {
    let h = harness(AuthMode::Local).await;
    running(&h, "memory", &["storage"]).await;
    let doc = json!({"text": "The dragon sleeps.", "vector": [0.5, 1], "meta": {"chat": 3}});
    let j = ok(&h, docs("op-ext-doc-1", "n1", 0, doc.clone())).await;
    let rev = j["revs"][0].as_i64().unwrap();
    let again = ok(&h, docs("op-ext-doc-1", "n1", 0, doc)).await;
    assert_eq!(again, j, "a retry replays the first answer");

    let hits = ok(&h, search(json!({"text": "drag"}))).await;
    assert_eq!(hits[0]["key"], "n1");
    assert_eq!(hits[0]["meta"]["chat"], 3);
    let hits = ok(&h, search(json!({"vector": [1, 2], "limit": 5}))).await;
    assert!(hits[0]["score"].as_f64().unwrap() > 0.999, "{hits}");
    let one = ok(&h, get("/api/ext/memory/docs/notes/n1", None)).await;
    assert_eq!(one["vector"], json!([0.5, 1.0]));
    let page = ok(&h, get("/api/ext/memory/docs/notes?limit=1", None)).await;
    assert_eq!(page["docs"][0]["dims"], 2);
    assert_eq!(page["next"], Value::Null);

    let (s, _, j) = send(&h.app, docs("op-ext-doc-2", "n1", 0, Value::Null)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(j["current_rev"], rev);
    let no_doc = json!({"op_id": "op-ext-doc-3", "changes": [
        {"collection": "notes", "key": "n1", "base_rev": rev}]});
    let req = post_local("/api/ext/memory/docs", no_doc);
    let s = h.app.clone().oneshot(req).await.unwrap().status();
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _, _) = send(&h.app, get("/api/ext/Bad%20Name/state", None)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let events = ok(&h, get("/api/sync?since=0", None)).await;
    let event = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "ext_docs")
        .unwrap()
        .clone();
    assert_eq!(event["payload"]["changed"][0]["key"], "n1");
    assert!(!event.to_string().contains("dragon"));
}

#[tokio::test]
async fn accounts_never_see_each_others_data() {
    let h = harness(AuthMode::Required).await;
    let mut cookies = Vec::new();
    for name in ["alice", "bob"] {
        add_user(&h.store, name, "a long password").await;
        let (_, cookie) = login(&h.app, name, "a long password").await;
        cookies.push(cookie.unwrap());
    }
    h.store
        .write(Durability::Full, |c| {
            let new = rt_store::extensions::NewExtension {
                id: "memory".into(),
                name: "Memory".into(),
                version: "1.0.0".into(),
                description: String::new(),
                author: String::new(),
                needs: vec!["storage".into()],
                code: "export default () => {};".into(),
                server: None,
                every_minutes: None,
                st: None,
            };
            rt_store::extensions::install(c, 1, &new, 0)
        })
        .await
        .unwrap();
    for (i, cookie) in cookies.iter().enumerate() {
        let body = json!({"op_id": format!("op-ext-on-{i}"), "enabled": true,
                          "granted": ["storage"], "base_rev": 0});
        ok(
            &h,
            post_json("/api/extensions/memory/enabled", body, true, Some(cookie)),
        )
        .await;
    }
    let body = json!({"op_id": "op-ext-user", "key": "k", "value": "mine", "base_rev": 0});
    let alice = Some(cookies[0].as_str());
    ok(&h, post_json("/api/ext/memory/state", body, true, alice)).await;
    let usage = ok(&h, get("/api/ext/memory/storage", alice)).await;
    assert_eq!(usage["values"], 1);

    let bob = Some(cookies[1].as_str());
    assert_eq!(ok(&h, get("/api/ext/memory/state", bob)).await, json!({}));
    let theirs = json!({"op_id": "op-ext-bob1", "kind": "extension_data",
                        "id": usage["id"], "base_rev": usage["rev"]});
    let (s, _, _) = send(&h.app, post_json("/api/trash/delete", theirs, true, bob)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = send(&h.app, get("/api/ext/memory/state", None)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn data_goes_to_the_trash_and_back() {
    let h = harness(AuthMode::Local).await;
    running(&h, "memory", &["storage"]).await;
    ok(&h, docs("op-ext-tr-1", "n1", 0, json!({"text": "dragon"}))).await;
    let usage = ok(&h, get("/api/ext/memory/storage", None)).await;
    let target = json!({"op_id": "op-ext-tr-2", "kind": "extension_data",
                        "id": usage["id"], "base_rev": usage["rev"]});
    ok(&h, post_local("/api/trash/delete", target)).await;
    assert_eq!(ok(&h, search(json!({"text": "dragon"}))).await, json!([]));
    let trash = ok(&h, get("/api/trash", None)).await;
    assert_eq!(trash[0]["kind"], "extension_data");
    assert_eq!(trash[0]["name"], "memory");
    let back = json!({"op_id": "op-ext-tr-3", "kind": "extension_data", "id": usage["id"]});
    ok(&h, post_local("/api/trash/restore", back)).await;
    let hits = ok(&h, search(json!({"text": "dragon"}))).await;
    assert_eq!(hits[0]["key"], "n1");
}

#[tokio::test]
async fn a_full_extension_gets_its_own_error() {
    let h = harness(AuthMode::Local).await;
    let me = local_user_id(&h.store).await;
    let small = rt_ext::storage::Storage::new(h.store.clone(), me, "memory")
        .unwrap()
        .with_limit(10);
    let op = rt_ext::storage::Op {
        id: "op-ext-full".into(),
        device: None,
    };
    let e = small.set_value(op, "k", Some(&json!(1)), 0, None).await;
    let e = crate::error::ApiError::from(e.unwrap_err());
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(e.error, "storage_full");
    assert_eq!(e.details.unwrap()["extension"], "memory");
}

#[tokio::test]
async fn only_an_admin_installs_and_each_user_turns_it_on() {
    let h = harness(AuthMode::Required).await;
    set_password(&h.store, LOCAL_USER, "admin password").await;
    add_user(&h.store, "rin", "rin password").await;
    let (_, admin) = login(&h.app, LOCAL_USER, "admin password").await;
    let (_, rin) = login(&h.app, "rin", "rin password").await;
    let (admin, rin) = (admin.as_deref(), rin.as_deref());
    let manifest = json!({"id": "memo", "name": "Memo", "version": "1.0.0", "sdk": "^0.1",
                          "main": "main.js", "permissions": ["storage"]});
    let body = json!({"op_id": "op-inst-1", "manifest": manifest,
                      "code": "export default () => {};", "base_rev": 0});
    let (s, _, j) = send(
        &h.app,
        post_json("/api/extensions", body.clone(), true, rin),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(j["error"], "admin_only");
    let e = ok(&h, post_json("/api/extensions", body.clone(), true, admin)).await;
    let again = ok(&h, post_json("/api/extensions", body, true, admin)).await;
    assert_eq!(again, e, "a retry replays the first answer");
    assert_eq!(e["allowed"], false);

    let on =
        |op: &str| json!({"op_id": op, "enabled": true, "granted": ["storage"], "base_rev": 0});
    let path = "/api/extensions/memo/enabled";
    ok(&h, post_json(path, on("op-inst-2"), true, admin)).await;
    // The admin's choice is theirs alone.
    let (s, _, j) = send(&h.app, get("/api/ext/memo/state", rin)).await;
    assert_eq!(
        (s, &j["error"]),
        (StatusCode::FORBIDDEN, &json!("extension_refused"))
    );
    let (s, _, _) = send(&h.app, get("/api/extensions/memo/code", rin)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    ok(&h, post_json(path, on("op-inst-3"), true, rin)).await;
    ok(&h, get("/api/ext/memo/state", rin)).await;

    for (path, body) in [
        (
            "trusted",
            json!({"op_id": "op-inst-4", "trusted": true, "base_rev": e["rev"]}),
        ),
        (
            "uninstall",
            json!({"op_id": "op-inst-5", "base_rev": e["rev"]}),
        ),
    ] {
        let path = format!("/api/extensions/memo/{path}");
        let (s, _, j) = send(&h.app, post_json(&path, body, true, rin)).await;
        assert_eq!(
            (s, &j["error"]),
            (StatusCode::FORBIDDEN, &json!("admin_only"))
        );
    }
    // Everyone's clients hear of an install.
    let events = ok(&h, get("/api/sync?since=0", rin)).await;
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "extension")
    );
}

#[tokio::test]
async fn an_update_that_needs_more_is_off_until_agreed() {
    let h = harness(AuthMode::Local).await;
    running(&h, "memory", &["storage"]).await;
    let old = view(&h, "memory").await;
    let new = install(&h, "memory", "sandboxed", &["storage", "generate"]).await;
    assert_eq!(new["enabled"], true);
    assert_eq!(new["missing"], json!(["generate"]));
    refused(&h, get("/api/ext/memory/state", None)).await;

    // Agreeing to what was on screen before the update is not enough.
    let stale = enabled(
        "memory",
        "op-update-1",
        true,
        &old["needs"],
        &new["user_rev"],
    );
    let (s, _, j) = send(&h.app, stale).await;
    assert_eq!((s, &j["error"]), (StatusCode::CONFLICT, &json!("conflict")));
    let old_rev = enabled("memory", "op-update-2", true, &new["needs"], &json!(0));
    let (s, _, _) = send(&h.app, old_rev).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let good = enabled(
        "memory",
        "op-update-3",
        true,
        &new["needs"],
        &new["user_rev"],
    );
    assert_eq!(ok(&h, good).await["allowed"], true);

    // An update that needs less goes on without asking.
    let less = install(&h, "memory", "sandboxed", &["storage"]).await;
    assert_eq!(less["allowed"], true);
    let body = json!({"op_id": "op-update-4", "manifest": {"id": "memory", "name": "m",
        "version": "1.0.0", "sdk": "^0.1", "main": "main.js"}, "code": "x", "base_rev": new["rev"]});
    let (s, _, _) = send(&h.app, post_local("/api/extensions", body)).await;
    assert_eq!(s, StatusCode::CONFLICT, "an install over a newer one");
}

#[tokio::test]
async fn full_access_needs_an_admin_and_never_carries_over() {
    let h = harness(AuthMode::Local).await;
    running(&h, "deep", &["storage"]).await;
    let module = |hash: &Value| {
        get(
            &format!(
                "/api/extensions/deep/module.js?hash={}",
                hash.as_str().unwrap()
            ),
            None,
        )
    };
    // A sandboxed one is never served as a script of this server.
    let e = view(&h, "deep").await;
    assert_eq!(
        send(&h.app, module(&e["hash"])).await.0,
        StatusCode::NOT_FOUND
    );

    let e = install(&h, "deep", "trusted", &[]).await;
    assert_eq!(
        (&e["allowed"], &e["missing"]),
        (&json!(false), &json!(["full"]))
    );
    let e = ok(
        &h,
        enabled("deep", "op-trust-1", true, &e["needs"], &e["user_rev"]),
    )
    .await;
    assert_eq!(e["allowed"], false, "the user alone is not enough");
    assert_eq!(
        send(&h.app, module(&e["hash"])).await.0,
        StatusCode::FORBIDDEN
    );
    let trust = json!({"op_id": "op-trust-2", "trusted": true, "base_rev": e["rev"]});
    let e = ok(&h, post_local("/api/extensions/deep/trusted", trust)).await;
    assert_eq!(e["allowed"], true);
    let res = h.app.clone().oneshot(module(&e["hash"])).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    assert_eq!(
        send(&h.app, module(&json!("other"))).await.0,
        StatusCode::NOT_FOUND
    );

    // Trust stays over an update of the same kind, not over a change of kind.
    assert_eq!(install(&h, "deep", "trusted", &[]).await["trusted"], true);
    install(&h, "deep", "sandboxed", &["storage"]).await;
    assert_eq!(install(&h, "deep", "trusted", &[]).await["trusted"], false);
}

#[tokio::test]
async fn uninstalling_trashes_the_data_and_refuses_later_writes() {
    let h = harness(AuthMode::Local).await;
    running(&h, "memory", &["storage"]).await;
    ok(&h, docs("op-gone-1", "n1", 0, json!({"text": "dragon"}))).await;
    let e = view(&h, "memory").await;
    let gone = json!({"op_id": "op-gone-2", "base_rev": e["rev"]});
    ok(&h, post_local("/api/extensions/memory/uninstall", gone)).await;
    assert_eq!(view(&h, "memory").await, Value::Null);
    refused(&h, docs("op-gone-3", "n2", 0, json!({"text": "late"}))).await;
    let trash = ok(&h, get("/api/trash", None)).await;
    assert_eq!(trash[0]["kind"], "extension_data");

    // A new install starts with nobody's agreement.
    let again = install(&h, "memory", "sandboxed", &["storage"]).await;
    assert_eq!(
        (&again["enabled"], &again["user_rev"]),
        (&json!(false), &json!(0))
    );
}

#[tokio::test]
async fn safe_mode_refuses_every_extension_call() {
    let starts = tempfile::tempdir().unwrap();
    let safe = crate::safemode::SafeMode::begin(starts.path(), true);
    let h = harness_with(AuthMode::Local, |s| s.safe = safe).await;
    let all = ["storage", "chat:read", "generate"];
    running(&h, "memory", &all).await;
    let ask = json!({"op_id": "op-safe-1", "messages": [{"role": "user", "content": "x"}]});
    for req in [
        get("/api/ext/memory/state", None),
        get("/api/ext/memory/chats/1/history", None),
        get("/api/ext/memory/generations", None),
        get("/api/extensions/memory/code", None),
        post_local("/api/ext/memory/generate", ask),
        docs("op-safe-2", "n1", 0, json!({"text": "x"})),
    ] {
        assert_eq!(refused(&h, req).await, "safe_mode");
    }
    ok(&h, post_local("/api/safe-mode/leave", json!({}))).await;
    ok(&h, get("/api/ext/memory/state", None)).await;
}

#[tokio::test]
async fn the_frame_has_no_origin_and_no_network() {
    let h = harness(AuthMode::Local).await;
    let req = get("/api/ext-frame?app=http://127.0.0.1:8800", None);
    let res = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get("x-frame-options").is_none());
    let csp = res.headers()["content-security-policy"].to_str().unwrap();
    for part in [
        "sandbox allow-scripts;",
        "default-src 'none'",
        "connect-src 'none'",
        "frame-ancestors http://127.0.0.1:8800",
    ] {
        assert!(csp.contains(part), "{part} in {csp}");
    }
    assert!(!csp.contains("allow-same-origin") && !csp.contains("unsafe"));
    let bad = get(
        "/api/ext-frame?app=http://a.example%3B%20script-src%20*",
        None,
    );
    assert_eq!(send(&h.app, bad).await.0, StatusCode::BAD_REQUEST);
    // Every other page keeps the header.
    let res = h.app.clone().oneshot(get("/", None)).await.unwrap();
    assert_eq!(res.headers()["x-frame-options"], "SAMEORIGIN");
}
