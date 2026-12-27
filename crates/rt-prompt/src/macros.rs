// SPDX-License-Identifier: AGPL-3.0-or-later

//! Macros in cards, prompts and messages (PRM-03). Pure: the caller passes
//! the names, the clock, a random source and the variables, and gets back
//! the text plus any variable changes to save.
//!
//! Supported, names case-insensitive:
//! - `{{char}}`, `{{user}}`, and the older `<BOT>` and `<USER>`
//! - `{{random:a,b,c}}` or `{{random::a::b}}`: a fresh pick each time
//! - `{{pick::a::b}}`: a pick that stays the same for this text and chat
//! - `{{roll:2d6+1}}`, `{{roll:20}}` (one d20)
//! - `{{time}}`, `{{date}}`, `{{weekday}}`, `{{isotime}}`, `{{isodate}}`
//! - `{{getvar::x}}`, `{{setvar::x::v}}`, `{{addvar::x::n}}`,
//!   `{{incvar::x}}`, `{{decvar::x}}`, and the `globalvar` versions
//! - `{{newline}}`, `{{noop}}`, `{{// comment}}`
//! - `{{trim}}`: removes itself and the line breaks around it
//!
//! Macros nest: inner ones are filled in first. Unknown macros are left as
//! written, so text that merely looks like a macro survives.

use std::collections::BTreeMap;

/// Wall-clock time to show, already in the user's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Clock {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 0 is Monday.
    pub weekday: u32,
}

impl Clock {
    /// From Unix seconds plus an offset from UTC in minutes.
    pub fn from_unix(secs: i64, offset_minutes: i64) -> Clock {
        let t = secs + offset_minutes * 60;
        let days = t.div_euclid(86_400);
        let rem = t.rem_euclid(86_400);
        // Civil date from days since 1970-01-01 (proleptic Gregorian).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        Clock {
            year,
            month,
            day,
            hour: (rem / 3600) as u32,
            minute: (rem % 3600 / 60) as u32,
            // 1970-01-01 was a Thursday.
            weekday: (days + 3).rem_euclid(7) as u32,
        }
    }
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Everything macros can read or change.
pub struct Ctx<'a> {
    pub char_name: &'a str,
    pub user_name: &'a str,
    pub clock: Clock,
    /// Uniform in `[0, 1)`.
    pub random: &'a mut dyn FnMut() -> f64,
    /// Seed for `{{pick}}`, e.g. a hash of the chat id.
    pub pick_seed: u64,
    /// Chat variables.
    pub vars: BTreeMap<String, String>,
    pub globals: BTreeMap<String, String>,
    /// Set when a macro changed `vars` or `globals`.
    pub vars_changed: bool,
    pub globals_changed: bool,
}

impl<'a> Ctx<'a> {
    /// Names only; random picks fall back to the first option.
    pub fn names(
        char_name: &'a str,
        user_name: &'a str,
        random: &'a mut dyn FnMut() -> f64,
    ) -> Self {
        Ctx {
            char_name,
            user_name,
            clock: Clock::default(),
            random,
            pick_seed: 0,
            vars: BTreeMap::new(),
            globals: BTreeMap::new(),
            vars_changed: false,
            globals_changed: false,
        }
    }
}

/// The name macros only, for callers with no clock or variables.
pub fn apply(text: &str, char_name: &str, user_name: &str) -> String {
    let mut zero = || 0.0;
    expand(text, &mut Ctx::names(char_name, user_name, &mut zero))
}

/// Fills in every macro in `text`.
pub fn expand(text: &str, ctx: &mut Ctx<'_>) -> String {
    let text = legacy_names(text, ctx.char_name, ctx.user_name);
    if !text.contains("{{") {
        return text;
    }
    expand_braces(&text, ctx, 0)
}

const MAX_DEPTH: usize = 8;

fn expand_braces(text: &str, ctx: &mut Ctx<'_>, depth: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(len) = matching_close(after) else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner_raw = &after[..len];
        rest = &after[len + 2..];
        let inner = if depth < MAX_DEPTH && inner_raw.contains("{{") {
            expand_braces(inner_raw, ctx, depth + 1)
        } else {
            inner_raw.to_string()
        };
        // Not in `eval`: it reaches past itself into the text on both sides.
        if inner.trim().eq_ignore_ascii_case("trim") {
            out.truncate(out.trim_end_matches(['\r', '\n']).len());
            rest = rest.trim_start_matches(['\r', '\n']);
            continue;
        }
        match eval(&inner, ctx) {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str("{{");
                out.push_str(&inner);
                out.push_str("}}");
            }
        }
    }
    out.push_str(rest);
    out
}

