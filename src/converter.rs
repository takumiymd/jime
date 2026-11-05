use crate::collocation::{collocation_bonus, modifier_collocation_bonus};
use crate::grammar::{connection_cost, Pos};
use crate::history::{HistoryStore, UserHistory};
use crate::kana::{
    hiragana_to_katakana, is_hiragana_char, is_single_mora_hiragana, single_mora_candidates,
    to_fullwidth_ascii, to_halfwidth_katakana,
};
use crate::lexicon::{kana_vowel, LexEntry, Lexicon};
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

/// How many of the cheapest dictionary entries per reading enter the lattice.
/// Words the user has picked before are always added on top of these.
const LATTICE_ENTRIES_PER_READING: usize = 6;

/// Cost of each content word in a reading, so one real word beats a split into
/// two cheap ones (教育, not 今日+行く; 見直す, not 皆+押す).
const CONTENT_WORD_COST: i32 = 90;

/// Extra cost for a one-kana noun (歯, 胃, 字) not followed by a particle. They
/// read naturally as 歯が, 字を, but bare they split words: 背負い is not 初+胃.
const ONE_KANA_NOUN_ALONE: i32 = 150;

fn is_one_kana_noun(t: &TokenSpan) -> bool {
    t.pos == Pos::Noun && t.surface != t.reading && is_single_mora_hiragana(&t.reading)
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

#[derive(Clone)]
struct BeamState {
    cost: i32,
    last_pos: Pos,
    last_surface: String,
    last_noun: Option<String>,
    last_particle: Option<String>,
    tokens: Vec<TokenSpan>,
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
            reranker: SentenceReranker::rules_only(),
        }
    }

    /// Uses `history` instead of the process-wide store.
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

        for (variant_reading, variant_penalty) in &variants {
            let beams = self.search_lattice(&hist, variant_reading, *variant_penalty, &typed_terms);
            for (cost, tokens) in beams {
                all_beams.push((cost, variant_reading.clone(), tokens));
            }
        }

        all_beams.sort_by_key(|(c, _, _)| *c);
        self.apply_external_scores(&mut all_beams);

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

    /// Lets the optional external scorer reorder the best few sentences.
    fn apply_external_scores(&self, beams: &mut [(i32, String, Vec<TokenSpan>)]) {
        let mut changed = false;
        let mut seen = HashSet::new();
        for (cost, _, tokens) in beams.iter_mut() {
            if seen.len() >= crate::rerank::EXTERNAL_SCORER_TOP_N {
                break;
            }
            let sentence: String = tokens.iter().map(|t| t.surface.as_str()).collect();
            if !seen.insert(sentence.clone()) {
                continue;
            }
            match self.reranker.external_score(&sentence) {
                Some(ext) => {
                    *cost += ext;
                    changed = true;
                }
                None => break,
            }
        }
        if changed {
            beams.sort_by_key(|(c, _, _)| *c);
        }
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

        let head_seg = self.build_single_segment(&head_part);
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
    ) -> Vec<Vec<LatticeEdge>> {
        let lex = Lexicon::global();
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
                let entries = lex.lookup(sub);
                let demoted_term = tech_term_surface(sub).filter(|_| !typed_terms.contains(sub));
                let learned = hist.learned_surfaces(sub);
                let best_cost = entries.first().map(|e| e.cost);
                for (rank, entry) in entries.iter().enumerate() {
                    let is_learned = learned.is_some_and(|m| m.contains_key(&entry.surface));
                    if rank >= LATTICE_ENTRIES_PER_READING && !is_learned {
                        if learned.is_none() {
                            break;
                        }
                        continue;
                    }
                    let mut adjusted = entry.clone();
                    if is_learned {
                        if let Some(best) = best_cost {
                            adjusted.cost = adjusted.cost.min(best);
                        }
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
                            entry: LexEntry {
                                reading: sub.to_string(),
                                surface: kata.clone(),
                                lemma: kata,
                                pos: Pos::Noun,
                                cost: 200,
                            },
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
                    entry: LexEntry {
                        reading: num_sub.to_string(),
                        surface: num_sub.to_string(),
                        lemma: num_sub.to_string(),
                        pos: Pos::Counter,
                        cost: 35,
                    },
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
                edges_at[start].push(LatticeEdge {
                    end: one_end,
                    entry: LexEntry {
                        reading: one_sub.to_string(),
                        surface: one_sub.to_string(),
                        lemma: one_sub.to_string(),
                        pos: Pos::Noun,
                        cost: if scrap { 695 } else { 195 },
                    },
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
                edges_at[start].push(LatticeEdge {
                    end: char_indices[ce],
                    entry: LexEntry {
                        reading: sub.to_string(),
                        lemma: surface.clone(),
                        surface,
                        pos: Pos::Noun,
                        cost: SOUND_SPAN_BASE + SOUND_SPAN_PER_CHAR * (ce - ci) as i32,
                    },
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
    ) -> Vec<(i32, Vec<TokenSpan>)> {
        let n = reading.len();
        let edges_at = self.build_edges(hist, reading, typed_terms);
        let beam_width = 10;
        let mut chart: Vec<Vec<BeamState>> = vec![Vec::new(); n + 1];

        chart[0].push(BeamState {
            cost: base_penalty,
            last_pos: Pos::Bos,
            last_surface: String::new(),
            last_noun: None,
            last_particle: None,
            tokens: Vec::new(),
        });

        for pos in 0..n {
            if chart[pos].is_empty() {
                continue;
            }
            let current_states = chart[pos].clone();
            for edge in &edges_at[pos] {
                for st in &current_states {
                    let mut step_cost =
                        edge.entry.cost + connection_cost(st.last_pos, edge.entry.pos);
                    step_cost += hist.selection_bonus(&edge.entry.reading, &edge.entry.surface);
                    step_cost += stray_counter_penalty(&st.last_surface, st.last_pos, &edge.entry);
                    let before_prev = st.tokens.iter().rev().nth(1);
                    step_cost +=
                        attachment_cost(before_prev, &st.last_surface, st.last_pos, &edge.entry);
                    if st.tokens.last().is_some_and(is_one_kana_noun)
                        && !matches!(edge.entry.pos, Pos::ParticleCase | Pos::ParticleBind)
                    {
                        step_cost += ONE_KANA_NOUN_ALONE;
                    }
                    // The pieces of a number (二+十+五+秒) count as one word. 何, 数 and 幾
                    // don't start one: 数字 is not 数+時.
                    let number_part = edge.entry.pos == Pos::Counter
                        && st.last_surface.chars().last().is_some_and(|c| {
                            c.is_ascii_digit()
                                || (NUMBER_CHARS.contains(c) && !"何数幾".contains(c))
                        });
                    if is_content_word(edge.entry.pos) && !number_part {
                        step_cost += CONTENT_WORD_COST;
                    }
                    // A number typed in kana (九+円, 五回, 2つ, 十五) pays once where it
                    // starts, so a word with the same reading wins: 救援, 誤解, 前菜.
                    let surface = edge.entry.surface.as_str();
                    let digit_first = surface
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || ('０'..='９').contains(&c));
                    let all_numerals = surface.chars().all(|c| {
                        c.is_ascii_digit() || (NUMBER_CHARS.contains(c) && !"何数幾".contains(c))
                    });
                    let typed_number = (edge.entry.pos == Pos::Counter
                        && starts_with_numeral(surface))
                        || digit_first
                        || all_numerals;
                    if typed_number && !number_part && edge.entry.reading != surface {
                        step_cost += NUMBER_START_COST;
                    }

                    if let (Some(ref noun), Some(ref part)) = (&st.last_noun, &st.last_particle) {
                        if matches!(
                            edge.entry.pos,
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
                        ) {
                            step_cost += collocation_bonus(noun, part, &edge.entry.lemma);
                            // Count a pair once when the surface is the lemma (端/端).
                            if edge.entry.surface != edge.entry.lemma {
                                step_cost += collocation_bonus(noun, part, &edge.entry.surface);
                            }
                            step_cost +=
                                modifier_collocation_bonus(noun, part, &edge.entry.surface);
                        }
                    }

                    if let Some(ref noun) = st.last_noun {
                        if st.last_particle.is_none() {
                            step_cost += modifier_collocation_bonus(noun, "", &edge.entry.surface);
                            step_cost += collocation_bonus(noun, "", &edge.entry.lemma);
                        }
                    }

                    if !st.last_surface.is_empty() {
                        step_cost +=
                            modifier_collocation_bonus(&st.last_surface, "", &edge.entry.surface);
                        if st.last_surface == edge.entry.surface
                            && edge.entry.surface != edge.entry.reading
                            && edge.entry.surface.chars().count() == 1
                        {
                            step_cost += 280;
                        }
                    }

                    let mut next_noun = st.last_noun.clone();
                    let mut next_particle = st.last_particle.clone();

                    match edge.entry.pos {
                        Pos::Noun
                        | Pos::NounSahen
                        | Pos::ProperNoun
                        | Pos::Pronoun
                        | Pos::TemporalNoun => {
                            next_noun = Some(edge.entry.surface.clone());
                            next_particle = None;
                        }
                        // A counted amount (二羽) pairs with words like a noun; a bare unit
                        // (橋 read きょう) doesn't, so 今日の話 isn't 橋の端.
                        Pos::Counter => {
                            let counted =
                                edge.entry.surface.chars().next().is_some_and(|c| {
                                    c.is_ascii_digit() || NUMBER_CHARS.contains(c)
                                });
                            next_noun = counted.then(|| edge.entry.surface.clone());
                            next_particle = None;
                        }
                        Pos::ParticleCase | Pos::ParticleBind => {
                            if next_noun.is_some() {
                                next_particle = Some(edge.entry.surface.clone());
                            }
                        }
                        Pos::VerbRentai
                        | Pos::VerbTeForm
                        | Pos::VerbRenyokei
                        | Pos::VerbMizen
                        | Pos::VerbKatei
                        | Pos::ParticleConj
                        | Pos::Punctuation => {
                            next_noun = None;
                            next_particle = None;
                        }
                        _ => {}
                    }

                    let mut next_tokens = st.tokens.clone();
                    next_tokens.push(TokenSpan {
                        reading: edge.entry.reading.clone(),
                        surface: edge.entry.surface.clone(),
                        lemma: edge.entry.lemma.clone(),
                        pos: edge.entry.pos,
                    });

                    chart[edge.end].push(BeamState {
                        cost: st.cost + step_cost,
                        last_pos: edge.entry.pos,
                        last_surface: edge.entry.surface.clone(),
                        last_noun: next_noun,
                        last_particle: next_particle,
                        tokens: next_tokens,
                    });
                }
            }

            for bucket in chart.iter_mut().take(n + 1).skip(pos + 1) {
                if bucket.len() > beam_width * 2 {
                    bucket.sort_by_key(|b| b.cost);
                    let mut deduped: Vec<BeamState> = Vec::with_capacity(beam_width);
                    let mut seen = HashSet::new();
                    for b in bucket.drain(..) {
                        let sig: String = b.tokens.iter().map(|t| t.surface.as_str()).collect();
                        if seen.insert((sig, b.last_pos)) {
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
        for mut b in chart[n].drain(..) {
            // Ending on する's bare stem is rare: 会計士, 選択肢, not 会計+し, 選択+し.
            // Attributive な needs a noun after it: ヴァレンティナ, not ヴァレンティ+な.
            if (b.last_pos == Pos::AuxiliaryTe && b.last_surface == "し")
                || (b.last_pos == Pos::AuxiliaryCopula && b.last_surface == "な")
            {
                b.cost += 150;
            }
            // Nor on a one-kana noun after other words: 窓際, not 窓+胃.
            if b.tokens.len() > 1 && b.tokens.last().is_some_and(is_one_kana_noun) {
                b.cost += ONE_KANA_NOUN_ALONE;
            }
            b.cost += connection_cost(b.last_pos, Pos::Eos);
            b.cost += self.reranker.score_sentence(&b.tokens);
            finals.push((b.cost, b.tokens));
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

/// Characters of a number: digits, kanji numerals, and 何/数/幾 ("how many").
const NUMBER_CHARS: &str = "０１２３４５６７８９〇一二三四五六七八九十百千万億兆京何数幾";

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
    before_prev: Option<&TokenSpan>,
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
    let after_te_form = prev_pos == Pos::VerbTeForm
        || (matches!(
            prev_pos,
            Pos::ParticleConj | Pos::AuxiliaryTe | Pos::AuxiliaryVoice
        ) && prev_surface.ends_with(['て', 'で']));
    // ている with い dropped (読んで+る) needs a real て-form, not particle で (言え+で+る).
    let contracted =
        entry.pos == Pos::AuxiliaryTe && entry.lemma == "いる" && !entry.surface.starts_with('い');
    let real_te_form = prev_pos == Pos::VerbTeForm
        || (matches!(prev_pos, Pos::AuxiliaryTe | Pos::AuxiliaryVoice)
            && prev_surface.ends_with(['て', 'で']));
    if contracted && !real_te_form {
        return PENALTY;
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
