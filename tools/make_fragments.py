#!/usr/bin/env python3
"""Cut evaluation sentences into the pieces people convert in the middle of a sentence.

People often commit part of a sentence and go on typing, so what JIME converts next can
start with a particle or an ending: 駅まで [commit] にいくよ → に行くよ. For each
`reading<TAB>text` line this writes the end of the sentence from one particle or
auxiliary on (chosen at random), with the reading cut at the same place. Only sentences
whose word readings (from MeCab and UniDic) rebuild the given reading are used, so the
two stay in step, and a piece must hold at least one word that is not a particle or an
ending.

Usage:
    pip install fugashi unidic-lite
    python3 tools/make_fragments.py eval/tatoeba_dev.tsv eval/fragments_dev.tsv [--seed 5]
"""

import argparse
import random
import sys

import fugashi

PUNCT = set("、。！？")
FUNCTION_WORDS = ("助詞", "助動詞")
# UniDic splits some compounds and reads the second part on its own (as in
# tools/build_eval_corpus.py): 日曜日 is 日曜 + 日 (ヒ), typed にちようび.
VOICED_AFTER = {("曜", "日"): "び"}


def kata_to_hira(s: str) -> str:
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in s)


def words_of(tagger, text):
    """[(surface, reading, part of speech)], or None when a word has no reading."""
    out, prev = [], ""
    for w in tagger(text):
        surf = w.surface
        if surf in PUNCT:
            out.append((surf, surf, "補助記号"))
        else:
            kana = getattr(w.feature, "kana", None)
            if not kana or kana == "*":
                return None
            reading = VOICED_AFTER.get((prev[-1:], surf), kata_to_hira(kana))
            out.append((surf, reading, w.feature.pos1))
        prev = surf
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("source")
    ap.add_argument("dest")
    ap.add_argument("--seed", type=int, default=5)
    args = ap.parse_args()

    rng = random.Random(args.seed)
    tagger = fugashi.Tagger()
    lines = [l for l in open(args.source, encoding="utf-8").read().splitlines()
             if l.strip() and not l.startswith("#")]
    out, skipped = [], 0
    for line in lines:
        reading, text = line.split("\t", 1)
        words = words_of(tagger, text)
        if words is None or "".join(r for _, r, _ in words) != reading:
            skipped += 1
            continue
        content = [pos not in FUNCTION_WORDS and pos != "補助記号" for _, _, pos in words]
        cuts = [k for k in range(1, len(words))
                if words[k][2] in FUNCTION_WORDS
                and any(content[:k])  # something was committed before it
                and any(content[k:])]  # and the piece is more than endings
        if not cuts:
            continue
        k = rng.choice(cuts)
        out.append("".join(r for _, r, _ in words[k:]) + "\t" + "".join(s for s, _, _ in words[k:]))
    with open(args.dest, "w", encoding="utf-8") as f:
        f.write(f"# reading\texpected: the end of each {args.source.rsplit('/', 1)[-1]} sentence from a particle\n"
                f"# or ending on (tools/make_fragments.py --seed {args.seed}), as typed after committing the start\n")
        f.write("\n".join(out) + "\n")
    print(f"{len(out)} pieces from {len(lines)} sentences ({skipped} whose readings did not line up)",
          file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
