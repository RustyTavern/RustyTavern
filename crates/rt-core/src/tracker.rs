// SPDX-License-Identifier: AGPL-3.0-or-later

//! Trackers (MEM-09): named lists of fields that a model keeps up to date
//! as a story goes on. This is what a field can hold, how a model is asked
//! for changes, how its answer is read, and how the state reads in a prompt.
//!
//! A state maps the id of a field to its value, so that renaming a field
//! keeps its value. A model never sees the ids: it reads and writes names.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use crate::loose_json;

pub const MAX_NAME: usize = 60;
pub const MAX_FIELDS: usize = 20;
/// Most fields kept for each character.
pub const MAX_CHARACTER_FIELDS: usize = 10;
pub const MAX_CHARACTERS: usize = 30;
/// Most names filled in at the start. The rest is room for whoever the story
/// brings in.
pub const MAX_CAST: usize = 20;
pub const MAX_ITEMS: usize = 60;
/// Most characters in one item of a list.
pub const MAX_ITEM: usize = 300;
pub const MAX_TEXT: usize = 1000;
/// Most bytes of JSON in one state. It goes into every prompt.
pub const MAX_STATE: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", ts(rename = "TrackerFieldKind"))]
pub enum FieldKind {
    Text,
    Number,
    /// Short texts, in order.
    List,
    /// The same fields for each character, by name.
    Characters,
}

/// Flat instead of an enum with contents: numbers inside a tagged enum do
/// not read back with serde_json's `arbitrary_precision`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "TrackerField"))]
pub struct Field {
    /// Names the field in a state. 0 asks for a new one.
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub kind: FieldKind,
    /// The range of a number; a missing end is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub max: Option<f64>,
    /// What is kept for each character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<Field>>"))]
    pub fields: Vec<Field>,
}

/// Values by field id. An empty field has no entry.
pub type Values = Map<String, Value>;

impl Field {
    fn new(name: &str, kind: FieldKind) -> Field {
        Field {
            id: 0,
            name: name.into(),
            kind,
            min: None,
            max: None,
            fields: Vec::new(),
        }
    }

    fn key(&self) -> String {
        self.id.to_string()
    }

    /// What the field takes, for a request.
    fn takes(&self) -> String {
        match self.kind {
            FieldKind::Text => "text".into(),
            FieldKind::Number => format!("a number{}", self.range()),
            FieldKind::List => "a list of short texts".into(),
            FieldKind::Characters => {
                let each: Vec<String> = self
                    .fields
                    .iter()
                    .map(|f| format!("{:?} ({})", f.name, f.takes()))
                    .collect();
                format!(
                    "an object with one entry per character, by name, each an object with {}",
                    each.join(", ")
                )
            }
        }
    }

    fn range(&self) -> String {
        match (self.min, self.max) {
            (Some(a), Some(b)) => format!(" from {a} to {b}"),
            (Some(a), None) => format!(", {a} or more"),
            (None, Some(b)) => format!(", {b} or less"),
            (None, None) => String::new(),
        }
    }
}

/// One line of text with single spaces.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether two names are the same to a model, and so to a tracker.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// `name`, or with a number behind it when `taken` says it is.
pub fn apart(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut out = name.to_string();
    let mut n = 2;
    while taken(&out) {
        out = format!("{name} {n}");
        n += 1;
    }
    out
}

/// Whether two lists of fields are the same but for their ids.
pub fn same_shape(a: &[Field], b: &[Field]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            (&a.name, a.kind, a.min, a.max) == (&b.name, b.kind, b.min, b.max)
                && same_shape(&a.fields, &b.fields)
        })
}

/// A name for a tracker, a field or a character.
pub fn name(s: &str) -> Result<String, String> {
    let s = one_line(s);
    match s.chars().count() {
        0 => Err("A name is missing. Enter one.".into()),
        n if n > MAX_NAME => Err(format!(
            "The name \"{}\" is too long. Use at most {MAX_NAME} characters.",
            brief(&s)
        )),
        _ => Ok(s),
    }
}

/// Checks the fields somebody wrote and gives new ones an id from `next`.
/// `old` is what the tracker had: a field keeps its id as long as its kind
/// stays the same, since its values would not fit another kind.
pub fn define(fields: Vec<Field>, old: &[Field], next: &mut i64) -> Result<Vec<Field>, String> {
    define_level(fields, old, next, true)
}

fn define_level(
    fields: Vec<Field>,
    old: &[Field],
    next: &mut i64,
    top: bool,
) -> Result<Vec<Field>, String> {
    let most = if top {
        MAX_FIELDS
    } else {
        MAX_CHARACTER_FIELDS
    };
    if fields.is_empty() {
        return Err(if top {
            "A tracker needs a field. Add one.".into()
        } else {
            "A field for characters needs something to keep for each. Add a field to it.".into()
        });
    }
    if fields.len() > most {
        return Err(format!(
            "That is {} fields. Use at most {most}.",
            fields.len()
        ));
    }
    let mut out: Vec<Field> = Vec::with_capacity(fields.len());
    for f in fields {
        let name = name(&f.name)?;
        if out.iter().any(|o| same(&o.name, &name)) {
            return Err(format!(
                "Two fields are named \"{name}\". Give each its own name."
            ));
        }
        let was = old
            .iter()
            .find(|o| f.id != 0 && o.id == f.id && o.kind == f.kind)
            .filter(|_| out.iter().all(|o| o.id != f.id));
        let (min, max) = match f.kind {
            FieldKind::Number => (f.min, f.max),
            _ => (None, None),
        };
        if [min, max].into_iter().flatten().any(|n| !n.is_finite())
            || matches!((min, max), (Some(a), Some(b)) if a > b)
        {
            return Err(format!(
                "The range of \"{name}\" ends before it starts. Change its lowest or highest number."
            ));
        }
        let within = match (f.kind, top) {
            (FieldKind::Characters, false) => {
                return Err(format!(
                    "\"{name}\" is inside a field for characters, so it cannot be one itself. \
                     Choose another kind."
                ));
            }
            (FieldKind::Characters, true) => define_level(
                f.fields,
                was.map_or(&[], |w| w.fields.as_slice()),
                next,
                false,
            )?,
            _ => Vec::new(),
        };
        let id = match was {
            Some(w) => w.id,
            None => {
                *next += 1;
                *next
            }
        };
        out.push(Field {
            id,
            name,
            kind: f.kind,
            min,
            max,
            fields: within,
        });
    }
    Ok(out)
}

/// The start of a text, for a message.
fn brief(s: &str) -> String {
    let mut out: String = s.chars().take(40).collect();
    if out.len() < s.len() {
        out.push_str("...");
    }
    out
}

fn shown(v: &Value) -> String {
    brief(&match v {
        Value::String(s) => format!("{s:?}"),
        other => other.to_string(),
    })
}

/// How a set of changes names fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// A model: by name, with room for its mistakes.
    Name,
    /// A person's client: by id.
    Id,
}

