// SPDX-License-Identifier: AGPL-3.0-or-later

//! The benchmarks and their fixtures. Fixtures are generated from fixed
//! seeds, so every run builds the same data. Sizes follow the heavy cases
//! named in SYS-14: a 2,400-card library, a 41,000-message chat, 200 lore
//! entries with one of 100,000 characters, and a card carrying about 2
//! million characters of embedded lore.

use std::collections::BTreeMap;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use http_body_util::BodyExt;
use rt_server::auth::{self, AuthMode};
use rt_server::{AppState, router};
use rt_store::chats::{self, AuthorKind, ChatKind, NewChat, NewMessage, Part, PartKind};
use rt_store::library::{self, NewVersion};
use rt_store::{Durability, Store};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::Results;
use crate::count::{self, Work};

/// Runs every benchmark. Returns the gated counts and the (reported only)
/// timings in milliseconds.
pub fn run_all() -> Result<(Results, BTreeMap<String, f64>)> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut results = Results::new();
    let mut timings = BTreeMap::new();
    rt.block_on(async {
        let env = Env::new().await?;
        library_2400(&env, &mut results, &mut timings).await?;
        chat_41000(&env, &mut results, &mut timings).await?;
        history_10000(&env, &mut results, &mut timings).await?;
        image_reload(&env, &mut results, &mut timings).await?;
        anyhow::Ok(())
    })?;
    lore_200(&mut results, &mut timings);
    recall_41000(&mut results, &mut timings)?;
    card_2m(&mut results, &mut timings)?;
    Ok((results, timings))
}

/// A deterministic word stream, so fixture text has realistic lengths and
/// compresses like prose rather than like repeated bytes.
struct Words(u64);

impl Words {
    const LIST: &'static [&'static str] = &[
        "the", "rain", "lantern", "harbor", "quiet", "she", "smiled", "and", "stepped", "into",
        "tavern", "old", "map", "of", "a", "storm", "over", "glass", "sea", "he", "laughed",
        "softly", "while", "fire", "crackled", "near", "door", "with", "silver", "key", "night",
        "wind", "carried", "songs", "from", "distant", "ships",
    ];

    fn next(&mut self) -> &'static str {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Self::LIST[(self.0 % Self::LIST.len() as u64) as usize]
    }

    fn text(&mut self, chars: usize) -> String {
        let mut s = String::with_capacity(chars + 16);
        while s.len() < chars {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(self.next());
        }
        s
    }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([
            (x * 7 % 256) as u8,
            (y * 3 % 256) as u8,
            ((x ^ y) % 256) as u8,
            255,
        ])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encoding a PNG in memory");
    out.into_inner()
}

struct Env {
    _dir: tempfile::TempDir,
    store: Store,
    app: Router,
    user: i64,
    image: String,
}

impl Env {
    async fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path())?;
        auth::prepare(&store, AuthMode::Local).await?;
        let user = store
            .read(|c| rt_store::users::by_handle(c, auth::LOCAL_USER))
            .await?
            .context("the local user")?
            .id;
        let put = store.blobs().put(&png(1024, 1536))?;
        let image = put.hash.to_hex();
        store
            .write(Durability::Full, move |tx| {
                rt_store::blobs::record(tx, &put)
            })
            .await?;
        let app = router(AppState::new(store.clone(), AuthMode::Local));
        Ok(Env {
            _dir: dir,
            store,
            app,
            user,
            image,
        })
    }

    async fn get(&self, path: &str, etag: Option<&str>) -> Result<(StatusCode, Vec<u8>)> {
        let mut b = Request::get(path);
        if let Some(e) = etag {
            b = b.header(header::IF_NONE_MATCH, e);
        }
        let res = self.app.clone().oneshot(b.body(Body::empty())?).await?;
        let status = res.status();
        let body = res.into_body().collect().await?.to_bytes().to_vec();
        Ok((status, body))
    }

    /// Work done by one request, after a warm-up: the least of three runs,
    /// so a one-off cache fill in a pool thread does not count.
    async fn measure(&self, path: &str, etag: Option<&str>) -> Result<(Work, usize, f64)> {
        let (status, _) = self.get(path, etag).await?;
        if !status.is_success() && status != StatusCode::NOT_MODIFIED {
            bail!("GET {path} answered {status}");
        }
        let mut best: Option<(Work, usize, f64)> = None;
        for _ in 0..3 {
            let start = count::now();
            let t = Instant::now();
            let (_, body) = self.get(path, etag).await?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let w = count::since(start);
            if best.as_ref().is_none_or(|b| w.allocs < b.0.allocs) {
                best = Some((w, body.len(), ms));
            }
        }
        Ok(best.expect("three runs"))
    }
}

