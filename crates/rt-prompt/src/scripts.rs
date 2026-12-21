// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regex scripts (PRM-07): find and replace rules that run on what the
//! user sends, on what the model writes, or only on the prompt.
//!
//! Where a script runs decides whether it changes stored text:
//!
//! - `on_input` without `prompt_only`: the user's message is changed before
//!   it is saved. The stored message is the replaced text.
//! - `on_output` without `prompt_only`: the model's reply is changed when
//!   the reply ends, before the final text is saved.
//! - `prompt_only`: stored messages are never changed. The script runs on
//!   the copy of the history that goes into the prompt, on user turns when
//!   `on_input` is set and on character turns when `on_output` is set.
//!
//! Scripts run in order: every global script by `order`, then every script
//! of the character by `order`. Matching uses the `regex` crate, which has
//! no backtracking, so a pattern cannot take exponential time; on top of
//! that each script has a [`Budget`] and a script that runs past it is
//! skipped and reported, leaving the text as the previous script left it.
//!
//! Patterns use JavaScript syntax as far as the `regex` crate shares it.
//! Look-around and back-references are refused when the script is saved.

use std::time::{Duration, Instant};

use regex::{Captures, Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Settings keys of regex scripts start with this.
pub const KEY_PREFIX: &str = "regex_script.";

/// Longest pattern accepted.
pub const MAX_PATTERN_CHARS: usize = 10_000;

/// Largest compiled pattern, so one script cannot take a lot of memory.
const COMPILED_LIMIT: usize = 1 << 20;

/// One script as stored under `regex_script.<id>` in the `user` or
/// `character:<id>` scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Script {
    #[serde(default)]
    pub name: String,
    pub pattern: String,
    /// JavaScript style flags: `g` replaces every match instead of the
    /// first, `i` ignores case, `m` makes `^` and `$` match at line ends,
    /// `s` lets `.` match a newline. `u` is accepted and changes nothing.
    #[serde(default)]
    pub flags: String,
    #[serde(default)]
    pub replacement: String,
    /// Strings removed from the match before it goes into the replacement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trim: Vec<String>,
    /// Runs on what the user sends.
    #[serde(default)]
    pub on_input: bool,
    /// Runs on what the model writes.
    #[serde(default)]
    pub on_output: bool,
    /// Changes only what is sent to the model, never stored text.
    #[serde(default)]
    pub prompt_only: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Position among the scripts of its scope, lowest first.
    #[serde(default)]
    pub order: i64,
    /// `st` for a script imported from SillyTavern settings, `card` for one
    /// that came with a character card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// SillyTavern fields with no equivalent here. Kept for export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub st: Option<Value>,
}

fn yes() -> bool {
    true
}

impl Script {
    /// The scripts that run on this target at this stage.
    pub fn runs(&self, target: Target, stage: Stage) -> bool {
        let on = match target {
            Target::Input => self.on_input,
            Target::Output => self.on_output,
        };
        self.enabled && on && self.prompt_only == (stage == Stage::Prompt)
    }

    /// Checks the pattern and flags, the same check a save runs.
    pub fn check(&self) -> Result<(), String> {
        compile(&self.pattern, &self.flags).map(|_| ())
    }
}

/// Whose text a script runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The user's messages.
    Input,
    /// The model's messages.
    Output,
}

/// When a script runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Before text is saved: changes stored messages.
    Stored,
    /// While the prompt is built: changes only what is sent.
    Prompt,
}

/// A pattern with its flags, ready to run.
#[derive(Debug, Clone)]
pub struct Compiled {
    re: Regex,
    global: bool,
}

