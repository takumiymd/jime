use crate::collocation::{collocation_bonus, modifier_collocation_bonus};
use crate::grammar::{connection_cost, Pos};
use crate::history::{HistoryStore, UserHistory};
use crate::kana::{
    hiragana_to_katakana, is_hiragana_char, is_katakana_char, is_single_mora_hiragana,
    single_mora_candidates, to_fullwidth_ascii, to_halfwidth_katakana,
};
use crate::kanaformer::Kanaformer;
use crate::learned::{
    advance_context, is_topic_word, takes_collocation, LearnedCosts, NO_TOPIC, TRIGGER_WINDOW,
    UNKNOWN_TOPIC,
};
use crate::lexicon::{cost_band, kana_vowel, LexEntry, Lexicon};
use crate::rerank::{SentenceReranker, TokenSpan};
use crate::romaji::{
    expand_reading_variants, romaji_to_hiragana, spells_n_as_nn, tech_term_surface,
    typed_tech_readings,
};
use std::collections::HashSet;
use std::sync::{Arc, MutexGuard};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub surface: String,
    pub reading: String,
    pub label: String,
    pub cost: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub reading: String,
    pub candidates: Vec<Candidate>,
    pub selected: usize,
}

impl Segment {
    pub fn current_surface(&self) -> &str {
        self.candidates
            .get(self.selected)
            .map(|c| c.surface.as_str())
            .unwrap_or(&self.reading)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionResult {
    pub input_reading: String,
    pub normalized_reading: String,
    pub segments: Vec<Segment>,
    pub active_segment: usize,
    pub sentence_candidates: Vec<String>,
}

impl ConversionResult {
    pub fn surface(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.current_surface())
            .collect::<Vec<_>>()
            .join("")
    }
}

/// Extra cost for an English tech-term surface ("Rust") when the user typed its
/// katakana reading ("rasuto"), so ordinary words like ラスト win.
const TECH_TERM_NOT_TYPED_PENALTY: i32 = 300;

/// The most a word steps back when the user picked another word with its reading.
/// Strong collocations (雨が降る) still outweigh it.
const PICK_RIVAL_MAX: i32 = 300;

/// How many of the cheapest dictionary entries per reading enter the lattice, on
/// top of words the user has picked. Readings like いけ and あい have many verb
/// forms and names, so fewer would leave out 池 and 愛.
const LATTICE_ENTRIES_PER_READING: usize = 12;

/// Paths kept per position in the lattice, after dropping ones that would go on
/// exactly like a cheaper one.
const BEAM_WIDTH: usize = 10;

const MODEL_CHOICES: usize = 8;
/// What a nat of Kanaformer's surprise adds to a sentence's cost.
const MODEL_NAT: f32 = 400.0;
/// The lattice's cost is weighted `LATTICE_SHARE + SHORT_READING_SHARE / kana` next to the
/// model's, since short readings give the model little to go on (yajirushi → →). Chosen on
/// the practice sets and the anchors.
const LATTICE_SHARE: f32 = 1.0;
const SHORT_READING_SHARE: f32 = 10.0;

/// Cost of each content word in a reading, so one real word beats a split into
/// two cheap ones (教育, not 今日+行く; 見直す, not 皆+押す).
const CONTENT_WORD_COST: i32 = 90;

/// Extra cost for a one-kana noun (歯, 胃, 字) not followed by a particle. They
/// read naturally as 歯が, 字を, but bare they split words: 背負い is not 初+胃.
const ONE_KANA_NOUN_ALONE: i32 = 150;

/// More for one that starts the reading: there a bare one-kana noun is usually a
/// particle or ending that continues committed text (歯+世界一周 is は世界一周, 手+くれた
/// is てくれた).
const ONE_KANA_NOUN_AT_START: i32 = 450;

fn is_one_kana_noun(t: &TokenSpan) -> bool {
    t.pos == Pos::Noun && t.surface != t.reading && is_single_mora_hiragana(&t.reading)
}

fn is_one_kana_noun_entry(e: &LexEntry) -> bool {
    e.pos == Pos::Noun && e.surface != e.reading && is_single_mora_hiragana(&e.reading)
}

fn is_one_kana_numeral(e: &LexEntry) -> bool {
    let mut chars = e.surface.chars();
    chars.next().is_some_and(|c| NUMBER_CHARS.contains(c))
        && chars.next().is_none()
        && is_single_mora_hiragana(&e.reading)
}

/// Extra cost for a number typed in kana that starts with a bare numeral (九 in 九円).
/// Numerals are cheap so long numbers stay whole, but alone they would beat words.
const NUMBER_START_COST: i32 = 80;

/// True for a counted word that starts with a numeral: 九, 五回, 3人.
fn starts_with_numeral(surface: &str) -> bool {
    surface.chars().next().is_some_and(|c| {
        c.is_ascii_digit() || "０１２３４５６７８９一二三四五六七八九十百千".contains(c)
    })
}

fn is_content_word(pos: Pos) -> bool {
    !matches!(
        pos,
        Pos::ParticleCase
            | Pos::ParticleBind
            | Pos::ParticleConj
            | Pos::ParticleFinal
            | Pos::AuxiliaryMasu
            | Pos::AuxiliaryTe
            | Pos::AuxiliaryCopula
            | Pos::AuxiliaryVoice
            | Pos::Punctuation
            | Pos::Bos
            | Pos::Eos
    )
}

/// Small vowels, which make a foreign sound or stretch the kana before them.
const SMALL_VOWELS: [char; 5] = ['ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ'];

/// Kana that never start a word: small kana and the long-vowel mark.
const SPAN_NEVER_STARTS: [char; 10] = ['ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ゃ', 'ゅ', 'ょ', 'ゎ', 'ー'];

/// Cost of a kana span kept whole around a small vowel. Each extra kana costs more
/// than a particle, so particles and さん stay outside: ヴァレンティナさんが.
const SOUND_SPAN_BASE: i32 = 100;
const SOUND_SPAN_PER_CHAR: i32 = 140;
const MAX_SOUND_SPAN: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SmallVowel {
    /// Same vowel as the kana before: ねぇ, すごぉい.
    Stretched,
    /// Another vowel, or ゔ: てぃ, ふぁ, ゔぁ. Only loanwords and names have these.
    Foreign,
}

fn small_vowel_sound(chars: &[char], i: usize) -> Option<SmallVowel> {
    let c = chars[i];
    if c == 'ゔ' {
        return Some(SmallVowel::Foreign);
    }
    // A long-vowel mark inside a word is how loanwords and names are spelled
    // (すーじー, となー); casual words that use it (あー, いやー) are in the dictionary.
    // Next to い it stretches an adjective instead: すごーい, かわいー.
    if c == 'ー' {
        if i == 0 || !is_hiragana_char(chars[i - 1]) || chars[i - 1] == 'っ' {
            return None;
        }
        let stretched = chars[i - 1] == 'い' || chars.get(i + 1) == Some(&'い');
        return Some(if stretched {
            SmallVowel::Stretched
        } else {
            SmallVowel::Foreign
        });
    }
    if !SMALL_VOWELS.contains(&c) || i == 0 {
        return None;
    }
    if kana_vowel(chars[i - 1]).is_some() && kana_vowel(chars[i - 1]) == kana_vowel(c) {
        Some(SmallVowel::Stretched)
    } else {
        Some(SmallVowel::Foreign)
    }
}

/// Kana-only candidate forms, listed after every other candidate.
const TRANSLITERATION_LABELS: [&str; 5] =
    ["カタカナ", "ひらがな", "半角カタカナ", "英数", "全角英数"];

#[derive(Clone)]
struct LatticeEdge {
    end: usize,
    entry: LexEntry,
}

/// A word made up for the lattice (a number, a stray kana, a katakana span), with
/// the learned corrections for it applied.
fn made_entry(
    reading: &str,
    surface: String,
    pos: Pos,
    base_cost: i32,
    learned: &LearnedCosts,
) -> LexEntry {
    let band = cost_band(base_cost);
    LexEntry {
        reading: reading.to_string(),
        cost: base_cost + learned.word(reading, &surface, pos) + learned.band(pos, band),
        lemma: surface.clone(),
        surface,
        pos,
        band,
    }
}

/// How a lattice search runs. The shipped word corrections are already in the
/// lexicon's costs; training's own are applied while the lattice is built
/// (`dynamic_words`).
struct Search<'a> {
    learned: &'a LearnedCosts,
    dynamic_words: bool,
    /// Keep only paths that spell this text.
    target: Option<&'a str>,
    /// With `target`: set to how many bytes of it the longest path spelled.
    furthest: Option<&'a std::cell::Cell<usize>>,
}

impl Search<'static> {
    fn normal() -> Self {
        Search {
            learned: LearnedCosts::global(),
            dynamic_words: false,
            target: None,
            furthest: None,
        }
    }
}

struct PathNode<'e> {
    entry: &'e LexEntry,
    step_cost: i32,
    prev: u32,
}

const NO_NODE: u32 = u32::MAX;

/// A hash of the text a path spells (FNV-1a, continued word by word), to tell
/// paths that spell the same text from ones that don't.
const TEXT_HASH_START: u64 = 0xcbf2_9ce4_8422_2325;

fn extend_text_hash(mut text_hash: u64, surface: &str) -> u64 {
    for b in surface.bytes() {
        text_hash ^= b as u64;
        text_hash = text_hash.wrapping_mul(0x0100_0000_01b3);
    }
    text_hash
}

fn path_tokens(nodes: &[PathNode], mut node: u32) -> Vec<TokenSpan> {
    let mut out = Vec::new();
    while node != NO_NODE {
        let p = &nodes[node as usize];
        out.push(TokenSpan {
            reading: p.entry.reading.clone(),
            surface: p.entry.surface.clone(),
            lemma: p.entry.lemma.clone(),
            pos: p.entry.pos,
            band: p.entry.band,
            step_cost: p.step_cost,
        });
        node = p.prev;
    }
    out.reverse();
    out
}

