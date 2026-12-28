// SPDX-License-Identifier: AGPL-3.0-or-later

//! Repairing the grammar of replies (AST-09): queuing one text job for each.
//! The model reads the reply alone, so it has nothing to go on with. What it
//! answers is saved by `rt_store::generations` in the write that ends the job.

use std::collections::HashSet;

use rt_core::grammar;
use rt_gen::Kind;
use rt_prompt::{Message, Role, estimate_tokens};
use rt_store::generations::{self as gens, GenView, Repair};
use rt_store::rusqlite::Connection;
use rt_store::{StoreError, connections};
use serde_json::{Map, Value, json};

use crate::prompt::setting;
use crate::request::snapshot;
use crate::text::{Context, TextJob, queue};

/// The most replies one request can name.
pub const MAX_REPLIES: usize = 200;
/// Room for the marks around the answer, in tokens.
const MARKS: usize = 32;

/// Queues a job for each reply, given as its id and the revision that was on
/// screen. Refuses all of them when one cannot be repaired.
pub fn queue_repairs(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    replies: &[(i64, i64)],
    overrides: &Map<String, Value>,
) -> rt_store::Result<Vec<GenView>> {
    let refuse = |why: String| Err(StoreError::Invalid(why));
    if replies.is_empty() {
        return refuse("pick at least one reply to fix".into());
    }
    if replies.len() > MAX_REPLIES {
        return refuse(format!(
            "at most {MAX_REPLIES} replies can be fixed at once; pick fewer"
        ));
    }
    let ids: HashSet<i64> = replies.iter().map(|(id, _)| *id).collect();
    if ids.len() < replies.len() {
        return refuse("the same reply is named twice".into());
    }
    let (connection_id, request) = snapshot(tx, uid, Some(chat_id), None, None, overrides)?;
    if replies.len() > 1 {
        let c = connections::get(tx, uid, connection_id)?;
        if crate::connection::kind_of(&c).is_ok_and(Kind::needs_a_person) {
            return refuse(format!(
                "\"{}\" is a service that wants a person to start each request, so fix one reply at a time",
                c.name
            ));
        }
    }
    let usual = setting(&request, "max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let mut jobs = Vec::with_capacity(replies.len());
    for &(id, base_rev) in replies {
        let (text, job) = gens::to_repair(tx, uid, chat_id, id, base_rev)?;
        jobs.push(send(tx, uid, chat_id, &text, &job, usual, overrides)?);
    }
    Ok(jobs)
}

fn send(
    tx: &Connection,
    uid: i64,
    chat_id: i64,
    text: &str,
    job: &Repair,
    usual: usize,
    overrides: &Map<String, Value>,
) -> rt_store::Result<GenView> {
    let tokens = estimate_tokens(text);
    // Like a revision, room for the whole reply and a quarter more. The
    // usual length stays when it is larger: thinking counts toward it.
    let room = usual.max(tokens + tokens.div_ceil(4) + MARKS);
    let message = |role, content| Message { role, content };
    queue(
        tx,
        uid,
        gens::OWNER_GRAMMAR,
        &TextJob {
            chat_id: Some(chat_id),
            connection_id: None,
            context: Context::None,
            messages: vec![
                message(Role::System, grammar::SYSTEM.to_string()),
                message(Role::User, grammar::request(text)),
            ],
            max_tokens: Some(u32::try_from(room).unwrap_or(u32::MAX)),
            samplers: Map::new(),
            overrides: overrides.clone(),
            label: "Fixing grammar".into(),
            background: false,
            with_replies: false,
            detail: json!(job),
        },
    )
}
