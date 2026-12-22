//! Kanaformer, JIME's own model: it reads the kana, and the text before the cursor, and
//! writes the text one character at a time.
//!
//! An encoder reads the context and the kana once; a small decoder writes the text,
//! with cross-attention to the encoder's output. JIME asks it two things: the sentence it would
//! write itself ([`Kanaformer::convert`]), and how surprising each of the lattice's best
//! sentences is ([`Kanaformer::surprise`]). The second keeps the dictionary in charge of
//! words the model has rarely seen, and the first finds sentences the lattice ranks low.
//!
//! The model is trained in the kanaformer project (MIT) and written by its
//! `python -m kanaformer.export`: RMSNorm, rotary positions, SwiGLU, queries and keys
//! normalised per head, no biases, and one character table for reading and writing. Its
//! matrices are 8-bit with a scale per row. The file: `$JIME_KANAFORMER` (empty turns the
//! model off), or `jime/kanaformer.bin` in the user's or the system's data directory.
//! Everything runs on the CPU inside the process. Nothing is sent anywhere.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::math::{add_scaled, dot, exp, log_sum_exp, softmax, widen, Matrix, Reader};

const MAGIC: &[u8; 8] = b"KANAFM01";
const CTX: u32 = 1;
const KANA: u32 = 2;
const OUT: u32 = 3;
const EOS: u32 = 4;
const UNK: u32 = 5;
const NL: u32 = 6;
/// Tokens before the first character: padding, the marks above, unknown and new line.
const SPECIALS: usize = 7;
/// Characters of context the model was trained with, the last ones before the cursor.
pub const MAX_CONTEXT: usize = 64;
/// Readings it was trained on are at most this long; longer ones are left to the lattice.
pub const MAX_KANA: usize = 128;
const EPS: f32 = 1e-6;
/// The surprise of a character the model has no token for, in nats: about that of a
/// character it has seen a handful of times.
const UNKNOWN_SURPRISE: f32 = 12.0;

struct Attention {
    q: Matrix,
    k: Matrix,
    v: Matrix,
    out: Matrix,
    q_norm: Vec<f32>,
    k_norm: Vec<f32>,
}

struct Layer {
    attn_norm: Vec<f32>,
    attn: Attention,
    cross: Option<(Vec<f32>, Attention)>,
    ff_norm: Vec<f32>,
    gate: Matrix,
    up: Matrix,
    down: Matrix,
}

pub struct Kanaformer {
    width: usize,
    heads: usize,
    places: usize,
    rotary: usize,
    about: String,
    tokens: HashMap<char, u32>,
    characters: Vec<char>,
    chars: Matrix,
    kana_place: Vec<f32>,
    text_place: Vec<f32>,
    encoder: Vec<Layer>,
    encoder_norm: Vec<f32>,
    decoder: Vec<Layer>,
    norm: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}

/// Surprises are in nats.
pub struct Choice {
    pub own: String,
    pub own_surprise: f32,
    pub surprise: Vec<f32>,
}

/// The decoder's key-value cache.
struct Past {
    keys: Vec<Vec<f32>>,
    values: Vec<Vec<f32>>,
}

impl Past {
    fn new(layers: usize) -> Self {
        Past {
            keys: vec![Vec::new(); layers],
            values: vec![Vec::new(); layers],
        }
    }

    fn only(&self, which: &[usize], w: usize) -> Past {
        let pick = |all: &Vec<f32>| {
            which
                .iter()
                .flat_map(|&t| all[t * w..][..w].iter().copied())
                .collect()
        };
        Past {
            keys: self.keys.iter().map(pick).collect(),
            values: self.values.iter().map(pick).collect(),
        }
    }
}

/// The encoder's output, as each decoder layer's cross-attention keys and values.
pub struct Reading {
    len: usize,
    kana: usize,
    keys: Vec<Vec<f32>>,
    values: Vec<Vec<f32>>,
}

impl Reading {
    /// Text is hardly ever longer than its kana.
    fn longest(&self, places: usize) -> usize {
        (self.kana + 5).min(places)
    }
}