#[derive(Clone, Copy)]
struct BeamState<'e> {
    cost: i32,
    surface_len: usize,
    /// Ids of the last word, noun and particle in the learned tables.
    surface_id: Option<u32>,
    noun_id: Option<u32>,
    particle_id: Option<u32>,
    last_pos: Pos,
    /// The path's last word in the search's node list ([`NO_NODE`] at the start).
    node: u32,
    text_hash: u64,
    last_noun: Option<&'e str>,
    last_particle: Option<&'e str>,
    /// Ids of the latest content words, latest first, for triggers.
    topics: [u32; TRIGGER_WINDOW],
}

pub struct Converter {
    history: Arc<HistoryStore>,
    reranker: SentenceReranker,
}

impl Default for Converter {
    fn default() -> Self {
        Self::new()
    }
}

impl Converter {
    pub fn new() -> Self {
        Self {
            history: HistoryStore::shared(),
            reranker: SentenceReranker::new(),
        }
    }

    /// A converter with no user history and no external scorer, for reproducible results.
    pub fn isolated() -> Self {
        Self {
            history: HistoryStore::in_memory(),
            reranker: SentenceReranker::in_process(),
        }
    }

    pub fn with_history(history: Arc<HistoryStore>) -> Self {
        Self {
            history,
            reranker: SentenceReranker::new(),
        }
    }

