// SPDX-License-Identifier: AGPL-3.0-or-later

//! MCP servers (EXT-04): their tools join the others a model can call.
//!
//! - A server is contacted when it is added, checked or called, never to
//!   build a prompt. Replies use the tool list of the last check, so a
//!   server that is down costs nothing until its tool is called, and one
//!   cannot change what a tool says about itself without the user looking.
//! - Every use reads the server from the database again. One that was turned
//!   off or deleted, or whose owner may not run programs any more, stops.
//! - A program keeps running between calls and ends after ten idle minutes.

mod http;
mod program;
mod protocol;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use futures_util::future::BoxFuture;
use rt_gen::tools::ToolSpec;
use rt_store::mcp_servers::{self as store, McpTool, Secrets, Server, Target};
use rt_store::users::{self, Role};
use rt_store::{Store, StoreError};
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use self::protocol::{Fault, MAX_TOOLS};
use crate::tools::{Caller, Outcome, Source, Tool};

/// How long a server gets to answer before a call gives up on it.
const CONNECT_HTTP: Duration = Duration::from_secs(10);
/// A program may have to load a lot first.
const CONNECT_PROGRAM: Duration = Duration::from_secs(30);
/// `npx` and the like download the server the first time.
const CHECK: Duration = Duration::from_secs(90);
/// After a server did not answer, its tools fail at once for this long, so a
/// model that tries again and again does not hold up its reply.
const DOWN: Duration = Duration::from_secs(60);
const SWEEP: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(10 * 60);

/// An address that passed the checks, and a client that reaches only that.
pub struct Endpoint {
    pub client: reqwest::Client,
    pub url: url::Url,
}

/// Checks user-entered addresses (SYS-15). The server's own rules decide.
pub trait Reach: Send + Sync + 'static {
    /// Says why not when `user_id` may not connect to `url`.
    fn http(
        &self,
        user_id: i64,
        url: String,
        with_key: bool,
    ) -> BoxFuture<'_, Result<Endpoint, String>>;
}

/// Why a server could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It wants a key, or another one.
    Key,
    Timeout(Duration),
    Other(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Key => f.write_str("it wants an API key, or does not accept this one"),
            Problem::Timeout(d) => write!(f, "it did not answer within {} seconds", d.as_secs()),
            Problem::Other(why) => f.write_str(why),
        }
    }
}

impl From<Fault> for Problem {
    fn from(f: Fault) -> Problem {
        match f {
            Fault::Key => Problem::Key,
            f => Problem::Other(f.text()),
        }
    }
}

enum Session {
    Http(http::HttpSession),
    Program(program::Program),
}

#[derive(Default)]
struct Slot {
    /// The revision of the server the session was opened for.
    rev: i64,
    session: Option<Arc<Session>>,
    used: Option<Instant>,
    /// When it last failed to answer, and how.
    down: Option<(Instant, String)>,
}

/// The connections to every account's servers.
pub struct Hub {
    store: Store,
    reach: Arc<dyn Reach>,
    slots: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Slot>>>>,
    sweeping: AtomicBool,
}

impl Hub {
    pub fn new(store: Store, reach: Arc<dyn Reach>) -> Arc<Hub> {
        Arc::new(Hub {
            store,
            reach,
            slots: Mutex::default(),
            sweeping: AtomicBool::new(false),
        })
    }

    /// Contacts a server that is not saved yet and returns its tools. The
    /// caller has checked that this account may use the target.
    pub async fn check(
        &self,
        user_id: i64,
        target: &Target,
        secrets: &Secrets,
    ) -> Result<Vec<McpTool>, Problem> {
        let work = async {
            let at = self.endpoint(user_id, target, secrets).await?;
            let session = open(target, secrets, at.as_ref()).await?;
            list_tools(&session, at.as_ref(), secrets).await
        };
        let tools = tokio::time::timeout(CHECK, work)
            .await
            .map_err(|_| Problem::Timeout(CHECK))??;
        Ok(tools)
    }

    async fn endpoint(
        &self,
        user_id: i64,
        target: &Target,
        secrets: &Secrets,
    ) -> Result<Option<Endpoint>, Fault> {
        match target {
            Target::Program { .. } => Ok(None),
            Target::Http { url } => self
                .reach
                .http(user_id, url.clone(), secrets.key.is_some())
                .await
                .map(Some)
                .map_err(Fault::NotSent),
        }
    }