fn field<'a>(fields: &'a [Field], key: &str, by: By) -> Option<&'a Field> {
    fields.iter().find(|f| match by {
        By::Name => same(&f.name, key),
        By::Id => f.key() == key,
    })
}

/// A value that is there but does not fit gives the reason. `None` empties
/// the field.
fn value(f: &Field, v: &Value) -> Result<Option<Value>, String> {
    let wrong = |what: &str| {
        Err(format!(
            "\"{}\" takes {what}, but got {}.",
            f.name,
            shown(v)
        ))
    };
    let short = |s: &str, most: usize| {
        if s.chars().count() > most {
            Err(format!(
                "\"{}\" got a text of {} characters. The most is {most}.",
                f.name,
                s.chars().count()
            ))
        } else {
            Ok(())
        }
    };
    Ok(match (f.kind, v) {
        (_, Value::Null) => None,
        (FieldKind::Text, Value::String(s)) => {
            let s = s.trim();
            short(s, MAX_TEXT)?;
            (!s.is_empty()).then(|| s.into())
        }
        (FieldKind::Text, Value::Number(n)) => {
            let s = n.to_string();
            short(&s, MAX_TEXT)?;
            Some(s.into())
        }
        (FieldKind::Number, Value::String(s)) if s.trim().is_empty() => None,
        (FieldKind::Number, Value::Number(_) | Value::String(_)) => {
            let n = match v {
                Value::String(s) => s.trim().parse::<f64>().ok(),
                v => v.as_f64(),
            };
            match n.filter(|n| {
                n.is_finite() && f.min.is_none_or(|m| *n >= m) && f.max.is_none_or(|m| *n <= m)
            }) {
                Some(n) => Some(number(n)),
                None => return wrong(&f.takes()),
            }
        }
        // A model with one thing to list often writes just that.
        (FieldKind::List, Value::String(s)) => {
            let s = one_line(s);
            short(&s, MAX_ITEM)?;
            (!s.is_empty()).then(|| vec![Value::from(s)].into())
        }
        (FieldKind::List, Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                let s = match item {
                    Value::String(s) => one_line(s),
                    Value::Number(n) => n.to_string(),
                    _ => return wrong("a list of short texts"),
                };
                short(&s, MAX_ITEM)?;
                if !s.is_empty() {
                    out.push(Value::from(s));
                }
            }
            if out.len() > MAX_ITEMS {
                return Err(format!(
                    "\"{}\" got {} items. The most is {MAX_ITEMS}.",
                    f.name,
                    out.len()
                ));
            }
            (!out.is_empty()).then(|| out.into())
        }
        (FieldKind::Characters, _) => return wrong("one entry per character"),
        _ => return wrong(&f.takes()),
    })
}

/// Whole numbers without a decimal point, however they were written.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        return Value::from(n as i64);
    }
    Number::from_f64(n).map_or(Value::Null, Value::Number)
}

/// Whether anything was named that the fields know.
fn known(fields: &[Field], changes: &Map<String, Value>, by: By) -> bool {
    changes.keys().any(|k| field(fields, k, by).is_some())
}

fn apply(
    fields: &[Field],
    base: &Values,
    changes: &Map<String, Value>,
    by: By,
) -> Result<Values, String> {
    let mut out = base.clone();
    if !changes.is_empty() && !known(fields, changes, by) {
        return Err(match by {
            By::Name => "The answer names none of the fields.".into(),
            By::Id => "This field is not in the tracker any more. Reload the page.".into(),
        });
    }
    for (key, v) in changes {
        let Some(f) = field(fields, key, by) else {
            match by {
                // Models like to add a remark of their own.
                By::Name => continue,
                By::Id => {
                    return Err(
                        "A field is not in the tracker any more. Reload the page.".to_string()
                    );
                }
            }
        };
        let new = match (f.kind, v) {
            (FieldKind::Characters, Value::Object(o)) => characters(f, out.get(&f.key()), o, by)?,
            _ => value(f, v)?,
        };
        match new {
            Some(new) => out.insert(f.key(), new),
            None => out.shift_remove(&f.key()),
        };
    }
    sized(out)
}

/// The state again, unless it is too long to be stored.
fn sized(state: Values) -> Result<Values, String> {
    let size = Value::Object(state.clone()).to_string().len();
    if size > MAX_STATE {
        return Err(format!(
            "The state would be {} KB long. The most is {} KB. Shorten some values.",
            size.div_ceil(1024),
            MAX_STATE / 1024
        ));
    }
    Ok(state)
}

/// The set of characters after changes to some of them.
fn characters(
    f: &Field,
    base: Option<&Value>,
    changes: &Map<String, Value>,
    by: By,
) -> Result<Option<Value>, String> {
    let mut out = base.and_then(Value::as_object).cloned().unwrap_or_default();
    for (who, v) in changes {
        let who = name(who)?;
        let who = match out.keys().find(|k| same(k, &who)) {
            Some(k) => k.clone(),
            None => who,
        };
        match v {
            Value::Null => {
                out.shift_remove(&who);
            }
            Value::Object(o) => {
                let was = out
                    .get(&who)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let now = apply(&f.fields, &was, o, by).map_err(|e| format!("{who}: {e}"))?;
                out.insert(who, now.into());
            }
            other => {
                return Err(format!(
                    "\"{}\" takes an object for {who}, but got {}.",
                    f.name,
                    shown(other)
                ));
            }
        }
    }
    if out.len() > MAX_CHARACTERS {
        return Err(format!(
            "\"{}\" got {} characters. The most is {MAX_CHARACTERS}.",
            f.name,
            out.len()
        ));
    }
    Ok((!out.is_empty()).then(|| out.into()))
}

/// Changes by a person, by field id. A field that is not named stays, null
/// empties it, and a character set to null is removed.
pub fn edit(
    fields: &[Field],
    base: &Values,
    changes: &Map<String, Value>,
) -> Result<Values, String> {
    apply(fields, base, changes, By::Id)
}

/// The part of a state that fits these fields. The fields may have changed
/// since it was written. A number outside a new range stays: it was right
/// when it was written, and the next update has to bring it in.
pub fn fit(fields: &[Field], values: &Values) -> Values {
    let mut out = Values::new();
    for f in fields {
        let Some(v) = values.get(&f.key()) else {
            continue;
        };
        let keep = match (f.kind, v) {
            (FieldKind::Text, Value::String(_))
            | (FieldKind::Number, Value::Number(_))
            | (FieldKind::List, Value::Array(_)) => v.clone(),
            (FieldKind::Characters, Value::Object(o)) => o
                .iter()
                .filter_map(|(who, v)| Some((who.clone(), fit(&f.fields, v.as_object()?).into())))
                .collect::<Values>()
                .into(),
            _ => continue,
        };
        out.insert(f.key(), keep);
    }
    out
}