    pub fn history(&self) -> MutexGuard<'_, UserHistory> {
        self.history.lock()
    }

    pub fn history_mut(&mut self) -> MutexGuard<'_, UserHistory> {
        self.history.lock()
    }

    pub fn save_history(&self) {
        self.history.save();
    }

    pub fn convert_romaji(&self, romaji: &str) -> ConversionResult {
        let hira = romaji_to_hiragana(romaji);
        self.convert_hiragana(&hira, Some(romaji))
    }

    pub fn convert_hiragana(&self, hira: &str, raw_romaji: Option<&str>) -> ConversionResult {
        self.convert_after("", hira, raw_romaji)
    }

    /// Converts `hira` typed after `context`, the text before the cursor, which only
    /// Kanaformer reads (its last [`crate::kanaformer::MAX_CONTEXT`] characters).
    pub fn convert_after(
        &self,
        context: &str,
        hira: &str,
        raw_romaji: Option<&str>,
    ) -> ConversionResult {
        if hira.is_empty() {
            return ConversionResult {
                input_reading: String::new(),
                normalized_reading: String::new(),
                segments: Vec::new(),
                active_segment: 0,
                sentence_candidates: Vec::new(),
            };
        }

        if is_single_mora_hiragana(hira) {
            let mora_cands = single_mora_candidates(hira);
            let mut candidates: Vec<Candidate> = mora_cands
                .into_iter()
                .map(|mc| Candidate {
                    surface: mc.surface,
                    reading: mc.reading,
                    label: mc.label.to_string(),
                    cost: mc.cost,
                })
                .collect();

            if let Some(raw) = raw_romaji {
                if !raw.is_empty() && raw.is_ascii() {
                    candidates.push(Candidate {
                        surface: raw.to_string(),
                        reading: hira.to_string(),
                        label: "英数".to_string(),
                        cost: 2200,
                    });
                    candidates.push(Candidate {
                        surface: to_fullwidth_ascii(raw),
                        reading: hira.to_string(),
                        label: "全角英数".to_string(),
                        cost: 2250,
                    });
                }
            }

            let sentence_candidates = candidates.iter().map(|c| c.surface.clone()).collect();
            return ConversionResult {
                input_reading: hira.to_string(),
                normalized_reading: hira.to_string(),
                segments: vec![Segment {
                    reading: hira.to_string(),
                    candidates,
                    selected: 0,
                }],
                active_segment: 0,
                sentence_candidates,
            };
        }

        // ん+vowel → ん+な-row only repairs romaji typing ("minna"); kana typed as
        // kana, or by someone who writes ん as "nn", means what it says.
        let nasal_repairs = raw_romaji.is_some_and(|raw| !spells_n_as_nn(raw));
        let variants = expand_reading_variants(hira, nasal_repairs);
        let typed_terms = raw_romaji.map(typed_tech_readings).unwrap_or_default();
        let hist = self.history.lock();
        let mut all_beams: Vec<(i32, String, Vec<TokenSpan>)> = Vec::new();

        let search = Search::normal();
        for (variant_reading, variant_penalty) in &variants {
            let beams = self.search_lattice(
                &hist,
                variant_reading,
                *variant_penalty,
                &typed_terms,
                &search,
            );
            for (cost, tokens) in beams {
                all_beams.push((cost, variant_reading.clone(), tokens));
            }
        }

        all_beams.sort_by_key(|(c, _, _)| *c);
        let consulted = Kanaformer::global().is_some_and(|model| {
            self.consult(
                model,
                &hist,
                &typed_terms,
                context,
                &variants,
                &mut all_beams,
            )
        });
        if !consulted {
            self.rescore(&hist, &typed_terms, &mut all_beams);
        }

        if all_beams.is_empty() {
            let kata = hiragana_to_katakana(hira);
            let candidates = vec![
                Candidate {
                    surface: hira.to_string(),
                    reading: hira.to_string(),
                    label: "ひらがな".to_string(),
                    cost: 100,
                },
                Candidate {
                    surface: kata.clone(),
                    reading: hira.to_string(),
                    label: "カタカナ".to_string(),
                    cost: 120,
                },
            ];
            return ConversionResult {
                input_reading: hira.to_string(),
                normalized_reading: hira.to_string(),
                segments: vec![Segment {
                    reading: hira.to_string(),
                    candidates,
                    selected: 0,
                }],
                active_segment: 0,
                sentence_candidates: vec![hira.to_string(), kata],
            };
        }

        let (_, best_reading, best_tokens) = &all_beams[0];
        let mut segments = self.build_segments(best_tokens, raw_romaji);
        for seg in &mut segments {
            prefer_picked(&hist, seg);
        }

        let mut sentence_candidates = Vec::new();
        let mut seen_sentences = HashSet::new();
        for (rank, (_, _, toks)) in all_beams.iter().enumerate() {
            if rank > 0 && is_fragmented(toks) {
                continue;
            }
            let s: String = toks.iter().map(|t| t.surface.as_str()).collect();
            if seen_sentences.insert(s.clone()) {
                sentence_candidates.push(s);
                if sentence_candidates.len() >= 8 {
                    break;
                }
            }
        }
        // A segment the user's pick was put first in changes the sentence shown;
        // list that sentence first too.
        let shown: String = segments.iter().map(|s| s.current_surface()).collect();
        if sentence_candidates.first() != Some(&shown) {
            sentence_candidates.retain(|s| s != &shown);
            sentence_candidates.insert(0, shown.clone());
            seen_sentences.insert(shown);
        }
        let kata_full = hiragana_to_katakana(best_reading);
        if seen_sentences.insert(kata_full.clone()) {
            sentence_candidates.push(kata_full);
        }
        if seen_sentences.insert(best_reading.clone()) {
            sentence_candidates.push(best_reading.clone());
        }

        if segments.len() == 1 {
            let seg = &mut segments[0];
            let mut existing: HashSet<String> =
                seg.candidates.iter().map(|c| c.surface.clone()).collect();
            let mut beam_extras = Vec::new();
            for (idx, sc) in sentence_candidates.iter().enumerate() {
                if existing.insert(sc.clone()) {
                    beam_extras.push(Candidate {
                        surface: sc.clone(),
                        reading: seg.reading.clone(),
                        label: "文候補".to_string(),
                        cost: 300 + (idx as i32) * 10,
                    });
                }
            }
            if !beam_extras.is_empty() {
                let insert_at = seg
                    .candidates
                    .iter()
                    .skip(1)
                    .position(|c| TRANSLITERATION_LABELS.contains(&c.label.as_str()))
                    .map_or(seg.candidates.len(), |i| i + 1);
                seg.candidates.splice(insert_at..insert_at, beam_extras);
            }
        }

        ConversionResult {
            input_reading: hira.to_string(),
            normalized_reading: best_reading.clone(),
            segments,
            active_segment: 0,
            sentence_candidates,
        }
    }

    /// Lets Kanaformer choose: its own sentence, spelled with JIME's words, and the
    /// lattice's best few are ranked by how likely it finds each. Sentences it didn't look
    /// at stay behind those it did. `false` when the reading is too long for it.
    #[allow(clippy::too_many_arguments)]
    fn consult(
        &self,
        model: &Kanaformer,
        hist: &UserHistory,
        typed_terms: &HashSet<&str>,
        context: &str,
        variants: &[(String, i32)],
        beams: &mut Vec<(i32, String, Vec<TokenSpan>)>,
    ) -> bool {
        // The reading the lattice settled on: typed romaji repaired (minna, koohii).
        let Some((best, settled, first)) = beams.first().map(|(c, r, t)| (*c, r.clone(), t)) else {
            return false;
        };
        let Some(reading) = model.read(context, &kana_as_typed(first)) else {
            return false;
        };
        let mut top = open_choices(hist, typed_terms, beams, MODEL_CHOICES);
        let texts: Vec<&str> = top.iter().map(String::as_str).collect();
        let choice = model.choose(&reading, &texts);
        let (own, mut surprise) = (choice.own, choice.surprise);
        if !own.is_empty() && !top.contains(&own) {
            let search = Search {
                target: Some(&own),
                ..Search::normal()
            };
            let found: Option<(i32, String, Vec<TokenSpan>)> = variants
                .iter()
                .flat_map(|(v, penalty)| {
                    self.search_lattice(hist, v, *penalty, typed_terms, &search)
                        .into_iter()
                        .map(move |(c, tokens)| (c, v.clone(), tokens))
                })
                .min_by_key(|(c, _, _)| *c);
            beams.push(
                found.unwrap_or_else(|| (best, settled.clone(), loose_tokens(&own, &settled))),
            );
            if open_choices(hist, typed_terms, beams, beams.len()).contains(&own) {
                top.push(own);
                surprise.push(choice.own_surprise);
            }
        }
        if top.len() < 2 {
            return true;
        }
        let least = surprise.iter().copied().fold(f32::INFINITY, f32::min);
        let share = LATTICE_SHARE + SHORT_READING_SHARE / settled.chars().count() as f32;
        let (mut scored, rest): (Vec<_>, Vec<_>) = std::mem::take(beams)
            .into_iter()
            .partition(|(_, _, tokens)| top.contains(&spelling(tokens)));
        for (cost, _, tokens) in &mut scored {
            let i = top.iter().position(|s| *s == spelling(tokens)).unwrap_or(0);
            *cost =
                ((*cost - best) as f32 * share + (surprise[i] - least) * MODEL_NAT).round() as i32;
        }
        scored.sort_by_key(|(c, _, _)| *c);
        let mut seen = HashSet::new();
        scored.retain(|(_, _, tokens)| seen.insert(spelling(tokens)));
        scored.extend(rest);
        *beams = scored;
        true
    }

    /// When Kanaformer didn't choose (no model, or a reading too long for it), lets the
    /// optional external scorer reorder the best few sentences. Sentences it didn't look
    /// at stay behind those it did.
    fn rescore(
        &self,
        hist: &UserHistory,
        typed_terms: &HashSet<&str>,
        beams: &mut Vec<(i32, String, Vec<TokenSpan>)>,
    ) {
        let top = open_choices(
            hist,
            typed_terms,
            beams,
            crate::rerank::EXTERNAL_SCORER_TOP_N,
        );
        if top.len() < 2 {
            return;
        }
        let Some(extra) = self.reranker.costs(&top) else {
            return;
        };
        let (mut scored, rest): (Vec<_>, Vec<_>) = std::mem::take(beams)
            .into_iter()
            .partition(|(_, _, tokens)| top.contains(&spelling(tokens)));
        for (cost, _, tokens) in &mut scored {
            let sentence = spelling(tokens);
            *cost += top
                .iter()
                .position(|s| *s == sentence)
                .map_or(0, |i| extra[i]);
        }
        scored.sort_by_key(|(c, _, _)| *c);
        scored.extend(rest);
        *beams = scored;
    }

    /// The best whole-sentence paths for `hira` with their total cost, cheapest
    /// first, before candidates are grouped into segments. For debugging scores.
    pub fn explain(&self, hira: &str, raw_romaji: Option<&str>) -> Vec<(i32, Vec<TokenSpan>)> {
        let nasal_repairs = raw_romaji.is_some_and(|raw| !spells_n_as_nn(raw));
        let typed_terms = raw_romaji.map(typed_tech_readings).unwrap_or_default();
        let hist = self.history.lock();
        let search = Search::normal();
        let mut all = Vec::new();
        for (variant_reading, variant_penalty) in expand_reading_variants(hira, nasal_repairs) {
            all.extend(self.search_lattice(
                &hist,
                &variant_reading,
                variant_penalty,
                &typed_terms,
                &search,
            ));
        }
        all.sort_by_key(|(c, _)| *c);
        all
    }

    /// The cheapest path that spells `target` for kana `hira`, with its total cost,
    /// scored like [`Converter::explain`] scores its paths. `None` when JIME's words
    /// can't spell `target`.
    pub fn explain_target(
        &self,
        hira: &str,
        raw_romaji: Option<&str>,
        target: &str,
    ) -> Option<(i32, Vec<TokenSpan>)> {
        let nasal_repairs = raw_romaji.is_some_and(|raw| !spells_n_as_nn(raw));
        let typed_terms = raw_romaji.map(typed_tech_readings).unwrap_or_default();
        let hist = self.history.lock();
        let search = Search {
            target: Some(target),
            ..Search::normal()
        };
        expand_reading_variants(hira, nasal_repairs)
            .into_iter()
            .flat_map(|(reading, penalty)| {
                self.search_lattice(&hist, &reading, penalty, &typed_terms, &search)
            })
            .min_by_key(|(c, _)| *c)
    }

    /// How many bytes of `target` JIME's words can spell from the start of `hira`:
    /// all of it when the text is reachable, otherwise up to where a word or form
    /// is missing.
    pub fn reachable_prefix(&self, hira: &str, target: &str) -> usize {
        let furthest = std::cell::Cell::new(0);
        let hist = self.history.lock();
        let search = Search {
            target: Some(target),
            furthest: Some(&furthest),
            ..Search::normal()
        };
        for (reading, penalty) in expand_reading_variants(hira, false) {
            self.search_lattice(&hist, &reading, penalty, &HashSet::new(), &search);
        }
        furthest.get()
    }

    /// The cheapest path for kana `hira` under the corrections `learned`, limited to
    /// paths that spell `target` if given. For `jime train`, which first calls
    /// [`crate::learned::disable_builtin`] so the shipped corrections don't count too.
    pub fn best_path(
        &self,
        hira: &str,
        raw_romaji: Option<&str>,
        learned: &LearnedCosts,
        target: Option<&str>,
    ) -> Option<Vec<TokenSpan>> {
        self.best_paths(hira, raw_romaji, learned, target)
            .into_iter()
            .next()
            .map(|(_, tokens)| tokens)
    }

    /// Like [`Converter::best_path`], but every path the search ended with and its
    /// cost, cheapest first.
    pub fn best_paths(
        &self,
        hira: &str,
        raw_romaji: Option<&str>,
        learned: &LearnedCosts,
        target: Option<&str>,
    ) -> Vec<(i32, Vec<TokenSpan>)> {
        let nasal_repairs = raw_romaji.is_some_and(|raw| !spells_n_as_nn(raw));
        let typed_terms = raw_romaji.map(typed_tech_readings).unwrap_or_default();
        let hist = self.history.lock();
        let search = Search {
            learned,
            dynamic_words: true,
            target,
            furthest: None,
        };
        let mut all: Vec<(i32, Vec<TokenSpan>)> = expand_reading_variants(hira, nasal_repairs)
            .into_iter()
            .flat_map(|(reading, penalty)| {
                self.search_lattice(&hist, &reading, penalty, &typed_terms, &search)
            })
            .collect();
        all.sort_by_key(|(c, _)| *c);
        all
    }

    pub fn resize_segment(
        &self,
        result: &mut ConversionResult,
        seg_idx: usize,
        delta_chars: isize,
    ) {
        if seg_idx >= result.segments.len() || delta_chars == 0 {
            return;
        }
        let cur_chars: Vec<char> = result.segments[seg_idx].reading.chars().collect();
        let new_len = (cur_chars.len() as isize + delta_chars).max(1) as usize;
        let tail_reading: String = result.segments[seg_idx..]
            .iter()
            .map(|s| s.reading.as_str())
            .collect();
        let tail_chars: Vec<char> = tail_reading.chars().collect();
        if new_len > tail_chars.len() || new_len == cur_chars.len() {
            return;
        }

        let head_part: String = tail_chars[..new_len].iter().collect();
        let rest_part: String = tail_chars[new_len..].iter().collect();

        let mut head_seg = self.build_single_segment(&head_part);
        prefer_picked(&self.history.lock(), &mut head_seg);
        result.segments.truncate(seg_idx);
        result.segments.push(head_seg);

        if !rest_part.is_empty() {
            let rest_conv = self.convert_hiragana(&rest_part, None);
            result.segments.extend(rest_conv.segments);
        }
    }

    /// `typed_terms` holds readings of tech terms the user spelled in English
    /// (see `typed_tech_readings`); other tech-term matches rank below Japanese words.
    fn build_edges(
        &self,
        hist: &UserHistory,
        reading: &str,
        typed_terms: &HashSet<&str>,
        search: &Search,
    ) -> Vec<Vec<LatticeEdge>> {
        let lex = Lexicon::global();
        let learned = search.learned;
        let n = reading.len();
        let mut edges_at: Vec<Vec<LatticeEdge>> = vec![Vec::new(); n];
        let max_len = lex.max_reading_bytes().max(24);

        let chars: Vec<char> = reading.chars().collect();
        let char_indices: Vec<usize> = reading
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(n))
            .collect();

        for (ci, &start) in char_indices.iter().enumerate() {
            if start >= n {
                break;
            }
            for &end in &char_indices[ci + 1..] {
                if end - start > max_len {
                    break;
                }
                let sub = &reading[start..end];
                for custom in hist.custom_entries_for(sub) {
                    edges_at[start].push(LatticeEdge { end, entry: custom });
                }
                let is_single_char = end == char_indices[ci + 1];
                let reweighted: Vec<LexEntry>;
                let found = lex.lookup(sub);
                let entries = if search.dynamic_words
                    && !found.is_empty()
                    && (learned.has_bands() || learned.has_reading(sub))
                {
                    let mut v = found.to_vec();
                    for e in &mut v {
                        e.cost += learned.word(&e.reading, &e.surface, e.pos)
                            + learned.band(e.pos, e.band);
                    }
                    v.sort_by_key(|e| e.cost);
                    reweighted = v;
                    &reweighted[..]
                } else {
                    found
                };
                let demoted_term = tech_term_surface(sub).filter(|_| !typed_terms.contains(sub));
                let picked = hist.learned_surfaces(sub);
                let best_cost = entries.first().map(|e| e.cost);
                // A picked word costs no more than the reading's first choice, and the
                // others step back by twice the gap it had to close. A rare pick (拓海
                // over 巧み) needs that to win inside a sentence; one among near-equals
                // (紙 over 髪) moves little and leaves the choice to context.
                let rival_penalty = match (picked, best_cost) {
                    (Some(picks), Some(best)) => entries
                        .iter()
                        .filter(|e| picks.contains_key(&e.surface))
                        .map(|e| 2 * (e.cost - best))
                        .max()
                        .unwrap_or(0)
                        .clamp(0, PICK_RIVAL_MAX),
                    _ => 0,
                };
                // Training's search for the right path sees every word, so it can learn
                // to raise one the limit hides (池 behind the forms of 行く for いけ).
                let limit = if search.target.is_some() {
                    usize::MAX
                } else {
                    LATTICE_ENTRIES_PER_READING
                };
                for (rank, entry) in entries.iter().enumerate() {
                    let is_learned = picked.is_some_and(|m| m.contains_key(&entry.surface));
                    if rank >= limit && !is_learned {
                        if picked.is_none() {
                            break;
                        }
                        continue;
                    }
                    let mut adjusted = entry.clone();
                    if is_learned {
                        if let Some(best) = best_cost {
                            adjusted.cost = adjusted.cost.min(best);
                        }
                    } else {
                        adjusted.cost += rival_penalty;
                    }
                    if demoted_term == Some(entry.surface.as_str()) {
                        adjusted.cost += TECH_TERM_NOT_TYPED_PENALTY;
                    }
                    if is_single_char
                        && adjusted.surface != sub
                        && matches!(adjusted.pos, Pos::Noun | Pos::VerbMizen)
                    {
                        adjusted.cost += 85;
                    }
                    edges_at[start].push(LatticeEdge {
                        end,
                        entry: adjusted,
                    });
                }
                if let Some(term_surface) = demoted_term {
                    if entries.iter().all(|e| e.surface == term_surface) {
                        let kata = hiragana_to_katakana(sub);
                        edges_at[start].push(LatticeEdge {
                            end,
                            entry: made_entry(sub, kata, Pos::Noun, 200, learned),
                        });
                    }
                }
            }

            if reading[start..].starts_with(|c: char| c.is_ascii_digit()) {
                let num_len = reading[start..]
                    .bytes()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                let num_end = start + num_len;
                let num_sub = &reading[start..num_end];
                edges_at[start].push(LatticeEdge {
                    end: num_end,
                    entry: made_entry(num_sub, num_sub.to_string(), Pos::Counter, 35, learned),
                });
            }

            let one_end = char_indices[ci + 1];
            let one_sub = &reading[start..one_end];
            if !edges_at[start]
                .iter()
                .any(|e| e.end == one_end && e.entry.surface == one_sub)
            {
                // A small vowel on its own is a scrap of てぃ or ねぇ; the spans below
                // keep it with its kana.
                let scrap = SMALL_VOWELS.contains(&chars[ci]);
                let cost = if scrap { 695 } else { 195 };
                edges_at[start].push(LatticeEdge {
                    end: one_end,
                    entry: made_entry(one_sub, one_sub.to_string(), Pos::Noun, cost, learned),
                });
            }

            // Words with a foreign sound (ゔぁ, てぃ, ふぁ: names like ヴァレンティナ) as one
            // katakana word, and words with a stretched vowel (すごぉい, ねぇ) as kana.
            if SPAN_NEVER_STARTS.contains(&chars[ci]) {
                continue;
            }
            let mut kind = None;
            for ce in ci + 1..=chars.len().min(ci + MAX_SOUND_SPAN) {
                let last = chars[ce - 1];
                if !is_hiragana_char(last) {
                    break;
                }
                if let Some(k) =
                    small_vowel_sound(&chars, ce - 1).filter(|_| ce - 1 > ci || last == 'ゔ')
                {
                    kind = kind.max(Some(k));
                }
                let Some(k) = kind else { continue };
                if chars.get(ce).is_some_and(|c| SPAN_NEVER_STARTS.contains(c)) {
                    continue;
                }
                let sub = &reading[start..char_indices[ce]];
                let surface = match k {
                    SmallVowel::Stretched => sub.to_string(),
                    SmallVowel::Foreign => hiragana_to_katakana(sub),
                };
                let cost = SOUND_SPAN_BASE + SOUND_SPAN_PER_CHAR * (ce - ci) as i32;
                edges_at[start].push(LatticeEdge {
                    end: char_indices[ce],
                    entry: made_entry(sub, surface, Pos::Noun, cost, learned),
                });
            }
        }

        edges_at
    }

    fn search_lattice(
        &self,
        hist: &UserHistory,
        reading: &str,
        base_penalty: i32,
        typed_terms: &HashSet<&str>,
        search: &Search,
    ) -> Vec<(i32, Vec<TokenSpan>)> {
        let n = reading.len();
        let edges_at = self.build_edges(hist, reading, typed_terms, search);
        let beam_width = BEAM_WIDTH;
        let learned = search.learned;
        let triggers = learned.has_triggers();
        let no_particle = learned.id("");
        // Every word a path takes, linked back to the word before it, so a state
        // carries one index instead of a copy of its whole path.
        let mut nodes: Vec<PathNode> = Vec::with_capacity(4096);
        let mut chart: Vec<Vec<BeamState>> = vec![Vec::new(); n + 1];

        chart[0].push(BeamState {
            cost: base_penalty,
            surface_len: 0,
            surface_id: learned.id(""),
            noun_id: None,
            particle_id: None,
            last_pos: Pos::Bos,
            node: NO_NODE,
            text_hash: TEXT_HASH_START,
            last_noun: None,
            last_particle: None,
            topics: [NO_TOPIC; TRIGGER_WINDOW],
        });

        for pos in 0..n {
            if chart[pos].is_empty() {
                continue;
            }
            // Edges only go forward, so this position's states are final now.
            let current_states = std::mem::take(&mut chart[pos]);
            for edge in &edges_at[pos] {
                let entry = &edge.entry;
                let next_id = learned.id(&entry.surface);
                let lemma_id = if takes_collocation(entry.pos) {
                    learned.id(&entry.lemma)
                } else {
                    None
                };
                // A content word's id for triggers; one the tables don't mention still
                // takes its place among the earlier content words.
                let topic_id = (triggers && is_topic_word(entry.pos))
                    .then(|| learned.id(&entry.lemma).unwrap_or(UNKNOWN_TOPIC));
                // What this word costs whatever comes before it.
                let edge_cost = entry.cost + hist.selection_bonus(&entry.reading, &entry.surface);
                // A number typed in kana (九+円, 五回, 2つ, 十五) pays once where it
                // starts, so a word with the same reading wins: 救援, 誤解, 前菜.
                let surface = entry.surface.as_str();
                let digit_first = surface
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || ('０'..='９').contains(&c));
                let all_numerals = surface.chars().all(|c| {
                    c.is_ascii_digit() || (NUMBER_CHARS.contains(c) && !"何数幾".contains(c))
                });
                let typed_number = ((entry.pos == Pos::Counter && starts_with_numeral(surface))
                    || digit_first
                    || all_numerals)
                    && entry.reading != surface;
                let content_word = is_content_word(entry.pos);
                let one_char = surface.chars().count() == 1 && surface != entry.reading;
                let mut text_hash_after = None;
                for st in &current_states {
                    if search
                        .target
                        .is_some_and(|t| !t[st.surface_len..].starts_with(surface))
                    {
                        continue;
                    }
                    let prev = (st.node != NO_NODE).then(|| &nodes[st.node as usize]);
                    let last_surface = prev.map_or("", |p| p.entry.surface.as_str());
                    let before_prev = prev
                        .filter(|p| p.prev != NO_NODE)
                        .map(|p| nodes[p.prev as usize].entry);
                    let mut step_cost = edge_cost + connection_cost(st.last_pos, entry.pos);
                    step_cost += learned.pos_pos(st.last_pos, entry.pos);
                    let mut topics = st.topics;
                    if let Some(topic) = topic_id {
                        if topic != UNKNOWN_TOPIC {
                            for &earlier in st.topics.iter().filter(|t| **t < UNKNOWN_TOPIC) {
                                step_cost += learned.trigger_ids(earlier, topic);
                            }
                        }
                        topics.rotate_right(1);
                        topics[0] = topic;
                    }
                    step_cost += learned.pair_ids(st.surface_id, next_id);
                    step_cost +=
                        learned.pos_pair_ids(st.last_pos, st.surface_id, entry.pos, next_id);
                    // A noun right before the word, particle dropped, counts as particle "":
                    // 設定変える, ご飯食べた.
                    let particle_id = if st.last_particle.is_some() {
                        st.particle_id
                    } else {
                        no_particle
                    };
                    step_cost += learned.colloc_ids(st.noun_id, particle_id, lemma_id);
                    step_cost += stray_counter_penalty(last_surface, st.last_pos, entry);
                    step_cost += attachment_cost(before_prev, last_surface, st.last_pos, entry);
                    if prev.is_some_and(|p| is_one_kana_noun_entry(p.entry))
                        && !matches!(entry.pos, Pos::ParticleCase | Pos::ParticleBind)
                    {
                        step_cost += ONE_KANA_NOUN_ALONE;
                        if before_prev.is_none() {
                            step_cost += ONE_KANA_NOUN_AT_START;
                        }
                    }
                    // The pieces of a number (二+十+五+秒) count as one word. 何, 数 and 幾
                    // don't start one: 数字 is not 数+時.
                    let number_part = entry.pos == Pos::Counter
                        && last_surface.chars().last().is_some_and(|c| {
                            c.is_ascii_digit()
                                || (NUMBER_CHARS.contains(c) && !"何数幾".contains(c))
                        });
                    // Likewise a bare numeral read as one kana (二 for に, 七 for な) that
                    // starts the reading and is not followed by more of a number.
                    if before_prev.is_none()
                        && prev.is_some_and(|p| is_one_kana_numeral(p.entry))
                        && !number_part
                        && !matches!(
                            entry.pos,
                            Pos::Counter | Pos::Suffix | Pos::ParticleCase | Pos::ParticleBind
                        )
                    {
                        step_cost += ONE_KANA_NOUN_AT_START;
                    }
                    if content_word && !number_part {
                        step_cost += CONTENT_WORD_COST;
                    }
                    if typed_number && !number_part {
                        step_cost += NUMBER_START_COST;
                    }

                    let mut hand = 0;
                    if let (Some(noun), Some(part)) = (st.last_noun, st.last_particle) {
                        if takes_collocation(entry.pos) {
                            hand += collocation_bonus(noun, part, &entry.lemma);
                            // Count a pair once when the surface is the lemma (端/端).
                            if entry.surface != entry.lemma {
                                hand += collocation_bonus(noun, part, surface);
                            }
                            hand += modifier_collocation_bonus(noun, part, surface);
                        }
                    }

                    if let Some(noun) = st.last_noun {
                        if st.last_particle.is_none() {
                            hand += modifier_collocation_bonus(noun, "", surface);
                            hand += collocation_bonus(noun, "", &entry.lemma);
                        }
                    }

                    if !last_surface.is_empty() {
                        hand += modifier_collocation_bonus(last_surface, "", surface);
                        if one_char && last_surface == surface {
                            step_cost += 280;
                        }
                    }
                    step_cost += hand;

                    let mut next_noun = st.last_noun;
                    let mut next_particle = st.last_particle;
                    advance_context(&mut next_noun, &mut next_particle, entry.pos, surface);
                    let id_of = |text: Option<&str>, old: Option<&str>, old_id| {
                        if text == old {
                            old_id
                        } else {
                            text.and_then(|t| learned.id(t))
                        }
                    };
                    let noun_id = id_of(next_noun, st.last_noun, st.noun_id);
                    let particle_id = id_of(next_particle, st.last_particle, st.particle_id);

                    let text_hash = match text_hash_after {
                        Some((from, text_hash)) if from == st.text_hash => text_hash,
                        _ => {
                            let text_hash = extend_text_hash(st.text_hash, surface);
                            text_hash_after = Some((st.text_hash, text_hash));
                            text_hash
                        }
                    };
                    nodes.push(PathNode {
                        entry,
                        step_cost,
                        prev: st.node,
                    });
                    if let Some(furthest) = search.furthest {
                        furthest.set(furthest.get().max(st.surface_len + surface.len()));
                    }
                    chart[edge.end].push(BeamState {
                        cost: st.cost + step_cost,
                        surface_len: st.surface_len + surface.len(),
                        surface_id: next_id,
                        noun_id,
                        particle_id,
                        last_pos: entry.pos,
                        node: (nodes.len() - 1) as u32,
                        text_hash,
                        last_noun: next_noun,
                        last_particle: next_particle,
                        topics,
                    });
                }
            }

            for bucket in chart.iter_mut().take(n + 1).skip(pos + 1) {
                if bucket.len() > beam_width * 2 {
                    bucket.sort_by_key(|b| b.cost);
                    let mut deduped: Vec<BeamState> = Vec::with_capacity(beam_width);
                    let mut seen = HashSet::with_capacity(beam_width * 2);
                    for b in bucket.drain(..) {
                        // Drop a path only if a cheaper one has the same text and the
                        // same context for later words. 携帯電話 and 携帯+電話 spell the
                        // same, but only the second can earn the 電話で話す bonus.
                        let same_future = (
                            b.text_hash,
                            nodes[b.node as usize].entry as *const LexEntry,
                            b.last_noun.map(str::as_ptr),
                            b.last_particle.map(str::as_ptr),
                            b.topics,
                        );
                        if seen.insert(same_future) {
                            deduped.push(b);
                            if deduped.len() >= beam_width {
                                break;
                            }
                        }
                    }
                    *bucket = deduped;
                }
            }
        }

        let mut finals = Vec::new();
        for b in chart[n].drain(..) {
            if search.target.is_some_and(|t| b.surface_len != t.len()) {
                continue;
            }
            let mut cost = b.cost;
            cost += learned.pair_ids(b.surface_id, learned.id(""));
            cost += learned.pos_pair_ids(b.last_pos, b.surface_id, Pos::Eos, None);
            cost += learned.pos_pos(b.last_pos, Pos::Eos);
            let tokens = path_tokens(&nodes, b.node);
            let last_surface = tokens.last().map_or("", |t| t.surface.as_str());
            // Ending on する's bare stem is rare: 会計士, 選択肢, not 会計+し, 選択+し.
            // Attributive な needs a noun after it: ヴァレンティナ, not ヴァレンティ+な.
            if (b.last_pos == Pos::AuxiliaryTe && last_surface == "し")
                || (b.last_pos == Pos::AuxiliaryCopula && last_surface == "な")
            {
                cost += 150;
            }
            // Nor on a one-kana noun after other words: 窓際, not 窓+胃.
            if tokens.len() > 1 && tokens.last().is_some_and(is_one_kana_noun) {
                cost += ONE_KANA_NOUN_ALONE;
            }
            cost += connection_cost(b.last_pos, Pos::Eos);
            cost += self.reranker.score_sentence(&tokens);
            finals.push((cost, tokens));
        }
        finals.sort_by_key(|(c, _)| *c);
        finals.truncate(beam_width);
        finals
    }

    fn build_segments(&self, tokens: &[TokenSpan], raw_romaji: Option<&str>) -> Vec<Segment> {
        if tokens.is_empty() {
            return Vec::new();
        }

        let mut groups: Vec<Vec<TokenSpan>> = Vec::new();
        let mut current_group: Vec<TokenSpan> = Vec::new();
        let mut prev_pos = Pos::Bos;

        for tok in tokens {
            if !current_group.is_empty() && tok.pos.starts_new_bunsetsu(prev_pos) {
                groups.push(current_group);
                current_group = Vec::new();
            }
            prev_pos = tok.pos;
            current_group.push(tok.clone());
        }
        if !current_group.is_empty() {
            groups.push(current_group);
        }

        let single_group = groups.len() == 1;
        groups
            .into_iter()
            .map(|grp| {
                self.build_segment_from_group(&grp, if single_group { raw_romaji } else { None })
            })
            .collect()
    }

    fn build_segment_from_group(&self, grp: &[TokenSpan], raw_romaji: Option<&str>) -> Segment {
        let seg_reading: String = grp.iter().map(|t| t.reading.as_str()).collect();
        let primary_surface: String = grp.iter().map(|t| t.surface.as_str()).collect();
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();

        seen.insert(primary_surface.clone());
        candidates.push(Candidate {
            surface: primary_surface,
            reading: seg_reading.clone(),
            label: grp
                .first()
                .map(|t| t.pos.label())
                .unwrap_or("変換")
                .to_string(),
            cost: 0,
        });

        if !grp.is_empty() {
            let head_reading = &grp[0].reading;
            let tail_surface: String = grp[1..].iter().map(|t| t.surface.as_str()).collect();
            let lex = Lexicon::global();
            for alt in lex.lookup(head_reading) {
                let cand_surf = format!("{}{}", alt.surface, tail_surface);
                if seen.insert(cand_surf.clone()) {
                    candidates.push(Candidate {
                        surface: cand_surf,
                        reading: seg_reading.clone(),
                        label: alt.pos.label().to_string(),
                        cost: alt.cost,
                    });
                }
            }
            if !head_reading.is_empty() && head_reading.chars().all(|c| c.is_ascii_digit()) {
                let fw_num = format!("{}{}", to_fullwidth_ascii(head_reading), tail_surface);
                if seen.insert(fw_num.clone()) {
                    candidates.push(Candidate {
                        surface: fw_num,
                        reading: seg_reading.clone(),
                        label: "全角数字".to_string(),
                        cost: 180,
                    });
                }
                let kj_num = format!("{}{}", digits_to_kanji(head_reading), tail_surface);
                if seen.insert(kj_num.clone()) {
                    candidates.push(Candidate {
                        surface: kj_num,
                        reading: seg_reading.clone(),
                        label: "漢数字".to_string(),
                        cost: 220,
                    });
                }
            }
        }

        if seg_reading == "きょう" {
            for d in today_date_strings() {
                if seen.insert(d.clone()) {
                    candidates.push(Candidate {
                        surface: d,
                        reading: seg_reading.clone(),
                        label: "日付".to_string(),
                        cost: 260,
                    });
                }
            }
        }

        let lex = Lexicon::global();
        for whole in lex.lookup(&seg_reading) {
            if seen.insert(whole.surface.clone()) {
                candidates.push(Candidate {
                    surface: whole.surface.clone(),
                    reading: seg_reading.clone(),
                    label: whole.pos.label().to_string(),
                    cost: whole.cost,
                });
            }
        }

        let kata = hiragana_to_katakana(&seg_reading);
        if seen.insert(kata.clone()) {
            candidates.push(Candidate {
                surface: kata,
                reading: seg_reading.clone(),
                label: "カタカナ".to_string(),
                cost: 500,
            });
        }

        if seen.insert(seg_reading.clone()) {
            candidates.push(Candidate {
                surface: seg_reading.clone(),
                reading: seg_reading.clone(),
                label: "ひらがな".to_string(),
                cost: 550,
            });
        }

        let half_kata = to_halfwidth_katakana(&seg_reading);
        if seen.insert(half_kata.clone()) {
            candidates.push(Candidate {
                surface: half_kata,
                reading: seg_reading.clone(),
                label: "半角カタカナ".to_string(),
                cost: 900,
            });
        }

        if let Some(raw) = raw_romaji {
            if !raw.is_empty() && raw.is_ascii() {
                if seen.insert(raw.to_string()) {
                    candidates.push(Candidate {
                        surface: raw.to_string(),
                        reading: seg_reading.clone(),
                        label: "英数".to_string(),
                        cost: 950,
                    });
                }
                let fw = to_fullwidth_ascii(raw);
                if seen.insert(fw.clone()) {
                    candidates.push(Candidate {
                        surface: fw,
                        reading: seg_reading.clone(),
                        label: "全角英数".to_string(),
                        cost: 980,
                    });
                }
            }
        }

        Segment {
            reading: seg_reading,
            candidates,
            selected: 0,
        }
    }

    fn build_single_segment(&self, reading: &str) -> Segment {
        if is_single_mora_hiragana(reading) {
            let candidates = single_mora_candidates(reading)
                .into_iter()
                .map(|mc| Candidate {
                    surface: mc.surface,
                    reading: mc.reading,
                    label: mc.label.to_string(),
                    cost: mc.cost,
                })
                .collect();
            return Segment {
                reading: reading.to_string(),
                candidates,
                selected: 0,
            };
        }

        let lex = Lexicon::global();
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();

        for entry in lex.lookup(reading) {
            if seen.insert(entry.surface.clone()) {
                candidates.push(Candidate {
                    surface: entry.surface.clone(),
                    reading: reading.to_string(),
                    label: entry.pos.label().to_string(),
                    cost: entry.cost,
                });
            }
        }

        let kata = hiragana_to_katakana(reading);
        if seen.insert(kata.clone()) {
            candidates.push(Candidate {
                surface: kata,
                reading: reading.to_string(),
                label: "カタカナ".to_string(),
                cost: 400,
            });
        }
        if seen.insert(reading.to_string()) {
            candidates.push(Candidate {
                surface: reading.to_string(),
                reading: reading.to_string(),
                label: "ひらがな".to_string(),
                cost: 420,
            });
        }

        Segment {
            reading: reading.to_string(),
            candidates,
            selected: 0,
        }
    }
}

