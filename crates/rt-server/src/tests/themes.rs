// SPDX-License-Identifier: AGPL-3.0-or-later

//! Themes over HTTP (UI-04): checked on save, kept per key with revisions,
//! and imported from SillyTavern as new themes.

use serde_json::{Value, json};

use super::*;

fn save(op: &str, scope: &str, key: &str, value: Value, base: i64) -> Request<Body> {
    post_local(
        "/api/settings",
        json!({"op_id": op, "changes": [{"scope": scope, "key": key, "value": value, "base_rev": base}]}),
    )
}

async fn user_settings(h: &Harness) -> Value {
    let (_, _, j) = send(&h.app, get("/api/settings?scope=user", None)).await;
    j["entries"].clone()
}

#[tokio::test]
async fn only_plain_colors_are_saved_and_a_stale_choice_conflicts() {
    let h = harness(AuthMode::Local).await;
    let theme = |bg: &str| json!({"name": "Mine", "base": "dark", "colors": {"bg": bg}});
    for (n, (scope, value)) in [
        ("user", theme("red; } body { display: none")),
        ("user", theme("#12345")),
        ("user", json!({"name": "No colors", "base": "dark"})),
        (
            "user",
            json!({"name": "Bad base", "base": "sepia", "colors": {}}),
        ),
        ("chat:3", theme("#123456")),
    ]
    .into_iter()
    .enumerate()
    {
        let op = format!("op-theme-bad{n:03}");
        let (s, _, j) = send(&h.app, save(&op, scope, "theme.a", value, 0)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    }
    let (s, _, j) = send(
        &h.app,
        save("op-theme-ok001", "user", "theme.a", theme("#123456"), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");

    let (s, _, _) = send(
        &h.app,
        save("op-theme-ok002", "user", "ui.theme", json!("light"), 0),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, _) = send(
        &h.app,
        save("op-theme-ok003", "user", "ui.theme", json!("theme.a"), 0),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(user_settings(&h).await["ui.theme"]["value"], "light");
}

#[tokio::test]
async fn an_import_adds_a_new_theme_once_per_op() {
    let h = harness(AuthMode::Local).await;
    let file = json!({
        "name": "Harbor",
        "main_text_color": "rgba(230, 230, 220, 1)",
        "chat_tint_color": "rgba(10, 20, 40, 1)",
        "custom_css": "#chat { color: red }",
    });
    let import = |op: &str| {
        post_local(
            "/api/themes/import",
            json!({"op_id": op, "theme": file, "name": "from-file"}),
        )
    };
    let (s, _, first) = send(&h.app, import("op-theme-im001")).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    assert_eq!(first["name"], "Harbor");
    assert_eq!(first["ignored"], json!(["custom_css"]));

    // A retry answers the same and adds nothing.
    let (_, _, again) = send(&h.app, import("op-theme-im001")).await;
    assert_eq!(again, first);

    // Importing the file again is a second theme; the first stays as it is.
    let (_, _, second) = send(&h.app, import("op-theme-im002")).await;
    assert_eq!(second["name"], "Harbor (2)");
    let all = user_settings(&h).await;
    let themes = all
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.starts_with("theme."))
        .count();
    assert_eq!(themes, 2);
    let stored = &all[first["key"].as_str().unwrap()]["value"];
    assert_eq!(stored["base"], "dark");
    assert_eq!(stored["colors"]["text"], "#e6e6dc");
    assert_eq!(stored["st"], file);
    assert!(all.get("ui.theme").is_none());

    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/themes/import",
            json!({"op_id": "op-theme-im003", "theme": {"temp": 1}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        j["message"]
            .as_str()
            .unwrap()
            .starts_with("This is not a SillyTavern theme"),
        "{j}"
    );
}
