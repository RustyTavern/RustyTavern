// SPDX-License-Identifier: AGPL-3.0-or-later

//! Image URLs (SYS-09, UI-14). Every URL carries the content hash, so a
//! response never changes and is cached `immutable`: a reload with nothing
//! changed costs no image bytes, and a new avatar gets a new URL. Lists ask
//! for a thumbnail, never the original.

use std::io::Cursor;
use std::str::FromStr;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader};
use rt_store::Durability;
use rt_store::attachments;
use rt_store::blobs::{self, BlobHash};
use rt_store::rusqlite::params;
use serde_json::json;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route(
            "/api/attachments",
            // A little over the limit, so the handler can answer with a
            // message that names it.
            routing::post(upload).layer(axum::extract::DefaultBodyLimit::max(
                MAX_ATTACHMENT_BYTES + (64 << 10),
            )),
        )
        .route("/api/images/{hash}", routing::get(original))
        .route("/api/images/{hash}/{size}", routing::get(thumb))
}

const IMMUTABLE: &str = "private, max-age=31536000, immutable";

/// Thumbnail sizes: the longest side in pixels.
pub fn size_px(name: &str) -> Option<u32> {
    match name {
        "small" => Some(128),
        "medium" => Some(384),
        // Card grids: about 2x the 170 px column, tuned to roughly 10 KB.
        "list" => Some(320),
        _ => None,
    }
}

/// Largest image we decode for a thumbnail, to bound memory.
const MAX_PIXELS: u64 = 64 * 1024 * 1024;

fn sniff(bytes: &[u8]) -> &'static str {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => "image/png",
        Ok(ImageFormat::Jpeg) => "image/jpeg",
        Ok(ImageFormat::Gif) => "image/gif",
        Ok(ImageFormat::WebP) => "image/webp",
        _ => "application/octet-stream",
    }
}

/// A thumbnail that fits in `px` by `px`. APNGs and GIFs give their first
/// frame. Images with any transparent pixel become lossless WebP so the
/// transparency survives; opaque ones become JPEG, which is far smaller.
pub fn thumbnail(bytes: &[u8], px: u32) -> Result<(Vec<u8>, u32, u32), String> {
    render(bytes, px, false)
}

/// JPEG quality of the `list` size; grids show many at once, so bytes matter more than fine detail.
const LIST_QUALITY: u8 = 55;

/// Like [`thumbnail`] for grids: always a low-quality JPEG, with transparency
/// flattened onto the dark panel colour, because lossless WebP of a card
/// picture is 5 to 10 times larger.
pub fn list_thumbnail(bytes: &[u8], px: u32) -> Result<(Vec<u8>, u32, u32), String> {
    render(bytes, px, true)
}

fn render(bytes: &[u8], px: u32, list: bool) -> Result<(Vec<u8>, u32, u32), String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > px || img.height() > px {
        img.thumbnail(px, px)
    } else {
        img
    };
    let (w, h) = img.dimensions();
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    let mut out = Cursor::new(Vec::new());
    if transparent && list {
        let mut flat = image::RgbImage::new(w, h);
        for (x, y, p) in img.to_rgba8().enumerate_pixels() {
            let a = u32::from(p.0[3]);
            let mix = |c: u8| ((u32::from(c) * a + 28 * (255 - a)) / 255) as u8;
            flat.put_pixel(x, y, image::Rgb([mix(p.0[0]), mix(p.0[1]), mix(p.0[2])]));
        }
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, LIST_QUALITY);
        enc.encode_image(&flat).map_err(|e| e.to_string())?;
    } else if transparent {
        DynamicImage::ImageRgba8(img.to_rgba8())
            .write_to(&mut out, ImageFormat::WebP)
            .map_err(|e| e.to_string())?;
    } else {
        let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
        let q = if list { LIST_QUALITY } else { 85 };
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
        enc.encode_image(&rgb).map_err(|e| e.to_string())?;
    }
    Ok((out.into_inner(), w, h))
}

fn parse(hash: &str) -> ApiResult<BlobHash> {
    BlobHash::from_str(hash).map_err(|_| not_found())
}

/// Whether the user may see this image: it is one of their cards' images,
/// one of their personas' avatars or one of their attachments.
fn visible(c: &rt_store::rusqlite::Connection, user: i64, hash: &str) -> rt_store::Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM card_versions v JOIN characters ch ON ch.id = v.character_id
                        WHERE v.image_hash = ?2 AND ch.user_id = ?1)
             OR EXISTS (SELECT 1 FROM personas WHERE avatar_hash = ?2 AND user_id = ?1)
             OR EXISTS (SELECT 1 FROM attachments WHERE hash = ?2 AND user_id = ?1)",
        params![user, hash],
        |r| r.get(0),
    )?)
}

