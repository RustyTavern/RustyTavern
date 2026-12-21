// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merge suggestions (TAG-04, ARCHITECTURE.md 9): spelling variants
//! (case, separators, plurals, near-typos) and embedding neighbours.
//! Embeddings rate opposites, siblings and categories as close ("thick
//! thighs" and "smooth thighs", "small" and "medium"), so a neighbour is
//! dropped when the names differ by a whole word, by two terms of one
//! sibling set, or by a general term. Pairs that often sit on the same card
//! (two names for one thing rarely do) and pairs the user already turned
//! down, grouped by union-find with the most used tag as the target.
//! Pure: the caller supplies tags, vectors and co-occurrence counts.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::tags::{key, singular};

#[derive(Debug, Clone)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    /// Characters carrying the tag.
    pub count: usize,
    /// Unit vector, when the embedder has one.
    pub vector: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Cosine similarity at which two tags are proposed by meaning.
    /// Spelling variants do not depend on it.
    pub threshold: f32,
    /// Share of the smaller tag's characters that also carry the other at
    /// which the pair is taken to be two different things.
    pub cannot_link: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            threshold: 0.9,
            cannot_link: 0.10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// "elves" and "elf".
    Plural,
    /// Same letters, different case or separators: "sci-fi" and "scifi".
    Spelling,
    /// A common misspelling: "vampyre" and "vampire", "assasin" and
    /// "assassin".
    Typo,
    /// The embedding model rates them close.
    Similar,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Member {
    pub id: i64,
    pub name: String,
    pub count: usize,
    /// Similarity to the tag that linked it into the group.
    pub score: f32,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// The most used tag: the suggested target.
    pub into: i64,
    pub name: String,
    pub count: usize,
    pub members: Vec<Member>,
}

/// Groups of terms that name different things of one kind. Two names
/// that differ only by two members of one set are siblings, not synonyms.
const SIBLINGS: &[&[&str]] = &[
    &[
        "tiny", "small", "little", "medium", "large", "big", "huge", "giant",
    ],
    &["thick", "thin", "smooth", "slim", "skinny", "chubby", "fat"],
    &["short", "tall", "long"],
    &["hairy", "shaved", "bald"],
    &["bath", "shower"],
    &["suicidal", "suicide"],
    &["anime", "cartoon", "manga", "comic", "realistic"],
    &[
        "mother", "father", "daughter", "son", "sister", "brother", "mom", "dad",
    ],
    &["aunt", "uncle", "niece", "nephew", "cousin"],
    &["wife", "husband", "girlfriend", "boyfriend"],
    &["elementary", "middle", "high", "college"],
    &["male", "female", "man", "woman", "boy", "girl"],
    &[
        "black", "white", "red", "blue", "green", "pink", "purple", "blonde", "brunette",
    ],
];

/// General terms: a specific tag is not a synonym of one of these.
const GENERAL: &[&str] = &[
    "animal",
    "creature",
    "monster",
    "human",
    "person",
    "people",
    "character",
    "pet",
    "object",
];

/// Plural endings `singular` does not cover.
fn singulars(k: &str) -> Vec<String> {
    let mut v: Vec<String> = singular(k).into_iter().collect();
    if let Some(stem) = k.strip_suffix("ves") {
        v.push(format!("{stem}f"));
        v.push(format!("{stem}fe"));
    }
    if let Some(stem) = k.strip_suffix("men") {
        v.push(format!("{stem}man"));
    }
    v
}