fn put(r: &mut Results, bench: &str, metric: &str, v: u64) {
    r.entry(bench.into()).or_default().insert(metric.into(), v);
}

/// The character list endpoint over a 2,400-card library with tags.
async fn library_2400(env: &Env, r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    let user = env.user;
    let image = env.image.clone();
    env.store
        .write(Durability::Normal, move |tx| {
            let mut w = Words(0x9E37_79B9_7F4A_7C15);
            let tags: Vec<i64> = (0..300)
                .map(|i| library::ensure_tag(tx, user, &format!("tag-{i:03}"), false, None, None))
                .collect::<rt_store::Result<_>>()?;
            for i in 0..2400u32 {
                let name = format!("Character {i:04}");
                let card = json!({
                    "spec": "chara_card_v2", "spec_version": "2.0",
                    "data": {
                        "name": name,
                        "description": w.text(1500),
                        "personality": w.text(200),
                        "scenario": w.text(300),
                        "first_mes": w.text(600),
                        "tags": [w.next(), w.next()],
                    }
                })
                .to_string();
                let (id, _) = library::create_character(
                    tx,
                    user,
                    i % 17 == 0,
                    &NewVersion {
                        spec: "v2",
                        name: &name,
                        creator: Some("perf"),
                        image_hash: Some(&image),
                        image_animated: false,
                        card_json: card.as_bytes(),
                        v2_companion: None,
                        assets: None,
                        source_ref: None,
                        reason: "perf fixture",
                    },
                )?;
                for k in 0..4 {
                    library::tag_character(tx, id, tags[((i * 7 + k * 31) % 300) as usize])?;
                }
            }
            Ok(())
        })
        .await?;
    let (w, bytes, ms) = env.measure("/api/characters", None).await?;
    put(r, "library_2400", "response_bytes", bytes as u64);
    put(r, "library_2400", "allocs", w.allocs);
    put(r, "library_2400", "alloc_bytes", w.bytes);
    t.insert("library_2400".into(), ms);
    Ok(())
}

/// A chat of `n` messages. `raw` is the size of the source line an imported
/// message keeps.
async fn long_chat(env: &Env, n: i64, raw: usize) -> Result<i64> {
    let user = env.user;
    let chat = env
        .store
        .write(Durability::Normal, move |tx| {
            let raw_line = (raw > 0).then(|| "x".repeat(raw));
            let mut w = Words(0xD1B5_4A32_D192_ED03);
            let chat = chats::create_chat(
                tx,
                &NewChat {
                    user_id: user,
                    kind: ChatKind::Solo,
                    group_id: None,
                    title: "Long chat",
                    metadata: None,
                    created_at: 1_700_000_000,
                },
            )?;
            for i in 0..n {
                let user_turn = i % 2 == 0;
                chats::append_message(
                    tx,
                    chat,
                    &NewMessage {
                        author_kind: if user_turn {
                            AuthorKind::User
                        } else {
                            AuthorKind::Character
                        },
                        author_id: None,
                        author_name: if user_turn { "You" } else { "Mira" },
                        hidden: false,
                        swipes: vec![vec![Part {
                            kind: PartKind::Text,
                            content: w.text(if user_turn { 160 } else { 700 }),
                        }]],
                        active_swipe: 0,
                        extra: None,
                        import_raw: raw_line.as_deref(),
                        created_at: 1_700_000_000 + i * 30,
                    },
                )?;
            }
            Ok(chat)
        })
        .await?;
    Ok(chat)
}

