#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Pos {
    Bos,
    Eos,
    Noun,
    NounSahen,
    NounNa,
    ProperNoun,
    Pronoun,
    TemporalNoun,
    FormalNoun,
    Counter,
    Prefix,
    Suffix,
    VerbRenyokei,
    VerbTeForm,
    VerbRentai,
    VerbMizen,
    /// A clause-linking verb or adjective form: 書けば, 書いたら, 高くて, 高ければ.
    /// It follows what a verb follows and is followed by what follows a conjunction.
    VerbKatei,
    Adjective,
    AdjectiveKu,
    Adverb,
    Determiner,
    Conjunction,
    ParticleCase,
    ParticleBind,
    ParticleConj,
    ParticleFinal,
    AuxiliaryMasu,
    AuxiliaryTe,
    AuxiliaryCopula,
    /// Passive and causative endings (れる, られる, せる, させる, される). They follow
    /// only a verb's 未然形 or a する noun: 取ら+れた, 勉強+させる.
    AuxiliaryVoice,
    Punctuation,
}

impl Pos {
    pub const ALL: [Pos; 31] = [
        Pos::Bos,
        Pos::Eos,
        Pos::Noun,
        Pos::NounSahen,
        Pos::NounNa,
        Pos::ProperNoun,
        Pos::Pronoun,
        Pos::TemporalNoun,
        Pos::FormalNoun,
        Pos::Counter,
        Pos::Prefix,
        Pos::Suffix,
        Pos::VerbRenyokei,
        Pos::VerbTeForm,
        Pos::VerbRentai,
        Pos::VerbMizen,
        Pos::VerbKatei,
        Pos::Adjective,
        Pos::AdjectiveKu,
        Pos::Adverb,
        Pos::Determiner,
        Pos::Conjunction,
        Pos::ParticleCase,
        Pos::ParticleBind,
        Pos::ParticleConj,
        Pos::ParticleFinal,
        Pos::AuxiliaryMasu,
        Pos::AuxiliaryTe,
        Pos::AuxiliaryCopula,
        Pos::AuxiliaryVoice,
        Pos::Punctuation,
    ];

    /// The variant's name as written by `{:?}` ("VerbKatei"), back to the variant.
    pub fn from_name(name: &str) -> Option<Pos> {
        static NAMES: std::sync::OnceLock<Vec<(String, Pos)>> = std::sync::OnceLock::new();
        NAMES
            .get_or_init(|| Pos::ALL.iter().map(|p| (format!("{:?}", p), *p)).collect())
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| *p)
    }

    pub fn starts_new_bunsetsu(self, prev: Pos) -> bool {
        if prev == Pos::Bos || prev == Pos::Prefix || prev == Pos::Determiner {
            return false;
        }
        match self {
            Pos::Suffix
            | Pos::ParticleCase
            | Pos::ParticleBind
            | Pos::ParticleConj
            | Pos::ParticleFinal
            | Pos::AuxiliaryMasu
            | Pos::AuxiliaryTe
            | Pos::AuxiliaryCopula
            | Pos::AuxiliaryVoice
            | Pos::Punctuation => false,
            Pos::FormalNoun => false,
            Pos::Counter if matches!(prev, Pos::Counter | Pos::Noun | Pos::Prefix) => false,
            Pos::Noun | Pos::NounSahen | Pos::ProperNoun
                if matches!(
                    prev,
                    Pos::Prefix | Pos::Noun | Pos::NounSahen | Pos::ProperNoun
                ) =>
            {
                false
            }
            Pos::VerbRentai | Pos::VerbTeForm | Pos::VerbRenyokei | Pos::VerbMizen
                if prev == Pos::VerbTeForm || prev == Pos::Prefix =>
            {
                false
            }
            _ => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pos::Bos => "文頭",
            Pos::Eos => "文末",
            Pos::Noun => "名詞",
            Pos::NounSahen => "サ変名詞",
            Pos::NounNa => "形容動詞",
            Pos::ProperNoun => "固有名詞",
            Pos::Pronoun => "代名詞",
            Pos::TemporalNoun => "時相名詞",
            Pos::FormalNoun => "形式名詞",
            Pos::Counter => "助数詞",
            Pos::Prefix => "接頭辞",
            Pos::Suffix => "接尾辞",
            Pos::VerbRenyokei => "動詞連用",
            Pos::VerbTeForm => "動詞テ形",
            Pos::VerbRentai => "動詞",
            Pos::VerbMizen => "動詞未然",
            Pos::VerbKatei => "動詞仮定",
            Pos::Adjective => "形容詞",
            Pos::AdjectiveKu => "形容詞連用",
            Pos::Adverb => "副詞",
            Pos::Determiner => "連体詞",
            Pos::Conjunction => "接続詞",
            Pos::ParticleCase => "格助詞",
            Pos::ParticleBind => "係助詞",
            Pos::ParticleConj => "接続助詞",
            Pos::ParticleFinal => "終助詞",
            Pos::AuxiliaryMasu | Pos::AuxiliaryTe | Pos::AuxiliaryCopula | Pos::AuxiliaryVoice => {
                "助動詞"
            }
            Pos::Punctuation => "記号",
        }
    }
}

