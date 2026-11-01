use crate::collocation::{collocation_bonus, modifier_collocation_bonus};
use crate::grammar::{connection_cost, Pos};
use crate::history::{HistoryStore, UserHistory};
use crate::kana::{
    hiragana_to_katakana, is_single_mora_hiragana, single_mora_candidates, to_fullwidth_ascii,
    to_halfwidth_katakana,
};
use crate::lexicon::{LexEntry, Lexicon};
use crate::rerank::{SentenceReranker, TokenSpan};
use crate::romaji::{
    expand_reading_variants, romaji_to_hiragana, tech_term_surface, typed_tech_readings,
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

        let variants = expand_reading_variants(hira);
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
                edges_at[start].push(LatticeEdge {
                    end: one_end,
                    entry: LexEntry {
                        reading: one_sub.to_string(),
                        surface: one_sub.to_string(),
                        lemma: one_sub.to_string(),
                        pos: Pos::Noun,
                        cost: 195,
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
                        ) {
                            step_cost += collocation_bonus(noun, part, &edge.entry.lemma);
                            step_cost += collocation_bonus(noun, part, &edge.entry.surface);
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
                        | Pos::TemporalNoun
                        | Pos::Counter => {
                            next_noun = Some(edge.entry.surface.clone());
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
                | Pos::Suffix
                | Pos::Punctuation
        );
        if !function_word && is_single_mora_hiragana(&t.reading) {
            return true;
        }
        let is_number = !t.surface.is_empty()
            && t.surface.chars().all(|c| {
                c.is_ascii_digit()
                    || "０１２３４５６７８９〇一二三四五六七八九十百千万億兆何数幾".contains(c)
            });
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
