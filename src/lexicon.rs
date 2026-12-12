use crate::grammar::Pos;
use crate::kana::is_hiragana_char;
use crate::learned::FastMap;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexEntry {
    pub reading: String,
    pub surface: String,
    pub lemma: String,
    pub pos: Pos,
    pub cost: i32,
    /// [`cost_band`] of the word's cost before any learned correction.
    pub band: u8,
}

/// About how many readings the dictionary ends up with, to size its table once.
const READINGS_HINT: usize = 300_000;

pub const COST_BANDS: usize = 64;

/// The band a dictionary cost falls in. Words in one band are about equally common;
/// `jime train` learns a correction per part of speech and band, which spreads common
/// and rare words further apart than the dictionary's narrow cost range.
pub fn cost_band(cost: i32) -> u8 {
    (cost.clamp(0, 8 * COST_BANDS as i32 - 1) / 8) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerbClass {
    GodanU,
    GodanKu,
    GodanIku,
    GodanGu,
    GodanSu,
    GodanTsu,
    GodanNu,
    GodanBu,
    GodanMu,
    GodanRu,
    Ichidan,
}

pub struct Lexicon {
    by_reading: FastMap<String, Vec<LexEntry>>,
    max_reading_bytes: usize,
}

static GLOBAL_LEXICON: OnceLock<Lexicon> = OnceLock::new();

impl Lexicon {
    pub fn global() -> &'static Lexicon {
        GLOBAL_LEXICON.get_or_init(Self::build)
    }

    pub fn lookup(&self, reading: &str) -> &[LexEntry] {
        self.by_reading
            .get(reading)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn max_reading_bytes(&self) -> usize {
        self.max_reading_bytes
    }

    pub fn readings(&self) -> impl Iterator<Item = &str> {
        self.by_reading.keys().map(|s| s.as_str())
    }

    fn add(&mut self, reading: &str, surface: &str, lemma: &str, pos: Pos, cost: i32) {
        if reading.is_empty() {
            return;
        }
        if reading.len() > self.max_reading_bytes {
            self.max_reading_bytes = reading.len();
        }
        let list = self.by_reading.entry(reading.to_string()).or_default();
        if !list
            .iter()
            .any(|e| e.surface == surface && e.pos == pos && e.lemma == lemma)
        {
            list.push(LexEntry {
                reading: reading.to_string(),
                surface: surface.to_string(),
                lemma: lemma.to_string(),
                pos,
                cost,
                band: cost_band(cost),
            });
        }
    }

    fn add_word(&mut self, reading: &str, surface: &str, pos: Pos, cost: i32) {
        self.add(reading, surface, surface, pos, cost);
    }

    fn add_verb(&mut self, stem_r: &str, stem_s: &str, class: VerbClass, base_cost: i32) {
        let (end_dict, end_renyo, end_mizen, end_katei, end_te, end_ta, end_tara) = match class {
            VerbClass::GodanU => ("う", "い", "わ", "え", "って", "った", "ったら"),
            VerbClass::GodanKu => ("く", "き", "か", "け", "いて", "いた", "いたら"),
            VerbClass::GodanIku => ("く", "き", "か", "け", "って", "った", "ったら"),
            VerbClass::GodanGu => ("ぐ", "ぎ", "が", "げ", "いで", "いだ", "いだら"),
            VerbClass::GodanSu => ("す", "し", "さ", "せ", "して", "した", "したら"),
            VerbClass::GodanTsu => ("つ", "ち", "た", "て", "って", "った", "ったら"),
            VerbClass::GodanNu => ("ぬ", "に", "な", "ね", "んで", "んだ", "んだら"),
            VerbClass::GodanBu => ("ぶ", "び", "ば", "べ", "んで", "んだ", "んだら"),
            VerbClass::GodanMu => ("む", "み", "ま", "め", "んで", "んだ", "んだら"),
            VerbClass::GodanRu => ("る", "り", "ら", "れ", "って", "った", "ったら"),
            VerbClass::Ichidan => ("る", "", "", "れ", "て", "た", "たら"),
        };

        let lemma = format!("{}{}", stem_s, end_dict);
        self.add(
            &format!("{}{}", stem_r, end_dict),
            &lemma,
            &lemma,
            Pos::VerbRentai,
            base_cost,
        );
        let renyo_r = format!("{}{}", stem_r, end_renyo);
        let renyo_s = format!("{}{}", stem_s, end_renyo);
        if !renyo_r.is_empty() {
            self.add(
                &renyo_r,
                &renyo_s,
                &lemma,
                Pos::VerbRenyokei,
                base_cost + 20,
            );
        }
        let mizen_r = format!("{}{}", stem_r, end_mizen);
        let mizen_s = format!("{}{}", stem_s, end_mizen);
        if !mizen_r.is_empty() {
            self.add(&mizen_r, &mizen_s, &lemma, Pos::VerbMizen, base_cost + 30);
        }
        let katei_r = format!("{}{}ば", stem_r, end_katei);
        let katei_s = format!("{}{}ば", stem_s, end_katei);
        self.add(&katei_r, &katei_s, &lemma, Pos::VerbKatei, base_cost + 25);

        let te_r = format!("{}{}", stem_r, end_te);
        let te_s = format!("{}{}", stem_s, end_te);
        self.add(&te_r, &te_s, &lemma, Pos::VerbTeForm, base_cost + 10);

        let ta_r = format!("{}{}", stem_r, end_ta);
        let ta_s = format!("{}{}", stem_s, end_ta);
        self.add(&ta_r, &ta_s, &lemma, Pos::VerbRentai, base_cost + 15);

        let tara_r = format!("{}{}", stem_r, end_tara);
        let tara_s = format!("{}{}", stem_s, end_tara);
        self.add(&tara_r, &tara_s, &lemma, Pos::VerbKatei, base_cost + 35);

        // 〜たり (読んだり, 食べたり) behaves like a て-form: 読んだりする.
        self.add(
            &format!("{}り", ta_r),
            &format!("{}り", ta_s),
            &lemma,
            Pos::VerbTeForm,
            base_cost + 25,
        );

        // Imperative (聞け, 食べろ) and volitional (行こう, 食べよう).
        let (end_imperative, end_volitional) = match class {
            VerbClass::Ichidan => ("ろ", "よう"),
            VerbClass::GodanU => ("え", "おう"),
            VerbClass::GodanKu | VerbClass::GodanIku => ("け", "こう"),
            VerbClass::GodanGu => ("げ", "ごう"),
            VerbClass::GodanSu => ("せ", "そう"),
            VerbClass::GodanTsu => ("て", "とう"),
            VerbClass::GodanNu => ("ね", "のう"),
            VerbClass::GodanBu => ("べ", "ぼう"),
            VerbClass::GodanMu => ("め", "もう"),
            VerbClass::GodanRu => ("れ", "ろう"),
        };
        for (ending, extra) in [(end_imperative, 30), (end_volitional, 20)] {
            self.add(
                &format!("{}{}", stem_r, ending),
                &format!("{}{}", stem_s, ending),
                &lemma,
                Pos::VerbRentai,
                base_cost + extra,
            );
        }

        self.add(
            &format!("{}ます", renyo_r),
            &format!("{}ます", renyo_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 12,
        );
        self.add(
            &format!("{}ました", renyo_r),
            &format!("{}ました", renyo_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 14,
        );
        self.add(
            &format!("{}ません", renyo_r),
            &format!("{}ません", renyo_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 16,
        );
        self.add(
            &format!("{}たい", renyo_r),
            &format!("{}たい", renyo_s),
            &lemma,
            Pos::Adjective,
            base_cost + 14,
        );
        self.add(
            &format!("{}やすい", renyo_r),
            &format!("{}やすい", renyo_s),
            &lemma,
            Pos::Adjective,
            base_cost + 22,
        );
        self.add(
            &format!("{}にくい", renyo_r),
            &format!("{}にくい", renyo_s),
            &lemma,
            Pos::Adjective,
            base_cost + 24,
        );
        self.add(
            &format!("{}ない", mizen_r),
            &format!("{}ない", mizen_s),
            &lemma,
            Pos::Adjective,
            base_cost + 14,
        );
        self.add(
            &format!("{}なかった", mizen_r),
            &format!("{}なかった", mizen_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 18,
        );
        self.add(
            &format!("{}いる", te_r),
            &format!("{}いる", te_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 16,
        );
        self.add(
            &format!("{}います", te_r),
            &format!("{}います", te_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 16,
        );
        self.add(
            &format!("{}いた", te_r),
            &format!("{}いた", te_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 18,
        );
        self.add(
            &format!("{}ください", te_r),
            &format!("{}ください", te_s),
            &lemma,
            Pos::VerbRentai,
            base_cost + 14,
        );

        // Spoken contractions of てしまう and ておく: 読んじゃった, 書いちゃう, 買っとく,
        // 開けといて.
        {
            let voiced = end_te.ends_with('で');
            let (cha, to) = if voiced {
                ("じゃ", "ど")
            } else {
                ("ちゃ", "と")
            };
            let onbin_r = &te_r[..te_r.len() - 'て'.len_utf8()];
            let onbin_s = &te_s[..te_s.len() - 'て'.len_utf8()];
            let forms: [(&str, &str, Pos, i32); 13] = [
                (cha, "う", Pos::VerbRentai, 24),
                (cha, "った", Pos::VerbRentai, 22),
                (cha, "って", Pos::VerbTeForm, 26),
                (cha, "います", Pos::VerbRentai, 26),
                (cha, "いました", Pos::VerbRentai, 26),
                // ては said as ちゃ (聞いちゃだめ, 行っちゃいけない), and ちゃう's
                // imperative and volitional (言っちゃえ, 買っちゃおう).
                (cha, "", Pos::VerbKatei, 32),
                (cha, "え", Pos::VerbRentai, 32),
                (cha, "おう", Pos::VerbRentai, 30),
                (to, "く", Pos::VerbRentai, 26),
                (to, "いた", Pos::VerbRentai, 26),
                (to, "いて", Pos::VerbTeForm, 26),
                (to, "こう", Pos::VerbRentai, 28),
                (to, "かない", Pos::Adjective, 30),
            ];
            for (head, tail, pos, extra) in forms {
                self.add(
                    &format!("{}{}{}", onbin_r, head, tail),
                    &format!("{}{}{}", onbin_s, head, tail),
                    &lemma,
                    pos,
                    base_cost + extra,
                );
            }
        }
    }

    /// Like `add_verb`, but a form only fills a gap: it is skipped when its reading
    /// already has the same surface and part of speech, and otherwise ranks after
    /// every word already on that reading (係り goes after 係 for かかり).
    fn add_verb_filling_gaps(&mut self, stem_r: &str, stem_s: &str, class: VerbClass, cost: i32) {
        let mut forms = Lexicon {
            by_reading: FastMap::default(),
            max_reading_bytes: 0,
        };
        forms.add_verb(stem_r, stem_s, class, cost);
        self.fill_gaps(forms);
    }

    /// The forms of a する verb written with one kanji (達する, 窮する, 愛する): the
    /// kanji is not a word on its own, so 達+した can't be built from a noun. Forms
    /// only fill gaps, like `add_verb_filling_gaps`.
    fn add_suru_verb_filling_gaps(&mut self, stem_r: &str, stem_s: &str, cost: i32) {
        let mut forms = Lexicon {
            by_reading: FastMap::default(),
            max_reading_bytes: 0,
        };
        let lemma = format!("{}する", stem_s);
        let endings: [(&str, Pos, i32); 20] = [
            ("し", Pos::VerbRenyokei, 20),
            ("して", Pos::VerbTeForm, 10),
            ("した", Pos::VerbRentai, 15),
            ("したら", Pos::VerbKatei, 35),
            ("したり", Pos::VerbTeForm, 25),
            ("しない", Pos::Adjective, 14),
            ("しなかった", Pos::VerbRentai, 18),
            ("します", Pos::VerbRentai, 12),
            ("しました", Pos::VerbRentai, 14),
            ("しません", Pos::VerbRentai, 16),
            ("したい", Pos::Adjective, 14),
            ("しよう", Pos::VerbRentai, 20),
            ("すれば", Pos::VerbKatei, 25),
            ("している", Pos::VerbRentai, 16),
            ("しています", Pos::VerbRentai, 16),
            ("していた", Pos::VerbRentai, 18),
            ("される", Pos::VerbRentai, 22),
            ("された", Pos::VerbRentai, 24),
            ("されて", Pos::VerbTeForm, 24),
            ("せず", Pos::VerbTeForm, 26),
        ];
        for (ending, pos, extra) in endings {
            forms.add(
                &format!("{}{}", stem_r, ending),
                &format!("{}{}", stem_s, ending),
                &lemma,
                pos,
                cost + extra,
            );
        }
        self.fill_gaps(forms);
    }

    /// Adds each form in `forms` unless its reading already has that surface and
    /// part of speech, ranking it after every word already on the reading.
    fn fill_gaps(&mut self, forms: Lexicon) {
        // The map has no set order; sort so equal costs rank the same on every run.
        let mut forms: Vec<LexEntry> = forms.by_reading.into_values().flatten().collect();
        forms.sort_by(|a, b| {
            (&a.reading, a.cost, &a.surface).cmp(&(&b.reading, b.cost, &b.surface))
        });
        for form in forms {
            let existing = self.lookup(&form.reading);
            if existing
                .iter()
                .any(|e| e.surface == form.surface && e.pos == form.pos)
            {
                continue;
            }
            let cost = existing
                .iter()
                .map(|e| e.cost + 1)
                .max()
                .map_or(form.cost, |after| form.cost.max(after));
            self.add(&form.reading, &form.surface, &form.lemma, form.pos, cost);
        }
    }

    fn add_adj(&mut self, stem_r: &str, stem_s: &str, base_cost: i32) {
        let lemma = format!("{}い", stem_s);
        self.add(
            &format!("{}い", stem_r),
            &lemma,
            &lemma,
            Pos::Adjective,
            base_cost,
        );
        self.add(
            &format!("{}く", stem_r),
            &format!("{}く", stem_s),
            &lemma,
            Pos::AdjectiveKu,
            base_cost + 15,
        );
        self.add(
            &format!("{}くて", stem_r),
            &format!("{}くて", stem_s),
            &lemma,
            Pos::VerbKatei,
            base_cost + 25,
        );
        self.add(
            &format!("{}かった", stem_r),
            &format!("{}かった", stem_s),
            &lemma,
            Pos::Adjective,
            base_cost + 25,
        );
        self.add(
            &format!("{}ければ", stem_r),
            &format!("{}ければ", stem_s),
            &lemma,
            Pos::VerbKatei,
            base_cost + 35,
        );
        self.add(
            &format!("{}くない", stem_r),
            &format!("{}くない", stem_s),
            &lemma,
            Pos::Adjective,
            base_cost + 20,
        );
    }

    /// Loads `reading<TAB>surface<TAB>code<TAB>cost` lines. Lines starting with `#` are comments.
    /// Verb codes: V works out the conjugation class from the spelling; 5 (五段, Godan)
    /// and 1 (一段, Ichidan) state it for verbs whose spelling fits both (焦る, 身にしみる).
    fn load_tsv(&mut self, text: &str) {
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let mut parts = line.split('\t');
            let (Some(r), Some(s), Some(code), Some(cost_s)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(cost) = cost_s.parse::<i32>() else {
                continue;
            };
            let pos = match code {
                "N" => Pos::Noun,
                "S" => Pos::NounSahen,
                "A" => Pos::NounNa,
                "P" => Pos::ProperNoun,
                "R" => Pos::Pronoun,
                "T" => Pos::TemporalNoun,
                "F" => Pos::FormalNoun,
                "C" => Pos::Counter,
                "X" => Pos::Suffix,
                "Q" => Pos::Prefix,
                "D" => Pos::Adverb,
                "E" => Pos::Determiner,
                "J" => Pos::Conjunction,
                "I" => Pos::Adjective,
                "K" => Pos::AdjectiveKu,
                "V" | "5" | "1" => Pos::VerbRentai,
                "Y" => Pos::VerbRenyokei,
                _ => Pos::Noun,
            };
            self.add_word(r, s, pos, cost);
            if code == "I" && r.ends_with('い') && s.ends_with('い') && r.chars().count() >= 3 {
                let sr = &r[..r.len() - 'い'.len_utf8()];
                let ss = &s[..s.len() - 'い'.len_utf8()];
                self.add_adj(sr, ss, cost);
            } else if code == "V"
                && r.ends_with("する")
                && s.ends_with("する")
                && s.chars().rev().nth(2).is_some_and(is_kanji)
            {
                let (sr, ss) = (&r[..r.len() - "する".len()], &s[..s.len() - "する".len()]);
                self.add_suru_verb_filling_gaps(sr, ss, cost);
            } else if matches!(code, "V" | "5" | "1")
                && s.chars().count() >= 2
                && (r.chars().count() >= 3 || short_verb_conjugates(r, s, cost))
            {
                let class = match code {
                    "5" => godan_class(r, s),
                    "1" => (r.ends_with('る') && s.ends_with('る')).then_some(VerbClass::Ichidan),
                    _ => verb_class(r, s),
                };
                if let Some(vc) = class {
                    let last = r.chars().last().map_or(0, char::len_utf8);
                    let (stem_r, stem_s) = (&r[..r.len() - last], &s[..s.len() - last]);
                    // Verbs conjugated since JIME 0.1.0 (V verbs ending in う…む, or in る
                    // after an え-row kana) keep every form. The rest only fill gaps, so
                    // their forms don't push 係 or あたり out of the lattice.
                    let before_ru = s.chars().rev().nth(1);
                    let original = code == "V"
                        && r.chars().count() >= 3
                        && (!r.ends_with('る')
                            || before_ru.is_some_and(|c| {
                                is_hiragana_char(c) && kana_vowel(c) == Some('e')
                            }));
                    if original {
                        self.add_verb(stem_r, stem_s, vc, cost);
                    } else {
                        self.add_verb_filling_gaps(stem_r, stem_s, vc, cost);
                    }
                }
            }
        }
    }

    /// Adds "looks ..." (楽しそう) and "too ..." (ヤバすぎ) forms of every adjective.
    /// A derived form never outranks a word that already has its reading, so
    /// かわいそう stays 可哀想 first.
    fn add_adjective_derivatives(&mut self) {
        let mut adjectives: Vec<(String, String, String, i32)> = Vec::new();
        for list in self.by_reading.values() {
            for e in list {
                if e.pos != Pos::Adjective || e.surface != e.lemma || e.reading == "いい" {
                    continue;
                }
                if let (Some(r), Some(s)) =
                    (e.reading.strip_suffix('い'), e.surface.strip_suffix('い'))
                {
                    if !r.is_empty() && !s.is_empty() {
                        adjectives.push((r.to_string(), s.to_string(), e.surface.clone(), e.cost));
                    }
                }
            }
        }
        // The map has no set order; sort so ties (暑そう, 熱そう) rank the same on every run.
        adjectives.sort_by(|a, b| (a.3, &a.0, &a.1).cmp(&(b.3, &b.0, &b.1)));

        const GARU_MAX_COST: i32 = 205;
        const GARU_STEMS: [&str; 13] = [
            "こわ",
            "いた",
            "さむ",
            "あつ",
            "つよ",
            "おもしろ",
            "ねむ",
            "ねむた",
            "けむた",
            "かゆ",
            "えら",
            "めんどうくさ",
            "おもた",
        ];
        let mut feeling_stems: Vec<(String, String, i32)> = Vec::new();
        let mut quality_nouns: Vec<(String, String, String, i32)> = Vec::new();
        let mut derived: Vec<(String, String, String, Pos, i32)> = Vec::new();
        for (r, s, lemma, cost) in adjectives {
            // よい and ない take さ before そう: よさそう, なさそう. ない also before すぎる.
            let sou_infix = if r == "よ" || r == "な" { "さ" } else { "" };
            let sugi_infix = if r == "な" { "さ" } else { "" };
            let sugiru = format!("{}{}すぎる", s, sugi_infix);
            // Kana spellings (よさそう) rank after kanji ones (良さそう).
            let kana_penalty = if s.chars().all(|c| ('ぁ'..='ゖ').contains(&c)) {
                20
            } else {
                0
            };
            let forms = [
                (sou_infix, "そう", Pos::NounNa, 20, &lemma),
                (sou_infix, "そうな", Pos::Determiner, 25, &lemma),
                (sugi_infix, "すぎる", Pos::VerbRentai, 20, &sugiru),
                (sugi_infix, "すぎ", Pos::Noun, 22, &sugiru),
                (sugi_infix, "すぎた", Pos::VerbRentai, 25, &sugiru),
                (sugi_infix, "すぎて", Pos::VerbTeForm, 25, &sugiru),
            ];
            // The noun of the quality (明るさ, 冷たさ), unless the dictionary lists it.
            quality_nouns.push((
                format!("{}さ", r),
                format!("{}さ", s),
                lemma.clone(),
                cost + 24,
            ));
            // "Shows the feeling" (恥ずかしがる, 寒がり, 欲しがっている), for feelings
            // and sensations: the common しい adjectives and a few others.
            if (r.ends_with('し') && cost <= GARU_MAX_COST) || GARU_STEMS.contains(&r.as_str()) {
                feeling_stems.push((format!("{}が", r), format!("{}が", s), cost + 30));
            }
            for (infix, ending, pos, extra, form_lemma) in forms {
                derived.push((
                    format!("{}{}{}", r, infix, ending),
                    format!("{}{}{}", s, infix, ending),
                    form_lemma.clone(),
                    pos,
                    cost + extra + kana_penalty,
                ));
            }
        }
        // Rank after the words that already had the reading, judged before any derived
        // form is added, so derived forms keep their own order among themselves.
        let derived: Vec<_> = derived
            .into_iter()
            .map(|(reading, surface, lemma, pos, cost)| {
                let existing_best = self
                    .by_reading
                    .get(&reading)
                    .and_then(|list| list.iter().map(|e| e.cost).min());
                let cost = existing_best.map_or(cost, |best| cost.max(best + 1));
                (reading, surface, lemma, pos, cost)
            })
            .collect();
        for (reading, surface, lemma, pos, cost) in derived {
            self.add(&reading, &surface, &lemma, pos, cost);
        }
        for (reading, surface, lemma, cost) in quality_nouns {
            let existing = self.lookup(&reading);
            if existing.iter().any(|e| e.surface == surface) {
                continue;
            }
            let cost = existing
                .iter()
                .map(|e| e.cost + 1)
                .min()
                .map_or(cost, |after| cost.max(after));
            self.add(&reading, &surface, &lemma, Pos::Noun, cost);
        }
        for (stem_r, stem_s, cost) in feeling_stems {
            self.add_verb_filling_gaps(&stem_r, &stem_s, VerbClass::GodanRu, cost);
        }
    }

    /// Adds the missing attributive and adverb forms (確実な, 確実に) of common
    /// な-adjectives, ranked after words that already have the reading. Rare words and
    /// readings are left out: 粋に would split 行きにくい, and 下手 read したて would
    /// make したてなおし 下手な推し.
    fn add_na_adjective_forms(&mut self) {
        const MAX_COST: i32 = 215;
        // Each spelling's cheapest reading (下手 → へた).
        let mut main_reading: HashMap<&str, (i32, &str)> = HashMap::new();
        for e in self.by_reading.values().flatten() {
            if e.pos == Pos::NounNa && e.surface == e.lemma {
                let best = main_reading
                    .entry(&e.surface)
                    .or_insert((e.cost, &e.reading));
                if (e.cost, e.reading.as_str()) < *best {
                    *best = (e.cost, &e.reading);
                }
            }
        }
        let mut forms: Vec<(String, String, String, Pos, i32)> = Vec::new();
        for (surface, &(cost, reading)) in &main_reading {
            if cost >= MAX_COST {
                continue;
            }
            for (ending, pos, extra) in [("な", Pos::Determiner, 5), ("に", Pos::Adverb, 10)] {
                forms.push((
                    format!("{}{}", reading, ending),
                    format!("{}{}", surface, ending),
                    surface.to_string(),
                    pos,
                    cost + extra,
                ));
            }
        }
        // The map has no set order; sort so equal costs rank the same on every run.
        forms.sort_by(|a, b| (a.4, &a.0, &a.1).cmp(&(b.4, &b.0, &b.1)));
        let mut added = Vec::new();
        for (reading, surface, lemma, pos, cost) in forms {
            let existing = self.lookup(&reading);
            if existing
                .iter()
                .any(|e| e.surface == surface && e.pos == pos)
            {
                continue;
            }
            let cost = existing
                .iter()
                .map(|e| e.cost + 1)
                .min()
                .map_or(cost, |after| cost.max(after));
            added.push((reading, surface, lemma, pos, cost));
        }
        for (reading, surface, lemma, pos, cost) in added {
            self.add(&reading, &surface, &lemma, pos, cost);
        }
    }

    fn build() -> Self {
        // Slow to parse, so start now on another thread; needed once the words are in.
        let learned = std::thread::spawn(crate::learned::LearnedCosts::global);
        let mut lex = Lexicon {
            by_reading: FastMap::with_capacity_and_hasher(READINGS_HINT, Default::default()),
            max_reading_bytes: 0,
        };

        let particles_case: &[(&str, &str, i32)] = &[
            ("が", "が", 80),
            ("を", "を", 75),
            ("に", "に", 80),
            ("で", "で", 80),
            ("へ", "へ", 95),
            ("と", "と", 85),
            ("から", "から", 85),
            ("まで", "まで", 90),
            ("より", "より", 100),
            ("の", "の", 75),
            ("や", "や", 105),
            // An embedded question or "or" inside a sentence: あるか確認, 本か雑誌.
            ("か", "か", 115),
            ("かどうか", "かどうか", 70),
        ];
        for &(r, s, c) in particles_case {
            lex.add_word(r, s, Pos::ParticleCase, c);
        }

        let particles_bind: &[(&str, &str, i32)] = &[
            ("は", "は", 75),
            ("も", "も", 85),
            ("には", "には", 70),
            ("にわ", "には", 80),
            ("では", "では", 75),
            ("からは", "からは", 90),
            ("までは", "までは", 95),
            ("にも", "にも", 85),
            ("でも", "でも", 90),
            ("しか", "しか", 95),
            ("だけ", "だけ", 90),
            ("ばかり", "ばかり", 95),
            ("ほど", "ほど", 95),
            ("くらい", "くらい", 95),
            ("ぐらい", "ぐらい", 95),
            ("など", "など", 95),
            // "something like": 私なんか.
            ("なんか", "なんか", 92),
            ("こそ", "こそ", 105),
            ("さえ", "さえ", 105),
            // Spoken topic marker: それって何, 君って優しいね, 忘れたものって.
            ("って", "って", 95),
            ("について", "について", 60),
            ("につきまして", "につきまして", 65),
            ("にかんして", "に関して", 65),
            ("にかんしては", "に関しては", 65),
            ("にたいして", "に対して", 65),
            ("によって", "によって", 65),
            ("として", "として", 65),
            ("にとって", "にとって", 65),
            ("とともに", "とともに", 75),
        ];
        for &(r, s, c) in particles_bind {
            lex.add_word(r, s, Pos::ParticleBind, c);
        }

        let particles_conj: &[(&str, &str, i32)] = &[
            ("ので", "ので", 60),
            ("のに", "のに", 75),
            ("から", "から", 85),
            ("けれど", "けれど", 85),
            ("けれども", "けれども", 85),
            ("けど", "けど", 85),
            ("が", "が", 85),
            ("し", "し", 95),
            ("て", "て", 75),
            ("で", "で", 80),
            ("ば", "ば", 75),
            ("たら", "たら", 80),
            ("なら", "なら", 80),
            ("ても", "ても", 80),
            ("ながら", "ながら", 85),
            ("つつ", "つつ", 95),
            ("ながらも", "ながらも", 85),
            ("たり", "たり", 85),
            // Spoken quote: 行くって言ってた, 寒いってさ.
            ("って", "って", 90),
        ];
        for &(r, s, c) in particles_conj {
            lex.add_word(r, s, Pos::ParticleConj, c);
        }

        let particles_final: &[(&str, &str, i32)] = &[
            ("か", "か", 85),
            ("ね", "ね", 85),
            ("よ", "よ", 85),
            ("な", "な", 95),
            ("ぞ", "ぞ", 105),
            ("わ", "わ", 105),
            ("よね", "よね", 85),
            ("かな", "かな", 90),
            // Chat endings: 来るってさ, もういいってば, 何だっけ, 本当かしら, 行くぜ.
            ("ってさ", "ってさ", 90),
            ("ってば", "ってば", 90),
            ("っけ", "っけ", 95),
            ("かしら", "かしら", 95),
            ("ぜ", "ぜ", 110),
        ];
        for &(r, s, c) in particles_final {
            lex.add_word(r, s, Pos::ParticleFinal, c);
        }

        let auxiliaries_masu: &[(&str, &str, &str, i32)] = &[
            ("ます", "ます", "ます", 55),
            ("ました", "ました", "ます", 55),
            ("ません", "ません", "ます", 55),
            ("ませんでした", "ませんでした", "ます", 60),
            ("ましょう", "ましょう", "ます", 60),
            // たい follows a verb stem like ます, never a noun (液体 is not 駅+たい).
            ("たい", "たい", "たい", 60),
            ("たかった", "たかった", "たい", 65),
            ("たくない", "たくない", "たい", 65),
            ("たければ", "たければ", "たい", 66),
            ("たくて", "たくて", "たい", 66),
        ];
        for &(r, s, l, c) in auxiliaries_masu {
            lex.add(r, s, l, Pos::AuxiliaryMasu, c);
        }

        let auxiliaries_copula: &[(&str, &str, &str, i32)] = &[
            ("です", "です", "です", 60),
            ("でした", "でした", "です", 65),
            ("でしょう", "でしょう", "でしょう", 60),
            ("だろう", "だろう", "だろう", 70),
            ("だ", "だ", "だ", 80),
            ("だった", "だった", "だ", 80),
            ("である", "である", "である", 80),
            ("ない", "ない", "ない", 60),
            ("なかった", "なかった", "ない", 65),
            ("なければ", "なければ", "ない", 65),
            ("らしい", "らしい", "らしい", 70),
            // The written negative after a verb stem: 行かず, 知らずに, 知らぬ, 得ざる.
            ("ず", "ず", "ぬ", 70),
            ("ずに", "ずに", "ぬ", 66),
            ("ぬ", "ぬ", "ぬ", 85),
            ("ざる", "ざる", "ぬ", 75),
            ("ようだ", "ようだ", "ようだ", 70),
            ("ようです", "ようです", "ようだ", 60),
            // Attributive だ after a な-word: 保守的な面, 基本的な考え.
            ("な", "な", "だ", 80),
            // After a noun: 関係なく, 味方なのか, 学生なんです.
            ("なく", "なく", "ない", 65),
            ("なきゃ", "なきゃ", "ない", 65),
            ("なくちゃ", "なくちゃ", "ない", 66),
            ("なくて", "なくて", "ない", 66),
            ("なの", "なの", "だ", 65),
            ("なのか", "なのか", "だ", 65),
            ("なのに", "なのに", "だ", 65),
            ("なんだ", "なんだ", "だ", 68),
            ("なんです", "なんです", "だ", 65),
            // Spoken じゃ for では: 学生じゃない, そうじゃなくて, いいじゃん.
            ("じゃない", "じゃない", "だ", 64),
            ("じゃなかった", "じゃなかった", "だ", 66),
            ("じゃなくて", "じゃなくて", "だ", 66),
            ("じゃありません", "じゃありません", "だ", 62),
            ("じゃん", "じゃん", "だ", 72),
            ("ような", "ような", "ようだ", 65),
            ("ように", "ように", "ようだ", 65),
            ("そうだ", "そうだ", "そうだ", 70),
            ("そうです", "そうです", "そうだ", 60),
            ("そうな", "そうな", "そうだ", 68),
            ("ございます", "ございます", "ござる", 55),
            ("ございました", "ございました", "ござる", 60),
            ("ございません", "ございません", "ござる", 58),
            ("ございませんでした", "ございませんでした", "ござる", 62),
            // ある right after a noun with が dropped (問題ありません), like ない above.
            // Plain ある/あった cost more: they are short enough to split 食べ歩き.
            ("ある", "ある", "ある", 160),
            ("あった", "あった", "ある", 162),
            ("あります", "あります", "ある", 56),
            ("ありました", "ありました", "ある", 58),
            ("ありません", "ありません", "ある", 52),
            ("ありませんでした", "ありませんでした", "ある", 56),
        ];
        for &(r, s, l, c) in auxiliaries_copula {
            lex.add(r, s, l, Pos::AuxiliaryCopula, c);
        }

        let auxiliaries_te: &[(&str, &str, &str, i32)] = &[
            ("いる", "いる", "いる", 55),
            ("います", "います", "いる", 50),
            ("いた", "いた", "いる", 60),
            ("いました", "いました", "いる", 55),
            ("いない", "いない", "いる", 55),
            ("いません", "いません", "いる", 55),
            ("いて", "いて", "いる", 60),
            ("いく", "いく", "いく", 60),
            ("いきます", "いきます", "いく", 55),
            ("いきません", "いきません", "いく", 55),
            ("いった", "いった", "いく", 55),
            ("いって", "いって", "いく", 60),
            ("くる", "くる", "くる", 60),
            ("きます", "きます", "くる", 55),
            ("きた", "きた", "くる", 60),
            ("きて", "きて", "くる", 60),
            ("おく", "おく", "おく", 65),
            ("おきます", "おきます", "おく", 60),
            ("おいた", "おいた", "おく", 65),
            ("みる", "みる", "みる", 60),
            ("みます", "みます", "みる", 55),
            ("みた", "みた", "みる", 55),
            ("みて", "みて", "みる", 60),
            ("しまう", "しまう", "しまう", 65),
            ("しまいます", "しまいます", "しまう", 60),
            ("しまった", "しまった", "しまう", 60),
            ("あげる", "あげる", "あげる", 70),
            ("くれる", "くれる", "くれる", 70),
            ("もらう", "もらう", "もらう", 70),
            ("いただく", "いただく", "いただく", 60),
            ("いただきます", "いただきます", "いただく", 55),
            ("いただき", "いただき", "いただく", 60),
            ("くださる", "くださる", "くださる", 65),
            ("ください", "ください", "くださる", 50),
            ("いたします", "致します", "いたす", 50),
            ("いたします", "いたします", "いたす", 60),
            ("いたし", "致し", "いたす", 55),
            ("いたし", "いたし", "いたす", 62),
            ("おります", "おります", "おる", 58),
            ("おりました", "おりました", "おる", 62),
            ("する", "する", "する", 60),
            ("し", "し", "する", 52),
            ("します", "します", "する", 55),
            ("した", "した", "する", 55),
            ("しました", "しました", "する", 55),
            ("して", "して", "する", 55),
            ("しない", "しない", "する", 60),
            ("しなかった", "しなかった", "する", 62),
            ("せず", "せず", "する", 62),
            ("せずに", "せずに", "する", 62),
            ("しません", "しません", "する", 60),
            ("すれば", "すれば", "する", 65),
            ("できる", "できる", "できる", 60),
            ("できます", "できます", "できる", 55),
            ("できた", "できた", "できる", 60),
            ("できない", "できない", "できる", 60),
            ("できず", "できず", "できる", 64),
            ("できずに", "できずに", "できる", 64),
            ("てる", "てる", "てる", 52),
            ("てた", "てた", "てる", 55),
            ("てない", "てない", "てる", 55),
            ("ちゃう", "ちゃう", "ちゃう", 58),
            ("ちゃった", "ちゃった", "ちゃう", 58),
            ("ちゃって", "ちゃって", "ちゃう", 60),
            ("ちゃいます", "ちゃいます", "ちゃう", 60),
            ("ちゃいました", "ちゃいました", "ちゃう", 60),
            // ては said as ちゃ: 食べちゃだめ, 見ちゃいけない; and 食べちゃえ, 見ちゃおう.
            ("ちゃ", "ちゃ", "ちゃう", 64),
            ("ちゃえ", "ちゃえ", "ちゃう", 64),
            ("ちゃおう", "ちゃおう", "ちゃう", 62),
            // ておく said as とく after an Ichidan stem: 着替え+とく, 食べ+といて.
            ("とく", "とく", "おく", 62),
            ("といた", "といた", "おく", 62),
            ("といて", "といて", "おく", 62),
            ("とこう", "とこう", "おく", 64),
            ("とかない", "とかない", "おく", 66),
            // ている with い dropped, right after a て-form: 言って+る, 読んで+た.
            ("る", "る", "いる", 58),
            ("た", "た", "いる", 60),
            ("ない", "ない", "いる", 60),
            ("なかった", "なかった", "いる", 62),
            ("ます", "ます", "いる", 58),
            ("ました", "ました", "いる", 60),
            ("ません", "ません", "いる", 60),
            ("しよう", "しよう", "する", 58),
            ("しろ", "しろ", "する", 65),
        ];
        for &(r, s, l, c) in auxiliaries_te {
            lex.add(r, s, l, Pos::AuxiliaryTe, c);
        }

        // Passive and causative endings conjugate like Ichidan verbs: 取ら+れた,
        // 食べ+られない, 勉強+された, 食べ+させて, 行か+される, 待た+せてしまった.
        let aux_ichidan: &[(&str, &str, i32)] = &[
            ("れ", "れる", 85),
            ("られ", "られる", 85),
            ("せ", "せる", 88),
            ("させ", "させる", 88),
            ("され", "される", 88),
            ("させられ", "させられる", 86),
        ];
        // The て and そう forms cost extra: they collide with whole verbs ending in れ
        // (疲れて is not 突か+れて, 分かれそう is not 沸か+れそう).
        let aux_endings: &[(&str, i32)] = &[
            ("る", 0),
            ("た", 0),
            ("て", 135),
            ("ない", 3),
            ("なかった", 5),
            ("ます", 2),
            ("ました", 3),
            ("ません", 3),
            ("ませんでした", 5),
            ("れば", 6),
            ("たら", 5),
            ("ず", 6),
            ("ずに", 6),
            ("そう", 170),
        ];
        for &(stem, lemma, cost) in aux_ichidan {
            for &(ending, extra) in aux_endings {
                let form = format!("{}{}", stem, ending);
                lex.add(&form, &form, lemma, Pos::AuxiliaryVoice, cost + extra);
            }
        }

        // する's causative also starts sentences: させていただきます, させてください.
        lex.add_verb("させ", "させ", VerbClass::Ichidan, 150);

        // "Looks like" そう after a verb stem (降りそう, 落ちそうになった). Masu-class
        // endings connect cheaply only after a verb stem, so adverbs and nouns don't
        // grab them (発送に is not ハッ+そうに).
        for &(r, c) in &[("そう", 150), ("そうに", 72), ("そうな", 72)] {
            lex.add(r, r, "そうだ", Pos::AuxiliaryMasu, c);
        }

        let formal_nouns: &[(&str, &str, i32)] = &[
            ("こと", "こと", 55),
            ("もの", "もの", 60),
            ("ため", "ため", 55),
            ("ほう", "ほう", 58),
            ("よう", "よう", 60),
            ("ところ", "ところ", 65),
            ("わけ", "わけ", 65),
            ("はず", "はず", 65),
            ("つもり", "つもり", 65),
            ("まま", "まま", 65),
            ("うち", "うち", 58),
            ("とおり", "とおり", 65),
            ("ほう", "方", 62),
            ("こと", "事", 260),
            ("もの", "物", 260),
            ("ため", "為", 280),
        ];
        for &(r, s, c) in formal_nouns {
            lex.add_word(r, s, Pos::FormalNoun, c);
        }

        let determiners: &[(&str, &str, i32)] = &[
            ("この", "この", 55),
            ("その", "その", 55),
            ("あの", "あの", 60),
            ("どの", "どの", 65),
            ("こんな", "こんな", 65),
            ("そんな", "そんな", 65),
            ("あんな", "あんな", 70),
            ("どんな", "どんな", 65),
            ("おおきな", "大きな", 65),
            ("ちいさな", "小さな", 65),
            ("いろんな", "いろんな", 70),
            ("このような", "このような", 60),
            ("そのような", "そのような", 60),
            ("あのような", "あのような", 65),
            ("どのような", "どのような", 60),
            ("あらゆる", "あらゆる", 75),
            ("わが", "我が", 80),
        ];
        for &(r, s, c) in determiners {
            lex.add_word(r, s, Pos::Determiner, c);
        }

        let pronouns: &[(&str, &str, i32)] = &[
            ("わたし", "私", 55),
            ("わたくし", "私", 65),
            ("ぼく", "僕", 65),
            ("おれ", "俺", 70),
            ("かのじょ", "彼女", 55),
            ("かれ", "彼", 60),
            ("あなた", "あなた", 65),
            ("だれ", "誰", 65),
            ("なに", "何", 60),
            ("なん", "何", 65),
            ("ここ", "ここ", 60),
            ("そこ", "そこ", 60),
            ("あそこ", "あそこ", 65),
            ("どこ", "どこ", 65),
            ("これ", "これ", 60),
            ("それ", "それ", 60),
            ("あれ", "あれ", 65),
            ("どれ", "どれ", 65),
            ("こちら", "こちら", 65),
            ("そちら", "そちら", 65),
            ("あちら", "あちら", 70),
            ("どちら", "どちら", 65),
            ("みんな", "みんな", 65),
            ("みな", "皆", 70),
            ("じぶん", "自分", 60),
            ("だれか", "誰か", 48),
            ("なにか", "何か", 48),
            ("どこか", "どこか", 52),
            ("いつか", "いつか", 52),
            ("だれも", "誰も", 52),
            ("なにも", "何も", 52),
        ];
        for &(r, s, c) in pronouns {
            lex.add_word(r, s, Pos::Pronoun, c);
        }

        let counters: &[(&str, &str, i32)] = &[
            ("ねん", "年", 45),
            ("がつ", "月", 45),
            ("にち", "日", 45),
            ("じ", "時", 45),
            ("ふん", "分", 45),
            ("ぷん", "分", 45),
            ("びょう", "秒", 48),
            ("えん", "円", 45),
            ("にん", "人", 45),
            ("り", "人", 48),
            ("つ", "つ", 45),
            ("こ", "個", 48),
            ("ほん", "本", 48),
            ("ぽん", "本", 48),
            ("ぼん", "本", 48),
            ("まい", "枚", 48),
            ("だい", "台", 48),
            ("ひき", "匹", 50),
            ("ぴき", "匹", 50),
            ("びき", "匹", 50),
            ("さつ", "冊", 50),
            ("かい", "回", 48),
            ("かい", "階", 50),
            ("ばん", "番", 48),
            ("さい", "歳", 48),
            ("けん", "件", 48),
            ("しゃ", "社", 50),
            ("めい", "名", 50),
            ("しゅうかん", "週間", 48),
            ("かげつ", "ヶ月", 48),
            ("ばい", "倍", 50),
            ("わり", "割", 50),
            ("ど", "度", 50),
            ("わ", "羽", 52),
        ];
        for &(r, s, c) in counters {
            lex.add_word(r, s, Pos::Counter, c);
        }

        let symbols: &[(&str, &str, i32)] = &[
            ("やじるし", "→", 45),
            ("やじるし", "←", 48),
            ("やじるし", "↑", 50),
            ("やじるし", "↓", 50),
            ("やじるし", "⇒", 52),
            // Symbols named by a common word rank after the word (丸, 罰, 星, 米, 郵便);
            // arrows and ♪ have no such word and stay first.
            ("まる", "○", 240),
            ("まる", "◎", 243),
            ("まる", "●", 245),
            ("ばつ", "×", 240),
            ("さんかく", "△", 240),
            ("ほし", "☆", 240),
            ("ほし", "★", 243),
            ("おんぷ", "♪", 52),
            ("こめ", "※", 240),
            ("ゆうびん", "〒", 240),
            ("から", "〜", 240),
        ];
        for &(r, s, c) in symbols {
            lex.add_word(r, s, Pos::Noun, c);
        }

        let temporal_nouns: &[(&str, &str, i32)] = &[
            ("きょう", "今日", 50),
            ("あした", "明日", 55),
            ("あす", "明日", 65),
            ("きのう", "昨日", 50),
            ("きのお", "昨日", 80),
            ("いま", "今", 55),
            ("ことし", "今年", 60),
            ("らいねん", "来年", 60),
            ("きょねん", "去年", 60),
            ("せんじつ", "先日", 65),
            ("こんかい", "今回", 60),
            ("ぜんかい", "前回", 65),
            ("じかい", "次回", 65),
            ("まいにち", "毎日", 60),
            ("まいしゅう", "毎週", 65),
            ("まいつき", "毎月", 65),
            ("まいとし", "毎年", 65),
            ("あさ", "朝", 60),
            ("ひる", "昼", 60),
            ("よる", "夜", 60),
            ("ゆうがた", "夕方", 65),
            ("さいきん", "最近", 60),
            ("さきほど", "先ほど", 65),
            ("のちほど", "後ほど", 65),
        ];
        for &(r, s, c) in temporal_nouns {
            lex.add_word(r, s, Pos::TemporalNoun, c);
        }

        let adverbs: &[(&str, &str, i32)] = &[
            ("ぜんぜん", "全然", 55),
            ("あまり", "あまり", 55),
            ("あんまり", "あんまり", 65),
            ("とても", "とても", 60),
            ("すごく", "すごく", 65),
            ("ひじょうに", "非常に", 65),
            ("かなり", "かなり", 65),
            ("もっと", "もっと", 60),
            ("もっとも", "最も", 65),
            ("すぐ", "すぐ", 60),
            ("すぐに", "すぐに", 60),
            ("もう", "もう", 60),
            ("まだ", "まだ", 60),
            ("ちょっと", "ちょっと", 60),
            ("すこし", "少し", 60),
            ("たくさん", "たくさん", 60),
            ("よく", "よく", 60),
            ("うまく", "うまく", 55),
            ("しっかり", "しっかり", 65),
            ("はっきり", "はっきり", 65),
            ("ゆっくり", "ゆっくり", 65),
            ("かならず", "必ず", 60),
            ("ぜひ", "ぜひ", 60),
            ("まず", "まず", 60),
            ("たとえば", "例えば", 60),
            ("とくに", "特に", 60),
            ("じつは", "実は", 60),
            ("もちろん", "もちろん", 60),
            ("やはり", "やはり", 65),
            ("やっぱり", "やっぱり", 65),
            ("たぶん", "たぶん", 65),
            // The filler "somehow, kind of": なんか最近寒い.
            ("なんか", "なんか", 50),
            ("おそらく", "おそらく", 65),
            ("だいたい", "だいたい", 65),
            ("ほとんど", "ほとんど", 65),
            ("まったく", "全く", 65),
            ("けっして", "決して", 65),
            ("すでに", "すでに", 65),
            ("やっと", "やっと", 65),
            ("ようやく", "ようやく", 65),
            ("いきなり", "いきなり", 70),
            ("たまたま", "たまたま", 70),
            ("わざわざ", "わざわざ", 70),
            ("どんどん", "どんどん", 65),
            ("だんだん", "だんだん", 65),
            ("いろいろ", "いろいろ", 65),
            ("それぞれ", "それぞれ", 65),
            ("いっしょに", "一緒に", 60),
            // Set phrases built on old adjective forms.
            ("おそかれはやかれ", "遅かれ早かれ", 60),
            ("おおかれすくなかれ", "多かれ少なかれ", 60),
            ("とおからず", "遠からず", 70),
            ("すくなからず", "少なからず", 70),
        ];
        for &(r, s, c) in adverbs {
            lex.add_word(r, s, Pos::Adverb, c);
        }
        // わからない said as わかんない, つまらない as つまんない.
        for &(r, s, l, c) in &[
            ("わかんない", "わかんない", "わかる", 62),
            ("わかんない", "分かんない", "分かる", 68),
            ("わかんなかった", "わかんなかった", "わかる", 66),
            ("わかんなかった", "分かんなかった", "分かる", 72),
            ("つまんない", "つまんない", "つまらない", 66),
        ] {
            lex.add(r, s, l, Pos::Adjective, c);
        }

        let conjunctions: &[(&str, &str, i32)] = &[
            ("こんにちは", "こんにちは", 36),
            ("こんにちわ", "こんにちは", 40),
            ("こんにちわ", "こんにちわ", 55),
            ("こんばんは", "こんばんは", 36),
            ("こんばんわ", "こんばんは", 40),
            ("こんばんわ", "こんばんわ", 55),
            ("おはよう", "おはよう", 40),
            ("おはようございます", "おはようございます", 36),
            ("ありがとう", "ありがとう", 38),
            ("ありがとうございます", "ありがとうございます", 35),
            ("ありがとうございました", "ありがとうございました", 35),
            ("すみません", "すみません", 38),
            ("すいません", "すみません", 42),
            ("すいません", "すいません", 48),
            ("よろしくおねがいします", "よろしくお願いします", 35),
            ("よろしくおねがいいたします", "よろしくお願い致します", 35),
            ("おつかれさまです", "お疲れ様です", 36),
            ("おつかれさまでした", "お疲れ様でした", 36),
            ("おせわになっております", "お世話になっております", 35),
            ("はじめまして", "初めまして", 40),
            ("さようなら", "さようなら", 42),
            ("いただきます", "いただきます", 40),
            ("いってきます", "行ってきます", 40),
            ("いってらっしゃい", "行ってらっしゃい", 40),
            ("ごちそうさまでした", "ご馳走様でした", 40),
            ("そして", "そして", 60),
            ("しかし", "しかし", 60),
            ("ですが", "ですが", 60),
            ("また", "また", 60),
            ("さらに", "さらに", 60),
            ("だから", "だから", 65),
            ("そのため", "そのため", 60),
            ("したがって", "したがって", 65),
            ("つまり", "つまり", 65),
            ("あるいは", "あるいは", 70),
            ("または", "または", 65),
            ("ところで", "ところで", 65),
            ("ちなみに", "ちなみに", 65),
            ("ただ", "ただ", 65),
            ("ただし", "ただし", 65),
        ];
        for &(r, s, c) in conjunctions {
            lex.add_word(r, s, Pos::Conjunction, c);
        }

        let prefixes: &[(&str, &str, i32)] = &[
            ("お", "お", 60),
            ("ご", "ご", 55),
            ("ぎょ", "御", 120),
            ("だい", "第", 70),
            ("しん", "新", 75),
            ("ちょう", "超", 80),
            ("さい", "再", 80),
            ("み", "未", 85),
            ("ひ", "非", 85),
            ("ふ", "不", 85),
            ("む", "無", 85),
        ];
        for &(r, s, c) in prefixes {
            lex.add_word(r, s, Pos::Prefix, c);
        }

        let suffixes: &[(&str, &str, i32)] = &[
            ("さん", "さん", 60),
            ("くん", "くん", 70),
            ("ちゃん", "ちゃん", 70),
            ("さま", "様", 60),
            ("し", "氏", 125),
            ("たち", "たち", 65),
            ("てき", "的", 65),
            ("か", "化", 70),
            ("よう", "用", 70),
            ("ちゅう", "中", 65),
            ("ご", "後", 70),
            ("まえ", "前", 70),
            ("ない", "内", 75),
            ("がい", "外", 75),
            ("じょう", "上", 75),
            ("め", "目", 75),
            // "nearly" after an amount or place: 3万円近く, 駅近く.
            ("ちかく", "近く", 120),
            // 一年半, 二時間半.
            ("はん", "半", 90),
            // Shops: パン屋, 本屋.
            ("や", "屋", 95),
            // One-kanji endings that build words no dictionary lists in full: 浪費家,
            // ベルベル語, 消防士, 警報機, 出身地, テニス部, 反抗期, 生活費.
            ("か", "家", 95),
            ("ご", "語", 90),
            ("し", "士", 105),
            ("し", "師", 108),
            ("し", "史", 108),
            ("し", "市", 105),
            ("し", "視", 115),
            ("し", "紙", 115),
            ("し", "誌", 115),
            ("き", "機", 100),
            ("き", "器", 105),
            ("き", "期", 108),
            ("ち", "地", 105),
            ("ば", "場", 110),
            ("ぶ", "部", 100),
            ("は", "派", 108),
            ("が", "画", 108),
            ("い", "医", 110),
            ("ひ", "費", 108),
            ("く", "区", 108),
            ("じ", "児", 112),
            ("か", "下", 110),
            ("か", "課", 112),
            ("か", "科", 115),
            ("に", "似", 115),
        ];
        for &(r, s, c) in suffixes {
            lex.add_word(r, s, Pos::Suffix, c);
        }

        let counters: &[(&str, &str, i32)] = &[
            ("いち", "一", 70),
            ("に", "二", 70),
            ("さん", "三", 70),
            ("よん", "四", 70),
            ("ご", "五", 70),
            ("ろく", "六", 70),
            ("なな", "七", 70),
            ("はち", "八", 70),
            ("きゅう", "九", 70),
            ("じゅう", "十", 70),
            ("ひゃく", "百", 75),
            ("せん", "千", 75),
            ("まん", "万", 75),
            ("いちわ", "一羽", 65),
            ("にわ", "二羽", 58),
            ("さんわ", "三羽", 65),
            ("ひとり", "一人", 60),
            ("ふたり", "二人", 60),
            ("さんにん", "三人", 65),
            ("ひとつ", "一つ", 60),
            ("ふたつ", "二つ", 60),
            ("みっつ", "三つ", 65),
            ("いっこ", "一個", 65),
            ("にこ", "二個", 65),
            ("いっぽん", "一本", 65),
            ("にほん", "二本", 65),
            ("いちまい", "一枚", 65),
            ("にまい", "二枚", 65),
            ("いちだい", "一台", 65),
            ("にだい", "二台", 65),
            ("いっぴき", "一匹", 65),
            ("にひき", "二匹", 65),
            ("いっかい", "一回", 60),
            ("にかい", "二回", 65),
            ("いちど", "一度", 60),
            ("にど", "二度", 65),
            ("いっかげつ", "一ヶ月", 65),
            ("いちねん", "一年", 60),
            ("いちにち", "一日", 60),
            ("いちじかん", "一時間", 60),
        ];
        for &(r, s, c) in counters {
            lex.add_word(r, s, Pos::Counter, c);
        }

        let nouns: &[(&str, &str, i32)] = &[
            ("あめ", "雨", 55),
            ("あめ", "飴", 140),
            ("かさ", "傘", 55),
            ("ゆき", "雪", 60),
            ("かぜ", "風", 60),
            ("かぜ", "風邪", 65),
            ("かみなり", "雷", 65),
            ("そら", "空", 60),
            ("うみ", "海", 60),
            ("やま", "山", 60),
            ("かわ", "川", 60),
            ("にわ", "庭", 55),
            ("うらにわ", "裏庭", 65),
            ("にわとり", "鶏", 52),
            ("とり", "鳥", 60),
            ("いぬ", "犬", 60),
            ("ねこ", "猫", 60),
            ("さかな", "魚", 60),
            ("き", "木", 65),
            ("はな", "花", 60),
            ("くさ", "草", 70),
            ("はし", "橋", 55),
            ("はし", "箸", 65),
            ("はし", "端", 60),
            ("はじ", "端", 58),
            ("はじ", "恥", 95),
            ("みち", "道", 55),
            ("えき", "駅", 55),
            ("でんしゃ", "電車", 55),
            ("きしゃ", "汽車", 85),
            ("きしゃ", "記者", 55),
            ("きしゃ", "貴社", 58),
            ("くるま", "車", 55),
            ("じてんしゃ", "自転車", 60),
            ("ひこうき", "飛行機", 60),
            ("くうこう", "空港", 60),
            ("いえ", "家", 55),
            ("うち", "家", 70),
            ("へや", "部屋", 55),
            ("まど", "窓", 60),
            ("どあ", "ドア", 60),
            ("かぎ", "鍵", 60),
            ("せき", "席", 60),
            ("つくえ", "机", 65),
            ("いす", "椅子", 65),
            ("みせ", "店", 55),
            ("おみせ", "お店", 55),
            ("かいしゃ", "会社", 50),
            ("がっこう", "学校", 55),
            ("だいがく", "大学", 55),
            ("びょういん", "病院", 60),
            ("ぎんこう", "銀行", 60),
            ("としょかん", "図書館", 65),
            ("こうえん", "公園", 60),
            ("びる", "ビル", 60),
            ("きょうかい", "教会", 65),
            ("きょうかい", "協会", 65),
            ("きょうかい", "境界", 68),
            ("ひと", "人", 50),
            ("かた", "方", 65),
            ("ともだち", "友達", 55),
            ("かぞく", "家族", 55),
            ("こども", "子供", 55),
            ("おとな", "大人", 60),
            ("せんせい", "先生", 55),
            ("がくせい", "学生", 60),
            ("しゃいん", "社員", 60),
            ("かんじゃ", "患者", 60),
            ("びょうにん", "病人", 65),
            ("あかちゃん", "赤ちゃん", 60),
            ("め", "目", 60),
            ("みみ", "耳", 65),
            ("くち", "口", 65),
            ("て", "手", 58),
            ("あし", "足", 60),
            ("あたま", "頭", 60),
            ("かお", "顔", 60),
            ("こえ", "声", 60),
            ("かみ", "髪", 60),
            ("かみ", "紙", 60),
            ("かみ", "神", 65),
            ("はら", "腹", 65),
            ("むね", "胸", 65),
            ("せ", "背", 65),
            ("しんちょう", "身長", 60),
            ("たいおん", "体温", 65),
            ("ねつ", "熱", 60),
            ("くすり", "薬", 55),
            ("なみだ", "涙", 65),
            ("あせ", "汗", 65),
            ("ち", "血", 70),
            // One-kana nouns cost more than the words they could split (歯が痛い, 胃が痛い).
            ("は", "歯", 80),
            ("い", "胃", 85),
            ("け", "毛", 90),
            ("じ", "字", 80),
            ("ひ", "火", 85),
            ("は", "葉", 95),
            ("み", "実", 100),
            ("み", "身", 100),
            ("ま", "間", 100),
            ("と", "戸", 105),
            // More that sentences need (雨の日, あの子, 死を, 名は, 差が, 巣に).
            ("ひ", "日", 75),
            ("こ", "子", 90),
            ("し", "死", 95),
            ("し", "詩", 100),
            ("し", "市", 110),
            ("な", "名", 100),
            ("ば", "場", 100),
            ("ち", "地", 105),
            ("さ", "差", 100),
            ("い", "意", 110),
            ("す", "巣", 105),
            ("ね", "根", 105),
            ("か", "蚊", 105),
            ("か", "可", 115),
            ("び", "美", 110),
            ("お", "尾", 110),
            ("や", "矢", 110),
            ("く", "苦", 115),
            ("く", "句", 112),
            ("め", "芽", 110),
            ("よ", "世", 105),
            ("ほ", "帆", 115),
            ("ま", "魔", 115),
            ("の", "野", 118),
            ("わ", "輪", 110),
            ("わ", "和", 115),
            ("に", "荷", 110),
            ("は", "刃", 110),
            ("ず", "図", 105),
            ("ぐ", "具", 110),
            ("ご", "碁", 115),
            ("り", "利", 115),
            ("ふく", "服", 60),
            ("くつ", "靴", 60),
            ("ぼうし", "帽子", 65),
            ("めがね", "眼鏡", 65),
            ("ねくたい", "ネクタイ", 65),
            ("べると", "ベルト", 65),
            ("ずぼん", "ズボン", 65),
            ("とけい", "時計", 60),
            ("かばん", "鞄", 65),
            ("さいふ", "財布", 65),
            ("ごはん", "ご飯", 55),
            ("ぱん", "パン", 55),
            ("かれーらいす", "カレーライス", 50),
            ("かれー", "カレー", 55),
            ("らいす", "ライス", 60),
            ("らーめん", "ラーメン", 55),
            ("すし", "寿司", 60),
            ("りょうり", "料理", 55),
            ("にく", "肉", 60),
            ("やさい", "野菜", 60),
            ("くだもの", "果物", 65),
            ("すもも", "すもも", 50),
            ("もも", "もも", 52),
            ("もも", "桃", 65),
            ("みず", "水", 55),
            ("おゆ", "お湯", 58),
            ("ゆ", "湯", 70),
            ("おちゃ", "お茶", 55),
            ("ちゃ", "茶", 70),
            ("こーひー", "コーヒー", 55),
            ("さけ", "酒", 65),
            ("おさけ", "お酒", 60),
            ("すーぷ", "スープ", 60),
            ("けーき", "ケーキ", 60),
            ("れすとらん", "レストラン", 52),
            ("かふぇ", "カフェ", 60),
            ("けしごむ", "消しゴム", 50),
            ("ごむ", "ゴム", 65),
            ("えんぴつ", "鉛筆", 65),
            ("ぺん", "ペン", 60),
            ("のーと", "ノート", 60),
            ("てがみ", "手紙", 60),
            ("ほん", "本", 55),
            ("じしょ", "辞書", 60),
            ("しんぶん", "新聞", 60),
            ("ざっし", "雑誌", 65),
            ("しゃしん", "写真", 55),
            ("どうが", "動画", 55),
            ("えいが", "映画", 55),
            ("おんがく", "音楽", 55),
            ("うた", "歌", 60),
            ("え", "絵", 60),
            ("てれび", "テレビ", 55),
            ("らじお", "ラジオ", 60),
            ("ぎたー", "ギター", 65),
            ("ぴあの", "ピアノ", 65),
            ("にほんご", "日本語", 48),
            ("えいご", "英語", 55),
            ("げんご", "言語", 60),
            ("もじ", "文字", 55),
            ("ぶんしょう", "文章", 50),
            ("ことば", "言葉", 55),
            ("たんご", "単語", 60),
            ("ぶん", "文", 65),
            ("いみ", "意味", 55),
            ("はなし", "話", 55),
            ("うそ", "嘘", 55),
            ("ほんとう", "本当", 55),
            ("じょうだん", "冗談", 65),
            ("れい", "例", 65),
            ("りゆう", "理由", 55),
            ("げんいん", "原因", 60),
            ("けっか", "結果", 55),
            ("もくてき", "目的", 60),
            ("もくひょう", "目標", 58),
            ("ほうほう", "方法", 55),
            ("やりかた", "やり方", 60),
            ("しかた", "仕方", 65),
            ("ばあい", "場合", 55),
            ("じょうたい", "状態", 60),
            ("じょうきょう", "状況", 60),
            ("ようす", "様子", 60),
            ("かんけい", "関係", 55),
            ("ひつよう", "必要", 55),
            ("じゅうよう", "重要", 60),
            ("たいせつ", "大切", 60),
            ("だいじ", "大事", 60),
            ("だいじょうぶ", "大丈夫", 55),
            ("あんぜん", "安全", 60),
            ("きけん", "危険", 65),
            ("べんり", "便利", 60),
            ("ふべん", "不便", 65),
            ("かんたん", "簡単", 60),
            ("ふくざつ", "複雑", 65),
            ("せいかく", "正確", 58),
            ("てきせつ", "適切", 65),
            ("じゆう", "自由", 60),
            ("とくべつ", "特別", 60),
            ("ふつう", "普通", 60),
            ("とうぜん", "当然", 65),
            ("ざんねん", "残念", 65),
            ("たいへん", "大変", 60),
            ("いろ", "色", 60),
            ("かたち", "形", 60),
            ("かず", "数", 60),
            ("りょう", "量", 65),
            ("わりあい", "割合", 65),
            ("だいたすう", "大多数", 65),
            ("おもさ", "重さ", 65),
            ("たかさ", "高さ", 65),
            ("ながさ", "長さ", 65),
            ("はやさ", "速さ", 65),
            ("おおきさ", "大きさ", 65),
            ("ねだん", "値段", 60),
            ("かかく", "価格", 60),
            ("おかね", "お金", 55),
            ("かね", "金", 70),
            ("ひよう", "費用", 60),
            ("けいひ", "経費", 65),
            ("こうつうひ", "交通費", 65),
            ("きゅうりょう", "給料", 65),
            ("しゃっきん", "借金", 70),
            ("おつり", "お釣り", 65),
            ("じかん", "時間", 52),
            ("とき", "時", 60),
            ("きかん", "期間", 60),
            ("きげん", "期限", 60),
            ("よてい", "予定", 55),
            ("けいかく", "計画", 58),
            ("じゅんび", "準備", 58),
            ("やくそく", "約束", 60),
            ("きかい", "機会", 60),
            ("きかい", "機械", 65),
            ("あんけん", "案件", 52),
            ("けん", "件", 60),
            ("もんだい", "問題", 52),
            ("かだい", "課題", 60),
            ("しつもん", "質問", 55),
            ("こたえ", "答え", 60),
            ("いけん", "意見", 60),
            ("じょうほう", "情報", 55),
            ("ないよう", "内容", 55),
            ("しりょう", "資料", 58),
            ("でーた", "データ", 55),
            ("ふぁいる", "ファイル", 55),
            ("ふぉるだ", "フォルダ", 60),
            ("こーど", "コード", 55),
            ("ぷろぐらむ", "プログラム", 58),
            ("そふと", "ソフト", 50),
            ("そふとうぇあ", "ソフトウェア", 55),
            ("あぷり", "アプリ", 55),
            ("しすてむ", "システム", 52),
            ("ぱそこん", "パソコン", 50),
            ("こんぴゅーた", "コンピュータ", 55),
            ("さーばー", "サーバー", 55),
            ("くらうど", "クラウド", 60),
            ("ねっとわーく", "ネットワーク", 58),
            ("いんたーねっと", "インターネット", 58),
            ("せつぞく", "接続", 52),
            ("つうしん", "通信", 60),
            ("がめん", "画面", 55),
            ("きーぼーど", "キーボード", 55),
            ("まうす", "マウス", 60),
            ("たーみなる", "ターミナル", 58),
            ("こまんど", "コマンド", 58),
            ("せってい", "設定", 52),
            ("きのう", "機能", 58),
            ("へんかん", "変換", 50),
            ("にゅうりょく", "入力", 52),
            ("しゅつりょく", "出力", 60),
            ("けんさく", "検索", 55),
            ("でんげん", "電源", 60),
            ("すいっち", "スイッチ", 60),
            ("でんき", "電気", 60),
            ("めーる", "メール", 55),
            ("でんわ", "電話", 55),
            ("めも", "メモ", 58),
            ("あんけーと", "アンケート", 60),
            ("さいよう", "採用", 60),
            ("しき", "指揮", 65),
            ("こうか", "効果", 60),
            ("き", "気", 55),
            ("ゆめ", "夢", 60),
            ("ちゅうい", "注意", 60),
            ("めいわく", "迷惑", 60),
            ("しんぱい", "心配", 60),
            ("じしん", "地震", 58),
            ("じしん", "自信", 58),
            ("じしん", "自身", 65),
            ("かんしん", "関心", 60),
            ("かんしん", "感心", 65),
            ("ひんしつ", "品質", 60),
            ("そんがい", "損害", 65),
            ("かこ", "過去", 60),
            ("みらい", "未来", 60),
            ("げんざい", "現在", 60),
            ("じだい", "時代", 60),
            ("せかい", "世界", 55),
            ("にほん", "日本", 52),
            ("とうきょう", "東京", 55),
            ("てんき", "天気", 55),
            ("きおん", "気温", 60),
            ("しごと", "仕事", 52),
            ("かいぎ", "会議", 55),
            ("せいかつ", "生活", 55),
            ("けんこう", "健康", 60),
            ("りょこう", "旅行", 60),
            ("たび", "旅", 65),
            ("るーる", "ルール", 60),
            ("きって", "切手", 65),
            ("てんと", "テント", 65),
            ("あぶら", "油", 65),
            ("ふくろ", "袋", 65),
            ("あいさつ", "挨拶", 60),
            ("きょうみ", "興味", 60),
            ("こころ", "心", 60),
            ("きもち", "気持ち", 58),
            ("おもい", "思い", 60),
            ("かんがえ", "考え", 60),
            ("たいしょう", "対象", 60),
            ("たいしょう", "対照", 68),
            ("たいしょう", "対称", 68),
            ("いがい", "以外", 58),
            ("いがい", "意外", 60),
            ("せいかい", "正解", 58),
            ("せいかい", "盛会", 75),
            ("せいかい", "政界", 75),
            ("れいとう", "冷凍", 65),
            ("おねがい", "お願い", 45),
            ("ねがい", "願い", 75),
            ("ごれんらく", "ご連絡", 48),
            ("ごかくにん", "ご確認", 50),
            ("ごけんとう", "ご検討", 55),
            ("ごきょうりょく", "ご協力", 55),
            ("ごたいおう", "ご対応", 55),
            ("かんきょう", "環境", 55),
            ("かいぎしつ", "会議室", 58),
            ("いしゃ", "医者", 58),
            ("くうき", "空気", 58),
            ("すいみん", "睡眠", 60),
        ];
        for &(r, s, c) in nouns {
            lex.add_word(r, s, Pos::Noun, c);
        }

        let sahen_nouns: &[(&str, &str, i32)] = &[
            ("かくにん", "確認", 48),
            ("れんらく", "連絡", 48),
            ("そうだん", "相談", 55),
            ("せつめい", "説明", 55),
            ("ほうこく", "報告", 58),
            ("ていしゅつ", "提出", 60),
            ("しょうにん", "承認", 65),
            ("けんとう", "検討", 58),
            ("たいおう", "対応", 55),
            ("かいけつ", "解決", 58),
            ("ちょうさ", "調査", 60),
            ("けんきゅう", "研究", 58),
            ("かいはつ", "開発", 55),
            ("せっけい", "設計", 58),
            ("じっそう", "実装", 58),
            ("へんこう", "変更", 55),
            ("ついか", "追加", 58),
            ("さくじょ", "削除", 58),
            ("ほぞん", "保存", 58),
            ("こうしん", "更新", 58),
            ("とうろく", "登録", 58),
            ("かいじょ", "解除", 62),
            ("きどう", "起動", 58),
            ("じっこう", "実行", 58),
            ("しょり", "処理", 58),
            ("かんり", "管理", 58),
            ("せんたく", "選択", 58),
            ("ひょうじ", "表示", 58),
            ("さくせい", "作成", 58),
            ("いどう", "移動", 58),
            ("りよう", "利用", 55),
            ("しよう", "使用", 58),
            ("べんきょう", "勉強", 55),
            ("れんしゅう", "練習", 60),
            ("えんしゅう", "演習", 55),
            ("こうかい", "公開", 55),
            ("こうかい", "後悔", 60),
            ("こうかい", "航海", 60),
            ("きしゃ", "帰社", 58),
            ("しゅっしゃ", "出社", 60),
            ("たいしゃ", "退社", 62),
            ("けっこん", "結婚", 60),
            ("しんさ", "審査", 62),
            ("よやく", "予約", 58),
            ("ちゅうもん", "注文", 58),
            ("けいやく", "契約", 60),
            ("はっぴょう", "発表", 58),
            ("さんか", "参加", 58),
            ("せいこう", "成功", 60),
            ("しっぱい", "失敗", 60),
            ("かいとう", "回答", 55),
            ("かいとう", "解答", 58),
            ("かいとう", "解凍", 60),
            ("ほしょう", "保証", 58),
            ("ほしょう", "保障", 58),
            ("ほしょう", "補償", 60),
            ("せいさん", "生産", 58),
            ("せいさん", "精算", 58),
            ("せいさん", "清算", 60),
            ("しんこう", "進行", 60),
            ("しんこう", "信仰", 65),
            ("しんこう", "振興", 65),
            ("はっせい", "発生", 60),
            ("たっせい", "達成", 60),
            ("しゅうせい", "修正", 58),
            ("へんしゅう", "編集", 60),
            ("とうこう", "投稿", 60),
        ];
        for &(r, s, c) in sahen_nouns {
            lex.add_word(r, s, Pos::NounSahen, c);
        }

        for &(term, reading, surface) in crate::romaji::TECH_TERMS {
            let _ = term;
            lex.add_word(reading, surface, Pos::ProperNoun, 42);
        }

        let verbs: &[(&str, &str, VerbClass, i32)] = &[
            ("ふ", "降", VerbClass::GodanRu, 55),
            ("ふ", "振", VerbClass::GodanRu, 75),
            ("さわ", "触", VerbClass::GodanRu, 65),
            ("ふ", "触", VerbClass::GodanRu, 180),
            ("も", "持", VerbClass::GodanTsu, 50),
            ("ま", "待", VerbClass::GodanTsu, 55),
            ("う", "打", VerbClass::GodanTsu, 55),
            ("た", "立", VerbClass::GodanTsu, 60),
            ("た", "建", VerbClass::GodanTsu, 65),
            ("た", "経", VerbClass::GodanTsu, 65),
            ("た", "断", VerbClass::GodanTsu, 75),
            ("た", "発", VerbClass::GodanTsu, 75),
            ("か", "勝", VerbClass::GodanTsu, 65),
            ("そだ", "育", VerbClass::GodanTsu, 65),
            ("おも", "思", VerbClass::GodanU, 50),
            ("い", "言", VerbClass::GodanU, 50),
            ("か", "買", VerbClass::GodanU, 52),
            ("あ", "会", VerbClass::GodanU, 55),
            ("あ", "合", VerbClass::GodanU, 57),
            ("あ", "遭", VerbClass::GodanU, 80),
            ("つか", "使", VerbClass::GodanU, 52),
            ("わら", "笑", VerbClass::GodanU, 65),
            ("あら", "洗", VerbClass::GodanU, 65),
            ("はら", "払", VerbClass::GodanU, 60),
            ("うた", "歌", VerbClass::GodanU, 65),
            ("てつだ", "手伝", VerbClass::GodanU, 65),
            ("むか", "向か", VerbClass::GodanU, 65),
            ("おこな", "行", VerbClass::GodanU, 60),
            ("ちが", "違", VerbClass::GodanU, 58),
            ("まよ", "迷", VerbClass::GodanU, 65),
            ("か", "飼", VerbClass::GodanU, 70),
            ("つく", "作", VerbClass::GodanRu, 50),
            ("つく", "造", VerbClass::GodanRu, 75),
            ("つく", "創", VerbClass::GodanRu, 80),
            ("と", "取", VerbClass::GodanRu, 55),
            ("と", "撮", VerbClass::GodanRu, 60),
            ("と", "採", VerbClass::GodanRu, 70),
            ("と", "執", VerbClass::GodanRu, 75),
            ("と", "盗", VerbClass::GodanRu, 80),
            ("かえ", "帰", VerbClass::GodanRu, 55),
            ("かえ", "返", VerbClass::GodanRu, 65),
            ("はい", "入", VerbClass::GodanRu, 55),
            ("はし", "走", VerbClass::GodanRu, 60),
            ("し", "知", VerbClass::GodanRu, 55),
            ("の", "乗", VerbClass::GodanRu, 58),
            ("き", "切", VerbClass::GodanRu, 60),
            ("う", "売", VerbClass::GodanRu, 60),
            ("おく", "送", VerbClass::GodanRu, 58),
            ("おく", "贈", VerbClass::GodanRu, 75),
            ("のこ", "残", VerbClass::GodanRu, 60),
            ("はじま", "始ま", VerbClass::GodanRu, 58),
            ("おわ", "終わ", VerbClass::GodanRu, 58),
            ("かわ", "変わ", VerbClass::GodanRu, 58),
            ("かわ", "代わ", VerbClass::GodanRu, 70),
            ("かわ", "替わ", VerbClass::GodanRu, 70),
            ("かわ", "換わ", VerbClass::GodanRu, 75),
            ("きま", "決ま", VerbClass::GodanRu, 60),
            ("あつま", "集ま", VerbClass::GodanRu, 65),
            ("とま", "止ま", VerbClass::GodanRu, 60),
            ("とま", "泊ま", VerbClass::GodanRu, 65),
            ("かか", "かか", VerbClass::GodanRu, 58),
            ("かか", "掛か", VerbClass::GodanRu, 62),
            ("わか", "わか", VerbClass::GodanRu, 55),
            ("わか", "分か", VerbClass::GodanRu, 58),
            ("あが", "上が", VerbClass::GodanRu, 58),
            ("さが", "下が", VerbClass::GodanRu, 58),
            ("まが", "曲が", VerbClass::GodanRu, 65),
            ("わた", "渡", VerbClass::GodanRu, 58),
            ("のぼ", "登", VerbClass::GodanRu, 65),
            ("のぼ", "上", VerbClass::GodanRu, 65),
            ("すわ", "座", VerbClass::GodanRu, 60),
            ("ねむ", "眠", VerbClass::GodanRu, 65),
            ("まも", "守", VerbClass::GodanRu, 60),
            ("やぶ", "破", VerbClass::GodanRu, 65),
            ("は", "貼", VerbClass::GodanRu, 65),
            ("は", "張", VerbClass::GodanRu, 65),
            ("ぬ", "塗", VerbClass::GodanRu, 65),
            ("つ", "釣", VerbClass::GodanRu, 65),
            ("つ", "吊", VerbClass::GodanRu, 75),
            ("へ", "減", VerbClass::GodanRu, 60),
            ("な", "な", VerbClass::GodanRu, 50),
            ("な", "成", VerbClass::GodanRu, 85),
            ("な", "鳴", VerbClass::GodanRu, 62),
            ("はか", "測", VerbClass::GodanRu, 62),
            ("はか", "計", VerbClass::GodanRu, 62),
            ("はか", "量", VerbClass::GodanRu, 65),
            ("はか", "図", VerbClass::GodanRu, 65),
            ("ある", "歩", VerbClass::GodanKu, 52),
            ("はたら", "働", VerbClass::GodanKu, 52),
            ("か", "書", VerbClass::GodanKu, 52),
            ("か", "描", VerbClass::GodanKu, 60),
            ("か", "掻", VerbClass::GodanKu, 70),
            ("か", "欠", VerbClass::GodanKu, 75),
            ("か", "か", VerbClass::GodanKu, 65),
            ("き", "聞", VerbClass::GodanKu, 55),
            ("き", "聴", VerbClass::GodanKu, 60),
            ("き", "効", VerbClass::GodanKu, 60),
            ("き", "利", VerbClass::GodanKu, 65),
            ("あ", "開", VerbClass::GodanKu, 60),
            ("あ", "空", VerbClass::GodanKu, 65),
            ("す", "空", VerbClass::GodanKu, 54),
            ("す", "す", VerbClass::GodanKu, 58),
            ("うご", "動", VerbClass::GodanKu, 58),
            ("とど", "届", VerbClass::GodanKu, 60),
            ("な", "泣", VerbClass::GodanKu, 62),
            ("な", "鳴", VerbClass::GodanKu, 62),
            ("お", "置", VerbClass::GodanKu, 58),
            ("ひ", "引", VerbClass::GodanKu, 58),
            ("ひ", "弾", VerbClass::GodanKu, 62),
            ("ふ", "吹", VerbClass::GodanKu, 60),
            ("ふ", "拭", VerbClass::GodanKu, 65),
            ("や", "焼", VerbClass::GodanKu, 62),
            ("た", "炊", VerbClass::GodanKu, 62),
            ("わ", "沸", VerbClass::GodanKu, 65),
            ("は", "履", VerbClass::GodanKu, 60),
            ("さ", "咲", VerbClass::GodanKu, 65),
            ("つづ", "続", VerbClass::GodanKu, 58),
            ("きづ", "気づ", VerbClass::GodanKu, 60),
            ("つ", "つ", VerbClass::GodanKu, 60),
            ("つ", "着", VerbClass::GodanKu, 63),
            ("い", "行", VerbClass::GodanIku, 54),
            ("い", "い", VerbClass::GodanIku, 54),
            ("およ", "泳", VerbClass::GodanGu, 65),
            ("いそ", "急", VerbClass::GodanGu, 62),
            ("ふせ", "防", VerbClass::GodanGu, 65),
            ("つな", "繋", VerbClass::GodanGu, 65),
            ("ぬ", "脱", VerbClass::GodanGu, 62),
            ("はな", "話", VerbClass::GodanSu, 55),
            ("だ", "出", VerbClass::GodanSu, 55),
            ("かえ", "返", VerbClass::GodanSu, 60),
            ("もど", "戻", VerbClass::GodanSu, 60),
            ("なお", "直", VerbClass::GodanSu, 60),
            ("なお", "治", VerbClass::GodanSu, 62),
            ("さが", "探", VerbClass::GodanSu, 60),
            ("わた", "渡", VerbClass::GodanSu, 60),
            ("お", "押", VerbClass::GodanSu, 60),
            ("け", "消", VerbClass::GodanSu, 58),
            ("か", "貸", VerbClass::GodanSu, 62),
            ("おと", "落と", VerbClass::GodanSu, 62),
            ("おもいだ", "思い出", VerbClass::GodanSu, 62),
            ("うごか", "動か", VerbClass::GodanSu, 62),
            ("へら", "減ら", VerbClass::GodanSu, 65),
            ("ふや", "増や", VerbClass::GodanSu, 65),
            ("のこ", "残", VerbClass::GodanSu, 62),
            ("はず", "外", VerbClass::GodanSu, 62),
            ("さ", "差", VerbClass::GodanSu, 62),
            ("なが", "流", VerbClass::GodanSu, 62),
            ("わか", "沸か", VerbClass::GodanSu, 62),
            ("なく", "なく", VerbClass::GodanSu, 65),
            ("し", "死", VerbClass::GodanNu, 70),
            ("あそ", "遊", VerbClass::GodanBu, 60),
            ("えら", "選", VerbClass::GodanBu, 58),
            ("よ", "呼", VerbClass::GodanBu, 60),
            ("はこ", "運", VerbClass::GodanBu, 62),
            ("と", "飛", VerbClass::GodanBu, 60),
            ("なら", "並", VerbClass::GodanBu, 62),
            ("まな", "学", VerbClass::GodanBu, 60),
            ("よろこ", "喜", VerbClass::GodanBu, 65),
            ("むす", "結", VerbClass::GodanBu, 65),
            ("よ", "読", VerbClass::GodanMu, 55),
            ("の", "飲", VerbClass::GodanMu, 55),
            ("やす", "休", VerbClass::GodanMu, 58),
            ("す", "住", VerbClass::GodanMu, 58),
            ("すす", "進", VerbClass::GodanMu, 58),
            ("たの", "頼", VerbClass::GodanMu, 60),
            ("たのし", "楽し", VerbClass::GodanMu, 60),
            ("なや", "悩", VerbClass::GodanMu, 65),
            ("つつ", "包", VerbClass::GodanMu, 65),
            ("つ", "積", VerbClass::GodanMu, 65),
            ("や", "止", VerbClass::GodanMu, 62),
            ("たべ", "食べ", VerbClass::Ichidan, 50),
            ("み", "見", VerbClass::Ichidan, 52),
            ("み", "診", VerbClass::Ichidan, 62),
            ("み", "観", VerbClass::Ichidan, 62),
            ("み", "看", VerbClass::Ichidan, 68),
            ("ね", "寝", VerbClass::Ichidan, 58),
            ("おき", "起き", VerbClass::Ichidan, 58),
            ("で", "出", VerbClass::Ichidan, 52),
            ("あけ", "開け", VerbClass::Ichidan, 58),
            ("あけ", "空け", VerbClass::Ichidan, 62),
            ("あけ", "明け", VerbClass::Ichidan, 62),
            ("しめ", "閉め", VerbClass::Ichidan, 58),
            ("しめ", "締め", VerbClass::Ichidan, 60),
            ("しめ", "占め", VerbClass::Ichidan, 62),
            ("つけ", "つけ", VerbClass::Ichidan, 55),
            ("つけ", "付け", VerbClass::Ichidan, 58),
            ("つけ", "点け", VerbClass::Ichidan, 60),
            ("つけ", "着け", VerbClass::Ichidan, 65),
            ("みつけ", "見つけ", VerbClass::Ichidan, 58),
            ("かんがえ", "考え", VerbClass::Ichidan, 55),
            ("おしえ", "教え", VerbClass::Ichidan, 58),
            ("おぼえ", "覚え", VerbClass::Ichidan, 58),
            ("わすれ", "忘れ", VerbClass::Ichidan, 58),
            ("しらべ", "調べ", VerbClass::Ichidan, 58),
            ("くらべ", "比べ", VerbClass::Ichidan, 62),
            ("ならべ", "並べ", VerbClass::Ichidan, 62),
            ("あつめ", "集め", VerbClass::Ichidan, 60),
            ("はじめ", "始め", VerbClass::Ichidan, 58),
            ("とめ", "止め", VerbClass::Ichidan, 60),
            ("やめ", "やめ", VerbClass::Ichidan, 58),
            ("やめ", "辞め", VerbClass::Ichidan, 60),
            ("きめ", "決め", VerbClass::Ichidan, 58),
            ("かえ", "変え", VerbClass::Ichidan, 58),
            ("かえ", "代え", VerbClass::Ichidan, 65),
            ("かえ", "替え", VerbClass::Ichidan, 65),
            ("かえ", "換え", VerbClass::Ichidan, 62),
            ("のりかえ", "乗り換え", VerbClass::Ichidan, 60),
            ("こたえ", "答え", VerbClass::Ichidan, 58),
            ("こたえ", "応え", VerbClass::Ichidan, 65),
            ("つたえ", "伝え", VerbClass::Ichidan, 58),
            ("むかえ", "迎え", VerbClass::Ichidan, 62),
            ("ささえ", "支え", VerbClass::Ichidan, 65),
            ("おさえ", "抑え", VerbClass::Ichidan, 62),
            ("かぞえ", "数え", VerbClass::Ichidan, 65),
            ("ふえ", "増え", VerbClass::Ichidan, 60),
            ("おち", "落ち", VerbClass::Ichidan, 58),
            ("おり", "降り", VerbClass::Ichidan, 60),
            ("かり", "借り", VerbClass::Ichidan, 60),
            ("たり", "足り", VerbClass::Ichidan, 62),
            ("き", "着", VerbClass::Ichidan, 58),
            ("いき", "生き", VerbClass::Ichidan, 60),
            ("しんじ", "信じ", VerbClass::Ichidan, 62),
            ("かんじ", "感じ", VerbClass::Ichidan, 60),
            ("いれ", "入れ", VerbClass::Ichidan, 55),
            ("いれ", "淹れ", VerbClass::Ichidan, 60),
            ("たて", "立て", VerbClass::Ichidan, 58),
            ("たて", "建て", VerbClass::Ichidan, 60),
            ("そだて", "育て", VerbClass::Ichidan, 62),
            ("すて", "捨て", VerbClass::Ichidan, 60),
            ("まけ", "負け", VerbClass::Ichidan, 62),
            ("たすけ", "助け", VerbClass::Ichidan, 62),
            ("とどけ", "届け", VerbClass::Ichidan, 62),
            ("つづけ", "続け", VerbClass::Ichidan, 58),
            ("わけ", "分け", VerbClass::Ichidan, 62),
            ("さけ", "避け", VerbClass::Ichidan, 65),
            ("うけ", "受け", VerbClass::Ichidan, 58),
            ("かけ", "かけ", VerbClass::Ichidan, 56),
            ("かけ", "掛け", VerbClass::Ichidan, 58),
            ("でかけ", "出かけ", VerbClass::Ichidan, 60),
            ("あげ", "上げ", VerbClass::Ichidan, 58),
            ("さげ", "下げ", VerbClass::Ichidan, 58),
            ("もとめ", "求め", VerbClass::Ichidan, 62),
            ("みとめ", "認め", VerbClass::Ichidan, 62),
            ("すすめ", "進め", VerbClass::Ichidan, 58),
            ("すすめ", "勧め", VerbClass::Ichidan, 65),
            ("つとめ", "勤め", VerbClass::Ichidan, 60),
            ("つとめ", "努め", VerbClass::Ichidan, 65),
            ("つとめ", "務め", VerbClass::Ichidan, 65),
            ("とじ", "閉じ", VerbClass::Ichidan, 62),
            ("とけ", "溶け", VerbClass::Ichidan, 65),
            ("ゆれ", "揺れ", VerbClass::Ichidan, 62),
            ("こわれ", "壊れ", VerbClass::Ichidan, 62),
            ("きれ", "切れ", VerbClass::Ichidan, 60),
            ("さめ", "覚め", VerbClass::Ichidan, 62),
            ("さめ", "冷め", VerbClass::Ichidan, 62),
            ("ため", "貯め", VerbClass::Ichidan, 62),
            ("ゆるめ", "緩め", VerbClass::Ichidan, 65),
            ("まとめ", "まとめ", VerbClass::Ichidan, 60),
            ("かなえ", "叶え", VerbClass::Ichidan, 65),
            ("のび", "伸び", VerbClass::Ichidan, 60),
            ("かぶ", "被", VerbClass::GodanRu, 62),
            ("みが", "磨", VerbClass::GodanKu, 65),
            ("くば", "配", VerbClass::GodanRu, 65),
            ("かざ", "飾", VerbClass::GodanRu, 65),
            ("しの", "忍", VerbClass::GodanBu, 70),
            ("と", "解", VerbClass::GodanKu, 60),
            ("よ", "寄", VerbClass::GodanSu, 65),
        ];
        for &(sr, ss, vc, cost) in verbs {
            lex.add_verb(sr, ss, vc, cost);
        }

        lex.add("ある", "ある", "ある", Pos::VerbRentai, 50);
        lex.add("あり", "あり", "ある", Pos::VerbRenyokei, 52);
        lex.add("あります", "あります", "ある", Pos::VerbRentai, 46);
        lex.add("ありました", "ありました", "ある", Pos::VerbRentai, 48);
        lex.add("ありません", "ありません", "ある", Pos::VerbRentai, 48);
        lex.add("あって", "あって", "ある", Pos::VerbTeForm, 52);
        lex.add("あった", "あった", "ある", Pos::VerbRentai, 52);
        lex.add("あれば", "あれば", "ある", Pos::VerbKatei, 58);
        lex.add("いる", "いる", "いる", Pos::VerbRentai, 50);
        lex.add("い", "い", "いる", Pos::VerbRenyokei, 55);
        lex.add("います", "います", "いる", Pos::VerbRentai, 46);
        lex.add("いました", "いました", "いる", Pos::VerbRentai, 48);
        lex.add("いません", "いません", "いる", Pos::VerbRentai, 48);
        lex.add("いて", "いて", "いる", Pos::VerbTeForm, 55);
        lex.add("いた", "いた", "いる", Pos::VerbRentai, 55);
        lex.add("くる", "来る", "来る", Pos::VerbRentai, 55);
        lex.add("き", "来", "来る", Pos::VerbRenyokei, 58);
        lex.add("きます", "来ます", "来る", Pos::VerbRentai, 52);
        lex.add("きました", "来ました", "来る", Pos::VerbRentai, 54);
        lex.add("きません", "来ません", "来る", Pos::VerbRentai, 54);
        lex.add("きて", "来て", "来る", Pos::VerbTeForm, 58);
        lex.add("きた", "来た", "来る", Pos::VerbRentai, 58);
        lex.add("こ", "来", "来る", Pos::VerbMizen, 60);
        lex.add("くれ", "来れ", "来る", Pos::VerbKatei, 62);
        lex.add("きたら", "来たら", "来る", Pos::VerbKatei, 60);
        lex.add("くれば", "来れば", "来る", Pos::VerbKatei, 62);
        lex.add("こよう", "来よう", "来る", Pos::VerbRentai, 70);
        lex.add("こい", "来い", "来る", Pos::VerbRentai, 75);
        lex.add("やって", "やって", "やる", Pos::VerbTeForm, 55);
        lex.add("やった", "やった", "やる", Pos::VerbRentai, 55);
        lex.add("やる", "やる", "やる", Pos::VerbRentai, 55);

        let adjectives: &[(&str, &str, i32)] = &[
            ("あたらし", "新し", 48),
            ("ふる", "古", 60),
            ("たか", "高", 52),
            ("やす", "安", 55),
            ("ひく", "低", 55),
            ("おおき", "大き", 52),
            ("ちいさ", "小さ", 55),
            ("なが", "長", 52),
            ("みじか", "短", 58),
            ("おお", "多", 52),
            ("すくな", "少な", 58),
            ("はや", "早", 55),
            ("はや", "速", 55),
            ("おそ", "遅", 60),
            ("ちか", "近", 58),
            ("とお", "遠", 60),
            ("つよ", "強", 55),
            ("よわ", "弱", 60),
            ("おも", "重", 60),
            ("かる", "軽", 60),
            ("ひろ", "広", 60),
            ("せま", "狭", 62),
            ("ふか", "深", 60),
            ("あさ", "浅", 65),
            ("あつ", "暑", 57),
            ("あつ", "熱", 58),
            ("さむ", "寒", 58),
            ("つめ", "冷た", 60),
            ("あたたか", "温か", 58),
            ("あたたか", "暖か", 58),
            ("すずし", "涼し", 60),
            ("おいし", "美味し", 50),
            ("おいし", "おいし", 60),
            ("まず", "まず", 65),
            ("あま", "甘", 62),
            ("から", "辛", 62),
            ("にが", "苦", 65),
            ("たのし", "楽し", 55),
            ("うれし", "嬉し", 58),
            ("かなし", "悲し", 62),
            ("さびし", "寂し", 65),
            ("こわ", "怖", 60),
            ("いた", "痛", 60),
            ("ねむ", "眠", 62),
            ("いそがし", "忙し", 52),
            ("むずかし", "難し", 55),
            ("やさし", "優し", 58),
            ("やさし", "易し", 65),
            ("きびし", "厳し", 60),
            ("ただし", "正し", 58),
            ("すばらし", "素晴らし", 58),
            ("うつくし", "美し", 60),
            ("かわい", "可愛", 60),
            ("わか", "若", 62),
            ("しろ", "白", 60),
            ("くろ", "黒", 60),
            ("あか", "赤", 60),
            ("あお", "青", 60),
            ("あかる", "明る", 60),
            ("くら", "暗", 62),
            ("あぶな", "危な", 60),
            ("ほし", "欲し", 58),
            ("よ", "良", 55),
            ("よ", "よ", 52),
        ];
        for &(sr, ss, cost) in adjectives {
            lex.add_adj(sr, ss, cost);
        }
        // ない as an adjective ("there isn't"), so it follows が: 問題がないか.
        lex.add_adj("な", "な", 62);
        lex.add("いい", "いい", "いい", Pos::Adjective, 45);
        lex.add("いい", "良い", "良い", Pos::Adjective, 52);

        let na_adjectives: &[(&str, &str, i32)] = &[
            ("きれい", "綺麗", 48),
            ("しずか", "静か", 55),
            ("ゆうめい", "有名", 55),
            ("げんき", "元気", 55),
            ("すき", "好き", 52),
            ("きらい", "嫌い", 58),
            ("じょうず", "上手", 55),
            ("へた", "下手", 60),
            ("ていねい", "丁寧", 58),
            ("しんせつ", "親切", 58),
            ("まじめ", "真面目", 58),
            ("すてき", "素敵", 58),
            ("あきらか", "明らか", 58),
            ("たしか", "確か", 55),
            ("さまざま", "様々", 58),
            ("いろいろ", "いろいろ", 46),
            ("いろいろ", "色々", 48),
            ("じゅうぶん", "十分", 55),
            ("むり", "無理", 58),
            ("むだ", "無駄", 60),
            ("しあわせ", "幸せ", 58),
        ];
        for &(r, s, c) in na_adjectives {
            lex.add_word(r, s, Pos::NounNa, c);
            lex.add(
                &format!("{}な", r),
                &format!("{}な", s),
                s,
                Pos::Determiner,
                c + 5,
            );
            lex.add(
                &format!("{}に", r),
                &format!("{}に", s),
                s,
                Pos::Adverb,
                c + 10,
            );
        }

        for &(r, s) in &[
            ("、", "、"),
            ("。", "。"),
            ("「", "「"),
            ("」", "」"),
            ("・", "・"),
            ("？", "？"),
            ("！", "！"),
            ("／", "／"),
            ("／", "/"),
            ("／", "・"),
            ("／", "÷"),
            ("/", "/"),
            ("/", "／"),
            ("/", "・"),
            ("なかぐろ", "・"),
            ("すらっしゅ", "／"),
            ("すらっしゅ", "/"),
        ] {
            lex.add_word(r, s, Pos::Punctuation, 30);
        }

        // Hand-picked words load before the bulk dictionary: when both list the same
        // word with the same part of speech, the entry loaded first (and its cost) is kept.
        lex.load_tsv(include_str!("../data/internet_slang.tsv"));
        lex.load_tsv(include_str!("../data/tech_terms.tsv"));
        lex.load_tsv(include_str!("../data/dictionary.tsv"));
        lex.add_adjective_derivatives();
        lex.add_na_adjective_forms();

        // Fold the word and band corrections into the costs, so the lattice and the
        // candidate lists both rank by them.
        let learned = learned
            .join()
            .unwrap_or_else(|_| crate::learned::LearnedCosts::global());
        for list in lex.by_reading.values_mut() {
            for e in list.iter_mut() {
                e.band = cost_band(e.cost);
                e.cost += learned.band(e.pos, e.band);
            }
        }
        for (reading, corrections) in learned.words() {
            if let Some(list) = lex.by_reading.get_mut(reading) {
                for e in list.iter_mut() {
                    if let Some(c) = corrections
                        .iter()
                        .find(|(s, p, _)| *s == e.surface && *p == e.pos)
                    {
                        e.cost += c.2;
                    }
                }
            }
        }
        for list in lex.by_reading.values_mut() {
            list.sort_by_key(|e| e.cost);
        }

        lex
    }
}

/// Whether a verb with a two-kana reading (吸う, 去る, 酔う) gets its forms from the
/// dictionary, filling gaps around the ones listed in `Lexicon::build`. Kana
/// spellings and rare readings (切る read ぎる, 行く read ゆく) are left out: their
/// short forms would only split other words.
fn short_verb_conjugates(reading: &str, surface: &str, cost: i32) -> bool {
    const RARE: &[(&str, &str)] = &[
        ("ぎる", "切る"),
        ("だつ", "立つ"),
        ("つく", "吐く"),
        ("ぶつ", "打つ"),
        ("ぶる", "振る"),
        ("ばる", "張る"),
        ("ばる", "貼る"),
        ("なる", "為る"),
        ("なる", "生る"),
        ("やる", "破る"),
        ("やる", "演る"),
        ("やる", "殺る"),
        ("ゆく", "行く"),
        ("いく", "往く"),
        ("いく", "逝く"),
        ("やく", "焚く"),
        ("あく", "明く"),
        ("える", "獲る"),
        ("とる", "獲る"),
        ("もる", "守る"),
        ("うる", "得る"),
        ("こう", "買う"),
        ("ゆう", "言う"),
        ("ゆう", "云う"),
        ("はず", "恥づ"),
        ("はづ", "恥づ"),
        ("ずく", "づく"),
        ("きす", "帰す"),
        ("かる", "借る"),
        ("おく", "於く"),
        ("しく", "如く"),
        ("おる", "居る"),
        ("する", "擦る"),
        ("たつ", "勃つ"),
    ];
    // Everyday verbs the dictionary ranks rarer than the cut-off below.
    const COMMON: &[(&str, &str)] = &[
        ("すむ", "澄む"),
        ("すく", "好く"),
        ("てる", "照る"),
        ("こる", "凝る"),
        ("はぐ", "剥ぐ"),
        ("めす", "召す"),
    ];
    reading.chars().count() == 2
        && (cost <= 240 || COMMON.contains(&(reading, surface)))
        && surface
            .chars()
            .next()
            .is_some_and(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        && !RARE.contains(&(reading, surface))
}

fn verb_class(reading: &str, surface: &str) -> Option<VerbClass> {
    if reading.ends_with('る') {
        ru_verb_class(reading, surface)
    } else {
        godan_class(reading, surface)
    }
}

/// Godan class of a verb, from its last kana (る counts as Godan here: 焦る).
fn godan_class(reading: &str, surface: &str) -> Option<VerbClass> {
    let last = reading.chars().last()?;
    if surface.chars().last()? != last {
        return None;
    }
    Some(match last {
        'う' => VerbClass::GodanU,
        'く' => VerbClass::GodanKu,
        'ぐ' => VerbClass::GodanGu,
        'す' => VerbClass::GodanSu,
        'つ' => VerbClass::GodanTsu,
        'ぬ' => VerbClass::GodanNu,
        'ぶ' => VerbClass::GodanBu,
        'む' => VerbClass::GodanMu,
        'る' => VerbClass::GodanRu,
        _ => return None,
    })
}

/// Class of a る verb when its spelling settles it:
/// - え-row kana before る: Ichidan (食べる)
/// - い-row kana after a kanji: Ichidan (起きる, 信じる), except 混じる/交じる
/// - あ/う/お-row sound before る: Godan (怒る, 祈る, 上がる); Ichidan stems never end there
///
/// None for する/来る/得る verbs and for spellings that fit both classes: kanji right
/// before an え/い-row reading (帰る/変える, 切る/着る) or kana-only stems (はしる).
fn ru_verb_class(reading: &str, surface: &str) -> Option<VerbClass> {
    if surface.chars().last()? != 'る' {
        return None;
    }
    if ["する", "ずる", "くる", "来る", "得る"]
        .iter()
        .any(|end| surface.ends_with(end))
    {
        return None;
    }
    let mut before = surface.chars().rev().skip(1);
    let okurigana = before.next()?;
    let vowel = if is_hiragana_char(okurigana) {
        kana_vowel(okurigana)?
    } else {
        match kana_vowel(reading.chars().rev().nth(1)?)? {
            'e' | 'i' => return None,
            v => v,
        }
    };
    Some(match vowel {
        'e' => VerbClass::Ichidan,
        'i' if surface.ends_with("混じる") || surface.ends_with("交じる") => {
            VerbClass::GodanRu
        }
        'i' if before.next().is_some_and(is_kanji) => VerbClass::Ichidan,
        'i' => return None,
        _ => VerbClass::GodanRu,
    })
}

pub(crate) fn kana_vowel(c: char) -> Option<char> {
    const ROWS: [(char, &str); 5] = [
        ('a', "あかさたなはまやらわがざだばぱぁゃゎ"),
        ('i', "いきしちにひみりぎじぢびぴぃ"),
        ('u', "うくすつぬふむゆるぐずづぶぷぅゅ"),
        ('e', "えけせてねへめれげぜでべぺぇ"),
        ('o', "おこそとのほもよろをごぞどぼぽぉょ"),
    ];
    ROWS.iter()
        .find(|(_, kana)| kana.contains(c))
        .map(|&(v, _)| v)
}

fn is_kanji(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
}
