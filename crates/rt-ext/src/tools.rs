// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tools a model can call while it writes a reply (EXT-03), and what
//! each account lets them do. Every tool is off until the user turns it on.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::future::BoxFuture;
use rt_core::settings::Scope;
use rt_gen::tools::ToolSpec;
use rt_store::{Store, settings};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Settings key of a tool's permission, before its name. One key each, so
/// two tabs changing different tools never collide (core rule 12).
pub const PERMISSION_PREFIX: &str = "tool.";

/// The most dice in one roll, and the most sides on one.
const MAX_DICE: u64 = 100;
const MAX_SIDES: u64 = 1000;

/// What the user lets a tool do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Runs without asking.
    Always,
    /// Each call waits for the user's answer.
    Ask,
    /// The model never sees it.
    #[default]
    Off,
}

/// Who a call runs for.
#[derive(Debug, Clone, Copy)]
pub struct Caller {
    pub user_id: i64,
    pub chat_id: i64,
}

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// What the model is told.
    Done(String),
    /// It did not happen. Says why, for the model and the user.
    Failed(String),
    /// It was started and may have happened, such as a request whose answer
    /// never came. It is never tried again.
    Unknown(String),
}

/// Something a model can call. The built-in ones are in this file;
/// extensions and MCP servers bring their own.
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    /// The name people read.
    fn label(&self) -> String;
    /// The MCP server it belongs to.
    fn server(&self) -> Option<i64> {
        None
    }
    /// A permission the user does not set as `tool.<name>`, because the tool
    /// is there or not by other means. It is not on the list of tools.
    fn fixed(&self) -> Option<Permission> {
        None
    }
    /// Each call is a question to the user, in the arguments `question` and
    /// `choices`. It never runs: the user's answer is its result, so its
    /// permission is only on or off (EXT-05).
    fn is_question(&self) -> bool {
        false
    }
    fn call(&self, caller: Caller, arguments: Map<String, Value>) -> BoxFuture<'static, Outcome>;
}

/// Tools that differ by account, such as those of its MCP servers. Asked
/// again for every round of a reply.
pub trait Source: Send + Sync {
    fn tools<'a>(
        &'a self,
        store: &'a Store,
        user_id: i64,
    ) -> BoxFuture<'a, rt_store::Result<Vec<Arc<dyn Tool>>>>;
}

/// A tool and what the user lets it do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub name: String,
    pub label: String,
    pub description: String,
    pub permission: Permission,
    /// The MCP server it belongs to.
    pub server: Option<i64>,
    /// Asks the user something each time, so "ask first" means nothing.
    pub question: bool,
}

/// Every tool this server has.
#[derive(Clone)]
pub struct Toolbox {
    tools: Vec<Arc<dyn Tool>>,
    sources: Vec<Arc<dyn Source>>,
}

impl Default for Toolbox {
    /// The built-in tools.
    fn default() -> Toolbox {
        Toolbox::new(vec![
            Arc::new(RollDice),
            Arc::new(CurrentTime),
            Arc::new(AskUser),
        ])
    }
}

impl Toolbox {
    pub fn new(tools: Vec<Arc<dyn Tool>>) -> Toolbox {
        Toolbox {
            tools,
            sources: Vec::new(),
        }
    }

    pub fn with(mut self, source: Arc<dyn Source>) -> Toolbox {
        self.sources.push(source);
        self
    }

    /// Every tool of an account. The built-in ones come first, so no other
    /// can take the place of one.
    async fn all(&self, store: &Store, user_id: i64) -> rt_store::Result<Vec<Arc<dyn Tool>>> {
        let mut all = self.tools.clone();
        for s in &self.sources {
            all.extend(s.tools(store, user_id).await?);
        }
        Ok(all)
    }

