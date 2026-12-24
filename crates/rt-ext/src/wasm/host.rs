// SPDX-License-Identifier: AGPL-3.0-or-later

//! What an extension in the server can call. Each function checks what the
//! user granted, in the same transaction as its work where there is one, so
//! turning an extension off also stops a call that is running.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::StreamExt;
use reqwest::Method;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use rt_store::conversation::{self as conv, Direction, Edit, HistoryQuery, MessageView};
use rt_store::server_extensions::{self as rows, BEFORE_PROMPT};
use rt_store::{Durability, Refusal, Store as Db, StoreError};
use serde_json::Value;
use wasmtime::component::ResourceTable;
use wasmtime::{ResourceLimiter, Result as Trapped};
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

use super::rustytavern::extension::host::{
    Entry, Failure, HistoryPage, Host, Message, Request, Response,
};
use super::{Call, MAX_MEMORY, Outside, Runner, cut};
use crate::manifest::{CHARACTERS_READ, CHAT_READ, CHAT_WRITE, NET, host_of};
use crate::storage::{Op, Rev, Storage};

/// Largest request to and answer from another host, in bytes.
const MAX_FETCH_BYTES: usize = 4 << 20;
const MAX_HEADERS: usize = 50;
/// Lines one call can write to the log, and the length of each.
const MAX_LOG_LINES: u32 = 100;
const MAX_LOG_CHARS: usize = 1000;
/// What is kept of the standard error output, where a crash explains itself.
const MAX_STDERR_BYTES: usize = 8 << 10;

/// Headers the server sets itself, or that would change where a request
/// goes or how it is framed.
const OWN_HEADERS: [&str; 9] = [
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "keep-alive",
    "expect",
];

/// Everything one call has.
pub struct State {
    call: Call,
    db: Db,
    outside: Arc<dyn Outside>,
    pub limits: Limits,
    log_lines: u32,
    stderr: MemoryOutputPipe,
    wasi: WasiCtx,
    table: ResourceTable,
}

impl State {
    pub fn new(runner: &Runner, call: Call) -> State {
        let stderr = MemoryOutputPipe::new(MAX_STDERR_BYTES);
        let mut wasi = WasiCtxBuilder::new();
        // The defaults give no files, variables or arguments. The network is
        // off by default too; said here because everything rests on it.
        wasi.stderr(stderr.clone())
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        State {
            call,
            db: runner.db.clone(),
            outside: Arc::clone(&runner.outside),
            limits: Limits::default(),
            log_lines: 0,
            stderr,
            wasi: wasi.build(),
            table: ResourceTable::new(),
        }
    }

    /// What it wrote before it crashed, or else `trap`.
    pub fn last_words(&self, trap: &str) -> String {
        let text = self.stderr.contents();
        let text = String::from_utf8_lossy(&text);
        let lines = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("note: run with"));
        let words = cut(&lines.collect::<Vec<_>>().join(" "), 500);
        if words.is_empty() { trap.into() } else { words }
    }

    fn storage(&self) -> Result<Storage, Failure> {
        let c = &self.call;
        Ok(Storage::for_call(self.db.clone(), c.user_id, &c.extension)?)
    }

    fn chat(&self) -> Result<i64, Failure> {
        self.call
            .chat_id
            .ok_or_else(|| failure("no-chat", "this call is about no chat"))
    }

    /// Runs a read after checking the grant, in one transaction.
    async fn read<T, F>(&mut self, permission: impl Into<String>, f: F) -> Result<T, Failure>
    where
        T: Send + 'static,
        F: FnOnce(&rt_store::rusqlite::Connection, i64) -> rt_store::Result<T> + Send + 'static,
    {
        let (uid, id, permission) = (
            self.call.user_id,
            self.call.extension.clone(),
            permission.into(),
        );
        Ok(self
            .db
            .read(move |c| {
                rows::require(c, uid, &id, &permission)?;
                f(c, uid)
            })
            .await?)
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Memory of one call, over all its memories.
#[derive(Default)]
pub struct Limits {
    used: usize,
    /// It asked for more than there is. What follows is most often a crash,
    /// and this is the reason to show.
    pub reached: bool,
}

/// Elements of a table; each takes the room of a pointer.
const MAX_TABLE: usize = 200_000;

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _: Option<usize>,
    ) -> Trapped<bool> {
        let used = self.used.saturating_sub(current).saturating_add(desired);
        if used > MAX_MEMORY {
            self.reached = true;
            return Ok(false);
        }
        self.used = used;
        Ok(true)
    }

    fn table_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> Trapped<bool> {
        self.reached |= desired > MAX_TABLE;
        Ok(desired <= MAX_TABLE)
    }

    fn instances(&self) -> usize {
        100
    }

    fn tables(&self) -> usize {
        20
    }

    fn memories(&self) -> usize {
        20
    }
}