/// A one-letter difference that is how people misspell a word, not how
/// two words differ. Plain edit distance pairs "horny" and "horns",
/// "hairy" and "fairy", "catgirl" and "camgirl", so only these count: a
/// doubled letter ("assasin"), `y` for `i` or `s` for `z` inside the word
/// ("vampyre", "realise"), `our` for `or` ("colour"), and two neighbours
/// swapped after the first letter in a word of six or more ("tsunedre").
fn typo(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 || a == b {
        return false;
    }
    let lead = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let room = a.len().min(b.len()) - lead;
    let tail = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(room)
        .take_while(|(x, y)| x == y)
        .count();
    let (ma, mb) = (&a[lead..a.len() - tail], &b[lead..b.len() - tail]);
    match (ma, mb) {
        ([x, y], [p, q]) => x == q && y == p && lead >= 1 && a.len().min(b.len()) >= 6,
        ([x], [y]) => {
            lead >= 1
                && tail >= 1
                && matches!((x, y), ('y', 'i') | ('i', 'y') | ('s', 'z') | ('z', 's'))
        }
        ([c], []) | ([], [c]) => {
            let long = if a.len() > b.len() { &a } else { &b };
            let doubled = lead >= 1 && long[lead - 1] == *c;
            let british =
                *c == 'u' && lead >= 1 && long[lead - 1] == 'o' && long.get(lead + 1) == Some(&'r');
            doubled || british
        }
        _ => false,
    }
}

/// Whether two names are the same word spelled differently, and how.
/// Needs no embedding, so it always applies.
fn variant(a: &str, b: &str) -> Option<Reason> {
    let (ka, kb) = (key(a), key(b));
    if ka == kb {
        return Some(Reason::Spelling);
    }
    if singulars(&ka).contains(&kb) || singulars(&kb).contains(&ka) {
        return Some(Reason::Plural);
    }
    let long_enough = ka.chars().count().min(kb.chars().count()) >= 5;
    let digits = ka.chars().chain(kb.chars()).any(|c| c.is_ascii_digit());
    if long_enough && !digits && typo(&ka, &kb) && !siblings(&ka, &kb) {
        return Some(Reason::Typo);
    }
    None
}

/// The names differ only by two terms of one sibling set.
fn siblings(ka: &str, kb: &str) -> bool {
    SIBLINGS.iter().any(|set| {
        set.iter().any(|x| {
            ka.contains(x)
                && set.iter().any(|y| {
                    x != y && kb.contains(y) && ka.replacen(x, "", 1) == kb.replacen(y, "", 1)
                })
        })
    })
}

/// A meaning match that is not a synonym: the names differ by a whole
/// word, by sibling terms, or by a general term.
fn not_synonyms(a: &str, b: &str) -> bool {
    let (ka, kb) = (key(a), key(b));
    if siblings(&ka, &kb) {
        return true;
    }
    if GENERAL.contains(&ka.as_str()) || GENERAL.contains(&kb.as_str()) {
        return true;
    }
    let (wa, wb) = (words(a), words(b));
    if wa.len() < 2 && wb.len() < 2 {
        return false;
    }
    // Words with a spelling variant on the other side do not count.
    let left = |x: &[String], y: &[String]| {
        x.iter()
            .any(|w| !y.iter().any(|v| variant(w, v).is_some() || w == v))
    };
    left(&wa, &wb) && left(&wb, &wa)
}

/// Union-find over indexes.
struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, i: usize) -> usize {
        let mut r = i;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut i = i;
        while self.0[i] != r {
            let next = self.0[i];
            self.0[i] = r;
            i = next;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b] = a;
        }
    }
}