fn not_found() -> ApiError {
    ApiError::not_found("This image")
}

fn respond(headers: &HeaderMap, hash: &str, bytes: Vec<u8>) -> Response {
    let etag = format!("\"{hash}\"");
    let mut h = HeaderMap::new();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(IMMUTABLE));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == etag)
    {
        return (StatusCode::NOT_MODIFIED, h).into_response();
    }
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(sniff(&bytes)),
    );
    (h, bytes).into_response()
}

/// `GET /api/images/{hash}`: the original.
pub async fn original(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(hash): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let h = parse(&hash)?;
    let hex = h.to_hex();
    let ok = state.store.read(move |c| visible(c, user.id, &hex)).await?;
    if !ok {
        return Err(not_found());
    }
    let blobs = state.store.blobs();
    let bytes = tokio::task::spawn_blocking(move || blobs.get(&h))
        .await
        .map_err(ApiError::internal)??
        .ok_or_else(not_found)?;
    Ok(respond(&headers, &hash, bytes))
}

/// `GET /api/images/{hash}/{size}`: a thumbnail (`small`, `list` or `medium`),
/// made on first request and stored.
pub async fn thumb(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path((hash, size)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let h = parse(&hash)?;
    let px = size_px(&size).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            "Thumbnail sizes are small, list and medium.",
        )
        .with_variant("thumbnail_size")
    })?;
    let hex = h.to_hex();
    let size2 = size.clone();
    let list = size == "list";
    let (ok, stored) = state
        .store
        .read(move |c| Ok((visible(c, user.id, &hex)?, blobs::thumbnail(c, &h, &size2)?)))
        .await?;
    if !ok {
        return Err(not_found());
    }
    let etag = format!("{hash}-{size}");
    let blob_store = state.store.blobs();
    if let Some((thumb_hash, _, _)) = stored
        && let Ok(t) = BlobHash::from_str(&thumb_hash)
    {
        let bs = blob_store.clone();
        if let Some(bytes) = tokio::task::spawn_blocking(move || bs.get(&t))
            .await
            .map_err(ApiError::internal)??
        {
            return Ok(respond(&headers, &etag, bytes));
        }
    }
    let (put, bytes, w, hgt) = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let original = blob_store.get(&h)?.ok_or_else(not_found)?;
        let made = if list {
            list_thumbnail(&original, px)
        } else {
            thumbnail(&original, px)
        };
        let (bytes, w, hgt) = made.map_err(|e| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                ErrorCode::BadImage,
                format!(
                    "This image could not be read ({e}). Replace it with a PNG, JPEG, GIF or WebP."
                ),
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let put = blob_store.put(&bytes)?;
        Ok((put, bytes, w, hgt))
    })
    .await
    .map_err(ApiError::internal)??;
    state
        .store
        .write(Durability::Normal, move |tx| {
            blobs::set_thumbnail(tx, &h, &size, &put, w, hgt)
        })
        .await?;
    Ok(respond(&headers, &etag, bytes))
}

/// Largest image a message can carry, in bytes (MED-01).
pub const MAX_ATTACHMENT_BYTES: usize = 20 << 20;

/// What an attachment upload accepts: the type and its size in pixels.
fn attachment_info(bytes: &[u8]) -> Result<(&'static str, u32, u32), ApiError> {
    let mime = sniff(bytes);
    if mime == "application/octet-stream" {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorCode::BadImage,
            "Attach a PNG, JPEG, GIF or WebP image.",
        )
        .with_variant("attachment_type"));
    }
    let (w, h) = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(ApiError::internal)?
        .into_dimensions()
        .map_err(|e| {
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                ErrorCode::BadImage,
                format!(
                    "This image could not be read ({e}). Replace it with a PNG, JPEG, GIF or WebP."
                ),
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(too_large());
    }
    Ok((mime, w, h))
}

fn too_large() -> ApiError {
    let mb = MAX_ATTACHMENT_BYTES >> 20;
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        ErrorCode::BadImage,
        format!("Images can be at most {mb} MB and 8192 by 8192 pixels."),
    )
    .with_variant("attachment_size")
    .with_details(json!({ "max_mb": mb }))
}

