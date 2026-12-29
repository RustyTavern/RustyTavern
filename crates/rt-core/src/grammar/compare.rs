// SPDX-License-Identifier: AGPL-3.0-or-later

//! Whether a repaired text is still the same reply. The words are compared in
//! order, line by line: a word with a letter or two changed is still that
//! word, and other changes must be few and never many in one place. How few
//! is the user's limit, in changed words out of 100; what a repair may never
//! do to a meaning does not depend on it, except at [`MAX_LIMIT`].

use std::collections::HashSet;

use super::{DEFAULT_LIMIT, MAX_LIMIT};

/// Words that are only left out are rarer than changed ones, over the whole
/// reply: this many times.
const REMOVED_RARER: usize = 4;
/// At [`DEFAULT_LIMIT`] and below, the most weight of words added, and of
/// words left out, among this many: a word kept by chance does not make two
/// small gaps of a large one.
const MAX_ADDED: usize = 2 * WORD;
const WINDOW: usize = 6;
/// The same for changed words in one place, replaced ones included.
const MAX_CHANGED: usize = 4 * WORD;
/// What a word weighs in the two above. A character of a script without
/// spaces is only part of a word and weighs 1.
const WORD: usize = 2;
/// How far the words of a line may shift against the original. Also keeps the
/// work for a very long line in proportion to its length.
const MAX_SHIFT: usize = 64;
/// How many words away another negation still belongs to the same statement,
/// as in "don't say nothing".
const NEAR: usize = 3;

const REWRITE: &str = "The model changed too many words for a repair.";

/// Says why `fixed` is not `original` with its grammar repaired. `limit` is
/// how many words of 100 may change; at [`MAX_LIMIT`] anything may.
pub fn same_reply(original: &str, fixed: &str, limit: u32) -> Result<(), &'static str> {
    if limit >= MAX_LIMIT {
        return Ok(());
    }
    let limit = limit as usize;
    if digits(original) != digits(fixed) {
        return Err("The model changed a number.");
    }
    if markup(original) != markup(fixed) || quotes(fixed) < quotes(original) {
        return Err("The model changed markup, a link, an image or quotation marks.");
    }
    let (before, after) = (lines(original), lines(fixed));
    if before.len() != after.len() {
        return Err("The model joined, split, added or left out paragraphs.");
    }
    let pairs: Vec<_> = before.iter().zip(&after).collect();
    let steps = pairs
        .iter()
        .map(|(a, b)| align(a, b))
        .collect::<Option<Vec<_>>>()
        .ok_or(REWRITE)?;
    let (mut total, mut removed) = (0, 0);
    for ((a, b), steps) in pairs.iter().zip(&steps) {
        // For each line, or a short one could be replaced whole.
        let words = a.len().max(b.len());
        let share = words * limit;
        let allowed = if share < 100 { 0 } else { share.div_ceil(100) };
        if steps.iter().filter(|s| !s.kept).count() > allowed {
            return Err(REWRITE);
        }
        total += words;
        removed += steps.iter().filter(|s| s.nb == 0).count();
    }
    if removed > (total * limit).div_ceil(100 * REMOVED_RARER) {
        return Err("The model left out too many words.");
    }
    let (mut gone, mut new) = (Vec::new(), Vec::new());
    for ((a, b), steps) in pairs.iter().zip(&steps) {
        in_place(steps, a, b, limit)?;
        negations(steps, a, b)?;
        for s in steps.iter().filter(|s| !s.kept) {
            gone.extend(&a[s.a..s.a + s.na]);
            new.extend(&b[s.b..s.b + s.nb]);
        }
    }
    names(&gone, &new, &before, &after)
}

/// The marks that carry formatting, in order, and where links point.
fn markup(text: &str) -> (String, Vec<&str>) {
    let marks = text
        .chars()
        .filter(|c| matches!(c, '*' | '_' | '`' | '#' | '[' | ']' | '<' | '>' | '|'))
        .collect();
    let mut links: Vec<&str> = text
        .split("](")
        .skip(1)
        .map(|s| s.split_once(')').map_or(s, |(to, _)| to))
        .collect();
    links.extend(
        text.split_whitespace()
            .filter(|w| w.contains("://"))
            .map(|w| w.trim_end_matches(|c: char| !c.is_alphanumeric())),
    );
    (marks, links)
}