/// Compiles a pattern with JavaScript style flags. The error says what is
/// wrong in one line, for the save form.
pub fn compile(pattern: &str, flags: &str) -> Result<Compiled, String> {
    if pattern.is_empty() {
        return Err("The pattern is empty.".into());
    }
    if pattern.chars().count() > MAX_PATTERN_CHARS {
        return Err(format!(
            "The pattern is longer than {MAX_PATTERN_CHARS} characters."
        ));
    }
    let mut b = RegexBuilder::new(pattern);
    b.size_limit(COMPILED_LIMIT).dfa_size_limit(COMPILED_LIMIT);
    let mut global = false;
    for f in flags.chars() {
        match f {
            'g' => global = true,
            'i' => {
                b.case_insensitive(true);
            }
            'm' => {
                b.multi_line(true);
            }
            's' => {
                b.dot_matches_new_line(true);
            }
            'u' => {}
            other => {
                return Err(format!("The flag {other:?} is not one of g, i, m, s or u."));
            }
        }
    }
    let re = b.build().map_err(|e| pattern_error(&e))?;
    Ok(Compiled { re, global })
}

/// The `regex` crate explains errors over several lines with a caret under
/// the pattern; the form wants the reason.
fn pattern_error(e: &regex::Error) -> String {
    match e {
        regex::Error::CompiledTooBig(_) => {
            "The pattern is too large. Make it shorter or less repetitive.".into()
        }
        regex::Error::Syntax(s) => {
            let reason = s
                .lines()
                .rev()
                .find_map(|l| l.trim().strip_prefix("error: "))
                .unwrap_or(s.lines().last().unwrap_or("syntax error"));
            format!("The pattern is not valid: {reason}.")
        }
        _ => format!("The pattern is not valid: {e}."),
    }
}

/// How much one script may do before it is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Longest text a script runs on, in bytes.
    pub max_text: usize,
    /// Most matches replaced.
    pub max_matches: usize,
    /// Longest result, in bytes.
    pub max_output: usize,
    /// Time one script may take.
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            max_text: 4 << 20,
            max_matches: 100_000,
            max_output: 8 << 20,
            time: Duration::from_millis(250),
        }
    }
}

/// Why a script was stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// The settings key of the script.
    pub key: String,
    pub name: String,
    pub reason: String,
}

/// Runs one compiled script on `text`. `Err` carries the reason it was
/// stopped; the text is then left as it was.
pub fn replace(
    c: &Compiled,
    replacement: &str,
    trim: &[String],
    text: &str,
    budget: &Budget,
) -> Result<String, String> {
    if text.len() > budget.max_text {
        return Err(format!("the text is longer than {} bytes", budget.max_text));
    }
    let start = Instant::now();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut count = 0;
    for caps in c.re.captures_iter(text) {
        let m = caps.get(0).expect("group 0 always matches");
        count += 1;
        if count > budget.max_matches {
            return Err(format!("it matched more than {} times", budget.max_matches));
        }
        if start.elapsed() > budget.time {
            return Err(format!(
                "it took longer than {} ms",
                budget.time.as_millis()
            ));
        }
        out.push_str(&text[last..m.start()]);
        expand(&caps, &c.re, replacement, trim, text, &mut out);
        last = m.end();
        if out.len() > budget.max_output {
            return Err(format!("the result grew past {} bytes", budget.max_output));
        }
        if !c.global {
            break;
        }
    }
    if start.elapsed() > budget.time {
        return Err(format!(
            "it took longer than {} ms",
            budget.time.as_millis()
        ));
    }
    out.push_str(&text[last..]);
    Ok(out)
}

fn trimmed(s: &str, trim: &[String]) -> String {
    let mut s = s.to_string();
    for t in trim.iter().filter(|t| !t.is_empty()) {
        s = s.replace(t.as_str(), "");
    }
    s
}