/// Puts together two sets of changes to `base`: `mine` by a person, and
/// `theirs` by a model that did not see them. Where both changed the same
/// value, the person's counts. Both fit, but the two together can be too
/// long.
pub fn merge(base: &Values, mine: &Values, theirs: &Values) -> Result<Values, String> {
    sized(join(base, mine, theirs, None))
}

/// The state an update started from, and where it would start now, so that
/// [`merge`] finds every value a person set while it ran: each that differs
/// between `shown`, the state on screen when it was queued, and `now`.
///
/// The two states alone do not tell. An update that reads a message again
/// does not start from what is on screen, so a person can set just the value
/// it did start from, or one that counts as no change of theirs.
pub fn meanwhile(shown: &Values, now: &Values, from: &Values, start: &Values) -> (Values, Values) {
    let (now, shown) = (&with_sets_of(now, shown), &with_sets_of(shown, now));
    let start = join(shown, now, &with_sets_of(start, now), None);
    // What was set is in `start`, and is never the same in `base`.
    let mut base = join(now, &with_sets_of(from, now), shown, None);
    let none = Values::new();
    for (key, v) in &mut base {
        let Value::Object(names) = v else { continue };
        let of = |values| set(values, key).unwrap_or(&none);
        for (who, n) in of(now) {
            let (s, f) = (entry(of(shown), who), entry(of(from), who));
            // `join` takes a character that only one of them has as a whole.
            if s == Some(n) || s.is_some() == f.is_some() {
                continue;
            }
            let values = |v: Option<&Value>| v.and_then(Value::as_object).cloned();
            let (s, f) = (values(s), values(f).unwrap_or_default());
            let own = n.as_object().unwrap_or(&none);
            let one = unlike(own, s.as_ref().unwrap_or(&none), &f);
            names.retain(|k, _| !same(k, who));
            // Without a difference, only the name tells that it was added.
            if s.is_some() || one != *own {
                names.insert(who.clone(), one.into());
            }
        }
    }
    (without_empty_sets(base), without_empty_sets(start))
}

/// The values of one character from `from`, and from `shown` where that has
/// another one than `now`.
fn unlike(now: &Values, shown: &Values, from: &Values) -> Values {
    let mut out = Values::new();
    for key in now.keys().chain(shown.keys()).chain(from.keys()) {
        let set = shown.get(key) != now.get(key);
        let value = if set { shown.get(key) } else { from.get(key) };
        out.extend(value.map(|v| (key.clone(), v.clone())));
    }
    out
}

/// Where a model that reads a message again starts: `before` is the state
/// before the message, `was` what the message made of it, and `mine` what a
/// person made of that. Only what the person changed is put on top.
///
/// A character that `before` does not have came with the message, so the
/// name stays, but no value that the person left alone.
pub fn put_on(before: &Values, was: &Values, mine: &Values) -> Result<Values, String> {
    // A set that is empty by now still says who was taken out of it.
    let mine = with_sets_of(mine, was);
    sized(without_empty_sets(join(
        was,
        &mine,
        before,
        Some(New::Mine),
    )))
}

/// The other way around: `all` without what the person had put on top of
/// `before` to get `start`. Where `all` has another value than both, it is
/// the one from `before`.
pub fn take_off(before: &Values, start: &Values, all: &Values) -> Result<Values, String> {
    sized(join(start, before, all, Some(New::Theirs)))
}

/// What a model wrote, once it read a message from `start` and left `all`:
/// [`take_off`], but what it changed is its own, also where the person had
/// changed that too. [`Dropped`] keeps what they had there.
pub fn written(before: &Values, start: &Values, all: &Values) -> Result<Values, String> {
    // Who was taken out counts also when the model dropped everybody else.
    let start = with_sets_of(start, before);
    let all = with_sets_of(all, &start);
    let new = Some(New::TheirsFirst);
    sized(without_empty_sets(join(&start, before, &all, new)))
}

/// `values` with an empty set for each field for characters that only
/// `other` has.
fn with_sets_of(values: &Values, other: &Values) -> Values {
    let mut out = values.clone();
    for (key, _) in other.iter().filter(|(_, v)| v.is_object()) {
        let empty = || Values::new().into();
        out.entry(key.clone()).or_insert_with(empty);
    }
    out
}

fn without_empty_sets(mut values: Values) -> Values {
    values.retain(|_, v| v.as_object().is_none_or(|set| !set.is_empty()));
    values
}

/// What a person had changed before a model read the message, where the answer
/// made something else of it: a value it changed too, a character it dropped,
/// or one it listed although they had taken it out. The answer counts, so the
/// state does not show these changes, but a model that reads the message again
/// starts with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dropped {
    /// As it is in the state before the message, only what was changed.
    pub was: Values,
    /// The same with the person's changes.
    pub mine: Values,
}