impl Kanaformer {
    /// The installed model, loaded on first use, or `None` when there isn't one.
    pub fn global() -> Option<&'static Kanaformer> {
        static GLOBAL: OnceLock<Option<Kanaformer>> = OnceLock::new();
        GLOBAL
            .get_or_init(|| Self::load(&Self::path()?).ok())
            .as_ref()
    }

    /// Where the model is: `$JIME_KANAFORMER` (empty turns the model off), then the
    /// user's data directory, then the system's.
    pub fn path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("JIME_KANAFORMER") {
            return (!p.is_empty()).then(|| PathBuf::from(p));
        }
        if cfg!(test) {
            return None;
        }
        dirs::data_local_dir()
            .into_iter()
            .chain(["/usr/local/share".into(), "/usr/share".into()])
            .map(|d| d.join("jime").join("kanaformer.bin"))
            .find(|p| p.is_file())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        Self::parse(&bytes).ok_or_else(|| format!("{}: not a kanaformer model", path.display()))
    }

    /// The export's metadata, as JSON.
    pub fn about(&self) -> &str {
        &self.about
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        if r.take(8)? != MAGIC {
            return None;
        }
        let mut sizes = [0usize; 8];
        for s in &mut sizes {
            *s = r.u32()?;
        }
        let [vocab, width, heads, encoder_layers, decoder_layers, hidden, places, rotary] = sizes;
        let size = width.checked_div(heads)?;
        if heads == 0 || width % heads != 0 || size % 2 != 0 || vocab <= SPECIALS {
            return None;
        }
        if places == 0 || rotary == 0 || hidden == 0 || encoder_layers == 0 || decoder_layers == 0 {
            return None;
        }
        let about_len = r.u32()?;
        let about = std::str::from_utf8(r.take(about_len)?).ok()?.to_string();
        let mut characters = Vec::with_capacity(vocab);
        let mut tokens = HashMap::with_capacity(vocab);
        for id in 0..vocab {
            let len = r.u32()?;
            let text = std::str::from_utf8(r.take(len)?).ok()?;
            let mut each = text.chars();
            match (id < SPECIALS, each.next(), each.next()) {
                (true, None, _) => characters.push('\0'),
                (false, Some(c), None) => {
                    characters.push(c);
                    tokens.insert(c, id as u32);
                }
                _ => return None,
            }
        }
        let attention = |r: &mut Reader| {
            Some(Attention {
                q: r.matrix(width, width)?,
                k: r.matrix(width, width)?,
                v: r.matrix(width, width)?,
                out: r.matrix(width, width)?,
                q_norm: r.f32s(size)?,
                k_norm: r.f32s(size)?,
            })
        };
        let layer = |r: &mut Reader, cross: bool| {
            let attn_norm = r.f32s(width)?;
            let attn = attention(r)?;
            let cross = if cross {
                Some((r.f32s(width)?, attention(r)?))
            } else {
                None
            };
            Some(Layer {
                attn_norm,
                attn,
                cross,
                ff_norm: r.f32s(width)?,
                gate: r.matrix(hidden, width)?,
                up: r.matrix(hidden, width)?,
                down: r.matrix(width, hidden)?,
            })
        };
        let chars = r.matrix(vocab, width)?;
        let kana_place = r.f32s(places.checked_mul(width)?)?;
        let text_place = r.f32s(places.checked_mul(width)?)?;
        let encoder = (0..encoder_layers)
            .map(|_| layer(&mut r, false))
            .collect::<Option<Vec<_>>>()?;
        let encoder_norm = r.f32s(width)?;
        let decoder = (0..decoder_layers)
            .map(|_| layer(&mut r, true))
            .collect::<Option<Vec<_>>>()?;
        let norm = r.f32s(width)?;
        if !r.0.is_empty() {
            return None;
        }
        // As the model computes them: place times 10000^(-2i/size), in f32.
        let half = size / 2;
        let (mut cos, mut sin) = (Vec::new(), Vec::new());
        for p in 0..rotary {
            for i in 0..half {
                let angle = p as f32 * 10000f32.powf(-((2 * i) as f32) / size as f32);
                cos.push(angle.cos());
                sin.push(angle.sin());
            }
        }
        Some(Kanaformer {
            width,
            heads,
            places,
            rotary,
            about,
            tokens,
            characters,
            chars,
            kana_place,
            text_place,
            encoder,
            encoder_norm,
            decoder,
            norm,
            cos,
            sin,
        })
    }

    /// The token of a character: full-width letters and digits are read as plain ones, as
    /// in training, and a new line has a token of its own.
    fn token(&self, c: char) -> u32 {
        let plain = match c {
            '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
                char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
            }
            '\n' | '\u{e000}' => return NL,
            _ => c,
        };
        self.tokens.get(&plain).copied().unwrap_or(UNK)
    }

    /// Reads a reading and the text before the cursor (only its last [`MAX_CONTEXT`]
    /// characters count). `None` for a reading too long for the model.
    pub fn read(&self, context: &str, kana: &str) -> Option<Reading> {
        let kana_len = kana.chars().count();
        if kana_len == 0 || kana_len > MAX_KANA {
            return None;
        }
        let w = self.width;
        let context: Vec<u32> = context.chars().map(|c| self.token(c)).collect();
        let mut src = vec![CTX];
        src.extend(&context[context.len().saturating_sub(MAX_CONTEXT)..]);
        let start = src.len();
        src.push(KANA);
        src.extend(kana.chars().map(|c| self.token(c)));
        let n = src.len();
        let mut x = vec![0.0; n * w];
        for (t, (&id, out)) in src.iter().zip(x.chunks_exact_mut(w)).enumerate() {
            self.embed(id, out);
            if t >= start {
                let place = (t - start).min(self.places - 1);
                add_scaled(out, 1.0, &self.kana_place[place * w..][..w]);
            }
        }
        let places: Vec<usize> = (0..n).collect();
        for layer in &self.encoder {
            self.attend_to_itself(layer, &mut x, &places, |_| 0..n);
            self.feed_forward(layer, &mut x);
        }
        let memory = rms_norm(&x, &self.encoder_norm);
        let (keys, values) = self
            .decoder
            .iter()
            .map(|layer| {
                let (_, a) = layer.cross.as_ref().expect("decoder layers look back");
                let keys = self.per_head(a.k.apply(&memory, &[]), &a.k_norm, None);
                (keys, a.v.apply(&memory, &[]))
            })
            .unzip();
        Some(Reading {
            len: n,
            kana: kana_len,
            keys,
            values,
        })
    }

    /// The model's own text for `reading`, decoded greedily.
    pub fn convert(&self, reading: &Reading) -> String {
        self.choose(reading, &[]).own
    }

    /// How surprising each text is as what `reading` should be written as, in nats:
    /// minus the log of its probability, its end included. Lower is likelier.
    pub fn surprise(&self, reading: &Reading, texts: &[&str]) -> Vec<f32> {
        self.choose(reading, texts).surprise
    }

    /// Both at once, cheaper than apart: the texts are read as a tree, so a beginning they
    /// share is read once, and the model writes its own text along that tree as far as
    /// the tree goes, then on by itself.
    pub fn choose(&self, reading: &Reading, texts: &[&str]) -> Choice {
        let mut nodes = vec![(OUT, 0usize, 0usize)]; // token, parent, place
        let mut child: HashMap<(usize, u32), usize> = HashMap::new();
        let mut paths = Vec::with_capacity(texts.len());
        for text in texts {
            let mut path = vec![0];
            for c in text.chars().take(self.places - 1) {
                let (at, id) = (*path.last().unwrap_or(&0), self.token(c));
                let next = *child.entry((at, id)).or_insert_with(|| {
                    nodes.push((id, at, nodes[at].2 + 1));
                    nodes.len() - 1
                });
                path.push(next);
            }
            paths.push(path);
        }
        let mut line = vec![Vec::new(); nodes.len()]; // each node and those before it
        for i in 0..nodes.len() {
            if i > 0 {
                line[i] = line[nodes[i].1].clone();
            }
            line[i].push(i);
        }
        let tokens: Vec<u32> = nodes.iter().map(|n| n.0).collect();
        let places: Vec<usize> = nodes.iter().map(|n| n.2).collect();
        let mut past = Past::new(self.decoder.len());
        let states = self.write(reading, &tokens, &places, &mut past, |t| {
            line[t].iter().copied()
        });
        let vocab = self.characters.len();
        let mut scores = self.chars.apply(&states, &[]);
        let mut totals = Vec::with_capacity(nodes.len());
        for row in scores.chunks_exact_mut(vocab) {
            only_writable(row);
            totals.push(log_sum_exp(row));
        }
        let cost = |node: usize, id: u32| -> f32 {
            if id == UNK {
                UNKNOWN_SURPRISE
            } else {
                totals[node] - scores[node * vocab + id as usize]
            }
        };
        let surprise = paths
            .iter()
            .map(|path| {
                let steps: f32 = path.windows(2).map(|s| cost(s[0], tokens[s[1]])).sum();
                steps + cost(*path.last().unwrap_or(&0), EOS)
            })
            .collect();
        let longest = reading.longest(self.places);
        let (mut own, mut own_surprise, mut node) = (String::new(), 0.0, 0);
        let mut next = best(&scores[..vocab]);
        while next != EOS && nodes[node].2 < longest {
            own_surprise += cost(node, next);
            own.push(self.characters[next as usize]);
            match child.get(&(node, next)) {
                Some(&c) => {
                    node = c;
                    next = best(&scores[c * vocab..][..vocab]);
                }
                None => {
                    let mut alone = past.only(&line[node], self.width);
                    let mut place = nodes[node].2 + 1;
                    let mut token = next;
                    loop {
                        let state =
                            self.write(reading, &[token], &[place], &mut alone, |_| 0..place + 1);
                        let mut row = self.chars.apply(&state, &[]);
                        only_writable(&mut row);
                        let total = log_sum_exp(&row);
                        token = best(&row);
                        own_surprise += total - row[token as usize];
                        if token == EOS || place >= longest {
                            break;
                        }
                        own.push(self.characters[token as usize]);
                        place += 1;
                    }
                    return Choice {
                        own,
                        own_surprise,
                        surprise,
                    };
                }
            }
        }
        own_surprise += cost(node, EOS);
        Choice {
            own,
            own_surprise,
            surprise,
        }
    }

    /// Reads `tokens` at `places` after what `past` holds, and adds their keys and values to
    /// it: token `t` sees the tokens `seen(t)` of `past`, itself included. Returns the
    /// decoder's last state for each, normalised.
    fn write<I: Iterator<Item = usize> + Clone>(
        &self,
        reading: &Reading,
        tokens: &[u32],
        places: &[usize],
        past: &mut Past,
        seen: impl Fn(usize) -> I,
    ) -> Vec<f32> {
        let w = self.width;
        let mut x = vec![0.0; tokens.len() * w];
        for ((&id, &place), out) in tokens.iter().zip(places).zip(x.chunks_exact_mut(w)) {
            self.embed(id, out);
            let place = place.min(self.places - 1);
            add_scaled(out, 1.0, &self.text_place[place * w..][..w]);
        }
        for (i, layer) in self.decoder.iter().enumerate() {
            let a = &layer.attn;
            let h = rms_norm(&x, &layer.attn_norm);
            let q = self.per_head(a.q.apply(&h, &[]), &a.q_norm, Some(places));
            past.keys[i].extend(self.per_head(a.k.apply(&h, &[]), &a.k_norm, Some(places)));
            past.values[i].extend(a.v.apply(&h, &[]));
            let mixed = self.mix(&q, &past.keys[i], &past.values[i], &seen);
            add_scaled(&mut x, 1.0, &a.out.apply(&mixed, &[]));
            self.cross_attend(i, layer, reading, &mut x);
            self.feed_forward(layer, &mut x);
        }
        rms_norm(&x, &self.norm)
    }

    fn embed(&self, id: u32, out: &mut [f32]) {
        let id = id as usize;
        widen(self.chars.row(id), self.chars.scale[id], out);
    }

    fn attend_to_itself(
        &self,
        layer: &Layer,
        x: &mut [f32],
        places: &[usize],
        seen: impl Fn(usize) -> Range<usize>,
    ) {
        let a = &layer.attn;
        let h = rms_norm(x, &layer.attn_norm);
        let q = self.per_head(a.q.apply(&h, &[]), &a.q_norm, Some(places));
        let k = self.per_head(a.k.apply(&h, &[]), &a.k_norm, Some(places));
        let v = a.v.apply(&h, &[]);
        let mixed = self.mix(&q, &k, &v, &seen);
        add_scaled(x, 1.0, &a.out.apply(&mixed, &[]));
    }

    fn cross_attend(&self, i: usize, layer: &Layer, reading: &Reading, x: &mut [f32]) {
        let (norm, a) = layer.cross.as_ref().expect("decoder layers look back");
        let q = self.per_head(a.q.apply(&rms_norm(x, norm), &[]), &a.q_norm, None);
        let mixed = self.mix(&q, &reading.keys[i], &reading.values[i], &|_| {
            0..reading.len
        });
        add_scaled(x, 1.0, &a.out.apply(&mixed, &[]));
    }

    fn feed_forward(&self, layer: &Layer, x: &mut [f32]) {
        let h = rms_norm(x, &layer.ff_norm);
        let mut gate = layer.gate.apply(&h, &[]);
        let up = layer.up.apply(&h, &[]);
        gate.iter_mut()
            .zip(&up)
            .for_each(|(g, u)| *g = *g / (1.0 + exp(-*g)) * u);
        add_scaled(x, 1.0, &layer.down.apply(&gate, &[]));
    }

    /// QK-norm per head, then RoPE when `places` is given.
    fn per_head(&self, mut x: Vec<f32>, gain: &[f32], places: Option<&[usize]>) -> Vec<f32> {
        let size = self.width / self.heads;
        let half = size / 2;
        for (t, v) in x.chunks_exact_mut(self.width).enumerate() {
            for head in v.chunks_exact_mut(size) {
                normalise(head, gain);
                let Some(places) = places else { continue };
                let p = places[t].min(self.rotary - 1);
                let (cos, sin) = (&self.cos[p * half..][..half], &self.sin[p * half..][..half]);
                let (a, b) = head.split_at_mut(half);
                for i in 0..half {
                    let (x, y) = (a[i], b[i]);
                    a[i] = x * cos[i] - y * sin[i];
                    b[i] = x * sin[i] + y * cos[i];
                }
            }
        }
        x
    }

    /// Softmax attention of each query over the keys it sees, per head.
    fn mix<I: Iterator<Item = usize> + Clone>(
        &self,
        queries: &[f32],
        keys: &[f32],
        values: &[f32],
        seen: &impl Fn(usize) -> I,
    ) -> Vec<f32> {
        let (w, size) = (self.width, self.width / self.heads);
        let root = (size as f32).sqrt();
        let mut out = vec![0.0; queries.len()];
        let mut focus = Vec::new();
        for (t, (query, o)) in queries
            .chunks_exact(w)
            .zip(out.chunks_exact_mut(w))
            .enumerate()
        {
            let range = seen(t);
            for h in 0..self.heads {
                let part = h * size..(h + 1) * size;
                focus.clear();
                focus.extend(
                    range
                        .clone()
                        .map(|s| dot(&query[part.clone()], &keys[s * w..][part.clone()]) / root),
                );
                softmax(&mut focus);
                for (s, &f) in range.clone().zip(&focus) {
                    add_scaled(&mut o[part.clone()], f, &values[s * w..][part.clone()]);
                }
            }
        }
        out
    }
}

