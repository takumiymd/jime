#!/usr/bin/env python3
"""Propose dictionary.tsv entries from Mozc's open-source dictionary.

JIME's data/dictionary.tsv holds Mozc OSS entries (src/data/dictionary_oss) whose
Mozc cost is at most about 5600, with Mozc's part-of-speech ids collapsed into
JIME's one-letter codes and costs rescaled. Rarer words (土壇場, 消防士, 小枝) were
left out. This script finds entries with a Mozc cost up to --max-cost that are
not in dictionary.tsv yet and prints them in dictionary.tsv format, so they can
be merged with `--merge`.

Costs are mapped per code with a linear fit over the entries both dictionaries
share near the top of the old range, so new words rank after the existing ones.

With --plain, only plain words are taken from the cost band: no names or places,
nouns spelled all in kanji (2+) or all in katakana (3+), verbs and adjectives as
kanji plus kana endings, and readings of 2+ kana. Mozc's rarer band also holds
phrases (今回の事故, 魚の味 read うおのあじ) that the lattice builds better from
their words. With --attested, --plain only leaves out names and one-kana readings.
Old-style kanji (學, 國) are always left out.

With --attested CORPUS, only words that occur in CORPUS (`reading<TAB>text`
lines, such as a `jime train` file) at least --min-count times are added, at any
Mozc cost. Mozc's rarer band is full of names and odd phrase entries; a word real
sentences use is worth having even when Mozc ranks it rare (連れる, 居間, 終電,
ワープロ). Words are found with MeCab and UniDic (pip install fugashi unidic-lite).

With --katakana, only loanwords are taken from the cost band: nouns spelled all in
katakana whose reading is that spelling, 4 kana or longer. Without them an unknown
loanword comes out half-converted (エスぺらんと). Mozc's band is mostly product
names and compounds (マッシュポテト), so a word that can be split into katakana
words already known is left to the lattice, and people's and company names are
left out. Mozc files many ordinary loanwords under proper nouns (カルパッチョ,
グラビティ); those are capped by --max-cost-proper.

With --missing FILE, only words JIME needed and didn't have are added. FILE is what
`jime train FILE --list-unreachable` writes: sentences JIME can't spell, with ｜ where
its words stop. A word is taken when it covers that spot and its reading is in the
sentence's reading. MeCab cuts compounds into short units (最高+峰, 貴+婦人), so
--attested never sees these whole. Run it again after merging: fixing one gap in a
sentence can uncover the next.

Usage:
    python3 tools/import_mozc.py MOZC_DICT_DIR [--max-cost 6500] [--plain] [--merge]
    python3 tools/import_mozc.py MOZC_DICT_DIR --attested train.tsv [--min-count 2] [--merge]
    python3 tools/import_mozc.py MOZC_DICT_DIR --katakana [--max-cost 7000] \
        [--max-cost-proper 6200] [--merge]
    python3 tools/import_mozc.py MOZC_DICT_DIR --missing unreachable.tsv [--merge]

MOZC_DICT_DIR must hold dictionary00.txt..dictionary09.txt and id.def.
"""

import argparse
import collections
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DICT = os.path.join(ROOT, "data", "dictionary.tsv")


def code_for(pos: str, reading: str, surface: str):
    """JIME code for a Mozc POS string (from the entry's right id), or None to skip."""
    f = pos.split(",")
    major, sub1, sub2 = f[0], f[1], f[2]
    ctype, cform = f[4], f[5]
    if major == "名詞":
        return {
            "一般": "N",
            "サ変接続": "S",
            "形容動詞語幹": "A",
            "代名詞": "R",
            "副詞可能": "T",
            "非自立": "F",
            "数": "C",
            "ナイ形容詞語幹": "N",
            "固有名詞": "P",
        }.get(sub1) or ("C" if (sub1, sub2) == ("接尾", "助数詞") else None)
    if major == "副詞":
        return "D"
    if major == "連体詞":
        return "E"
    if major in ("接続詞", "感動詞"):
        return "J"
    if major == "形容詞" and sub1 == "自立" and cform == "基本形":
        return "I" if reading.endswith("い") and surface.endswith("い") else None
    if major == "動詞" and sub1 == "自立" and cform == "基本形":
        if ctype.startswith("五段"):
            return "5"
        if ctype.startswith("一段"):
            return "1" if reading.endswith("る") and surface.endswith("る") else None
    return None


OLD_KANJI = set("學國體會惡縣與懿")
ALL_KANJI = re.compile(r"^[\u4e00-\u9fff々]{2,}$")
ALL_KATAKANA = re.compile(r"^[\u30a1-\u30faー]{3,}$")
ALL_KATAKANA_ANY = re.compile(r"^[\u30a1-\u30faー]+$")
KANJI_THEN_KANA = re.compile(r"^[\u4e00-\u9fff々]+[\u3041-\u3096]{1,3}$")


