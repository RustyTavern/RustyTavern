// SPDX-License-Identifier: AGPL-3.0-or-later

//! Cards an extension wrote (EXT-15, docs/extensions.md, "Handing over a
//! card"). The app page shows the card first, and the user picks what
//! happens: a PNG file, or a new character. Nothing here reads or changes a
//! character that exists.

use axum::Json;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rt_ext::manifest::CHARACTERS_CREATE;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::characters::{MAX_CARD_BYTES, avatar_png, bad_image, card_png, import_card};
use crate::error::{ApiError, ApiResult};
use crate::ext_calls::check;

/// A picture of the largest size as base64, with room for the text.
const MAX_BODY: usize = MAX_CARD_BYTES / 3 * 4 + (4 << 20);

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::post;
    axum::Router::new()
        .route("/api/ext/{id}/cards/png", post(png))
        .route("/api/ext/{id}/cards/add", post(add))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

type User = axum::Extension<CurrentUser>;

/// The text of a card. Only these fields: regex scripts, lorebooks and other
/// parts that act on a chat cannot come in this way unseen.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CardFields {
    pub name: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub first_mes: String,
    pub mes_example: String,
    pub alternate_greetings: Vec<String>,
    pub creator_notes: String,
    pub system_prompt: String,
    pub post_history_instructions: String,
    pub tags: Vec<String>,
    pub creator: String,
    pub character_version: String,
}

impl CardFields {
    /// The whole card as V3 JSON, with every field the format requires.
    fn v3(&self) -> ApiResult<Vec<u8>> {
        if self.name.trim().is_empty() {
            return Err(ApiError::bad_request("A character needs a name."));
        }
        let mut data: Map<String, Value> = match serde_json::to_value(self) {
            Ok(Value::Object(m)) => m,
            other => {
                return Err(ApiError::internal(format!(
                    "a card is not an object: {other:?}"
                )));
            }
        };
        data.insert("group_only_greetings".into(), json!([]));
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddBody {
    pub op_id: String,
    pub card: CardFields,
    pub image: Option<String>,
}

/// `POST /api/ext/{id}/cards/add`: the card as a new character.
pub async fn add(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<Value>> {
    check(&state, &user, &id, CHARACTERS_CREATE).await?;
    // Without a picture the character has none, instead of the plain one a
    // file needs.
    let file = match b.image {
        Some(image) => png_of(&b.card, Some(image)).await?,
        None => b.card.v3()?,
    };
    let target = format!("ext/{id}/cards");
    let uid = user.0.0.id;
    import_card(&state, uid, &headers, b.op_id, target, file, "create", None).await
}
