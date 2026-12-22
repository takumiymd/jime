# Changelog

## 0.9.0 (2026-12)

The release candidate for 1.0. The 1.0 code is meant to be this release's code, with only
the trial model replaced by the final one (now in training) and any fixes this release needs.
That is why the version goes from 0.2 to 0.9.

### Kanaformer

- JIME now runs **Kanaformer**, a neural kana-kanji model trained from scratch for JIME
  (`src/kanaformer.rs`, `src/math.rs`). It is an encoder-decoder Transformer over
  characters, with 26.6M parameters, 8-bit weights and no dependencies, running on the CPU
  in about 20 ms per conversion.
- The dictionary lattice proposes its 8 best sentences, and the model scores them and
  writes its own. Each sentence costs the model's surprise (400 per nat) plus the lattice's
  cost × (1 + 10 / the reading's length).
- The model never overrules words you taught JIME, English terms typed in romaji, or
  symbols typed by name (`yajirushi` → `→`). Where the lattice spells a word in hiragana,
  the model reads that spelling (こんにちは for `konnichiwa`).
- The model reads up to 64 characters before the cursor: from fcitx5's surrounding text
  when the app reports it, otherwise what was typed in the field. It stays in memory only,
  and password fields are skipped.
- The model file (27 MB) is a release asset, not part of the repository. `make model`
  downloads it and checks it against `data/kanaformer.sha256`. `install.sh` and the
  PKGBUILD install it. Without it, JIME converts with its dictionary alone, as 0.2.0 did.
  `JIME_KANAFORMER=` (empty) turns it off, and `jime doctor` shows the model in use.
- Accuracy on the 1,000 held-out Tatoeba sentences: every word right in 94.0% of them
  (91.6% with the dictionary alone, 90.6% in 0.2.0). Fewer are identical to the original
  (62.7%, against 66.7%), because the model often picks another valid spelling. On
  everyday messages, 95.2% (85.7%), though its weights were chosen on a copy of those.
- Known changes from the model: 4 of the 306 anchors and 3 of the 25 target cases convert
  differently (see the README's Known Limitations).

### Conversion

- Learning from mistakes, round 1. 9,685 confused word pairs were mined from held-out
  halves, and Claude wrote 24,603 sentences for the 2,000 most frequent ones
  (`training/claude_sentences.tsv`, `tools/mine_mistakes.py`, `tools/claude_sentences.py`).
  316 missing words were added from Mozc's dictionary, and the learned costs
  (`data/learned_costs.tsv`) were retrained with these sentences.
- An experiment ranked sentences with an external language model (rinna's
  `japanese-gpt2-xsmall`). Kanaformer replaced it before any release; the results are in
  `eval/README.md`. The external scorer socket (`JIME_NEURAL_SOCKET`) is still there and is
  used when Kanaformer is not installed.

### Evaluation

- New `eval/everyday_test.tsv`: 628 messages as people type them at work, at home and in
  chats.
- New `eval/fragments_dev.tsv` and `eval/fragments_test.tsv`: sentence endings that start
  with a particle or an ending, for typing that goes on after committed text
  (駅まで, then に行くよ).
- Evaluation files take an optional third column, the text before the cursor (`\n` for a
  new line).

## 0.2.0 (2026-12-12)

- Cost corrections learned from about 230,000 example sentences (`jime train`), with
  `eval/anchors.tsv` kept right.
- A larger dictionary, grammar and attachment rules, internet slang and tech-term lists.
- Held-out Tatoeba sets for measuring general accuracy.

## 0.1.0 (2026-11-01)

- First release: the fcitx5 engine, single-mora katakana first, the skip-bigram
  collocation lattice and the sentence reranker.