/// Writes the replacement for one match. Understands what a JavaScript
/// replacement string does: `$$`, `$&`, `` $` ``, `$'`, `$1` to `$99` and
/// `$<name>`, plus `{{match}}` for the whole match. A `$` that is none of
/// these stays as written.
fn expand(caps: &Captures, re: &Regex, rep: &str, trim: &[String], text: &str, out: &mut String) {
    let whole = caps.get(0).expect("group 0 always matches");
    let group = |i: usize| trimmed(caps.get(i).map_or("", |m| m.as_str()), trim);
    let bytes = rep.as_bytes();
    let mut i = 0;
    while i < rep.len() {
        let rest = &rep[i..];
        if rest.starts_with("{{match}}") {
            out.push_str(&group(0));
            i += "{{match}}".len();
            continue;
        }
        if bytes[i] != b'$' || i + 1 >= rep.len() {
            let ch = rest.chars().next().expect("not at the end");
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        match bytes[i + 1] {
            b'$' => {
                out.push('$');
                i += 2;
            }
            b'&' => {
                out.push_str(&group(0));
                i += 2;
            }
            b'`' => {
                out.push_str(&text[..whole.start()]);
                i += 2;
            }
            b'\'' => {
                out.push_str(&text[whole.end()..]);
                i += 2;
            }
            b'<' => match rest[2..].find('>') {
                Some(end) if re.capture_names().flatten().any(|n| n == &rest[2..2 + end]) => {
                    let name = &rest[2..2 + end];
                    out.push_str(&trimmed(caps.name(name).map_or("", |m| m.as_str()), trim));
                    i += 3 + end;
                }
                _ => {
                    out.push('$');
                    i += 1;
                }
            },
            d @ b'0'..=b'9' => {
                let groups = re.captures_len() - 1;
                let one = (d - b'0') as usize;
                let two = bytes
                    .get(i + 2)
                    .filter(|b| b.is_ascii_digit())
                    .map(|b| one * 10 + (b - b'0') as usize);
                match two {
                    Some(n) if (1..=groups).contains(&n) => {
                        out.push_str(&group(n));
                        i += 3;
                    }
                    _ if (1..=groups).contains(&one) => {
                        out.push_str(&group(one));
                        i += 2;
                    }
                    _ => {
                        out.push('$');
                        i += 1;
                    }
                }
            }
            _ => {
                out.push('$');
                i += 1;
            }
        }
    }
}

/// A script with the settings key it is stored under.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyed {
    pub key: String,
    pub script: Script,
}

/// Puts the global scripts first and the character's after, each by
/// `order` and then by key, so the order is the same on every run.
pub fn ordered(global: Vec<Keyed>, character: Vec<Keyed>) -> Vec<Keyed> {
    let sort = |mut v: Vec<Keyed>| {
        v.sort_by(|a, b| {
            a.script
                .order
                .cmp(&b.script.order)
                .then_with(|| a.key.cmp(&b.key))
        });
        v
    };
    let mut all = sort(global);
    all.extend(sort(character));
    all
}

/// Reads the scripts out of one settings scope. Values that are not
/// scripts are left out.
pub fn from_settings<'a>(entries: impl IntoIterator<Item = (&'a String, &'a Value)>) -> Vec<Keyed> {
    entries
        .into_iter()
        .filter(|(k, _)| k.starts_with(KEY_PREFIX))
        .filter_map(|(k, v)| {
            serde_json::from_value::<Script>(v.clone())
                .ok()
                .map(|script| Keyed {
                    key: k.clone(),
                    script,
                })
        })
        .collect()
}

/// What running a list of scripts did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    pub text: String,
    /// Keys of the scripts that changed the text.
    pub changed_by: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// Runs every script in `scripts` that applies to `target` at `stage`, in
/// the order given. A script whose pattern no longer compiles, or that runs
/// past the budget, is skipped and reported; the rest still run.
pub fn run(
    scripts: &[Keyed],
    target: Target,
    stage: Stage,
    text: &str,
    budget: &Budget,
) -> Outcome {
    let mut out = Outcome {
        text: text.to_string(),
        ..Outcome::default()
    };
    for k in scripts.iter().filter(|k| k.script.runs(target, stage)) {
        let s = &k.script;
        let result = compile(&s.pattern, &s.flags)
            .and_then(|c| replace(&c, &s.replacement, &s.trim, &out.text, budget));
        match result {
            Ok(t) => {
                if t != out.text {
                    out.changed_by.push(k.key.clone());
                    out.text = t;
                }
            }
            Err(reason) => out.skipped.push(Skipped {
                key: k.key.clone(),
                name: s.name.clone(),
                reason,
            }),
        }
    }
    out
}

