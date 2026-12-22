# Evaluation sets

| File | What it is |
|---|---|
| `tatoeba_dev.tsv` | 1,000 sentences for checking changes while you work on them |
| `tatoeba_test.tsv` | 1,000 different sentences, kept for a final check only |
| `TATOEBA_CREDITS.md` | Authors of the Tatoeba sentences, which their licence requires us to name |
| `everyday_test.tsv` | 628 everyday messages written by Claude, for testing only |
| `fragments_dev.tsv` | 964 sentence endings cut from `tatoeba_dev.tsv`, for typing that continues committed text |
| `fragments_test.tsv` | 958 sentence endings cut from `tatoeba_test.tsv`, kept for a final check only |
| `anchors.tsv` | Conversions that must stay right: the unit-test cases, the benchmark sentences and everyday messages |

Each line is `input<TAB>expected`. The input is kana or romaji, as a user would type it.

## Scoring

```sh
jime eval eval/tatoeba_dev.tsv                  # exact matches and character accuracy
jime eval --failures eval/tatoeba_dev.tsv       # list the misses
```

An exact-match score counts a different but valid spelling (何時頃 for 何時ごろ, 致します for
いたします) as a miss. `tools/score_eval.py` tells those apart from wrong words. It splits both
sentences into words with MeCab and UniDic and compares their dictionary forms:

```sh
pip install fugashi unidic-lite
jime eval --tsv eval/tatoeba_dev.tsv > /tmp/dev.tsv
python3 tools/score_eval.py /tmp/dev.tsv --errors
```

It reports how many sentences have every word right (exact or a spelling variant) and lists the
most common wrong stretches.

## How the Tatoeba sets are made

