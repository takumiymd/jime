use crate::converter::Converter;
use crate::kana::hiragana_to_katakana;
use std::time::Instant;

pub struct BenchmarkCase {
    pub category: &'static str,
    pub romaji: &'static str,
    pub expected: &'static str,
    pub mozc_baseline: &'static str,
}

pub const BENCHMARK_CASES: &[BenchmarkCase] = &[
    BenchmarkCase {
        category: "Long Sentence / Weather Collocation",
        romaji: "kyouhaamegafutteirunodekasawomotteittahougaiitoomoimasu",
        expected: "今日は雨が降っているので傘を持っていったほうがいいと思います",
        mozc_baseline: "今日は雨が触っているので傘を持っていったほうがいいと思います",
    },
    BenchmarkCase {
        category: "Mixed Script / Inline Linux",
        romaji: "watashihalinuxdenihongowoututamenoatarashiisofutowotsukutteimasu",
        expected: "私はLinuxで日本語を打つための新しいソフトを作っています",
        mozc_baseline: "私はぃぬxで日本語を打つための新しいソフトを作っています",
    },
    BenchmarkCase {
        category: "Fast Typing / Nasal Ambiguity",
        romaji: "bunshouganagakunarutohenkangazenzenatteinaikotogaooi",
        expected: "文章が長くなると変換が全然合っていないことが多い",
        mozc_baseline: "文章が長くなると変換がゼンゼなっていないことが多い",
    },
    BenchmarkCase {
        category: "Homophone / Particle Disambiguation",
        romaji: "niwaniwaniwaniwatorigairu",
        expected: "庭には二羽鶏がいる",
        mozc_baseline: "庭庭庭鶏がいる",
    },
    BenchmarkCase {
        category: "Business Polite / Long Clause",
        romaji: "konoankennitsuitekakuninshitaikotogaarimasunodegorenrakuwonegaiitashimasu",
        expected: "この案件について確認したいことがありますのでご連絡をお願い致します",
        mozc_baseline: "この案件について確認したいことがありますのでご連絡を願いいたします",
    },
    BenchmarkCase {
        category: "Cross-Particle Collocation (橋/端)",
        romaji: "hashiwohajikaraaruku",
        expected: "橋を端から歩く",
        mozc_baseline: "橋を恥から歩く",
    },
    BenchmarkCase {
        category: "Typo Recovery & Subsidiary Verb Orthography",
        romaji: "atarashiipasukonwokattanodesugasetsuzokugaumakuikimasen",
        expected: "新しいパソコンを買ったのですが接続がうまくいきません",
        mozc_baseline: "新しいパスコンを買ったのですが接続がうまく行きません",
    },
    BenchmarkCase {
        category: "Multi-Clause Daily Conversation",
        romaji: "kanojohakaishadehataraiteirugaamariisogashikunaiyoudesu",
        expected: "彼女は会社で働いているがあまり忙しくないようです",
        mozc_baseline: "彼女は会社で働いているがあまり忙しくないようです",
    },
    BenchmarkCase {
        category: "Dining & Long-Vowel Loanword",
        romaji: "kinooishiiresutorandekareeraisuwotabemashita",
        expected: "昨日美味しいレストランでカレーライスを食べました",
        mozc_baseline: "木の美味しいレストランでかれえライスを食べました",
    },
    BenchmarkCase {
        category: "Classical Ambiguity (すもも)",
        romaji: "sumomomomomomomomonouchi",
        expected: "すもももももももものうち",
        mozc_baseline: "李もももももものうち",
    },
    BenchmarkCase {
        category: "Homophone Quartet (貴社/記者/汽車/帰社)",
        romaji: "kishanokishagakishadekishashita",
        expected: "貴社の記者が汽車で帰社した",
        mozc_baseline: "記者の記者が汽車で帰社した",
    },
    BenchmarkCase {
        category: "Verb Homophone (写真/撮る)",
        romaji: "kouendekireinashashinwotoru",
        expected: "公園で綺麗な写真を撮る",
        mozc_baseline: "公園で綺麗な写真を取る",
    },
    BenchmarkCase {
        category: "Verb Homophone (薬/効く)",
        romaji: "konokusurigayokukiku",
        expected: "この薬がよく効く",
        mozc_baseline: "この薬がよく聞く",
    },
    BenchmarkCase {
        category: "Verb Homophone (計画/立てる vs 家/建てる)",
        romaji: "atarashiikeikakuwotateteiewotateru",
        expected: "新しい計画を立てて家を建てる",
        mozc_baseline: "新しい計画を立てて家を立てる",
    },
    BenchmarkCase {
        category: "Homophone Pair (風邪/引く vs ギター/弾く)",
        romaji: "kazewohiitanodegita-wohiku",
        expected: "風邪を引いたのでギターを弾く",
        mozc_baseline: "風邪を引いたのでギターを引く",
    },
    BenchmarkCase {
        category: "Homophone Pair (暖かい部屋 vs 温かいお茶/淹れる)",
        romaji: "atatakaiheyadeatatakaiochawoireru",
        expected: "暖かい部屋で温かいお茶を淹れる",
        mozc_baseline: "温かい部屋で温かいお茶を入れる",
    },
    BenchmarkCase {
        category: "Homophone Pair (質問/回答 vs 問題/解答)",
        romaji: "shitsumonnikaitoushitekaramondaiwokaitousuru",
        expected: "質問に回答してから問題を解答する",
        mozc_baseline: "質問に回答してから問題を回答する",
    },
    BenchmarkCase {
        category: "Homophone Pair (経費/精算 vs 借金/清算)",
        romaji: "koutsuuhitokeihiwoseisanshiteshakkinwoseisansuru",
        expected: "交通費と経費を精算して借金を清算する",
        mozc_baseline: "交通費と経費を生産して借金を生産する",
    },
    BenchmarkCase {
        category: "Homophone Pair (安全/保障 vs 品質/保証)",
        romaji: "anzenwohoshoushihinshitsuwohoshousuru",
        expected: "安全を保障し品質を保証する",
        mozc_baseline: "安全を保証し品質を保証する",
    },
    BenchmarkCase {
        category: "Medical Collocation (患者/診る)",
        romaji: "byouindesenseigakanjawomiru",
        expected: "病院で先生が患者を診る",
        mozc_baseline: "病院で先生が患者を見る",
    },
    BenchmarkCase {
        category: "Apparel Collocation (靴/履く vs 帽子/被る)",
        romaji: "atarashiikutsuwohaiteboushiwokaburu",
        expected: "新しい靴を履いて帽子を被る",
        mozc_baseline: "新しい靴を吐いて帽子を被る",
    },
    BenchmarkCase {
        category: "Cooking Collocation (お湯/沸かす vs ご飯/炊く)",
        romaji: "asahayakuoyuwowakashitegohanwotaku",
        expected: "朝早くお湯を沸かしてご飯を炊く",
        mozc_baseline: "朝早くお湯を沸かしてご飯を焚く",
    },
    BenchmarkCase {
        category: "Daily Collocation (鍵/掛ける vs 電話/かける)",
        romaji: "heyanokagiwokaketekaratomodachinidenwawokakeru",
        expected: "部屋の鍵を掛けてから友達に電話をかける",
        mozc_baseline: "部屋の鍵をかけてから友達に電話を掛ける",
    },
    BenchmarkCase {
        category: "Mixed Tech Stack (Hyprland / Wayland / Rust)",
        romaji: "watashihahyprlandtowaylandnokankyouderustnokoodowokaiteimasu",
        expected: "私はHyprlandとWaylandの環境でRustのコードを書いています",
        mozc_baseline: "私はhyぷrぁんどとわyぁんどの環境でるstのコードを書いています",
    },
    BenchmarkCase {
        category: "Homophone Pair (地震/揺れる vs 自信/ある)",
        romaji: "ookinajishindeiegayuretagajishingaaru",
        expected: "大きな地震で家が揺れたが自信がある",
        mozc_baseline: "大きな自信で家が揺れたが自信がある",
    },
];

