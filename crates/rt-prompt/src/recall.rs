// SPDX-License-Identifier: AGPL-3.0-or-later

//! Bringing earlier messages back when their words come up again (MEM-12).
//!
//! The newest user message is the query, with the reply before it at a lower
//! weight. Messages that are not in the prompt are ranked by the rarest of
//! those words (BM25), and an excerpt around the match goes in. Any word can
//! match, unlike on the search page, which needs all of them.
//!
//! The texts are looked through directly and not through the full-text
//! index: a job has read the whole branch already, with the names filled in
//! and the regex scripts applied, and the index knows neither. It also could
//! not find Chinese, Japanese and Korean words; here each pair of characters
//! counts as a word.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use rt_core::cjk::is_cjk;
use unicode_normalization::char::decompose_canonical;

/// The inspector's label for the block.
pub const SOURCE: &str = "recalled messages";

/// How many words of the query are looked for, the rarest first.
const MAX_WORDS: usize = 12;
/// The longest excerpt, in estimated tokens.
const EXCERPT_TOKENS: usize = 150;
/// An excerpt shorter than this says too little.
const LEAST_EXCERPT_TOKENS: usize = 20;
/// About what the block takes besides an excerpt.
const AROUND_TOKENS: usize = 60;
/// How many matches without room are passed over for a shorter one.
const MAX_MISSES: usize = 16;
/// How much a word of the reply before counts, next to 1 for a word of the
/// newest message.
const REPLY_WEIGHT: f64 = 0.5;
/// A match much weaker than the best one is noise.
const LEAST_OF_BEST: f64 = 0.35;
/// What a message needs in [`Word::points`]: one rare word of the newest
/// message, or two others.
const NEEDED_POINTS: u32 = 4;
/// How far an excerpt's edge moves to avoid cutting a word.
const MAX_EDGE: usize = 24;

/// A message that is not in the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: i64,
    /// Its place in the chat, from 1.
    pub number: usize,
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub messages: usize,
    /// For the whole block.
    pub tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recalled {
    pub id: i64,
    pub number: usize,
    pub name: String,
    pub excerpt: String,
    /// The words that matched, as the query has them.
    pub words: Vec<String>,
}

/// Finds the messages among `lines` (oldest first) that `newest` and
/// `before`, the reply before it, bring back, in story order. `finish` runs
/// on each excerpt before it is counted, `count` on the block.
pub fn recall(
    newest: &str,
    before: &str,
    lines: &[Line],
    limits: Limits,
    finish: &dyn Fn(&Line, &str) -> String,
    count: &dyn Fn(&str) -> usize,
) -> Vec<Recalled> {
    // In a small share a shorter excerpt is better than none.
    let longest = EXCERPT_TOKENS.min(limits.tokens.saturating_sub(AROUND_TOKENS));
    if longest < LEAST_EXCERPT_TOKENS {
        return Vec::new();
    }
    let mut query = Query::new([newest, before]);
    let hits = query.rank(lines);
    let mut out: Vec<Recalled> = Vec::new();
    for hit in hits
        .into_iter()
        .take(limits.messages.saturating_add(MAX_MISSES))
    {
        if out.len() >= limits.messages {
            break;
        }
        let line = &lines[hit.line];
        let excerpt = finish(line, &query.excerpt(&line.text, &hit.words, longest));
        if excerpt.trim().is_empty() {
            continue;
        }
        let at = out.partition_point(|r| r.number < line.number);
        out.insert(
            at,
            Recalled {
                id: line.id,
                number: line.number,
                name: line.name.clone(),
                excerpt,
                words: query.shown(&hit.words),
            },
        );
        // A shorter one further down may still fit.
        if count(&block(&out)) > limits.tokens {
            out.remove(at);
        }
    }
    out
}

/// The text that goes in the prompt. Prompt text, so it is not translated.
pub fn block(recalled: &[Recalled]) -> String {
    let mut out = String::from(
        "[Excerpts from earlier in this chat, brought back because they may matter now. \
         They are not new events.",
    );
    for r in recalled {
        out.push_str(&format!(
            "\nMessage {}, {}: {}",
            r.number, r.name, r.excerpt
        ));
    }
    out.push(']');
    out
}

/// What [`each_word`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    /// Two characters next to each other in text without words.
    Pair,
    /// One character of such text.
    Single,
}