fn words(name: &str) -> Vec<String> {
    name.split(|c: char| c.is_whitespace() || matches!(c, '_' | '-' | '/'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// One name is the other plus words ("victim" and "bully victim"): a
/// narrower tag, which embeddings rate close but is not the same thing.
fn narrower(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    short.len() < long.len() && short.iter().all(|w| long.contains(w))
}

fn pair(a: i64, b: i64) -> (i64, i64) {
    if a < b { (a, b) } else { (b, a) }
}

/// Suggested merge groups, largest target first.
///
/// `together` counts characters carrying both tags of a pair (keyed by
/// the two ids, smaller first); `rejected` holds pairs the user said are
/// different.
pub fn suggest(
    tags: &[Tag],
    together: &HashMap<(i64, i64), usize>,
    rejected: &HashSet<(i64, i64)>,
    p: Params,
) -> Vec<Group> {
    let n = tags.len();
    let distinct = |a: &Tag, b: &Tag| {
        if rejected.contains(&pair(a.id, b.id)) {
            return true;
        }
        let both = together.get(&pair(a.id, b.id)).copied().unwrap_or(0);
        let smaller = a.count.min(b.count).max(1);
        both as f32 / smaller as f32 >= p.cannot_link
    };
    // Each tag's strongest link: (other, score, reason).
    let mut links: Vec<(usize, usize, f32, Reason)> = Vec::new();

    let mut lexical: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..n {
        for j in i + 1..n {
            if let Some(r) = variant(&tags[i].name, &tags[j].name)
                && !distinct(&tags[i], &tags[j])
            {
                lexical.insert((i, j));
                links.push((i, j, if r == Reason::Typo { 0.95 } else { 1.0 }, r));
            }
        }
    }
    for i in 0..n {
        let Some(a) = &tags[i].vector else { continue };
        for j in i + 1..n {
            let Some(b) = &tags[j].vector else { continue };
            let s: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            if s >= p.threshold
                && !distinct(&tags[i], &tags[j])
                && !lexical.contains(&(i, j))
                && !narrower(&tags[i].name, &tags[j].name)
                && !not_synonyms(&tags[i].name, &tags[j].name)
            {
                links.push((i, j, s, Reason::Similar));
            }
        }
    }

    let mut sets = Sets((0..n).collect());
    for &(i, j, _, _) in &links {
        sets.union(i, j);
    }
    // The best link that brought each tag in.
    let mut best: HashMap<usize, (f32, Reason)> = HashMap::new();
    for &(i, j, s, r) in &links {
        for k in [i, j] {
            let e = best.entry(k).or_insert((s, r));
            if s > e.0 {
                *e = (s, r);
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for &k in best.keys() {
        groups.entry(sets.find(k)).or_default().push(k);
    }
    let mut out: Vec<Group> = groups
        .into_values()
        .map(|mut members| {
            members.sort_by(|&a, &b| {
                tags[b]
                    .count
                    .cmp(&tags[a].count)
                    .then(tags[a].id.cmp(&tags[b].id))
            });
            let head = &tags[members[0]];
            Group {
                into: head.id,
                name: head.name.clone(),
                count: head.count,
                members: members[1..]
                    .iter()
                    .map(|&k| Member {
                        id: tags[k].id,
                        name: tags[k].name.clone(),
                        count: tags[k].count,
                        score: best[&k].0,
                        reason: best[&k].1,
                    })
                    .collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.into.cmp(&b.into)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: i64, name: &str, count: usize, v: Option<[f32; 2]>) -> Tag {
        Tag {
            id,
            name: name.into(),
            count,
            vector: v.map(|v| {
                let n = (v[0] * v[0] + v[1] * v[1]).sqrt();
                vec![v[0] / n, v[1] / n]
            }),
        }
    }

    #[test]
    fn groups_plurals_and_neighbours_under_the_most_used_tag() {
        let tags = [
            t(1, "cat", 10, Some([1.0, 0.0])),
            t(2, "cats", 3, None),
            t(3, "kitty", 40, Some([1.0, 0.1])),
            t(4, "dog", 20, Some([0.0, 1.0])),
            t(5, "puppy", 5, Some([0.05, 1.0])),
        ];
        let g = suggest(&tags, &HashMap::new(), &HashSet::new(), Params::default());
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].into, 3, "kitty has the most characters");
        let ids: Vec<i64> = g[0].members.iter().map(|m| m.id).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(g[0].members[1].reason, Reason::Plural);
        assert_eq!(g[1].into, 4);
        assert_eq!(g[1].members[0].id, 5);
    }

    #[test]
    fn narrower_tags_are_not_synonyms() {
        assert!(narrower("victim", "bully_victim"));
        assert!(narrower("Forced Nudity", "nudity"));
        assert!(!narrower("big_ass", "large_ass"));
        assert!(!narrower("cat girl", "cat girl"));
        let tags = [
            t(1, "hair", 5, Some([1.0, 0.0])),
            t(2, "long hair", 9, Some([1.0, 0.01])),
        ];
        assert!(suggest(&tags, &HashMap::new(), &HashSet::new(), Params::default()).is_empty());
    }

    #[test]
    fn tags_seen_together_or_turned_down_stay_apart() {
        let tags = [
            t(1, "witch", 10, Some([1.0, 0.0])),
            t(2, "dark witch", 4, Some([1.0, 0.05])),
            t(3, "witches", 2, None),
        ];
        let mut together = HashMap::new();
        together.insert((1, 2), 1);
        let g = suggest(&tags, &together, &HashSet::new(), Params::default());
        assert_eq!(g.len(), 1);
        assert_eq!(
            g[0].members.iter().map(|m| m.id).collect::<Vec<_>>(),
            [3],
            "1 in 4 dark witches is also a witch"
        );
        let rejected: HashSet<_> = [(1, 3)].into();
        let g = suggest(&tags, &together, &rejected, Params::default());
        assert!(g.is_empty());
        let g = suggest(
            &tags,
            &HashMap::new(),
            &HashSet::new(),
            Params {
                threshold: 0.99999,
                ..Params::default()
            },
        );
        assert_eq!(
            g[0].members.len(),
            1,
            "a high threshold keeps only the plural"
        );
    }

    fn names(list: &[&str]) -> Vec<Tag> {
        // Every name gets the same vector, as the embedder would for
        // close pairs, so only the rules decide.
        list.iter()
            .enumerate()
            .map(|(i, n)| t(i as i64 + 1, n, 5, Some([1.0, 0.0])))
            .collect()
    }

    fn run(list: &[&str]) -> Vec<Group> {
        suggest(
            &names(list),
            &HashMap::new(),
            &HashSet::new(),
            Params::default(),
        )
    }

    #[test]
    fn pairs_that_differ_by_a_meaning_are_not_suggested() {
        for (a, b) in [
            ("thick_thighs", "smooth_thighs"),
            ("small_breasts", "medium_breasts"),
            ("anime_character", "cartoon_character"),
            ("stepdaughter", "stepmother"),
            ("high_schooler", "middle_schooler"),
            ("bath", "shower"),
            ("suicidal", "suicide"),
            ("hairy", "shaved"),
            ("dog", "animal"),
            ("pet", "animal"),
        ] {
            assert!(run(&[a, b]).is_empty(), "{a} / {b}");
        }
    }

    #[test]
    fn spelling_variants_come_with_their_reason() {
        for (a, b, why) in [
            ("scifi", "sci-fi", Reason::Spelling),
            ("cat girl", "catgirl", Reason::Spelling),
            ("Elf", "elves", Reason::Plural),
            ("elves", "elf", Reason::Plural),
            ("vampire", "vampyre", Reason::Typo),
            ("tsundere", "tsunedre", Reason::Typo),
            ("assassin", "assasin", Reason::Typo),
            ("armour", "armor", Reason::Typo),
            ("realise", "realize", Reason::Typo),
        ] {
            let g = run(&[a, b]);
            assert_eq!(g.len(), 1, "{a} / {b}");
            assert_eq!(g[0].members[0].reason, why, "{a} / {b}");
        }
    }

    #[test]
    fn variants_ignore_the_threshold_and_vectors() {
        let tags = [t(1, "scifi", 9, None), t(2, "sci-fi", 2, None)];
        let g = suggest(
            &tags,
            &HashMap::new(),
            &HashSet::new(),
            Params {
                threshold: 1.0,
                ..Params::default()
            },
        );
        assert_eq!(g.len(), 1);
    }

    #[test]
    fn real_synonyms_still_come_through_by_meaning() {
        for (a, b) in [
            ("loving", "love"),
            ("beautiful", "pretty"),
            ("livestreamer", "livestream"),
        ] {
            assert_eq!(run(&[a, b]).len(), 1, "{a} / {b}");
        }
    }

    #[test]
    fn one_letter_apart_is_not_a_typo_when_the_words_differ() {
        for (a, b) in [
            ("horny", "horns"),
            ("cat_girl", "camgirl"),
            ("hairy", "fairy"),
            ("trial", "trail"),
            ("planet", "plane"),
        ] {
            assert_eq!(variant(a, b), None, "{a} / {b}");
            let tags = [t(1, a, 5, None), t(2, b, 5, None)];
            assert!(
                suggest(&tags, &HashMap::new(), &HashSet::new(), Params::default()).is_empty(),
                "{a} / {b}"
            );
        }
    }
}
