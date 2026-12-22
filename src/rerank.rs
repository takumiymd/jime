//! Whole-sentence reranking.
//!
//! Complete sentence candidates from the lattice are rescored with hand-written
//! rules that look across clauses (duplicate nouns, subsidiary-verb spelling,
//! weather and bridge homophones). When Kanaformer isn't installed, the best few
//! candidates can also be scored by an external process you run yourself, such as a local
//! language model; see [`SentenceReranker::external_score`]. No scorer ships with JIME.

use crate::grammar::Pos;
use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct TokenSpan {
    pub reading: String,
    pub surface: String,
    pub lemma: String,
    pub pos: Pos,
    /// The word's dictionary cost band (see [`crate::lexicon::cost_band`]).
    pub band: u8,
    /// What this token added to the path cost; shown by `jime explain`.
    pub step_cost: i32,
}

pub const EXTERNAL_SCORER_TOP_N: usize = 5;

pub struct SentenceReranker {
    socket_path: Option<String>,
}

impl Default for SentenceReranker {
    fn default() -> Self {
        Self::new()
    }
}

impl SentenceReranker {
    pub fn new() -> Self {
        let socket_path = env::var("JIME_NEURAL_SOCKET").ok().or_else(|| {
            dirs::runtime_dir()
                .map(|d| d.join("jime-neural.sock"))
                .filter(|p| p.exists())
                .map(|p| p.to_string_lossy().into_owned())
        });
        Self { socket_path }
    }

    pub fn in_process() -> Self {
        Self { socket_path: None }
    }

    /// Rule-based adjustment for one sentence candidate; lower is better.
    pub fn score_sentence(&self, tokens: &[TokenSpan]) -> i32 {
        let mut score = 0;

        for i in 0..tokens.len() {
            if i + 1 < tokens.len()
                && tokens[i].surface == tokens[i + 1].surface
                && matches!(tokens[i].pos, Pos::Noun | Pos::NounSahen | Pos::ProperNoun)
                && tokens[i].surface != "もも"
            {
                score += 650;
            }

            // Any て-form (書いて, して, 取られて), so 想定+して+います isn't outscored
            // by a rarer verb's て-form (呈して+います).
            let te_form = tokens[i].pos == Pos::VerbTeForm
                || (matches!(
                    tokens[i].pos,
                    Pos::AuxiliaryTe | Pos::AuxiliaryVoice | Pos::ParticleConj
                ) && tokens[i].surface.ends_with(['て', 'で'])
                    && tokens[i].surface != "って");
            if te_form && i + 1 < tokens.len() {
                let next_s = tokens[i + 1].surface.as_str();
                if next_s.starts_with('行')
                    || next_s.starts_with('見')
                    || next_s.starts_with('居')
                    || next_s.starts_with('置')
                {
                    score += 480;
                }
                if next_s.starts_with("いっ")
                    || next_s.starts_with("いく")
                    || next_s.starts_with("いき")
                    || next_s.starts_with("いる")
                    || next_s.starts_with("いま")
                    || next_s.starts_with("みた")
                    || next_s.starts_with("みる")
                {
                    score -= 220;
                }
            }

            if tokens[i].surface == "うまく" && i + 1 < tokens.len() {
                let next_s = tokens[i + 1].surface.as_str();
                if next_s.starts_with('行') {
                    score += 550;
                }
                if next_s.starts_with("いき")
                    || next_s.starts_with("いく")
                    || next_s.starts_with("いっ")
                {
                    score -= 350;
                }
            }
        }

        let surfaces: Vec<&str> = tokens.iter().map(|t| t.surface.as_str()).collect();
        let lemmas: Vec<&str> = tokens.iter().map(|t| t.lemma.as_str()).collect();

        let has_rain_snow = surfaces
            .iter()
            .any(|&s| s == "雨" || s == "雪" || s == "傘" || s == "天気");
        if has_rain_snow {
            if lemmas.contains(&"降る") {
                score -= 700;
            }
            if lemmas.contains(&"触る") || lemmas.contains(&"振る") {
                score += 700;
            }
        }

        if surfaces.contains(&"橋") {
            if surfaces.contains(&"端") || lemmas.contains(&"渡る") || lemmas.contains(&"歩く")
            {
                score -= 550;
            }
            if surfaces.contains(&"恥") || surfaces.contains(&"箸") {
                score += 650;
            }
        }

        score
    }

    /// What to add to the cost of each sentence, from the external scorer if one is set
    /// up and answers for every sentence.
    pub fn costs(&self, sentences: &[String]) -> Option<Vec<i32>> {
        self.socket_path.as_ref()?;
        sentences.iter().map(|s| self.external_score(s)).collect()
    }

    /// Score from the external scorer, if one is configured and answers in time.
    ///
    /// Protocol: JIME connects to `$JIME_NEURAL_SOCKET` (or
    /// `$XDG_RUNTIME_DIR/jime-neural.sock` when it exists), writes the sentence as
    /// one UTF-8 line, and reads an integer (lower is better) until the scorer
    /// closes the connection. Each step times out after 15 ms.
    pub fn external_score(&self, sentence: &str) -> Option<i32> {
        let sock = self.socket_path.as_deref()?;
        let mut stream = UnixStream::connect(sock).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(15)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(15)));
        let payload = format!("{}\n", sentence);
        stream.write_all(payload.as_bytes()).ok()?;
        let mut resp = String::new();
        stream.read_to_string(&mut resp).ok()?;
        resp.trim().parse::<i32>().ok()
    }
}