/// Opening a 41,000-message chat sends only the last page.
async fn chat_41000(env: &Env, r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    let chat = long_chat(env, 41_000, 0).await?;
    let (w, bytes, ms) = env.measure(&format!("/api/chats/{chat}"), None).await?;
    let v: Value = serde_json::from_slice(&env.get(&format!("/api/chats/{chat}"), None).await?.1)?;
    let sent = v["messages"].as_array().map_or(0, Vec::len);
    put(r, "chat_41000", "response_bytes", bytes as u64);
    put(r, "chat_41000", "messages_sent", sent as u64);
    put(r, "chat_41000", "allocs", w.allocs);
    put(r, "chat_41000", "alloc_bytes", w.bytes);
    t.insert("chat_41000".into(), ms);
    Ok(())
}

/// Paging an imported chat of 10,000 messages reads one page at a time, at
/// either end and in both directions. The counts are of the worst page.
async fn history_10000(env: &Env, r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    let chat = long_chat(env, 10_000, 6_000).await?;
    let base = format!("/api/chats/{chat}/history?limit=200");
    let (mut worst, mut worst_bytes, mut worst_ms) = (count::Work::default(), 0, 0f64);
    for (dir, back) in [("before", "prev"), ("after", "next")] {
        let (mut from, mut sent) = (String::new(), 0);
        loop {
            let path = format!("{base}&dir={dir}{from}");
            let (w, bytes, ms) = env.measure(&path, None).await?;
            worst.allocs = worst.allocs.max(w.allocs);
            worst.bytes = worst.bytes.max(w.bytes);
            worst_bytes = worst_bytes.max(bytes);
            worst_ms = worst_ms.max(ms);
            let v: Value = serde_json::from_slice(&env.get(&path, None).await?.1)?;
            sent += v["messages"].as_array().map_or(0, Vec::len);
            match v[back].as_i64() {
                Some(id) => from = format!("&from={id}"),
                None => break,
            }
        }
        anyhow::ensure!(sent == 10_000, "{dir}: {sent} messages");
    }
    put(r, "history_10000", "allocs", worst.allocs);
    put(r, "history_10000", "alloc_bytes", worst.bytes);
    put(r, "history_10000", "response_bytes", worst_bytes as u64);
    t.insert("history_10000".into(), worst_ms);
    Ok(())
}

/// A shown thumbnail is small, and a reload with nothing changed sends no
/// image bytes.
async fn image_reload(env: &Env, r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    let path = format!("/api/images/{}/small", env.image);
    let first = env
        .app
        .clone()
        .oneshot(Request::get(&path).body(Body::empty())?)
        .await?;
    let etag = first
        .headers()
        .get(header::ETAG)
        .context("thumbnails carry an ETag")?
        .to_str()?
        .to_string();
    let thumb = first.into_body().collect().await?.to_bytes().len();
    let (_, again, ms) = env.measure(&path, Some(&etag)).await?;
    put(r, "image_reload", "thumbnail_bytes", thumb as u64);
    put(r, "image_reload", "reload_body_bytes", again as u64);
    t.insert("image_reload".into(), ms);
    Ok(())
}