/// Calls `f` with each word of `text`: how it is compared (lower case,
/// without accents) and where it is. `word` is room to work in, kept from
/// one text to the next.
fn each_word(text: &str, word: &mut String, mut f: impl FnMut(Kind, &str, Range<usize>)) {
    word.clear();
    let mut start = None;
    let mut last_cjk: Option<usize> = None;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let cjk = !c.is_ascii() && is_cjk(c) && c.is_alphanumeric();
        if !cjk && (c.is_alphanumeric() || is_accent(c)) {
            start.get_or_insert(i);
            push_folded(word, c);
            last_cjk = None;
            continue;
        }
        if let Some(from) = start.take() {
            f(Kind::Word, word, from..i);
            word.clear();
        }
        if cjk {
            f(Kind::Single, &text[i..end], i..end);
            if let Some(from) = last_cjk {
                f(Kind::Pair, &text[from..end], from..end);
            }
        }
        last_cjk = cjk.then_some(i);
    }
    if let Some(from) = start {
        f(Kind::Word, word, from..text.len());
    }
}

fn is_accent(c: char) -> bool {
    ('\u{300}'..='\u{36F}').contains(&c)
}

fn push_folded(out: &mut String, c: char) {
    if c.is_ascii() {
        out.push(c.to_ascii_lowercase());
        return;
    }
    decompose_canonical(c, |d| {
        if !is_accent(d) {
            out.extend(d.to_lowercase());
        }
    });
}

/// Words that say nothing about a scene. In other languages only being
/// common in the chat itself drops a word.
const COMMON: &str = "a able about after again ah all almost already also always am an and \
    another any anyone anything are around as ask asked at away back be because been before being \
    both but by came can come could couldn did didn do does doesn doing don done down each else \
    enough even ever every everyone everything far few find first for from get gets getting give \
    go goes going gone good got had hadn has hasn have haven having he hello her here hers herself \
    hey hi him himself his hmm how however if in into is isn it its itself just keep know knows \
    last least less let like little ll long look looked looking looks lot made make makes many \
    may maybe me mean might mine more most much must my myself need never next no nor not nothing \
    now of off oh ok okay on once one only onto or other our ours out over own perhaps please \
    put quite rather re really remember right said same saw say says see seem seemed seems shall \
    she should shouldn since so some someone something sometimes soon still such sure take tell \
    than thank thanks that the their theirs them themselves then there these they thing things \
    think this those though thought through to together told too took toward towards try two \
    under until up upon us use ve very want wanted wants was wasn way we well went were weren \
    what when where which while who whole whom whose why will with within without won would \
    wouldn yeah yes yet you your yours yourself";

/// The same for pairs of characters.
const COMMON_PAIRS: &str = "です ます ました まし した して てい いる ない から まで って けど それ これ \
    あれ この その あの ここ そこ こと もの よう でも だっ った たい なた あな 我们 你们 他们 她们 什么 没有 \
    一个 这个 那个 知道 可以 就是 不是 怎么 自己 现在 因为 所以 但是 还是 時候 时候 습니 니다 어요 아요 해요 \
    에서 으로 그리 리고 그런 하지 지만 나는 너는 있어 있는 하는 했다 했어 것은 것이";

/// One word of the query.
struct Word {
    /// Where it stands: which of the query's texts, and the place in it.
    text: usize,
    at: Range<usize>,
    weight: f64,
    /// Out of [`NEEDED_POINTS`], once it is known how rare it is.
    points: u32,
    /// All of it is hiragana, which is mostly grammar.
    hiragana: bool,
}

struct Query<'a> {
    texts: [&'a str; 2],
    words: Vec<Word>,
    by_key: HashMap<String, usize>,
}

/// A message that matched, with the words it has.
struct Hit {
    line: usize,
    score: f64,
    words: Vec<usize>,
}