/// Length of the macro body before its own `}}`, skipping nested pairs.
fn matching_close(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'{' && b[i + 1] == b'{' {
            depth += 1;
            i += 2;
        } else if b[i] == b'}' && b[i + 1] == b'}' {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

/// `<BOT>` and `<USER>`, case-insensitively.
fn legacy_names(text: &str, char_name: &str, user_name: &str) -> String {
    if !text.contains('<') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let head = rest.get(..6).unwrap_or(rest).to_ascii_lowercase();
        if head.starts_with("<bot>") {
            out.push_str(char_name);
            rest = &rest[5..];
        } else if head.starts_with("<user>") {
            out.push_str(user_name);
            rest = &rest[6..];
        } else {
            out.push('<');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Splits `name::a::b` or `name:a,b` into the name and its arguments.
fn split(inner: &str) -> (String, Vec<String>) {
    let trimmed = inner.trim();
    if let Some((name, args)) = trimmed.split_once("::") {
        return (
            name.trim().to_ascii_lowercase(),
            args.split("::").map(str::to_string).collect(),
        );
    }
    if let Some((name, args)) = trimmed.split_once(':') {
        let name = name.trim().to_ascii_lowercase();
        let args = if name == "random" || name == "pick" {
            args.split(',').map(|a| a.trim().to_string()).collect()
        } else {
            vec![args.trim().to_string()]
        };
        return (name, args);
    }
    (trimmed.to_ascii_lowercase(), Vec::new())
}

fn number(s: &str) -> String {
    let n: f64 = s.parse().unwrap_or(0.0);
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn eval(inner: &str, ctx: &mut Ctx<'_>) -> Option<String> {
    if inner.trim_start().starts_with("//") {
        return Some(String::new());
    }
    let (name, args) = split(inner);
    let c = ctx.clock;
    let arg = |i: usize| {
        args.get(i)
            .map(|a| a.trim().to_string())
            .unwrap_or_default()
    };
    Some(match name.as_str() {
        "char" => ctx.char_name.to_string(),
        "user" => ctx.user_name.to_string(),
        "newline" => "\n".into(),
        "noop" => String::new(),
        "time" => {
            let h12 = if c.hour.is_multiple_of(12) {
                12
            } else {
                c.hour % 12
            };
            format!(
                "{h12}:{:02} {}",
                c.minute,
                if c.hour < 12 { "AM" } else { "PM" }
            )
        }
        "isotime" => format!("{:02}:{:02}", c.hour, c.minute),
        "date" => format!(
            "{} {}, {}",
            MONTHS[(c.month.clamp(1, 12) - 1) as usize],
            c.day,
            c.year
        ),
        "isodate" => format!("{:04}-{:02}-{:02}", c.year, c.month, c.day),
        "weekday" => WEEKDAYS[(c.weekday % 7) as usize].into(),
        "random" if !args.is_empty() => {
            let i = ((ctx.random)() * args.len() as f64) as usize;
            args[i.min(args.len() - 1)].clone()
        }
        "pick" if !args.is_empty() => {
            let h = blake_like(ctx.pick_seed, inner);
            args[(h % args.len() as u64) as usize].clone()
        }
        "roll" if !args.is_empty() => roll(&arg(0), ctx.random)?,
        "getvar" => ctx.vars.get(&arg(0)).cloned().unwrap_or_default(),
        "getglobalvar" => ctx.globals.get(&arg(0)).cloned().unwrap_or_default(),
        "setvar" | "setglobalvar" | "addvar" | "addglobalvar" | "incvar" | "decvar"
        | "incglobalvar" | "decglobalvar" => {
            let global = name.contains("global");
            let key = arg(0);
            if key.is_empty() {
                return None;
            }
            let map = if global {
                &mut ctx.globals
            } else {
                &mut ctx.vars
            };
            let current = map.get(&key).cloned().unwrap_or_default();
            let value = match name.trim_end_matches("globalvar").trim_end_matches("var") {
                "set" => args.get(1).cloned().unwrap_or_default(),
                "add" => {
                    let add = arg(1);
                    match (current.parse::<f64>(), add.parse::<f64>()) {
                        (Ok(a), Ok(b)) => number(&(a + b).to_string()),
                        _ if current.is_empty() => add,
                        _ => format!("{current}{add}"),
                    }
                }
                "inc" => number(&(current.parse::<f64>().unwrap_or(0.0) + 1.0).to_string()),
                _ => number(&(current.parse::<f64>().unwrap_or(0.0) - 1.0).to_string()),
            };
            let shown = if name.starts_with("inc") || name.starts_with("dec") {
                value.clone()
            } else {
                String::new()
            };
            map.insert(key, value);
            if global {
                ctx.globals_changed = true;
            } else {
                ctx.vars_changed = true;
            }
            shown
        }
        _ => return None,
    })
}

/// A stable 64-bit mix of the seed and the macro text, so `{{pick}}`
/// gives the same answer every time the same text is built in a chat.
fn blake_like(seed: u64, text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seed;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^ (h >> 33)
}

/// `NdM+K`, `dM`, or a bare `M` (one die). At most 100 dice of 1,000,000
/// sides, so a card cannot stall the prompt.
fn roll(spec: &str, random: &mut dyn FnMut() -> f64) -> Option<String> {
    let s = spec.replace(' ', "").to_ascii_lowercase();
    let (dice, bonus) = match s.find(['+', '-']) {
        Some(p) => (&s[..p], s[p..].parse::<i64>().ok()?),
        None => (s.as_str(), 0),
    };
    let (count, sides): (i64, i64) = match dice.split_once('d') {
        Some((n, m)) => (
            if n.is_empty() { 1 } else { n.parse().ok()? },
            m.parse().ok()?,
        ),
        None => (1, dice.parse().ok()?),
    };
    if !(1..=100).contains(&count) || !(1..=1_000_000).contains(&sides) {
        return None;
    }
    let mut total = bonus;
    for _ in 0..count {
        total += ((random)() * sides as f64) as i64 + 1;
    }
    Some(total.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_replaced() {
        assert_eq!(
            apply(
                "{{Char}} waves at {{user}}. <BOT> and <user>, {x} <b> {{unknown}}",
                "Sera",
                "Rin"
            ),
            "Sera waves at Rin. Sera and Rin, {x} <b> {{unknown}}"
        );
        assert_eq!(apply("héllo {{char}}", "Ö", "U"), "héllo Ö");
        assert_eq!(apply("cut {{char", "A", "B"), "cut {{char");
    }

    #[test]
    fn clock_and_dates() {
        // 2026-12-20 05:52 UTC is a Sunday; at UTC-8 it is Saturday 21:52.
        let c = Clock::from_unix(1_797_745_920, -8 * 60);
        assert_eq!(
            (c.year, c.month, c.day, c.hour, c.minute),
            (2026, 12, 19, 21, 52)
        );
        assert_eq!(WEEKDAYS[c.weekday as usize], "Saturday");
        let mut r = || 0.0;
        let mut ctx = Ctx::names("A", "B", &mut r);
        ctx.clock = c;
        assert_eq!(
            expand(
                "{{time}} | {{isotime}} | {{date}} | {{isodate}} | {{weekday}}",
                &mut ctx
            ),
            "9:52 PM | 21:52 | December 19, 2026 | 2026-12-19 | Saturday"
        );
        assert_eq!(Clock::from_unix(0, 0).weekday, 3);
        let leap = Clock::from_unix(951_782_400, 0);
        assert_eq!((leap.year, leap.month, leap.day), (2000, 2, 29));
    }

    #[test]
    fn random_pick_and_roll() {
        let mut seq = [0.0, 0.99, 0.5].into_iter().cycle();
        let mut r = move || seq.next().unwrap();
        let mut ctx = Ctx::names("A", "B", &mut r);
        assert_eq!(expand("{{random:x, y, z}}", &mut ctx), "x");
        assert_eq!(expand("{{random::x::y::z}}", &mut ctx), "z");
        assert_eq!(
            expand("{{roll:2d6+1}}", &mut ctx),
            "6",
            "0.5 then 0.0: 4 + 1 + 1"
        );
        assert_eq!(expand("{{roll:1000d6}}", &mut ctx), "{{roll:1000d6}}");
        ctx.pick_seed = 7;
        let a = expand("{{pick::red::green::blue}}", &mut ctx);
        for _ in 0..5 {
            assert_eq!(expand("{{pick::red::green::blue}}", &mut ctx), a);
        }
    }

    #[test]
    fn trim_removes_surrounding_line_breaks() {
        assert_eq!(apply("a\n\n{{trim}}\r\n\nb", "A", "B"), "ab");
        assert_eq!(apply("a \n{{ TRIM }}\n b", "A", "B"), "a  b");
        assert_eq!(apply("{{trim}}\n", "A", "B"), "");
        assert_eq!(apply("a{{newline}}{{trim}}{{trim}}\nb", "A", "B"), "ab");
        assert_eq!(
            apply("{{setvar::m::calm}}{{trim}} {{getvar::m}}", "A", "B"),
            " calm"
        );
        assert_eq!(apply("{{trim::x}}", "A", "B"), "{{trim::x}}");
    }

    #[test]
    fn variables_and_nesting() {
        let mut r = || 0.0;
        let mut ctx = Ctx::names("Sera", "Rin", &mut r);
        let out = expand(
            "{{setvar::mood::calm}}{{// hidden note}}{{incvar::turns}} {{getvar::mood}} {{addvar::gold::5}}{{addvar::gold::2.5}}{{getvar::gold}} {{setglobalvar::who::{{char}}}}{{getglobalvar::who}}",
            &mut ctx,
        );
        assert_eq!(out, "1 calm 7.5 Sera");
        assert!(ctx.vars_changed && ctx.globals_changed);
        assert_eq!(ctx.vars["turns"], "1");
        assert_eq!(ctx.globals["who"], "Sera");
        assert_eq!(expand("a{{newline}}b{{noop}}", &mut ctx), "a\nb");
    }
}