pub const SINGLE_MORA_ROMAJI: &[(&str, &str, usize)] = &[
    ("a", "あ", 5),
    ("i", "い", 26),
    ("u", "う", 16),
    ("e", "え", 17),
    ("o", "お", 11),
    ("ka", "か", 38),
    ("ki", "き", 39),
    ("ku", "く", 21),
    ("ke", "け", 10),
    ("ko", "こ", 29),
    ("sa", "さ", 6),
    ("shi", "し", 15),
    ("su", "す", 11),
    ("se", "せ", 4),
    ("so", "そ", 2),
    ("ta", "た", 1),
    ("chi", "ち", 12),
    ("tsu", "つ", 5),
    ("te", "て", 42),
    ("to", "と", 22),
    ("na", "な", 7),
    ("ni", "に", 21),
    ("nu", "ぬ", 3),
    ("ne", "ね", 8),
    ("no", "の", 2),
    ("ha", "は", 22),
    ("hi", "ひ", 24),
    ("fu", "ふ", 23),
    ("he", "へ", 6),
    ("ho", "ほ", 6),
    ("ma", "ま", 8),
    ("mi", "み", 8),
    ("mu", "む", 3),
    ("me", "め", 12),
    ("mo", "も", 9),
    ("ya", "や", 14),
    ("yu", "ゆ", 7),
    ("yo", "よ", 5),
    ("ra", "ら", 2),
    ("ri", "り", 2),
    ("ru", "る", 2),
    ("re", "れ", 2),
    ("ro", "ろ", 2),
    ("wa", "わ", 15),
    ("nn", "ん", 1),
];