impl Dropped {
    /// What differs between `before` and `start`, where `all`, what the update
    /// made of it, is not as in `start`.
    pub fn take(fields: &[Field], before: &Values, start: &Values, all: &Values) -> Option<Self> {
        let none = Values::new();
        let mut out = Self::values(fields, before, start, all);
        for f in fields.iter().filter(|f| f.kind == FieldKind::Characters) {
            let key = f.key();
            let of = |values| set(values, &key).unwrap_or(&none);
            let (before, start, all) = (of(before), of(start), of(all));
            let (mut was, mut mine) = (Values::new(), Values::new());
            for (who, v) in start {
                let (b, a) = (entry(before, who), entry(all, who));
                let own = v.as_object().unwrap_or(&none);
                if let Some(a) = a.and_then(Value::as_object) {
                    let old = b.and_then(Value::as_object).unwrap_or(&none);
                    let part = Self::values(&f.fields, old, own, a);
                    if part.is_empty() {
                        continue;
                    }
                    if b.is_some() {
                        was.insert(who.clone(), part.was.into());
                    }
                    mine.insert(who.clone(), part.mine.into());
                    continue;
                }
                // A name alone can come from a model as well, and then an
                // answer without it is the end of it.
                if b.map_or(!own.is_empty(), |b| b != v) {
                    if let Some(b) = b {
                        was.insert(who.clone(), b.clone());
                    }
                    mine.insert(who.clone(), v.clone());
                }
            }
            // Taken out by the person, and listed by the model again.
            for (who, b) in before {
                if !has(start, who) && has(all, who) {
                    was.insert(who.clone(), b.clone());
                }
            }
            for (values, set) in [(&mut out.was, was), (&mut out.mine, mine)] {
                if !set.is_empty() {
                    values.insert(key.clone(), set.into());
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// The same for single values, without the sets of characters.
    fn values(fields: &[Field], before: &Values, start: &Values, all: &Values) -> Self {
        let (mut was, mut mine) = (Values::new(), Values::new());
        for f in fields.iter().filter(|f| f.kind != FieldKind::Characters) {
            let key = f.key();
            let (b, m) = (before.get(&key), start.get(&key));
            if b == m || all.get(&key) == m {
                continue;
            }
            was.extend(b.map(|v| (key.clone(), v.clone())));
            mine.extend(m.map(|v| (key.clone(), v.clone())));
        }
        Self { was, mine }
    }

    fn is_empty(&self) -> bool {
        self.was.is_empty() && self.mine.is_empty()
    }

    /// Where a model that reads the message again starts, as [`put_on`] has
    /// it for `value` and `now`, with these changes too.
    pub fn start(&self, before: &Values, value: &Values, now: &Values) -> Result<Values, String> {
        let before = put_on(before, &self.was, &self.mine)?;
        let mut out = put_on(&before, value, now)?;
        // One they had taken out is there by name again, since the model
        // listed it. That is the person's only if they changed it after that.
        let none = Values::new();
        for (key, v) in &mut out {
            let Value::Object(names) = v else { continue };
            let of = |values| set(values, key).unwrap_or(&none);
            names.retain(|who, _| {
                let taken_out = has(of(&self.was), who) && !has(of(&self.mine), who);
                !taken_out || entry(of(value), who) != entry(of(now), who)
            });
        }
        Ok(without_empty_sets(out))
    }

    /// Without the characters that a person added when they changed the state
    /// from `was` to `now`: then only what they wrote counts.
    pub fn without_added(mut self, was: &Values, now: &Values) -> Option<Self> {
        let none = Values::new();
        self.keep(|key, who| {
            let of = |values| set(values, key).unwrap_or(&none);
            has(of(was), who) || !has(of(now), who)
        });
        (!self.is_empty()).then_some(self)
    }

    /// `value`, what the model wrote, with the values from before the message
    /// where the person had changed them too. Against the state as it is, that
    /// tells a reader who cannot be given both that they are the person's.
    pub fn take_off(&self, value: &Values) -> Result<Values, String> {
        let none = Values::new();
        let mut listed = self.clone();
        // One that is not in `value` would count as taken out by the person.
        listed.keep(|key, who| has(set(value, key).unwrap_or(&none), who));
        take_off(&listed.was, &listed.mine, value)
    }

    /// Keeps the characters for which this holds, by the key of their field.
    fn keep(&mut self, holds: impl Fn(&str, &str) -> bool) {
        for values in [&mut self.was, &mut self.mine] {
            for (key, v) in values.iter_mut() {
                if let Value::Object(set) = v {
                    set.retain(|who, _| holds(key, who));
                }
            }
            *values = without_empty_sets(std::mem::take(values));
        }
    }
}

/// What a model wrote, after a person changed the state from `was` to `now`.
/// It says what of a character is the person's, also of one it did not have:
///
/// - One they took out is there as a name alone, so it counts as taken out.
/// - One they added is there as in `before`, the state before the message, so
///   a value they left blank counts as emptied.
///
/// It stays as it is when it would get too long to be stored.
pub fn listed_by_hand(
    fields: &[Field],
    value: Values,
    before: &Values,
    was: &Values,
    now: &Values,
) -> Values {
    let none = Values::new();
    let mut out = value.clone();
    for f in fields.iter().filter(|f| f.kind == FieldKind::Characters) {
        let key = f.key();
        let of = |values| set(values, &key).unwrap_or(&none);
        let (before, was, now) = (of(before), of(was), of(now));
        let mut own = of(&value).clone();
        for who in was.keys().filter(|who| !has(now, who)) {
            if !has(&own, who) {
                own.insert(who.clone(), Values::new().into());
            }
        }
        for who in now.keys().filter(|who| !has(was, who)) {
            let b = entry(before, who).cloned();
            // Somebody new: all of them is the person's already.
            if b.is_none() && !has(&own, who) {
                continue;
            }
            own.retain(|k, _| !same(k, who));
            own.insert(who.clone(), b.unwrap_or_else(|| Values::new().into()));
        }
        if !own.is_empty() {
            out.insert(key, own.into());
        }
    }
    sized(out).unwrap_or(value)
}

/// The characters in the field with this key.
fn set<'a>(values: &'a Values, key: &str) -> Option<&'a Values> {
    values.get(key).and_then(Value::as_object)
}

/// The side of a [`join`] that can have characters, or a whole set of them,
/// that the other side does not have because they came later. Otherwise the
/// other side removed them.
#[derive(Clone, Copy, PartialEq)]
enum New {
    Mine,
    Theirs,
    /// The same, and where both changed a value, theirs counts.
    TheirsFirst,
}

/// The value of a key, which can be a character's name in another case.
fn entry<'a>(values: &'a Values, key: &str) -> Option<&'a Value> {
    let other = || values.iter().find(|(k, _)| same(k, key)).map(|(_, v)| v);
    values.get(key).or_else(other)
}

fn join(base: &Values, mine: &Values, theirs: &Values, new: Option<New>) -> Values {
    let none = Values::new();
    let mut out = Values::new();
    let keys = mine.keys().chain(theirs.keys().filter(|k| !has(mine, k)));
    for key in keys {
        let (b, m, t) = (entry(base, key), entry(mine, key), entry(theirs, key));
        let within = |m: &Values, t: &Values| {
            let b = b.and_then(Value::as_object).unwrap_or(&none);
            join(b, m, t, new)
        };
        let value = match (m, t, new) {
            // Also where nobody changed it: the names stay, only the values
            // in it came with the message.
            (Some(Value::Object(m)), None, Some(New::Mine)) => Some(within(m, &none).into()),
            _ if m == b => t.cloned(),
            _ if t == b => m.cloned(),
            // A character the person had taken out and the model listed again:
            // nothing of it is from before.
            (Some(_), Some(t), Some(New::TheirsFirst)) if b.is_none() => Some(t.clone()),
            (Some(Value::Object(m)), Some(Value::Object(t)), _) => Some(within(m, t).into()),
            (None, Some(Value::Object(t)), Some(New::Theirs | New::TheirsFirst)) => {
                Some(within(&none, t))
                    .filter(|v| !v.is_empty())
                    .map(Value::from)
            }
            _ if new == Some(New::TheirsFirst) => t.cloned(),
            _ => m.cloned(),
        };
        if let Some(value) = value {
            out.insert(key.clone(), value);
        }
    }
    out
}

/// The state an update starts from: `values`, and where a field for
/// characters has nobody yet, the names in `cast` with nothing filled in.
///
/// A model that sees the names answers under them, and in the right place.
/// Only for a tracker without a state: in one that has a state, whoever is
/// missing may have been taken out.
pub fn with_cast(fields: &[Field], values: &Values, cast: &[String]) -> Values {
    let mut names = Values::new();
    // A name that is empty or too long cannot be stored.
    for who in cast.iter().filter_map(|who| name(who).ok()) {
        if !has(&names, &who) {
            names.insert(who, Values::new().into());
        }
    }
    let mut out = values.clone();
    if names.is_empty() || names.len() > MAX_CAST {
        return out;
    }
    for f in fields.iter().filter(|f| f.kind == FieldKind::Characters) {
        out.entry(f.key()).or_insert_with(|| names.clone().into());
    }
    out
}