fn best(scores: &[f32]) -> u32 {
    (0..scores.len())
        .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
        .unwrap_or(EOS as usize) as u32
}

fn only_writable(scores: &mut [f32]) {
    for (id, s) in scores.iter_mut().enumerate().take(SPECIALS) {
        if id != EOS as usize {
            *s = f32::NEG_INFINITY;
        }
    }
}

fn normalise(v: &mut [f32], gain: &[f32]) {
    let inv = 1.0 / (dot(v, v) / v.len() as f32 + EPS).sqrt();
    v.iter_mut().zip(gain).for_each(|(x, g)| *x *= inv * g);
}

fn rms_norm(x: &[f32], gain: &[f32]) -> Vec<f32> {
    let mut out = x.to_vec();
    out.chunks_exact_mut(gain.len())
        .for_each(|v| normalise(v, gain));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model file with made-up weights, for tests.
    fn tiny(chars: &str) -> Vec<u8> {
        let (width, hidden, places, rotary) = (8usize, 16usize, 6usize, 32usize);
        let vocab = SPECIALS + chars.chars().count();
        let mut b = MAGIC.to_vec();
        for n in [vocab, width, 2, 1, 1, hidden, places, rotary] {
            b.extend((n as u32).to_le_bytes());
        }
        let about = br#"{"name":"tiny"}"#;
        b.extend((about.len() as u32).to_le_bytes());
        b.extend(about);
        for _ in 0..SPECIALS {
            b.extend(0u32.to_le_bytes());
        }
        for c in chars.chars() {
            let s = c.to_string();
            b.extend((s.len() as u32).to_le_bytes());
            b.extend(s.as_bytes());
        }
        let mut seed = 1u32;
        let mut matrix = |rows: usize, cols: usize| {
            let mut m = Vec::new();
            for _ in 0..rows {
                m.extend(0.01f32.to_le_bytes());
            }
            for _ in 0..rows * cols {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                m.push((seed >> 16) as u8 % 255);
            }
            m
        };
        let ones = |n: usize| {
            (0..n)
                .flat_map(|_| 1.0f32.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let attention = |b: &mut Vec<u8>, matrix: &mut dyn FnMut(usize, usize) -> Vec<u8>| {
            for _ in 0..4 {
                b.extend(matrix(width, width));
            }
            b.extend(ones(width / 2));
            b.extend(ones(width / 2));
        };
        b.extend(matrix(vocab, width));
        b.extend(ones(places * width));
        b.extend(ones(places * width));
        for cross in [false, true] {
            b.extend(ones(width));
            attention(&mut b, &mut matrix);
            if cross {
                b.extend(ones(width));
                attention(&mut b, &mut matrix);
            }
            b.extend(ones(width));
            b.extend(matrix(hidden, width));
            b.extend(matrix(hidden, width));
            b.extend(matrix(width, hidden));
            if !cross {
                b.extend(ones(width));
            }
        }
        b.extend(ones(width));
        b
    }

    #[test]
    fn reads_its_file_and_rejects_others() {
        let good = tiny("あい亜");
        let m = Kanaformer::parse(&good).unwrap();
        assert_eq!(m.about(), r#"{"name":"tiny"}"#);
        assert_eq!(m.token('亜'), 9);
        assert_eq!(m.token('鱠'), UNK);
        assert!(Kanaformer::parse(&good[..good.len() - 1]).is_none());
        assert!(Kanaformer::parse(&[&good[..], &[0]].concat()).is_none());
        assert!(Kanaformer::parse(b"KANAFM99").is_none());
    }

    #[test]
    fn converts_and_scores_without_panicking() {
        let m = Kanaformer::parse(&tiny("あい亜")).unwrap();
        assert!(m.read("", "").is_none());
        assert!(m.read("", &"あ".repeat(MAX_KANA + 1)).is_none());
        let r = m.read("前の文\n", &"あい".repeat(10)).unwrap();
        // Longer than the model's places: they share the last one.
        assert!(m.convert(&r).chars().count() <= r.longest(m.places));
        let s = m.surprise(&r, &["亜", "亜鱠", "", &"あ".repeat(40)]);
        assert_eq!(s.len(), 4);
        assert!(s.iter().all(|x| x.is_finite() && *x > 0.0));
        assert!(s[1] > s[0] + UNKNOWN_SURPRISE - 1.0);
        assert!(m.surprise(&r, &[]).is_empty());
    }

    #[test]
    fn scoring_texts_together_is_scoring_them_apart() {
        let m = Kanaformer::parse(&tiny("あい亜")).unwrap();
        let r = m.read("", "あい").unwrap();
        let together = m.surprise(&r, &["亜い", "あ", "亜亜亜"]);
        for (i, t) in ["亜い", "あ", "亜亜亜"].iter().enumerate() {
            assert!((m.surprise(&r, &[t])[0] - together[i]).abs() < 1e-4);
        }
    }
}
