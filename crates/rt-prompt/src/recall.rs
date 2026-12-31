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
//!
//! Ordinary prose shares words with nearly any long chat, so a match has to
//! say something by itself, not only be better than the others: see
//! [`Query::says_enough`].

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{LazyLock, OnceLock};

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
/// How much of the reply before two telling words have to be. It is long and
/// not the user's.
const LEAST_REPLY: f64 = 0.25;
/// Two telling words need this much of what one does.
const PAIR: f64 = 0.5;
/// A text of fewer words does not show its language.
const LANGUAGE_WORDS: usize = 8;
/// How many of the last messages are looked at for it too.
const LANGUAGE_LINES: usize = 10;
/// How much of a text the most common words of its language are.
const LEAST_COMMON: f64 = 0.2;
/// How far an excerpt's edge moves to avoid cutting a word.
const MAX_EDGE: usize = 24;

/// A message the speaker knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: i64,
    /// Its place in the chat, from 1.
    pub number: usize,
    pub name: String,
    pub text: String,
    /// The prompt has it, so it only shows which words are common.
    pub in_prompt: bool,
}

/// What brings messages back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    pub newest: &'a str,
    /// The reply before it, and its id.
    pub before: &'a str,
    pub before_id: Option<i64>,
}

/// How easily a message comes back (`recall_level`). Fewer missed names cost
/// more excerpts that do not matter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Level {
    Quiet,
    #[default]
    Balanced,
    Eager,
}

impl Level {
    pub fn from_name(name: &str) -> Option<Level> {
        match name {
            "quiet" => Some(Level::Quiet),
            "balanced" => Some(Level::Balanced),
            "eager" => Some(Level::Eager),
            _ => None,
        }
    }

    /// How much of the user's message (see [`Query::says_enough`]) one
    /// telling word has to be.
    fn telling(self) -> f64 {
        match self {
            Level::Quiet => 0.25,
            Level::Balanced => 0.10,
            Level::Eager => 0.05,
        }
    }

    /// In how many messages a telling word can be, of `n` that are not in
    /// the prompt.
    fn few(self, n: usize) -> usize {
        match self {
            Level::Quiet => (n / 50).max(8),
            Level::Balanced => (n / 40).max(12),
            Level::Eager => (n / 20).max(24),
        }
    }

    /// The same as a part of the whole chat, of `n` messages. In a short one
    /// this is less than [`Level::few`].
    fn most(self, n: usize) -> usize {
        match self {
            Level::Quiet | Level::Balanced => (n / 8).max(5),
            Level::Eager => (n / 5).max(8),
        }
    }