fn digits(text: &str) -> String {
    text.chars().filter(|c| c.is_numeric()).collect()
}

/// How many quotation marks there are. A repair may add a missing one, or
/// write them in another style.
fn quotes(text: &str) -> usize {
    text.chars()
        .filter(|c| {
            matches!(
                c,
                '"' | '“' | '”' | '„' | '«' | '»' | '「' | '」' | '『' | '』'
            )
        })
        .count()
}

#[derive(Debug)]
struct Word {
    /// Without case or apostrophes, so "dont" and "Don't" are one.
    text: String,
    /// It starts with a capital letter.
    capital: bool,
    /// It is the first of a sentence, where every word has a capital.
    first: bool,
    /// Which part of the line it is in, counted by punctuation.
    clause: usize,
}

impl Word {
    fn weight(&self) -> usize {
        if self.text.chars().any(unspaced) {
            1
        } else {
            WORD
        }
    }
}

/// The words of each line that is not blank.
fn lines(text: &str) -> Vec<Vec<Word>> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(words)
        .collect()
}

/// A character of a script written without spaces counts as a word.
fn words(line: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let (mut open, mut first, mut clause) = (false, true, 0);
    for c in line.chars().filter(|c| !matches!(c, '\'' | '’')) {
        if !c.is_alphanumeric() {
            open = false;
            if matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | '…' | '—' | '–') {
                clause += 1;
            }
            first |= matches!(c, '.' | '!' | '?' | '…' | ':' | '"' | '“' | '”' | '*');
            continue;
        }
        let alone = unspaced(c);
        match out.last_mut() {
            Some(w) if open && !alone => w.text.extend(c.to_lowercase()),
            _ => {
                out.push(Word {
                    text: c.to_lowercase().collect(),
                    capital: c.is_uppercase(),
                    first,
                    clause,
                });
                first = false;
            }
        }
        open = !alone;
    }
    out
}

/// Thai, Lao, Khmer, Burmese, kana and Han.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'
        | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{20000}'..='\u{3FFFF}')
        && c.is_alphanumeric()
}

/// `na` words of the original at `a` that became `nb` words at `b`.
#[derive(Debug, Clone, Copy)]
struct Step {
    a: usize,
    na: usize,
    b: usize,
    nb: usize,
    /// The same word, or nearly.
    kept: bool,
}

/// How the words of one line became those of the other, with the fewest
/// changes. `None` when they shift too far for a repair.
fn align(a: &[Word], b: &[Word]) -> Option<Vec<Step>> {
    // What a step costs. A respelled word costs a little, so that of two ways
    // the one with more words untouched wins.
    const RESPELLED: u32 = 1;
    const CHANGED: u32 = 16;
    if a.len().abs_diff(b.len()) > MAX_SHIFT {
        return None;
    }
    // Row `i` holds the ends `j` from `i - MAX_SHIFT` to `i + MAX_SHIFT`.
    let width = 2 * MAX_SHIFT + 1;
    let at = |i: usize, j: usize| {
        let col = (j + MAX_SHIFT).checked_sub(i).filter(|c| *c < width)?;
        Some(i * width + col)
    };
    // The cheapest way to each pair of ends, and the size of its last step.
    let mut best = vec![(u32::MAX, 0u8, 0u8); (a.len() + 1) * width];
    best[MAX_SHIFT] = (0, 0, 0);
    for i in 0..=a.len() {
        for j in i.saturating_sub(MAX_SHIFT)..=b.len().min(i + MAX_SHIFT) {
            let Some(here) = at(i, j).filter(|_| (i, j) != (0, 0)) else {
                continue;
            };
            let mut try_step = |na: usize, nb: usize, cost: u32| {
                let from = i.checked_sub(na).zip(j.checked_sub(nb));
                let Some(before) = from.and_then(|(i, j)| at(i, j)) else {
                    return;
                };
                let sum = best[before].0.saturating_add(cost);
                if sum < best[here].0 {
                    best[here] = (sum, na as u8, nb as u8);
                }
            };
            if i > 0 && j > 0 {
                let (x, y) = (&a[i - 1].text, &b[j - 1].text);
                let cost = match x == y {
                    true => 0,
                    false if near(x, y) => RESPELLED,
                    false => CHANGED,
                };
                try_step(1, 1, cost);
                // "out side" and "outside".
                if i > 1 && joined(&a[i - 2].text, x, y) {
                    try_step(2, 1, RESPELLED);
                }
                if j > 1 && joined(&b[j - 2].text, y, x) {
                    try_step(1, 2, RESPELLED);
                }
            }
            try_step(1, 0, CHANGED);
            try_step(0, 1, CHANGED);
        }
    }
    let (mut i, mut j) = (a.len(), b.len());
    let mut steps = Vec::new();
    while (i, j) != (0, 0) {
        let (sum, na, nb) = best[at(i, j)?];
        let (na, nb) = (usize::from(na), usize::from(nb));
        if na + nb == 0 {
            return None;
        }
        (i, j) = (i - na, j - nb);
        steps.push(Step {
            a: i,
            na,
            b: j,
            nb,
            kept: sum - best[at(i, j)?].0 < CHANGED,
        });
    }
    steps.reverse();
    Some(steps)
}

