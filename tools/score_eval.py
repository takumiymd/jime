#!/usr/bin/env python3
"""Score `jime eval --tsv` output, telling spelling variants apart from errors.

An exact-match score counts 何時頃 for 何時ごろ, or 致します for いたします, as a
miss even though the words are the same. This script splits the expected and the
actual sentence into words with MeCab and UniDic (via fugashi) and compares their
dictionary forms (UniDic's lemma, which is the same for 頃/ごろ, 分かる/わかる,
子供/子ども). A sentence whose words all match is a variant; anything else is an
error, reported as the differing stretch of words.

Usage:
    pip install fugashi unidic-lite
    jime eval --tsv eval/tatoeba_dev.tsv > /tmp/dev.tsv
    python3 tools/score_eval.py /tmp/dev.tsv [--errors] [--top 40]

    --errors   print every wrong sentence with its differing stretches
    --top N    print the N most common wrong stretches (default 30)
    --json F   also write per-sentence results to F, for comparing two runs
    --normalize F
               write `reading<TAB>text` to F, where text is the expected sentence
               with JIME's spelling wherever the two differ only in spelling. This
               is the training input for `jime train`, so training fixes wrong
               words without fighting JIME's spelling choices.
"""

import argparse
import collections
import difflib
import json
import sys

import fugashi

PUNCT = set("、。！？!?,.　 ")


def words(tagger, text, keep_punct=False):
    """(surface, lemma) for each word; punctuation is dropped unless kept."""
    out = []
    for w in tagger(text):
        if w.surface in PUNCT:
            if keep_punct:
                out.append((w.surface, w.surface))
            continue
        lemma = getattr(w.feature, "lemma", None) or w.surface
        # UniDic writes some lemmas with a sense tag: 為る-する. Keep the head.
        lemma = lemma.split("-")[0]
        out.append((w.surface, lemma))
    return out


def as_hiragana(s):
    """`s` in hiragana, or None when it has anything but kana."""
    out = []
    for c in s:
        if "ァ" <= c <= "ヶ":
            c = chr(ord(c) - 0x60)
        if not ("ぁ" <= c <= "ゖ" or c == "ー"):
            return None
        out.append(c)
    return "".join(out)


def compare(tagger, expected, actual):
    """Lists the (expected, actual) stretches whose words differ."""
    e, a = words(tagger, expected), words(tagger, actual)
    sm = difflib.SequenceMatcher(a=[x[1] for x in e], b=[x[1] for x in a], autojunk=False)
    diffs = []
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op != "equal":
            diffs.append(("".join(x[0] for x in e[i1:i2]), "".join(x[0] for x in a[j1:j2])))
    return diffs


def normalize(tagger, expected, actual):
    """`expected`, spelled like `actual` where only the spelling differs.

    When `actual` also has a wrong word, its words are lined up with the expected
    ones by dictionary form, and two kana spellings of one form are then different
    words, not spellings (た and だ, なかっ and な): those keep the expected one, so
    寝た does not become 寝だ because `actual` had 妬んだ.
    """
    e, a = words(tagger, expected, True), words(tagger, actual, True)
    sm = difflib.SequenceMatcher(a=[x[1] for x in e], b=[x[1] for x in a], autojunk=False)
    opcodes = sm.get_opcodes()
    if all(op == "equal" for op, *_ in opcodes):
        return actual
    out = []
    for op, i1, i2, j1, j2 in opcodes:
        if op != "equal":
            out.extend(x[0] for x in e[i1:i2])
            continue
        for (es, _), (as_, _) in zip(e[i1:i2], a[j1:j2]):
            eh, ah = as_hiragana(es), as_hiragana(as_)
            out.append(es if eh is not None and ah is not None and eh != ah else as_)
    return "".join(out)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("results", help="output of `jime eval --tsv`")
    ap.add_argument("--errors", action="store_true")
    ap.add_argument("--top", type=int, default=30)
    ap.add_argument("--json")
    ap.add_argument("--normalize")
    args = ap.parse_args()

    tagger = fugashi.Tagger()
    counts = collections.Counter()
    stretches = collections.Counter()
    rows = []
    norm = open(args.normalize, "w", encoding="utf-8") if args.normalize else None
    with open(args.results, encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) != 3:
                continue
            reading, expected, actual = parts
            if actual == expected:
                kind, diffs = "exact", []
            else:
                diffs = compare(tagger, expected, actual)
                kind = "wrong" if diffs else "variant"
            if norm:
                text = expected if kind == "exact" else normalize(tagger, expected, actual)
                norm.write(f"{reading}\t{text}\n")
            counts[kind] += 1
            for d in diffs:
                stretches[d] += 1
            rows.append({"reading": reading, "expected": expected, "actual": actual,
                         "kind": kind, "diffs": diffs})
            if args.errors and kind == "wrong":
                print(f"- {reading}\n  expected: {expected}\n  actual  : {actual}")
                print("  " + "  ".join(f"[{x} → {y}]" for x, y in diffs))

    total = sum(counts.values()) or 1
    ok = counts["exact"] + counts["variant"]
    print(f"{total} sentences: {counts['exact']} exact, {counts['variant']} spelling variants, "
          f"{counts['wrong']} wrong")
    print(f"right words: {ok}/{total} ({100 * ok / total:.1f}%), "
          f"wrong stretches: {sum(stretches.values())}")
    if args.top:
        print(f"\nmost common wrong stretches (expected → actual):")
        for (x, y), n in stretches.most_common(args.top):
            print(f"  {n:3}  {x} → {y}")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(rows, f, ensure_ascii=False, indent=0)
    return 0


if __name__ == "__main__":
    sys.exit(main())
