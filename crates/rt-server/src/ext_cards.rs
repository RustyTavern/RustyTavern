// SPDX-License-Identifier: AGPL-3.0-or-later

//! Cards an extension wrote (EXT-15, docs/extensions.md, "Handing over a
//! card"). The app page shows the card first, and the user picks what
//! happens: a PNG file, or a character in the library. The only character
//! that can change here is one the same extension made for the same user.

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rt_ext::manifest::CHARACTERS_CREATE;
use rt_store::StoreError;
use rt_store::library::{self, CharacterView};
use rt_store::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::characters::{MAX_CARD_BYTES, ReadCard, avatar_png, bad_image, card_png, read_card};
use crate::chats::op;
use crate::error::{ApiError, ApiResult};
use crate::ext_calls::check;

/// A picture of the largest size as base64, with room for the text.
const MAX_BODY: usize = MAX_CARD_BYTES / 3 * 4 + (4 << 20);

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/ext/{id}/cards/png", post(png))
        .route("/api/ext/{id}/cards/add", post(add))
        .route("/api/ext/{id}/cards/saved", get(saved))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

type User = axum::Extension<CurrentUser>;

/// The text of a card. Only these fields: regex scripts, lorebooks and other
/// parts that act on a chat cannot come in this way unseen. One that is left
/// out is empty in a new character and stays as it is in an existing one.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CardFields {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_mes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mes_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alternate_greetings: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_history_instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub character_version: Option<String>,
}

impl CardFields {
    /// The fields that were sent, named as in the card format.
    fn sent(&self) -> ApiResult<Map<String, Value>> {
        if self.name.trim().is_empty() {
            return Err(ApiError::bad_request("A character needs a name."));
        }
        match serde_json::to_value(self) {
            Ok(Value::Object(m)) => Ok(m),
            other => Err(ApiError::internal(format!(
                "a card is not an object: {other:?}"
            ))),
        }
    }

    /// The whole card as V3 JSON, with every field the format requires.
    fn v3(&self) -> ApiResult<Vec<u8>> {
        let mut data = self.sent()?;
        for text in [
            "description",
            "personality",
            "scenario",
            "first_mes",
            "mes_example",
            "creator_notes",
            "system_prompt",
            "post_history_instructions",
            "creator",
            "character_version",
        ] {
            data.entry(text).or_insert_with(|| json!(""));
        }
        for list in ["alternate_greetings", "tags", "group_only_greetings"] {
            data.entry(list).or_insert_with(|| json!([]));
        }
        data.insert("extensions".into(), json!({}));
        let card = json!({"spec": "chara_card_v3", "spec_version": "3.0", "data": data});
        serde_json::to_vec(&card).map_err(ApiError::internal)
    }
}

