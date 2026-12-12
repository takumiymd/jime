//! Cost corrections learned from example sentences.
//!
//! `jime train` converts sentences whose correct spelling is known. Where JIME is
//! wrong, it lowers the cost of what the right sentence used and raises the cost of
//! what JIME picked (an averaged structured perceptron). The result,
//! `data/learned_costs.tsv`, is compiled in and added to the hand-written costs.
//! Each line is one correction:
//!
//! - `w  reading surface pos delta`: one word (紙 read かみ).
//! - `p  previous next delta`: one word after another (毎週 then 日曜日). An empty
//!   previous word is the start of the sentence, an empty next word the end.
//! - `c  noun particle verb delta`: a noun, its particle and the word they attach
//!   to (髪 を 切る), like the hand-written table in `collocation.rs`. An empty
//!   particle is a dropped one (設定 変える).
//! - `q  Pos next delta`: a word after a part of speech (解いて after a verb stem).
//! - `r  previous Pos delta`: a part of speech after a word (a verb after を). `q`
//!   and `r` carry over to word pairs never seen in training.
//! - `b  Pos band delta`: every word of a part of speech in a cost band (see
//!   [`crate::lexicon::cost_band`]).
//! - `k  Pos Pos delta`: one part of speech after another, on top of the
//!   hand-written costs in `grammar.rs`.
//! - `h  earlier later delta`: a content word with one of the two content words
//!   before it, whatever stands between them (ピクルス … 瓶, お金 … 買える). Both
//!   are dictionary forms.

use crate::grammar::Pos;
use crate::lexicon::COST_BANDS;
use crate::rerank::TokenSpan;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static BUILTIN_DISABLED: AtomicBool = AtomicBool::new(false);
static GLOBAL: OnceLock<LearnedCosts> = OnceLock::new();

/// Turns off the shipped corrections. Training calls this before anything loads
/// the lexicon, so it learns from the hand-written costs alone.
pub fn disable_builtin() {
    BUILTIN_DISABLED.store(true, Ordering::SeqCst);
}

/// One learned correction's key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feature {
    Word(String, String, Pos),
    Pair(String, String),
    Colloc(String, String, String),
    PosNext(Pos, String),
    PrevPos(String, Pos),
    Band(Pos, u8),
    PosPos(Pos, Pos),
    Trigger(String, String),
}