    /// The tools with the user's permission for each.
    async fn permitted(
        &self,
        store: &Store,
        user_id: i64,
    ) -> rt_store::Result<Vec<(Arc<dyn Tool>, Permission)>> {
        let set: BTreeMap<String, Value> = store
            .read(move |c| settings::scope(c, user_id, Scope::User))
            .await?
            .into_iter()
            .map(|(k, e)| (k, e.value))
            .collect();
        Ok(self
            .all(store, user_id)
            .await?
            .into_iter()
            .map(|t| {
                if let Some(p) = t.fixed() {
                    return (t, p);
                }
                let key = format!("{PERMISSION_PREFIX}{}", t.spec().name);
                // Anything that is not a permission counts as off.
                let p = set
                    .get(&key)
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                (t, p)
            })
            .collect())
    }

    /// Every tool, for the settings page.
    pub async fn list(&self, store: &Store, user_id: i64) -> rt_store::Result<Vec<Listed>> {
        Ok(self
            .permitted(store, user_id)
            .await?
            .into_iter()
            .filter(|(t, _)| t.fixed().is_none())
            .map(|(t, permission)| {
                let spec = t.spec();
                Listed {
                    question: t.is_question(),
                    name: spec.name,
                    label: t.label(),
                    description: spec.description,
                    permission,
                    server: t.server(),
                }
            })
            .collect())
    }

    /// The tools a reply may use now.
    pub async fn offered(
        &self,
        store: &Store,
        user_id: i64,
    ) -> rt_store::Result<Vec<(Arc<dyn Tool>, Permission)>> {
        let mut all = self.permitted(store, user_id).await?;
        all.retain(|(_, p)| *p != Permission::Off);
        Ok(all)
    }

    /// Runs a call that was already allowed.
    pub async fn call(
        &self,
        store: &Store,
        caller: Caller,
        name: &str,
        arguments: Map<String, Value>,
    ) -> Outcome {
        let all = match self.all(store, caller.user_id).await {
            Ok(all) => all,
            Err(e) => {
                tracing::error!(error = %e, "could not read the tools of an account");
                return Outcome::Failed("The tools could not be read.".into());
            }
        };
        match all.iter().find(|t| t.spec().name == name) {
            Some(t) => t.call(caller, arguments).await,
            None => Outcome::Failed(format!("There is no tool named {name:?}.")),
        }
    }
}

/// Rolls dice in the usual notation.
struct RollDice;

impl Tool for RollDice {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "roll_dice".into(),
            description: "Rolls dice and returns the result. Use it when chance should decide \
                          something."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "dice": {
                        "type": "string",
                        "description": "What to roll, such as 1d20, 2d6+3 or d100-5.",
                    },
                },
                "required": ["dice"],
            }),
        }
    }

    fn label(&self) -> String {
        "Roll dice".into()
    }

    fn call(&self, _: Caller, arguments: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        let outcome = match arguments.get("dice").and_then(Value::as_str) {
            Some(dice) => roll(dice, &mut random_below).map_or_else(
                || {
                    Outcome::Failed(format!(
                        "{dice:?} cannot be rolled. Write it like 2d6+3, with at most {MAX_DICE} \
                         dice of at most {MAX_SIDES} sides."
                    ))
                },
                Outcome::Done,
            ),
            None => Outcome::Failed("Say what to roll in \"dice\", such as 1d20.".into()),
        };
        Box::pin(async move { outcome })
    }
}

/// Rolls `2d6+3` and words the result. `None` when it is not dice.
fn roll(dice: &str, below: &mut dyn FnMut(u64) -> u64) -> Option<String> {
    let text: String = dice
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let (count, rest) = text.split_once('d')?;
    let count: u64 = if count.is_empty() {
        1
    } else {
        count.parse().ok()?
    };
    let (sides, add) = match rest.find(['+', '-']) {
        Some(at) => (&rest[..at], rest[at..].parse::<i32>().ok()?),
        None => (rest, 0),
    };
    let sides: u64 = sides.parse().ok()?;
    if !(1..=MAX_DICE).contains(&count) || !(1..=MAX_SIDES).contains(&sides) {
        return None;
    }
    let rolls: Vec<u64> = (0..count).map(|_| below(sides) + 1).collect();
    let total = rolls.iter().sum::<u64>() as i64 + i64::from(add);
    if count == 1 && add == 0 {
        return Some(format!("{text}: {total}"));
    }
    let each: Vec<String> = rolls.iter().map(u64::to_string).collect();
    let add = match add {
        0 => String::new(),
        n => format!(" {n:+}"),
    };
    Some(format!("{text}: {total} (rolled {}{add})", each.join(", ")))
}

