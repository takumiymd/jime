#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    Punctuation,
}

impl Pos {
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
            Pos::AuxiliaryMasu | Pos::AuxiliaryTe | Pos::AuxiliaryCopula => "助動詞",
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
        (
            Bos,
            ParticleCase | ParticleBind | ParticleConj | ParticleFinal | AuxiliaryMasu
            | AuxiliaryTe | AuxiliaryCopula | Suffix,
        ) => 2500,

        (
            Determiner,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Counter | FormalNoun,
        ) => 40,
        (Determiner, _) => 1200,

        (Prefix, Noun | NounSahen | ProperNoun | Counter | VerbRenyokei | Adjective) => 60,
        (Prefix, _) => 1100,

        (
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Counter | FormalNoun | Suffix,
            ParticleCase | ParticleBind,
        ) => 40,
        (Noun | NounSahen | ProperNoun | Pronoun | Counter, Suffix) => 70,
        (Noun | ProperNoun | Counter, Counter) => 70,
        (Noun | NounSahen | ProperNoun, Noun | NounSahen | ProperNoun) => 220,
        (
            TemporalNoun | Pronoun,
            Noun | NounSahen | Pronoun | Adverb | VerbRentai | VerbTeForm | Adjective | AdjectiveKu,
        ) => 75,
        (
            Counter,
            Noun | ProperNoun | VerbRentai | VerbTeForm | Adjective | AuxiliaryCopula
            | ParticleFinal | Punctuation | Eos,
        ) => 75,
        (
            NounSahen,
            AuxiliaryTe | AuxiliaryCopula | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen
            | VerbKatei,
        ) => 55,
        (Noun | ProperNoun | Pronoun | FormalNoun, AuxiliaryCopula) => 90,
        (
            Noun | NounSahen | ProperNoun | Pronoun | FormalNoun,
            ParticleFinal | Punctuation | Eos,
        ) => 130,

        (NounNa, ParticleCase | ParticleBind | AuxiliaryCopula) => 65,
        (NounNa, Noun | FormalNoun) => 180,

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

        (VerbTeForm, AuxiliaryTe | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen) => 40,
        (VerbTeForm, ParticleBind | ParticleConj | Punctuation) => 90,
        (VerbTeForm, Noun | Pronoun | Adverb | Adjective | AdjectiveKu) => 220,
        (VerbTeForm, Eos) => 180,

        (VerbRenyokei, AuxiliaryMasu | AuxiliaryCopula | Suffix) => 40,
        (VerbRenyokei, VerbRentai | VerbTeForm | VerbRenyokei | Noun | NounSahen) => 140,
        (VerbRenyokei, Eos) => 380,

        (VerbMizen, AuxiliaryCopula | AuxiliaryTe) => 40,
        (VerbMizen, _) => 1400,

        (VerbKatei, ParticleConj) => 40,
        (VerbKatei, _) => 1400,

        (VerbRentai, FormalNoun | Noun | NounSahen) => 60,
        (VerbRentai, ParticleConj | ParticleFinal | AuxiliaryCopula | Punctuation | Eos) => 55,
        (VerbRentai, ParticleCase | ParticleBind) => 160,
        (VerbRentai, AuxiliaryMasu | AuxiliaryTe) => 1400,

        (Adjective, Noun | NounSahen | FormalNoun | ProperNoun) => 55,
        (Adjective, ParticleConj | ParticleFinal | AuxiliaryCopula | Punctuation | Eos) => 60,
        (Adjective, ParticleCase | ParticleBind) => 170,
        (Adjective, AuxiliaryMasu | AuxiliaryTe) => 1600,

        (
            AdjectiveKu,
            VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | AuxiliaryTe | AuxiliaryCopula
            | Adjective | Adverb,
        ) => 50,
        (AdjectiveKu, Noun | NounSahen | ProperNoun | Pronoun | Prefix) => 135,
        (AdjectiveKu, ParticleConj | ParticleBind | Punctuation) => 85,

        (
            Adverb,
            VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | Adjective | AdjectiveKu | Adverb
            | NounNa | Conjunction | AuxiliaryTe | AuxiliaryCopula,
        ) => 55,
        (Adverb, Noun | NounSahen | ProperNoun | Pronoun | Determiner | ParticleBind) => 130,

        (Conjunction, _) => 110,
        (_, Conjunction) => 95,

        (
            ParticleConj,
            Noun | NounSahen | ProperNoun | Pronoun | TemporalNoun | Determiner | Prefix | Adverb
            | VerbRentai | VerbTeForm | VerbRenyokei | VerbMizen | Adjective | AdjectiveKu
            | AuxiliaryTe | AuxiliaryCopula,
        ) => 65,
        (ParticleConj, Punctuation | Eos) => 120,

        (
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula,
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula | ParticleConj | ParticleFinal
            | Punctuation | Eos,
        ) => 45,
        (AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula, FormalNoun | Noun) => 65,
        (AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula, ParticleBind | ParticleCase) => 120,
        (
            AuxiliaryMasu | AuxiliaryTe | AuxiliaryCopula,
            VerbRentai | VerbTeForm | Adjective | AdjectiveKu | Adverb | Pronoun | Determiner,
        ) => 160,

        (Punctuation, _) => 70,
        (_, Punctuation) => 70,
        (_, Eos) => 140,
        _ => 650,
    }
}
