// SPDX-License-Identifier: AGPL-3.0-or-later

//! Whether a repaired text is still the same reply. The words are compared in
//! order, line by line: a word with a letter or two changed is still that
//! word, and other changes must be few and never many in one place.

use std::collections::HashSet;

/// One changed word for every this many is still a repair.
const WORDS_PER_CHANGE: usize = 4;
/// The most weight of words added or removed in one place.
const MAX_ADDED: usize = 2 * WORD;
/// The most weight of changed words in one place, replaced ones included.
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

const REWRITE: &str = "The model changed too many words, so this was a rewrite and not a repair.";

/// Says why `fixed` is not `original` with its grammar repaired.
pub fn same_reply(original: &str, fixed: &str) -> Result<(), &'static str> {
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
    let changed = steps.iter().flatten().filter(|s| !s.kept).count();
    let total: usize = pairs.iter().map(|(a, b)| a.len().max(b.len())).sum();
    let allowed = if total < WORDS_PER_CHANGE {
        0
    } else {
        total.div_ceil(WORDS_PER_CHANGE)
    };
    if changed > allowed {
        return Err(REWRITE);
    }
    let (mut gone, mut new) = (Vec::new(), Vec::new());
    for ((a, b), steps) in pairs.iter().zip(&steps) {
        in_place(steps, a, b)?;
        negations(steps, a, b)?;
        for s in steps.iter().filter(|s| !s.kept) {
            gone.extend(&a[s.a..s.a + s.na]);
            new.extend(&b[s.b..s.b + s.nb]);
        }
    }
    names(&gone, &new, &after)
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
    let (mut open, mut first) = (false, true);
    for c in line.chars().filter(|c| !matches!(c, '\'' | '’')) {
        if !c.is_alphanumeric() {
            open = false;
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

/// Whether one word is the other with a typo, an accent or an ending
/// repaired: "teh" and "the", "walk" and "walks", "nao" and "não".
fn near(x: &str, y: &str) -> bool {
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
/// and any word added to or missing from the end of a line.
fn in_place(steps: &[Step], a: &[Word], b: &[Word]) -> Result<(), &'static str> {
    let (mut added, mut removed, mut changed) = (0, 0, 0);
    for s in steps {
        if s.kept {
            (added, removed, changed) = (0, 0, 0);
            continue;
        }
        let weight = |w: &[Word]| w.iter().map(Word::weight).sum::<usize>();
        let (out, new) = (weight(&a[s.a..s.a + s.na]), weight(&b[s.b..s.b + s.nb]));
        added = if s.na == 0 { added + new } else { 0 };
        removed = if s.nb == 0 { removed + out } else { 0 };
        changed += out.max(new);
        if added > MAX_ADDED || removed > MAX_ADDED {
            return Err("The model added a passage or left one out.");
        }
        if changed > MAX_CHANGED {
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

/// Refuses a "not" that came or went, unless another one is right beside it.
fn negations(steps: &[Step], a: &[Word], b: &[Word]) -> Result<(), &'static str> {
    let has = |w: &[Word]| w.iter().any(|w| NEGATIONS.contains(&w.text.as_str()));
    let beside =
        |w: &[Word], at: usize| has(&w[at.saturating_sub(NEAR)..w.len().min(at + NEAR + 1)]);
    for s in steps {
        let (was, is) = (has(&a[s.a..s.a + s.na]), has(&b[s.b..s.b + s.nb]));
        if (was && !is && !beside(b, s.b)) || (is && !was && !beside(a, s.a)) {
            return Err("The model added or removed a word such as \"not\".");
        }
    }
    Ok(())
}

/// Refuses a name that left one place and turned up in another: who did what
/// to whom is not grammar.
fn names(gone: &[&Word], new: &[&Word], after: &[Vec<Word>]) -> Result<(), &'static str> {
    if gone.is_empty() || new.is_empty() {
        return Ok(());
    }
    let small: HashSet<&str> = after
        .iter()
        .flatten()
        .filter(|w| !w.capital)
        .map(|w| w.text.as_str())
        .collect();
    let moved = new.iter().any(|n| {
        n.capital
            && n.text.chars().nth(1).is_some()
            && !small.contains(n.text.as_str())
            && gone
                .iter()
                .any(|g| g.text == n.text && (g.capital || !n.first))
    });
    if moved {
        return Err("The model moved a name to another place.");
    }
    Ok(())
}
