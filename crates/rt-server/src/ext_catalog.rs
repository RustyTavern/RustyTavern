// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions that come with RustyTavern, from the catalog or from an
//! address (EXT-06, docs/extensions.md). An admin looks at an offer first; installing it
//! names the pin of what was on screen, and anything else is refused.
//! Update checks only record what they find.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use rt_ext::catalog::{self as cat, Entry, Files, Notes, Package, Pinned};
use rt_ext::manifest::{MAX_CODE_BYTES, MAX_SERVER_BYTES};
use rt_store::extension_sources::{self as sources, Checked, Origin, Watched};
use rt_store::extensions::{self as ext, FULL_ACCESS};
use rt_store::{Durability, StoreError, sync};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::AppState;
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::ext_install::{CurrentUserExt, admin_only, change};
use crate::net::{self, FileError, Pace, Vouch};

/// This area's routes, for signed-in users. All are for admins, who are the
/// only ones that install.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/extension-catalog", get(list))
        .route("/api/extension-offers", get(included).post(look))
        .route("/api/extension-offers/install", post(install))
        .route("/api/extension-updates/check", post(check))
}

/// Another catalog file, by its address; `off` for none.
pub const CATALOG_ENV: &str = "RT_EXTENSION_CATALOG";
/// How long a downloaded index is used before it is fetched again.
const FRESH: Duration = Duration::from_secs(10 * 60);

/// The catalog: where its index is, and the copy fetched last.
#[derive(Debug)]
pub struct Catalog {
    /// `None` when it is turned off.
    url: Option<Url>,
    /// Whoever runs the server chose the address, so it may be on the local
    /// network.
    chosen: bool,
    /// How long a download may take; tests use a short one.
    pub(crate) pace: Pace,
    /// Held while fetching, so that several tabs cause one download.
    cached: tokio::sync::Mutex<Option<(Instant, Arc<Vec<Entry>>)>>,
}

impl Catalog {
    pub fn from_env() -> Catalog {
        match std::env::var(CATALOG_ENV) {
            Ok(v) if !v.trim().is_empty() => Catalog::at(v.trim()),
            _ => Catalog {
                chosen: false,
                ..Catalog::at(cat::CATALOG_URL)
            },
        }
    }

    /// The catalog at an address the operator chose.
    pub fn at(address: &str) -> Catalog {
        let url = match Url::parse(address) {
            Ok(url) => Some(url),
            Err(_) if address == "off" => None,
            Err(e) => {
                tracing::error!(error = %e, "{CATALOG_ENV} is not an address; the catalog is off");
                None
            }
        };
        Catalog {
            url,
            chosen: true,
            pace: Pace::BY_SIZE,
            cached: Default::default(),
        }
    }

    /// The operator vouches for the site of a catalog they chose, not for
    /// other sites its entries name.
    fn vouch(&self, for_url: &Url) -> Vouch {
        match &self.url {
            Some(u) if self.chosen && u.origin() == for_url.origin() => Vouch::Operator,
            _ => Vouch::Nobody,
        }
    }

    /// The entries; `None` when the catalog is off.
    async fn entries(&self, state: &AppState, fresh: bool) -> ApiResult<Option<Arc<Vec<Entry>>>> {
        let Some(url) = &self.url else {
            return Ok(None);
        };
        let mut cached = self.cached.lock().await;
        if let Some((at, entries)) = &*cached
            && !fresh
            && at.elapsed() < FRESH
        {
            return Ok(Some(entries.clone()));
        }
        let bytes = match fetch(state, self.vouch(url), url, cat::MAX_INDEX_BYTES).await? {
            Ok(bytes) => bytes,
            Err(e) => return Err(catalog_failed(url, &e.to_string())),
        };
        let entries = Arc::new(cat::read_index(url, &bytes).map_err(|e| catalog_failed(url, &e))?);
        *cached = Some((Instant::now(), entries.clone()));
        Ok(Some(entries))
    }
}

fn site(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_string()
}

fn catalog_failed(url: &Url, reason: &str) -> ApiError {
    let site = site(url);
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorCode::ExtensionDownload,
        format!("Could not load the extension catalog from {site}: {reason}. Try again later."),
    )
    .with_details(json!({ "site": site, "reason": reason }))
    .with_variant("catalog")
}