/// An update of a state that a person changed while it ran, without the
/// names that were only filled in again and that the person had taken out:
/// `was` has them and `mine` does not.
pub fn without_taken_out(
    fields: &[Field],
    mut theirs: Values,
    was: &Values,
    mine: &Values,
) -> Values {
    for f in fields.iter().filter(|f| f.kind == FieldKind::Characters) {
        let key = f.key();
        let listed = |set: &Values, who: &str| {
            let set = set.get(&key).and_then(Value::as_object);
            set.is_some_and(|set| has(set, who))
        };
        let Some(Value::Object(set)) = theirs.get_mut(&key) else {
            continue;
        };
        set.retain(|who, v| {
            let empty = v.as_object().is_some_and(Map::is_empty);
            !(empty && listed(was, who) && !listed(mine, who))
        });
        if set.is_empty() {
            theirs.shift_remove(&key);
        }
    }
    theirs
}

/// Whether a set of characters has this one.
fn has(set: &Values, who: &str) -> bool {
    set.keys().any(|k| same(k, who))
}

/// One tracker in a request: its name, its fields and the state so far.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub name: &'a str,
    pub fields: &'a [Field],
    pub values: &'a Values,
}

/// Our own wording; prompt text, so it is not translated.
const PROMPT: &str = "Above is the newest part of a story. Notes are kept about it, and they \
have to match the story as it stands after the last message. Work out what these messages \
change in the notes. Use only what the messages say or clearly show, and leave alone what they \
do not touch.";

const FORM: &str = "Answer with one JSON object and nothing else. It holds only what has to \
change, under the names above: the name of the notes, then the name of the entry. Write a \
changed list in full. Use null to empty an entry, or to drop a character who no longer matters. \
If nothing has to change, answer {}.";

/// The instructions that go after the messages.
pub fn request(trackers: &[Asked]) -> String {
    let mut out = format!("{PROMPT}\n");
    let mut now = Map::new();
    for t in trackers {
        out.push_str(&format!("\nNotes {:?}, with these entries:\n", t.name));
        for f in t.fields {
            out.push_str(&format!("- {:?}: {}\n", f.name, f.takes()));
        }
        now.insert(t.name.into(), by_name(t.fields, t.values).into());
    }
    let now = serde_json::to_string_pretty(&now).unwrap_or_default();
    out.push_str(&format!("\nThe notes so far:\n{now}\n\n{FORM}"));
    out
}

/// A state with the names of its fields, null where a field is empty.
pub fn by_name(fields: &[Field], values: &Values) -> Map<String, Value> {
    fields
        .iter()
        .map(|f| {
            let v = match values.get(&f.key()) {
                Some(Value::Object(o)) => o
                    .iter()
                    .filter_map(|(who, v)| {
                        Some((who.clone(), by_name(&f.fields, v.as_object()?).into()))
                    })
                    .collect::<Map<_, _>>()
                    .into(),
                Some(v) => v.clone(),
                None => Value::Null,
            };
            (f.name.clone(), v)
        })
        .collect()
}

/// Reads a state written by [`by_name`]. What does not fit is left out, value
/// by value. As in [`fit`], a number outside the range stays.
pub fn from_names(fields: &[Field], named: &Map<String, Value>) -> Values {
    fn one(key: &str, v: impl Into<Value>) -> Map<String, Value> {
        [(key.to_string(), v.into())].into_iter().collect()
    }
    let fields = without_ranges(fields);
    let mut out = Values::new();
    let mut put = |changes: &Map<String, Value>| {
        let next = apply(&fields, &out, changes, By::Name);
        next.map(|next| out = next).is_ok()
    };
    for (key, v) in named {
        if put(&one(key, v.clone())) {
            continue;
        }
        // In smaller parts, so that one wrong value does not take the other
        // characters with it.
        for (who, v) in v.as_object().into_iter().flatten() {
            if put(&one(key, one(who, v.clone()))) {
                continue;
            }
            let Some(values) = v.as_object() else {
                continue;
            };
            put(&one(key, one(who, Map::new())));
            for (name, v) in values {
                put(&one(key, one(who, one(name, v.clone()))));
            }
        }
    }
    out
}

fn without_ranges(fields: &[Field]) -> Vec<Field> {
    let open = |f: &Field| Field {
        min: None,
        max: None,
        fields: without_ranges(&f.fields),
        ..f.clone()
    };
    fields.iter().map(open).collect()
}

/// The characters a model put right under the tracker instead of under its
/// one field for them. With two such fields nobody knows which it meant.
fn misplaced<'a>(t: &Asked<'a>, changes: &Values) -> Option<(&'a Field, Values)> {
    let mut sets = t.fields.iter().filter(|f| f.kind == FieldKind::Characters);
    let (Some(set), None) = (sets.next(), sets.next()) else {
        return None;
    };
    let there = t.values.get(&set.key()).and_then(Value::as_object);
    let found: Values = changes
        .iter()
        .filter(|(who, v)| {
            let listed = there.is_some_and(|set| has(set, who));
            // Such as "Character": the field itself, not somebody new.
            let field_name = singular(who) == singular(&set.name);
            (listed || !field_name)
                && field(t.fields, who, By::Name).is_none()
                && match v {
                    Value::Object(o) => known(&set.fields, o, By::Name) || (listed && o.is_empty()),
                    Value::Null => listed,
                    _ => false,
                }
        })
        .map(|(who, v)| (who.clone(), v.clone()))
        .collect();
    (!found.is_empty()).then_some((set, found))
}

fn singular(name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_suffix('s').map(str::to_string).unwrap_or(name)
}

/// The changes with every character under the field for characters.
fn in_place(t: &Asked, mut changes: Values) -> Values {
    let Some((set, found)) = misplaced(t, &changes) else {
        return changes;
    };
    changes.retain(|k, _| !found.contains_key(k));
    let key = changes.keys().find(|k| same(k, &set.name)).cloned();
    match key.and_then(|k| changes.get_mut(&k)) {
        Some(Value::Object(o)) => {
            for (who, v) in found {
                let k = o.keys().find(|k| same(k, &who)).cloned();
                match (k.and_then(|k| o.get_mut(&k)), v) {
                    (Some(Value::Object(there)), Value::Object(more)) => there.extend(more),
                    (Some(there), v) => *there = v,
                    (None, v) => {
                        o.insert(who, v);
                    }
                }
            }
        }
        // It cannot be empty and have somebody in it.
        Some(v @ Value::Null) => *v = found.into(),
        // Something else is wrong with it, which the caller will say.
        Some(_) => {}
        None => {
            changes.insert(set.name.clone(), found.into());
        }
    }
    changes
}