pub struct EvalCase {
    pub input: String,
    pub expected: String,
    pub context: String,
}

impl EvalCase {
    pub fn convert(&self, converter: &Converter) -> crate::converter::ConversionResult {
        let (hira, raw) = self.kana();
        converter.convert_after(&self.context, &hira, raw)
    }

    /// The input as hiragana, and as romaji when it was typed that way.
    pub fn kana(&self) -> (String, Option<&str>) {
        if self.input.is_ascii() {
            (
                crate::romaji::romaji_to_hiragana(&self.input),
                Some(self.input.as_str()),
            )
        } else {
            (crate::kana::katakana_to_hiragana(&self.input), None)
        }
    }
}

/// Parses `input<TAB>expected[<TAB>context]` lines, where `\n` in the context is a new
/// line. Blank lines and lines starting with `#` are skipped.
pub fn parse_eval_cases(text: &str) -> Vec<EvalCase> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut cols = l.split('\t');
            let input = cols.next()?.trim().to_string();
            let expected = cols.next()?.trim().to_string();
            let context = cols.next().unwrap_or("").replace("\\n", "\n");
            Some(EvalCase {
                input,
                expected,
                context,
            })
        })
        .collect()
}

pub struct EvalResult {
    pub input: String,
    pub expected: String,
    pub actual: String,
    pub distance: usize,
}

pub struct EvalSummary {
    pub results: Vec<EvalResult>,
    pub exact: usize,
    pub total_chars: usize,
    pub total_distance: usize,
    pub total_us: u128,
}

impl EvalSummary {
    pub fn sentence_accuracy(&self) -> f64 {
        self.exact as f64 / self.results.len().max(1) as f64
    }

    /// 1 - (character edit distance / expected characters), over the whole set.
    pub fn char_accuracy(&self) -> f64 {
        1.0 - self.total_distance as f64 / self.total_chars.max(1) as f64
    }
}

/// Converts every case with an isolated converter (no user history, no external
/// scorer) so results are reproducible.
pub fn run_eval(cases: &[EvalCase]) -> EvalSummary {
    let converter = Converter::isolated();
    let mut results = Vec::with_capacity(cases.len());
    let (mut exact, mut total_chars, mut total_distance, mut total_us) = (0, 0, 0, 0u128);
    for case in cases {
        let start = Instant::now();
        let res = case.convert(&converter);
        total_us += start.elapsed().as_micros();
        let actual = res.surface();
        let distance = edit_distance(&actual, &case.expected);
        if distance == 0 {
            exact += 1;
        }
        total_chars += case.expected.chars().count();
        total_distance += distance;
        results.push(EvalResult {
            input: case.input.clone(),
            expected: case.expected.clone(),
            actual,
            distance,
        });
    }
    EvalSummary {
        results,
        exact,
        total_chars,
        total_distance,
        total_us,
    }
}

/// The `count` best sentences for each case with their costs, as the lattice ranks
/// them, for `jime eval --nbest`: input, expected, then `cost:sentence` for each, before
/// Kanaformer has a say.
pub fn nbest(cases: &[EvalCase], count: usize) -> Vec<String> {
    let converter = Converter::isolated();
    cases
        .iter()
        .map(|case| {
            let (hira, raw) = case.kana();
            let mut seen = Vec::new();
            let mut line = format!("{}\t{}", case.input, case.expected);
            for (cost, tokens) in converter.explain(&hira, raw) {
                let sentence: String = tokens.iter().map(|t| t.surface.as_str()).collect();
                if seen.len() < count && !seen.contains(&sentence) {
                    line.push_str(&format!("\t{}:{}", cost, sentence));
                    seen.push(sentence);
                }
            }
            line
        })
        .collect()
}

/// Why a case converted wrong, for `jime eval --diagnose`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    /// JIME's words can't spell the expected text.
    Unreachable,
    /// The expected text scores better than the output, but the search dropped it.
    Search,
    /// The output scores better than the expected text.
    Score,
}