`tools/build_eval_corpus.py` takes Japanese sentences from [Tatoeba](https://tatoeba.org)
and keeps plain ones (kana, kanji and 、。！？, 6 to 40 characters). It writes the reading
from MeCab and UniDic. The dev and test sets are fixed by the seed:

```sh
python3 tools/build_eval_corpus.py jpn_sentences.tsv --dev eval/tatoeba_dev.tsv \
    --test eval/tatoeba_test.tsv --size 1000 --seed 7
```

The readings come from an analyzer, so a few are not what a person would type. UniDic reads
私 as わたくし and 明日 as あす, and it gives 三本 an odd reading. Those sentences are scored
as they are: every version of JIME sees the same inputs.

## Sentence endings

People often commit the start of a sentence and keep typing: 駅まで, then にいくよ. The
second reading starts with a particle, which JIME used to turn into a word (二行くよ). The
fragment sets test this. `tools/make_fragments.py` cuts each dev or test sentence after a
random particle or auxiliary, keeps the end with its reading, and keeps only cuts with a
content word on both sides:

```sh
python3 tools/make_fragments.py eval/tatoeba_dev.tsv eval/fragments_dev.tsv
python3 tools/make_fragments.py eval/tatoeba_test.tsv eval/fragments_test.tsv
```

Most pieces start with は, に, を, の, て or が. Before 2026-12-17 JIME had 25.6% of the
test pieces right (31.3% with the language model). Since then a reading may start with a
particle or an ending at a cost (`src/grammar.rs`), and a one-kana noun or numeral at the
start costs more (`src/converter.rs`): 90.1% (92.1% with the model), with dev, the anchors
and the held-out sentences as before.

## Learned costs

`data/learned_costs.tsv` holds cost corrections that `jime train` learns from example sentences
(see `src/learned.rs` for the kinds of correction). To rebuild it:

```sh
# 1. Training sentences: every usable Tatoeba sentence that isn't in dev or test.
python3 tools/build_eval_corpus.py jpn_sentences.tsv --dev eval/tatoeba_dev.tsv \
    --test eval/tatoeba_test.tsv --size 1000 --seed 7 --train train.tsv --train-size 400000

# 2. Spell the expected text JIME's way where the two differ only in spelling, so
#    training fixes wrong words without fighting JIME's spelling choices.
jime eval --tsv train.tsv > train_out.tsv
python3 tools/score_eval.py train_out.tsv --top 0 --normalize train_norm.tsv
jime eval --tsv eval/tatoeba_dev.tsv > dev_out.tsv
python3 tools/score_eval.py dev_out.tsv --top 0 --normalize dev_norm.tsv

# 3. Casual copies: one with a を/が/は dropped (髪を切った → 髪切った), and one with
#    spoken contractions (食べてしまった → 食べちゃった, 読んでいる → 読んでる), so chat
#    forms are learned too.
python3 tools/drop_particles.py train_norm.tsv train_casual.tsv --rate 0.5
python3 tools/contract_forms.py train_norm.tsv train_contracted.tsv
cat train_norm.tsv train_casual.tsv train_contracted.tsv > train_all.tsv

# 4. Train. Anchors are seen many times per epoch and repaired at the end, so every
#    one of them still converts right.
jime train train_all.tsv --dev dev_norm.tsv --anchors eval/anchors.tsv
```

Training starts from the hand-written costs alone (it ignores the shipped corrections),
uses every CPU core, and takes about 3 minutes on a 24-thread laptop. It runs 10 epochs and
writes the corrections as they stand after the last one. The dev score it prints after each
epoch is for the record: a thousand sentences move by more from one epoch to the next by
chance than by merit, so no epoch is picked by it. Afterwards run `cargo test`, which checks
every anchor.

Two options decide how much is learned and how large the file gets:

- `--margin N` (default 320): a sentence that already converts right still moves the
  corrections while the next-best sentence costs less than N more. Wider margins scored
  better on held-out sentences all the way from 20 to 320.
- `--min N` (default 20): corrections smaller than N are left out. Below two training steps
  they are noise: the file is half the size and scores the same without them.

The words beyond Mozc's common band came from four passes of `tools/import_mozc.py`:

```sh
python3 tools/import_mozc.py MOZC_DIR --attested train.tsv --min-count 1 --plain --merge
python3 tools/import_mozc.py MOZC_DIR --max-cost 6000 --plain --merge
python3 tools/import_mozc.py MOZC_DIR --katakana --max-cost 7000 --max-cost-proper 6200 --merge
python3 tools/import_mozc.py MOZC_DIR --attested train.tsv --min-count 2 --plain --merge
```

The first adds words real sentences use; the second adds plain words (no names or phrases)
from Mozc's next cost band; the third adds katakana loanwords, which otherwise come out
half-converted (エスぺらんと). When the first pass was run, `--attested` counted only words
with kanji; the fourth adds the katakana words the sentences use at least twice (ワープロ,
カエル).

## Learning from mistakes

JIME is right on 97% of the sentences it was trained on and 91% of others, so it runs out
of examples before it runs out of room. This loop finds what it gets wrong and has Claude
write examples of just that:

```sh
# 1. Find the mistakes. Train on one half of the sentences and convert the other, then
#    swap: only sentences JIME hasn't seen show what it gets wrong. (As in step 3 above,
#    each half gets its casual copies before training.)
jime train halfA_all.tsv --anchors eval/anchors.tsv --out a.tsv
jime train halfB_all.tsv --anchors eval/anchors.tsv --out b.tsv
JIME_KANAFORMER= JIME_LEARNED=a.tsv jime eval --tsv halfB.tsv > b_out.tsv
JIME_KANAFORMER= JIME_LEARNED=b.tsv jime eval --tsv halfA.tsv > a_out.tsv
python3 tools/mine_mistakes.py a_out.tsv b_out.tsv --out training/confusions.tsv

# 2. Have Claude write sentences for the most frequent ones. Needs the `claude` command.
python3 tools/claude_sentences.py training/confusions.tsv --out claude.tsv --pairs 2000 \
    --effort medium --budget 3 --exclude eval/tatoeba_dev.tsv \
    --exclude eval/tatoeba_test.tsv --exclude eval/everyday_test.tsv --exclude heldout.tsv

# 3. Normalize them like the Tatoeba sentences (step 2 above), add them to train_norm.tsv
#    and train.

# 4. Fill the gaps in the dictionary: words a sentence needed and JIME didn't have.
jime train train_norm.tsv --list-unreachable unreachable.tsv
python3 tools/import_mozc.py MOZC_DIR --missing unreachable.tsv
```

Read step 4's list before merging it. Of 489 words proposed, 173 were left out by hand:
names, and words that would get in the way of everyday ones (二波 read には, タメ read ため).

`training/claude_sentences.tsv` holds the result of the first round: 24,603 sentences for the
2,000 most frequent of 9,685 confused pairs. They cost $1.62 with Claude Haiku 5.5.
Only word pairs from Tatoeba are sent to Claude, never anything from a user's history.

`everyday_test.tsv` is for testing only: 628 messages as people type them at work, at home and
in chats, written by another Claude model. Tatoeba's sentences are mostly translations, and
JIME does much worse on these. Some readings in it are wrong (四日 as よんか), which
costs every version the same.

## Kanaformer

The lattice has the right sentence among its best five 97% of the time and first 91% of the
time. A first experiment let a language model choose between the five: rinna's
`japanese-gpt2-xsmall`, then the same model trained on JIME's lists and Claude's sentences.
It helped (the table below), but it only ever saw finished text, never what was typed, so it
couldn't learn readings and treated every input as the start of a sentence. It was replaced
before any release by Kanaformer, a model of JIME's own that reads the kana and the text
before the cursor (`src/kanaformer.rs`).

Share of sentences with every word right, each line on top of the ones above it. The 6,000
held-out Tatoeba sentences were kept out of every step; the last column is Mozc's regression
list (`oss.tsv`), which none of the first four lines were tuned on:

| Change | Everyday (628) | Held-out (6,000) | Mozc's list (311) |
|---|---|---|---|
| Before | 82.8% | 91.0% | 212 |
| 316 missing words, 24,603 sentences from Claude | 86.3% | 91.2% | 215 |
| rinna/japanese-gpt2-xsmall as it comes, weight 40 | 91.4% | 94.3% | 237 |
| The same model trained on JIME's lists and Claude's | 92.7% | 94.6% | 242 |
| Kanaformer instead (0.9.0) | 95.2% | – | 237 |

Kanaformer's ranking weights were chosen on the everyday messages (a copy with readings as
people type them), 1,000 Tatoeba dev sentences, Mozc's list and `anchors.tsv`, so its row is
not a held-out score. Its held-out column is empty because the corrections JIME ships were
trained on those 6,000 sentences; the held-out score on `tatoeba_test.tsv` is in the main
README. With it, 302 of the 306 anchors stay as listed. JIME reads the model when `~/.local/share/jime/kanaformer.bin`
(or `/usr/share/jime/kanaformer.bin`, or `$JIME_KANAFORMER`) exists, and converts as before
when it doesn't. `JIME_KANAFORMER= jime eval …` leaves it out; `jime model` reads
`context<TAB>kana<TAB>text…` lines and prints what the model writes and how surprised it is
by each text, for checking a model file.