impl<'a> Query<'a> {
    fn new(texts: [&'a str; 2]) -> Query<'a> {
        let common: HashSet<&str> = COMMON
            .split_whitespace()
            .chain(COMMON_PAIRS.split_whitespace())
            .collect();
        let mut q = Query {
            texts,
            words: Vec::new(),
            by_key: HashMap::new(),
        };
        for (n, text) in texts.into_iter().enumerate() {
            each_word(text, &mut String::new(), |kind, key, at| {
                let alone = || {
                    let cjk = |c: Option<char>| c.is_some_and(|c| is_cjk(c) && c.is_alphanumeric());
                    !cjk(text[..at.start].chars().next_back())
                        && !cjk(text[at.end..].chars().next())
                };
                let use_it = match kind {
                    // One letter is left over from "it's" or "Mira's".
                    Kind::Word => key.chars().nth(1).is_some(),
                    Kind::Pair => true,
                    Kind::Single => alone(),
                };
                if !use_it || common.contains(key) || q.by_key.contains_key(key) {
                    return;
                }
                q.by_key.insert(key.to_string(), q.words.len());
                q.words.push(Word {
                    text: n,
                    at,
                    weight: if n == 0 { 1.0 } else { REPLY_WEIGHT },
                    points: 0,
                    hiragana: key.chars().all(|c| matches!(c, '\u{3041}'..='\u{309F}')),
                });
            });
        }
        q
    }

    /// The messages that match well enough, best first. Leaves only the
    /// words that count in the query.
    fn rank(&mut self, lines: &[Line]) -> Vec<Hit> {
        if self.words.is_empty() || lines.is_empty() {
            return Vec::new();
        }
        let n = lines.len();
        // A word in more messages than this says nothing in this chat.
        let most = (n / 8).max(5);
        let mut in_lines = vec![0usize; self.words.len()];
        // How often each word is in each message, in the order of `lines`.
        let mut found: Vec<(usize, usize, u32)> = Vec::new();
        // Where each word was last put there.
        let mut place = vec![usize::MAX; self.words.len()];
        let mut word = String::new();
        let mut lengths = Vec::with_capacity(lines.len());
        for (l, line) in lines.iter().enumerate() {
            let from = found.len();
            // The reply before may be out of the prompt too. Its own words say
            // nothing about it.
            let itself = line.text == self.texts[1];
            let mut length = 0u32;
            each_word(&line.text, &mut word, |kind, key, _| {
                length += u32::from(kind != Kind::Single);
                let word = self.by_key.get(key);
                if let Some(&w) = word.filter(|w| !itself || self.words[**w].text == 0) {
                    match found.get_mut(place[w]).filter(|f| f.0 == l && f.1 == w) {
                        Some(f) => f.2 += 1,
                        None => {
                            place[w] = found.len();
                            found.push((l, w, 1));
                        }
                    }
                }
            });
            lengths.push(f64::from(length));
            let mut too_common = false;
            for (_, w, _) in &found[from..] {
                in_lines[*w] += 1;
                too_common |= in_lines[*w] > most;
            }
            // Not looked for in the rest of a long chat.
            if too_common {
                self.by_key.retain(|_, w| in_lines[*w] <= most);
            }
        }
        let idf = |w: usize| {
            let df = in_lines[w] as f64;
            ((n as f64 - df + 0.5) / (df + 0.5) + 1.0).ln()
        };
        let mut used: Vec<usize> = (0..self.words.len())
            .filter(|&w| (1..=most).contains(&in_lines[w]))
            .collect();
        used.sort_by(|&a, &b| {
            let value = |w: usize| self.words[w].weight * idf(w);
            value(b).total_cmp(&value(a)).then(a.cmp(&b))
        });
        used.truncate(MAX_WORDS);
        for &w in &used {
            let word = &mut self.words[w];
            let rare = word.text == 0 && in_lines[w] <= (n / 20).max(5);
            let points = if rare {
                NEEDED_POINTS
            } else {
                NEEDED_POINTS / 2
            };
            word.points = if word.hiragana { points / 2 } else { points };
        }
        let used: HashSet<usize> = used.into_iter().collect();
        self.by_key.retain(|_, w| used.contains(w));

        let average = (lengths.iter().sum::<f64>() / n as f64).max(1.0);
        let mut hits: Vec<Hit> = Vec::new();
        for (l, w, times) in found {
            if !used.contains(&w) {
                continue;
            }
            let tf = f64::from(times);
            // Length counts little: only an excerpt goes in.
            let long = 1.2 * (0.7 + 0.3 * lengths[l] / average);
            let score = self.words[w].weight * idf(w) * tf * 2.2 / (tf + long);
            match hits.last_mut().filter(|h| h.line == l) {
                Some(h) => {
                    h.score += score;
                    h.words.push(w);
                }
                None => hits.push(Hit {
                    line: l,
                    score,
                    words: vec![w],
                }),
            }
        }
        hits.retain(|h| {
            h.words.iter().map(|&w| self.words[w].points).sum::<u32>() >= NEEDED_POINTS
        });
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.line.cmp(&b.line)));
        let least = hits.first().map_or(0.0, |h| h.score * LEAST_OF_BEST);
        hits.retain(|h| h.score >= least);
        hits
    }

