#!/usr/bin/env python3
"""Check a chapter against the book's mechanical rules (STYLE.md, WRITERS.md).

  - the ladder: no term that TERMS.md says a LATER chapter teaches (its Check
    regex) in this chapter's prose, outside code blocks and outside the final
    bridge line (the last non-blank line of the file);
  - story, not commands: at most MAX_PROMPTS host prompts (lines starting with
    "$ " inside code blocks);
  - banned words, em dashes, CI / GitHub Actions / Windows claims;
  - no home paths (/Users/..., /home/...) anywhere.

The reader check ("could a reader who has read only chapters 1..N-1 follow
every sentence?") is a reread by a person; this script only catches what a
regular expression can.

Usage: python3 code/tools/check-chapter.py [chNN-*.md ...]   (default: every chapter)
Exit status 1 if any problem is found.
"""
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MAX_PROMPTS = 5

BANNED = re.compile(
    r"\b(honest|honestly|surfaces?|surfaced|delve|crucial|robust|seamless(ly)?|leverage|landscape|realm|tapestry|"
    r"journey|unlock|empower|(?<!test )harness|intricate|pivotal|paramount|myriad|plethora|embark|testament|game-changer|"
    r"cutting-edge|state-of-the-art|deep dive|dive in|worth noting|important to note|in conclusion|in summary|"
    r"let's explore|buckle up|under the hood|at its core|key takeaway|bottom line|magic(?! (number|value))|navigate|"
    r"elevate|foster|boasts|nuanced|holistic|ecosystem|simply)\b", re.I)
CLAIMS = re.compile(r"\bCI\b|GitHub Actions|\bworkflows?\b|\bWindows\b")
HOME = re.compile(r"/Users/|/home/")
EMDASH = "\u2014"


def load_terms():
    """{chapter: [(term, regex), ...]} from TERMS.md's tables."""
    terms, ch = {}, None
    for line in open(os.path.join(ROOT, "TERMS.md")):
        m = re.match(r"^## Chapter (\d+)\b", line)
        if m:
            ch = int(m.group(1))
            continue
        if ch is None or not line.startswith("|") or line.startswith("|---"):
            continue
        cells = [c.strip() for c in re.split(r"(?<!\\)\|", line.strip())[1:-1]]
        if len(cells) < 3 or cells[0] == "Term":
            continue
        check = cells[2].strip("`").replace("\\|", "|")
        if check:
            terms.setdefault(ch, []).append((cells[0], re.compile(check, re.I)))
    return terms


def prose_lines(lines):
    """(line number, text, in_code) for every line."""
    code = False
    for i, line in enumerate(lines, 1):
        if line.startswith("```"):
            code = not code
            yield i, line, True
            continue
        yield i, line, code


def strip_inline_code(s):
    return re.sub(r"`[^`]*`", "", s)


def check(path, terms):
    name = os.path.basename(path)
    m = re.match(r"ch(\d\d)-", name)
    n = int(m.group(1)) if m else None
    lines = open(path).read().split("\n")
    last = max((i for i, l in enumerate(lines, 1) if l.strip()), default=0)
    problems, prompts = [], 0
    later = [(c, t, rx) for c, lst in terms.items() if n and c > n for t, rx in lst]
    for i, line, code in prose_lines(lines):
        where = f"{name}:{i}"
        if HOME.search(line):
            problems.append(f"{where}: home path")
        if EMDASH in line:
            problems.append(f"{where}: em dash")
        if code:
            if line.startswith("$ "):
                prompts += 1
            continue
        text = strip_inline_code(line)
        for w in BANNED.finditer(text):
            problems.append(f"{where}: banned word {w.group(0)!r}")
        for w in CLAIMS.finditer(text):
            problems.append(f"{where}: CI/Windows claim {w.group(0)!r}")
        if i == last:
            continue  # the one-line bridge may name the next idea
        # terms are checked in inline code too ("`satp`"), but not inside link targets
        text = re.sub(r"\]\([^)]*\)", "]", line)
        for c, t, rx in later:
            hit = rx.search(text)
            if hit:
                problems.append(f"{where}: {hit.group(0)!r} is taught in chapter {c} ({t}); "
                                f"only the final bridge line may name it")
    if prompts > MAX_PROMPTS:
        problems.append(f"{name}: {prompts} host '$ ' prompts (at most {MAX_PROMPTS})")
    if n and not re.search(r"^## \d+\.\d+ What we learned", "\n".join(lines), re.M):
        problems.append(f"{name}: no '## N.k What we learned' section")
    return problems, prompts


def main():
    files = sys.argv[1:] or sorted(glob.glob(os.path.join(ROOT, "ch[0-9][0-9]-*.md")))
    terms = load_terms()
    total = 0
    for f in files:
        problems, prompts = check(f, terms)
        for p in problems:
            print(p)
        print(f"{os.path.basename(f)}: {prompts} prompt(s), {len(problems)} problem(s)")
        total += len(problems)
    print(f"{len(files)} chapter(s), {total} problem(s)")
    sys.exit(1 if total else 0)


if __name__ == "__main__":
    main()