/// Words for a text JIME's dictionary can't spell, by lining it up with its kana: each
/// run of other characters (漢字) takes the kana between the kana around it, and a word is
/// such a run with the kana after it (寒い, 日は). One word for all of it when they don't
/// line up.
fn loose_tokens(text: &str, hira: &str) -> Vec<TokenSpan> {
    let word = |reading: &str, surface: &str| TokenSpan {
        reading: reading.to_string(),
        surface: surface.to_string(),
        lemma: surface.to_string(),
        pos: Pos::Noun,
        band: 0,
        step_cost: 0,
    };
    let text: Vec<char> = text.chars().collect();
    let kana: Vec<char> = hira.chars().collect();
    let same = |c: char, k: char| {
        c == k || crate::kana::katakana_to_hiragana(&c.to_string()).starts_with(k)
    };
    let is_kana = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー') || kana.contains(&c);
    // from[i][j]: the earlier (i, j) that text[..i] lined up with kana[..j] came from.
    let (n, m) = (text.len(), kana.len());
    let mut from = vec![vec![None; m + 1]; n + 1];
    from[0][0] = Some((0, 0));
    for i in 0..n {
        for j in 0..=m {
            if from[i][j].is_none() {
                continue;
            }
            if is_kana(text[i]) {
                if j < m && same(text[i], kana[j]) && from[i + 1][j + 1].is_none() {
                    from[i + 1][j + 1] = Some((i, j));
                }
                continue;
            }
            let mut end = i;
            while end < n && !is_kana(text[end]) {
                end += 1;
            }
            for step in from[end].iter_mut().take(m + 1).skip(j + 1) {
                if step.is_none() {
                    *step = Some((i, j));
                }
            }
        }
    }
    if from[n][m].is_none() {
        return vec![word(hira, &text.iter().collect::<String>())];
    }
    let mut cuts = vec![(n, m)];
    while let Some(&(i, j)) = cuts.last() {
        if i == 0 {
            break;
        }
        cuts.push(from[i][j].expect("lined up"));
    }
    cuts.reverse();
    let mut words: Vec<(String, String)> = Vec::new();
    for pair in cuts.windows(2) {
        let ((i, j), (i2, j2)) = (pair[0], pair[1]);
        let surface: String = text[i..i2].iter().collect();
        let reading: String = kana[j..j2].iter().collect();
        let starts_word = !is_kana(text[i]) || words.is_empty();
        match words.last_mut() {
            Some((r, s)) if !starts_word => {
                r.push_str(&reading);
                s.push_str(&surface);
            }
            _ => words.push((reading, surface)),
        }
    }
    words.iter().map(|(r, s)| word(r, s)).collect()
}