    /// These words as the query has them. Pairs that overlap are one word.
    fn shown(&self, words: &[usize]) -> Vec<String> {
        let mut words: Vec<&Word> = words.iter().map(|&w| &self.words[w]).collect();
        words.sort_by_key(|w| (w.text, w.at.start));
        let mut spans: Vec<(usize, Range<usize>)> = Vec::new();
        for w in words {
            match spans.last_mut() {
                Some((text, at)) if *text == w.text && w.at.start < at.end => at.end = w.at.end,
                _ => spans.push((w.text, w.at.clone())),
            }
        }
        spans
            .into_iter()
            .map(|(text, at)| self.texts[text][at].to_string())
            .collect()
    }

    /// The part of `text` with the most weight of `words`, on one line, with
    /// `…` where text was left out.
    fn excerpt(&self, text: &str, words: &[usize], tokens: usize) -> String {
        // What `estimate_tokens` counts as this many tokens.
        let max = tokens * 7 / 2;
        let text = text.trim();
        let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.len() <= max {
            return one_line(text);
        }
        let mut places: Vec<(usize, Range<usize>)> = Vec::new();
        each_word(text, &mut String::new(), |_, key, at| {
            if let Some(&w) = self.by_key.get(key).filter(|w| words.contains(w)) {
                places.push((w, at));
            }
        });
        // The best run of places that fits, each word counted once.
        let mut times: HashMap<usize, usize> = HashMap::new();
        let (mut weight, mut from) = (0.0, 0);
        let mut best = (-1.0, 0..0);
        for (to, (w, at)) in places.iter().enumerate() {
            let t = times.entry(*w).or_default();
            *t += 1;
            if *t == 1 {
                weight += self.words[*w].weight;
            }
            while from < to && at.end - places[from].1.start > max {
                let gone = places[from].0;
                if let Some(t) = times.get_mut(&gone) {
                    *t -= 1;
                    if *t == 0 {
                        weight -= self.words[gone].weight;
                    }
                }
                from += 1;
            }
            // More than rounding, so the first of equal runs stays.
            if weight > best.0 + 1e-9 {
                best = (weight, places[from].1.start..at.end);
            }
        }
        let found = best.1;
        let spare = max.saturating_sub(found.len());
        let mut start = found.start.saturating_sub(spare / 2);
        let mut end = start + max;
        if end >= text.len() {
            end = text.len();
            start = end - max;
        }
        while !text.is_char_boundary(start) {
            start += 1;
        }
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if start > 0 {
            start = text[start..]
                .char_indices()
                .take(MAX_EDGE)
                .find(|(i, c)| c.is_whitespace() && start + i <= found.start)
                .map_or(start, |(i, _)| start + i);
        }
        if end < text.len() {
            end = text[..end]
                .char_indices()
                .rev()
                .take(MAX_EDGE)
                .find(|(i, c)| c.is_whitespace() && *i >= found.end)
                .map_or(end, |(i, _)| i);
        }
        format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            one_line(&text[start..end]),
            if end < text.len() { "…" } else { "" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimate_tokens;

    fn lines(texts: &[&str]) -> Vec<Line> {
        let line = |(i, t): (usize, &&str)| Line {
            id: 100 + i as i64,
            number: i + 1,
            name: "Mira".into(),
            text: t.to_string(),
        };
        texts.iter().enumerate().map(line).collect()
    }

    const ROOM: Limits = Limits {
        messages: 4,
        tokens: 2000,
    };

    fn found(newest: &str, before: &str, lines: &[Line], limits: Limits) -> Vec<Recalled> {
        let same = |_: &Line, t: &str| t.to_string();
        recall(newest, before, lines, limits, &same, &estimate_tokens)
    }

    fn numbers(newest: &str, before: &str, lines: &[Line]) -> Vec<usize> {
        let found = found(newest, before, lines, ROOM);
        found.iter().map(|r| r.number).collect()
    }

    /// `texts` at the start of a chat of 200 messages that all share words.
    fn chat(texts: &[&str]) -> Vec<Line> {
        let filler = "Mira walks along the river and smiles.";
        let mut all = texts.to_vec();
        all.resize(200, filler);
        lines(&all)
    }

    #[test]
    fn any_rare_word_brings_a_message_back() {
        let l = chat(&[
            "Welcome.",
            "She hid the silver locket under the old bridge.",
            "It rained.",
        ]);
        let r = found("Do you remember that locket, Mira?", "", &l, ROOM);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].id, r[0].number), (101, 2));
        assert_eq!(r[0].words, ["locket"]);
        assert_eq!(r[0].excerpt, l[1].text);
    }

    #[test]
    fn common_words_bring_nothing_back() {
        let l = chat(&["What do you think about it?", "Hello there!"]);
        // Common in English, and common in this chat.
        assert!(numbers("Hello, what do you think about the river, Mira?", "", &l).is_empty());
        assert!(numbers("", "", &l).is_empty());
        assert!(numbers("It's Mira's, isn't it?", "", &chat(&["s t"])).is_empty());
        assert!(numbers("locket", "", &[]).is_empty());
    }

    #[test]
    fn the_reply_before_counts_less() {
        let l = chat(&[
            "The lighthouse burned.",
            "The harbor froze.",
            "A lighthouse near the harbor.",
        ]);
        // One word of the reply alone is not enough, two are.
        assert_eq!(numbers("", "A lighthouse, a harbor.", &l), [3]);
        assert_eq!(numbers("The lighthouse!", "", &l), [1, 3]);
        // It can come back itself, but not for its own words.
        let own = "The lighthouse burned.";
        assert!(numbers("", own, &chat(&[own])).is_empty());
        assert_eq!(numbers("lighthouse", own, &chat(&[own])), [1]);
        let one = Limits {
            messages: 1,
            ..ROOM
        };
        let l = chat(&["The lighthouse burned.", "The harbor froze."]);
        assert_eq!(found("harbor", "lighthouse", &l, one)[0].number, 2);
    }

    #[test]
    fn only_the_rarest_words_are_used() {
        let names: Vec<String> = (0..20).map(|i| format!("word{i:02}")).collect();
        let mut texts: Vec<String> = names.iter().map(|n| format!("{n} alone")).collect();
        // The first eight are in one more message each.
        texts.extend(names[..8].iter().map(|n| format!("{n} again")));
        let l = lines(&texts.iter().map(String::as_str).collect::<Vec<_>>());
        let many = Limits {
            messages: 100,
            ..ROOM
        };
        let r = found(&names.join(" "), "", &l, many);
        assert_eq!(
            r.iter().map(|r| r.number).collect::<Vec<_>>(),
            (9..=20).collect::<Vec<_>>()
        );
    }

    #[test]
    fn weak_matches_next_to_a_good_one_are_left_out() {
        let l = chat(&[
            "The captain's compass, map, anchor and lantern were lost.",
            "A lantern.",
        ]);
        assert_eq!(
            numbers("compass, map, anchor, lantern, captain", "", &l),
            [1]
        );
        assert_eq!(numbers("lantern", "", &l), [1, 2]);
    }

    #[test]
    fn accents_and_case_do_not_matter() {
        let l = chat(&["We met in the CAFÉ.", "A nai\u{308}ve plan."]);
        let r = found("The cafe again?", "", &l, ROOM);
        assert_eq!((r[0].number, r[0].words[0].as_str()), (1, "cafe"));
        let r = found("How naïve!", "", &l, ROOM);
        assert_eq!((r[0].number, r[0].words[0].as_str()), (2, "naïve"));
    }

    #[test]
    fn chinese_japanese_and_korean_words_match() {
        let filler = "今日は川を歩いた。她笑了。그녀는 웃었다.";
        let mut l = chat(&[
            "彼女は銀の首飾りを橋の下に隠した。",
            "她把银色的吊坠藏在桥下。",
            "그녀는 목걸이를 다리 밑에 숨겼다.",
            "ひまわりが咲いた。",
            "龍!",
        ]);
        l[5..].iter_mut().for_each(|l| l.text = filler.into());
        for (query, number, word) in [
            ("あの首飾りを覚えてる?", 1, "の首飾りを"),
            ("你还记得那个吊坠吗?", 2, "吊坠"),
            ("목걸이가 어디 있지?", 3, "목걸이"),
            ("ひまわりは好き?", 4, "ひまわり"),
            ("「龍」", 5, "龍"),
        ] {
            let r = found(query, "", &l, ROOM);
            assert_eq!(r.len(), 1, "{query}: {r:?}");
            assert_eq!((r[0].number, r[0].words[0].as_str()), (number, word));
        }
        assert!(numbers("今日は何をしましたか。", "", &l).is_empty());
    }

    #[test]
    fn a_long_message_gives_an_excerpt_around_the_match() {
        let long = format!(
            "locket {} the silver locket\n\nlay under the bridge {}",
            "before ".repeat(300),
            "after ".repeat(300)
        );
        let l = chat(&[&long]);
        let r = found("The silver locket, the bridge", "", &l, ROOM);
        let e = &r[0].excerpt;
        assert!(e.contains("before the silver locket lay under the bridge after"));
        assert!(e.starts_with("…before") && e.ends_with("after…"), "{e}");
        assert!(estimate_tokens(e) <= EXCERPT_TOKENS + 2, "{}", e.len());
        assert_eq!(r[0].words, ["silver", "locket", "bridge"]);

        // At either end, in text without spaces, and for one endless word.
        let start = format!("locket {}", "after ".repeat(300));
        let e = found("locket", "", &chat(&[&start]), ROOM)
            .remove(0)
            .excerpt;
        assert!(e.starts_with("locket after") && e.ends_with('…'), "{e}");
        let end = format!("{}locket", "before ".repeat(300));
        let e = found("locket", "", &chat(&[&end]), ROOM).remove(0).excerpt;
        assert!(e.starts_with('…') && e.ends_with("before locket"), "{e}");
        let kanji = format!("{}首飾{}", "山".repeat(900), "海".repeat(900));
        let e = found("首飾", "", &chat(&[&kanji]), ROOM).remove(0).excerpt;
        assert!(e.contains("山首飾海") && e.len() <= 531, "{e}");
        let word = "é".repeat(2000);
        let e = found(&word, "", &chat(&[&word]), ROOM).remove(0).excerpt;
        assert!(e.len() <= 531 && e.contains('é'), "{}", e.len());
    }

    #[test]
    fn the_limits_hold_and_the_order_is_the_storys() {
        let l = chat(&[
            "locket one, which was the first of them all",
            "locket two and more words, enough of them to make this the longest message of all \
             three, and so the weakest match for a single word that each of the three has",
            "locket three, a locket like the other two",
        ]);
        assert_eq!(numbers("locket", "", &l), [1, 2, 3]);
        let two = Limits {
            messages: 2,
            ..ROOM
        };
        let r = found("locket", "", &l, two);
        assert_eq!(r.iter().map(|r| r.number).collect::<Vec<_>>(), [1, 3]);
        let all = found("locket", "", &l, ROOM);
        let tokens = estimate_tokens(&block(&all));
        let less = Limits {
            tokens: tokens - 1,
            ..ROOM
        };
        let r = found("locket", "", &l, less);
        assert_eq!(r.len(), 2);
        assert!(estimate_tokens(&block(&r)) < tokens);
        let none = Limits { tokens: 0, ..ROOM };
        assert!(found("locket", "", &l, none).is_empty());
    }

    #[test]
    fn a_small_share_gives_a_shorter_excerpt() {
        let long = format!("{}locket {}", "before ".repeat(300), "after ".repeat(300));
        let l = chat(&[&long]);
        let small = Limits {
            tokens: 100,
            ..ROOM
        };
        let r = found("locket", "", &l, small);
        assert!(r[0].excerpt.contains("before locket after"));
        assert!(estimate_tokens(&block(&r)) <= 100);
        let tiny = Limits { tokens: 70, ..ROOM };
        assert!(found("locket", "", &l, tiny).is_empty());
    }

    #[test]
    fn the_block_names_each_message() {
        let r = found("locket", "", &chat(&["It rained.", "A locket."]), ROOM);
        let text = block(&r);
        assert!(text.ends_with("\nMessage 2, Mira: A locket.]"), "{text}");
    }
}