pub fn connection_cost(left: Pos, right: Pos) -> i32 {
    use Pos::*;
    match (left, right) {
        (Bos, Determiner | Pronoun | TemporalNoun | Conjunction | Adverb | Prefix) => 80,
        (Bos, Noun | NounSahen | ProperNoun | NounNa | Counter) => 120,
        (
            Bos,
            Adjective | AdjectiveKu | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen
            | VerbKatei,
        ) => 180,
        // A reading can start with a particle or an ending when the start of the sentence
        // was already committed: 駅まで [commit] にいくよ → に行くよ. Costly enough that a
        // word still wins on its own (にほん → 日本, はし → 橋), cheap enough that it beats
        // a one-kana noun glued to the rest (二行くよ, 歯世界一周).
        (
            Bos,
            ParticleCase | ParticleBind | ParticleConj | ParticleFinal | AuxiliaryMasu
            | AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice | Suffix,
        ) => 1100,

        (
            Determiner,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Counter | FormalNoun,
        ) => 40,
        (Determiner, Eos) => 250,
        (Determiner, Prefix) => 40,
        (Determiner, _) => 1200,

        (Prefix, Noun | NounSahen | ProperNoun | Counter | VerbRenyokei) => 60,
        // お高い is rare; ご+期待 is not ご+着たい.
        (Prefix, Adjective) => 200,
        (Prefix, _) => 1100,

        (
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Counter | FormalNoun | Suffix,
            ParticleCase | ParticleBind,
        ) => 40,
        (Noun | NounSahen | ProperNoun | Pronoun | Counter | TemporalNoun, Suffix) => 70,
        (Noun | ProperNoun | Counter, Counter) => 70,
        // Dates run together: 5月+二十五日, 2026年+5月.
        (TemporalNoun, Counter) | (Counter, TemporalNoun) => 80,
        (Noun | NounSahen | ProperNoun, Noun | NounSahen | ProperNoun | TemporalNoun) => 220,
        // する right after a word, を dropped: 何する, ゲームする.
        (Noun | ProperNoun | Pronoun, AuxiliaryTe) => 200,
        (
            TemporalNoun | Pronoun,
            Noun | NounSahen | Pronoun | Adverb | VerbRentai | VerbTeForm | VerbKatei | Adjective
            | AdjectiveKu,
        ) => 75,
        (
            Counter,
            Noun | ProperNoun | VerbRentai | VerbTeForm | VerbKatei | Adjective | AuxiliaryCopula
            | ParticleFinal | Punctuation | Eos,
        ) => 75,
        (
            NounSahen,
            AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice | VerbRentai | VerbTeForm | VerbRenyokei
            | VerbMizen | VerbKatei,
        ) => 55,
        (Noun | ProperNoun | Pronoun | FormalNoun | Suffix | TemporalNoun, AuxiliaryCopula) => 90,
        // A verb or adjective right after a noun, particle dropped as in chat:
        // お腹すいた, ご飯食べる, 一時間近くかかった, その店美味しかった.
        (Noun | ProperNoun | Suffix, VerbRentai | VerbTeForm | VerbRenyokei | VerbKatei) => 250,
        (Noun | NounSahen | ProperNoun | Suffix, Adjective | AdjectiveKu | Pronoun) => 250,
        // An adverb after a noun with は or を dropped: その本もう読んだ, 宿題まだ終わらない.
        (Noun | NounSahen | ProperNoun | Suffix, Adverb) => 250,
        (
            Noun | NounSahen | ProperNoun | Pronoun | FormalNoun,
            ParticleFinal | Punctuation | Eos,
        ) => 130,

        (NounNa, ParticleCase | ParticleBind | AuxiliaryCopula) => 65,
        (NounNa, Noun | FormalNoun) => 180,
        // 元気+そう, 静か+そうに: the only masu-class endings that follow a na-adjective.
        (NounNa, AuxiliaryMasu) => 100,

        (ParticleCase | ParticleBind, FormalNoun) => 50,
        (
            ParticleCase | ParticleBind,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Counter | Prefix | Determiner,
        ) => 70,
        (
            ParticleCase | ParticleBind,
            VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | VerbKatei | Adjective
            | AdjectiveKu | Adverb | NounNa,
        ) => 60,
        (ParticleCase, ParticleBind) => 90,
        (ParticleCase | ParticleBind, AuxiliaryCopula | AuxiliaryTe) => 220,
        (ParticleCase | ParticleBind, ParticleCase) => 950,

        (
            VerbTeForm,
            AuxiliaryTe | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | VerbKatei,
        ) => 40,
        (VerbTeForm, ParticleBind | ParticleConj | Punctuation) => 90,
        (VerbTeForm, Noun | Pronoun | Adverb | AdjectiveKu) => 220,
        // A reason before a feeling: 会えて嬉しい, 疲れて眠い.
        (VerbTeForm, Adjective) => 130,
        (VerbTeForm, Eos) => 180,
        // A request or remark: 頑張ってね, 来てよ.
        (VerbTeForm, ParticleFinal) => 60,

        (VerbRenyokei, AuxiliaryMasu | AuxiliaryCopula | Suffix) => 40,
        (VerbRenyokei, VerbRentai | VerbTeForm | VerbRenyokei | VerbKatei | Noun | NounSahen) => {
            140
        }
        (VerbRenyokei, Eos) => 380,
        // Purpose before 行く/来る: 見に行く (other case particles are penalized in the converter).
        (VerbRenyokei, ParticleCase) => 90,

        (VerbMizen, AuxiliaryCopula | AuxiliaryTe | AuxiliaryVoice) => 40,
        (VerbMizen, _) => 1400,

        (VerbKatei, ParticleConj) => 40,

        (VerbRentai, FormalNoun | Noun | NounSahen | TemporalNoun) => 60,
        // 行くお店, いいご縁: a prefixed noun after a verb or adjective.
        (VerbRentai | Adjective, Prefix) => 70,
        (VerbRentai, ParticleConj | ParticleFinal | AuxiliaryCopula | Punctuation | Eos) => 55,
        (VerbRentai, ParticleCase | ParticleBind) => 160,
        (VerbRentai, AuxiliaryMasu | AuxiliaryTe | AuxiliaryVoice) => 1400,

        (Adjective, Noun | NounSahen | FormalNoun | ProperNoun | TemporalNoun) => 55,
        (Adjective, ParticleConj | ParticleFinal | AuxiliaryCopula | Punctuation | Eos) => 60,
        (Adjective, ParticleCase | ParticleBind) => 170,
        (Adjective, AuxiliaryMasu | AuxiliaryTe | AuxiliaryVoice) => 1600,

        (
            AdjectiveKu,
            VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | VerbKatei | AuxiliaryTe
            | AuxiliaryCopula | Adjective | Adverb,
        ) => 50,
        (AdjectiveKu, Noun | NounSahen | ProperNoun | Pronoun | Prefix) => 135,
        (AdjectiveKu, ParticleConj | ParticleBind | Punctuation) => 85,

        (
            Adverb,
            VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | VerbKatei | Adjective
            | AdjectiveKu | Adverb | NounNa | Conjunction | AuxiliaryTe | AuxiliaryCopula,
        ) => 55,
        (
            Adverb,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Determiner | ParticleBind,
        ) => 130,

        // An interjection or conjunction never takes a verb ending (はっ+そうに, また+せて).
        (Conjunction, AuxiliaryMasu | AuxiliaryVoice) => 1400,
        (Conjunction, _) => 110,
        (_, Conjunction) => 95,

        (
            ParticleConj | VerbKatei,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Determiner | Prefix | Adverb
            | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | VerbKatei | Adjective
            | AdjectiveKu | AuxiliaryTe | AuxiliaryCopula,
        ) => 65,
        (ParticleConj | VerbKatei, Punctuation | Eos) => 120,
        (ParticleConj | VerbKatei, ParticleFinal) => 60,

        (
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice,
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | ParticleConj | ParticleFinal
            | Punctuation | Eos,
        ) => 45,
        (AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice, FormalNoun | Noun) => 65,
        (
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice,
            ParticleBind | ParticleCase,
        ) => 120,
        (
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | AuxiliaryVoice,
            VerbRentai | VerbTeForm | VerbKatei | Adjective | AdjectiveKu | Adverb | Pronoun
            | Determiner,
        ) => 160,

        (Punctuation, _) => 70,
        // Chat runs sentences together without punctuation: ごめんね遅くなって.
        (
            ParticleFinal,
            Noun | NounSahen | NounNa | ProperNoun | Pronoun | TemporalNoun | Adverb | Adjective
            | AdjectiveKu | VerbRentai | VerbTeForm | VerbKatei | Determiner | Prefix,
        ) => 200,
        // ね, よ, か end a sentence: いいね, not いい音.
        (ParticleFinal, Punctuation | Eos) => 100,
        (_, Punctuation) => 70,
        (_, Eos) => 140,
        _ => 650,
    }
}
