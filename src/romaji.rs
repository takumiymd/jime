use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomajiOutput {
    pub converted: String,
    pub pending: String,
}

pub const TECH_TERMS: &[(&str, &str, &str)] = &[
    ("postgresql", "ぽすとぐれすきゅーえる", "PostgreSQL"),
    ("typescript", "たいぷすくりぷと", "TypeScript"),
    ("javascript", "じゃばすくりぷと", "JavaScript"),
    ("kubernetes", "くーばねてぃす", "Kubernetes"),
    ("archlinux", "あーちりなっくす", "Arch Linux"),
    ("alacritty", "あらくりてぃ", "Alacritty"),
    ("bluetooth", "ぶるーとぅーす", "Bluetooth"),
    ("hyprland", "はいぷらんど", "Hyprland"),
    ("pipewire", "ぱいぷわいやー", "PipeWire"),
    ("chromium", "くろみうむ", "Chromium"),
    ("tailwind", "ているうぃんど", "Tailwind"),
    ("wayland", "うぇいらんど", "Wayland"),
    ("systemd", "しすてむでぃー", "systemd"),
    ("firefox", "ふぁいあふぉっくす", "Firefox"),
    ("wezterm", "うぇずたーむ", "WezTerm"),
    ("graphql", "ぐらふきゅーえる", "GraphQL"),
    ("neovim", "ねおびむ", "Neovim"),
    ("github", "ぎっとはぶ", "GitHub"),
    ("gitlab", "ぎっとらぶ", "GitLab"),
    ("docker", "どっかー", "Docker"),
    ("waybar", "うぇいばー", "Waybar"),
    ("pacman", "ぱっくまん", "pacman"),
    ("vscode", "ぶいえすこーど", "VSCode"),
    ("ubuntu", "うぶんつ", "Ubuntu"),
    ("debian", "でびあん", "Debian"),
    ("fedora", "ふぇどら", "Fedora"),
    ("python", "ぱいそん", "Python"),
    ("golang", "ごーらんぐ", "Go"),
    ("claude", "くろーど", "Claude"),
    ("openai", "おーぷんえーあい", "OpenAI"),
    ("gemini", "じぇみに", "Gemini"),
    ("chrome", "くろーむ", "Chrome"),
    ("sqlite", "えすきゅーらいと", "SQLite"),
    ("nextjs", "ねくすとじぇいえす", "Next.js"),
    ("nodejs", "のーどじぇいえす", "Node.js"),
    ("fcitx", "ふぁいてぃっくす", "Fcitx"),
    ("linux", "りなっくす", "Linux"),
    ("macos", "まっくおーえす", "macOS"),
    ("nixos", "にっくすおーえす", "NixOS"),
    ("react", "りあくと", "React"),
    ("cargo", "かーご", "Cargo"),
    ("rust", "らすと", "Rust"),
    ("nvim", "えぬびむ", "nvim"),
    ("tmux", "てぃーまっくす", "tmux"),
    ("json", "じぇいそん", "JSON"),
    ("toml", "とむる", "TOML"),
    ("yaml", "やむる", "YAML"),
    ("html", "えいちてぃーえむえる", "HTML"),
    ("http", "えいちてぃーてぃーぴー", "HTTP"),
    ("wifi", "わいふぁい", "Wi-Fi"),
];

