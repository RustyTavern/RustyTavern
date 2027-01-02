// SPDX-License-Identifier: AGPL-3.0-or-later

//! The character library (LIB-03).

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use rt_core::card::{self, CardJson};
use rt_store::blobs::{self, BlobStore};
use rt_store::card_assets;
use rt_store::library::{self, CharacterView, ListEntry, TagView};
use rt_store::rusqlite::Connection;
use rt_store::server_extensions;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::chats::op;
use crate::error::{ApiError, ApiResult};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/characters", routing::get(list).post(create))
        .route(
            "/api/characters/import",
            routing::post(import).layer(axum::extract::DefaultBodyLimit::max(MAX_CARD_BYTES)),
        )
        .route("/api/characters/{id}", routing::get(get_one))
        .route("/api/characters/{id}/update", routing::post(update))
        .route("/api/characters/{id}/restore", routing::post(restore))
        .route(
            "/api/characters/{id}/image",
            routing::post(set_image).layer(axum::extract::DefaultBodyLimit::max(MAX_CARD_BYTES)),
        )
        .route("/api/characters/{id}/export", routing::get(export))
        .route("/api/characters/{id}/favorite", routing::post(favorite))
        .route("/api/characters/{id}/follow", routing::post(follow))
        .route("/api/tags", routing::post(create_tag))
        .route("/api/tags/assign", routing::post(assign))
        .route("/api/tags/{id}/update", routing::post(update_tag))
}

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// Words that must all appear in the name or creator, any case.
    pub q: Option<String>,
    /// Only characters with this tag id.
    pub tag: Option<i64>,
    /// Comma-separated tag ids that must all be on a character.
    pub tags: Option<String>,
    /// Comma-separated tag ids a character must not have.
    pub not_tags: Option<String>,
    pub favorite: Option<bool>,
    /// `created` (default, newest first), `name`, `last_chat`, `chats`.
    pub sort: Option<String>,
    pub offset: Option<usize>,
    /// Omit for the whole list: 2,400 entries are about 300 KB, and the
    /// client filters and sorts them locally.
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ListResult {
    pub total: usize,
    pub characters: Vec<ListEntry>,
    pub tags: Vec<TagView>,
}

pub fn filter(mut all: Vec<ListEntry>, q: &ListQuery) -> (usize, Vec<ListEntry>) {
    let words: Vec<String> =
        q.q.as_deref()
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
    let ids = |s: &Option<String>| -> Vec<i64> {
        s.as_deref()
            .unwrap_or("")
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect()
    };
    let mut want = ids(&q.tags);
    want.extend(q.tag);
    let avoid = ids(&q.not_tags);
    all.retain(|e| {
        let hay = format!("{} {}", e.name, e.creator.as_deref().unwrap_or("")).to_lowercase();
        words.iter().all(|w| hay.contains(w))
            && want.iter().all(|t| e.tags.contains(t))
            && !avoid.iter().any(|t| e.tags.contains(t))
            && q.favorite.is_none_or(|f| e.favorite == f)
    });
    match q.sort.as_deref() {
        Some("name") => all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id)),
        Some("last_chat") => all.sort_by_key(|e| std::cmp::Reverse((e.last_chat_at, e.id))),
        Some("chats") => all.sort_by_key(|e| std::cmp::Reverse((e.chats, e.id))),
        _ => {}
    }
    let total = all.len();
    let offset = q.offset.unwrap_or(0).min(total);
    let end = q.limit.map_or(total, |l| (offset + l).min(total));
    (total, all.drain(offset..end).collect())
}

/// `GET /api/characters?q=&tags=&not_tags=&favorite=&sort=&offset=&limit=`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<ListResult>> {
    let (all, tags) = state
        .store
        .read(move |c| Ok((library::list(c, user.id)?, library::tags(c, user.id)?)))
        .await?;
    let (total, characters) = filter(all, &q);
    Ok(Json(ListResult {
        total,
        characters,
        tags,
    }))
}

#[derive(Debug, Deserialize)]
pub struct FavoriteBody {
    pub op_id: String,
    pub base_rev: i64,
    pub favorite: bool,
}

#[derive(Debug, Serialize)]
struct Rev {
    rev: i64,
}