/// A fast hash for the tables and the dictionary, which are looked up at every
/// lattice step. Their keys come from the shipped files, so the default hasher's
/// flood protection isn't needed.
#[derive(Default)]
pub struct FastHasher(u64);

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.add(n as u64);
    }

    fn write_u32(&mut self, n: u32) {
        self.add(n as u64);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

impl FastHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

#[derive(Default)]
pub struct LearnedCosts {
    /// reading → (surface, part of speech, delta)
    words: FastMap<String, Vec<(String, Pos, i32)>>,
    /// Ids for the words the pair and collocation tables mention, so a lookup
    /// in the lattice is one hash of two or three numbers.
    ids: FastMap<String, u32>,
    names: Vec<String>,
    /// (previous, next) → delta
    pairs: FastMap<(u32, u32), i32>,
    /// (noun, particle, lemma) → delta
    collocs: FastMap<(u32, u32, u32), i32>,
    /// (previous part of speech, next) and (previous, next part of speech) → delta
    pos_next: FastMap<(u8, u32), i32>,
    prev_pos: FastMap<(u32, u8), i32>,
    /// [part of speech][cost band] → delta; empty when there are none.
    bands: Vec<i32>,
    /// [previous part of speech][next part of speech] → delta; empty when there are none.
    pos_pos: Vec<i32>,
    /// (earlier content word, later content word) → delta
    triggers: FastMap<(u32, u32), i32>,
}

/// How many content words back a trigger looks.
pub const TRIGGER_WINDOW: usize = 2;

/// In a path's window of earlier content words: no word yet, and a word the
/// tables don't mention (it fills its place but matches nothing).
pub const NO_TOPIC: u32 = u32::MAX;
pub const UNKNOWN_TOPIC: u32 = u32::MAX - 1;

const POS_COUNT: usize = Pos::ALL.len();

impl LearnedCosts {
    /// The shipped corrections, or the file named by `JIME_LEARNED` in their place,
    /// so a file written by `jime train --out` can be tried before it is built in.
    pub fn global() -> &'static LearnedCosts {
        GLOBAL.get_or_init(|| {
            if BUILTIN_DISABLED.load(Ordering::SeqCst) {
                return LearnedCosts::default();
            }
            if !cfg!(test) {
                if let Some(path) = std::env::var_os("JIME_LEARNED") {
                    match std::fs::read_to_string(&path) {
                        Ok(text) => return LearnedCosts::parse(&text),
                        Err(e) => eprintln!(
                            "JIME_LEARNED: {}: {}; using the built-in corrections",
                            path.to_string_lossy(),
                            e
                        ),
                    }
                }
            }
            LearnedCosts::parse(include_str!("../data/learned_costs.tsv"))
        })
    }

    pub fn parse(text: &str) -> Self {
        let mut out = LearnedCosts::default();
        let mut counts = [0usize; 4];
        for line in text.lines() {
            match line.as_bytes().first() {
                Some(b'w') => counts[0] += 1,
                Some(b'p') => counts[1] += 1,
                Some(b'c') => counts[2] += 1,
                Some(b'q' | b'r') => counts[3] += 1,
                _ => {}
            }
        }
        out.words.reserve(counts[0]);
        out.pairs.reserve(counts[1]);
        out.collocs.reserve(counts[2]);
        out.ids.reserve(counts[1] / 2 + counts[2]);
        for line in text.lines() {
            let mut f = line.split('\t');
            let (kind, a, b) = (f.next(), f.next(), f.next());
            let (c, d) = (f.next(), f.next());
            let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                continue;
            };
            match (kind, d) {
                (Some("w"), Some(d)) => {
                    if let (Some(pos), Ok(delta)) = (Pos::from_name(c), d.parse()) {
                        out.add_word(a, b, pos, delta);
                    }
                }
                (Some("p"), None) => {
                    if let Ok(delta) = c.parse::<i32>() {
                        let key = (out.intern(a), out.intern(b));
                        *out.pairs.entry(key).or_default() += delta;
                    }
                }
                (Some("c"), Some(d)) => {
                    if let Ok(delta) = d.parse::<i32>() {
                        let key = (out.intern(a), out.intern(b), out.intern(c));
                        *out.collocs.entry(key).or_default() += delta;
                    }
                }
                (Some("q"), None) => {
                    if let (Some(pos), Ok(delta)) = (Pos::from_name(a), c.parse::<i32>()) {
                        out.add(&Feature::PosNext(pos, b.to_string()), delta);
                    }
                }
                (Some("r"), None) => {
                    if let (Some(pos), Ok(delta)) = (Pos::from_name(b), c.parse::<i32>()) {
                        out.add(&Feature::PrevPos(a.to_string(), pos), delta);
                    }
                }
                (Some("b"), None) => {
                    if let (Some(pos), Ok(band), Ok(delta)) =
                        (Pos::from_name(a), b.parse::<u8>(), c.parse::<i32>())
                    {
                        out.add(&Feature::Band(pos, band), delta);
                    }
                }
                (Some("k"), None) => {
                    if let (Some(prev), Some(next), Ok(delta)) =
                        (Pos::from_name(a), Pos::from_name(b), c.parse::<i32>())
                    {
                        out.add(&Feature::PosPos(prev, next), delta);
                    }
                }
                (Some("h"), None) => {
                    if let Ok(delta) = c.parse::<i32>() {
                        out.add(&Feature::Trigger(a.to_string(), b.to_string()), delta);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn intern(&mut self, text: &str) -> u32 {
        if let Some(&id) = self.ids.get(text) {
            return id;
        }
        let id = self.names.len() as u32;
        self.names.push(text.to_string());
        self.ids.insert(text.to_string(), id);
        id
    }

    fn add_word(&mut self, reading: &str, surface: &str, pos: Pos, delta: i32) {
        let list = match self.words.get_mut(reading) {
            Some(list) => list,
            None => self.words.entry(reading.to_string()).or_default(),
        };
        match list.iter_mut().find(|(s, p, _)| s == surface && *p == pos) {
            Some(e) => e.2 += delta,
            None => list.push((surface.to_string(), pos, delta)),
        }
    }

    pub fn len(&self) -> usize {
        self.words.values().map(Vec::len).sum::<usize>()
            + self.pairs.len()
            + self.collocs.len()
            + self.pos_next.len()
            + self.prev_pos.len()
            + self.bands.iter().filter(|d| **d != 0).count()
            + self.pos_pos.iter().filter(|d| **d != 0).count()
            + self.triggers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn add(&mut self, feature: &Feature, delta: i32) {
        match feature {
            Feature::Word(r, s, pos) => self.add_word(r, s, *pos, delta),
            Feature::Pair(prev, next) => {
                let key = (self.intern(prev), self.intern(next));
                *self.pairs.entry(key).or_default() += delta;
            }
            Feature::Colloc(noun, particle, lemma) => {
                let key = (self.intern(noun), self.intern(particle), self.intern(lemma));
                *self.collocs.entry(key).or_default() += delta;
            }
            Feature::PosNext(pos, next) => {
                let key = (*pos as u8, self.intern(next));
                *self.pos_next.entry(key).or_default() += delta;
            }
            Feature::PrevPos(prev, pos) => {
                let key = (self.intern(prev), *pos as u8);
                *self.prev_pos.entry(key).or_default() += delta;
            }
            Feature::Band(pos, band) => {
                if self.bands.is_empty() {
                    self.bands = vec![0; POS_COUNT * COST_BANDS];
                }
                let band = (*band as usize).min(COST_BANDS - 1);
                self.bands[*pos as usize * COST_BANDS + band] += delta;
            }
            Feature::PosPos(prev, next) => {
                if self.pos_pos.is_empty() {
                    self.pos_pos = vec![0; POS_COUNT * POS_COUNT];
                }
                self.pos_pos[*prev as usize * POS_COUNT + *next as usize] += delta;
            }
            Feature::Trigger(earlier, later) => {
                let key = (self.intern(earlier), self.intern(later));
                *self.triggers.entry(key).or_default() += delta;
            }
        }
    }

    pub fn has_triggers(&self) -> bool {
        !self.triggers.is_empty()
    }

    /// The correction for content word `later` with `earlier` among the content
    /// words before it, both as ids from [`LearnedCosts::id`].
    pub fn trigger_ids(&self, earlier: u32, later: u32) -> i32 {
        self.triggers.get(&(earlier, later)).copied().unwrap_or(0)
    }

    pub fn has_bands(&self) -> bool {
        !self.bands.is_empty()
    }

    pub fn band(&self, pos: Pos, band: u8) -> i32 {
        if self.bands.is_empty() {
            return 0;
        }
        self.bands[pos as usize * COST_BANDS + (band as usize).min(COST_BANDS - 1)]
    }

    pub fn pos_pos(&self, prev: Pos, next: Pos) -> i32 {
        if self.pos_pos.is_empty() {
            return 0;
        }
        self.pos_pos[prev as usize * POS_COUNT + next as usize]
    }

    /// Every word correction, by reading: (surface, part of speech, delta).
    pub fn words(&self) -> impl Iterator<Item = (&str, &[(String, Pos, i32)])> {
        self.words.iter().map(|(r, l)| (r.as_str(), l.as_slice()))
    }

    pub fn has_reading(&self, reading: &str) -> bool {
        self.words.contains_key(reading)
    }

    pub fn word(&self, reading: &str, surface: &str, pos: Pos) -> i32 {
        self.words.get(reading).map_or(0, |list| {
            list.iter()
                .find(|(s, p, _)| s == surface && *p == pos)
                .map_or(0, |e| e.2)
        })
    }

    /// The id the pair and collocation tables use for `text`, if they mention it.
    /// The empty text is the start or end of the sentence.
    pub fn id(&self, text: &str) -> Option<u32> {
        if self.ids.is_empty() {
            return None;
        }
        self.ids.get(text).copied()
    }

    pub fn pair_ids(&self, prev: Option<u32>, next: Option<u32>) -> i32 {
        match (prev, next) {
            (Some(p), Some(n)) => self.pairs.get(&(p, n)).copied().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn pair(&self, prev: &str, next: &str) -> i32 {
        self.pair_ids(self.id(prev), self.id(next))
    }

    /// The corrections for `next` after a word of part of speech `prev_pos`, and for
    /// a word of part of speech `next_pos` after `prev`.
    pub fn pos_pair_ids(
        &self,
        prev_pos: Pos,
        prev: Option<u32>,
        next_pos: Pos,
        next: Option<u32>,
    ) -> i32 {
        let a = next.map_or(0, |n| {
            self.pos_next
                .get(&(prev_pos as u8, n))
                .copied()
                .unwrap_or(0)
        });
        let b = prev.map_or(0, |p| {
            self.prev_pos
                .get(&(p, next_pos as u8))
                .copied()
                .unwrap_or(0)
        });
        a + b
    }

    pub fn colloc_ids(&self, noun: Option<u32>, particle: Option<u32>, lemma: Option<u32>) -> i32 {
        match (noun, particle, lemma) {
            (Some(n), Some(p), Some(l)) => self.collocs.get(&(n, p, l)).copied().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn weight(&self, feature: &Feature) -> i32 {
        match feature {
            Feature::Word(r, s, pos) => self.word(r, s, *pos),
            Feature::Pair(prev, next) => self.pair(prev, next),
            Feature::Colloc(noun, particle, lemma) => {
                self.colloc_ids(self.id(noun), self.id(particle), self.id(lemma))
            }
            Feature::PosNext(pos, next) => self.id(next).map_or(0, |n| {
                self.pos_next.get(&(*pos as u8, n)).copied().unwrap_or(0)
            }),
            Feature::PrevPos(prev, pos) => self.id(prev).map_or(0, |p| {
                self.prev_pos.get(&(p, *pos as u8)).copied().unwrap_or(0)
            }),
            Feature::Band(pos, band) => self.band(*pos, *band),
            Feature::PosPos(prev, next) => self.pos_pos(*prev, *next),
            Feature::Trigger(earlier, later) => match (self.id(earlier), self.id(later)) {
                (Some(e), Some(l)) => self.trigger_ids(e, l),
                _ => 0,
            },
        }
    }

    pub fn to_tsv(&self) -> String {
        let name = |id: &u32| self.names[*id as usize].clone();
        let mut rows: Vec<(Feature, i32)> = Vec::new();
        for (r, list) in &self.words {
            for (s, pos, d) in list {
                rows.push((Feature::Word(r.clone(), s.clone(), *pos), *d));
            }
        }
        for ((prev, next), d) in &self.pairs {
            rows.push((Feature::Pair(name(prev), name(next)), *d));
        }
        for ((noun, particle, lemma), d) in &self.collocs {
            rows.push((Feature::Colloc(name(noun), name(particle), name(lemma)), *d));
        }
        for ((pos, next), d) in &self.pos_next {
            rows.push((Feature::PosNext(Pos::ALL[*pos as usize], name(next)), *d));
        }
        for ((prev, pos), d) in &self.prev_pos {
            rows.push((Feature::PrevPos(name(prev), Pos::ALL[*pos as usize]), *d));
        }
        for (i, d) in self.bands.iter().enumerate().filter(|(_, d)| **d != 0) {
            let band = (i % COST_BANDS) as u8;
            rows.push((Feature::Band(Pos::ALL[i / COST_BANDS], band), *d));
        }
        for (i, d) in self.pos_pos.iter().enumerate().filter(|(_, d)| **d != 0) {
            let (prev, next) = (Pos::ALL[i / POS_COUNT], Pos::ALL[i % POS_COUNT]);
            rows.push((Feature::PosPos(prev, next), *d));
        }
        for ((earlier, later), d) in &self.triggers {
            rows.push((Feature::Trigger(name(earlier), name(later)), *d));
        }
        rows.sort();
        let mut out = String::new();
        for (f, d) in rows {
            let line = match f {
                Feature::Word(r, s, pos) => format!("w\t{}\t{}\t{:?}\t{}\n", r, s, pos, d),
                Feature::Pair(prev, next) => format!("p\t{}\t{}\t{}\n", prev, next, d),
                Feature::Colloc(n, p, l) => format!("c\t{}\t{}\t{}\t{}\n", n, p, l, d),
                Feature::PosNext(pos, next) => format!("q\t{:?}\t{}\t{}\n", pos, next, d),
                Feature::PrevPos(prev, pos) => format!("r\t{}\t{:?}\t{}\n", prev, pos, d),
                Feature::Band(pos, band) => format!("b\t{:?}\t{}\t{}\n", pos, band, d),
                Feature::PosPos(prev, next) => format!("k\t{:?}\t{:?}\t{}\n", prev, next, d),
                Feature::Trigger(earlier, later) => format!("h\t{}\t{}\t{}\n", earlier, later, d),
            };
            out.push_str(&line);
        }
        out
    }
}

/// Whether a word can take a noun+particle in front of it (髪を+切る).
pub fn takes_collocation(pos: Pos) -> bool {
    matches!(
        pos,
        Pos::VerbRentai
            | Pos::VerbTeForm
            | Pos::VerbRenyokei
            | Pos::VerbMizen
            | Pos::VerbKatei
            | Pos::Adjective
            | Pos::AdjectiveKu
            | Pos::Noun
            | Pos::NounSahen
            | Pos::FormalNoun
            | Pos::Counter
            | Pos::AuxiliaryTe
    )
}

/// Tracks the last noun and the particle after it, which collocations look at.
/// `noun` and `particle` describe the path before `pos`/`surface`; this moves
/// them past that word.
pub fn advance_context<'a>(
    noun: &mut Option<&'a str>,
    particle: &mut Option<&'a str>,
    pos: Pos,
    surface: &'a str,
) {
    match pos {
        Pos::Noun | Pos::NounSahen | Pos::ProperNoun | Pos::Pronoun | Pos::TemporalNoun => {
            *noun = Some(surface);
            *particle = None;
        }
        // A counted amount (二羽) pairs with words like a noun; a bare unit
        // (橋 read きょう) doesn't, so 今日の話 isn't 橋の端.
        Pos::Counter => {
            let counted = surface
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || crate::converter::NUMBER_CHARS.contains(c));
            *noun = counted.then_some(surface);
            *particle = None;
        }
        Pos::ParticleCase | Pos::ParticleBind => {
            if noun.is_some() {
                *particle = Some(surface);
            }
        }
        Pos::VerbRentai
        | Pos::VerbTeForm
        | Pos::VerbRenyokei
        | Pos::VerbMizen
        | Pos::VerbKatei
        | Pos::ParticleConj
        | Pos::Punctuation => {
            *noun = None;
            *particle = None;
        }
        _ => {}
    }
}

/// Whether a word counts as a content word for triggers: nouns, verbs and
/// adjectives, which carry what a sentence is about.
pub fn is_topic_word(pos: Pos) -> bool {
    matches!(
        pos,
        Pos::Noun
            | Pos::NounSahen
            | Pos::NounNa
            | Pos::ProperNoun
            | Pos::TemporalNoun
            | Pos::VerbRentai
            | Pos::VerbTeForm
            | Pos::VerbRenyokei
            | Pos::VerbMizen
            | Pos::VerbKatei
            | Pos::Adjective
            | Pos::AdjectiveKu
    )
}

/// The corrections a path uses, in the same way the converter applies them: one
/// list per word, then one for the end of the sentence.
pub fn path_features_by_word(tokens: &[TokenSpan]) -> Vec<Vec<Feature>> {
    let mut out = Vec::with_capacity(tokens.len() + 1);
    let mut prev = "";
    let mut prev_pos = Pos::Bos;
    let (mut noun, mut particle): (Option<&str>, Option<&str>) = (None, None);
    let mut topics: Vec<&str> = Vec::new();
    for t in tokens {
        let mut word = Vec::with_capacity(10);
        word.push(Feature::Word(t.reading.clone(), t.surface.clone(), t.pos));
        word.push(Feature::Band(t.pos, t.band));
        word.push(Feature::PosPos(prev_pos, t.pos));
        word.push(Feature::Pair(prev.to_string(), t.surface.clone()));
        // Punctuation follows the text as typed, so it is left out of these.
        if t.pos != Pos::Punctuation && prev_pos != Pos::Punctuation {
            word.push(Feature::PosNext(prev_pos, t.surface.clone()));
            word.push(Feature::PrevPos(prev.to_string(), t.pos));
        }
        if takes_collocation(t.pos) {
            if let Some(n) = noun {
                let p = particle.unwrap_or_default().to_string();
                word.push(Feature::Colloc(n.to_string(), p, t.lemma.clone()));
            }
        }
        if is_topic_word(t.pos) {
            for earlier in topics.iter().rev().take(TRIGGER_WINDOW) {
                word.push(Feature::Trigger(earlier.to_string(), t.lemma.clone()));
            }
            topics.push(&t.lemma);
        }
        advance_context(&mut noun, &mut particle, t.pos, &t.surface);
        prev = &t.surface;
        prev_pos = t.pos;
        out.push(word);
    }
    out.push(vec![
        Feature::Pair(prev.to_string(), String::new()),
        Feature::PrevPos(prev.to_string(), Pos::Eos),
        Feature::PosPos(prev_pos, Pos::Eos),
    ]);
    out
}

pub fn path_features(tokens: &[TokenSpan]) -> Vec<Feature> {
    path_features_by_word(tokens)
        .into_iter()
        .flatten()
        .collect()
}