const ROMAJI_TABLE: &[(&str, &str)] = &[
    ("ltsu", "っ"),
    ("xtsu", "っ"),
    ("kya", "きゃ"),
    ("kyi", "きぃ"),
    ("kyu", "きゅ"),
    ("kye", "きぇ"),
    ("kyo", "きょ"),
    ("gya", "ぎゃ"),
    ("gyi", "ぎぃ"),
    ("gyu", "ぎゅ"),
    ("gye", "ぎぇ"),
    ("gyo", "ぎょ"),
    ("sha", "しゃ"),
    ("shi", "し"),
    ("shu", "しゅ"),
    ("she", "しぇ"),
    ("sho", "しょ"),
    ("sya", "しゃ"),
    ("syi", "しぃ"),
    ("syu", "しゅ"),
    ("sye", "しぇ"),
    ("syo", "しょ"),
    ("jya", "じゃ"),
    ("jyi", "じぃ"),
    ("jyu", "じゅ"),
    ("jye", "じぇ"),
    ("jyo", "じょ"),
    ("zya", "じゃ"),
    ("zyi", "じぃ"),
    ("zyu", "じゅ"),
    ("zye", "じぇ"),
    ("zyo", "じょ"),
    ("cha", "ちゃ"),
    ("chi", "ち"),
    ("chu", "ちゅ"),
    ("che", "ちぇ"),
    ("cho", "ちょ"),
    ("tya", "ちゃ"),
    ("tyi", "ちぃ"),
    ("tyu", "ちゅ"),
    ("tye", "ちぇ"),
    ("tyo", "ちょ"),
    ("cya", "ちゃ"),
    ("cyi", "ちぃ"),
    ("cyu", "ちゅ"),
    ("cye", "ちぇ"),
    ("cyo", "ちょ"),
    ("dya", "ぢゃ"),
    ("dyi", "ぢぃ"),
    ("dyu", "ぢゅ"),
    ("dye", "ぢぇ"),
    ("dyo", "ぢょ"),
    ("tsu", "つ"),
    ("tsa", "つぁ"),
    ("tsi", "つぃ"),
    ("tse", "つぇ"),
    ("tso", "つぉ"),
    ("tha", "てゃ"),
    ("thi", "てぃ"),
    ("thu", "てゅ"),
    ("the", "てぇ"),
    ("tho", "てょ"),
    ("dha", "でゃ"),
    ("dhi", "でぃ"),
    ("dhu", "でゅ"),
    ("dhe", "でぇ"),
    ("dho", "でょ"),
    ("twu", "とぅ"),
    ("dwu", "どぅ"),
    ("nya", "にゃ"),
    ("nyi", "にぃ"),
    ("nyu", "にゅ"),
    ("nye", "にぇ"),
    ("nyo", "にょ"),
    ("hya", "ひゃ"),
    ("hyi", "ひぃ"),
    ("hyu", "ひゅ"),
    ("hye", "ひぇ"),
    ("hyo", "ひょ"),
    ("bya", "びゃ"),
    ("byi", "びぃ"),
    ("byu", "びゅ"),
    ("bye", "びぇ"),
    ("byo", "びょ"),
    ("pya", "ぴゃ"),
    ("pyi", "ぴぃ"),
    ("pyu", "ぴゅ"),
    ("pye", "ぴぇ"),
    ("pyo", "ぴょ"),
    ("fya", "ふゃ"),
    ("fyu", "ふゅ"),
    ("fyo", "ふょ"),
    ("mya", "みゃ"),
    ("myi", "みぃ"),
    ("myu", "みゅ"),
    ("mye", "みぇ"),
    ("myo", "みょ"),
    ("rya", "りゃ"),
    ("ryi", "りぃ"),
    ("ryu", "りゅ"),
    ("rye", "りぇ"),
    ("ryo", "りょ"),
    ("kwa", "くぁ"),
    ("kwi", "くぃ"),
    ("kwe", "くぇ"),
    ("kwo", "くぉ"),
    ("gwa", "ぐぁ"),
    ("wha", "うぁ"),
    ("whi", "うぃ"),
    ("whe", "うぇ"),
    ("who", "うぉ"),
    ("vyu", "ゔゅ"),
    ("ltu", "っ"),
    ("xtu", "っ"),
    ("lya", "ゃ"),
    ("xya", "ゃ"),
    ("lyu", "ゅ"),
    ("xyu", "ゅ"),
    ("lyo", "ょ"),
    ("xyo", "ょ"),
    ("lwa", "ゎ"),
    ("xwa", "ゎ"),
    ("lka", "ヵ"),
    ("xka", "ヵ"),
    ("lke", "ヶ"),
    ("xke", "ヶ"),
    ("wyi", "ゐ"),
    ("wye", "ゑ"),
    ("qwa", "くぁ"),
    ("qa", "くぁ"),
    ("qi", "くぃ"),
    ("qu", "く"),
    ("qe", "くぇ"),
    ("qo", "くぉ"),
    ("ca", "か"),
    ("ci", "し"),
    ("cu", "く"),
    ("ce", "せ"),
    ("co", "こ"),
    ("zh", "←"),
    ("zj", "↓"),
    ("zk", "↑"),
    ("zl", "→"),
    ("z-", "〜"),
    ("z.", "…"),
    ("z,", "‥"),
    ("z/", "・"),
    ("z[", "『"),
    ("z]", "』"),
    ("ka", "か"),
    ("ki", "き"),
    ("ku", "く"),
    ("ke", "け"),
    ("ko", "こ"),
    ("ga", "が"),
    ("gi", "ぎ"),
    ("gu", "ぐ"),
    ("ge", "げ"),
    ("go", "ご"),
    ("sa", "さ"),
    ("si", "し"),
    ("su", "す"),
    ("se", "せ"),
    ("so", "そ"),
    ("za", "ざ"),
    ("zi", "じ"),
    ("zu", "ず"),
    ("ze", "ぜ"),
    ("zo", "ぞ"),
    ("ja", "じゃ"),
    ("ji", "じ"),
    ("ju", "じゅ"),
    ("je", "じぇ"),
    ("jo", "じょ"),
    ("ta", "た"),
    ("ti", "ち"),
    ("tu", "つ"),
    ("te", "て"),
    ("to", "と"),
    ("da", "だ"),
    ("di", "ぢ"),
    ("du", "づ"),
    ("de", "で"),
    ("do", "ど"),
    ("na", "な"),
    ("ni", "に"),
    ("nu", "ぬ"),
    ("ne", "ね"),
    ("no", "の"),
    ("ha", "は"),
    ("hi", "ひ"),
    ("fu", "ふ"),
    ("hu", "ふ"),
    ("he", "へ"),
    ("ho", "ほ"),
    ("ba", "ば"),
    ("bi", "び"),
    ("bu", "ぶ"),
    ("be", "べ"),
    ("bo", "ぼ"),
    ("pa", "ぱ"),
    ("pi", "ぴ"),
    ("pu", "ぷ"),
    ("pe", "ぺ"),
    ("po", "ぽ"),
    ("fa", "ふぁ"),
    ("fi", "ふぃ"),
    ("fe", "ふぇ"),
    ("fo", "ふぉ"),
    ("va", "ゔぁ"),
    ("vi", "ゔぃ"),
    ("vu", "ゔ"),
    ("ve", "ゔぇ"),
    ("vo", "ゔぉ"),
    ("ma", "ま"),
    ("mi", "み"),
    ("mu", "む"),
    ("me", "め"),
    ("mo", "も"),
    ("ya", "や"),
    ("yi", "い"),
    ("yu", "ゆ"),
    ("ye", "いぇ"),
    ("yo", "よ"),
    ("ra", "ら"),
    ("ri", "り"),
    ("ru", "る"),
    ("re", "れ"),
    ("ro", "ろ"),
    ("wa", "わ"),
    ("wi", "うぃ"),
    ("wu", "う"),
    ("we", "うぇ"),
    ("wo", "を"),
    ("nn", "ん"),
    ("n'", "ん"),
    ("xn", "ん"),
    ("la", "ぁ"),
    ("xa", "ぁ"),
    ("li", "ぃ"),
    ("xi", "ぃ"),
    ("lu", "ぅ"),
    ("xu", "ぅ"),
    ("le", "ぇ"),
    ("xe", "ぇ"),
    ("lo", "ぉ"),
    ("xo", "ぉ"),
    ("a", "あ"),
    ("i", "い"),
    ("u", "う"),
    ("e", "え"),
    ("o", "お"),
    ("-", "ー"),
    (",", "、"),
    (".", "。"),
    ("[", "「"),
    ("]", "」"),
    ("/", "／"),
    ("?", "？"),
    ("!", "！"),
];

