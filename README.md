# JIME (Japanese Input Method Engine)

**JIME** is a contextual Japanese input method (`fcitx5` engine) and kana-kanji conversion engine for Linux, written in Rust by [Takumi Yamada](https://github.com/takumiymd).

Existing Linux Japanese input methods such as `fcitx5-mozc` rely on a static 2-gram part-of-speech lattice and unigram cost table that break down in two everyday situations:

1. **Single-hiragana to Katakana conversion**: Pressing `Space` on a single hiragana character buries the identical full-width Katakana behind dozens of obscure single-kanji, radicals, small kana (`捨て仮名`), and emojis (`て` → `テ` is rank **#42**, `き` → `キ` is **#39**, `か` → `カ` is **#38**, `こ` → `コ` is **#29**, `い` → `イ` is **#26**), while pressing `Tab` hijacks single-character input with multi-word history completions.
2. **Long-sentence conversion across particles**: Because a bigram lattice only scores adjacent tokens, case particles (`が`, `を`, `に`, `で`, `から`, `の`) sever the semantic link between a noun and its governing verb or adjective (`雨が触っているので` *"rain is touching"* instead of `雨が降っているので` *"rain is falling"*, `橋を恥から歩く` *"from shame"* instead of `橋を端から歩く` *"from the edge"*, `庭庭庭鶏がいる` instead of `庭には二羽鶏がいる`).

JIME replaces both behaviors with a **Single-Mora Katakana Priority Engine** and a **Hybrid Skip-Bigram Collocation Lattice + Contextual Sentence Reranker** that converts multi-clause sentences in a few milliseconds.

Since 0.9, JIME also runs **[Kanaformer](https://github.com/takumiymd/kanaformer)**, a neural kana-kanji model trained from scratch for JIME. It reads the kana you typed and the text before the cursor, ranks the dictionary's best sentences and proposes its own, on the CPU in about 20 ms, offline. On held-out sentences it raises the share with every word right from 91.6% to 94.0%, and on the everyday messages its settings were chosen on, from 85.7% to 95.2% ([General accuracy](#4-general-accuracy)). The model is a separate 27 MB file: without it, JIME converts with its dictionary alone, as before.

---

## Target cases: JIME vs. Mozc (`3.34.6239.2`)

These tables are JIME's regression suite: the cases it was built to handle. JIME's collocation tables, typo repairs, and sentence-reranker rules were written with these sentences in mind, so a perfect score shows that JIME covers its target cases. It is not a measure of general conversion accuracy.

- **Mozc results** were recorded by hand in fcitx5-mozc 3.34.6239.2 and are stored as fixed strings in [`src/benchmark.rs`](src/benchmark.rs). The benchmark command re-runs only the JIME side.
- **Inputs are typed the same way in both engines.** Some type the particle は as `wa` (for example `niwaniwa…`), which JIME reads as は and Mozc reads literally as わ.
- **Timing:** about 0.3–0.8 ms per sentence on an AMD Ryzen AI 9 HX 370 on its balanced power profile (more on a power-saving one), after a one-time dictionary load of about 0.25 s. With Kanaformer, about 20 ms.
- **The tables show the dictionary and lattice alone** (`JIME_KANAFORMER= jime benchmark`, 25 / 25). With Kanaformer installed, 22 of the 25 match: it writes 鍵を**かけて** (another accepted spelling), 庭には**ニワニワ鳥**がいる, and 揺れたが**地震**がある. See [Known Limitations](#known-limitations).

Run the JIME side, with per-case timings for your machine:

```sh
cargo run --release -- benchmark
```

### 1. Single-Hiragana → Identical Katakana Rank on `Space`

| Input | Hiragana | Target Katakana | JIME Rank | Mozc Rank | What Mozc Ranks Ahead of Target Katakana |
| :--- | :---: | :---: | :---: | :---: | :--- |
| `te` | て | **テ** | **#1** | #42 | `手`, `扌` (radical), symbols, obscure kanji |
| `ki` | き | **キ** | **#1** | #39 | `気`, `木`, `来`, `器`, `黄`, `黃`, 30+ single kanji |
| `ka` | か | **カ** | **#1** | #38 | `化`, `可`, `火`, `香`, `家`, small `ヵ`, `（火）`, 30+ kanji |
| `ko` | こ | **コ** | **#1** | #29 | `子`, `娘`, `個`, `小`, `仔`, `呼`, `児`, 20+ kanji |
| `i` | い | **イ** | **#1** | #26 | `胃`, `位`, `意`, `衣`, `井`, `伊`, `医`, 18+ kanji |
| `hi` | ひ | **ヒ** | **#1** | #24 | `日`, `非`, `被`, `火`, `匕` (radical), symbols |
| `fu` | ふ | **フ** | **#1** | #23 | `負`, `符`, `譜`, `府`, `歩`, `附`, `斑`, `麩` |
| `to` | と | **ト** | **#1** | #22 | `都`, `戸`, `斗`, `途`, `賭`, `徒` |
| `ha` | は | **ハ** | **#1** | #22 | `葉`, `歯`, `刃`, `羽`, `齒`, symbols |
| `ku` | く | **ク** | **#1** | #21 | `区`, `句`, `苦`, `九`, `具`, `躯`, `軀` |
| `ni` | に | **ニ** | **#1** | #21 | `二`, `似`, `荷`, `弐`, `２`, `2` |
| `e` | え | **エ** | **#1** | #17 | `絵`, `得`, `柄`, `画`, small `ぇ`, archaic `ゑ`, small `ェ` |
| `u` | う | **ウ** | **#1** | #16 | `兎`, `鵜`, `卯`, `甕`, small `ぅ`, small `ゥ` |
| `shi` | し | **シ** | **#1** | #15 | `子`, `死`, `氏`, `歯`, `市`, symbols |
| `wa` | わ | **ワ** | **#1** | #15 | `和`, `輪`, `話`, `環`, small `ゎ`, small `ヮ` |
| **All 45 Morae** | `あ`–`ん` | `ア`–`ン` | **45 / 45 at #1 (100%)** | **2 / 45 at #1 (4.4%)** | — |

### 2. Multi-Clause & Contextual Sentence Conversion (25 / 25 target cases match)

| Category | Romaji Input | Mozc Output | JIME Output |
| :--- | :--- | :--- | :--- |
| **Cross-Particle Weather** | `kyouhaamegafutteirunodekasawomotteittahougaiitoomoimasu` | 今日は**雨が触っているので**傘を持っていったほうがいいと思います | **今日は雨が降っているので傘を持っていったほうがいいと思います** |
| **Inline Linux / Tech Terms** | `watashihalinuxdenihongowoututamenoatarashiisofutowotsukutteimasu` | 私は**ぃぬx**で日本語を打つための新しいソフトを作っています | **私はLinuxで日本語を打つための新しいソフトを作っています** |
| **Fast Typing Nasal `n`** | `bunshouganagakunarutohenkangazenzenatteinaikotogaooi` | 文章が長くなると変換が**ゼンゼなっていない**ことが多い | **文章が長くなると変換が全然合っていないことが多い** |
| **Particle & Counter** | `niwaniwaniwaniwatorigairu` | **庭庭庭**鶏がいる | **庭には二羽鶏がいる** |
| **Polite Business Clause** | `konoankennitsuitekakuninshitaikotogaarimasunodegorenrakuwonegaiitashimasu` | この案件について確認したいことがありますので**ご連絡を願いいたします** | **この案件について確認したいことがありますのでご連絡をお願い致します** |
| **Noun–Verb Collocation** | `hashiwohajikaraaruku` | 橋を**恥**から歩く | **橋を端から歩く** |
| **Typo & Subsidiary Verb** | `atarashiipasukonwokattanodesugasetsuzokugaumakuikimasen` | 新しい**パスコン**を買ったのですが接続が**うまく行きません** | **新しいパソコンを買ったのですが接続がうまくいきません** |
| **Long-Vowel Loanword** | `kinooishiiresutorandekareeraisuwotabemashita` | **木の**美味しいレストランで**かれえライス**を食べました | **昨日美味しいレストランでカレーライスを食べました** |
| **Homophone Quartet** | `kishanokishagakishadekishashita` | **記者の**記者が汽車で帰社した | **貴社の記者が汽車で帰社した** |
| **Classical Ambiguity** | `sumomomomomomomomonouchi` | **李**もももももものうち | **すもももももももものうち** |
| **Object–Verb Homophone** | `kouendekireinashashinwotoru` | 公園で綺麗な写真を**取る** | **公園で綺麗な写真を撮る** |
| **Subject–Verb Homophone** | `konokusurigayokukiku` | この薬がよく**聞く** | **この薬がよく効く** |
| **Parallel Clause Verbs** | `atarashiikeikakuwotateteiewotateru` | 新しい計画を立てて家を**立てる** | **新しい計画を立てて家を建てる** |

### 3. Beyond the target cases

A few everyday sentences outside the suite that JIME converts correctly:

| Romaji Input | JIME Output |
| :--- | :--- |
| `kyouhaiitenkidesune` | 今日はいい天気ですね |
| `yukigafutteirunodekasawomotteiku` | 雪が降っているので傘を持っていく |
| `konoshoruinitsuitekakuninshitaikotogaarimasu` | この書類について確認したいことがあります |
| `densyanonorikaewoosietekudasai` | 電車の乗り換えを教えてください |

JIME still gets some everyday sentences wrong; see [Known Limitations](#known-limitations).

### 4. General accuracy

The target cases above show coverage, not general accuracy. For that, JIME is scored on
1,000 held-out Japanese sentences from [Tatoeba](https://tatoeba.org) that no rule, learned
correction or model setting was tuned on (`eval/tatoeba_test.tsv`), scored once for this
release:

| Measure | Dictionary alone | With Kanaformer |
| :--- | :---: | :---: |
| Sentences with every word right | 91.6% | **94.0%** |
| Sentences character-for-character identical | **66.7%** | 62.7% |
| Time per sentence | 0.6 ms | 21 ms |

"Every word right" also counts a valid spelling other than the original's (何時頃 for
何時ごろ, 致します for いたします). Kanaformer learned from web text, so it more often picks
the other valid spelling (1日 for 一日, なんか for 何か): more sentences are right, and fewer
are identical. JIME 0.2.0 scored 90.6% and 65.7%.

On 628 everyday chat and work messages (`eval/everyday_test.tsv`), the gain is larger:
85.7% of messages with every word right with the dictionary alone, 95.2% with Kanaformer.
Its ranking weights were chosen on a copy of these messages (with readings as people type
them), so this is not a held-out score. See [`eval/README.md`](eval/README.md) for how the
sets are made and scored.

---

## Architecture

JIME is structured as a zero-GC Rust library (`libjime.a` / `libjime.so`), a standalone CLI/daemon binary (`jime`), and a native C++20 `fcitx5` addon (`libfcitx5_jime.so`):

1. **Romaji & Mixed-Script Preprocessor ([`src/romaji.rs`](src/romaji.rs))**:
   - Full Hepburn, Kunrei-shiki, and Nihon-shiki syllable tables plus extended loanword morae (`fa`/`fi`/`fe`/`fo`, `va`/`vi`/`vu`/`ve`/`vo`, `ti`/`di`, `wi`/`we`/`wo`).
   - Preserves inline technical terms (`Linux`, `Wayland`, `Hyprland`, `Neovim`, `GitHub`, `Docker`, `Rust`, `PostgreSQL`, `TypeScript`, etc.) inside romaji streams instead of corrupting `li` into small `ぃ`. The English form is preferred only when you type the English spelling: `rust` gives `Rust`, while `rasuto` still gives `ラスト`.
   - Expands ambiguous single-`n` boundaries (`zenzenatteinai` → `ぜんぜんあっていない`), particle elisions (`wonegai` → `をお願い`), and long-vowel loanwords (`kareeraisu` → `カレーライス`).
2. **Single-Mora & Katakana Priority Engine ([`src/kana.rs`](src/kana.rs))**:
   - Guarantees that pressing `Space` on any single hiragana mora (`あ`–`ん`, `が`–`ぽ`, `きゃ`–`ぴょ`) places the **identical full-width Katakana at Rank #1**, followed by the Hiragana at Rank #2, and strictly curated everyday Jōyō Kanji at Rank #3+.
   - Blocks multi-word history completions from hijacking single-character input.
3. **Skip-Bigram Particle-Collocation Lattice ([`src/converter.rs`](src/converter.rs), [`src/collocation.rs`](src/collocation.rs), [`src/grammar.rs`](src/grammar.rs))**:
   - Dynamic programming beam states carry `(last_content_noun, last_case_particle)` across particles and adverbs, scoring long-range `(Noun, Particle, Predicate)` collocations (`雨 + が + 降る`, `橋 + を + 端 + から + 歩く`, `写真 + を + 撮る`, `薬 + が + 効く`, `計画 + を + 立てる`, `家 + を + 建てる`).
   - Enforces standard Japanese orthography for subsidiary verbs after `-te` forms (`持っていった`, `やってみた`), idioms such as `うまくいきません`, and formal nouns (`こと`, `ため`, `ほう`, `うち`).
4. **Learned Cost Corrections ([`src/learned.rs`](src/learned.rs), [`src/train.rs`](src/train.rs), [`data/learned_costs.tsv`](data/learned_costs.tsv))**:
   - On top of the hand-written costs, JIME applies corrections learned from about 230,000 example sentences: per word, per word pair, per `(Noun, Particle, Predicate)` triple, including ones with the particle dropped, as in chat (`写真撮った`), and per pair of content words a few words apart (`ピクルス` … `瓶`). Corrections per part of speech and word-frequency band, and per pair of parts of speech, adjust the hand-written tables themselves.
   - `jime train` relearns them with an averaged structured perceptron: it converts each example and makes the right path cheaper and the best wrong one dearer, until the right one wins by a clear margin. Conversions listed in [`eval/anchors.tsv`](eval/anchors.tsv) are guaranteed to stay right in the lattice (Kanaformer changes 4 of them; see [Known Limitations](#known-limitations)). See [`eval/README.md`](eval/README.md).
5. **Contextual Sentence Reranker ([`src/rerank.rs`](src/rerank.rs))**:
   - Rescores complete sentence candidates with hand-written rules that look across clauses (for example, penalizing `恥` next to `橋`, or `触る` together with `雨`).
   - When Kanaformer isn't installed, optionally adds a score from an external scorer process you run yourself, such as a local language model, over a Unix socket: `$JIME_NEURAL_SOCKET`, or `$XDG_RUNTIME_DIR/jime-neural.sock` if it exists. For the best 5 sentence candidates, JIME writes the sentence as a UTF-8 line, reads back an integer (lower is better) until the scorer closes the connection, and waits at most 15 ms per step. No scorer ships with JIME.

6. **Kanaformer ([`src/kanaformer.rs`](src/kanaformer.rs), [`src/math.rs`](src/math.rs))**:
   - An encoder-decoder Transformer over characters (26.6M parameters, an alphabet of 3,562 characters), trained from scratch on Japanese web text (FineWeb-2), Tatoeba, and sentences written for JIME's own mistakes. The encoder reads up to 64 characters before the cursor and the kana; the decoder writes the text one character at a time.
   - Runs in plain Rust with no dependencies: 8-bit weights with one scale per row (a 27 MB file), AVX2 and FMA when the CPU has them, large products shared between up to four threads. The candidates are decoded together as a tree, since most share their beginning. On the same inputs it writes what the trained PyTorch model writes.
   - The lattice proposes its 8 best sentences; the model scores them and writes its own, which JIME spells with its dictionary's words where it can. Each sentence costs 400 per nat of the model's surprise plus the lattice's cost × (1 + 10 / the reading's length), so short readings lean on the dictionary.
   - Never overruled: words you taught JIME, English terms typed in romaji, and symbols typed by name (`yajirushi` → `→`, `kakkowara` → `（笑）`).
   - Found at `$JIME_KANAFORMER`, `~/.local/share/jime/kanaformer.bin`, `/usr/local/share/jime/kanaformer.bin` or `/usr/share/jime/kanaformer.bin`; loaded in the background when a session starts. `JIME_KANAFORMER=` (empty) turns it off.

---

## Keybindings (Fcitx5 Engine)

| Key | Action |
| :--- | :--- |
| `Space` / `Tab` / `Down` | Convert preedit or advance to next candidate (for 1-char hiragana, #1 is always identical Katakana) |
| `Shift+Tab` / `Up` | Previous candidate |
| `Shift+Space` / `Ctrl+K` / `F7` | Instant **Full-width Katakana** (`カタカナ`) for the entire preedit |
| `Ctrl+J` / `F6` | Instant **Hiragana** (`ひらがな`) |
| `F8` | Instant **Half-width Katakana** (`ｶﾀｶﾅ`) |
| `F9` | Instant **Full-width Alphanumeric** (`ＡＢＣ`) |
| `Ctrl+L` / `F10` | Instant **Half-width Alphanumeric / Raw Romaji** (`abc`) |
| `Left` / `Right` | Move focus between bunsetsu segments |
| `Shift+Left` / `Shift+Right` | Shrink or expand active bunsetsu segment by 1 character and re-convert tail |
| `PageUp` / `PageDown` | Previous / next candidate page |
| `1`–`9` | Select candidate by number in active page |
| `Henkan` | Same as `Space` |
| `Muhenkan` | Same as `Ctrl+K` (Full-width Katakana) |
| `Enter` | Commit current text; a candidate you picked over the first suggestion is remembered |
| `Backspace` | Revert conversion back to composing Hiragana, or delete 1 kana character |
| `Escape` | Revert conversion back to composing Hiragana, or cancel the whole input |

### Typing

- **Romaji** follows Hepburn, Kunrei, and Nihon-shiki, plus Mozc-style extras: `ca`/`co`, `qa`, `wyi` (ゐ), and the `z` symbol shortcuts (`zh` ←, `zj` ↓, `zk` ↑, `zl` →, `z.` …, `z,` ‥, `z/` ・, `z-` 〜, `z[` 『, `z]` 』).
- **Numbers** are part of the input, so `3ji` converts to `3時` and `1000en` to `1000円`.
- **Shift+letter** keeps the rest of the input as typed until you commit, as in Mozc: `iPhone` → `いPhone`. Typing tech terms in lowercase (`linux`, `github`) gives the proper spelling (`Linux`, `GitHub`) inside Japanese text.
- **Password and other sensitive fields** are left alone: keys pass straight through and nothing is learned.

---

## Installation

### Requirements

- **Rust** (`cargo`, `rustc`)
- **Fcitx5** (`fcitx5`) and **C++20 compiler** (`gcc` / `clang`, `pkgconf`)
- **curl**, to download the Kanaformer model (27 MB) once

Tested on Arch Linux with fcitx5 5.1.21 under Wayland (Hyprland).

```sh
sudo pacman -S --needed rust gcc pkgconf fcitx5 curl
```

### Build & Install

Install into `/usr` (system-wide) or `~/.local` (user):

```sh
./install.sh --system
```

Or user-local:

```sh
./install.sh --user
```

Then enable `jime` in `~/.config/fcitx5/profile` (or via `fcitx5-configtool`) and reload Fcitx5:

```sh
fcitx5-remote -r
```

`install.sh` downloads Kanaformer from the GitHub release with `make model` and checks it against [`data/kanaformer.sha256`](data/kanaformer.sha256). If the download fails, JIME is installed without it and converts with its dictionary alone; run `make model` and install again later. `jime doctor` shows which model is in use.

### CLI only (crates.io)

```sh
cargo install jime
```

This installs the `jime` command-line converter only, without the model; put `kanaformer.bin` from the release into `~/.local/share/jime/` to use it. The fcitx5 engine needs a checkout of this repository and `./install.sh`.

---

## CLI Usage

```sh
jime convert kyouhaamegafutteirunodekasawomotteittahougaiitoomoimasu
jime convert --json hashiwohajikaraaruku
jime katakana te
jime katakana --half konpyuuta
jime hiragana カレーライス
jime repl
jime benchmark
jime eval --failures eval/tatoeba_dev.tsv   # score against input, expected[, text before] lines
jime explain kishanokisha                   # show how the best paths were scored
jime dict lookup kisha                      # the built-in words for a reading
jime dict add yamadatakumi TakumiYamada proper
jime dict list
jime daemon
jime doctor                                 # the environment, the addon and the model
```

---

## Data & Privacy

- Learning history: `~/.local/share/jime/history.json`, readable only by you. It records what you chose yourself: a candidate other than the first suggestion, a segment you resized, or a forced kana or romaji form. Text you commit as suggested is not recorded. What you picked comes first the next time the same segment is converted; once you have picked two spellings for one reading (`橋を` and `箸を`), the words around it decide between them. Delete the file at any time to reset learning. A file written by JIME 0.1.0 also holds that version's counts of every committed segment; they stay in the file but are no longer used, because they made everyday words cheap enough to split other words (`今日会` for `教会`).
- Custom words (`jime dict add`): `~/.config/jime/dictionary.toml`. A running fcitx5 picks up changes on the next conversion.
- All apps share one learning history, so what you teach JIME in one app applies everywhere.
- The text before the cursor: Kanaformer reads up to 64 characters of it, from the app when it reports its text (fcitx5's surrounding text), otherwise what you typed in that field since it was last reset. It stays in memory only: it is never written to disk, never sent anywhere, and forgotten when the field or the cursor changes. Password and other sensitive fields are skipped entirely.
- Kanaformer never learns from what you type. The model file is the same for everyone.

---

## Known Limitations

JIME is still a young engine. Things to know before switching from Mozc:

- **Accuracy outside the target cases.** With Kanaformer, about one sentence in sixteen still has a wrong word; with the dictionary alone, one in twelve (see [General accuracy](#4-general-accuracy)). Most of them are homophones that only the meaning can settle (紙 or 髪, 保健 or 保険) and rare words. Please [open an issue](https://github.com/takumiymd/jime/issues) with the romaji you typed and the result you expected.
- **Kanaformer in 0.9.0 is a trial model.** It trained for four hours; JIME 1.0 will ship a model trained for weeks. It is weakest on rare and encyclopedic words (it never saw Wikipedia), it changes 4 of the 306 conversions in [`eval/anchors.tsv`](eval/anchors.tsv) and 3 of the 25 target cases (2人 → 2里, 庭には二羽鶏がいる → 庭にはニワニワ鳥がいる), and it makes conversion about 20 ms instead of 1 ms, more on a CPU without AVX2. It needs about 50 MB more memory. Set `JIME_KANAFORMER=` (empty) in fcitx5's environment to convert as 0.2.0 did.
- **Single kana converts to katakana first, by design.** Press `Space` again for hiragana, or pick a kanji by number.
- **No prediction or suggestions** while you type.
- **No cursor movement inside the composing text.** `Left`/`Right` move between segments after conversion.
- **Romaji input only.** No kana-layout input, settings window, or custom key bindings yet.

**`。` and `、` appear centered instead of at the bottom-left?** The app is drawing Japanese text with a Chinese (Traditional) font; JIME sends the standard characters (U+3002, U+3001), the same as Mozc. Choose a Japanese font such as Noto Sans CJK JP for the text. OnlyOffice, for example, falls back to Noto Sans CJK HK when the document's font has no Japanese characters.

---

## License

JIME's source code is MIT © [Takumi Yamada](https://github.com/takumiymd).

The Kanaformer model (`kanaformer.bin`, attached to releases) is also MIT © [Takumi Yamada](https://github.com/takumiymd), trained on [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2) (ODC-By 1.0), Tatoeba (CC BY 2.0 FR) and sentences written for JIME.

The dictionary in `data/dictionary.tsv` is derived from [Mozc](https://github.com/google/mozc)'s open-source dictionary (BSD-3-Clause, Google) and IPAdic (NAIST / ICOT terms), with some public-domain data. The corrections in `data/learned_costs.tsv` and the sentences in `eval/tatoeba_*.tsv` come from [Tatoeba](https://tatoeba.org) (CC BY 2.0 FR). See [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
