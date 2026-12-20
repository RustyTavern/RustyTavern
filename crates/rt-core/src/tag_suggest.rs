// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tag merge suggestions (TAG-04, ARCHITECTURE.md 9): plural pairs and
//! embedding neighbours, minus pairs that often sit on the same card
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
    /// Cosine similarity at which two tags are proposed.
    pub threshold: f32,
    /// Share of the smaller tag's characters that also carry the other at
    /// which the pair is taken to be two different things.
    pub cannot_link: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            threshold: 0.85,
            cannot_link: 0.10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Plural,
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

    let by_key: HashMap<String, usize> = tags
        .iter()
        .enumerate()
        .map(|(i, t)| (key(&t.name), i))
        .collect();
    for (i, t) in tags.iter().enumerate() {
        if let Some(s) = singular(&key(&t.name))
            && let Some(&j) = by_key.get(&s)
            && j != i
            && !distinct(t, &tags[j])
        {
            links.push((i, j, 1.0, Reason::Plural));
        }
    }
    for i in 0..n {
        let Some(a) = &tags[i].vector else { continue };
        for j in i + 1..n {
            let Some(b) = &tags[j].vector else { continue };
            let s: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
            if s >= p.threshold
                && !distinct(&tags[i], &tags[j])
                && !narrower(&tags[i].name, &tags[j].name)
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
}
