#!/usr/bin/env python3
"""Have Claude write sentences that teach JIME the words it confuses.

Reads the pairs `tools/mine_mistakes.py` found and asks Claude, through the `claude`
command line, for sentences in which the context decides between the two words. Every
sentence is checked before it is kept:

- plain Japanese only (kana, kanji and 、。！？), 6 to 40 characters
- it contains the word it was written for, and MeCab reads that word the way the
  pair says, so 市場 written for いちば is dropped when it reads as しじょう
- it is not a sentence of a file given with --exclude, nor nearly one

Usage:
    pip install fugashi unidic-lite
    python3 tools/claude_sentences.py confusions.tsv --out sentences.tsv \\
        --exclude eval/tatoeba_dev.tsv --exclude eval/tatoeba_test.tsv \\
        --exclude heldout.tsv --pairs 500 --budget 2

The output is `reading<TAB>sentence`, the format `jime train` reads. Claude's answers are
kept in OUT.cache.jsonl, so a run that stops can be started again without paying twice.

Only dictionary words are sent: the pairs come from public sentences, never from your
JIME history. --budget stops the run at that many US dollars of API-equivalent use.
"""

import argparse
import concurrent.futures
import hashlib
import json
import re
import subprocess
import sys
import tempfile
import threading

import fugashi

from build_eval_corpus import ALLOWED, reading_of

SYSTEM = (
    "You write Japanese example sentences used to teach a kana-kanji converter which of "
    "two same-sounding words fits a context. Output only the requested lines, no commentary."
)

PROMPT = """Each line at the end is: id, reading, word A, word B. A and B are typed the same way, \
and the converter wrote B where A was right.

For each id write {a} sentences that use word A and {b} that use word B.
- Everyday written or chat Japanese a native speaker would really type: mix polite, plain and \
casual; mix topics (home, work, school, shopping, health, travel, news, hobbies, computers).
- The other words in the sentence must make it clear which word is meant, and should be the words \
that typically go with it (verbs, objects, modifiers). Use a different partner word in each sentence.
- Vary where the word stands and how long the sentence is, from 8 to 30 characters. Include some \
short ones.
- Only hiragana, katakana, kanji and 、。！？ (no digits, Latin letters, quotes or spaces). Standard \
modern spelling. Write the target word exactly as given; if it is a stem, continue it naturally.
- Do not use any other word with the same reading in the sentence.
- If one of the two is not a real word or is only a fragment, write sentences for the other one only.
- If A and B are two accepted spellings of one word in the same sense, write one line "id|=|" and \
nothing else for that id.

Output one sentence per line as: id|A|sentence or id|B|sentence

"""


def load_pairs(path):
    """One entry per pair of words, whichever way round they were confused."""
    pairs, seen = [], set()
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#"):
                continue
            reading, right, wrong, n = line.rstrip("\n").split("\t")
            key = (reading, frozenset((right, wrong)))
            if key not in seen:
                seen.add(key)
                pairs.append((reading, right, wrong, int(n)))
    return pairs


def ngrams(s, n=3):
    return {s[i : i + n] for i in range(max(1, len(s) - n + 1))}


class Excluded:
    """Sentences that judge the result, so none of them may be trained on."""

    def __init__(self, paths, overlap=0.7):
        self.overlap = overlap
        self.texts, self.index = [], {}
        for path in paths:
            with open(path, encoding="utf-8") as f:
                for line in f:
                    if line.startswith("#"):
                        continue
                    grams = ngrams(line.rstrip("\n").split("\t")[0])
                    for g in grams:
                        self.index.setdefault(g, []).append(len(self.texts))
                    self.texts.append(grams)

    def __contains__(self, reading):
        grams = ngrams(reading)
        hits = {}
        for g in grams:
            for i in self.index.get(g, ()):
                hits[i] = hits.get(i, 0) + 1
        return any(n / len(grams | self.texts[i]) >= self.overlap for i, n in hits.items())


def ask(prompt, model, effort):
    """Claude's answer and what it cost. Runs outside any project, with no tools."""
    cmd = ["claude", "-p", "--model", model, "--effort", effort, "--system-prompt", SYSTEM,
           "--tools", "", "--safe-mode", "--strict-mcp-config", "--no-session-persistence",
           "--output-format", "json"]
    with tempfile.TemporaryDirectory() as cwd:
        r = subprocess.run(cmd, input=prompt, capture_output=True, text=True, cwd=cwd, timeout=600)
    try:
        out = json.loads(r.stdout)
    except json.JSONDecodeError:
        raise RuntimeError((r.stderr or r.stdout).strip()[:300] or f"exit {r.returncode}")
    out = out[-1] if isinstance(out, list) else out
    if out.get("is_error"):
        raise RuntimeError(str(out.get("result"))[:300])
    return out["result"], float(out.get("total_cost_usd") or 0)