fn spelling(tokens: &[TokenSpan]) -> String {
    tokens.iter().map(|t| t.surface.as_str()).collect()
}

/// Whether something a scorer can't see decided this word: the keys typed (`cargo` is
/// Cargo, `kaago` is カーゴ), or the user, who picked it and nothing else for its
/// reading (拓海 for たくみ).
fn is_settled(hist: &UserHistory, typed_terms: &HashSet<&str>, token: &TokenSpan) -> bool {
    let typed = typed_terms.contains(token.reading.as_str())
        && tech_term_surface(&token.reading) == Some(token.surface.as_str());
    let picked = hist
        .learned_surfaces(&token.reading)
        .is_some_and(|picks| picks.len() == 1 && picks.contains_key(&token.surface));
    typed || picked || is_spoken_name(token)
}

/// A symbol JIME's dictionary gives for its spoken name (→ for やじるし, ♪ for おんぷ,
/// （笑） for かっこわら), or a letter read by its name (Z世代, Tシャツ): JIME's own
/// convention, which the model never saw. A whole word in letters (Cargo for かーご) stays
/// open: typed in kana, it may well be meant in katakana.
fn is_spoken_name(token: &TokenSpan) -> bool {
    let kana = |c: char| is_hiragana_char(c) || is_katakana_char(c) || c == 'ー';
    if token.reading.is_empty() || !token.reading.chars().all(kana) {
        return false;
    }
    let surface: Vec<char> = token.surface.chars().collect();
    let letter = |i: usize| {
        surface
            .get(i)
            .is_some_and(|&c| c.is_alphabetic() && !kana(c) && !is_kanji(c))
    };
    (0..surface.len()).any(|i| {
        let c = surface[i];
        if letter(i) {
            !(i > 0 && letter(i - 1)) && !letter(i + 1)
        } else {
            !(kana(c) || is_kanji(c) || c.is_numeric() || c == '・')
        }
    })
}

