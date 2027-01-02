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
pub(super) type Remote = Arc<Mutex<Option<(String, Vec<u8>)>>>;

pub(super) async fn stand_in(remote: Remote) -> Sites {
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

#[tokio::test]
async fn the_watcher_checks_due_sources_but_never_botbooru() {
    let first = json!({"name": "Cat", "description": "a"});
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
            json!({"op_id": "op-wat-0001", "url": "https://chub.ai/characters/ann/cat"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let chub = j["id"].as_i64().unwrap();
    // A Botbooru-linked character, without contacting Botbooru.
    let booru = h
        .store
        .write(rt_store::Durability::Full, move |tx| {
            let (id, _) = rt_store::library::create_blank(
                tx,
                1,
                json!({"name": "Bea"}).as_object().unwrap().clone(),
            )?;
            tx.execute(
                "INSERT INTO sources (character_id, kind, remote_id, url, last_checked, created_at)
                 VALUES (?1, 'botbooru', '5', 'https://botbooru.com/character/5', 0, 0)",
                [id],
            )?;
            Ok(id)
        })
        .await
        .unwrap();
    let last_checked = |id: i64| {
        let store = h.store.clone();
        async move {
            store
                .read(move |c| {
                    Ok(c.query_row(
                        "SELECT last_checked FROM sources WHERE character_id = ?1",
                        [id],
                        |r| r.get::<_, i64>(0),
                    )?)
                })
                .await
                .unwrap()
        }
    };
    let age = |id: i64, days: i64| {
        let store = h.store.clone();
        async move {
            store
                .write(rt_store::Durability::Full, move |tx| {
                    tx.execute(
                        "UPDATE sources SET last_checked = last_checked - ?2 WHERE character_id = ?1",
                        [id, days * 86_400],
                    )?;
                    Ok(())
                })
                .await
                .unwrap()
        }
    };

    // Just imported: nothing is due.
    assert_eq!(crate::updates::watch_once(&h.state).await, 0);

    // A week later the Chub card is checked and its change found; the
    // Botbooru one, overdue since forever, is left alone.
    *remote.lock().unwrap() = Some((
        "\"e2\"".into(),
        card_png(json!({"name": "Cat", "description": "b"}), 1),
    ));
    age(chub, 7).await;
    assert_eq!(crate::updates::watch_once(&h.state).await, 1);
    assert_eq!(last_checked(booru).await, 0);
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{chub}"), None)).await;
    assert!(v["source"]["update_id"].is_i64(), "{v}");
    assert_eq!(crate::updates::watch_once(&h.state).await, 0);

    // Your own interval, never under a day; opting out stops checks.
    let watch = |op: &'static str, body: Value| {
        let mut body = body;
        body["op_id"] = json!(op);
        post_local(&format!("/api/characters/{chub}/watch"), body)
    };
    let (s, _, _) = send(
        &h.app,
        watch(
            "op-wat-0002",
            json!({"watch": true, "check_interval_days": 0.5}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, j) = send(
        &h.app,
        watch(
            "op-wat-0003",
            json!({"watch": true, "check_interval_days": 2}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    age(chub, 2).await;
    assert_eq!(crate::updates::watch_once(&h.state).await, 1);
    let (s, _, _) = send(&h.app, watch("op-wat-0004", json!({"watch": false}))).await;
    assert_eq!(s, StatusCode::OK);
    age(chub, 30).await;
    assert_eq!(crate::updates::watch_once(&h.state).await, 0);
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{chub}"), None)).await;
    assert_eq!(v["source"]["watch"], false);
}

#[tokio::test]
async fn a_library_links_to_the_sources_its_cards_name() {
    let fields = json!({"name": "Cat", "description": "a", "extensions": {"chub": {"full_path": "ann/cat"}, "botbooru": {"post_id": 5}}});
    let remote: Remote = Arc::new(Mutex::new(Some((
        "\"e1\"".into(),
        card_png(fields.clone(), 1),
    ))));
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
    let (cat, plain) = h
        .store
        .write(rt_store::Durability::Full, move |tx| {
            let (cat, _) =
                rt_store::library::create_blank(tx, 1, fields.as_object().unwrap().clone())?;
            let (plain, _) = rt_store::library::create_blank(
                tx,
                1,
                json!({"name": "Plain"}).as_object().unwrap().clone(),
            )?;
            Ok((cat, plain))
        })
        .await
        .unwrap();

    let (s, _, j) = send(&h.app, get("/api/sources/suggest", None)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["without"], 1);
    let sug = &j["suggestions"][0];
    assert_eq!(sug["character_id"], cat);
    assert_eq!(sug["candidates"][0]["kind"], "chub");
    assert_eq!(
        sug["candidates"][1]["url"],
        "https://botbooru.com/character/5"
    );

    let link = |op: &'static str, links: Value| {
        post_local("/api/sources/link", json!({"op_id": op, "links": links}))
    };
    let (s, _, _) = send(
        &h.app,
        link("op-lnk-0001", json!([{"character_id": cat, "url": "nope"}])),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, j) = send(
        &h.app,
        link(
            "op-lnk-0002",
            json!([{"character_id": cat, "url": sug["candidates"][0]["url"]}, {"character_id": 999, "url": "https://chub.ai/characters/x/y"}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j, json!({"linked": 1, "skipped": 1}));
    let (s, _, j) = send(
        &h.app,
        link(
            "op-lnk-0003",
            json!([{"character_id": cat, "url": "https://botbooru.com/character/5"}]),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["skipped"], 1, "an existing link is kept");
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{cat}"), None)).await;
    assert_eq!(v["source"]["kind"], "chub");
    assert!(v["source"]["last_checked"].as_i64().unwrap() <= rt_store_now());
    let (_, _, j) = send(&h.app, get("/api/sources/suggest", None)).await;
    assert_eq!(j["suggestions"], json!([]));
    let _ = plain;

    // The current card is the base: the source sends the same text, so
    // the only change offered is the image the blank card never had.
    let (s, _, j) = send(
        &h.app,
        post_local(&format!("/api/characters/{cat}/check"), json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "update");
    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{cat}/remote-update"), None),
    )
    .await;
    assert_eq!(u["update"]["changes"], json!([]), "{u}");
    assert_eq!(u["update"]["image_changed"], true);
}

/// A stand-in Botbooru that counts requests and records who asked.
async fn botbooru_stand_in(card: Arc<Mutex<Vec<u8>>>, hits: Arc<Mutex<Vec<String>>>) -> Sites {
    let app = Router::new().route(
        "/download/png/{id}",
        route_get(move |headers: HeaderMap| {
            let (card, hits) = (card.clone(), hits.clone());
            async move {
                let ua = headers
                    .get("user-agent")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string();
                hits.lock().unwrap().push(ua);
                card.lock().unwrap().clone().into_response()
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
async fn botbooru_is_fetched_only_when_the_user_acts() {
    let card = Arc::new(Mutex::new(card_png(
        json!({"name": "Bea", "description": "a"}),
        1,
    )));
    let hits: Arc<Mutex<Vec<String>>> = Arc::default();
    let sites = botbooru_stand_in(card.clone(), hits.clone()).await;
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
    let count = || hits.lock().unwrap().len();

    // Import by link: one request, identified, and the source is linked.
    let (s, _, j) = send(
        &h.app,
        post_local(
            "/api/characters/import-url",
            json!({"op_id": "op-bb-0001", "url": "https://botbooru.com/post/5"}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = j["id"].as_i64().unwrap();
    assert_eq!(count(), 1);
    assert!(
        hits.lock().unwrap()[0].starts_with("RustyTavern/"),
        "requests name the client"
    );
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_eq!(v["source"]["kind"], "botbooru");
    assert_eq!(v["source"]["remote_id"], "5");

    // The watcher never contacts Botbooru, however overdue the source is.
    h.store
        .write(rt_store::Durability::Full, move |tx| {
            tx.execute(
                "UPDATE sources SET last_checked = 0 WHERE character_id = ?1",
                [id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(crate::updates::watch_once(&h.state).await, 0);
    assert_eq!(count(), 1, "a scheduled pass makes zero requests");

    // Check now: one request, a pending update with a field diff.
    *card.lock().unwrap() = card_png(json!({"name": "Bea", "description": "b"}), 1);
    let (s, _, j) = send(
        &h.app,
        post_local(&format!("/api/characters/{id}/check"), json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["status"], "update");
    assert_eq!(count(), 2);
    let (_, _, u) = send(
        &h.app,
        get(&format!("/api/characters/{id}/remote-update"), None),
    )
    .await;
    assert_eq!(u["update"]["changes"][0]["field"], "description");
    assert_eq!(u["update"]["changes"][0]["new"], "b");

    // Accepting keeps the old version.
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    let (rev, old_version) = (
        v["rev"].as_i64().unwrap(),
        v["version_id"].as_i64().unwrap(),
    );
    let (s, _, j) = send(
        &h.app,
        post_local(
            &format!("/api/characters/{id}/remote-update/accept"),
            json!({"op_id": "op-bb-0002", "base_rev": rev, "update_id": u["update"]["id"], "keep": []}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (_, _, v) = send(&h.app, get(&format!("/api/characters/{id}"), None)).await;
    assert_ne!(v["version_id"].as_i64().unwrap(), old_version);
    let kept: i64 = h
        .store
        .read(move |c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM card_versions WHERE character_id = ?1 AND id = ?2",
                [id, old_version],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(kept, 1, "the old version is kept");
    assert_eq!(count(), 2);
}

fn rt_store_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
