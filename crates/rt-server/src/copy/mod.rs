// SPDX-License-Identifier: AGPL-3.0-or-later

//! Copying chosen characters and chats to another RustyTavern server
//! (OPS-14, docs/copy.md).
//!
//! The server that has the data offers a copy: a pick kept in memory for an
//! hour under a random code. The other one fetches it with that code, or
//! the user carries it over as a file. The receiver always fetches, since a
//! phone's server cannot be reached from outside.
//!
//! - The code is the only thing the other server gets. It opens that one
//!   pick, read only, and travels in the link's fragment and in request
//!   bodies, so it stays out of logs. Only its hash is kept.
//! - It works until it expires, so a copy that broke off can be fetched
//!   again.
//! - The other server's address needs the same approval as a connection.

mod bundle;
mod job;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rt_store::copy::{Pick, Size, plan};
use rt_store::users;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{CurrentUser, FAILED_LOGIN_DELAY, new_token, token_hash};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::settings::device;

pub use job::{Copies, clear_leftovers};

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/copy/size", routing::post(size))
        .route("/api/copy/offers", routing::post(offer))
        .route("/api/copy/offers/{id}/file", routing::get(file))
        .route("/api/copy/offers/{id}/cancel", routing::post(cancel))
        .route("/api/copy/check", routing::post(check))
        .route("/api/copy/receive", routing::post(receive))
        .route(
            "/api/copy/import",
            // Streamed to a file; `job` has the limit.
            routing::post(import).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/copy/status", routing::get(status))
        .route("/api/copy/stop", routing::post(stop))
}

/// The routes the other server calls with a copy's code.
pub fn code_routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/copy/offered", routing::post(offered))
        .route("/api/copy/offered/file", routing::post(offered_file))
}

/// How long a code works. Long enough to copy again after a break.
const OFFER_TIME: Duration = Duration::from_secs(60 * 60);
/// Offers one account can have open; a new one replaces the oldest.
const MAX_OFFERS: usize = 10;
/// No 0, 1, I, L, O or U: the code may be typed on a phone. 30 letters and
/// 12 places are 58 bits.
const ALPHABET: &[u8; 30] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_CHARS: usize = 12;

struct Offer {
    id: String,
    user_id: i64,
    code_hash: String,
    pick: Pick,
    until: Instant,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The open offers.
#[derive(Default)]
struct Offers(Mutex<Vec<Offer>>);

impl Offers {
    fn add(&self, offer: Offer) {
        let mut all = lock(&self.0);
        all.retain(|o| o.until > Instant::now());
        if all.iter().filter(|o| o.user_id == offer.user_id).count() >= MAX_OFFERS
            && let Some(oldest) = all.iter().position(|o| o.user_id == offer.user_id)
        {
            all.remove(oldest);
        }
        all.push(offer);
    }

    fn find(&self, wanted: impl Fn(&Offer) -> bool) -> Option<(i64, Pick)> {
        lock(&self.0)
            .iter()
            .find(|o| o.until > Instant::now() && wanted(o))
            .map(|o| (o.user_id, o.pick.clone()))
    }