/// Sorts each wrong result into a [`Miss`], with how much cheaper the output is
/// than the expected text (negative for a search miss).
pub fn diagnose(results: &[EvalResult]) -> Vec<(usize, Miss, i32)> {
    let converter = Converter::isolated();
    let mut out = Vec::new();
    for (i, r) in results.iter().enumerate() {
        if r.distance == 0 {
            continue;
        }
        let (hira, raw) = if r.input.is_ascii() {
            (
                crate::romaji::romaji_to_hiragana(&r.input),
                Some(r.input.as_str()),
            )
        } else {
            (crate::kana::katakana_to_hiragana(&r.input), None)
        };
        let best = converter.explain(&hira, raw).first().map(|(c, _)| *c);
        let gold = converter
            .explain_target(&hira, raw, &r.expected)
            .map(|(c, _)| c);
        match (best, gold) {
            (Some(b), Some(g)) if g < b => out.push((i, Miss::Search, g - b)),
            (Some(b), Some(g)) => out.push((i, Miss::Score, g - b)),
            _ => out.push((i, Miss::Unreachable, 0)),
        }
    }
    out
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub struct BenchmarkSummary {
    pub mora_total: usize,
    pub mora_rank1_hits: usize,
    pub sentence_total: usize,
    pub sentence_exact_hits: usize,
    pub avg_latency_us: u128,
}

pub fn run_benchmarks(verbose: bool) -> BenchmarkSummary {
    let converter = Converter::isolated();
    let _ = converter.convert_romaji("kyouhaiitenkidesune");
    let mut mora_rank1_hits = 0;

    if verbose {
        println!("=== 1. Single-Hiragana -> Identical Katakana Rank Benchmark ===");
        println!(
            "{:<5} {:<4} {:<6} {:<14} {:<14}",
            "Romaji", "Hira", "Kata", "JIME Rank", "Mozc Rank"
        );
    }

    for &(rom, hira, mozc_rank) in SINGLE_MORA_ROMAJI {
        let res = converter.convert_romaji(rom);
        let expected_kata = hiragana_to_katakana(hira);
        let cands = &res.segments[0].candidates;
        let rank = cands
            .iter()
            .position(|c| c.surface == expected_kata)
            .map(|i| i + 1)
            .unwrap_or(999);
        if rank == 1 {
            mora_rank1_hits += 1;
        }
        if verbose {
            println!(
                "{:<5} {:<4} {:<6} #{:<13} #{:<13}",
                rom, hira, expected_kata, rank, mozc_rank
            );
        }
    }

    if verbose {
        println!(
            "\nSingle-Mora Rank #1 Accuracy: {}/{} ({:.1}%)\n",
            mora_rank1_hits,
            SINGLE_MORA_ROMAJI.len(),
            (mora_rank1_hits as f64 / SINGLE_MORA_ROMAJI.len() as f64) * 100.0
        );
        println!("=== 2. Long-Sentence & Contextual Conversion Benchmark ===");
    }

    let mut sentence_exact_hits = 0;
    let mut total_us = 0u128;

    for case in BENCHMARK_CASES {
        let start = Instant::now();
        let res = converter.convert_romaji(case.romaji);
        let elapsed_us = start.elapsed().as_micros();
        total_us += elapsed_us;
        let actual = res.surface();
        let ok = actual == case.expected;
        if ok {
            sentence_exact_hits += 1;
        }
        if verbose {
            let status = if ok { "PASS" } else { "DIFF" };
            println!("[{}] {} ({} us)", status, case.category, elapsed_us);
            println!("  Input   : {}", case.romaji);
            println!("  JIME    : {}", actual);
            println!("  Expected: {}", case.expected);
            println!("  Mozc    : {}\n", case.mozc_baseline);
        }
    }

    let avg_latency_us = total_us / (BENCHMARK_CASES.len() as u128).max(1);
    if verbose {
        println!(
            "Sentence Accuracy: {}/{} ({:.1}%) | Avg Latency: {} us",
            sentence_exact_hits,
            BENCHMARK_CASES.len(),
            (sentence_exact_hits as f64 / BENCHMARK_CASES.len() as f64) * 100.0,
            avg_latency_us
        );
    }

    BenchmarkSummary {
        mora_total: SINGLE_MORA_ROMAJI.len(),
        mora_rank1_hits,
        sentence_total: BENCHMARK_CASES.len(),
        sentence_exact_hits,
        avg_latency_us,
    }
}
