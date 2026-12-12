#!/usr/bin/env python3
"""Build kana -> kanji evaluation sets for `jime eval` from a Japanese sentence list.

Each output line is `reading<TAB>expected`, where `reading` is the hiragana a user
would type and `expected` is the original sentence. Readings come from MeCab with
UniDic (via fugashi), using the orthographic kana field, so particles are read as
written: は stays は, を stays を.

Usage:
    pip install fugashi unidic-lite
    curl -LO https://downloads.tatoeba.org/exports/per_language/jpn/jpn_sentences.tsv.bz2
    bunzip2 jpn_sentences.tsv.bz2
    python3 tools/build_eval_corpus.py jpn_sentences.tsv --dev eval/tatoeba_dev.tsv \
        --test eval/tatoeba_test.tsv --size 1000 --seed 7 [--train train.tsv --train-size 60000]

Sentences are kept only when they are plain Japanese (kana, kanji, ー and 、。！？),
6 to 40 characters long, and every word has a reading. Kana words must read as they
are written, which drops sentences where the analyzer guessed oddly.

The optional training set holds sentences after the dev and test ones in the same
shuffled order, so no sentence is in more than one set.
"""

import argparse
import random
import re
import sys

import fugashi

ALLOWED = re.compile(r"^[\u3041-\u3096\u30a1-\u30fa\u30fc\u4e00-\u9fff\u3005、。！？]+$")
SENTENCE_END = re.compile(r"(?<=[。！？])")
KANA = re.compile(r"^[\u3041-\u3096\u30a1-\u30fa\u30fc]+$")
PUNCT = set("、。！？")


def kata_to_hira(s: str) -> str:
    return "".join(chr(ord(c) - 0x60) if "\u30a1" <= c <= "\u30f6" else c for c in s)


# UniDic splits some compounds and reads the second part on its own, losing the
# voicing a typist would use: 日曜日 is 日曜 + 日 (ヒ), typed にちようび.
VOICED_AFTER = {("曜", "日"): "び"}


def reading_of(tagger, sentence: str):
    parts = []
    prev = ""
    for w in tagger(sentence):
        surf = w.surface
        if surf in PUNCT:
            parts.append(surf)
            prev = surf
            continue
        kana = getattr(w.feature, "kana", None)
        if not kana or kana == "*":
            return None
        hira = kata_to_hira(kana)
        if KANA.match(surf) and kata_to_hira(surf) != hira:
            return None
        hira = VOICED_AFTER.get((prev[-1:], surf), hira)
        prev = surf
        parts.append(hira)
    return "".join(parts)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("sentences", help="Tatoeba-style TSV (id, lang, text) or one sentence per line")
    ap.add_argument("--dev", required=True)
    ap.add_argument("--test", required=True)
    ap.add_argument("--size", type=int, default=1000)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--train", help="also write a training set to this file")
    ap.add_argument("--train-size", type=int, default=60000)
    args = ap.parse_args()

    seen = set()
    pool = []
    with open(args.sentences, encoding="utf-8") as f:
        for line in f:
            text = line.rstrip("\n").split("\t")[-1].strip()
            for s in SENTENCE_END.split(text):
                s = s.strip()
                if 6 <= len(s) <= 40 and ALLOWED.match(s) and s not in seen:
                    seen.add(s)
                    pool.append(s)

    rng = random.Random(args.seed)
    rng.shuffle(pool)
    tagger = fugashi.Tagger()
    want = 2 * args.size + (args.train_size if args.train else 0)
    out = []
    for s in pool:
        r = reading_of(tagger, s)
        if r:
            out.append((r, s))
        if len(out) >= want:
            break

    sets = [(args.dev, out[: args.size]), (args.test, out[args.size : 2 * args.size])]
    if args.train:
        sets.append((args.train, out[2 * args.size :]))
    for path, rows in sets:
        with open(path, "w", encoding="utf-8") as f:
            f.write("# reading\texpected (from Tatoeba, CC BY 2.0 FR; see eval/README.md)\n")
            for r, s in rows:
                f.write(f"{r}\t{s}\n")
        print(f"wrote {len(rows)} cases to {path}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