/// A list of scripts compiled once, for running on many messages (the
/// prompt history).
pub struct Prepared {
    items: Vec<(Keyed, Compiled)>,
    pub skipped: Vec<Skipped>,
}

impl Prepared {
    pub fn new(scripts: &[Keyed], stage: Stage) -> Prepared {
        let mut items = Vec::new();
        let mut skipped = Vec::new();
        for k in scripts {
            let s = &k.script;
            if !(s.runs(Target::Input, stage) || s.runs(Target::Output, stage)) {
                continue;
            }
            match compile(&s.pattern, &s.flags) {
                Ok(c) => items.push((k.clone(), c)),
                Err(reason) => skipped.push(Skipped {
                    key: k.key.clone(),
                    name: s.name.clone(),
                    reason,
                }),
            }
        }
        Prepared { items, skipped }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Runs the scripts for `target` on one text. A script that hits the
    /// budget is reported once and not run again on later texts.
    pub fn apply(&mut self, target: Target, stage: Stage, text: &str, budget: &Budget) -> String {
        let mut cur = text.to_string();
        let mut failed = Vec::new();
        for (idx, (k, c)) in self.items.iter().enumerate() {
            if !k.script.runs(target, stage) {
                continue;
            }
            match replace(c, &k.script.replacement, &k.script.trim, &cur, budget) {
                Ok(t) => cur = t,
                Err(reason) => {
                    failed.push(idx);
                    self.skipped.push(Skipped {
                        key: k.key.clone(),
                        name: k.script.name.clone(),
                        reason,
                    });
                }
            }
        }
        for idx in failed.into_iter().rev() {
            self.items.remove(idx);
        }
        cur
    }
}

// ---- SillyTavern ----------------------------------------------------------

/// SillyTavern's placement numbers for user input and AI output.
const ST_USER_INPUT: i64 = 1;
const ST_AI_OUTPUT: i64 = 2;

/// The fields of a SillyTavern script that become fields here. Everything
/// else is kept under `st`.
const ST_MAPPED: &[&str] = &[
    "id",
    "scriptName",
    "findRegex",
    "replaceString",
    "trimStrings",
    "placement",
    "disabled",
    "promptOnly",
];

/// Splits `/pattern/flags` into its parts. A string without the slashes
/// is a pattern with no flags.
pub fn split_js(find: &str) -> (String, String) {
    if let Some(rest) = find.strip_prefix('/')
        && let Some(end) = rest.rfind('/')
    {
        let flags = &rest[end + 1..];
        if flags.chars().all(|c| c.is_ascii_alphabetic()) {
            return (rest[..end].to_string(), flags.to_string());
        }
    }
    (find.to_string(), String::new())
}

/// A SillyTavern regex script as it is stored in settings, exported to a
/// file, or embedded in a card. Returns the script and the id SillyTavern
/// gave it (empty when it has none). `order` is its position in the list.
///
/// A script that SillyTavern only applies to how a message looks, or only
/// to places other than user input and AI output, is imported with both
/// switches off, so it is kept but changes nothing until the user turns
/// one on.
pub fn from_st(v: &Value, order: i64, origin: &str) -> Result<(Script, String), String> {
    let o = v.as_object().ok_or("a regex script is a JSON object")?;
    let find = o
        .get("findRegex")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("it has no findRegex")?;
    let (pattern, flags) = split_js(find);
    let placement: Vec<i64> = o
        .get("placement")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    let display_only = o.get("markdownOnly").and_then(Value::as_bool) == Some(true);
    let st: Map<String, Value> = o
        .iter()
        .filter(|(k, _)| !ST_MAPPED.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let script = Script {
        name: o
            .get("scriptName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        pattern,
        flags,
        replacement: o
            .get("replaceString")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        trim: o
            .get("trimStrings")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        on_input: !display_only && placement.contains(&ST_USER_INPUT),
        on_output: !display_only && placement.contains(&ST_AI_OUTPUT),
        prompt_only: o.get("promptOnly").and_then(Value::as_bool) == Some(true),
        enabled: o.get("disabled").and_then(Value::as_bool) != Some(true),
        order,
        origin: Some(origin.to_string()),
        st: (!st.is_empty()).then_some(Value::Object(st)),
    };
    script.check().map_err(|e| {
        let name = if script.name.is_empty() {
            "a script"
        } else {
            &script.name
        };
        format!("{name}: {e}")
    })?;
    let id = o
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((script, id))
}

/// A settings key for an imported script: the same script imported twice
/// gets the same key, so a second import adds nothing.
pub fn key_for(id: &str, script: &Script) -> String {
    let base: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .map(|c| c.to_ascii_lowercase())
        .take(60)
        .collect();
    if !base.is_empty() {
        return format!("{KEY_PREFIX}{base}");
    }
    // No id: name the key after the content, which is stable.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in [
        &script.name,
        &script.pattern,
        &script.flags,
        &script.replacement,
    ]
    .iter()
    .flat_map(|s| s.bytes().chain([0]))
    {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{KEY_PREFIX}h{h:016x}")
}

/// The scripts embedded in a card's `extensions.regex_scripts`, with the
/// reasons for any left out.
pub fn from_card(fields: &Map<String, Value>) -> (Vec<Keyed>, Vec<String>) {
    let list = fields
        .get("extensions")
        .and_then(|e| e.get("regex_scripts"))
        .and_then(Value::as_array);
    from_st_list(list.map(Vec::as_slice).unwrap_or_default(), "card")
}

/// A list of SillyTavern scripts, in order.
pub fn from_st_list(list: &[Value], origin: &str) -> (Vec<Keyed>, Vec<String>) {
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for (i, v) in list.iter().enumerate() {
        match from_st(v, i as i64, origin) {
            Ok((script, id)) => {
                let key = key_for(&id, &script);
                if out.iter().any(|k: &Keyed| k.key == key) {
                    continue;
                }
                out.push(Keyed { key, script });
            }
            Err(e) => skipped.push(e),
        }
    }
    (out, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn script(pattern: &str, flags: &str, rep: &str) -> Script {
        Script {
            name: String::new(),
            pattern: pattern.into(),
            flags: flags.into(),
            replacement: rep.into(),
            trim: vec![],
            on_input: true,
            on_output: true,
            prompt_only: false,
            enabled: true,
            order: 0,
            origin: None,
            st: None,
        }
    }

    fn keyed(key: &str, s: Script) -> Keyed {
        Keyed {
            key: format!("{KEY_PREFIX}{key}"),
            script: s,
        }
    }

    fn sub(pattern: &str, flags: &str, rep: &str, text: &str) -> String {
        let c = compile(pattern, flags).unwrap();
        replace(&c, rep, &[], text, &Budget::default()).unwrap()
    }

    #[test]
    fn global_flag_replaces_every_match_else_the_first() {
        assert_eq!(sub("a", "g", "b", "aaa"), "bbb");
        assert_eq!(sub("a", "", "b", "aaa"), "baa");
    }

    #[test]
    fn flags_change_matching() {
        assert_eq!(sub("hello", "gi", "hi", "Hello HELLO"), "hi hi");
        assert_eq!(sub("^x", "gm", "y", "x\nx"), "y\ny");
        assert_eq!(sub("^x", "g", "y", "x\nx"), "y\nx");
        assert_eq!(sub("a.b", "g", "!", "a\nb"), "a\nb");
        assert_eq!(sub("a.b", "gs", "!", "a\nb"), "!");
        assert_eq!(sub("é", "gu", "e", "café"), "cafe");
    }

    #[test]
    fn replacement_tokens_follow_javascript() {
        assert_eq!(
            sub("(\\w+)@(\\w+)", "", "$2 at $1", "me@home"),
            "home at me"
        );
        assert_eq!(sub("b", "", "[$&]", "abc"), "a[b]c");
        assert_eq!(sub("b", "", "[{{match}}]", "abc"), "a[b]c");
        assert_eq!(sub("b", "", "$`|$'", "abc"), "aa|cc");
        assert_eq!(sub("b", "", "$$", "abc"), "a$c");
        assert_eq!(sub("(?<w>b)", "", "<$<w>>", "abc"), "a<b>c");
        // Not a group: kept as written.
        assert_eq!(sub("b", "", "$1 $<x> $z $", "abc"), "a$1 $<x> $z $c");
        // Two digits when that group exists, else one digit and a literal.
        let ten = "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)";
        assert_eq!(sub(ten, "", "$10", "abcdefghij"), "j");
        assert_eq!(sub("(a)", "", "$10", "a"), "a0");
    }

    #[test]
    fn trim_strings_leave_the_match() {
        let c = compile("\\*[^*]+\\*", "g").unwrap();
        let trim = vec!["*".to_string()];
        let out = replace(&c, "<i>{{match}}</i>", &trim, "a *b* c", &Budget::default()).unwrap();
        assert_eq!(out, "a <i>b</i> c");
    }

    #[test]
    fn invalid_patterns_are_refused_with_a_reason() {
        let e = compile("(", "").unwrap_err();
        assert!(e.starts_with("The pattern is not valid:"), "{e}");
        assert!(!e.contains('\n'), "{e}");
        let e = compile("a(?=b)", "").unwrap_err();
        assert!(e.contains("look-around"), "{e}");
        assert!(compile("", "").unwrap_err().contains("empty"));
        assert!(compile("a", "gy").unwrap_err().contains("'y'"));
        let huge = "a{1000}{1000}";
        assert!(compile(huge, "").unwrap_err().contains("too large"));
        assert!(script("(", "", "").check().is_err());
    }

    #[test]
    fn a_script_past_its_budget_is_skipped_and_reported() {
        let scripts = vec![
            keyed("a", script("x", "g", "y")),
            keyed("b", script("y", "g", "z")),
            keyed("c", script("z", "g", "w")),
        ];
        let tight = Budget {
            max_matches: 2,
            ..Budget::default()
        };
        // "c" hits the bound on three matches and is skipped; the text is
        // left as "b" made it.
        let out = run(&scripts, Target::Input, Stage::Stored, "xyz", &tight);
        assert_eq!(out.text, "zzz");
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(out.skipped[0].key, "regex_script.c");
        assert!(
            out.skipped[0].reason.contains("more than 2"),
            "{:?}",
            out.skipped
        );
        // "a" is skipped and the later scripts still run.
        let out = run(&scripts, Target::Input, Stage::Stored, "xxxy", &tight);
        assert_eq!(out.text, "xxxw");
        assert_eq!(out.skipped[0].key, "regex_script.a");

        let zero = Budget {
            time: Duration::ZERO,
            ..Budget::default()
        };
        // A zero time budget stops every script that has anything to do.
        let out = run(&scripts, Target::Input, Stage::Stored, "x", &zero);
        assert_eq!(out.text, "x");
        assert_eq!(out.skipped[0].key, "regex_script.a");
        assert!(out.skipped[0].reason.contains("ms"));

        let small = Budget {
            max_text: 3,
            ..Budget::default()
        };
        let out = run(&scripts, Target::Input, Stage::Stored, "xxxx", &small);
        assert_eq!(out.text, "xxxx");
        assert!(out.skipped[0].reason.contains("longer than 3 bytes"));

        let grow = Budget {
            max_output: 10,
            ..Budget::default()
        };
        let big = vec![keyed("big", script("x", "g", "0123456789"))];
        let out = run(&big, Target::Input, Stage::Stored, "xx", &grow);
        assert_eq!(out.text, "xx");
        assert!(out.skipped[0].reason.contains("grew past"));
    }

    #[test]
    fn a_pathological_pattern_runs_in_linear_time() {
        // Catastrophic for a backtracking engine; the regex crate has none.
        let c = compile("(a+)+$", "").unwrap();
        let text = format!("{}!", "a".repeat(50_000));
        let start = Instant::now();
        let out = replace(&c, "", &[], &text, &Budget::default()).unwrap();
        assert_eq!(out, text);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn where_a_script_runs() {
        let mut s = script("a", "", "b");
        s.on_output = false;
        assert!(s.runs(Target::Input, Stage::Stored));
        assert!(!s.runs(Target::Output, Stage::Stored));
        assert!(!s.runs(Target::Input, Stage::Prompt));
        s.prompt_only = true;
        assert!(!s.runs(Target::Input, Stage::Stored));
        assert!(s.runs(Target::Input, Stage::Prompt));
        s.enabled = false;
        assert!(!s.runs(Target::Input, Stage::Prompt));
    }

    #[test]
    fn order_is_global_then_character_each_by_order_then_key() {
        let mut g1 = keyed("g1", script("a", "", ""));
        g1.script.order = 2;
        let mut g2 = keyed("g2", script("a", "", ""));
        g2.script.order = 1;
        let g3 = keyed("g0", script("a", "", ""));
        let mut c1 = keyed("c1", script("a", "", ""));
        c1.script.order = -5;
        let keys: Vec<String> = ordered(vec![g1, g2, g3], vec![c1])
            .into_iter()
            .map(|k| k.key)
            .collect();
        assert_eq!(
            keys,
            [
                "regex_script.g0",
                "regex_script.g2",
                "regex_script.g1",
                "regex_script.c1"
            ]
        );
    }

    #[test]
    fn scripts_run_in_order_and_disabled_ones_are_left_out() {
        let mut off = keyed("2", script("b", "g", "X"));
        off.script.enabled = false;
        let scripts = vec![
            keyed("0", script("a", "g", "b")),
            off,
            keyed("1", script("b", "g", "c")),
        ];
        let out = run(
            &scripts,
            Target::Output,
            Stage::Stored,
            "ab",
            &Budget::default(),
        );
        assert_eq!(out.text, "cc");
        assert_eq!(out.changed_by, ["regex_script.0", "regex_script.1"]);
    }

    #[test]
    fn prepared_scripts_pick_by_target_and_drop_one_that_fails() {
        let mut user = keyed("u", script("me", "g", "you"));
        user.script.on_output = false;
        user.script.prompt_only = true;
        let mut model = keyed("m", script("x+", "g", "x"));
        model.script.on_input = false;
        model.script.prompt_only = true;
        let stored = keyed("s", script("me", "g", "STORED"));
        let mut p = Prepared::new(&[user, model, stored], Stage::Prompt);
        let b = Budget::default();
        assert_eq!(p.apply(Target::Input, Stage::Prompt, "me xx", &b), "you xx");
        assert_eq!(p.apply(Target::Output, Stage::Prompt, "me xx", &b), "me x");
        let tight = Budget {
            max_matches: 0,
            ..b
        };
        assert_eq!(p.apply(Target::Output, Stage::Prompt, "xx", &tight), "xx");
        assert_eq!(p.skipped.len(), 1);
        // Reported once, then left out.
        assert_eq!(p.apply(Target::Output, Stage::Prompt, "xx", &b), "xx");
        assert_eq!(p.skipped.len(), 1);
    }

    #[test]
    fn sillytavern_scripts_import() {
        let v = json!({
            "id": "1b3c-AA",
            "scriptName": "Strip OOC",
            "findRegex": "/\\(OOC:[^)]*\\)/gi",
            "replaceString": "",
            "trimStrings": ["", "x"],
            "placement": [1, 2],
            "disabled": true,
            "markdownOnly": false,
            "promptOnly": true,
            "runOnEdit": true,
            "substituteRegex": 0,
            "minDepth": null,
            "maxDepth": 3
        });
        let (s, id) = from_st(&v, 4, "st").unwrap();
        assert_eq!(id, "1b3c-AA");
        assert_eq!(s.name, "Strip OOC");
        assert_eq!(s.pattern, "\\(OOC:[^)]*\\)");
        assert_eq!(s.flags, "gi");
        assert_eq!(s.trim, ["x"]);
        assert!(s.on_input && s.on_output && s.prompt_only && !s.enabled);
        assert_eq!(s.order, 4);
        let st = s.st.unwrap();
        assert_eq!(st["runOnEdit"], json!(true));
        assert_eq!(st["maxDepth"], json!(3));
        assert!(st.get("findRegex").is_none());
        assert_eq!(
            key_for(&id, &from_st(&v, 0, "st").unwrap().0),
            "regex_script.1b3c-aa"
        );
    }

    #[test]
    fn display_only_and_other_places_import_switched_off() {
        let md = json!({"findRegex": "a", "placement": [2], "markdownOnly": true});
        let (s, _) = from_st(&md, 0, "st").unwrap();
        assert!(!s.on_input && !s.on_output);
        assert_eq!(s.st.unwrap()["markdownOnly"], json!(true));
        let wi = json!({"findRegex": "a", "placement": [5]});
        let (s, _) = from_st(&wi, 0, "st").unwrap();
        assert!(!s.on_input && !s.on_output);
        assert_eq!(s.pattern, "a");
        assert_eq!(s.flags, "");
    }

    #[test]
    fn bad_sillytavern_scripts_are_skipped_with_a_reason() {
        let list = vec![
            json!({"scriptName": "ok", "findRegex": "/a/g", "placement": [2]}),
            json!({"scriptName": "ok", "findRegex": "/a/g", "placement": [2]}),
            json!({"scriptName": "lookahead", "findRegex": "/a(?=b)/g"}),
            json!({"scriptName": "none"}),
            json!("text"),
        ];
        let (ok, skipped) = from_st_list(&list, "st");
        // The duplicate has the same content key and is left out.
        assert_eq!(ok.len(), 1);
        assert!(ok[0].key.starts_with("regex_script.h"));
        assert_eq!(skipped.len(), 3);
        assert!(skipped[0].starts_with("lookahead: The pattern is not valid"));
    }

    #[test]
    fn card_scripts_come_from_extensions() {
        let fields = json!({
            "name": "A",
            "extensions": {"regex_scripts": [
                {"id": "c1", "scriptName": "card", "findRegex": "/x/g", "placement": [2]}
            ]}
        });
        let (s, skipped) = from_card(fields.as_object().unwrap());
        assert!(skipped.is_empty());
        assert_eq!(s[0].key, "regex_script.c1");
        assert_eq!(s[0].script.origin.as_deref(), Some("card"));
        assert!(from_card(&Map::new()).0.is_empty());
    }

    #[test]
    fn split_js_keeps_slashes_inside_the_pattern() {
        assert_eq!(split_js("/a\\/b/g"), ("a\\/b".into(), "g".into()));
        assert_eq!(split_js("plain"), ("plain".into(), String::new()));
        assert_eq!(split_js("/a/b c"), ("/a/b c".into(), String::new()));
        assert_eq!(sub("a\\/b", "", "x", "a/b"), "x");
    }

    #[test]
    fn stored_values_round_trip() {
        let v = json!({"pattern": "a", "on_input": true});
        let s: Script = serde_json::from_value(v).unwrap();
        assert!(s.enabled && s.on_input && !s.on_output && !s.prompt_only);
        let entries = [
            (
                "regex_script.a".to_string(),
                serde_json::to_value(&s).unwrap(),
            ),
            ("other".to_string(), json!(1)),
            ("regex_script.bad".to_string(), json!("x")),
        ];
        let got = from_settings(entries.iter().map(|(k, v)| (k, v)));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].script, s);
    }
}