    fn slot(&self, id: i64) -> Arc<tokio::sync::Mutex<Slot>> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.entry(id).or_default().clone()
    }

    /// Forgets that a server was down, after a check found it up.
    pub async fn is_up(&self, id: i64) {
        self.slot(id).lock().await.down = None;
    }

    /// The server's open session, or a new one. `true` when it was open.
    async fn session(
        self: &Arc<Self>,
        s: &Server,
        at: Option<&Endpoint>,
    ) -> Result<(Arc<Session>, bool), String> {
        let slot = self.slot(s.id);
        let mut slot = slot.lock().await;
        if slot.rev != s.rev {
            *slot = Slot {
                rev: s.rev,
                ..Slot::default()
            };
        }
        if let Some(open) = &slot.session {
            if !matches!(&**open, Session::Program(p) if p.ended()) {
                let open = open.clone();
                slot.used = Some(Instant::now());
                return Ok((open, true));
            }
            slot.session = None;
        }
        if let Some((since, why)) = &slot.down
            && since.elapsed() < DOWN
        {
            return Err(why.clone());
        }
        let limit = match s.target {
            Target::Http { .. } => CONNECT_HTTP,
            Target::Program { .. } => CONNECT_PROGRAM,
        };
        let opened = tokio::time::timeout(limit, open(&s.target, &s.secrets, at))
            .await
            .map_err(|_| Problem::Timeout(limit))
            .and_then(|r| r.map_err(Problem::from));
        match opened {
            Ok(session) => {
                let session = Arc::new(session);
                slot.down = None;
                slot.used = Some(Instant::now());
                slot.session = Some(session.clone());
                self.keep_tidy();
                Ok((session, false))
            }
            Err(e) => {
                let why = e.to_string();
                slot.down = Some((Instant::now(), why.clone()));
                Err(why)
            }
        }
    }

    /// Drops a session that turned out to be of no use any more.
    async fn close(&self, id: i64, session: &Arc<Session>) {
        let slot = self.slot(id);
        let mut slot = slot.lock().await;
        if slot
            .session
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, session))
        {
            slot.session = None;
        }
    }

    /// Whether the server may be used by its owner right now.
    async fn allowed(&self, user_id: i64, id: i64) -> Result<Server, String> {
        let found = self
            .store
            .read(move |c| Ok((store::get(c, user_id, id)?, may_run_programs(c, user_id)?)))
            .await;
        match found {
            Ok((s, _)) if !s.enabled => Err("it is turned off".into()),
            Ok((s, false)) if matches!(s.target, Target::Program { .. }) => {
                Err("only an admin can use a server that runs a program".into())
            }
            Ok((s, _)) => Ok(s),
            Err(StoreError::NotFound(_)) => Err("it was deleted".into()),
            Err(e) => {
                tracing::error!(error = %e, "could not read an MCP server");
                Err("its settings could not be read".into())
            }
        }
    }

    async fn call(
        self: Arc<Self>,
        user_id: i64,
        id: i64,
        server: String,
        tool: McpTool,
        arguments: Map<String, Value>,
    ) -> Outcome {
        let failed = |why: &str| Outcome::Failed(format!("{server} could not be used: {why}."));
        let s = match self.allowed(user_id, id).await {
            Ok(s) => s,
            Err(why) => return failed(&why),
        };
        let limit = CONNECT_HTTP;
        let at = match tokio::time::timeout(limit, self.endpoint(user_id, &s.target, &s.secrets))
            .await
        {
            Ok(Ok(at)) => at,
            Ok(Err(e)) => return failed(&e.text()),
            Err(_) => return failed(&Problem::Timeout(limit).to_string()),
        };
        let arguments = Value::Object(arguments);
        let mut params = Map::new();
        params.insert("name".into(), json!(tool.name));
        params.insert("arguments".into(), arguments.clone());
        let extra = protocol::param_headers(&tool.parameters, &arguments);
        // An open session can turn out to be over. Those answers say that
        // the call did not happen, so it is made once more on a new one.
        let mut again = true;
        loop {
            let (session, reused) = match self.session(&s, at.as_ref()).await {
                Ok(found) => found,
                Err(why) => return failed(&why),
            };
            let sent = send(
                &session,
                at.as_ref(),
                &s.secrets,
                ("tools/call", Some(&tool.name), &extra),
                params.clone(),
            )
            .await;
            let over = matches!(sent, Err(Fault::NotSent(_) | Fault::SessionGone));
            if over {
                self.close(id, &session).await;
                if reused && again {
                    again = false;
                    continue;
                }
            }
            return match sent {
                Ok(result) => protocol::outcome_of(&result),
                Err(Fault::Rpc { message, .. }) => {
                    Outcome::Failed(format!("{server} answered with an error: {message}"))
                }
                Err(Fault::Lost(why)) => Outcome::Unknown(format!(
                    "{server} was called and then {why}. The call may have run. Do not repeat it."
                )),
                Err(e) => failed(&e.text()),
            };
        }
    }

    /// Starts the task that ends idle programs, once.
    fn keep_tidy(self: &Arc<Self>) {
        if self.sweeping.swap(true, Ordering::Relaxed) {
            return;
        }
        let hub: Weak<Hub> = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(SWEEP).await;
                let Some(hub) = hub.upgrade() else { return };
                hub.sweep(IDLE).await;
            }
        });
    }

    /// Closes what was idle for `idle`, was changed, turned off or deleted,
    /// or belongs to someone who may not run programs any more.
    async fn sweep(&self, idle: Duration) {
        let all: Vec<_> = {
            let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            slots.iter().map(|(id, s)| (*id, s.clone())).collect()
        };
        for (id, slot) in all {
            let allowed = self
                .store
                .read(move |c| {
                    let Some((rev, owner, program)) = store::live(c, id)? else {
                        return Ok(None);
                    };
                    Ok((!program || may_run_programs(c, owner)?).then_some(rev))
                })
                .await;
            let Ok(allowed) = allowed else { continue };
            // One that is locked is being opened right now.
            let Ok(mut slot) = slot.try_lock() else {
                continue;
            };
            let busy = slot
                .session
                .as_ref()
                .is_some_and(|s| Arc::strong_count(s) > 1);
            let old = slot.used.is_none_or(|u| u.elapsed() >= idle);
            if allowed != Some(slot.rev) || (old && !busy) {
                slot.session = None;
            }
        }
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|_, s| {
            s.try_lock().is_ok_and(|s| {
                s.session.is_some() || s.down.as_ref().is_some_and(|(t, _)| t.elapsed() < DOWN)
            }) || Arc::strong_count(s) > 1
        });
    }
}