pub fn tech_term_surface(reading: &str) -> Option<&'static str> {
    static BY_READING: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    BY_READING
        .get_or_init(|| TECH_TERMS.iter().map(|&(_, r, s)| (r, s)).collect())
        .get(reading)
        .copied()
}

/// Returns the tech term whose English spelling starts at byte `i` of `lower`,
/// which must be lowercase ASCII.
fn tech_term_at(
    lower: &str,
    i: usize,
) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let bytes = lower.as_bytes();
    TECH_TERMS.iter().find(|&&(term, _, _)| {
        let end = i + term.len();
        if end > bytes.len() || &lower[i..end] != term {
            return false;
        }
        let next_is_vowel =
            end < bytes.len() && matches!(bytes[end], b'a' | b'i' | b'u' | b'e' | b'o');
        !next_is_vowel
            || !term.ends_with([
                'k', 's', 't', 'n', 'h', 'm', 'r', 'w', 'g', 'z', 'd', 'b', 'p',
            ])
    })
}

enum Piece {
    /// A tech term spelled out in English; holds its kana reading.
    Term(&'static str),
    Other(u8),
}

/// Splits ASCII `input` left to right into English-spelled tech terms and other bytes.
fn scan_tech_terms(input: &str) -> impl Iterator<Item = Piece> + '_ {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        if i >= bytes.len() {
            return None;
        }
        if let Some(&(term, reading, _)) = tech_term_at(&lower, i) {
            i += term.len();
            Some(Piece::Term(reading))
        } else {
            i += 1;
            Some(Piece::Other(bytes[i - 1]))
        }
    })
}