An evaluation file may have a third column, the text before the cursor (`\n` for a new
line), which only Kanaformer reads:

```
ふる	降る	傘を持ってきてよかった。雨が
```

What the model costs: a 27 MB file, about 20 ms for a sentence instead of 1 ms, and about
50 MB more memory at its peak.

## Checking a change

Sentences the corrections were trained on say little about a change, and the 1,000 dev
sentences are too few to see a small one. Hold some training sentences out instead and
compare before and after on them:

```sh
head -n -6000 train_norm.tsv > part_norm.tsv          # then make its casual copies, as in step 3
tail -n 6000 train.tsv > heldout.tsv                  # the original text, not the normalized one
jime train part_all.tsv --dev dev_norm.tsv --anchors eval/anchors.tsv --out /tmp/try.tsv
JIME_LEARNED=/tmp/try.tsv jime eval --tsv heldout.tsv > /tmp/heldout_out.tsv
python3 tools/score_eval.py /tmp/heldout_out.tsv
```

`JIME_LEARNED=FILE` makes any `jime` command use that file in place of the built-in
corrections, so a file from `jime train --out` can be tried without rebuilding. Two runs
that differ only in `--seed` land about 0.2% apart on 4,000 held-out sentences; treat a
smaller difference as no difference.

To see why a sentence converts wrong:

```sh
jime eval --diagnose FILE              # each miss: can't be spelled, lost in the search, or outscored
jime explain --target 髪を切った かみをきった   # the costs of the right path next to JIME's best ones
jime dict lookup かみ                  # the built-in words for a reading, with their costs
jime train FILE --list-unreachable OUT # sentences JIME's words can't spell, with ｜ where they stop
```

`explain` prints each word's learned corrections by kind (see `src/learned.rs`). A sentence
that can't be spelled usually means a missing word or verb form.

### What has been tried

Share of 4,000 held-out sentences (the dev set and 3,000 cut from training) with every word
right, each line on top of the ones above it:

| Change | Every word right |
|---|---|
| Words, word pairs, collocations and a word next to a part of speech (the first version) | 86.5% |
| A correction per part of speech and cost band, and per pair of parts of speech | 87.5% |
| Margin of 40 | 88.4% |
| Verbs that didn't conjugate (似る, 散る, 得る, 窮する), one-kana nouns and suffixes (死, 差, 〜家, 〜語) | 89.2% |
| Margin of 80 | 89.8% |
| Katakana loanwords | 90.1% |
| Colloquial forms (聞いちゃだめ, 恥ずかしがり, 明るさ, わかんない) | 90.2% |
| Margin of 320 | 90.5% |
| Triggers: a content word with the two content words before it | 91.1% |
| The last epoch instead of the best one on the dev set, 10 epochs, small corrections left out | 91.5% |

On 3,000 more held-out sentences that no decision above looked at, the first and last lines
are 86.4% and 90.6%.

These made no difference or made things worse: a wider beam (16), triples of parts of
speech, a trigger window of three, averaging the corrections of two seeds, more than 10
epochs, clause fragments as extra examples, and dropping the hand-written collocation and
rerank rules (0.4% worse). Sentences from Aozora Bunko as extra training text gave 0.3% at
115,000 sentences and no more at 230,000, did worse on Mozc's regression checks, and made
the file several times larger. Training on half the Tatoeba sentences costs 1.7%, so more
text like Tatoeba's is what would help most.

## License

The Tatoeba sentences in `tatoeba_dev.tsv` and `tatoeba_test.tsv`, and the statistics in
`data/learned_costs.tsv` learned from Tatoeba sentences, are licensed under
[CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/) by the Tatoeba contributors.
Readings were added and some sentences reformatted; see `THIRD_PARTY_LICENSES.md`.