/// `POST /api/attachments`: stores an image for a message, once by hash,
/// and returns its hash for `images` in the message. The body is the raw
/// file. Sending the same file again is safe and returns the same hash, so
/// the upload needs no `op_id`.
pub async fn upload(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    body: Bytes,
) -> ApiResult<Json<attachments::Attachment>> {
    if body.len() > MAX_ATTACHMENT_BYTES {
        return Err(too_large());
    }
    let (mime, w, h) = attachment_info(&body)?;
    let blobs = state.store.blobs();
    let put = tokio::task::spawn_blocking(move || blobs.put(&body))
        .await
        .map_err(ApiError::internal)??;
    let uid = user.id;
    let att = state
        .store
        .write(Durability::Full, move |tx| {
            attachments::record(tx, uid, &put, mime, w, h)
        })
        .await?;
    state.events.notify(uid);
    Ok(Json(att))
}

/// An attached image as a backend takes it: PNG or JPEG no larger than
/// `px` on its longest side. Backends decode only some formats and resize
/// to a few hundred pixels anyway, so anything else is converted and huge
/// photos are shrunk rather than sent whole.
pub fn for_model(bytes: &[u8], px: u32) -> Result<(&'static str, Vec<u8>), String> {
    let mime = sniff(bytes);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if matches!(mime, "image/png" | "image/jpeg")
        && let Ok((w, h)) = reader.into_dimensions()
        && w <= px
        && h <= px
    {
        return Ok((mime, bytes.to_vec()));
    }
    reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > px || img.height() > px {
        img.resize(px, px, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if transparent {
        DynamicImage::ImageRgba8(img.to_rgba8())
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(("image/png", out.into_inner()))
    } else {
        let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        enc.encode_image(&rgb).map_err(|e| e.to_string())?;
        Ok(("image/jpeg", out.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, alpha]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn thumbnails_shrink_and_keep_transparency() {
        let (t, w, h) = thumbnail(&png(1000, 500, 255), 128).unwrap();
        assert_eq!((w, h), (128, 64));
        assert_eq!(sniff(&t), "image/jpeg");
        let (t, _, _) = thumbnail(&png(300, 300, 100), 128).unwrap();
        assert_eq!(sniff(&t), "image/webp");
        let back = image::load_from_memory(&t).unwrap();
        assert_eq!(back.to_rgba8().get_pixel(5, 5).0[3], 100);
        // Small images are not enlarged.
        let (_, w, h) = thumbnail(&png(40, 30, 255), 128).unwrap();
        assert_eq!((w, h), (40, 30));
        assert!(thumbnail(b"not an image", 128).is_err());
    }

    /// A smooth, painterly picture with some texture, standing in for card art.
    fn art(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (f64::from(x), f64::from(y));
            let tex = ((fx * 0.9).sin() * (fy * 0.7).cos() * 12.0) as i32;
            let c = |v: f64| (v as i32 + tex).clamp(0, 255) as u8;
            image::Rgba([
                c(120.0 + 100.0 * (fx / 90.0).sin()),
                c(110.0 + 90.0 * (fy / 140.0).cos()),
                c(140.0 + 80.0 * ((fx + fy) / 200.0).sin()),
                alpha,
            ])
        });
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    /// Size budget for the grid thumbnails (#440): about 10 KB each, opaque or not.
    #[test]
    fn list_thumbnails_stay_within_the_size_budget() {
        const BUDGET: usize = 16 * 1024;
        let px = size_px("list").unwrap();
        for alpha in [255, 120] {
            let (t, w, h) = list_thumbnail(&art(1200, 1800, alpha), px).unwrap();
            assert_eq!(sniff(&t), "image/jpeg", "alpha {alpha}");
            assert_eq!((w, h), (213, 320));
            assert!(t.len() < BUDGET, "alpha {alpha}: {} bytes", t.len());
        }
        let medium = thumbnail(&art(1200, 1800, 255), size_px("medium").unwrap())
            .unwrap()
            .0;
        let list = list_thumbnail(&art(1200, 1800, 255), px).unwrap().0;
        assert!(
            list.len() * 2 < medium.len(),
            "list {} medium {}",
            list.len(),
            medium.len()
        );
    }

    #[test]
    fn model_copies_are_png_or_jpeg_and_bounded() {
        let small = png(40, 30, 255);
        assert_eq!(for_model(&small, 2048).unwrap(), ("image/png", small));
        let (mime, big) = for_model(&png(3000, 1000, 255), 2048).unwrap();
        assert_eq!(mime, "image/jpeg");
        let back = image::load_from_memory(&big).unwrap();
        assert_eq!((back.width(), back.height()), (2048, 683));
        let mut webp = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([1, 2, 3, 100]),
        ))
        .write_to(&mut webp, ImageFormat::WebP)
        .unwrap();
        assert_eq!(for_model(&webp.into_inner(), 2048).unwrap().0, "image/png");
        assert!(attachment_info(b"nope").is_err());
        assert_eq!(
            attachment_info(&png(5, 7, 255)).unwrap(),
            ("image/png", 5, 7)
        );
    }
}