fn failure(code: &str, message: impl Into<String>) -> Failure {
    Failure {
        code: code.into(),
        message: message.into(),
    }
}

impl From<StoreError> for Failure {
    fn from(e: StoreError) -> Failure {
        let code = match &e {
            StoreError::Conflict { .. } => "conflict",
            StoreError::NotFound(_) => "not-found",
            StoreError::Invalid(_) => "invalid",
            StoreError::StorageFull { .. } => "storage-full",
            StoreError::ExtensionRefused { why, .. } => match why {
                Refusal::NotGranted(_) => "not-granted",
                _ => "off",
            },
            _ => "failed",
        };
        failure(code, e.user_message())
    }
}

/// An id for a write. A call that is cut off is never sent again, so this
/// only has to be new.
fn op() -> Op {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    Op {
        id: format!("ext-{nanos:x}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed)),
        device: None,
    }
}

fn message(m: MessageView) -> Message {
    let text = m.parts.iter().filter(|p| p.kind == "text");
    Message {
        id: m.id,
        rev: m.rev,
        text: text.map(|p| p.content.as_str()).collect(),
        author: m.author_kind,
        name: m.author_name,
        hidden: m.hidden,
    }
}

impl Host for State {
    async fn log(&mut self, text: String) {
        self.log_lines = self.log_lines.saturating_add(1);
        if self.log_lines <= MAX_LOG_LINES {
            // Debug form, so line breaks cannot fake another line.
            let text = cut(&text, MAX_LOG_CHARS);
            tracing::info!(extension = %self.call.extension, ?text, "extension says");
        }
    }

    async fn values(&mut self, prefix: String) -> Result<Vec<Entry>, Failure> {
        let all = self.storage()?.values(&prefix).await?;
        Ok(all
            .into_iter()
            .map(|(key, e)| Entry {
                key,
                value: e.value.to_string(),
                rev: e.rev,
            })
            .collect())
    }

    async fn set_value(
        &mut self,
        key: String,
        value: Option<String>,
        base_rev: i64,
        expires_in_seconds: Option<i64>,
    ) -> Result<i64, Failure> {
        let value: Option<Value> = value
            .map(|v| serde_json::from_str(&v))
            .transpose()
            .map_err(|e| failure("invalid", format!("the value is not JSON: {e}")))?;
        let done = self
            .storage()?
            .set_value(op(), &key, value.as_ref(), base_rev, expires_in_seconds)
            .await?;
        self.outside.notify(self.call.user_id);
        let rev: Rev = serde_json::from_value(done.value)
            .map_err(|_| failure("failed", "the new revision is missing"))?;
        Ok(rev.rev)
    }

    async fn history(&mut self, before: Option<i64>, limit: u32) -> Result<HistoryPage, Failure> {
        let chat = self.chat()?;
        let page = self
            .read(CHAT_READ, move |c, uid| {
                conv::page(
                    c,
                    uid,
                    chat,
                    &HistoryQuery {
                        from: before,
                        dir: Direction::Before,
                        limit: limit as usize,
                        head: None,
                        trashed: false,
                    },
                )
            })
            .await?;
        Ok(HistoryPage {
            messages: page.messages.into_iter().map(message).collect(),
            older: page.prev,
        })
    }

    async fn edit_message(&mut self, id: i64, base_rev: i64, text: String) -> Result<(), Failure> {
        let chat = self.chat()?;
        // The prompt that is being built has read the chat already.
        if self.call.permission == BEFORE_PROMPT {
            return Err(failure(
                "not-now",
                "messages cannot be changed while a prompt is being built",
            ));
        }
        let (uid, name) = (self.call.user_id, self.call.extension.clone());
        self.db
            .write(Durability::Full, move |tx| {
                rows::require(tx, uid, &name, CHAT_WRITE)?;
                if conv::message(tx, uid, id)?.chat_id != chat {
                    return Err(StoreError::NotFound(format!("Message {id} in this chat")));
                }
                let edit = Edit {
                    text: Some(text),
                    ..Edit::default()
                };
                conv::edit(tx, uid, id, base_rev, &edit).map(drop)
            })
            .await?;
        self.outside.notify(self.call.user_id);
        Ok(())
    }

    async fn character(&mut self, id: i64) -> Result<String, Failure> {
        let card = self
            .read(CHARACTERS_READ, move |c, uid| {
                // Checks that it is this user's and not in the trash.
                rt_store::library::character(c, uid, id)?;
                let card = rt_store::library::current_version(c, id)?;
                Ok(card.map(|v| v.card_json))
            })
            .await?
            .ok_or_else(|| failure("not-found", "this character has no card"))?;
        String::from_utf8(card).map_err(|_| failure("failed", "the card is not text"))
    }

    async fn fetch(&mut self, r: Request) -> Result<Response, Failure> {
        let invalid = |why: &str| failure("invalid", why);
        let url = url::Url::parse(&r.url).map_err(|e| failure("invalid", e.to_string()))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid("put a sign-in in a header, not in the address"));
        }
        let host = host_of(&url).ok_or_else(|| invalid("the address has no host"))?;
        self.read(format!("{NET}{host}"), |_, _| Ok(())).await?;

        let method = Method::from_bytes(r.method.as_bytes())
            .ok()
            .filter(|m| !matches!(*m, Method::CONNECT | Method::TRACE))
            .ok_or_else(|| invalid("this method is not supported"))?;
        if r.body.as_ref().is_some_and(|b| b.len() > MAX_FETCH_BYTES) {
            return Err(failure("too-large", "the request is larger than 4 MB"));
        }
        if r.headers.len() > MAX_HEADERS {
            return Err(failure("too-large", "there are more than 50 headers"));
        }
        let mut headers = HeaderMap::new();
        for (name, value) in &r.headers {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| invalid("a header has a name that is not allowed"))?;
            if OWN_HEADERS.contains(&name.as_str()) || name.as_str().starts_with("proxy-") {
                return Err(failure("invalid", format!("the server sets {name} itself")));
            }
            let value = HeaderValue::from_str(value).map_err(|_| {
                failure("invalid", format!("{name} has a value that is not allowed"))
            })?;
            headers.append(name, value);
        }

        let to = self
            .outside
            .client(self.call.user_id, url)
            .await
            .map_err(|why| failure("not-allowed", why))?;
        let network = |e: reqwest::Error| failure("network", format!("{host}: {}", reason(&e)));
        let mut request = to.client.request(method, to.url).headers(headers);
        if let Some(body) = r.body {
            request = request.body(body);
        }
        let answer = request.send().await.map_err(network)?;
        let status = answer.status().as_u16();
        let headers = answer
            .headers()
            .iter()
            .map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into()))
            .collect();
        let mut body = Vec::new();
        let mut parts = answer.bytes_stream();
        while let Some(part) = parts.next().await {
            let part = part.map_err(network)?;
            if body.len() + part.len() > MAX_FETCH_BYTES {
                return Err(failure("too-large", "the answer is larger than 4 MB"));
            }
            body.extend_from_slice(&part);
        }
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

/// The innermost cause, without the address, which may hold a secret.
fn reason(e: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cut(&cause.to_string(), 300)
}