/// The card file: a PNG on `image`, or on a plain picture without one.
async fn png_of(card: &CardFields, image: Option<String>) -> ApiResult<Vec<u8>> {
    let v3 = card.v3()?;
    tokio::task::spawn_blocking(move || {
        let image = match image {
            None => None,
            Some(text) => {
                let bytes = STANDARD
                    .decode(text)
                    .map_err(|e| ApiError::bad_request(format!("image is not base64: {e}")))?;
                Some(avatar_png(&bytes).map_err(bad_image)?.0)
            }
        };
        card_png(image, v3, None).map_err(ApiError::internal)
    })
    .await
    .map_err(ApiError::internal)?
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PngBody {
    pub card: CardFields,
    pub image: Option<String>,
}

/// `POST /api/ext/{id}/cards/png`: the card as a file. Stores nothing.
pub async fn png(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Json(b): Json<PngBody>,
) -> ApiResult<Response> {
    check(&state, &user, &id, CHARACTERS_CREATE).await?;
    let bytes = png_of(&b.card, b.image).await?;
    Ok(([(header::CONTENT_TYPE, "image/png")], bytes).into_response())
}

/// Longest key an extension can give a card.
const MAX_KEY: usize = 200;

/// The name in `import_links` for the cards of one extension. The link is
/// what lets it update a character: it exists only for one it made itself.
fn link_source(extension: &str) -> String {
    format!("ext:{extension}")
}

fn check_key(key: &str) -> ApiResult<()> {
    if key.is_empty() || key.len() > MAX_KEY {
        return Err(ApiError::bad_request(format!(
            "The key of a card must have 1 to {MAX_KEY} bytes."
        )));
    }
    Ok(())
}

/// What a character's current version holds, to see later if it changed.
fn content(tx: &Connection, id: i64) -> rt_store::Result<String> {
    let v = library::current_version(tx, id)?
        .ok_or_else(|| StoreError::NotFound(format!("Character {id}")))?;
    Ok(library::version_hash(&v.card_json, v.image_hash.as_deref()))
}

/// The character a card with this key was saved as. One in the trash does
/// not count: the user threw it away, so the next save makes a new one.
fn saved_as(
    c: &Connection,
    uid: i64,
    extension: &str,
    key: &str,
) -> rt_store::Result<Option<(CharacterView, library::ImportLink)>> {
    let Some(link) = library::import_link(c, uid, &link_source(extension), key)? else {
        return Ok(None);
    };
    match library::character(c, uid, link.entity_id) {
        Ok(view) => Ok(Some((view, link))),
        Err(StoreError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[derive(Debug, Deserialize)]
pub struct SavedParams {
    pub key: String,
}

/// `GET /api/ext/{id}/cards/saved?key=`: the character this card was saved
/// as, for the app's dialog.
pub async fn saved(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    Query(p): Query<SavedParams>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, CHARACTERS_CREATE).await?;
    check_key(&p.key)?;
    let uid = user.0.0.id;
    let character = state
        .store
        .read(move |c| {
            let Some((view, link)) = saved_as(c, uid, &id, &p.key)? else {
                return Ok(None);
            };
            let changed = content(c, view.id)? != link.content_hash;
            Ok(Some(json!({
                "id": view.id, "rev": view.rev, "name": view.fields.get("name"), "changed": changed,
            })))
        })
        .await?;
    Ok(Json(json!({ "character": character })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddBody {
    pub op_id: String,
    pub card: CardFields,
    pub image: Option<String>,
    /// Names the card within the extension. The same key again updates the
    /// character the first one made.
    #[serde(default)]
    pub key: Option<String>,
    /// Revision of the character the user was told this updates. Left out,
    /// they were told it makes a new one.
    #[serde(default)]
    pub base_rev: Option<i64>,
}

/// `POST /api/ext/{id}/cards/add`: the card as a new character, or as a new
/// version of the one it was saved as before.
pub async fn add(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, CHARACTERS_CREATE).await?;
    if let Some(key) = &b.key {
        check_key(key)?;
    }
    // Without a picture the character has none, instead of the plain one a
    // file needs.
    let file = match b.image {
        Some(image) => png_of(&b.card, Some(image)).await?,
        None => b.card.v3()?,
    };
    let file = read_card(&state, file).await?;
    let sent = b.card.sent()?;
    let target = format!("ext/{id}/cards");
    let uid = user.0.0.id;
    let (key, base_rev) = (b.key, b.base_rev);
    op(&state, uid, &headers, b.op_id, target, move |tx| {
        let before = match &key {
            Some(key) => saved_as(tx, uid, &id, key)?,
            None => None,
        };
        let existing = before.is_some();
        let (character, rev) = match before {
            // No revision has the number 0, so a dialog that offered a new
            // character gets a conflict and not an update nobody agreed to.
            Some((now, _)) => (
                now.id,
                update(tx, uid, now.id, base_rev.unwrap_or(0), &sent, &file)?,
            ),
            None if base_rev.is_some() => {
                return Err(StoreError::NotFound("The character to update".into()));
            }
            None => {
                let new = file.create(tx, uid, "create", None)?;
                (new.id, new.rev)
            }
        };
        if let Some(key) = &key {
            let now = content(tx, character)?;
            let source = link_source(&id);
            library::set_import_link(tx, uid, &source, key, "character", character, &now)?;
        }
        Ok((
            json!({ "id": character, "rev": rev, "name": sent.get("name"), "existing": existing }),
            Some(rev),
        ))
    })
    .await
    .inspect(|_| state.wake.wasm.notify_one())
}

/// Changes only what was sent. The rest of the card stays, and so does the
/// picture when there is no new one.
fn update(
    tx: &Connection,
    uid: i64,
    id: i64,
    base_rev: i64,
    sent: &Map<String, Value>,
    file: &ReadCard,
) -> rt_store::Result<i64> {
    let rev = library::edit(tx, uid, id, base_rev, sent)?;
    match file.picture(tx)? {
        Some((image, animated)) => library::set_image(tx, uid, id, rev, &image, animated),
        None => Ok(rev),
    }
}