def check(tagger, excluded, reading, word, sentence):
    """The sentence's reading, or the reason it is dropped."""
    if not (6 <= len(sentence) <= 40 and ALLOWED.match(sentence)):
        return None, "form"
    if word not in sentence:
        return None, "word missing"
    kana = reading_of(tagger, sentence)
    if not kana or reading not in kana:
        return None, "read differently"
    if kana in excluded:
        return None, "in a test set"
    return kana, None


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("pairs_file", help="output of tools/mine_mistakes.py")
    ap.add_argument("--out", required=True)
    ap.add_argument("--exclude", action="append", default=[], help="reading<TAB>text file to keep out")
    ap.add_argument("--pairs", type=int, default=100, help="how many pairs, most frequent first")
    ap.add_argument("--per-word", type=int, default=8, help="sentences for each word of a pair")
    ap.add_argument("--batch", type=int, default=8, help="pairs per request")
    ap.add_argument("--jobs", type=int, default=6)
    ap.add_argument("--model", default="claude-haiku-5-5")
    ap.add_argument("--effort", default="low")
    ap.add_argument("--budget", type=float, default=1.0, help="stop at this many US dollars")
    args = ap.parse_args()

    pairs = load_pairs(args.pairs_file)[: args.pairs]
    cache_path = args.out + ".cache.jsonl"
    cache = {}
    try:
        with open(cache_path, encoding="utf-8") as f:
            for line in f:
                row = json.loads(line)
                cache[row["key"]] = row
    except FileNotFoundError:
        pass

    head = PROMPT.format(a=args.per_word, b=args.per_word)
    batches = []
    for i in range(0, len(pairs), args.batch):
        part = pairs[i : i + args.batch]
        prompt = head + "".join(f"{n}\t{r}\t{a}\t{b}\n" for n, (r, a, b, _) in enumerate(part, 1))
        key = hashlib.sha256(f"{args.model}\n{args.effort}\n{prompt}".encode()).hexdigest()[:16]
        batches.append((key, part, prompt))

    lock = threading.Lock()
    spent, failed = 0.0, 0

    def run(batch):
        nonlocal spent, failed
        key, _, prompt = batch
        with lock:
            if key in cache or spent >= args.budget:
                return
        try:
            text, cost = ask(prompt, args.model, args.effort)
        except (RuntimeError, subprocess.TimeoutExpired) as e:
            with lock:
                failed += 1
                print(f"request failed: {e}", file=sys.stderr)
            return
        with lock:
            spent += cost
            cache[key] = {"key": key, "cost": cost, "text": text}
            with open(cache_path, "a", encoding="utf-8") as f:
                f.write(json.dumps(cache[key], ensure_ascii=False) + "\n")

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        list(pool.map(run, batches))

    tagger, excluded = fugashi.Tagger(), Excluded(args.exclude)
    kept, dropped, same, unanswered = {}, {}, 0, 0
    for key, part, _ in batches:
        if key not in cache:
            unanswered += len(part)
            continue
        for line in cache[key]["text"].splitlines():
            m = re.match(r"^\s*(\d+)\s*\|\s*([^|]+?)\s*\|\s*(.*?)\s*$", line)
            if not m or not 1 <= int(m[1]) <= len(part):
                continue
            reading, a, b, _ = part[int(m[1]) - 1]
            if m[2] == "=":
                same += 1
                continue
            # Go by the word the sentence has, not by its label: Claude swaps A and B
            # now and then, and the sentence is as good either way.
            word = a if a in m[3] else b
            kana, why = check(tagger, excluded, reading, word, m[3])
            if why:
                dropped[why] = dropped.get(why, 0) + 1
            else:
                kept[m[3]] = kana
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("# reading\texpected (written by Claude; see eval/README.md)\n")
        for text, kana in kept.items():
            f.write(f"{kana}\t{text}\n")
    print(f"{len(kept)} sentences for {len(pairs) - unanswered} pairs -> {args.out}; "
          f"dropped {dropped or 0}; {same} pairs were two spellings of one word; "
          f"${spent:.2f} this run", file=sys.stderr)
    if unanswered:
        print(f"{unanswered} pairs unanswered ({failed} requests failed); run again to continue",
              file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
