#!/usr/bin/env python3
"""Make casual copies of example sentences with spoken contractions.

Chat contracts てしまう to ちゃう, ておく to とく and ている to てる (食べてしまった →
食べちゃった, 買っておく → 買っとく, 読んでいる → 読んでる). Written example sentences
mostly don't, so `jime train` sees too few of these forms to rank them well. This
writes a copy of each `reading<TAB>text` line that has one, with every such ending
contracted in both the reading and the text. The endings are kana, so they read the
same on both sides; a line is copied only when each ending occurs as often in the
reading as in the text, which keeps the two in step, and when MeCab and UniDic read
each one as a て-form followed by いる, しまう or おく (友達っている is the quoting って,
not 友達ってる).

Usage:
    pip install fugashi unidic-lite
    python3 tools/contract_forms.py train_norm.tsv train_contracted.tsv
"""

import argparse
import re
import sys

# Longest first, so てしまいました is contracted before てしまい... could be.
CONTRACTIONS = [
    ("てしまいました", "ちゃいました"),
    ("でしまいました", "じゃいました"),
    ("てしまいます", "ちゃいます"),
    ("でしまいます", "じゃいます"),
    ("てしまった", "ちゃった"),
    ("でしまった", "じゃった"),
    ("てしまって", "ちゃって"),
    ("でしまって", "じゃって"),
    ("てしまう", "ちゃう"),
    ("でしまう", "じゃう"),
    ("ておかない", "とかない"),
    ("でおかない", "どかない"),
    ("ておいた", "といた"),
    ("でおいた", "どいた"),
    ("ておいて", "といて"),
    ("でおいて", "どいて"),
    ("ておこう", "とこう"),
    ("でおこう", "どこう"),
    ("ておく", "とく"),
    ("でおく", "どく"),
    ("ていなかった", "てなかった"),
    ("でいなかった", "でなかった"),
    ("ていました", "てました"),
    ("でいました", "でました"),
    ("ていません", "てません"),
    ("でいません", "でません"),
    ("ています", "てます"),
    ("でいます", "でます"),
    ("ていない", "てない"),
    ("でいない", "でない"),
    ("ている", "てる"),
    ("でいる", "でる"),
    ("ていた", "てた"),
    ("でいた", "でた"),
]


# ていただく and ていらっしゃる keep their い: 教えていただいた is not 教えてただいた.
PATTERNS = [(re.compile(re.escape(full) + "(?!だ)"), short) for full, short in CONTRACTIONS]


AUXILIARIES = {"居る", "仕舞う", "置く"}


def te_form_starts(tagger, text: str):
    """Offsets in `text` where a て-form's て or で is followed by いる, しまう or おく."""
    words = list(tagger(text))
    starts, offset = set(), 0
    for i, w in enumerate(words):
        nxt = words[i + 1] if i + 1 < len(words) else None
        if (
            w.surface in ("て", "で")
            and w.feature.pos2 == "接続助詞"
            and nxt is not None
            and (getattr(nxt.feature, "lemma", "") or "").split("-")[0] in AUXILIARIES
        ):
            starts.add(offset)
        offset += len(w.surface)
    return starts


def contract(tagger, reading: str, text: str):
    changed = False
    starts = None
    for pat, short in PATTERNS:
        found = [m.start() for m in pat.finditer(text)]
        if not found:
            continue
        if len(pat.findall(reading)) != len(found):
            return None
        if starts is None:
            starts = te_form_starts(tagger, text)
        if any(f not in starts for f in found):
            return None
        reading = pat.sub(short, reading)
        text = pat.sub(short, text)
        changed = True
    return (reading, text) if changed else None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("source")
    ap.add_argument("dest")
    args = ap.parse_args()
    import fugashi

    tagger = fugashi.Tagger()
    total = written = 0
    with open(args.source, encoding="utf-8") as src, open(args.dest, "w", encoding="utf-8") as out:
        for line in src:
            if line.startswith("#") or "\t" not in line:
                continue
            total += 1
            reading, text = line.rstrip("\n").split("\t")[:2]
            pair = contract(tagger, reading, text)
            if pair:
                out.write(f"{pair[0]}\t{pair[1]}\n")
                written += 1
    print(f"wrote {written} contracted copies of {total} sentences to {args.dest}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
