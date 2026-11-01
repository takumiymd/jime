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