def is_plain(reading: str, surface: str, code: str) -> bool:
    """A single ordinary word, not a name or a phrase (see --plain)."""
    if code == "P" or len(reading) < 2:
        return False
    if code in "NSATDFC":
        return bool(ALL_KANJI.match(surface) or ALL_KATAKANA.match(surface))
    if code in "51I":
        return bool(KANJI_THEN_KANA.match(surface)) and len(reading) >= 3
    return False


def load_ids(path):
    ids = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            i, name = line.rstrip("\n").split(" ", 1)
            ids[int(i)] = name
    return ids


def is_hiragana_reading(r):
    return r and all("\u3041" <= c <= "\u3096" or c == "ー" for c in r)


def attested_words(corpus, min_count):
    """(reading, spelling) of words in `corpus` used at least `min_count` times.

    Verbs and adjectives count under their dictionary form (連れて → 連れる).
    """
    import fugashi
    import re

    kanji = re.compile(r"[\u4e00-\u9fff\u3005]")
    tagger = fugashi.Tagger()
    counts = collections.Counter()
    with open(corpus, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#"):
                continue
            text = line.rstrip("\n").split("\t")[-1]
            for w in tagger(text):
                # A katakana word reads as it is spelled, whatever the analyzer says.
                if ALL_KATAKANA.match(w.surface):
                    counts[(kata_to_hira(w.surface), w.surface)] += 1
                    continue
                if not kanji.search(w.surface):
                    continue
                ft = w.feature
                if ft.pos1 in ("動詞", "形容詞"):
                    key = (kata_to_hira(ft.kanaBase or ""), ft.orthBase or "")
                else:
                    key = (kata_to_hira(ft.kana or ""), w.surface)
                if key[0] and key[1]:
                    counts[key] += 1
    return {k for k, n in counts.items() if n >= min_count}


def missing_words(path, best, min_count_proper=2):
    """(reading, spelling) of the Mozc words that cover a spot where spelling stopped.

    Names are taken only when at least `min_count_proper` sentences need them.
    """
    readings = collections.defaultdict(list)
    for (r, s), (_, code) in best.items():
        # Two-kana katakana is mostly a style (イタ, カキ), and a noun with の inside is
        # a phrase (他の車), which the lattice builds from its words.
        style = len(r) < 3 and ALL_KATAKANA_ANY.match(s) and code != "P"
        phrase = "の" in s[1:-1] and code != "P"
        if len(s) >= 2 and len(r) >= 2 and not style and not phrase:
            readings[s].append((r, code))
    counts, codes = collections.Counter(), {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            p = line.rstrip("\n").split("\t")
            if len(p) < 3 or "｜" not in p[2]:
                continue
            reading, text, at = p[0], p[1], p[2].index("｜")
            # The longest word over the spot: 自動詞, not 動詞.
            spans = [(i, j) for i in range(max(0, at - 7), at + 1)
                     for j in range(max(at + 1, i + 2), min(len(text), i + 8) + 1)]
            for i, j in sorted(spans, key=lambda ij: ij[0] - ij[1]):
                found = [(r, c) for r, c in readings.get(text[i:j], ()) if r in reading]
                if found:
                    for r, c in found:
                        counts[(r, text[i:j])] += 1
                        codes[(r, text[i:j])] = c
                    break
    return {k for k, n in counts.items() if codes[k] != "P" or n >= min_count_proper}


def kata_to_hira(s: str) -> str:
    return "".join(chr(ord(c) - 0x60) if "\u30a1" <= c <= "\u30f6" else c for c in s)


def splits_into(word: str, known: set) -> bool:
    """Whether `word` is two or more words from `known` run together."""
    n = len(word)
    # parts[i]: the fewest known words that spell word[:i], or None.
    parts = [0] + [None] * n
    for i in range(1, n + 1):
        for j in range(max(0, i - 12), i - 1):
            if parts[j] is not None and word[j:i] in known:
                if parts[i] is None or parts[j] + 1 < parts[i]:
                    parts[i] = parts[j] + 1
    return parts[n] is not None and parts[n] >= 2


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("mozc_dir")
    ap.add_argument("--max-cost", type=int, default=6500)
    ap.add_argument("--max-cost-proper", type=int, default=5800,
                    help="lower cap for names and places, which add many homophones")
    ap.add_argument("--merge", action="store_true", help="rewrite data/dictionary.tsv in place")
    ap.add_argument("--plain", action="store_true",
                    help="from the cost band, take only plain words (no names or phrases)")
    ap.add_argument("--attested", help="only add words used in this corpus, at any cost")
    ap.add_argument("--min-count", type=int, default=2)
    ap.add_argument("--katakana", action="store_true",
                    help="from the cost band, take only katakana loanwords (4+ kana)")
    ap.add_argument("--missing", help="only add words that sentences in this file stopped at")
    args = ap.parse_args()
    attested = attested_words(args.attested, args.min_count) if args.attested else None

    ids = load_ids(os.path.join(args.mozc_dir, "id.def"))
    existing = []
    have = set()
    with open(DICT, encoding="utf-8") as f:
        for line in f:
            p = line.rstrip("\n").split("\t")
            if len(p) >= 4:
                existing.append((p[0], p[1], p[2], int(p[3])))
                have.add((p[0], p[1]))

    best = {}
    names = set()  # people and companies
    for fn in sorted(glob.glob(os.path.join(args.mozc_dir, "dictionary0*.txt"))):
        with open(fn, encoding="utf-8") as f:
            for line in f:
                p = line.rstrip("\n").split("\t")
                if len(p) < 5:
                    continue
                r, rid, cost, s = p[0], int(p[2]), int(p[3]), p[4]
                if not is_hiragana_reading(r):
                    continue
                code = code_for(ids[rid], r, s)
                if code is None:
                    continue
                key = (r, s)
                if key not in best or cost < best[key][0]:
                    best[key] = (cost, code)
                    if ids[rid].split(",")[2] in ("人名", "組織"):
                        names.add(key)
                    else:
                        names.discard(key)

    if args.missing:
        attested = missing_words(args.missing, best)

    # Fit JIME cost = k * mozc + b per code over shared entries in the upper range.
    pts = collections.defaultdict(list)
    for r, s, code, c in existing:
        m = best.get((r, s))
        if m and 4600 <= m[0] <= 5600:
            pts[code].append((m[0], c))
    fits = {}
    for code, ps in pts.items():
        if len(ps) < 20:
            continue
        n = len(ps)
        mx = sum(x for x, _ in ps) / n
        my = sum(y for _, y in ps) / n
        var = sum((x - mx) ** 2 for x, _ in ps) or 1
        k = sum((x - mx) * (y - my) for x, y in ps) / var
        fits[code] = (k, my - k * mx)
    for code in "15":
        fits.setdefault(code, fits.get("V", (0.014, 139.0)))

    added = []
    # Cheapest first, so a katakana compound is checked against the words before it.
    known_katakana = {s for _, s in have if ALL_KATAKANA.match(s) or len(s) == 2}
    for (r, s), (cost, code) in sorted(best.items(), key=lambda kv: (kv[1][0], kv[0])):
        if (r, s) in have or code not in fits or OLD_KANJI & set(s):
            continue
        if args.katakana:
            if (
                code not in "NSP"
                or not ALL_KATAKANA.match(s)
                or kata_to_hira(s) != r
                or len(r) < 4
                or (r, s) in names
                or cost > (args.max_cost_proper if code == "P" else args.max_cost)
                or splits_into(s, known_katakana)
            ):
                continue
            known_katakana.add(s)
            k, b = fits[code]
            added.append((r, s, code, max(int(round(k * cost + b)), 1)))
            continue
        if args.plain:
            if attested is None and not is_plain(r, s, code):
                continue
            if attested is not None and (code == "P" or len(r) < 2):
                continue
            # A short katakana spelling of a common word (モノ, ウチ) is a style, not a word.
            if attested is not None and ALL_KATAKANA.match(s) and len(r) < 3:
                continue
        if attested is not None:
            if (r, s) not in attested:
                continue
        else:
            cap = args.max_cost_proper if code == "P" else args.max_cost
            if cost <= 5600 or cost > cap:
                continue
        k, b = fits[code]
        added.append((r, s, code, max(int(round(k * cost + b)), 1)))

    added.sort()
    print(f"{len(added)} new entries", file=sys.stderr)
    for code, n in collections.Counter(a[2] for a in added).most_common():
        print(f"  {code}: {n}", file=sys.stderr)
    if args.merge:
        # New words go after the existing ones with the same reading; the sort is
        # stable, so the file's order is otherwise kept.
        rows = existing + added
        rows.sort(key=lambda e: e[0])
        with open(DICT, "w", encoding="utf-8") as f:
            for r, s, code, c in rows:
                f.write(f"{r}\t{s}\t{code}\t{c}\n")
    else:
        for r, s, code, c in added:
            print(f"{r}\t{s}\t{code}\t{c}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