pub fn preprocess_embedded_terms(input: &str) -> String {
    if !input.is_ascii() {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len() * 2);
    for piece in scan_tech_terms(input) {
        match piece {
            Piece::Term(reading) => out.push_str(reading),
            Piece::Other(b) => out.push(b as char),
        }
    }
    out
}

/// Readings of the tech terms the user typed with their English spelling
/// (e.g. "rust", not "rasuto"). Only these get the English surface as first choice.
pub fn typed_tech_readings(raw_romaji: &str) -> HashSet<&'static str> {
    if !raw_romaji.is_ascii() {
        return HashSet::new();
    }
    scan_tech_terms(raw_romaji)
        .filter_map(|piece| match piece {
            Piece::Term(reading) => Some(reading),
            Piece::Other(_) => None,
        })
        .collect()
}

fn is_romaji_prefix(s: &str) -> bool {
    if s == "n" {
        return true;
    }
    for &(k, _) in ROMAJI_TABLE {
        if k.starts_with(s) && k.len() > s.len() {
            return true;
        }
    }
    false
}

fn lookup_exact(s: &str) -> Option<&'static str> {
    for &(k, v) in ROMAJI_TABLE {
        if k == s {
            return Some(v);
        }
    }
    None
}

fn is_consonant_for_sokuon(ch: char) -> bool {
    matches!(
        ch,
        'k' | 's'
            | 't'
            | 'p'
            | 'c'
            | 'g'
            | 'z'
            | 'j'
            | 'd'
            | 'b'
            | 'f'
            | 'h'
            | 'm'
            | 'r'
            | 'v'
            | 'w'
            | 'y'
    )
}

/// Turns w typed as laughter ("www", like "lol") into full-width ｗ, so it doesn't
/// become っ the way a doubled consonant does. Three or more w count as laughter;
/// two count once nothing can follow them (end of final input, or before a
/// non-letter). A run followed by a vowel or y is ordinary romaji: "wwa" is っわ.
fn laughter_ws(input: &str, input_is_final: bool) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if !matches!(chars[i], 'w' | 'W') {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let run_end = (i..chars.len())
            .find(|&j| !matches!(chars[j], 'w' | 'W'))
            .unwrap_or(chars.len());
        let run_len = run_end - i;
        let laughter = match chars.get(run_end) {
            Some(next) if next.is_ascii_alphabetic() => {
                run_len >= 3
                    && !matches!(next.to_ascii_lowercase(), 'a' | 'i' | 'u' | 'e' | 'o' | 'y')
            }
            Some(_) => run_len >= 2,
            None => run_len >= 3 || (run_len == 2 && input_is_final),
        };
        for &c in &chars[i..run_end] {
            out.push(if laughter { 'ｗ' } else { c });
        }
        i = run_end;
    }
    out
}

pub fn romaji_to_hiragana_stream(input: &str, flush_trailing_n: bool) -> RomajiOutput {
    let preprocessed = laughter_ws(&preprocess_embedded_terms(input), flush_trailing_n);
    let mut converted = String::with_capacity(preprocessed.len() * 3);
    let mut buf = String::new();

    for ch in preprocessed.chars() {
        if !ch.is_ascii() {
            if buf == "n" {
                converted.push('ん');
                buf.clear();
            } else if !buf.is_empty() {
                converted.push_str(&buf);
                buf.clear();
            }
            converted.push(ch);
            continue;
        }

        let lower = ch.to_ascii_lowercase();
        buf.push(lower);

        loop {
            if buf.is_empty() {
                break;
            }
            if buf.len() >= 2 && buf.starts_with('n') {
                let second = buf.chars().nth(1).unwrap();
                if second != 'n'
                    && second != '\''
                    && second != 'y'
                    && !matches!(second, 'a' | 'i' | 'u' | 'e' | 'o')
                {
                    converted.push('ん');
                    buf.drain(..1);
                    continue;
                }
            }
            if buf.len() >= 2 {
                let mut chars = buf.chars();
                let c1 = chars.next().unwrap();
                let c2 = chars.next().unwrap();
                if c1 == c2 && is_consonant_for_sokuon(c1) {
                    converted.push('っ');
                    buf.drain(..1);
                    continue;
                }
                if c1 == 't' && c2 == 'c' {
                    converted.push('っ');
                    buf.drain(..1);
                    continue;
                }
            }

            if let Some(kana) = lookup_exact(&buf) {
                converted.push_str(kana);
                buf.clear();
                break;
            }

            if is_romaji_prefix(&buf) {
                break;
            }

            let first = buf.chars().next().unwrap();
            let first_len = first.len_utf8();
            if first == 'n' {
                converted.push('ん');
            } else {
                converted.push(first);
            }
            buf.drain(..first_len);
        }
    }

    if flush_trailing_n && buf == "n" {
        converted.push('ん');
        buf.clear();
    }

    RomajiOutput {
        converted,
        pending: buf,
    }
}