/// A number in `0..n`. The hasher's keys come from the system's random
/// source; good for dice, not for secrets.
fn random_below(n: u64) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let h = std::collections::hash_map::RandomState::new().build_hasher();
    // With at most 1000 sides the leftover of 2^64 is far too small to see.
    h.finish() % n
}

/// The date and time where the server runs in UTC, and nothing else.
struct CurrentTime;

impl Tool for CurrentTime {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "current_time".into(),
            description: "Returns the real current date and time in UTC.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }
    }

    fn label(&self) -> String {
        "Current time".into()
    }

    fn call(&self, _: Caller, _: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Box::pin(async move { Outcome::Done(utc(now)) })
    }
}

/// Asks the user something and waits for the answer (EXT-05).
struct AskUser;

impl Tool for AskUser {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "ask_user".into(),
            description: "Asks the user a question and returns the answer. Use it when the reply \
                          depends on something only the user can decide."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "The question." },
                    "choices": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "A few short answers to pick from, if there are clear \
                                        ones. The user can always write another answer.",
                    },
                },
                "required": ["question"],
            }),
        }
    }

    fn label(&self) -> String {
        "Ask you questions".into()
    }

    fn is_question(&self) -> bool {
        true
    }

    fn call(&self, _: Caller, _: Map<String, Value>) -> BoxFuture<'static, Outcome> {
        Box::pin(async { Outcome::Failed("A question is answered, not run.".into()) })
    }
}

/// `Thursday, 2024-02-29 12:00 UTC` from Unix seconds.
fn utc(secs: i64) -> String {
    const DAYS: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{}, {y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        DAYS[days.rem_euclid(7) as usize],
        rem / 3600,
        rem % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_notation() {
        let mut top = |n: u64| n - 1;
        for (dice, want) in [
            ("1d20", Some("1d20: 20")),
            ("D6", Some("d6: 6")),
            ("2d6 + 3", Some("2d6+3: 15 (rolled 6, 6 +3)")),
            ("d100-5", Some("d100-5: 95 (rolled 100 -5)")),
            ("0d6", None),
            ("101d6", None),
            ("1d0", None),
            ("1d1001", None),
            ("2d6+", None),
            ("99999999999999999999d6", None),
            ("sword", None),
            ("", None),
        ] {
            assert_eq!(roll(dice, &mut top).as_deref(), want, "{dice:?}");
        }
        assert!((0..1000).all(|_| random_below(6) < 6));
    }

    #[test]
    fn time_is_readable() {
        assert_eq!(utc(1_709_208_000), "Thursday, 2024-02-29 12:00 UTC");
        assert_eq!(utc(0), "Thursday, 1970-01-01 00:00 UTC");
    }

    #[tokio::test]
    async fn a_tool_is_off_until_a_permission_says_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let user = store
            .write(rt_store::Durability::Full, |tx| {
                let u = rt_store::users::create(tx, "a", None, rt_store::users::Role::User)?;
                Ok(u.unwrap().id)
            })
            .await
            .unwrap();
        let tools = Toolbox::default();
        let names = |list: Vec<(Arc<dyn Tool>, Permission)>| -> Vec<(String, Permission)> {
            list.into_iter().map(|(t, p)| (t.spec().name, p)).collect()
        };
        assert!(tools.offered(&store, user).await.unwrap().is_empty());
        store
            .write(rt_store::Durability::Full, move |tx| {
                settings::set_latest(tx, user, Scope::User, "tool.roll_dice", &json!("ask"))?;
                settings::set_latest(tx, user, Scope::User, "tool.current_time", &json!("yes"))
            })
            .await
            .unwrap();
        assert_eq!(
            names(tools.offered(&store, user).await.unwrap()),
            [("roll_dice".to_string(), Permission::Ask)]
        );
        let caller = Caller {
            user_id: user,
            chat_id: 1,
        };
        let gone = tools.call(&store, caller, "nope", Map::new()).await;
        assert!(matches!(gone, Outcome::Failed(_)));
    }
}