fn is_kanji(c: char) -> bool {
    matches!(c, '々' | '〆' | 'ヶ' | 'ヵ')
        || ('\u{3400}'..='\u{4dbf}').contains(&c)
        || ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{f900}'..='\u{faff}').contains(&c)
        || ('\u{20000}'..='\u{3134f}').contains(&c)
}

/// The kana the model reads: what was typed, except where the lattice spelled a word in
/// hiragana, which is how it would have been typed in kana (こんにちは for こんにちわ,
/// には for にわ).
fn kana_as_typed(tokens: &[TokenSpan]) -> String {
    tokens
        .iter()
        .map(|t| {
            if !t.surface.is_empty() && t.surface.chars().all(is_hiragana_char) {
                t.surface.as_str()
            } else {
                t.reading.as_str()
            }
        })
        .collect()
}

/// The best `count` different sentences a scorer may choose from: those that keep every
/// settled word of the first one.
fn open_choices(
    hist: &UserHistory,
    typed_terms: &HashSet<&str>,
    beams: &[(i32, String, Vec<TokenSpan>)],
    count: usize,
) -> Vec<String> {
    let Some((_, _, first)) = beams.first() else {
        return Vec::new();
    };
    let settled: Vec<&TokenSpan> = first
        .iter()
        .filter(|t| is_settled(hist, typed_terms, t))
        .collect();
    let mut open = Vec::new();
    for (_, _, tokens) in beams {
        let keeps = |s: &&TokenSpan| {
            tokens
                .iter()
                .any(|t| t.surface == s.surface && t.reading == s.reading)
        };
        let sentence = spelling(tokens);
        if settled.iter().all(keeps) && !open.contains(&sentence) {
            open.push(sentence);
            if open.len() == count {
                break;
            }
        }
    }
    open
}

/// Puts the user's pick for a segment's reading first, whatever the costs say
/// (汽車 for きしゃ). Once they have picked two spellings for a reading (橋を and
/// 箸を), the costs decide again.
fn prefer_picked(hist: &UserHistory, seg: &mut Segment) {
    let Some(picks) = hist.learned_surfaces(&seg.reading) else {
        return;
    };
    let mut surfaces = picks.keys();
    let (Some(picked), None) = (surfaces.next(), surfaces.next()) else {
        return;
    };
    match seg.candidates.iter().position(|c| &c.surface == picked) {
        Some(0) => {}
        Some(at) => {
            let candidate = seg.candidates.remove(at);
            seg.candidates.insert(0, candidate);
        }
        None => seg.candidates.insert(
            0,
            Candidate {
                surface: picked.clone(),
                reading: seg.reading.clone(),
                label: "学習".to_string(),
                cost: 0,
            },
        ),
    }
}

/// Characters of a number: digits, kanji numerals, and 何/数/幾 ("how many").
pub(crate) const NUMBER_CHARS: &str =
    "０１２３４５６７８９〇一二三四五六七八九十百千万億兆京何数幾";

fn is_number_surface(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c))
}

/// Prefixes that count without a number: 第3回 aside, 毎回, 各社, 全巻, 約3件.
const COUNTING_PREFIXES: [&str; 14] = [
    "第", "毎", "各", "全", "同", "両", "計", "約", "翌", "前", "次", "今", "初", "本",
];