fn download_failed(url: &Url, e: &FileError) -> ApiError {
    let (site, reason) = (site(url), e.to_string());
    let status = match e {
        FileError::Gone => StatusCode::NOT_FOUND,
        FileError::Failed(_) => StatusCode::BAD_GATEWAY,
    };
    ApiError::new(
        status,
        ErrorCode::ExtensionDownload,
        format!("Could not get the extension from {site}: {reason}."),
    )
    .with_details(json!({ "site": site, "reason": reason }))
}

/// Downloads a file. The outer error is a refusal to contact the address,
/// the inner one what went wrong there.
async fn fetch(
    state: &AppState,
    vouch: Vouch,
    url: &Url,
    max: usize,
) -> ApiResult<Result<Vec<u8>, FileError>> {
    let client = net::file_client(&state.store, vouch, url.as_str()).await?;
    Ok(net::get_file(&client, max, state.catalog.pace).await)
}

/// [`fetch`] for a file of an extension.
async fn fetch_part(state: &AppState, vouch: Vouch, url: &Url, max: usize) -> ApiResult<Vec<u8>> {
    fetch(state, vouch, url, max)
        .await?
        .map_err(|e| download_failed(url, &e))
}

/// Downloads the files of a catalog entry. The operator's word covers each
/// file only when that file is on the catalog's own site.
async fn fetch_files(state: &AppState, package: &Package) -> ApiResult<Files> {
    let mut files = Files::default();
    if let Some(Pinned { url, .. }) = &package.module {
        let vouch = state.catalog.vouch(url);
        files.module = Some(fetch_part(state, vouch, url, MAX_CODE_BYTES).await?);
    }
    if let Some(Pinned { url, .. }) = &package.server {
        let vouch = state.catalog.vouch(url);
        files.server = Some(fetch_part(state, vouch, url, MAX_SERVER_BYTES).await?);
    }
    Ok(files)
}

/// What a request or a check is about.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wanted {
    /// The id of one that comes with RustyTavern, or of a catalog entry.
    Catalog(String),
    /// An address someone pasted.
    Url(String),
}

/// A package with where it came from. For an address the files are already
/// here, because their hashes are not known without them.
struct Found {
    package: Package,
    origin: Origin,
    page: Option<Url>,
    files: Option<Files>,
}

/// The extension with this id that comes with RustyTavern, and its files.
fn included_one(id: &str) -> Option<&'static (Package, Files)> {
    cat::included().iter().find(|(p, _)| p.about.id == id)
}

async fn find(state: &AppState, user_id: Option<i64>, from: &Wanted) -> ApiResult<Found> {
    match from {
        Wanted::Catalog(id) => {
            if let Some((package, files)) = included_one(id) {
                return Ok(Found {
                    package: package.clone(),
                    origin: Origin::Catalog,
                    page: None,
                    files: Some(files.clone()),
                });
            }
            let entries = state.catalog.entries(state, false).await?;
            let entry = entries.iter().flat_map(|e| e.iter()).find(|e| e.id == *id);
            let Some(entry) = entry else {
                return Err(ApiError::not_found(&format!("{id} in the catalog")));
            };
            match &entry.package {
                Ok(p) => Ok(Found {
                    package: p.clone(),
                    origin: Origin::Catalog,
                    page: entry.page.clone(),
                    files: None,
                }),
                Err(why) => Err(ApiError::bad_request(format!("{}: {why}", entry.name))),
            }
        }
        Wanted::Url(raw) => {
            let url = cat::manifest_url(raw)?;
            let vouch = user_id.map_or(Vouch::Nobody, Vouch::User);
            let bytes = fetch_part(state, vouch, &url, cat::MAX_MANIFEST_BYTES).await?;
            let manifest: Value = serde_json::from_slice(&bytes).map_err(|e| {
                ApiError::bad_request(format!("{url} is not a manifest.json ({e})."))
            })?;
            let about = rt_ext::manifest::about(manifest)?;
            // Both addresses are checked before anything more is downloaded.
            let module = match about.main.as_str() {
                "" => None,
                main => Some(cat::file_url(&url, "main", main)?),
            };
            let server = match &about.server {
                None => None,
                Some(s) => Some(cat::file_url(&url, "server.file", &s.file)?),
            };
            let mut files = Files::default();
            let notes = Notes::At(cat::file_url(&url, "changelog", cat::CHANGELOG)?);
            let mut package = Package {
                about,
                module: None,
                server: None,
                notes,
            };
            if let Some(at) = module {
                let bytes = fetch_part(state, vouch, &at, MAX_CODE_BYTES).await?;
                package.module = Some(Pinned::new(at, &bytes));
                files.module = Some(bytes);
            }
            if let Some(at) = server {
                let bytes = fetch_part(state, vouch, &at, MAX_SERVER_BYTES).await?;
                package.server = Some(Pinned::new(at, &bytes));
                files.server = Some(bytes);
            }
            Ok(Found {
                package,
                origin: Origin::Url(url.to_string()),
                page: None,
                files: Some(files),
            })
        }
    }
}