/// Reads an answer to [`request`]: the new state of each tracker, in order,
/// or why its part of the answer does not fit.
///
/// `cut` says that the answer stopped at the token limit. What is left of
/// an object may then be an inner part of it, so it has to name the tracker.
pub fn read(output: &str, trackers: &[Asked], cut: bool) -> Vec<Result<Values, String>> {
    let mut changes: Vec<Map<String, Value>> = vec![Map::new(); trackers.len()];
    let mut readable = false;
    let mut answered = vec![false; trackers.len()];
    let mut wrong: Option<usize> = None;
    loose_json::objects(output, |v| {
        let Some(o) = v.as_object() else { return true };
        let mut named = o.is_empty() && !cut;
        for (key, v) in o {
            let Some(i) = trackers.iter().position(|t| same(t.name, key)) else {
                continue;
            };
            named = true;
            answered[i] = true;
            match v {
                Value::Object(o) => changes[i].extend(o.clone()),
                Value::Null => {}
                _ => wrong = Some(i),
            }
        }
        // With one tracker, models leave out its name. A character then has
        // to be one it knows: any other name may be meant for the tracker.
        if let ([t], false, false) = (trackers, named, cut)
            && (known(t.fields, o, By::Name)
                || misplaced(t, o).is_some_and(|(set, found)| {
                    let there = t.values.get(&set.key()).and_then(Value::as_object);
                    there.is_some_and(|there| found.keys().any(|who| has(there, who)))
                }))
        {
            changes[0].extend(o.clone());
            named = true;
        }
        readable |= named;
        true
    });
    trackers
        .iter()
        .zip(changes)
        .enumerate()
        .map(|(i, (t, c))| {
            // The part about it may be what is missing.
            if !readable || (cut && !answered[i]) {
                return Err(if cut {
                    "The answer stopped at its token limit. Raise the limit for tracker updates."
                        .into()
                } else {
                    "The answer is not in the form that was asked for.".into()
                });
            }
            if wrong == Some(i) {
                return Err("The answer has no entries for it.".into());
            }
            apply(t.fields, t.values, &in_place(t, c), By::Name)
        })
        .collect()
}

/// The state as a prompt has it, or `None` when it is empty.
pub fn text(name: &str, fields: &[Field], values: &Values) -> Option<String> {
    let mut out = format!("{name}:");
    let mut any = false;
    for f in fields {
        match values.get(&f.key()) {
            Some(Value::Object(o)) => {
                for (who, v) in o {
                    let Some(v) = v.as_object() else { continue };
                    let each: Vec<String> = f
                        .fields
                        .iter()
                        .filter_map(|s| Some(format!("{}: {}", s.name, plain(v.get(&s.key())?)?)))
                        .collect();
                    if !each.is_empty() {
                        out.push_str(&format!("\n- {who}: {}", each.join("; ")));
                        any = true;
                    }
                }
            }
            Some(v) => {
                if let Some(v) = plain(v) {
                    out.push_str(&format!("\n- {}: {v}", f.name));
                    any = true;
                }
            }
            None => {}
        }
    }
    any.then_some(out)
}

