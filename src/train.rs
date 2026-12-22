//! Learns `data/learned_costs.tsv` from example sentences (`jime train`).
//!
//! Each example is the kana a user would type and the text it should become. When
//! JIME converts it wrong, the corrections on the cheapest path that spells the right
//! text get cheaper and those on the wrong path dearer (see [`crate::learned`]). A
//! right result does the same against the next-best sentence while that one is within
//! a margin. Corrections are averaged over all steps, so the last few examples don't
//! dominate, then capped and pruned.

use crate::benchmark::EvalCase;
use crate::converter::Converter;
use crate::kana::katakana_to_hiragana;
use crate::learned::{path_features, Feature, LearnedCosts};
use crate::romaji::romaji_to_hiragana;
use std::collections::HashMap;

pub struct TrainOptions {
    pub epochs: usize,
    /// How much one wrong example moves each correction.
    pub step: i32,
    pub max_abs: i32,
    /// Corrections smaller than this are dropped. The default, two steps' worth,
    /// halves the file without changing the score on held-out sentences. Cost bands
    /// and pairs of parts of speech are kept from `CLASS_MIN_ABS` up.
    pub min_abs: i32,
    /// Corrections changed by fewer examples than this are dropped: one sentence
    /// is not enough evidence to reorder words for everyone.
    pub min_support: u32,
    /// Which kinds to learn: any of `w` (words), `p` (pairs), `c` (collocations),
    /// `q` (a word next to a part of speech), `b` (cost bands), `k` (pairs of
    /// parts of speech), `h` (triggers between content words).
    pub kinds: String,
    pub anchor_weight: usize,
    /// A right example still moves the corrections while the next-best sentence costs
    /// less than this much more. Wider margins score better on held-out sentences (20
    /// to 320 was tried) and make the file larger. 0 turns this off.
    pub margin: i32,
    pub seed: u64,
    pub threads: usize,
}

impl Default for TrainOptions {
    fn default() -> Self {
        Self {
            epochs: 10,
            step: 10,
            max_abs: 400,
            min_abs: 20,
            min_support: 2,
            kinds: "wpcqbkh".to_string(),
            anchor_weight: 300,
            margin: 320,
            seed: 1,
            threads: std::thread::available_parallelism().map_or(4, |n| n.get()),
        }
    }
}

/// What one example asks for: the right path's corrections minus the wrong one's.
enum Outcome {
    Right,
    /// The right text can't be spelled with JIME's words.
    Unreachable,
    /// Converted wrong.
    Update(HashMap<Feature, i32>),
    /// Converted right, but the next-best sentence was within the margin.
    Widen(HashMap<Feature, i32>),
}

/// A word next to a part of speech fires on almost every step, so it moves in
/// smaller steps and stays smaller, or it drifts into an offset on every path.
const POS_PAIR_STEP_DIVISOR: i32 = 3;
const POS_PAIR_MAX_ABS: i32 = 150;

/// A cost band or a pair of parts of speech fires on every word of every path,
/// so these move in the smallest steps.
const CLASS_STEP_DIVISOR: i32 = 10;
const CLASS_MAX_ABS: i32 = 300;
const CLASS_MIN_ABS: i32 = 3;

fn step_for(f: &Feature, step: i32) -> i32 {
    match kind_of(f) {
        'q' => (step / POS_PAIR_STEP_DIVISOR).max(1),
        'b' | 'k' => (step / CLASS_STEP_DIVISOR).max(1),
        _ => step,
    }
}

fn max_abs_for(f: &Feature, max_abs: i32) -> i32 {
    match kind_of(f) {
        'q' => max_abs.min(POS_PAIR_MAX_ABS),
        'b' | 'k' => max_abs.min(CLASS_MAX_ABS),
        _ => max_abs,
    }
}

fn min_abs_for(f: &Feature, min_abs: i32) -> i32 {
    match kind_of(f) {
        'b' | 'k' => min_abs.min(CLASS_MIN_ABS),
        _ => min_abs,
    }
}

fn kind_of(f: &Feature) -> char {
    match f {
        Feature::Word(..) => 'w',
        Feature::Pair(..) => 'p',
        Feature::Colloc(..) => 'c',
        Feature::PosNext(..) | Feature::PrevPos(..) => 'q',
        Feature::Band(..) => 'b',
        Feature::PosPos(..) => 'k',
        Feature::Trigger(..) => 'h',
    }
}