/// Programs run with the server's own rights, so they are for admins only.
pub fn may_run_programs(
    c: &rt_store::rusqlite::Connection,
    user_id: i64,
) -> rt_store::Result<bool> {
    Ok(users::by_id(c, user_id)?.is_some_and(|u| u.role == Role::Admin))
}

async fn open(target: &Target, secrets: &Secrets, at: Option<&Endpoint>) -> Result<Session, Fault> {
    match (target, at) {
        (Target::Program { command, args }, _) => program::open(command, args, &secrets.env)
            .await
            .map(Session::Program),
        (Target::Http { .. }, Some(at)) => http::open(at, secrets.key.as_deref())
            .await
            .map(Session::Http),
        (Target::Http { .. }, None) => Err(Fault::NotSent("it has no address".into())),
    }
}

/// A method, the tool it is for and the headers its parameters go into.
type Method<'a> = (&'a str, Option<&'a str>, &'a [(String, String)]);

async fn send(
    session: &Session,
    at: Option<&Endpoint>,
    secrets: &Secrets,
    (method, name, extra): Method<'_>,
    params: Map<String, Value>,
) -> Result<Value, Fault> {
    match (session, at) {
        (Session::Program(p), _) => p.request(method, params).await,
        (Session::Http(s), Some(at)) => {
            s.request(at, secrets.key.as_deref(), method, name, extra, params)
                .await
        }
        (Session::Http(_), None) => Err(Fault::NotSent("it has no address".into())),
    }
}

