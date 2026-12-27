// SPDX-License-Identifier: AGPL-3.0-or-later

//! Live sync (SYS-02). Changes are read from the `events` table, never from
//! memory, so a client that reconnects gets exactly what it missed. The
//! broadcast channel only wakes listeners; it carries no data, so a lagging
//! listener loses nothing.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use futures_util::{Stream, StreamExt};
use rt_store::sync::{self, Event, Since};
use serde::Deserialize;
use tokio::sync::{broadcast, watch};

use crate::AppState;
use crate::auth::{CurrentDevice, CurrentUser};
use crate::error::ApiResult;

/// This area's routes, for signed-in users.
pub fn routes() -> axum::Router<AppState> {
    use axum::routing;
    axum::Router::new()
        .route("/api/sync", routing::get(catch_up))
        .route("/api/events", routing::get(stream))
}

/// Wakes event streams after a commit. Clone freely.
#[derive(Clone)]
pub struct EventHub {
    wake: broadcast::Sender<i64>,
    closing: watch::Sender<bool>,
}

impl Default for EventHub {
    fn default() -> Self {
        let (wake, _) = broadcast::channel(256);
        EventHub {
            wake,
            closing: watch::Sender::new(false),
        }
    }
}

impl EventHub {
    /// Call after a write that emitted events for `user_id` has committed.
    pub fn notify(&self, user_id: i64) {
        let _ = self.wake.send(user_id);
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<i64> {
        self.wake.subscribe()
    }

    /// Ends every event stream, also ones opened later. The server calls it
    /// when it stops: a stream never ends by itself, and the stop waits for
    /// open responses (#607).
    pub(crate) fn close(&self) {
        self.closing.send_replace(true);
    }

    fn closed(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut closing = self.closing.subscribe();
        async move {
            // An error means the hub is gone, and the server with it.
            let _ = closing.wait_for(|c| *c).await;
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct SinceQuery {
    #[serde(default)]
    pub since: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `GET /api/sync?since=N`: one page of missed events, for clients that
/// poll or catch up before opening the stream.
pub async fn catch_up(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    Query(q): Query<SinceQuery>,
) -> ApiResult<Json<Since>> {
    let after = q.since.unwrap_or(0);
    let limit = q.limit.unwrap_or(sync::PAGE);
    let page = state
        .store
        .read(move |c| sync::since(c, user.id, after, limit))
        .await?;
    Ok(Json(page))
}

struct StreamState {
    state: AppState,
    user_id: i64,
    /// Set when the stream belongs to a paired device, so it can end when
    /// the device is unpaired instead of streaming to it for good.
    device_id: Option<i64>,
    after: i64,
    wake: broadcast::Receiver<i64>,
    pending: VecDeque<SseEvent>,
}

/// How often an idle stream sends a `ping` event.
const PING_EVERY: Duration = Duration::from_secs(15);

/// `GET /api/events?since=N`: server-sent events from seq `N` on, then live.
/// `Last-Event-ID` (sent by browsers on reconnect) wins over `since`.
pub async fn stream(
    State(state): State<AppState>,
    axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>,
    axum::Extension(CurrentDevice(device_id)): axum::Extension<CurrentDevice>,
    headers: HeaderMap,
    Query(q): Query<SinceQuery>,
) -> (
    [(&'static str, &'static str); 1],
    Sse<impl Stream<Item = Result<SseEvent, Infallible>>>,
) {
    let resume = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let after = resume.or(q.since).unwrap_or(0);
    // Only a client that finished loading opens its event stream.
    state.safe.client_ready();
    let wake = state.events.subscribe();
    let closed = state.events.closed();
    let init = StreamState {
        user_id: user.id,
        device_id,
        after,
        wake,
        pending: VecDeque::new(),
        state,
    };
    // Headers alone do not always reach the browser: proxies and tunnels
    // (Windows system proxy, Tailscale Serve) hold a response until its first
    // body bytes, so `EventSource` never opened and the page showed the
    // reconnect banner on every load (#437). One comment line goes out at once.
    let hello = futures_util::stream::once(async { Ok(SseEvent::default().comment("open")) });
    let stream = hello.chain(futures_util::stream::unfold(init, |mut s| async move {
        loop {
            if let Some(ev) = s.pending.pop_front() {
                return Some((Ok(ev), s));
            }
            let (user_id, after) = (s.user_id, s.after);
            if let Some(device_id) = s.device_id {
                let paired = s
                    .state
                    .store
                    .read(move |c| rt_store::devices::exists(c, device_id))
                    .await;
                // Unpairing emits an event for the user, which wakes this
                // loop. The client reconnects and gets a 401.
                if !paired.unwrap_or(false) {
                    return None;
                }
            }
            let page = match s
                .state
                .store
                .read(move |c| sync::since(c, user_id, after, sync::PAGE))
                .await
            {
                Ok(page) => page,
                Err(e) => {
                    tracing::warn!(error = %e, "event stream read failed");
                    // End the stream; the client reconnects with Last-Event-ID.
                    return None;
                }
            };
            if page.resync {
                s.after = page.latest;
                s.pending.push_back(
                    SseEvent::default()
                        .event("resync")
                        .id(page.latest.to_string())
                        .data(format!("{{\"latest\":{}}}", page.latest)),
                );
                continue;
            }
            if !page.events.is_empty() {
                for ev in page.events {
                    s.after = ev.seq;
                    s.pending.push_back(to_sse(&ev));
                }
                continue;
            }
            loop {
                // A named `ping` event, not a comment: pages cannot see
                // comments, so they could not tell a quiet stream from a
                // half-open one left behind by a locked phone (#465).
                let next = match tokio::time::timeout(PING_EVERY, s.wake.recv()).await {
                    Ok(r) => r,
                    Err(_) => {
                        s.pending
                            .push_back(SseEvent::default().event("ping").data(""));
                        break;
                    }
                };
                match next {
                    Ok(id) if id == s.user_id => break,
                    Ok(_) => continue,
                    // Missed wakeups only mean we should look again.
                    Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    }));
    // Cutting it off loses nothing: the client reconnects with Last-Event-ID.
    let stream = stream.take_until(closed);
    (
        // nginx holds a proxied response back until its buffer fills unless
        // told otherwise, which would delay every event.
        [("x-accel-buffering", "no")],
        Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20))),
    )
}

fn to_sse(ev: &Event) -> SseEvent {
    SseEvent::default()
        .id(ev.seq.to_string())
        .data(serde_json::to_string(ev).unwrap_or_default())
}