    fn cancel(&self, user_id: i64, id: &str) {
        lock(&self.0).retain(|o| o.user_id != user_id || o.id != id);
    }
}

/// A random code. Bytes past the last whole alphabet are skipped, so every
/// letter is as likely.
fn new_code() -> String {
    let mut code = String::with_capacity(CODE_CHARS);
    while code.len() < CODE_CHARS {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the OS random number generator failed");
        for b in bytes {
            if b < 240 && code.len() < CODE_CHARS {
                code.push(ALPHABET[(b % 30) as usize] as char);
            }
        }
    }
    code
}

/// `ABCD-EFGH-JKMN`, easier to read and type.
fn grouped(code: &str) -> String {
    let mut out = String::new();
    for (i, c) in code.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

/// A code as typed: any case, with or without dashes.
fn clean_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let ok = code.len() == CODE_CHARS && code.bytes().all(|b| ALPHABET.contains(&b));
    ok.then_some(code)
}

/// `POST /api/copy/size {characters, chats, character_chats}`: how much a
/// copy of these would hold.
pub async fn size(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Json(pick): Json<Pick>,
) -> ApiResult<Json<Size>> {
    let uid = user.id;
    Ok(Json(
        state
            .store
            .read(move |c| Ok(plan(c, uid, &pick)?.size))
            .await?,
    ))
}

/// `POST /api/copy/offers {characters, chats, character_chats}`: offers a
/// copy (`{id, code, expires_in, reach, size}`). The code is shown once.
/// Takes no `op_id`: a retry just makes another code.
pub async fn offer(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Json(pick): Json<Pick>,
) -> ApiResult<Json<Value>> {
    let uid = user.id;
    let wanted = pick.clone();
    let size = state
        .store
        .read(move |c| Ok(plan(c, uid, &wanted)?.size))
        .await?;
    let code = new_code();
    let id = new_token()[..32].to_string();
    state.copies.offers.add(Offer {
        id: id.clone(),
        user_id: uid,
        code_hash: token_hash(&code),
        pick,
        until: Instant::now() + OFFER_TIME,
    });
    Ok(Json(json!({
        "id": id,
        "code": grouped(&code),
        "expires_in": OFFER_TIME.as_secs(),
        "reach": crate::devices::reach(&state),
        "size": size,
    })))
}

/// `GET /api/copy/offers/{id}/file`: the copy as a file.
pub async fn file(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (uid, pick) = state
        .copies
        .offers
        .find(|o| o.user_id == user.id && o.id == id)
        .ok_or_else(|| ApiError::not_found("This copy"))?;
    let body = bundle::stream(&state.store, uid, pick).await?;
    Ok(zip_response(body))
}

fn zip_response(body: Body) -> Response {
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"rustytavern-copy.zip\""),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// `POST /api/copy/offers/{id}/cancel`: the code stops working.
pub async fn cancel(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Path(id): Path<String>,
) -> StatusCode {
    state.copies.offers.cancel(user.id, &id);
    StatusCode::NO_CONTENT
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CodeBody {
    pub code: String,
}

/// What a code opens, told to the other server before it fetches.
#[derive(Debug, Serialize, Deserialize)]
pub struct Offered {
    pub size: Size,
}

fn code_invalid() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorCode::CopyCodeInvalid,
        "This copy link does not work any more. Make a new one on the other server.",
    )
}

/// The account and pick a code opens. A wrong one is answered slowly.
async fn open(state: &AppState, code: &str) -> ApiResult<(i64, Pick)> {
    let found = clean_code(code)
        .map(|c| token_hash(&c))
        .and_then(|hash| state.copies.offers.find(|o| o.code_hash == hash));
    if let Some((uid, pick)) = found {
        let user = state.store.read(move |c| users::by_id(c, uid)).await?;
        if user.is_some() {
            return Ok((uid, pick));
        }
    }
    tokio::time::sleep(FAILED_LOGIN_DELAY).await;
    Err(code_invalid())
}

/// `POST /api/copy/offered {code}` (no login): what the code opens.
pub async fn offered(
    State(state): State<AppState>,
    Json(b): Json<CodeBody>,
) -> ApiResult<Json<Offered>> {
    let (uid, pick) = open(&state, &b.code).await?;
    let size = state
        .store
        .read(move |c| Ok(plan(c, uid, &pick)?.size))
        .await?;
    Ok(Json(Offered { size }))
}

/// `POST /api/copy/offered/file {code}` (no login): the copy.
pub async fn offered_file(
    State(state): State<AppState>,
    Json(b): Json<CodeBody>,
) -> ApiResult<Response> {
    let (uid, pick) = open(&state, &b.code).await?;
    let body = bundle::stream(&state.store, uid, pick).await?;
    Ok(zip_response(body))
}

/// Splits a copy link (`http://192.168.1.20:8800/#/copy/<code>`) into the
/// server's address and the code.
fn parse_link(link: &str) -> ApiResult<(String, String)> {
    let not_one = || {
        ApiError::bad_request(
            "This is not a copy link. Make one on the other server and paste all of it.",
        )
    };
    let (url, fragment) = link.trim().split_once('#').ok_or_else(not_one)?;
    let code = fragment
        .strip_prefix("/copy/")
        .and_then(clean_code)
        .ok_or_else(not_one)?;
    Ok((crate::net::origin_of(url)?.1, code))
}

#[derive(Debug, Deserialize)]
pub struct LinkBody {
    pub link: String,
}