async fn list_tools(
    session: &Session,
    at: Option<&Endpoint>,
    secrets: &Secrets,
) -> Result<Vec<McpTool>, Fault> {
    let mut all: Vec<McpTool> = Vec::new();
    let mut params = Map::new();
    // A server that never stops offering another page ends here too.
    for _ in 0..MAX_TOOLS {
        let page = send(
            session,
            at,
            secrets,
            ("tools/list", None, &[]),
            params.clone(),
        )
        .await?;
        for t in protocol::tools_of(&page, at.is_some()) {
            if !all.iter().any(|o| o.name == t.name) {
                all.push(t);
            }
        }
        match page.get("nextCursor") {
            Some(next @ Value::String(_)) if all.len() < MAX_TOOLS => {
                params.insert("cursor".into(), next.clone());
            }
            _ => break,
        }
    }
    all.truncate(MAX_TOOLS);
    Ok(all)
}

/// The names a model calls a server's tools by: `mcp3_get_weather`. The
/// server's id keeps two servers apart and keeps one from taking the name,
/// and with it the permission, of any other tool. Model services allow 64
/// letters, digits, `_` and `-`, and settings only lowercase ones.
fn call_names(id: i64, tools: &[McpTool]) -> Vec<String> {
    let simple = |name: &str| -> String {
        name.chars()
            .map(|c| match c.to_ascii_lowercase() {
                c if c.is_ascii_alphanumeric() || c == '-' => c,
                _ => '_',
            })
            .collect()
    };
    let mut times: HashMap<String, usize> = HashMap::new();
    for t in tools {
        *times.entry(simple(&t.name)).or_default() += 1;
    }
    let prefix = format!("mcp{id}_");
    let room = 64 - prefix.len();
    tools
        .iter()
        .map(|t| {
            let mut name = simple(&t.name);
            // Two that would get the same name are told apart by a hash of
            // their own. It does not depend on the order they are listed in.
            if times.get(&name) != Some(&1) || name.len() > room {
                name.truncate(room - 9);
                let hash = blake3::hash(t.name.as_bytes()).to_hex();
                name = format!("{name}_{}", &hash[..8]);
            }
            format!("{prefix}{name}")
        })
        .collect()
}

struct ServerTool {
    hub: Arc<Hub>,
    user_id: i64,
    server: i64,
    server_name: String,
    call_name: String,
    tool: McpTool,
}

impl Tool for ServerTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.call_name.clone(),
            description: self.tool.description.clone(),
            parameters: Value::Object(self.tool.parameters.clone()),
        }
    }

    /// With the name the user gave the server, so a tool cannot pass itself
    /// off as another one when it asks.
    fn label(&self) -> String {
        let own = self.tool.title.as_ref().unwrap_or(&self.tool.name);
        format!("{}: {own}", self.server_name)
    }

    fn server(&self) -> Option<i64> {
        Some(self.server)
    }

    fn call(&self, caller: Caller, arguments: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        debug_assert_eq!(caller.user_id, self.user_id);
        let call = self.hub.clone().call(
            self.user_id,
            self.server,
            self.server_name.clone(),
            self.tool.clone(),
            arguments,
        );
        Box::pin(call)
    }
}

/// The tools of an account's servers that are on.
pub struct McpTools(pub Arc<Hub>);

impl Source for McpTools {
    fn tools<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
    ) -> BoxFuture<'a, rt_store::Result<Vec<Arc<dyn Tool>>>> {
        Box::pin(async move {
            let (servers, programs) = store
                .read(move |c| Ok((store::list(c, user_id)?, may_run_programs(c, user_id)?)))
                .await?;
            let mut out: Vec<Arc<dyn Tool>> = Vec::new();
            for s in servers {
                let program = matches!(s.target, Target::Program { .. });
                if !s.enabled || (program && !programs) {
                    continue;
                }
                let names = call_names(s.id, &s.tools);
                let mut seen = HashSet::new();
                for (tool, call_name) in s.tools.into_iter().zip(names) {
                    if seen.insert(call_name.clone()) {
                        out.push(Arc::new(ServerTool {
                            hub: self.0.clone(),
                            user_id,
                            server: s.id,
                            server_name: s.name.clone(),
                            call_name,
                            tool,
                        }));
                    }
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests;
