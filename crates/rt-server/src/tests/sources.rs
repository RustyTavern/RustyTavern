// SPDX-License-Identifier: AGPL-3.0-or-later

//! Import by link (LIB-09) against a stand-in Botbooru and Chub.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::Path;
use axum::response::{IntoResponse, Response};
use axum::routing::get as route_get;
use rt_core::card::CardJson;
use rt_library::pace::{Pacer, Policy};
use rt_library::sites::Sites;
use serde_json::json;

use super::*;

pub(super) fn card_png(name: &str) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": name}})
            .to_string()
            .into_bytes(),
    )
    .unwrap();
    rt_core::card::export_png(&out.into_inner(), &card, None).unwrap()
}

fn card_png_with(name: &str, first_mes: &str) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    let card = CardJson::parse(
        json!({"spec": "chara_card_v2", "spec_version": "2.0",
               "data": {"name": name, "first_mes": first_mes}})
        .to_string()
        .into_bytes(),
    )
    .unwrap();
    rt_core::card::export_png(&out.into_inner(), &card, None).unwrap()
}

pub(super) async fn stand_in(downloads: Arc<AtomicUsize>) -> Sites {
    let d = downloads.clone();
    let app = Router::new()
        .route(
            "/download/png/{id}",
            route_get(move |Path(id): Path<String>| {
                let d = d.clone();
                async move {
                    d.fetch_add(1, Ordering::SeqCst);
                    if id == "5" {
                        card_png("Booru Bea").into_response()
                    } else {
                        axum::http::StatusCode::NOT_FOUND.into_response()
                    }
                }
            }),
        )
        .route(
            "/api/characters/ann/cat",
            route_get(|| async { r#"{"node":{"lastActivityAt":"2026-01-01T00:00:00Z"}}"# }),
        )
        .route(
            "/avatars/ann/cat/chara_card_v2.png",
            route_get(|| async {
                ([("etag", "\"e1\"")], card_png("Chub Cat")).into_response() as Response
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
async fn import_by_link_records_the_source_and_never_doubles_up() {
    let downloads = Arc::new(AtomicUsize::new(0));
    let sites = stand_in(downloads.clone()).await;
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

    let link = "https://botbooru.com/character/5";
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0001", "url": link}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["existing"], false);
    assert_eq!(j["name"], "Booru Bea");
    let id = j["id"].as_i64().unwrap();
    let (_, _, view) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_eq!(view["source"]["kind"], "botbooru");
    assert_eq!(view["source"]["remote_id"], "5");
    assert_eq!(view["source"]["url"], "https://botbooru.com/character/5");

    // The same card by another link form: found, not downloaded again.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0002", "url": "https://botbooru.com/download/png/5"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j, json!({"id": id, "existing": true}));
    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    let (_, _, j) = send(
        &h.app,
        get(
            "/api/sources/lookup?url=https%3A%2F%2Fbotbooru.com%2Fpost%2F5",
            None,
        ),
    )
    .await;
    assert_eq!(j["character_id"], id);

    // Chub keeps the CDN ETag and the site's change stamp.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0003", "url": "https://chub.ai/characters/ann/cat"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["name"], "Chub Cat");
    let chub = j["id"].as_i64().unwrap();
    let (etag, updated): (Option<String>, Option<String>) = h
        .store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT etag, remote_updated FROM sources WHERE character_id = ?1",
                [chub],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(etag.as_deref(), Some("\"e1\""));
    assert_eq!(updated.as_deref(), Some("2026-01-01T00:00:00Z"));

    // A missing card says so; a link into the local network is refused.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0004", "url": "https://botbooru.com/character/6"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{j}");
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0005", "url": "http://127.0.0.1:9/card.png"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{j}");
    let (s, _, _) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-url-0006", "url": "nope"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cards_without_ids_get_scored_chub_matches() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let cdn = base.clone();
    // The CDN folder is not the card path; only the API knows it (#302).
    let app = Router::new()
        .route(
            "/api/characters/anon/{slug}",
            route_get(move |Path(slug): Path<String>| {
                let cdn = cdn.clone();
                async move {
                    axum::Json(json!({"node": {"lastActivityAt": null,
                        "max_res_url": format!("{cdn}avatars/anon_7/{slug}/chara_card_v2.png")}}))
                }
            }),
        )
        .route(
            "/avatars/anon_7/{slug}/chara_card_v2.png",
            route_get(|Path(slug): Path<String>| async move {
                let first = if slug == "seraphina-2" { "Welcome." } else { "Arr, a pirate ship." };
                card_png_with("Seraphina", first)
            }),
        )
        .route(
        "/search",
        route_get(|q: axum::extract::Query<std::collections::HashMap<String, String>>| async move {
            assert_eq!(q.0["search"], "Seraphina");
            axum::Json(json!({"data": {"nodes": [
                {"name": "Seraphina", "fullPath": "anon/seraphina-1", "description": "", "starCount": 9},
                {"name": "Seraphina, Forest Guardian", "fullPath": "anon/seraphina-2", "description": ""},
                {"name": "Space Pirate", "fullPath": "x/pirate", "description": ""}
            ]}}))
        }),
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let sites = Sites {
        botbooru: base.clone(),
        chub_api: base.clone(),
        chub_avatars: base.clone(),
        risu: base,
    };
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
    let me = local_user_id(&h.store).await;
    let id = add_character(&h.store, me).await;

    let (_, _, j) = send(&h.app, get("/api/sources/suggest", None)).await;
    assert_eq!(j["without_ids"], json!([id]));

    let (s, _, j) = send(
        &h.app,
        get(&format!("/api/characters/{id}/source-matches"), None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let m = j["matches"].as_array().unwrap();
    // The exact-name result has other text; the decorated name has the
    // same card, so it wins once both are read.
    assert_eq!(m.len(), 1, "{j}");
    assert_eq!(m[0]["remote_id"], "anon/seraphina-2");
    assert_eq!(m[0]["url"], "https://chub.ai/characters/anon/seraphina-2");
    assert_eq!(m[0]["likely"], true);
    assert_eq!(m[0]["verified"], true);

    // Confirming links it; asking again says so.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/sources/link",
            json!({"op_id": "op-link-f001", "links": [{"character_id": id, "url": m[0]["url"]}]}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (s, _, _) = send(
        &h.app,
        get(&format!("/api/characters/{id}/source-matches"), None),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