/// An extension as it is shown before installing it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub full_access: bool,
    pub needs: Vec<String>,
    /// How often its scheduled work runs.
    pub every_minutes: Option<i64>,
    /// Goes back with the install request.
    pub pin: String,
    /// The site its files come from, or both when there are two; empty for
    /// one that comes with RustyTavern.
    pub site: String,
    pub page: Option<String>,
    /// What the versions after the installed one changed; only when looking
    /// at one that is installed.
    pub changes: Vec<ChangeNote>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangeNote {
    pub version: String,
    pub text: String,
}

/// How long the dialog waits for notes; it works without them.
const NOTES_WAIT: Duration = Duration::from_secs(10);

/// The changelog, or `None` when there is none to show. Never an error:
/// notes are no reason to stop an update.
async fn changelog(state: &AppState, user_id: i64, notes: &Notes) -> Option<String> {
    let (url, pinned, vouch) = match notes {
        Notes::None => return None,
        Notes::Included(text) => return Some((*text).to_string()),
        Notes::Pinned(p) => (&p.url, Some(p), state.catalog.vouch(&p.url)),
        Notes::At(url) => (url, None, Vouch::User(user_id)),
    };
    let get = fetch(state, vouch, url, cat::MAX_CHANGELOG_BYTES);
    let bytes = tokio::time::timeout(NOTES_WAIT, get)
        .await
        .ok()?
        .ok()?
        .ok()?;
    if pinned.is_some_and(|p| !p.is(&bytes)) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The notes between the installed version of `p` and this one.
async fn changes(state: &AppState, user_id: i64, p: &Package) -> ApiResult<Vec<ChangeNote>> {
    let id = p.about.id.clone();
    let all = state.store.read(move |c| ext::all(c, user_id)).await?;
    let Some(old) = all.into_iter().find(|e| e.id == id) else {
        return Ok(Vec::new());
    };
    if old.version == p.about.version {
        return Ok(Vec::new());
    }
    let Some(log) = changelog(state, user_id, &p.notes).await else {
        return Ok(Vec::new());
    };
    let found = cat::changes(&log, &old.version, &p.about.version);
    Ok(found
        .into_iter()
        .map(|c| ChangeNote {
            version: c.version,
            text: c.text,
        })
        .collect())
}

/// The sites that a package's files come from.
fn sites(p: &Package) -> String {
    let files = [&p.module, &p.server].into_iter().flatten();
    let mut sites: Vec<String> = files.map(|f| site(&f.url)).collect();
    sites.dedup();
    sites.join(", ")
}

fn offer(p: &Package, page: Option<&Url>) -> Offer {
    let a = &p.about;
    Offer {
        id: a.id.clone(),
        name: a.name.clone(),
        version: a.version.clone(),
        description: a.description.clone(),
        author: a.author.clone(),
        full_access: a.needs.iter().any(|n| n == FULL_ACCESS),
        needs: a.needs.clone(),
        every_minutes: p.every_minutes(),
        pin: p.pin(),
        site: sites(p),
        page: page.map(Url::to_string),
        changes: Vec::new(),
    }
}

/// A catalog entry this server cannot install.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unusable {
    pub id: String,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogView {
    /// Whoever runs the server turned the catalog off.
    pub off: bool,
    pub offers: Vec<Offer>,
    pub unusable: Vec<Unusable>,
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// Ask the site again, however recent the copy is.
    #[serde(default)]
    pub fresh: bool,
}

/// `GET /api/extension-catalog?fresh=true`
pub async fn list(
    State(state): State<AppState>,
    axum::Extension(user): CurrentUserExt,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<CatalogView>> {
    admin_only(&user.0)?;
    let entries = state.catalog.entries(&state, q.fresh).await?;
    let mut view = CatalogView {
        off: entries.is_none(),
        offers: Vec::new(),
        unusable: Vec::new(),
    };
    for e in entries.iter().flat_map(|e| e.iter()) {
        // The one that comes with RustyTavern has its own place.
        if included_one(&e.id).is_some() {
            continue;
        }
        match &e.package {
            Ok(p) => view.offers.push(offer(p, e.page.as_ref())),
            Err(why) => view.unusable.push(Unusable {
                id: e.id.clone(),
                name: e.name.clone(),
                reason: why.clone(),
            }),
        }
    }
    Ok(Json(view))
}

/// `GET /api/extension-offers`: the extensions that come with RustyTavern.
/// Contacts nobody.
pub async fn included(axum::Extension(user): CurrentUserExt) -> ApiResult<Json<Vec<Offer>>> {
    admin_only(&user.0)?;
    let all = cat::included();
    Ok(Json(all.iter().map(|(p, _)| offer(p, None)).collect()))
}

#[derive(Debug, Deserialize)]
pub struct LookBody {
    pub from: Wanted,
}

/// `POST /api/extension-offers`: what is at an address, or a catalog entry.
/// Changes nothing; a POST because it makes the server contact a site.
pub async fn look(
    State(state): State<AppState>,
    axum::Extension(user): CurrentUserExt,
    Json(b): Json<LookBody>,
) -> ApiResult<Json<Offer>> {
    admin_only(&user.0)?;
    let found = find(&state, Some(user.0.id), &b.from).await?;
    let mut view = offer(&found.package, found.page.as_ref());
    view.changes = changes(&state, user.0.id, &found.package).await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
pub struct InstallOfferBody {
    pub op_id: String,
    pub from: Wanted,
    /// The pin of the offer the admin saw.
    pub pin: String,
    /// The installed revision this replaces; 0 for a new extension.
    pub base_rev: i64,
}

/// It is not what the admin saw any more, so they have to look again.
fn not_as_shown(now: Package) -> ApiError {
    StoreError::Conflict {
        what: now.about.name,
        current_rev: 0,
        current: None,
    }
    .into()
}

/// `POST /api/extension-offers/install`: downloads, checks and installs. It
/// runs for nobody until they turn it on.
pub async fn install(
    State(state): State<AppState>,
    axum::Extension(user): CurrentUserExt,
    headers: HeaderMap,
    Json(b): Json<InstallOfferBody>,
) -> ApiResult<Json<Value>> {
    let user = user.0;
    admin_only(&user)?;
    let uid = user.id;
    // A retry gets its answer even when the site is gone by now.
    let op = b.op_id.clone();
    let done = state
        .store
        .read(move |c| sync::replayed(c, uid, &op))
        .await?;
    if let Some(done) = done {
        return Ok(Json(done));
    }
    let found = find(&state, Some(uid), &b.from).await?;
    let package = found.package;
    if package.pin() != b.pin {
        return Err(not_as_shown(package));
    }
    let files = match found.files {
        Some(files) => files,
        None => fetch_files(&state, &package).await?,
    };
    if let Some(wrong) = package.wrong(&files) {
        // The entry and its files may all have moved on since the index
        // was fetched. Then this is a newer version, not a wrong file.
        state.catalog.entries(&state, true).await?;
        let now = find(&state, Some(uid), &b.from).await?.package;
        if now.pin() != b.pin {
            return Err(not_as_shown(now));
        }
        let (name, site) = (&package.about.name, site(&wrong.url));
        tracing::warn!(extension = %package.about.id, %site, "a download did not match its pinned hash");
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorCode::ExtensionDownload,
            format!(
                "{name} was not installed: the file at {site} is not the one the catalog \
                 reviewed. Try again later."
            ),
        )
        .with_details(json!({ "name": name, "site": site, "reason": "wrong hash" }))
        .with_variant("hash"));
    }
    let sha256 = package.sha256();
    let new = package.open(files)?;
    if let Some(wasm) = &new.server {
        crate::ext_server::check(&state, wasm.clone()).await?;
    }
    let target = format!("extension/{}/install", new.id);
    let origin = found.origin;
    change(&state, uid, &headers, b.op_id, target, move |tx| {
        sources::install(tx, uid, &new, b.base_rev, &origin, &sha256)
    })
    .await
}

/// How often each downloaded extension is checked by itself.
pub const CHECK_EVERY_SECS: i64 = 7 * 24 * 60 * 60;
const WATCH_TICK: Duration = Duration::from_secs(60 * 60);

/// Compares one extension with its source. A failure is a result too.
async fn check_one(state: &AppState, w: &Watched) -> Checked {
    let from = match &w.origin {
        Origin::Catalog => Wanted::Catalog(w.id.clone()),
        Origin::Url(url) => Wanted::Url(url.clone()),
    };
    match find(state, w.user_id, &from).await {
        // Another extension at the address is not a version of this one.
        Ok(f) if f.package.about.id != w.id => Checked::Gone,
        Ok(f) => f.package.compare(w),
        Err(e) if e.status == StatusCode::NOT_FOUND => Checked::Gone,
        Err(e) => failed(&e),
    }
}

fn failed(e: &ApiError) -> Checked {
    // It becomes part of a sentence.
    Checked::Failed(e.message.trim_end_matches('.').to_string())
}

/// Checks every downloaded extension last checked at least `age_secs` ago.
async fn check_due(state: &AppState, age_secs: i64) -> ApiResult<()> {
    let due = state.store.read(move |c| sources::due(c, age_secs)).await?;
    check_these(state, due).await
}

/// From the catalog's site, and not from this program.
fn is_listed(w: &Watched) -> bool {
    w.origin == Origin::Catalog && included_one(&w.id).is_none()
}

async fn check_these(state: &AppState, due: Vec<Watched>) -> ApiResult<()> {
    // One download for all of them, and one failure when it is down.
    let catalog = match due.iter().any(is_listed) {
        true => state.catalog.entries(state, true).await.err(),
        false => None,
    };
    for w in due {
        let found = match &catalog {
            Some(e) if is_listed(&w) => failed(e),
            _ => check_one(state, &w).await,
        };
        tracing::debug!(extension = %w.id, ?found, "extension source checked");
        let users = state
            .store
            .write_housekeeping(Durability::Normal, move |tx| {
                sources::record(tx, &w, &found)
            })
            .await?;
        for user in users {
            state.events.notify(user);
        }
    }
    Ok(())
}

/// `POST /api/extension-updates/check`: checks them all now and answers the
/// list of installed extensions.
pub async fn check(
    State(state): State<AppState>,
    axum::Extension(user): CurrentUserExt,
) -> ApiResult<Json<Vec<ext::ExtensionView>>> {
    admin_only(&user.0)?;
    check_due(&state, 0).await?;
    let uid = user.0.id;
    Ok(Json(state.store.read(move |c| ext::all(c, uid)).await?))
}

/// One pass of [`spawn_watcher`].
pub async fn watch_once(state: &AppState) {
    if let Err(e) = check_due(state, CHECK_EVERY_SECS).await {
        tracing::warn!(error = %e.message, "could not check extensions for updates; will retry");
    }
}

/// Compares the included extensions with the ones installed, which are older
/// after an update of RustyTavern. Contacts nobody.
pub async fn check_included(state: &AppState) {
    let done = async {
        let mut all = state.store.read(|c| sources::due(c, 0)).await?;
        all.retain(|w| w.origin == Origin::Catalog && included_one(&w.id).is_some());
        check_these(state, all).await
    };
    if let Err(e) = done.await {
        tracing::warn!(error = %e.message, "could not check the included extensions for updates");
    }
}

/// Looks for updates once a week per extension. The first pass is an hour
/// after the start, and nothing is contacted unless something was downloaded.
pub fn spawn_watcher(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        check_included(&state).await;
        let mut tick =
            tokio::time::interval_at(tokio::time::Instant::now() + WATCH_TICK, WATCH_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            watch_once(&state).await;
        }
    })
}