fn spelling(tokens: &[crate::rerank::TokenSpan]) -> String {
    tokens.iter().map(|t| t.surface.as_str()).collect()
}

fn judge(
    conv: &Converter,
    case: &EvalCase,
    learned: &LearnedCosts,
    kinds: &str,
    margin: i32,
) -> Outcome {
    let (hira, raw) = if case.input.is_ascii() {
        (romaji_to_hiragana(&case.input), Some(case.input.as_str()))
    } else {
        (katakana_to_hiragana(&case.input), None)
    };
    let paths = conv.best_paths(&hira, raw, learned, None);
    let Some((best_cost, pred)) = paths.first() else {
        return Outcome::Unreachable;
    };
    // The right path, and the wrong one it has to beat.
    let was_right = spelling(pred) == case.expected;
    let (gold, rival) = if was_right {
        let rival = paths
            .iter()
            .find(|(_, t)| spelling(t) != case.expected)
            .filter(|(cost, _)| margin > 0 && cost - best_cost < margin);
        match rival {
            Some((_, rival)) => (pred.clone(), rival),
            None => return Outcome::Right,
        }
    } else {
        match conv.best_path(&hira, raw, learned, Some(&case.expected)) {
            Some(gold) => (gold, pred),
            None => return Outcome::Unreachable,
        }
    };
    let mut diff: HashMap<Feature, i32> = HashMap::new();
    for f in path_features(&gold) {
        *diff.entry(f).or_default() += 1;
    }
    for f in path_features(rival) {
        *diff.entry(f).or_default() -= 1;
    }
    diff.retain(|f, n| *n != 0 && kinds.contains(kind_of(f)));
    if was_right {
        Outcome::Widen(diff)
    } else {
        Outcome::Update(diff)
    }
}

fn judge_all(
    cases: &[EvalCase],
    learned: &LearnedCosts,
    threads: usize,
    kinds: &str,
    margin: i32,
) -> Vec<Outcome> {
    let chunk = cases.len().div_ceil(threads.max(1)).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    let conv = Converter::isolated();
                    part.iter()
                        .map(|c| judge(&conv, c, learned, kinds, margin))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("training thread panicked"))
            .collect()
    })
}

/// The cases whose right text can't be spelled with JIME's words at all, which
/// usually means a missing dictionary word or verb form.
pub fn unreachable(cases: &[EvalCase], threads: usize) -> Vec<&EvalCase> {
    let learned = LearnedCosts::default();
    judge_all(cases, &learned, threads, "", 0)
        .iter()
        .zip(cases)
        .filter(|(o, _)| matches!(o, Outcome::Unreachable))
        .map(|(_, c)| c)
        .collect()
}

pub fn exact_rate(cases: &[EvalCase], learned: &LearnedCosts, threads: usize) -> f64 {
    // With no margin asked for, every right conversion comes back as `Right`.
    let right = judge_all(cases, learned, threads, "", 0)
        .iter()
        .filter(|o| matches!(o, Outcome::Right))
        .count();
    right as f64 / cases.len().max(1) as f64
}

struct Weight {
    value: i64,
    /// Sum of (step number × change), for the running average.
    weighted_changes: i64,
    /// Examples that changed it.
    support: u32,
}

fn averaged(weights: &HashMap<Feature, Weight>, steps: i64, opts: &TrainOptions) -> LearnedCosts {
    let mut out = LearnedCosts::default();
    for (f, w) in weights {
        let avg = w.value as f64 - w.weighted_changes as f64 / steps.max(1) as f64;
        let max_abs = max_abs_for(f, opts.max_abs);
        let v = (avg.round() as i32).clamp(-max_abs, max_abs);
        if v.abs() >= min_abs_for(f, opts.min_abs) && w.support >= opts.min_support {
            out.add(f, v);
        }
    }
    out
}