/// Romaji conversion for interactive typing in the IME. Like
/// [`romaji_to_hiragana_stream`], except that everything from the first capital
/// letter onward is kept exactly as typed after Shift+letter:
/// `iPhone` composes as `いPhone`.
pub fn compose_romaji(input: &str, flush_trailing_n: bool) -> RomajiOutput {
    match input.find(|c: char| c.is_ascii_uppercase()) {
        None => romaji_to_hiragana_stream(input, flush_trailing_n),
        Some(idx) => {
            let head = romaji_to_hiragana_stream(&input[..idx], true);
            RomajiOutput {
                converted: format!("{}{}{}", head.converted, head.pending, &input[idx..]),
                pending: String::new(),
            }
        }
    }
}

pub fn romaji_to_hiragana(input: &str) -> String {
    let out = romaji_to_hiragana_stream(input, true);
    if out.pending.is_empty() {
        out.converted
    } else {
        format!("{}{}", out.converted, out.pending)
    }
}

const TYPO_REPAIRS: &[(&str, &str)] = &[
    ("ぜんぜなって", "ぜんぜんあって"),
    ("ぜんぜない", "ぜんぜんない"),
    ("ぜんぜちがう", "ぜんぜんちがう"),
    ("をねがい", "をおねがい"),
    ("きのおいしい", "きのうおいしい"),
    ("ぱすこん", "ぱそこん"),
    ("かれえらいす", "かれーらいす"),
    ("かれえ", "かれー"),
    ("こおひい", "こーひー"),
    ("らあめん", "らーめん"),
    ("けえき", "けーき"),
    ("めえる", "めーる"),
    ("でえた", "でーた"),
    ("ゆーざあ", "ゆーざー"),
    ("さーばあ", "さーばー"),
    ("こんぴゅうた", "こんぴゅーた"),
    ("こおど", "こーど"),
    ("ぎたあ", "ぎたー"),
];

const NASAL_VOWEL_REPAIRS: &[(&str, &str)] = &[
    ("んあ", "んな"),
    ("んい", "んに"),
    ("んう", "んぬ"),
    ("んえ", "んね"),
    ("んお", "んの"),
    ("んや", "んにゃ"),
    ("んゆ", "んにゅ"),
    ("んよ", "んにょ"),
];

/// True when the romaji spells ん as "nn" (nn before a consonant or at the end:
/// "annte", "kenn"). Such a typist means ん + vowel by "nna", so "bannann" is
/// ばんあん, not a typo for ばんなん. "y" doesn't count: "shinnyuu" may be しんにゅう.
pub fn spells_n_as_nn(raw_romaji: &str) -> bool {
    let lower = raw_romaji.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    bytes.windows(2).enumerate().any(|(i, pair)| {
        pair == b"nn"
            && match bytes.get(i + 2) {
                None => true,
                Some(next) => next.is_ascii_alphabetic() && !b"aiueoy".contains(next),
            }
    })
}

/// Readings to try besides `hira`, with their penalty: common typos, and ん+vowel
/// read as ん+な-row ("minna" → みんあ → みんな) unless `nasal_repairs` is off.
pub fn expand_reading_variants(hira: &str, nasal_repairs: bool) -> Vec<(String, i32)> {
    let mut variants = Vec::new();
    variants.push((hira.to_string(), 0));

    let mut repaired = hira.to_string();
    let mut applied_cost = 0;
    for &(bad, good) in TYPO_REPAIRS {
        if repaired.contains(bad) {
            repaired = repaired.replace(bad, good);
            applied_cost += 45;
        }
    }
    if repaired != hira {
        variants.push((repaired.clone(), applied_cost));
    }

    if !nasal_repairs {
        return variants;
    }
    let mut nasal_repaired = repaired;
    let mut nasal_cost = applied_cost;
    for &(bad, good) in NASAL_VOWEL_REPAIRS {
        if nasal_repaired.contains(bad) {
            nasal_repaired = nasal_repaired.replace(bad, good);
            nasal_cost += 20;
        }
    }
    if nasal_repaired != hira && !variants.iter().any(|(v, _)| v == &nasal_repaired) {
        variants.push((nasal_repaired, nasal_cost));
    }

    variants
}