    /// The same for one ordinary word, and for any word in a language
    /// without word lists.
    fn ordinary(self) -> f64 {
        match self {
            Level::Quiet => 0.6,
            Level::Balanced => 0.4,
            Level::Eager => 0.3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub level: Level,
    pub messages: usize,
    /// For the whole block.
    pub tokens: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    pub id: i64,
    pub number: usize,
    pub name: String,
    pub excerpt: String,
    /// The words that matched, as the query has them.
    pub words: Vec<String>,
    /// How well it matched, next to the others.
    pub score: f64,
}

/// Finds the messages among `lines` (oldest first, without the newest) that
/// `ask` brings back, in story order. `expand` runs the macros of a message,
/// `count` counts the block.
pub fn recall(
    ask: Ask,
    lines: &[Line],
    limits: Limits,
    expand: &dyn Fn(&Line) -> String,
    count: &dyn Fn(&str) -> usize,
) -> Vec<Recalled> {
    // In a small share a shorter excerpt is better than none.
    let longest = EXCERPT_TOKENS.min(limits.tokens.saturating_sub(AROUND_TOKENS));
    if longest < LEAST_EXCERPT_TOKENS {
        return Vec::new();
    }
    let mut query = Query::new([ask.newest, ask.before], lines, limits.level);
    let hits = query.rank(lines, ask.before_id);
    let mut out: Vec<Recalled> = Vec::new();
    for hit in hits
        .into_iter()
        .take(limits.messages.saturating_add(MAX_MISSES))
    {
        if out.len() >= limits.messages {
            break;
        }
        let line = &lines[hit.line];
        // Before it is cut: half a macro is no macro.
        let text = expand(line);
        let own = ask.before_id == Some(line.id);
        let words = query.words_in(&text, own);
        // What matched may have been inside a macro.
        if !query.says_enough(&words) {
            continue;
        }
        let excerpt = query.excerpt(&text, &words, longest);
        let at = out.partition_point(|r| r.number < line.number);
        out.insert(
            at,
            Recalled {
                id: line.id,
                number: line.number,
                name: line.name.clone(),
                excerpt,
                words: query.shown(&words),
                score: hit.score,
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

/// Words that say nothing about a scene.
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

/// How much the words of a language tell. The lists are counted for this
/// file in novels in the public domain (Project Gutenberg, 12 to 18 for each
/// language), names left out. The everyday words of English, and [`COMMON`],
/// are written for this file too.
struct Language {
    /// Dropped.
    common: &'static str,
    /// Words of daily life that fill any scene: gestures, the body, the
    /// home, food, time. They bring nothing back by themselves.
    everyday: &'static str,
    /// "ring" or "sword" can be what a chat is about, but only in a message
    /// that says little else.
    ordinary: &'static str,
    /// The last two, once they are needed.
    tells: OnceLock<HashMap<&'static str, Tells>>,
}

macro_rules! language {
    ($common:expr, $name:literal) => {
        Language {
            common: $common,
            everyday: include_str!(concat!("words/", $name, "/everyday.txt")),
            ordinary: include_str!(concat!("words/", $name, "/ordinary.txt")),
            tells: OnceLock::new(),
        }
    };
}

/// English first: a text too short to tell counts as that.
static LANGUAGES: [Language; 4] = [
    language!(COMMON, "english"),
    language!(include_str!("words/german/common.txt"), "german"),
    language!(include_str!("words/french/common.txt"), "french"),
    language!(include_str!("words/spanish/common.txt"), "spanish"),
];

/// Which languages have a word as a common one, a bit for each.
static COMMON_IN: LazyLock<HashMap<&str, u8>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for (n, language) in LANGUAGES.iter().enumerate() {
        for word in language.common.split_whitespace() {
            *all.entry(word).or_default() |= 1 << n;
        }
    }
    all
});

static COMMON_PAIRS_SET: LazyLock<HashSet<&str>> =
    LazyLock::new(|| COMMON_PAIRS.split_whitespace().collect());

impl Language {
    /// Which of [`LANGUAGES`] these texts are in.
    fn of<'t>(texts: impl Iterator<Item = &'t str>) -> Option<usize> {
        let mut found = [0usize; LANGUAGES.len()];
        let mut words = 0usize;
        let mut room = String::new();
        for text in texts {
            each_word(text, &mut room, |_, key, _| {
                words += 1;
                let bits = COMMON_IN.get(key).copied().unwrap_or_default();
                for (n, found) in found.iter_mut().enumerate() {
                    *found += usize::from(bits >> n & 1 == 1);
                }
            });
        }
        if words < LANGUAGE_WORDS {
            return Some(0);
        }
        let most = found.iter().copied().max().unwrap_or_default();
        let enough = most as f64 >= words as f64 * LEAST_COMMON;
        found.iter().position(|&n| n == most).filter(|_| enough)
    }

    fn tells(&self) -> &HashMap<&'static str, Tells> {
        self.tells.get_or_init(|| {
            let list =
                |words: &'static str, tells| words.split_whitespace().map(move |w| (w, tells));
            list(self.ordinary, Tells::Some)
                .chain(list(self.everyday, Tells::Little))
                .collect()
        })
    }
}

/// How much a word tells about a scene, apart from how rare it is in the
/// chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tells {
    Little,
    Some,
    Much,
}

impl Tells {
    fn weight(self) -> f64 {
        match self {
            Tells::Little => 0.3,
            Tells::Some => 0.6,
            Tells::Much => 1.0,
        }
    }
}

/// One word of the query.
struct Word {
    /// Where it stands: which of the query's texts, and the place in it.
    text: usize,
    at: Range<usize>,
    weight: f64,
    tells: Tells,
    /// How much it is worth, once it is known how rare it is.
    value: f64,
    /// It is rare enough in this chat to bring a message back.
    rare: bool,
}

struct Query<'a> {
    texts: [&'a str; 2],
    words: Vec<Word>,
    by_key: HashMap<String, usize>,
    level: Level,
    /// One of [`LANGUAGES`].
    language: Option<usize>,
    /// The worth of all words of each text.
    whole: [f64; 2],
}

/// A message that matched, with the words it has.
struct Hit {
    line: usize,
    score: f64,
    words: Vec<usize>,
}

impl<'a> Query<'a> {
    fn new(texts: [&'a str; 2], lines: &[Line], level: Level) -> Query<'a> {
        let last = &lines[lines.len().saturating_sub(LANGUAGE_LINES)..];
        let chat = last.iter().map(|l| l.text.as_str());
        let language = Language::of(texts.into_iter().chain(chat));
        let tells_of = language.map(|n| (1u8 << n, LANGUAGES[n].tells()));
        let mut q = Query {
            texts,
            words: Vec::new(),
            by_key: HashMap::new(),
            level,
            language,
            whole: [0.0; 2],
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
                let common = COMMON_PAIRS_SET.contains(key)
                    || COMMON_IN
                        .get(key)
                        .is_some_and(|bits| tells_of.is_none_or(|(bit, _)| bits & bit != 0));
                if !use_it || common || q.by_key.contains_key(key) {
                    return;
                }
                // Hiragana alone is mostly grammar.
                let hiragana = key.chars().all(|c| matches!(c, '\u{3041}'..='\u{309F}'));
                let listed = tells_of.and_then(|(_, tells)| tells.get(key).copied());
                let tells = listed.unwrap_or(if hiragana { Tells::Some } else { Tells::Much });
                q.by_key.insert(key.to_string(), q.words.len());
                q.words.push(Word {
                    text: n,
                    at,
                    weight: if n == 0 { 1.0 } else { REPLY_WEIGHT },
                    tells,
                    value: 0.0,
                    rare: false,
                });
            });
        }
        q
    }