fn joined(one: &str, two: &str, whole: &str) -> bool {
    whole.strip_prefix(one) == Some(two)
}

/// Forms of one word that share too few letters.
#[rustfmt::skip]
const FORMS: &[&[&str]] = &[
    &["be", "am", "is", "are", "was", "were", "been"],
    &["go", "goes", "went", "gone"],
    &["i", "me", "my"],
    &["she", "her"],
    &["we", "us", "our"],
];

/// Whether one word is the other with a typo, an accent or an ending
/// repaired: "teh" and "the", "walk" and "walks", "nao" and "não".
fn near(x: &str, y: &str) -> bool {
    if FORMS.iter().any(|f| f.contains(&x) && f.contains(&y)) {
        return true;
    }
    // Cheap, and also what keeps "he" from "she".
    if x.chars().next() != y.chars().next() {
        return false;
    }
    let (x, y): (Vec<char>, Vec<char>) = (x.chars().collect(), y.chars().collect());
    let (short, long) = if x.len() < y.len() {
        (&x, &y)
    } else {
        (&y, &x)
    };
    let longer = long.len() - short.len();
    // "10" and "100" are not a typo.
    if longer > 3 || long.len() > 40 || long.iter().chain(short).any(|c| c.is_numeric()) {
        return false;
    }
    if short.len() >= 3 && long.starts_with(short) {
        return true;
    }
    let allowed = if long.len() < 6 { 1 } else { 2 };
    longer <= allowed && distance(short, long) <= allowed
}

/// Letters added, removed, replaced or swapped with the next one.
fn distance(x: &[char], y: &[char]) -> usize {
    // Row and column 0 are the letters so far; the loop fills in the rest.
    let mut rows: Vec<Vec<usize>> = (0..=x.len()).map(|i| (i..=i + y.len()).collect()).collect();
    for i in 1..=x.len() {
        for j in 1..=y.len() {
            let same = usize::from(x[i - 1] != y[j - 1]);
            let mut n = (rows[i - 1][j - 1] + same)
                .min(rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1);
            if i > 1 && j > 1 && x[i - 1] == y[j - 2] && x[i - 2] == y[j - 1] {
                n = n.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = n;
        }
    }
    rows[x.len()][y.len()]
}

/// Refuses a phrase that was added, left out or replaced, wherever it is,
/// and any word added to or missing from the end of a line. A limit above
/// the usual one allows more in one place, but not at the end.
fn in_place(steps: &[Step], a: &[Word], b: &[Word], limit: usize) -> Result<(), &'static str> {
    let usual = DEFAULT_LIMIT as usize;
    let most = |weight: usize| weight * limit.max(usual) / usual;
    let weight = |w: &[Word]| w.iter().map(Word::weight).sum::<usize>();
    let out = |s: &Step| weight(&a[s.a..s.a + s.na]);
    let new = |s: &Step| weight(&b[s.b..s.b + s.nb]);
    let mut changed = 0;
    for (n, s) in steps.iter().enumerate() {
        if s.kept {
            changed = 0;
            continue;
        }
        let near = &steps[(n + 1).saturating_sub(WINDOW)..=n];
        let added: usize = near.iter().filter(|s| s.na == 0).map(new).sum();
        let removed: usize = near.iter().filter(|s| s.nb == 0).map(out).sum();
        if added > most(MAX_ADDED) || removed > most(MAX_ADDED) {
            return Err("The model added a passage or left one out.");
        }
        changed += out(s).max(new(s));
        if changed > most(MAX_CHANGED) {
            return Err(REWRITE);
        }
    }
    match steps.last() {
        Some(s) if !s.kept && (s.na == 0 || s.nb == 0) => {
            Err("The model added to the end of a paragraph or cut it short.")
        }
        _ => Ok(()),
    }
}