/// Trains on `train` plus `anchors` (conversions that must stay right, seen
/// `anchor_weight` times per epoch) and returns the last epoch's corrections, with
/// the anchors repaired. `dev` is only scored for the log: on a thousand sentences,
/// epochs differ more by chance than by merit, so none is picked by its score.
pub fn train(
    train: &[EvalCase],
    anchors: &[EvalCase],
    dev: &[EvalCase],
    opts: &TrainOptions,
    mut log: impl FnMut(&str),
) -> LearnedCosts {
    let mut examples: Vec<&EvalCase> = train.iter().collect();
    for _ in 0..opts.anchor_weight {
        examples.extend(anchors.iter());
    }
    let mut weights: HashMap<Feature, Weight> = HashMap::new();
    let mut current = LearnedCosts::default();
    let mut steps: i64 = 0;
    let mut last = LearnedCosts::default();
    let anchors_right = |learned: &LearnedCosts| {
        (exact_rate(anchors, learned, opts.threads) * anchors.len() as f64).round() as usize
    };
    if !dev.is_empty() {
        let base = exact_rate(dev, &current, opts.threads);
        log(&format!(
            "before training: dev exact {:.2}%, anchors {}/{}",
            base * 100.0,
            anchors_right(&current),
            anchors.len()
        ));
    }

    // Examples are visited in a fixed shuffled order, judged in batches against
    // the corrections as they stood at the start of the batch.
    let mut order: Vec<usize> = (0..examples.len()).collect();
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15 ^ opts.seed.wrapping_mul(0xD1B5_4A32_D192_ED03);
    let batch = (opts.threads * 16).max(1);
    for epoch in 1..=opts.epochs {
        for i in (1..order.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            order.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        let (mut right, mut close, mut unreachable, mut updated) = (0, 0, 0, 0);
        for idxs in order.chunks(batch) {
            let cases: Vec<EvalCase> = idxs
                .iter()
                .map(|&i| EvalCase {
                    input: examples[i].input.clone(),
                    expected: examples[i].expected.clone(),
                    context: examples[i].context.clone(),
                })
                .collect();
            for outcome in judge_all(&cases, &current, opts.threads, &opts.kinds, opts.margin) {
                steps += 1;
                let diff = match outcome {
                    Outcome::Right => {
                        right += 1;
                        continue;
                    }
                    Outcome::Unreachable => {
                        unreachable += 1;
                        continue;
                    }
                    Outcome::Update(diff) => {
                        updated += 1;
                        diff
                    }
                    Outcome::Widen(diff) => {
                        close += 1;
                        diff
                    }
                };
                for (f, n) in diff {
                    // Lower cost for what the right path used.
                    let change = -(n as i64) * step_for(&f, opts.step) as i64;
                    current.add(&f, change as i32);
                    let w = weights.entry(f).or_insert(Weight {
                        value: 0,
                        weighted_changes: 0,
                        support: 0,
                    });
                    w.value += change;
                    w.weighted_changes += steps * change;
                    w.support += 1;
                }
            }
        }
        let avg = averaged(&weights, steps, opts);
        let mut msg = format!(
            "epoch {}: {} right, {} right but close, {} corrected, {} unreachable; {} corrections",
            epoch,
            right,
            close,
            updated,
            unreachable,
            avg.len()
        );
        let kept = anchors_right(&avg);
        msg.push_str(&format!("; anchors {}/{}", kept, anchors.len()));
        if !dev.is_empty() {
            let rate = exact_rate(dev, &avg, opts.threads);
            msg.push_str(&format!("; dev exact {:.2}%", rate * 100.0));
        }
        log(&msg);
        last = avg;
    }
    repair_anchors(&mut last, anchors, opts, &mut log);
    last
}

/// Nudges the corrections one step per wrong anchor per round until every anchor
/// converts right, for up to 50 rounds. Averaging can leave a few just wrong.
fn repair_anchors(
    learned: &mut LearnedCosts,
    anchors: &[EvalCase],
    opts: &TrainOptions,
    log: &mut impl FnMut(&str),
) {
    for round in 1..=50 {
        let mut wrong = 0;
        let outcomes = judge_all(anchors, learned, opts.threads, &opts.kinds, 0);
        for outcome in outcomes {
            if let Outcome::Update(diff) = outcome {
                wrong += 1;
                for (f, n) in diff {
                    learned.add(&f, -n * step_for(&f, opts.step));
                }
            }
        }
        if wrong == 0 {
            if round > 1 {
                log(&format!("anchors repaired in {} rounds", round - 1));
            }
            return;
        }
    }
    log("some anchors still convert wrong after repair");
}