/// Extra cost for a number word where nothing is being counted: a unit or a big
/// number with no number before it (回+周 for かいしゅう, 相+件 for あいけん, 億+秒 for
/// おくびょう), a kanji numeral stuck to a word (家+十 for いえじゅう), two digits in a
/// row (一+九 for いちきゅう), or a numeral followed by a verb or ending (一+書く for
/// いちかく, 京+たい for けいたい). Digits the user typed are never penalized.
fn stray_counter_penalty(prev_surface: &str, prev_pos: Pos, entry: &LexEntry) -> i32 {
    const PENALTY: i32 = 150;
    let is_kanji_number = |s: &str| is_number_surface(s) && !s.chars().any(|c| c.is_ascii_digit());
    let prev_is_kanji_number = prev_pos == Pos::Counter && is_kanji_number(prev_surface);
    if prev_is_kanji_number
        && matches!(
            entry.pos,
            Pos::VerbRentai
                | Pos::VerbRenyokei
                | Pos::VerbTeForm
                | Pos::VerbMizen
                | Pos::VerbKatei
                | Pos::Adjective
                | Pos::AdjectiveKu
                | Pos::AuxiliaryMasu
                | Pos::AuxiliaryTe
                | Pos::AuxiliaryCopula
                | Pos::AuxiliaryVoice
        )
    {
        return PENALTY;
    }
    // 人 read り only counts one or two people typed as digits (1人, 2人): ひとり and
    // ふたり are words of their own, and 九+人 is not きゅうり.
    if entry.reading == "り" && !["1", "2", "１", "２"].contains(&prev_surface) {
        return 3 * PENALTY;
    }
    // 月 read がつ only names a month after a number (五月, 何月): not 六年後+月.
    if entry.reading == "がつ"
        && !prev_surface
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c))
    {
        return 3 * PENALTY;
    }
    if entry.pos != Pos::Counter {
        // A kanji numeral right before a particle (六+が) is usually part of a word: 録画.
        let particle = matches!(
            entry.pos,
            Pos::ParticleCase | Pos::ParticleBind | Pos::ParticleConj | Pos::ParticleFinal
        );
        return if prev_is_kanji_number && particle {
            50
        } else {
            0
        };
    }
    let after_number = prev_surface
        .chars()
        .last()
        .is_some_and(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c));
    let counted = after_number || COUNTING_PREFIXES.contains(&prev_surface);
    let first = entry.surface.chars().next();
    let starts_with_number = first.is_some_and(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c));
    // A unit (回, 件, 人) or a big number (万, 億) counts something before it.
    if !starts_with_number || ["万", "億", "兆", "京"].contains(&entry.surface.as_str()) {
        return if counted { 0 } else { PENALTY };
    }
    if !is_kanji_number(&entry.surface) {
        return 0;
    }
    // A kanji numeral right after a word or a non-counting prefix (家+十, 相+五).
    let after_word = matches!(
        prev_pos,
        Pos::Noun
            | Pos::NounSahen
            | Pos::NounNa
            | Pos::ProperNoun
            | Pos::VerbRentai
            | Pos::VerbRenyokei
            | Pos::Adjective
            | Pos::AdjectiveKu
            | Pos::Determiner
    ) || (prev_pos == Pos::Prefix && !counted);
    if after_word {
        return PENALTY;
    }
    // A single kanji digit right after another (一九) is rarely how a number is written.
    const DIGITS: &str = "〇一二三四五六七八九";
    let single_digit = |s: &str| s.chars().count() == 1 && s.chars().all(|c| DIGITS.contains(c));
    if single_digit(&entry.surface) && single_digit(prev_surface) {
        return PENALTY;
    }
    0
}

/// Adjectives that follow a て-form as the feeling it caused: 会えて嬉しい.
const FEELINGS: [&str; 12] = [
    "良い",
    "よい",
    "いい",
    "嬉しい",
    "うれしい",
    "楽しい",
    "悲しい",
    "寂しい",
    "さみしい",
    "恥ずかしい",
    "怖い",
    "申し訳ない",
];

/// Adjusts the cost of an ending by what it attaches to: extra for a stem it
/// doesn't attach to, less for particle pairs that do go together.
/// - 第 and 約 count something: 第+成功 is not 大成功, 約+割 is not 役割.
/// - A 未然形 takes only the contracted ている (生き+てる): not 合わ+てる (慌てる)
///   or 落ち+いる (陥る).
/// - ない follows the 未然形, not the 連用形: not 聞き+ない (機器内).
/// - いる, いく, くる, おく, みる, しまう… as helpers follow a て-form (書いて+いきます);
///   after anything else the plain verb is meant: すぐ行きます, not すぐ+いきます.
/// - A verb's dictionary or past form takes だろう or らしい but not だ, です or ない:
///   not 来た+ない (汚い) or 置く+ない (屋内).
fn attachment_cost(
    before_prev: Option<&LexEntry>,
    prev_surface: &str,
    prev_pos: Pos,
    entry: &LexEntry,
) -> i32 {
    const PENALTY: i32 = 150;
    const AFTER_TE_FORM: [&str; 10] = [
        "いる",
        "いく",
        "くる",
        "おく",
        "みる",
        "しまう",
        "あげる",
        "くれる",
        "もらう",
        "おる",
    ];
    // The quoting particle って (行くって言った) is not a て-form.
    let after_te_form = prev_pos == Pos::VerbTeForm
        || (matches!(
            prev_pos,
            Pos::ParticleConj | Pos::AuxiliaryTe | Pos::AuxiliaryVoice
        ) && prev_surface.ends_with(['て', 'で'])
            && prev_surface != "って");
    // ている with い dropped (読んで+る) needs a real て-form, not particle で (言え+で+る).
    let contracted =
        entry.pos == Pos::AuxiliaryTe && entry.lemma == "いる" && !entry.surface.starts_with('い');
    let real_te_form = prev_pos == Pos::VerbTeForm
        || (matches!(prev_pos, Pos::AuxiliaryTe | Pos::AuxiliaryVoice)
            && prev_surface.ends_with(['て', 'で']));
    if contracted && !real_te_form {
        return PENALTY;
    }
    // れる after an Ichidan stem is the potential with ら dropped (見れる, 寝れる).
    // Chat says it, but a verb of its own reads better: 早く帰れる, not 変え+れる.
    if prev_pos == Pos::VerbMizen
        && entry.pos == Pos::AuxiliaryVoice
        && entry.lemma == "れる"
        && !prev_surface.ends_with(['か', 'が', 'さ', 'た', 'な', 'ば', 'ま', 'ら', 'わ'])
    {
        return 45;
    }
    // ず, ぬ and ざる follow only a verb stem: 行かず, not 学生ず.
    if entry.pos == Pos::AuxiliaryCopula && entry.lemma == "ぬ" && prev_pos != Pos::VerbMizen {
        return 3 * PENALTY;
    }
    // After に or へ, 行く is the likelier いって: 病院に行ってくる.
    if prev_pos == Pos::ParticleCase
        && ["に", "へ"].contains(&prev_surface)
        && entry.lemma == "行く"
    {
        return -15;
    }
    // Arriving is at a place and meeting is with someone: 駅に着いたら, 君に会えて
    // (not the kana つく of 気がつく, or the adverb あえて). After a verb stem, に is
    // the purpose に of 見に行く, which these don't take: 眠りにつく.
    if prev_pos == Pos::ParticleCase
        && prev_surface == "に"
        && ["着く", "会う", "会える"].contains(&entry.lemma.as_str())
        && !before_prev.is_some_and(|t| t.pos == Pos::VerbRenyokei)
    {
        return -20;
    }
    // Only そう follows a na-adjective among the masu-class endings: 元気そう, not 意外+たい.
    if prev_pos == Pos::NounNa
        && entry.pos == Pos::AuxiliaryMasu
        && !entry.surface.starts_with("そう")
    {
        return 1300;
    }
    // The cheap link after a する-noun is for する and できる (勉強できる), not for any
    // verb: お酒+飲める, not お避け+飲める.
    if prev_pos == Pos::NounSahen
        && matches!(
            entry.pos,
            Pos::VerbRentai | Pos::VerbTeForm | Pos::VerbRenyokei | Pos::VerbMizen | Pos::VerbKatei
        )
        && !["する", "できる", "出来る", "いたす", "致す", "なさる"].contains(&entry.lemma.as_str())
    {
        return 195;
    }
    // A feeling about what happened: 会えてよかった, 来てくれて嬉しい.
    if after_te_form && entry.pos == Pos::Adjective && FEELINGS.contains(&entry.lemma.as_str()) {
        return -100;
    }
    // Things go into places: 冷蔵庫に入ってる, not 冷蔵庫には言ってる. Telling is said
    // to people, so after 彼に or 田中さんに leave には+言う alone.
    if prev_pos == Pos::ParticleCase
        && prev_surface == "に"
        && entry.lemma == "入る"
        && entry.reading.starts_with("はい")
        && !before_prev.is_some_and(|t| {
            matches!(t.pos, Pos::Pronoun | Pos::ProperNoun | Pos::Suffix)
                || ["さん", "くん", "君", "ちゃん", "様", "先生"]
                    .iter()
                    .any(|h| t.surface.ends_with(h))
        })
    {
        return -25;
    }
    // A month runs straight into its day: 五月二十五日, not 五月+に+十五日.
    if prev_pos == Pos::TemporalNoun
        && prev_surface.ends_with('月')
        && starts_with_numeral(&entry.surface)
    {
        return -50;
    }
    // Clock times are the numbers most often typed in kana: 三時から, not 三次から.
    if entry.pos == Pos::Counter
        && entry.surface == "時"
        && prev_pos == Pos::Counter
        && is_number_surface(prev_surface)
    {
        return -40;
    }
    // A clock time takes に: 二時に会おう, 九時に起きた (not 虹に, くじに).
    if prev_pos == Pos::Counter
        && (prev_surface.ends_with('時') || prev_surface.ends_with("時半"))
        && entry.pos == Pos::ParticleCase
        && entry.surface == "に"
        && (starts_with_numeral(prev_surface)
            || before_prev.is_some_and(|t| is_number_surface(&t.surface)))
    {
        return -40;
    }
    // 〜的な面 (aspect) is a set phrase: 保守的な面, not 保守的な麺.
    if prev_surface == "な"
        && entry.surface == "面"
        && before_prev.is_some_and(|t| t.surface.ends_with('的'))
    {
        return -40;
    }
    if entry.pos == Pos::AuxiliaryTe
        && AFTER_TE_FORM.contains(&entry.lemma.as_str())
        && !after_te_form
    {
        return PENALTY;
    }
    // て/で join a verb stem (食べ+て); ない and adjectives have their own て-form
    // (なくて, 高くて), so not ない+て (叱られてない+て+いる for 叱られて泣いている).
    if entry.pos == Pos::ParticleConj
        && ["て", "で"].contains(&entry.surface.as_str())
        && (matches!(prev_pos, Pos::AuxiliaryCopula | Pos::Adjective)
            || prev_surface.ends_with("ない"))
    {
        return PENALTY;
    }
    // Attributive な is followed by a noun (保守的な面), not a particle (ご飯+な+に).
    if prev_pos == Pos::AuxiliaryCopula
        && prev_surface == "な"
        && !matches!(
            entry.pos,
            Pos::Noun
                | Pos::NounSahen
                | Pos::ProperNoun
                | Pos::TemporalNoun
                | Pos::FormalNoun
                | Pos::Counter
                | Pos::Prefix
        )
    {
        return PENALTY;
    }
    // Particle か links words or clauses (本か雑誌, あるか確認), not a verb right after
    // it: 一時間近くかかった is not 近く+か+買った. After a count it can: 何回かやる
    // (a name like 二段 is not a count).
    if prev_pos == Pos::ParticleCase
        && prev_surface == "か"
        && !before_prev.is_some_and(|t| {
            t.pos == Pos::Counter
                || (t.pos != Pos::ProperNoun
                    && t.surface
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c)))
        })
        && matches!(
            entry.pos,
            Pos::VerbRentai | Pos::VerbTeForm | Pos::VerbRenyokei | Pos::Adjective
        )
    {
        return PENALTY;
    }
    // The only case particle after a verb stem is purpose に (見に行く): not 書き+が.
    if prev_pos == Pos::VerbRenyokei && entry.pos == Pos::ParticleCase && entry.surface != "に" {
        return 560;
    }
    // てる and ちゃう attach to a verb stem (食べ+てる), not a word (雨+てる).
    if entry.pos == Pos::AuxiliaryTe
        && ["てる", "ちゃう"].contains(&entry.lemma.as_str())
        && !matches!(prev_pos, Pos::VerbMizen | Pos::VerbRenyokei)
    {
        return PENALTY;
    }
    // Two particles in a row cost 950 (がを), but だけ, ばかり, まで… take a case particle
    // (だけで, ばかりに, までに) and から, と, で… take の (からの, との).
    if matches!(prev_pos, Pos::ParticleBind | Pos::ParticleCase) && entry.pos == Pos::ParticleCase {
        const ADVERBIAL: [&str; 8] = [
            "だけ",
            "ばかり",
            "ほど",
            "くらい",
            "ぐらい",
            "など",
            "まで",
            "しか",
        ];
        const BEFORE_NO: [&str; 6] = ["から", "まで", "へ", "と", "で", "より"];
        let fits = ADVERBIAL.contains(&prev_surface)
            || (entry.surface == "の" && BEFORE_NO.contains(&prev_surface));
        return if fits { -800 } else { 0 };
    }
    let starts_with_number = entry
        .surface
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || NUMBER_CHARS.contains(c));
    match prev_pos {
        Pos::Prefix if ["第", "約"].contains(&prev_surface) && !starts_with_number => PENALTY,
        Pos::VerbMizen if entry.pos == Pos::AuxiliaryTe => {
            let godan_stem = prev_surface
                .chars()
                .last()
                .is_some_and(|c| "あかがさざただなはばぱまやらわ".contains(c));
            let contracted = ["て", "ちゃ", "じゃ"]
                .iter()
                .any(|p| entry.surface.starts_with(p));
            if godan_stem || !contracted {
                PENALTY
            } else {
                0
            }
        }
        // ない and だ/です don't follow a 連用形 (聞き+ない, 行き+な); そうだ does (降りそうだ).
        Pos::VerbRenyokei
            if entry.pos == Pos::AuxiliaryCopula
                && ["ない", "だ", "です", "である", "ある", "ござる"]
                    .contains(&entry.lemma.as_str()) =>
        {
            PENALTY
        }
        Pos::VerbRentai
            if entry.pos == Pos::AuxiliaryCopula
                && ["だ", "です", "である", "ない", "ござる", "ある"]
                    .contains(&entry.lemma.as_str()) =>
        {
            PENALTY
        }
        _ => 0,
    }
}

