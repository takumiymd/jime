#!/usr/bin/env python3
"""Collect the words JIME confuses, from conversions of sentences it was not trained on.

Reads `jime eval --tsv` output (reading, expected, actual), lines up the words of the
expected and the actual sentence with MeCab and UniDic, and counts each pair of
different words typed the same way (良心 → 両親, both りょうしん). Spelling variants of one
word are left out, the same way `tools/score_eval.py` leaves them out.

Usage:
    pip install fugashi unidic-lite
    jime eval --tsv unseen.tsv > out.tsv
    python3 tools/mine_mistakes.py out.tsv [more.tsv ...] --out confusions.tsv

Each output line is `reading<TAB>right word<TAB>what JIME wrote<TAB>times`, most
frequent first. Feed it to `tools/claude_sentences.py`.

Only sentences kept out of training say what JIME gets wrong in general: it converts
97% of its own training sentences right and 91% of others. Train on one half of the
sentences and convert the other half, then swap. Never mine the dev or test set, or
the held-out sentences used to judge the result.
"""

import argparse
import collections
import difflib
import re
import sys

import fugashi

KANA = re.compile(r"^[ぁ-ゖァ-ヺー]+$")
WORD = re.compile(r"^[ぁ-ゖァ-ヺー一-鿿々]+$")


def hira(s):
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in s)


def words(tagger, text):
    """(surface, reading, lemma) for each word."""
    out = []
    for w in tagger(text):
        kana = getattr(w.feature, "kana", None)
        kana = hira(kana) if kana and kana != "*" else hira(w.surface)
        lemma = (getattr(w.feature, "lemma", None) or w.surface).split("-")[0]
        out.append((w.surface, kana, lemma))
    return out


def confusions(tagger, reading, expected, actual):
    e, a = words(tagger, expected), words(tagger, actual)
    sm = difflib.SequenceMatcher(a=[x[2] for x in e], b=[x[2] for x in a], autojunk=False)
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op == "equal":
            continue
        es, as_ = e[i1:i2], a[j1:j2]
        # One word for one word is a plain homophone. Anything else is a wrong word
        # boundary (日前 → 構え): keep it whole, with the reading of the right side.
        pairs = zip(([x] for x in es), ([x] for x in as_)) if len(es) == len(as_) else [(es, as_)]
        for p, q in pairs:
            right, wrong = ("".join(x[0] for x in s) for s in (p, q))
            kana = "".join(x[1] for x in p)
            if right != wrong and kana in reading:
                yield kana, right, wrong


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("results", nargs="+", help="output of `jime eval --tsv`")
    ap.add_argument("--out", required=True)
    ap.add_argument("--max-len", type=int, default=8, help="longest reading to keep")
    args = ap.parse_args()

    tagger = fugashi.Tagger()
    counts = collections.Counter()
    for path in args.results:
        with open(path, encoding="utf-8") as f:
            for line in f:
                parts = line.rstrip("\n").split("\t")
                if len(parts) != 3 or parts[1] == parts[2]:
                    continue
                for kana, right, wrong in confusions(tagger, *parts):
                    # A right side in kana has no better spelling to teach.
                    if (2 <= len(kana) <= args.max_len or len(right) == 1) and not KANA.match(right) \
                            and WORD.match(right) and WORD.match(wrong):
                        counts[(kana, right, wrong)] += 1
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("# reading\tright\twrong\ttimes\n")
        for (kana, right, wrong), n in counts.most_common():
            f.write(f"{kana}\t{right}\t{wrong}\t{n}\n")
    print(f"{sum(counts.values())} mistakes, {len(counts)} different pairs -> {args.out}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
