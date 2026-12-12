#!/usr/bin/env python3
"""Make casual copies of example sentences with one particle dropped.

Chat drops を, が and は between a noun and a verb (髪を切った → 髪切った, 設定を変える →
設定変える). Written example sentences rarely do, so `jime train` would never learn those
pairs. This writes copies of `reading<TAB>text` lines with one such particle removed from
both the reading and the text. Only sentences whose word readings (from MeCab and UniDic)
rebuild the given reading are used, so the two stay in step.

Usage:
    pip install fugashi unidic-lite
    python3 tools/drop_particles.py train_norm.tsv train_casual.tsv [--rate 0.5] [--seed 3]

--rate is the share of eligible sentences that get a copy.
"""

import argparse
import random
import sys

import fugashi

PUNCT = set("、。！？")
PARTICLES = ("を", "が", "は")


def kata_to_hira(s: str) -> str:
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in s)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("source")
    ap.add_argument("dest")
    ap.add_argument("--rate", type=float, default=0.5)
    ap.add_argument("--seed", type=int, default=3)
    args = ap.parse_args()

    rng = random.Random(args.seed)
    tagger = fugashi.Tagger()
    out = []
    seen = 0
    with open(args.source, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or "\t" not in line:
                continue
            reading, text = line.rstrip("\n").split("\t")[:2]
            seen += 1
            words = []  # (surface, reading, part of speech)
            for w in tagger(text):
                if w.surface in PUNCT:
                    words.append((w.surface, w.surface, "記号"))
                    continue
                kana = w.feature.kana
                if not kana or kana == "*":
                    words = None
                    break
                words.append((w.surface, kata_to_hira(kana), w.feature.pos1))
            if not words or "".join(x[1] for x in words) != reading:
                continue
            spots = [
                i
                for i in range(1, len(words) - 1)
                if words[i][0] in PARTICLES
                and words[i][2] == "助詞"
                and words[i - 1][2] in ("名詞", "代名詞")
                and words[i + 1][2] in ("動詞", "形容詞")
            ]
            if not spots or rng.random() > args.rate:
                continue
            i = rng.choice(spots)
            rest = words[:i] + words[i + 1 :]
            out.append(("".join(x[1] for x in rest), "".join(x[0] for x in rest)))

    with open(args.dest, "w", encoding="utf-8") as f:
        for r, s in out:
            f.write(f"{r}\t{s}\n")
    print(f"wrote {len(out)} casual copies of {seen} sentences to {args.dest}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