/// True for a sentence reading that only parses by cutting words into scraps:
/// a one-kana content word (炊く+み, た+組) or a counter with no number before
/// it (コン+日は, 気+社). Such alternatives are noise in the candidate list.
fn is_fragmented(tokens: &[TokenSpan]) -> bool {
    let mut after_number = false;
    for t in tokens {
        let function_word = matches!(
            t.pos,
            Pos::ParticleCase
                | Pos::ParticleBind
                | Pos::ParticleConj
                | Pos::ParticleFinal
                | Pos::AuxiliaryMasu
                | Pos::AuxiliaryTe
                | Pos::AuxiliaryCopula
                | Pos::AuxiliaryVoice
                | Pos::Suffix
                | Pos::Punctuation
        );
        if !function_word && is_single_mora_hiragana(&t.reading) {
            return true;
        }
        let is_number = is_number_surface(&t.surface);
        if t.pos == Pos::Counter && !after_number && !is_number {
            return true;
        }
        after_number = is_number;
    }
    false
}

fn digits_to_kanji(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0' => '〇',
            '1' => '一',
            '2' => '二',
            '3' => '三',
            '4' => '四',
            '5' => '五',
            '6' => '六',
            '7' => '七',
            '8' => '八',
            '9' => '九',
            other => other,
        })
        .collect()
}

fn today_date_strings() -> Vec<String> {
    unsafe {
        let mut t: libc::time_t = 0;
        libc::time(&mut t);
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return Vec::new();
        }
        let year = tm.tm_year + 1900;
        let month = tm.tm_mon + 1;
        let day = tm.tm_mday;
        vec![
            format!("{}年{}月{}日", year, month, day),
            format!("{:04}/{:02}/{:02}", year, month, day),
            format!("{:04}-{:02}-{:02}", year, month, day),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Beam = (i32, String, Vec<TokenSpan>);

    fn beam(words: &[(&str, &str)]) -> Beam {
        let tokens = words.iter().map(|(reading, surface)| TokenSpan {
            reading: reading.to_string(),
            surface: surface.to_string(),
            lemma: surface.to_string(),
            pos: Pos::Noun,
            band: 0,
            step_cost: 0,
        });
        (0, String::new(), tokens.collect())
    }

    #[test]
    fn a_reading_may_start_with_a_particle_or_ending() {
        let conv = Converter::isolated();
        let top = |kana: &str| conv.convert_hiragana(kana, None).surface();
        assert_eq!(top("にいってきます"), "に行ってきます");
        assert_eq!(top("をたべたい"), "を食べたい");
        assert_eq!(top("のほうがいいとおもう"), "のほうがいいと思う");
        assert_eq!(top("ていた"), "ていた");
        // A word that starts like a particle still wins on its own.
        assert_eq!(top("にほんにいく"), "日本に行く");
        assert_eq!(top("はしをわたる"), "橋を渡る");
        assert_eq!(top("はなしがある"), "話がある");
        assert_eq!(top("とけいをかう"), "時計を買う");
    }

    #[test]
    fn scorers_may_not_undo_what_was_typed_or_picked() {
        let choices = |picks: &[&str], typed: &[&str], beams: &[Beam]| {
            let mut hist = UserHistory::default();
            for surface in picks {
                hist.record_selection("たくみ", surface);
            }
            open_choices(&hist, &typed.iter().copied().collect(), beams, 5)
        };
        let cargo = [beam(&[("かーご", "Cargo")]), beam(&[("かーご", "カーゴ")])];
        assert_eq!(choices(&[], &["かーご"], &cargo), ["Cargo"]);
        assert_eq!(choices(&[], &[], &cargo), ["Cargo", "カーゴ"]);

        let names = [
            beam(&[("たくみ", "拓海"), ("が", "が")]),
            beam(&[("たくみ", "巧み"), ("が", "が")]),
            beam(&[("たくみ", "拓海"), ("が", "画")]),
        ];
        assert_eq!(choices(&[], &[], &names).len(), 3);
        assert_eq!(choices(&["拓海"], &[], &names), ["拓海が", "拓海画"]);
        // Two picks for one reading: the words around it decide again.
        assert_eq!(choices(&["拓海", "巧み"], &[], &names).len(), 3);
        assert!(choices(&[], &[], &[]).is_empty());
    }

    #[test]
    fn symbols_typed_by_name_are_settled() {
        let token = |reading: &str, surface: &str| beam(&[(reading, surface)]).2.remove(0);
        for (reading, surface) in [
            ("やじるし", "→"),
            ("おんぷ", "♪"),
            ("かっこわら", "（笑）"),
            ("ぜっとせだい", "Z世代"),
            ("てぃーしゃつ", "Tシャツ"),
        ] {
            assert!(is_spoken_name(&token(reading, surface)), "{surface}");
        }
        for (reading, surface) in [
            ("かーご", "Cargo"),
            ("かーご", "カーゴ"),
            ("ふたり", "2人"),
            ("こんにちは", "こんにちは"),
            ("にわ", "庭"),
        ] {
            assert!(!is_spoken_name(&token(reading, surface)), "{surface}");
        }
    }

    #[test]
    fn the_model_reads_particles_as_the_lattice_spelled_them() {
        let (_, _, tokens) = beam(&[
            ("にわ", "庭"),
            ("にわ", "には"),
            ("こんにちわ", "こんにちは"),
        ]);
        assert_eq!(kana_as_typed(&tokens), "にわにはこんにちは");
    }
}