/// `POST /api/characters/{id}/favorite`
pub async fn favorite(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<FavoriteBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/favorite"),
        move |tx| {
            let rev = library::favorite(tx, uid, id, b.base_rev, b.favorite)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct FollowBody {
    pub op_id: String,
    pub base_rev: i64,
    /// `pin`, `latest`, or `null` for the user's default.
    pub policy: Option<String>,
}

/// `POST /api/characters/{id}/follow`: whether new chats pin the version
/// they start with or follow the latest (LIB-06).
pub async fn follow(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<FollowBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/follow"),
        move |tx| {
            let rev = library::set_follow_policy(tx, uid, id, b.base_rev, b.policy.as_deref())?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

/// Largest card file or avatar accepted; big animated cards reach tens of MB.
pub const MAX_CARD_BYTES: usize = 64 << 20;

/// `GET /api/characters/{id}`: everything the editor shows.
pub async fn get_one(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
) -> ApiResult<Json<CharacterView>> {
    Ok(Json(
        state
            .store
            .read(move |c| library::character(c, user.id, id))
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub op_id: String,
    pub fields: Map<String, Value>,
}

/// `POST /api/characters {op_id, fields}`: a new character from scratch.
pub async fn create(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "characters/new".into(),
        move |tx| {
            let (id, rev) = library::create_blank(tx, uid, b.fields)?;
            Ok((json!({ "id": id, "rev": rev }), Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct EditBody {
    pub op_id: String,
    pub base_rev: i64,
    /// Card fields to set; `null` removes one.
    pub fields: Map<String, Value>,
}

/// `POST /api/characters/{id}/update`: saves a new card version.
pub async fn update(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<EditBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/update"),
        move |tx| {
            let rev = library::edit(tx, uid, id, b.base_rev, &b.fields)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct RestoreBody {
    pub op_id: String,
    pub base_rev: i64,
    pub version_id: i64,
}

/// `POST /api/characters/{id}/restore`: an older version becomes current.
pub async fn restore(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<RestoreBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("character/{id}/restore"),
        move |tx| {
            let rev = library::restore_version(tx, uid, id, b.base_rev, b.version_id)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

/// An avatar as stored: a PNG without card chunks. Other formats are
/// converted to PNG so the card can always be exported as a PNG.
pub fn avatar_png(bytes: &[u8]) -> Result<(Vec<u8>, bool), String> {
    if bytes.starts_with(b"\x89PNG") {
        let split = rt_core::png::split(bytes).map_err(|e| e.to_string())?;
        return Ok((split.image, split.animated));
    }
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((out.into_inner(), false))
}

pub(crate) fn bad_image(e: String) -> ApiError {
    ApiError::bad_request(format!(
        "This image could not be read ({e}). Send a PNG, JPEG, GIF or WebP image."
    ))
}

#[derive(Debug, Deserialize)]
pub struct ImageParams {
    pub op_id: String,
    pub base_rev: i64,
}

/// `POST /api/characters/{id}/image?op_id=..&base_rev=..` with the image as
/// the body. The old image stays with the old version.
pub async fn set_image(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    Query(p): Query<ImageParams>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let blob_store = state.store.blobs();
    let (put, animated) = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let (png, animated) = avatar_png(&body).map_err(bad_image)?;
        Ok((blob_store.put(&png)?, animated))
    })
    .await
    .map_err(ApiError::internal)??;
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        p.op_id,
        format!("character/{id}/image"),
        move |tx| {
            blobs::record(tx, &put)?;
            let rev = library::set_image(tx, uid, id, p.base_rev, &put.hash.to_hex(), animated)?;
            Ok((Rev { rev }, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct ImportParams {
    pub op_id: String,
}

/// `POST /api/characters/import?op_id=..` with a card file as the body: a
/// PNG card (V1, V2 or V3), card JSON or CHARX. Always a new character.
pub async fn import(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(p): Query<ImportParams>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    import_card(
        &state,
        user.id,
        &headers,
        p.op_id,
        "characters/import".into(),
        body.to_vec(),
        "import-file",
        None,
    )
    .await
}

/// Where an imported card came from, recorded with the new character.
pub struct ImportSource {
    pub kind: &'static str,
    pub remote_id: String,
    pub url: String,
    pub etag: Option<String>,
    pub remote_updated: Option<String>,
}

/// A card file that was read, with its picture and files stored.
pub(crate) struct ReadCard {
    imported: card::ImportedCard,
    put: Option<blobs::Put>,
    assets: card_assets::Stored,
    /// Hash of the whole file.
    hash: String,
}

/// Stores the files that came with a card. They leave `imported`, since a
/// big card would otherwise stay in memory until it is saved.
pub(crate) fn store_files(
    blobs: &BlobStore,
    imported: &mut card::ImportedCard,
) -> rt_store::Result<card_assets::Stored> {
    let files = std::mem::take(&mut imported.assets);
    card_assets::store(
        blobs,
        files.iter().map(|f| (f.path.as_str(), f.bytes.as_slice())),
    )
}

/// Reads a card file and stores its picture and files, ready for a
/// transaction.
pub(crate) async fn read_card(state: &AppState, body: Vec<u8>) -> ApiResult<ReadCard> {
    let blob_store = state.store.blobs();
    tokio::task::spawn_blocking(move || {
        let hash = blake3::hash(&body).to_hex().to_string();
        let mut imported = card::import(&body).map_err(|e| {
            ApiError::bad_request(format!(
                "This file is not a character card ({e}). Send a PNG card, card JSON or CHARX file."
            ))
        })?;
        let put = match &imported.image {
            Some(img) => {
                let (png, _) = avatar_png(img).map_err(bad_image)?;
                Some(blob_store.put(&png)?)
            }
            None => None,
        };
        let assets = store_files(&blob_store, &mut imported)?;
        Ok(ReadCard {
            imported,
            put,
            assets,
            hash,
        })
    })
    .await
    .map_err(ApiError::internal)?
}

impl ReadCard {
    /// Its picture, recorded in this transaction, and whether it moves.
    pub(crate) fn picture(&self, tx: &Connection) -> rt_store::Result<Option<(String, bool)>> {
        let Some(put) = &self.put else {
            return Ok(None);
        };
        blobs::record(tx, put)?;
        Ok(Some((put.hash.to_hex(), self.imported.animated)))
    }

    /// Makes a new character of it, linked to `source` when given. Wake
    /// `state.wake.wasm` once the transaction is through.
    pub(crate) fn create(
        &self,
        tx: &Connection,
        uid: i64,
        reason: &str,
        source: Option<&ImportSource>,
    ) -> rt_store::Result<CharacterView> {
        let image = self.picture(tx)?.map(|(hash, _)| hash);
        let c = &self.imported.card;
        let (id, _) = library::create_character(
            tx,
            uid,
            false,
            &library::NewVersion {
                spec: library::spec_name(c.spec()),
                name: c.name(),
                creator: c.creator(),
                image_hash: image.as_deref(),
                image_animated: self.imported.animated,
                card_json: c.raw(),
                v2_companion: self.imported.v2_companion.as_ref().map(CardJson::raw),
                assets: self.assets.record(tx)?,
                source_ref: source.map(|s| s.url.as_str()),
                reason,
            },
        )?;
        rt_store::tag_rules::tag_card(tx, uid, id, &c.tags())?;
        // Every import path (file, link, inbox) lands here; other open
        // apps learn of the card from this event.
        library::emit_character(tx, uid, id, "created")?;
        server_extensions::queue(
            tx,
            uid,
            server_extensions::IMPORT,
            &json!({ "character_id": id }),
        )?;
        if let Some(s) = source {
            rt_store::sources::link(
                tx,
                id,
                &rt_store::sources::NewSource {
                    kind: s.kind,
                    remote_id: &s.remote_id,
                    url: &s.url,
                    etag: s.etag.as_deref(),
                    remote_updated: s.remote_updated.as_deref(),
                    remote_hash: &self.hash,
                    remote_card: c.raw(),
                    remote_image: image.as_deref(),
                },
            )?;
        }
        library::character(tx, uid, id)
    }
}

/// Turns card bytes into a new character, linked to `source` when given.
#[allow(clippy::too_many_arguments)]
pub async fn import_card(
    state: &AppState,
    uid: i64,
    headers: &HeaderMap,
    op_id: String,
    target: String,
    body: Vec<u8>,
    reason: &'static str,
    source: Option<ImportSource>,
) -> ApiResult<Json<Value>> {
    let file = read_card(state, body).await?;
    op(state, uid, headers, op_id, target, move |tx| {
        let view = file.create(tx, uid, reason, source.as_ref())?;
        let name = file.imported.card.name();
        Ok((
            json!({ "id": view.id, "rev": view.rev, "name": name, "existing": false }),
            Some(view.rev),
        ))
    })
    .await
    .inspect(|_| state.wake.wasm.notify_one())
}

#[derive(Debug, Deserialize)]
pub struct ExportParams {
    /// `png` (default) or `json`.
    pub format: Option<String>,
    /// An older version; the current one when omitted.
    pub version: Option<i64>,
}

/// A plain image for cards that never had one, since a card PNG needs one.
pub(crate) fn placeholder_png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(400, 600, image::Rgb([96, 96, 104]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encoding a PNG in memory cannot fail");
    out.into_inner()
}

/// A card as a PNG file, on a plain picture when it has no PNG image.
pub(crate) fn card_png(
    image: Option<Vec<u8>>,
    card_json: Vec<u8>,
    v2_companion: Option<Vec<u8>>,
) -> Result<Vec<u8>, card::CardError> {
    let card = CardJson::parse(card_json)?;
    let companion = v2_companion.map(CardJson::parse).transpose()?;
    let image = image
        .filter(|b| b.starts_with(b"\x89PNG"))
        .unwrap_or_else(placeholder_png);
    card::export_png(&image, &card, companion.as_ref())
}

fn file_name(name: &str, ext: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim();
    format!(
        "{}.{ext}",
        if clean.is_empty() { "character" } else { clean }
    )
}

/// `attachment` header with an ASCII `filename` fallback and the real name in
/// `filename*` (RFC 6266), because header values cannot carry other characters.
fn content_disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

/// `GET /api/characters/{id}/export?format=png|json&version=`: a card file
/// SillyTavern and other frontends read (LIB-21).
pub async fn export(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    Query(p): Query<ExportParams>,
) -> ApiResult<Response> {
    let uid = user.id;
    let v = state
        .store
        .read(move |c| {
            library::character(c, uid, id)?;
            let v = match p.version {
                Some(v) => library::version(c, v)?.filter(|v| v.character_id == id),
                None => library::current_version(c, id)?,
            };
            v.ok_or_else(|| rt_store::StoreError::NotFound(format!("Character {id}")))
        })
        .await?;
    let json_only = p.format.as_deref() == Some("json");
    let blob_store = state.store.blobs();
    let (bytes, ext, mime) = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        if json_only {
            return Ok((v.card_json, "json", "application/json"));
        }
        let image = match v.image_hash.as_deref().map(str::parse::<blobs::BlobHash>) {
            Some(Ok(h)) => blob_store.get(&h)?,
            _ => None,
        };
        let out = card_png(image, v.card_json, v.v2_companion).map_err(ApiError::internal)?;
        Ok((out, "png", "image/png"))
    })
    .await
    .map_err(ApiError::internal)??;
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&content_disposition(&file_name(&v.name, ext))) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok((h, bytes).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TagBody {
    pub op_id: String,
    pub name: String,
    #[serde(default)]
    pub folder: bool,
    pub color: Option<String>,
    pub color2: Option<String>,
}

/// `POST /api/tags {op_id, name, folder?, color?, color2?}`
pub async fn create_tag(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<TagBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        "tags/new".into(),
        move |tx| {
            let tag = rt_store::tags::create(
                tx,
                uid,
                &b.name,
                b.folder,
                b.color.as_deref(),
                b.color2.as_deref(),
            )?;
            let rev = tag.rev;
            Ok((tag, Some(rev)))
        },
    )
    .await
}

/// `Some(None)` for an explicit `null`, so a color can be cleared.
fn nullable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct TagPatchBody {
    pub op_id: String,
    pub base_rev: i64,
    pub name: Option<String>,
    pub folder: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    pub color: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub color2: Option<Option<String>>,
}

/// `POST /api/tags/{id}/update`: rename, recolor, or switch folder mode.
pub async fn update_tag(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(b): Json<TagPatchBody>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("tag/{id}/update"),
        move |tx| {
            let tag = rt_store::tags::update(
                tx,
                uid,
                id,
                b.base_rev,
                &rt_store::tags::Patch {
                    name: b.name,
                    folder: b.folder,
                    color: b.color,
                    color2: b.color2,
                },
            )?;
            let rev = tag.rev;
            Ok((tag, Some(rev)))
        },
    )
    .await
}

#[derive(Debug, Deserialize)]
pub struct AssignBody {
    pub op_id: String,
    pub tag_id: i64,
    pub character_ids: Vec<i64>,
    /// `false` removes the tag.
    #[serde(default = "yes")]
    pub add: bool,
}

fn yes() -> bool {
    true
}

/// `POST /api/tags/assign {op_id, tag_id, character_ids, add?}`: tag or
/// untag several characters at once.
pub async fn assign(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<AssignBody>,
) -> ApiResult<Json<Value>> {
    if b.character_ids.len() > 10_000 {
        return Err(ApiError::bad_request(
            "Tag at most 10,000 characters at once.",
        ));
    }
    let uid = user.id;
    op(
        &state,
        uid,
        &headers,
        b.op_id,
        format!("tag/{}/assign", b.tag_id),
        move |tx| {
            let changed = rt_store::tags::assign(tx, uid, b.tag_id, &b.character_ids, b.add)?;
            Ok((json!({ "changed": changed }), None))
        },
    )
    .await
}

#[cfg(test)]
mod disposition_tests {
    use super::*;

    #[test]
    fn non_ascii_name_gets_fallback_and_utf8_name() {
        let d = content_disposition(&file_name("Öst", "png"));
        assert_eq!(
            d,
            "attachment; filename=\"_st.png\"; filename*=UTF-8''%C3%96st.png"
        );
        assert!(HeaderValue::from_str(&d).is_ok());
    }

    #[test]
    fn ascii_name_keeps_both_forms() {
        let d = content_disposition("Ann.png");
        assert!(d.contains("filename=\"Ann.png\""));
        assert!(d.contains("filename*=UTF-8''Ann.png"));
    }
}