fn plain(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(one_line(s)),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(items) => Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

/// A tracker to start from. It has no ids until somebody makes it theirs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "TrackerTemplate"))]
pub struct Template {
    /// Never changes, unlike the name.
    pub key: String,
    pub name: String,
    pub fields: Vec<Field>,
}

/// The trackers RustyTavern comes with.
pub fn templates() -> Vec<Template> {
    use FieldKind::{Characters, List, Number, Text};
    let template = |key: &str, name: &str, fields: Vec<Field>| Template {
        key: key.into(),
        name: name.into(),
        fields,
    };
    let each = |fields: Vec<Field>| {
        vec![Field {
            fields,
            ..Field::new("Characters", Characters)
        }]
    };
    let percent = |name: &str| Field {
        min: Some(0.0),
        max: Some(100.0),
        ..Field::new(name, Number)
    };
    vec![
        template(
            "scene",
            "Scene",
            vec![
                Field::new("Place", Text),
                Field::new("Time", Text),
                Field::new("Weather", Text),
                Field::new("Present", List),
                Field::new("Going on", Text),
            ],
        ),
        template(
            "outfit",
            "Outfit",
            each(vec![
                Field::new("Wears", Text),
                Field::new("State of clothes", Text),
            ]),
        ),
        template(
            "stats",
            "Stats",
            each(vec![
                percent("Health"),
                percent("Energy"),
                Field::new("Mood", Text),
                Field::new("Conditions", List),
            ]),
        ),
        template(
            "inventory",
            "Inventory",
            each(vec![Field::new("Money", Text), Field::new("Carries", List)]),
        ),
        template(
            "quests",
            "Quests",
            vec![
                Field::new("Current goal", Text),
                Field::new("Open", List),
                Field::new("Done", List),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn made(key: &str) -> Vec<Field> {
        let t = templates().into_iter().find(|t| t.key == key).unwrap();
        define(t.fields, &[], &mut 0).unwrap()
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// One tracker's part of an answer.
    fn answer(fields: &[Field], base: Value, output: &str) -> Result<Value, String> {
        let values = map(base);
        let asked = Asked {
            name: "Notes",
            fields,
            values: &values,
        };
        read(output, &[asked], false).remove(0).map(Value::Object)
    }

    #[test]
    fn every_template_can_be_made_and_renaming_keeps_ids() {
        for t in templates() {
            let mut next = 0;
            let mut fields = define(t.fields, &[], &mut next).unwrap();
            let first = fields.clone();
            fields[0].name = "Other name".into();
            fields.push(Field::new("One more", FieldKind::Text));
            let again = define(fields, &first, &mut next).unwrap();
            assert_eq!(again[0].id, first[0].id);
            assert_eq!(again[0].fields, first[0].fields);
            assert_eq!(again.last().unwrap().id, next, "never used before");
        }
    }

    #[test]
    fn a_field_of_another_kind_gets_a_new_id() {
        let old = made("scene");
        let mut fields = old.clone();
        fields[0].kind = FieldKind::List;
        // An id from somewhere else is not taken over either.
        fields[1].id = 77;
        let mut next = 5;
        let new = define(fields, &old, &mut next).unwrap();
        assert_eq!((new[0].id, new[1].id, new[2].id), (6, 7, old[2].id));
    }

    #[test]
    fn wrong_fields_say_why() {
        let number = |min, max| Field {
            min,
            max,
            ..Field::new("N", FieldKind::Number)
        };
        let inside = |fields| Field {
            fields,
            ..Field::new("C", FieldKind::Characters)
        };
        for (fields, says) in [
            (vec![], "needs a field"),
            (vec![Field::new(" ", FieldKind::Text)], "name is missing"),
            (
                vec![
                    Field::new("Mood", FieldKind::Text),
                    Field::new(" mood", FieldKind::Text),
                ],
                "Two fields",
            ),
            (vec![number(Some(2.0), Some(1.0))], "range"),
            (vec![number(Some(f64::NAN), None)], "range"),
            (vec![inside(vec![])], "each"),
            (
                vec![inside(vec![inside(vec![Field::new("x", FieldKind::Text)])])],
                "itself",
            ),
            (vec![Field::new("x", FieldKind::Text); 21], "at most 20"),
        ] {
            let e = define(fields, &[], &mut 0).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
    }

    #[test]
    fn a_range_reads_back_from_json() {
        let fields = made("stats");
        let text = serde_json::to_string(&fields).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Field>>(&text).unwrap(), fields);
        let value = serde_json::to_value(&fields).unwrap();
        assert_eq!(serde_json::from_value::<Vec<Field>>(value).unwrap(), fields);
    }

    #[test]
    fn an_answer_changes_only_what_it_names() {
        let scene = made("scene");
        let base = json!({"1": "docks", "2": "night", "4": ["Mira"]});
        let got = answer(
            &scene,
            base.clone(),
            r#"Sure: {"Notes": {"place": "tavern", "Time": null, "Remark": 1}}"#,
        );
        assert_eq!(got, Ok(json!({"1": "tavern", "4": ["Mira"]})));
        // Without the name of the only tracker.
        let got = answer(&scene, base.clone(), r#"{"Present": "Ash"}"#);
        assert_eq!(got, Ok(json!({"1": "docks", "2": "night", "4": ["Ash"]})));
        assert_eq!(answer(&scene, base.clone(), "{}"), Ok(base));
    }

    #[test]
    fn characters_change_one_by_one() {
        let stats = made("stats");
        // Ids: 1 to 4 are the fields for each, 5 is the set.
        let base = json!({"5": {"Mira": {"1": 80, "3": "calm"}, "Ash": {"1": 10}}});
        let got = answer(
            &stats,
            base,
            r#"{"Notes": {"Characters": {"mira": {"Health": "75"}, "Ash": null, "Bo": {"Mood": "new"}}}}"#,
        );
        assert_eq!(
            got,
            Ok(json!({"5": {"Mira": {"1": 75, "3": "calm"}, "Bo": {"3": "new"}}}))
        );
    }

    #[test]
    fn a_field_for_characters_starts_with_the_names_of_the_cast() {
        let cast = ["Mira", " mira ", "", "Sam"].map(String::from);
        let stats = made("stats");
        let start = with_cast(&stats, &Values::new(), &cast);
        assert_eq!(
            Value::from(start.clone()),
            json!({"5": {"Mira": {}, "Sam": {}}})
        );
        assert_eq!(text("Stats", &stats, &start), None, "nothing to tell yet");
        // Somebody chose who is in it.
        let chosen = map(json!({"5": {"Ash": {"1": 10}}}));
        assert_eq!(with_cast(&stats, &chosen, &cast), chosen);
        assert_eq!(
            with_cast(&made("scene"), &Values::new(), &cast),
            Values::new()
        );
        // A long name cannot be stored.
        let long = ["x".repeat(MAX_NAME + 1), "Mira".into()];
        let start = with_cast(&stats, &Values::new(), &long);
        assert_eq!(Value::from(start), json!({"5": {"Mira": {}}}));
        // A crowd would leave no room for anybody the model adds.
        let crowd = |n: usize| (0..n).map(|n| format!("N{n}")).collect::<Vec<_>>();
        let start = |n| with_cast(&stats, &Values::new(), &crowd(n));
        assert_eq!(start(MAX_CAST)["5"].as_object().unwrap().len(), MAX_CAST);
        assert_eq!(start(MAX_CAST + 1), Values::new());
    }

    #[test]
    fn characters_right_under_the_tracker_are_read() {
        let stats = made("stats");
        let base = json!({"5": {"Mira": {"1": 80}, "Sam": {}}});
        for (output, want) in [
            (
                r#"{"Notes": {"mira": {"Mood": "calm"}, "Bo": {"Health": 5}, "Remark": "x"}}"#,
                json!({"5": {"Mira": {"1": 80, "3": "calm"}, "Sam": {}, "Bo": {"1": 5}}}),
            ),
            (
                r#"{"Notes": {"Sam": null}}"#,
                json!({"5": {"Mira": {"1": 80}}}),
            ),
            (r#"{"Notes": {"Sam": {}}}"#, base.clone()),
            // One of each.
            (
                r#"{"Notes": {"Characters": {"Mira": {"Health": 70}}, "Sam": {"Health": 9}}}"#,
                json!({"5": {"Mira": {"1": 70}, "Sam": {"1": 9}}}),
            ),
            // The same one in both places.
            (
                r#"{"Notes": {"Characters": {"Mira": {"Health": 70}}, "Mira": {"Mood": "angry"}}}"#,
                json!({"5": {"Mira": {"1": 70, "3": "angry"}, "Sam": {}}}),
            ),
            (
                r#"{"Notes": {"Characters": null, "Mira": {"Health": 70}}}"#,
                json!({"5": {"Mira": {"1": 70}, "Sam": {}}}),
            ),
            // Without the name of the only tracker.
            (
                r#"{"Mira": {"Mood": "calm"}}"#,
                json!({"5": {"Mira": {"1": 80, "3": "calm"}, "Sam": {}}}),
            ),
        ] {
            assert_eq!(answer(&stats, base.clone(), output), Ok(want), "{output}");
        }
        for output in [
            r#"{"Notes": {"Bo": {"Colour": "red"}}}"#,
            r#"{"Notes": {"Bo": null}}"#,
            r#"{"Notes": {"Health": 5}}"#,
            // The field with its name not quite right.
            r#"{"Notes": {"character": {"Health": 5}}}"#,
            // Nobody knows whether this is a character.
            r#"{"Other": {"Mood": "calm"}}"#,
        ] {
            assert!(answer(&stats, base.clone(), output).is_err(), "{output}");
        }
    }

    #[test]
    fn a_character_is_not_guessed_between_two_fields_for_them() {
        let each = |name: &str| Field {
            fields: vec![Field::new("Mood", FieldKind::Text)],
            ..Field::new(name, FieldKind::Characters)
        };
        let fields = define(vec![each("Friends"), each("Foes")], &[], &mut 0).unwrap();
        let output = r#"{"Notes": {"Mira": {"Mood": "calm"}}}"#;
        assert!(answer(&fields, json!({}), output).is_err());
    }

    #[test]
    fn an_answer_that_does_not_fit_says_why() {
        let stats = made("stats");
        let scene = made("scene");
        for (fields, output, says) in [
            (&scene, "I cannot do that.", "form"),
            (
                &scene,
                r#"{"Notes": {"Colour": "red"}}"#,
                "none of the fields",
            ),
            (&scene, r#"{"Other": {"Place": "x"}}"#, "form"),
            (&scene, r#"{"Notes": "all good"}"#, "no entries"),
            (&scene, r#"{"Notes": {"Place": ["a"]}}"#, "takes text"),
            (&scene, r#"{"Notes": {"Present": {"a": 1}}}"#, "list"),
            (
                &stats,
                r#"{"Notes": {"Characters": {"Mira": {"Health": 150}}}}"#,
                "Mira: \"Health\" takes a number from 0 to 100, but got 150.",
            ),
            (
                &stats,
                r#"{"Notes": {"Characters": {"Mira": {"Health": "fine"}}}}"#,
                "but got \"fine\"",
            ),
            (
                &stats,
                r#"{"Notes": {"Characters": {"Mira": 5}}}"#,
                "object for Mira",
            ),
            (
                &stats,
                r#"{"Notes": {"Characters": ["Mira"]}}"#,
                "per character",
            ),
        ] {
            let e = answer(fields, json!({}), output).unwrap_err();
            assert!(e.contains(says), "{output}: {e}");
        }
        let long = format!(r#"{{"Notes": {{"Place": "{}"}}}}"#, "x".repeat(1001));
        assert!(answer(&scene, json!({}), &long).is_err());
    }

    #[test]
    fn one_answer_for_two_trackers_is_read_apart() {
        let (scene, stats, none) = (made("scene"), made("stats"), Values::new());
        let asked = [("Scene", &scene), ("Stats", &stats)].map(|(name, fields)| Asked {
            name,
            fields,
            values: &none,
        });
        let got = read(
            r#"{"Scene": {"Place": "docks"}, "Stats": {"Characters": {"Mira": {"Health": -4}}}}"#,
            &asked,
            false,
        );
        assert_eq!(got[0], Ok(map(json!({"1": "docks"}))));
        assert!(got[1].is_err());
        // Each in an object of its own, and one that does not change.
        let got = read(
            r#"{"Scene": {"Place": "docks"}}{"Stats": {}}"#,
            &asked,
            false,
        );
        assert_eq!(got, [Ok(map(json!({"1": "docks"}))), Ok(Values::new())]);
    }

    #[test]
    fn an_answer_cut_off_inside_is_not_taken_for_a_whole_one() {
        let fields = define(
            vec![
                Field::new("Mood", FieldKind::Text),
                Field {
                    fields: vec![Field::new("Mood", FieldKind::Text)],
                    ..Field::new("Characters", FieldKind::Characters)
                },
            ],
            &[],
            &mut 0,
        )
        .unwrap();
        let values = Values::new();
        let asked = [Asked {
            name: "Notes",
            fields: &fields,
            values: &values,
        }];
        // Mira's mood, not the scene's.
        let output = r#"{"Notes": {"Characters": {"Mira": {"Mood": "sad"}, "As"#;
        let e = read(output, &asked, true).remove(0).unwrap_err();
        assert!(e.contains("token limit"), "{e}");
        // Whole, with a remark after it that was cut.
        let got = read(r#"{"Notes": {"Mood": "tense"}} I chose"#, &asked, true).remove(0);
        assert_eq!(got, Ok(map(json!({"1": "tense"}))));
    }

    #[test]
    fn a_persons_changes_go_by_id_and_have_to_fit() {
        let scene = made("scene");
        let base = map(json!({"1": "docks", "2": "night"}));
        let to = |v: Value| edit(&scene, &base, &map(v)).map(Value::Object);
        assert_eq!(
            to(json!({"1": null, "4": ["Ash", " "]})),
            Ok(json!({"2": "night", "4": ["Ash"]}))
        );
        assert!(to(json!({"1": "x", "99": "y"})).is_err());
        assert!(to(json!({"4": 5})).is_err());
    }

    #[test]
    fn a_persons_change_wins_over_the_update_it_did_not_see() {
        let base =
            map(json!({"1": "a", "2": "b", "5": {"Mira": {"1": 80, "3": "calm"}, "Bo": {"1": 1}}}));
        let mine = map(json!({"1": "mine", "2": "b", "5": {"Mira": {"1": 50, "3": "calm"}}}));
        let theirs = map(json!({"1": "theirs", "2": "new", "4": ["x"],
            "5": {"Mira": {"1": 70, "3": "angry"}, "Bo": {"1": 1}, "Cy": {}}}));
        assert_eq!(
            Value::from(merge(&base, &mine, &theirs).unwrap()),
            json!({"1": "mine", "2": "new", "4": ["x"],
                "5": {"Mira": {"1": 50, "3": "angry"}, "Cy": {}}})
        );
        // An emptied field stays empty.
        let mine = map(json!({"2": "b"}));
        let theirs = map(json!({"1": "theirs", "2": "b"}));
        let base = map(json!({"1": "a", "2": "b"}));
        assert_eq!(
            Value::from(merge(&base, &mine, &theirs).unwrap()),
            json!({"2": "b"})
        );
    }

    #[test]
    fn a_state_from_older_fields_keeps_what_fits() {
        let scene = made("scene");
        let old = map(json!({"1": "docks", "2": ["not text"], "99": "gone"}));
        assert_eq!(Value::from(fit(&scene, &old)), json!({"1": "docks"}));
    }

    #[test]
    fn the_request_and_the_prompt_use_names() {
        let stats = made("stats");
        let values = map(json!({"5": {"Mira": {"1": 80, "4": ["wet", "cold"]}, "Ash": {}}}));
        let r = request(&[Asked {
            name: "Stats",
            fields: &stats,
            values: &values,
        }]);
        assert!(r.contains("\"Health\" (a number from 0 to 100)"), "{r}");
        assert!(r.contains("\"Health\": 80"), "{r}");
        assert_eq!(
            text("Stats", &stats, &values).unwrap(),
            "Stats:\n- Mira: Health: 80; Conditions: wet, cold"
        );
        assert_eq!(text("Stats", &stats, &Values::new()), None);
        // By name and back.
        let named = by_name(&stats, &values);
        assert_eq!(from_names(&stats, &named), values);
    }

    #[test]
    fn a_stored_state_keeps_numbers_outside_a_narrowed_range() {
        let mut stats = made("stats");
        let values = map(json!({"5": {"Mira": {"1": 90}, "Bo": {"1": 5}}}));
        stats[0].fields[0].max = Some(50.0);
        let named = by_name(&stats, &values);
        assert_eq!(from_names(&stats, &named), values);
        // A new answer still has to be in the range.
        let out = r#"{"Stats": {"Characters": {"Mira": {"Health": 90}}}}"#;
        let asked = Asked {
            name: "Stats",
            fields: &stats,
            values: &values,
        };
        let read = read(out, &[asked], false).remove(0);
        assert!(read.unwrap_err().contains("from 0 to 50"));
    }

    #[test]
    fn a_stored_state_loses_only_the_value_that_does_not_fit() {
        let stats = made("stats");
        let named = map(json!({"Characters": {
            "Mira": {"Health": "fine", "Conditions": ["wet"]},
            "Bo": {"Health": 5},
            "Ash": {"Health": "odd"},
            "Cy": "not values",
        }}));
        assert_eq!(
            Value::from(from_names(&stats, &named)),
            json!({"5": {"Mira": {"4": ["wet"]}, "Bo": {"1": 5}, "Ash": {}}})
        );
    }
}