/// `POST /api/copy/check {link}`: asks the other server what the link
/// holds (`{origin, size}`). `endpoint_not_approved` until its address is
/// approved.
pub async fn check(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Json(b): Json<LinkBody>,
) -> ApiResult<Json<Value>> {
    let (origin, code) = parse_link(&b.link)?;
    let server = crate::net::guard(&state, &user, &origin).await?;
    let offered = job::ask(&server, &code).await?;
    Ok(Json(json!({ "origin": origin, "size": offered.size })))
}

#[derive(Debug, Deserialize)]
pub struct ReceiveBody {
    pub op_id: String,
    pub link: String,
}

/// `POST /api/copy/receive {op_id, link}`: fetches the copy and adds it,
/// in the background. Answers with the job's [`job::Status`]; sending the
/// same `op_id` again answers with the same job.
pub async fn receive(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Json(b): Json<ReceiveBody>,
) -> ApiResult<Json<job::Status>> {
    if let Some(status) = job::seen(&state, user.id, &b.op_id).await? {
        return Ok(Json(status));
    }
    let (origin, code) = parse_link(&b.link)?;
    let server = crate::net::guard(&state, &user, &origin).await?;
    let from = job::From::Server { server, code };
    job::start(&state, user.id, b.op_id, device(&headers), from).map(Json)
}

#[derive(Debug, Deserialize)]
pub struct ImportQuery {
    pub op_id: String,
}

/// `POST /api/copy/import?op_id=`: adds a copy from a file, the request's
/// body. The work goes on in the background once the file is here.
pub async fn import(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    headers: HeaderMap,
    Query(q): Query<ImportQuery>,
    body: Body,
) -> ApiResult<Json<job::Status>> {
    if let Some(status) = job::seen(&state, user.id, &q.op_id).await? {
        return Ok(Json(status));
    }
    let file = job::save_upload(&state, body).await?;
    let from = job::From::File(file);
    job::start(&state, user.id, q.op_id, device(&headers), from).map(Json)
}

/// `GET /api/copy/status`: the copy coming in, or the last one since the
/// server started; `null` when there was none.
pub async fn status(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> Json<Option<job::Status>> {
    Json(state.copies.status(user.id))
}

/// `POST /api/copy/stop`: stops the copy coming in. Once it is being saved
/// it finishes; the status says which.
pub async fn stop(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
) -> Json<Option<job::Status>> {
    state.copies.stop(user.id);
    Json(state.copies.status(user.id))
}

type Jobs = Mutex<HashMap<i64, Arc<job::Job>>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_survive_typing() {
        let code = new_code();
        assert_eq!(code.len(), CODE_CHARS);
        assert_ne!(code, new_code());
        let shown = grouped(&code);
        assert_eq!(shown.len(), CODE_CHARS + 2);
        assert_eq!(clean_code(&shown.to_lowercase()), Some(code));
        assert_eq!(clean_code("ABCD"), None);
        assert_eq!(clean_code("ABCD-EFGH-JKM0"), None);
    }

    #[test]
    fn links() {
        let (origin, code) =
            parse_link(" http://192.168.1.20:8800/#/copy/abcd-efgh-jkmn ").unwrap();
        assert_eq!(origin, "http://192.168.1.20:8800");
        assert_eq!(code, "ABCDEFGHJKMN");
        for bad in [
            "",
            "http://192.168.1.20:8800/",
            "http://192.168.1.20:8800/#/pair/abcd-efgh-jkmn",
            "http://192.168.1.20:8800/#/copy/short",
            "ftp://192.168.1.20/#/copy/abcd-efgh-jkmn",
        ] {
            assert!(parse_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn offers_end_and_are_limited() {
        let offers = Offers::default();
        let offer = |id: usize, until| Offer {
            id: id.to_string(),
            user_id: 1,
            code_hash: id.to_string(),
            pick: Pick::default(),
            until,
        };
        let now = Instant::now();
        offers.add(offer(0, now));
        assert!(offers.find(|o| o.id == "0").is_none(), "expired");
        for id in 1..=MAX_OFFERS + 1 {
            offers.add(offer(id, now + OFFER_TIME));
        }
        assert!(offers.find(|o| o.id == "1").is_none(), "replaced");
        assert!(offers.find(|o| o.id == "2").is_some());
        offers.cancel(2, "2");
        assert!(offers.find(|o| o.id == "2").is_some(), "someone else's");
        offers.cancel(1, "2");
        assert!(offers.find(|o| o.id == "2").is_none());
    }
}