/// English only. Other languages have the checks above and no more.
#[rustfmt::skip]
const NEGATIONS: &[&str] = &[
    "no", "not", "never", "nothing", "nothin", "nobody", "none", "nor", "neither", "nowhere",
    "without", "cannot", "cant", "dont", "doesnt", "didnt", "isnt", "arent", "wasnt", "werent",
    "wont", "wouldnt", "couldnt", "shouldnt", "mustnt", "neednt", "hasnt", "havent", "hadnt", "aint",
];

/// Refuses a "not" that came or went. One of a pair may go, as in "don't say
/// nothing", and one may take the place of another, as in "say nothing" and
/// "don't say anything". Both are in the same part of a sentence.
fn negations(steps: &[Step], a: &[Word], b: &[Word]) -> Result<(), &'static str> {
    // "No, I don't": the first word answers and is not half of a pair.
    let has = |w: &[Word], alone: bool| {
        w.iter()
            .any(|w| NEGATIONS.contains(&w.text.as_str()) && !(alone && w.first && w.text == "no"))
    };
    let was = |s: &Step, alone| has(&a[s.a..s.a + s.na], alone);
    let is = |s: &Step, alone| has(&b[s.b..s.b + s.nb], alone);
    // A step without words is where the next word is, or the last one.
    let clause = |w: &[Word], at: usize| w.get(at).or(w.last()).map(|w| w.clause);
    for (n, s) in steps.iter().enumerate() {
        if was(s, false) == is(s, false) {
            continue;
        }
        let around = &steps[n.saturating_sub(NEAR)..steps.len().min(n + NEAR + 1)];
        let excused = if was(s, false) {
            around.iter().any(|t| {
                is(t, true)
                    && clause(b, t.b) == clause(b, s.b)
                    && (!was(t, false) || clause(a, t.a) == clause(a, s.a))
            })
        } else {
            around
                .iter()
                .any(|t| was(t, false) && !is(t, false) && clause(a, t.a) == clause(a, s.a))
        };
        if !excused {
            return Err("The model added or removed a word such as \"not\".");
        }
    }
    Ok(())
}

/// Refuses a name that was added, left out or replaced: who did what to whom
/// is not grammar. A name is a word with a capital inside a sentence that is
/// never written without one.
fn names(
    gone: &[&Word],
    new: &[&Word],
    before: &[Vec<Word>],
    after: &[Vec<Word>],
) -> Result<(), &'static str> {
    if gone.is_empty() && new.is_empty() {
        return Ok(());
    }
    let small = |lines: &[Vec<Word>]| -> HashSet<String> {
        let words = lines.iter().flatten().filter(|w| !w.capital);
        words.map(|w| w.text.clone()).collect()
    };
    // The original may write every name without a capital, so what is new is
    // looked up in the repaired text only.
    let (was, is) = (small(before), small(after));
    let name = |w: &Word| {
        w.capital
            && !w.first
            && !matches!(w.text.as_str(), "i" | "im" | "ive" | "ill" | "id")
            && !is.contains(&w.text)
    };
    if gone.iter().any(|w| name(w) && !was.contains(&w.text)) || new.iter().any(|w| name(w)) {
        return Err("The model changed or moved a name.");
    }
    Ok(())
}