    /// The messages that match well enough, best first. Leaves only the
    /// words that count in the query.
    fn rank(&mut self, lines: &[Line], before: Option<i64>) -> Vec<Hit> {
        if self.words.is_empty() || lines.is_empty() {
            return Vec::new();
        }
        let n = lines.len();
        let n_out = lines.iter().filter(|l| !l.in_prompt).count();
        // A word in more messages than this says nothing in this chat. Of a
        // telling one those in the prompt do not count: a scene about someone
        // is when what was said of them earlier matters.
        let most = (n / 8).max(5);
        let most_telling = self.level.most(n);
        let mut in_lines = vec![0usize; self.words.len()];
        // The same without the messages in the prompt.
        let mut outside = vec![0usize; self.words.len()];
        let tells: Vec<Tells> = self.words.iter().map(|w| w.tells).collect();
        let too_common = |w: usize, all: usize, outside: usize| match tells[w] {
            Tells::Much => outside > most_telling,
            _ => all > most,
        };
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
            let itself = before == Some(line.id);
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
            let mut drop_some = false;
            for (_, w, _) in &found[from..] {
                in_lines[*w] += 1;
                outside[*w] += usize::from(!line.in_prompt);
                drop_some |= too_common(*w, in_lines[*w], outside[*w]);
            }
            // Not looked for in the rest of a long chat.
            if drop_some {
                self.by_key
                    .retain(|_, w| !too_common(*w, in_lines[*w], outside[*w]));
            }
            if line.in_prompt {
                found.truncate(from);
            }
        }
        let idf = |w: usize| {
            // A word that is nowhere is worth no more than one that is there
            // once, or a short chat would find nothing.
            let df = in_lines[w].max(1) as f64;
            ((n as f64 - df + 0.5) / (df + 0.5) + 1.0).ln()
        };
        for (w, word) in self.words.iter_mut().enumerate() {
            let df = in_lines[w];
            if too_common(w, df, outside[w]) {
                continue;
            }
            word.value = word.tells.weight() * idf(w);
            // The newest messages count too, so an ordinary word the scene is
            // about now is not rare. A name stays one.
            word.rare = match word.tells {
                Tells::Much => outside[w] <= self.level.few(n_out),
                Tells::Some => df <= (n / 100).max(5),
                Tells::Little => false,
            };
            // A pair that is nowhere in the chat mostly spans two words.
            let pair =
                word.at.len() > 1 && self.texts[word.text][word.at.clone()].chars().all(is_cjk);
            if df > 0 || !pair {
                self.whole[word.text] += word.value;
            }
        }
        let mut used: Vec<usize> = (0..self.words.len())
            .filter(|&w| in_lines[w] > 0 && !too_common(w, in_lines[w], outside[w]))
            .collect();
        let worth = |w: usize| self.words[w].weight * self.words[w].value;
        used.sort_by(|&a, &b| worth(b).total_cmp(&worth(a)).then(a.cmp(&b)));
        used.truncate(MAX_WORDS);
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
            let score = self.words[w].weight * self.words[w].value * tf * 2.2 / (tf + long);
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
        hits.retain(|h| self.says_enough(&h.words));
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.line.cmp(&b.line)));
        let least = hits.first().map_or(0.0, |h| h.score * LEAST_OF_BEST);
        hits.retain(|h| h.score >= least);
        hits
    }

    /// Whether these words of the query are reason enough to bring back the
    /// message that has them. Nearly any two texts share some words, so one
    /// telling word has to be a good part of the user's message, and an
    /// ordinary one most of it; two telling words are always enough. The
    /// reply before is long and not the user's, so it needs both.
    fn says_enough(&self, words: &[usize]) -> bool {
        [0, 1].into_iter().any(|text| {
            let (mut telling, mut rare, mut part) = (0, false, 0.0);
            for w in words.iter().map(|&w| &self.words[w]) {
                if w.text == text {
                    telling += usize::from(w.rare && w.tells == Tells::Much);
                    rare |= w.rare;
                    part += w.value;
                }
            }
            let part = part / self.whole[text].max(f64::MIN_POSITIVE);
            let (least_telling, least_ordinary) = (self.level.telling(), self.level.ordinary());
            if text == 1 {
                telling > 1 && part >= LEAST_REPLY
            } else if self.language.is_some() && telling > 0 {
                telling > 1 && part >= least_telling * PAIR || part >= least_telling
            } else {
                rare && (part >= least_ordinary || telling > 2 && part >= least_telling)
            }
        })
    }

    /// The words of the query that count and are in `text`.
    fn words_in(&self, text: &str, own: bool) -> Vec<usize> {
        let mut words = Vec::new();
        each_word(text, &mut String::new(), |_, key, _| {
            if let Some(&w) = self.by_key.get(key)
                && !(own && self.words[w].text == 1)
                && !words.contains(&w)
            {
                words.push(w);
            }
        });
        words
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
            in_prompt: false,
        };
        texts.iter().enumerate().map(line).collect()
    }

    const ROOM: Limits = Limits {
        level: Level::Balanced,
        messages: 4,
        tokens: 2000,
    };

    fn found(newest: &str, before: &str, lines: &[Line], limits: Limits) -> Vec<Recalled> {
        let own = |l: &&Line| !before.is_empty() && l.text == before;
        let ask = Ask {
            newest,
            before,
            before_id: lines.iter().find(own).map(|l| l.id),
        };
        let same = |l: &Line| l.text.clone();
        recall(ask, lines, limits, &same, &estimate_tokens)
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

    /// 240 messages of a scene in ordinary prose, no two the same.
    fn prose() -> Vec<Line> {
        let who = ["Mira", "The old man", "Her brother", "A guard", "The woman"];
        let does = [
            "sat down by the window and poured a glass of water",
            "opened the door, shook the rain from a coat and laughed",
            "looked at the road, where a horse was waiting in the cold",
            "slept badly, and said good morning without a smile",
            "answered in a low voice that there was no time left",
            "took a chair, put the letter on the table and sighed",
            "walked across the room to the fire and warmed both hands",
        ];
        let and = [
            "It was a quiet evening.",
            "The matter was not over.",
            "Dinner would be late again.",
            "Nobody in the house spoke.",
            "Outside, the wind was rising.",
            "Tomorrow they had to leave early.",
            "There were fresh flowers in the garden.",
            "A dog barked somewhere in the village.",
        ];
        let text = |i: usize| format!("{} {}. {}", who[i % 5], does[i % 7], and[i % 8]);
        let texts: Vec<String> = (0..240).map(text).collect();
        lines(&texts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    #[test]
    fn ordinary_turns_bring_nothing_back() {
        let mut l = prose();
        // Rare in the chat, and still nothing to come back for.
        l[3].text = "She yawned, drank her coffee and nodded at the glass.".into();
        l[4].text = "I grab my phone, shrug and close the door behind me.".into();
        let before = "Mira walks to the window. The evening is cold, and her brother has not \
                      come home. \"Shall we have dinner?\" she asks, and pours you some water.";
        for turn in [
            "I open the door and walk in.",
            "Good morning! Did you sleep well?",
            "Fine, tomorrow then.",
            "I pour a glass of water.",
            "I yawn and nod. \"Coffee first,\" I say.",
            "She smiles and nods slowly.",
            "I sit down on the chair by the window and look at my phone.",
            "I shrug. \"Whatever you want, darling.\"",
            "I grab my coat and follow you out into the rain, laughing.",
            "I lean against the wall, arms crossed, and wait for your answer.",
        ] {
            assert_eq!(numbers(turn, before, &l), [0usize; 0], "{turn}");
        }
        // Among the same prose, what the chat is about does come back.
        l[7].text.push_str(" She hid the locket under the bridge.");
        l[9].text.push_str(" The ring was a present from the king.");
        l[11].text.push_str(" He hid the key in the clock.");
        for (turn, number) in [
            ("Do you still have that locket?", 8),
            (
                "I sit down and take your hand. \"Tell me about the locket.\"",
                8,
            ),
            ("Where is the ring?", 10),
            ("Do you still have my key?", 12),
        ] {
            assert_eq!(numbers(turn, before, &l), [number], "{turn}");
        }
        // One ordinary word in a message about other things does not count.
        let turn = "I ring the bell, wait at the gate and count the windows of the tower.";
        assert_eq!(numbers(turn, before, &l), [0usize; 0]);
    }

    #[test]
    fn what_the_scene_is_about_now_is_no_rare_word() {
        let mut l = chat(&["They passed a tavern.", "It rained."]);
        assert_eq!(numbers("That tavern?", "", &l), [1]);
        for line in &mut l[150..] {
            line.text = "The tavern is full.".into();
            line.in_prompt = true;
        }
        assert_eq!(numbers("That tavern?", "", &l), [0usize; 0]);
        // What the prompt has does not come back either.
        l[199].text = "A locket.".into();
        assert_eq!(numbers("The locket?", "", &l), [0usize; 0]);
    }

    /// Ordinary narration, 19 words and up a line.
    const NARRATION: [&str; 6] = [
        "I lean back against the wall and let out a long breath, watching the rain run down the glass.",
        "My coat is still wet from the walk, and I hang it over the back of the chair to dry.",
        "\"You look tired,\" I say, and I push the second cup across the table to you.",
        "For a while I just listen to the sounds of the street outside, the wheels and the voices.",
        "I rub my shoulder where the strap of the bag has left a sore mark, and I try to smile.",
        "Then I pull my chair a little closer and lower my voice so nobody at the bar can hear us.",
    ];

    fn at(level: Level, newest: &str, lines: &[Line]) -> Vec<usize> {
        let r = found(newest, "", lines, Limits { level, ..ROOM });
        r.iter().map(|r| r.number).collect()
    }

    #[test]
    fn the_level_sets_how_long_a_message_a_name_is_found_in() {
        let mut l = prose();
        l[4].text = "Aldric swore he would return to the mill before winter.".into();
        l[8].text = "She hid the silver locket under the old bridge.".into();
        for (ask, number) in [
            ("What became of Aldric?", 5),
            ("Do you still have the locket?", 9),
        ] {
            // How many lines of narration come first, and which levels find it.
            for (lines, finds) in [(0, 0b111), (3, 0b110), (6, 0b100)] {
                let newest = format!("{} {ask}", NARRATION[..lines].join(" "));
                for (n, level) in [Level::Quiet, Level::Balanced, Level::Eager]
                    .into_iter()
                    .enumerate()
                {
                    let got = at(level, &newest, &l);
                    let want = finds >> n & 1 == 1;
                    assert_eq!(got.contains(&number), want, "{level:?}, {newest}: {got:?}");
                }
            }
        }
        assert_eq!(Level::from_name("eager"), Some(Level::Eager));
        assert_eq!(Level::from_name("loud"), None);
    }

    #[test]
    fn a_name_keeps_working_while_the_scene_is_about_it() {
        let mut l = prose();
        for i in 0..8 {
            l[3 + 5 * i].text.push_str(" Aldric laughed.");
        }
        for level in [Level::Quiet, Level::Balanced, Level::Eager] {
            assert!(!at(level, "What became of Aldric?", &l).is_empty());
        }
        for line in &mut l[220..] {
            line.text = "We spoke of Aldric again.".into();
            line.in_prompt = true;
        }
        for level in [Level::Quiet, Level::Balanced, Level::Eager] {
            let got = at(level, "What became of Aldric?", &l);
            assert!(!got.is_empty() && got.iter().all(|n| *n <= 220), "{got:?}");
        }
    }

    #[test]
    fn a_name_in_many_messages_is_found_the_longest_on_eager() {
        const LEVELS: [Level; 3] = [Level::Quiet, Level::Balanced, Level::Eager];
        // How many messages can have a name, in chats of 60 to 200 messages
        // with the last 40 in the prompt.
        for (n, most) in [(60, [7, 7, 12]), (100, [8, 12, 20]), (200, [8, 12, 24])] {
            for (level, most) in LEVELS.into_iter().zip(most) {
                for (has, finds) in [(most, true), (most + 1, false)] {
                    let mut l = prose();
                    l.truncate(n);
                    l[n - 40..].iter_mut().for_each(|l| l.in_prompt = true);
                    for line in &mut l[..has] {
                        line.text.push_str(" Aldric laughed.");
                    }
                    let got = at(level, "What became of Aldric?", &l);
                    assert_eq!(!got.is_empty(), finds, "{level:?}, {has} of {n}: {got:?}");
                }
            }
        }
    }

    #[test]
    fn a_long_scene_about_a_name_does_not_end_it() {
        for n in [60, 100, 200] {
            let mut l = prose();
            l.truncate(n);
            l[3].text = "Aldric swore he would return to the mill before winter.".into();
            // Everything the prompt has is about him.
            for line in &mut l[n - 40..] {
                line.text.push_str(" We spoke of Aldric.");
                line.in_prompt = true;
            }
            for level in [Level::Quiet, Level::Balanced, Level::Eager] {
                assert_eq!(
                    at(level, "What became of Aldric?", &l),
                    [4],
                    "{level:?}, {n}"
                );
            }
            // An ordinary word the scene is about is still not rare.
            l[3].text = "The ring was a present from the king.".into();
            for line in &mut l[n - 40..] {
                line.text.push_str(" We spoke of the ring.");
            }
            assert_eq!(at(Level::Eager, "The ring?", &l), [0usize; 0]);
        }
    }

    #[test]
    fn german_french_and_spanish_have_their_own_lists() {
        for (filler, fact, asks) in [
            (
                "Er ging langsam durch den Raum und sah aus dem Fenster auf die Straße.",
                "Sie versteckte das silberne Medaillon unter der alten Brücke.",
                [
                    "Hast du das Medaillon noch?",
                    "Ich setze mich an den Tisch und sehe dich lange an. Was ist aus dem Medaillon geworden?",
                ],
            ),
            (
                "Il marcha lentement dans la chambre et regarda la rue par la fenêtre.",
                "Elle cacha le médaillon d'argent sous le vieux pont.",
                [
                    "Tu as toujours le médaillon ?",
                    "Je m'assieds à la table et je te regarde longtemps. Où est donc le médaillon ?",
                ],
            ),
            (
                "Él caminó despacio por la habitación y miró la calle desde la ventana.",
                "Ella escondió el relicario de plata bajo el puente viejo.",
                [
                    "¿Todavía tienes el relicario?",
                    "Me siento a la mesa y te miro durante mucho tiempo. ¿Dónde está el relicario?",
                ],
            ),
        ] {
            let mut l = chat(&[fact]);
            l[1..].iter_mut().for_each(|l| l.text = filler.into());
            l[1].text = NARRATION[0].into();
            for ask in asks {
                assert_eq!(at(Level::Balanced, ask, &l), [1], "{ask}");
            }
            // The words around it bring nothing back.
            let rest = asks[1].split_once(". ").unwrap().0;
            assert_eq!(at(Level::Balanced, rest, &l), [0usize; 0], "{rest}");
        }
    }

    #[test]
    fn languages_without_a_word_list_need_a_closer_match() {
        let filler = "Hän käveli hitaasti huoneen läpi ja katsoi ikkunasta kadulle.";
        let mut l = chat(&["Hän piilotti hopeisen medaljongin vanhan sillan alle."]);
        l[1..].iter_mut().for_each(|l| l.text = filler.into());
        assert_eq!(numbers("Missä medaljongin?", "", &l), [1]);
        let turn = "Istun pöydän ääreen, juon kahvini loppuun ja mietin vanhan talon tarinoita.";
        assert_eq!(numbers(turn, "", &l), [0usize; 0]);
    }

    #[test]
    fn macros_run_before_the_text_is_cut() {
        let pad = "before ".repeat(300);
        let hidden = "x ".repeat(300);
        let l = chat(&[
            &format!("{pad} the locket {{{{// SECRET {hidden}}}}} after"),
            "{{// the lighthouse}} hello",
        ]);
        let expand = |l: &Line| crate::expand(&crate::Input::default(), &l.text, l.id as u64);
        let of = |newest| {
            let ask = Ask {
                newest,
                ..Ask::default()
            };
            recall(ask, &l, ROOM, &expand, &estimate_tokens)
        };
        let r = of("The locket?");
        assert!(r[0].excerpt.contains("the locket") && !r[0].excerpt.contains("SECRET"));
        assert!(!r[0].excerpt.contains("{{"), "{}", r[0].excerpt);
        // What matched is no part of the message.
        assert!(of("The lighthouse?").is_empty());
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
        // The first eight are in one more message.
        let l = chat(&[&names.join(" "), &names[..8].join(" ")]);
        let r = found(&names.join(" "), "", &l, ROOM);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].number, &r[0].words[..]), (1, &names[8..]));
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
        let l = chat(&["We met in the CHÂTEAU.", "A nai\u{308}ve plan."]);
        let r = found("The chateau again?", "", &l, ROOM);
        assert_eq!((r[0].number, r[0].words[0].as_str()), (1, "chateau"));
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
