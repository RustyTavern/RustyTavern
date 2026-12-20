// SPDX-License-Identifier: AGPL-3.0-or-later

//! Updates from a character's source (LIB-10, LIB-11) against a stand-in
//! Chub whose card can change.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::get as route_get;
use rt_core::card::CardJson;
use rt_library::pace::{Pacer, Policy};
use rt_library::sites::Sites;
use serde_json::{Value, json};

use super::*;

fn card_png(fields: Value, shade: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 2, 3, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": fields})
            .to_string()
            .into_bytes(),
    )
    .unwrap();
    rt_core::card::export_png(&out.into_inner(), &card, None).unwrap()
}

/// What the stand-in serves: `None` is a removed card.
type Remote = Arc<Mutex<Option<(String, Vec<u8>)>>>;

async fn stand_in(remote: Remote) -> Sites {
    let r = remote.clone();
    let app = Router::new()
        .route(
            "/api/characters/ann/cat",
            route_get(move || {
                let r = r.clone();
                async move {
                    if r.lock().unwrap().is_some() {
                        r#"{"node":{"lastActivityAt":"2026-02-01T00:00:00Z"}}"#.into_response()
                    } else {
                        axum::http::StatusCode::NOT_FOUND.into_response()
                    }
                }
            }),
        )
        .route(
            "/avatars/ann/cat/chara_card_v2.png",
            route_get(move |headers: HeaderMap| {
                let r = remote.clone();
                async move {
                    let Some((etag, png)) = r.lock().unwrap().clone() else {
                        return axum::http::StatusCode::NOT_FOUND.into_response();
                    };
                    if headers.get("if-none-match").and_then(|v| v.to_str().ok())
                        == Some(etag.as_str())
                    {
                        return axum::http::StatusCode::NOT_MODIFIED.into_response();
                    }
                    ([("etag", etag)], png).into_response()
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Sites {
        botbooru: base.clone(),
        chub_api: base.clone(),
        chub_avatars: base.clone(),
        risu: base,
    }
}

#[tokio::test]
async fn updates_wait_for_the_user_and_keep_what_they_choose() {
    let first = json!({"name": "Cat", "description": "a", "scenario": "s0"});
    let remote: Remote = Arc::new(Mutex::new(Some(("\"e1\"".into(), card_png(first, 1)))));
    let sites = stand_in(remote.clone()).await;
    let h = harness_with(AuthMode::Local, move |s| {
        s.sites = Arc::new(sites);
        s.fetcher = Arc::new(rt_library::Fetcher::with_pacer(Pacer::with_policy(
            Policy {
                min_gap: Duration::ZERO,
                max_gap: Duration::ZERO,
                slow_gap: Duration::ZERO,
                slow_for: Duration::ZERO,
            },
        )));
    })
    .await;
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-upd-0001", "url": "https://chub.ai/characters/ann/cat"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    let check = || async {
        let (s, _, j) = send(
            &h.app,
            post_local(&format!("/api/characters/{id}/check"), json!({})),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j["status"].as_str().unwrap().to_string()
    };
    let view = || async {
        send(&h.app, get(&format!("/api/characters/{id}"), None))
            .await
            .2
    };

    // Unchanged (the site answers 304), and the same card in a new file
    // (another ETag, same bytes) is not an update either.
    assert_eq!(check().await, "unchanged");
    remote.lock().unwrap().as_mut().unwrap().0 = "\"e2\"".into();
    assert_eq!(check().await, "unchanged");

    // You change the scenario; the source changes the description and
    // the scenario.
    let rev = view().await["rev"].as_i64().unwrap();
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/update"),
            json!({"op_id": "op-upd-0002", "base_rev": rev, "fields": {"scenario": "mine"}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let mine_version = view().await["version_id"].as_i64().unwrap();
    *remote.lock().unwrap() = Some((
        "\"e3\"".into(),
        card_png(
            json!({"name": "Cat", "description": "b", "scenario": "theirs"}),
            1,
        ),
    ));
    assert_eq!(check().await, "update");
    assert_eq!(
        check().await,
        "unchanged",
        "the same update is not found twice"
    );
    assert_eq!(
        view().await["version_id"],
        mine_version,
        "nothing changes on its own"
    );

    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{id}/remote-update"), None),
    )
    .await;
    let u = &u["update"];
    let fields: Vec<&str> = u["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["description", "scenario"]);
    assert_eq!(u["changes"][1]["current"], "mine");
    assert_eq!(u["changes"][1]["new"], "theirs");
    assert_eq!(u["conflicts"], json!(["scenario"]));
    assert_eq!(u["image_changed"], false);
    assert_eq!(u["remote_updated"], "2026-02-01T00:00:00Z");
    let update_id = u["id"].as_i64().unwrap();
    let (_, _, list) = send(&h.app, get("/api/remote-updates", None)).await;
    assert_eq!(list[0]["character_id"], id);

    // A stale update id or revision is a conflict; then accept, keeping
    // your scenario.
    let rev = view().await["rev"].as_i64().unwrap();
    let accept = |op: &'static str, rev: i64, update: i64| {
        post_local(
            &format!("/api/characters/{id}/remote-update/accept"),
            json!({"op_id": op, "base_rev": rev, "update_id": update, "keep": ["scenario"]}),
        )
    };
    let (s, _, _) = send(&h.app, accept("op-upd-0003", rev, update_id + 1)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _, _) = send(&h.app, accept("op-upd-0004", rev - 1, update_id)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _, j) = send(&h.app, accept("op-upd-0005", rev, update_id)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, again) = send(&h.app, accept("op-upd-0005", rev, update_id)).await;
    assert_eq!(again, j, "a retry replays");
    let (_, _, card) = send(
        &h.app,
        get(&format!("/api/characters/{id}/export?format=json"), None),
    )
    .await;
    assert_eq!(card["data"]["description"], "b");
    assert_eq!(card["data"]["scenario"], "mine");
    assert_ne!(view().await["version_id"], mine_version);
    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{id}/remote-update"), None),
    )
    .await;
    assert_eq!(u["update"], Value::Null);
    assert_eq!(check().await, "unchanged");

    // A new image is an update; dismissed, the same file is not offered
    // again.
    *remote.lock().unwrap() = Some((
        "\"e4\"".into(),
        card_png(
            json!({"name": "Cat", "description": "b", "scenario": "theirs"}),
            9,
        ),
    ));
    assert_eq!(check().await, "update");
    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{id}/remote-update"), None),
    )
    .await;
    assert_eq!(u["update"]["image_changed"], true);
    assert_eq!(u["update"]["changes"], json!([]));
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/remote-update/dismiss"),
            json!({"op_id": "op-upd-0006", "update_id": u["update"]["id"]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    remote.lock().unwrap().as_mut().unwrap().0 = "\"e5\"".into();
    assert_eq!(check().await, "unchanged");

    // A removed card is flagged, never unlinked.
    *remote.lock().unwrap() = None;
    assert_eq!(check().await, "gone");
    let broken: Option<i64> = h
        .store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT broken_since FROM sources WHERE character_id = ?1",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(broken.is_some());
}