/// World Info over 200 entries, one of them 100,000 characters long.
fn lore_200(r: &mut Results, t: &mut BTreeMap<String, f64>) {
    let mut w = Words(0x2545_F491_4F6C_DD1D);
    let mut entries = serde_json::Map::new();
    for i in 0..200 {
        let len = if i == 7 { 100_000 } else { 600 };
        entries.insert(
            i.to_string(),
            json!({
                "uid": i, "key": [format!("key{i}"), w.next()], "keysecondary": [],
                "comment": format!("entry {i}"), "content": w.text(len),
                "constant": i % 50 == 0, "selective": true, "order": 100 + i,
                "position": i % 2, "probability": 100, "useProbability": true,
            }),
        );
    }
    let book = json!({ "entries": entries });
    let history: Vec<String> = (0..40)
        .map(|i| format!("{} key{} {}", w.text(400), i * 5, w.text(200)))
        .collect();
    let settings = rt_prompt::lore::Settings {
        scan_depth: 40,
        budget: 200_000,
        max_recursion: 3,
    };
    let start = count::now();
    let clock = Instant::now();
    let parsed = rt_prompt::lore::parse_book("perf", &book);
    let mut roll = || 0.0;
    let out = rt_prompt::lore::activate(
        &parsed,
        &history,
        &settings,
        &|s: &str| s.len() / 4,
        &mut roll,
    );
    let ms = clock.elapsed().as_secs_f64() * 1000.0;
    let work = count::since(start);
    put(r, "lore_200", "allocs", work.allocs);
    put(r, "lore_200", "alloc_bytes", work.bytes);
    put(
        r,
        "lore_200",
        "activated",
        (out.before.len() + out.after.len() + out.depth.len()) as u64,
    );
    t.insert("lore_200".into(), ms);
}

/// Looking through a 41,000-message chat for what the newest message brings
/// back.
fn recall_41000(r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    use rt_prompt::recall::{Ask, Level, Limits, Line, recall};
    let mut w = Words(0xBB67_AE85_84CA_A73B);
    let mut lines: Vec<Line> = (0..41_000)
        .map(|i| Line {
            id: i as i64,
            number: i + 1,
            name: "Mira".into(),
            text: w.text(if i % 2 == 0 { 160 } else { 700 }),
            in_prompt: false,
        })
        .collect();
    lines[1].text.push_str(" She hid the locket.");
    let newest = format!("Where is the locket? {}", w.text(400));
    let before = w.text(700);
    let limits = Limits {
        level: Level::Quiet,
        messages: 4,
        tokens: 800,
    };
    let ask = Ask {
        newest: &newest,
        before: &before,
        before_id: None,
    };
    // The word lists are read once for the whole program.
    recall(ask, &[], limits, &|_| String::new(), &|_| 0);
    let start = count::now();
    let clock = Instant::now();
    let found = recall(
        ask,
        &lines,
        limits,
        &|line| line.text.clone(),
        &rt_prompt::estimate_tokens,
    );
    let ms = clock.elapsed().as_secs_f64() * 1000.0;
    let work = count::since(start);
    if found.len() != 1 || found[0].number != 2 {
        bail!("recall did not find the one message");
    }
    put(r, "recall_41000", "allocs", work.allocs);
    put(r, "recall_41000", "alloc_bytes", work.bytes);
    t.insert("recall_41000".into(), ms);
    Ok(())
}

/// Importing a PNG card that carries about 2 million characters of lore.
fn card_2m(r: &mut Results, t: &mut BTreeMap<String, f64>) -> Result<()> {
    let mut w = Words(0x6A09_E667_F3BC_C909);
    let entries: Vec<Value> = (0..400)
        .map(|i| json!({"id": i, "keys": [format!("k{i}")], "content": w.text(5000), "enabled": true, "insertion_order": i}))
        .collect();
    let card = json!({
        "spec": "chara_card_v2", "spec_version": "2.0",
        "data": { "name": "Heavy", "description": w.text(4000), "character_book": { "entries": entries } }
    })
    .to_string();
    let b64 = base64::engine::general_purpose::STANDARD.encode(card.as_bytes());
    let file = rt_core::png::with_text_chunk(&png(256, 384), "chara", b64.as_bytes())?;
    let start = count::now();
    let clock = Instant::now();
    let imported = rt_core::card::import(&file)?;
    let ms = clock.elapsed().as_secs_f64() * 1000.0;
    let work = count::since(start);
    if imported.card.name() != "Heavy" {
        bail!("the heavy card did not import");
    }
    put(r, "card_2m", "card_json_bytes", card.len() as u64);
    put(r, "card_2m", "allocs", work.allocs);
    put(r, "card_2m", "alloc_bytes", work.bytes);
    t.insert("card_2m".into(), ms);
    Ok(())
}
