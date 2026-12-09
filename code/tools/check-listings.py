#!/usr/bin/env python3
"""Check that every code listing in the chapters matches the real file.

A listing is a fenced block whose previous non-blank line is the file name
in backticks followed by a colon, e.g.

    `dunlin/kernel/src/uart.rs`:
    ```rust
    ...
    ```

The name is a path under code/ (dunlin/kernel/src/uart.rs, ch02-printing/run.sh); as a
shorthand a path under code/dunlin/ (kernel/src/uart.rs) is accepted too. Lines
that are only "...", "// ..." or "# ..." split the listing into pieces;
each piece must occur in the file, in order, line for line (trailing blanks
ignored, the piece's common indentation may be removed).

With --tag chNN the files (and, if no chapter is named, the chapters) are read
from that git tag, not from the working tree: a chapter's listings must match
its own snapshot (WRITERS.md, "Listings").

Usage: python3 code/tools/check-listings.py [--tag chNN] [chNN-*.md ...]
Exit status 1 if any listing does not match.
"""
import glob
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CODE = os.path.join(ROOT, "code")
ELLIPSIS = re.compile(r"^\s*(\.\.\.|//\s*\.\.\.|#\s*\.\.\.|/\*\s*\.\.\.\s*\*/)\s*$")
NAME = re.compile(r"^`([^`\s]+)`:\s*$")
BASES = ("code", "code/dunlin")


class Tree:
    """Files from the working tree, or from a git tag."""

    def __init__(self, tag=None):
        self.tag = tag
        if tag:
            r = subprocess.run(["git", "-C", ROOT, "rev-parse", "--verify", "--quiet", tag + "^{commit}"],
                               capture_output=True, text=True)
            if r.returncode:
                sys.exit(f"no such tag: {tag}")
            ls = subprocess.run(["git", "-C", ROOT, "ls-tree", "-r", "--name-only", tag],
                                capture_output=True, text=True, check=True).stdout.split("\n")
            self.files = set(ls)

    def find(self, name):
        for base in BASES:
            rel = os.path.normpath(os.path.join(base, name))
            if self.tag:
                if rel in self.files:
                    return rel
            elif os.path.isfile(os.path.join(ROOT, rel)):
                return rel
        return None

    def read(self, rel):
        if self.tag:
            return subprocess.run(["git", "-C", ROOT, "show", f"{self.tag}:{rel}"],
                                  capture_output=True, text=True, check=True).stdout
        return open(os.path.join(ROOT, rel)).read()

    def chapters(self):
        if self.tag:
            return sorted(f for f in self.files if re.fullmatch(r"ch\d\d-[^/]*\.md", f))
        return sorted(os.path.relpath(f, ROOT) for f in glob.glob(os.path.join(ROOT, "ch[0-9][0-9]-*.md")))


def pieces(lines):
    cur = []
    for ln in lines:
        if ELLIPSIS.match(ln):
            if cur:
                yield cur
            cur = []
        else:
            cur.append(ln.rstrip())
    if cur:
        yield cur


def dedent_match(piece, file_lines, start):
    """Find piece in file_lines at or after start; allow a uniform indent."""
    n = len(piece)
    for i in range(start, len(file_lines) - n + 1):
        first = file_lines[i]
        if piece[0].strip() and piece[0].strip() not in first:
            continue
        indent = None
        ok = True
        for a, b in zip(piece, file_lines[i:i + n]):
            if not a.strip() and not b.strip():
                continue
            if indent is None:
                if not b.endswith(a) or b[:len(b) - len(a)].strip():
                    ok = False
                    break
                indent = b[:len(b) - len(a)]
            elif b != indent + a:
                ok = False
                break
        if ok:
            return i + n
    return -1


def check(tree, md, text):
    bad = 0
    text = text.split("\n")
    i = 0
    prev = ""
    while i < len(text):
        line = text[i]
        if line.startswith("```"):
            j = i + 1
            while j < len(text) and not text[j].startswith("```"):
                j += 1
            m = NAME.match(prev)
            if m:
                rel = tree.find(m.group(1))
                where = f"{os.path.basename(md)}:{i + 1}"
                if rel is None:
                    print(f"{where}: {m.group(1)}: no such file under code/" + (f" at {tree.tag}" if tree.tag else ""))
                    bad += 1
                else:
                    fl = [x.rstrip() for x in tree.read(rel).split("\n")]
                    pos = 0
                    for k, pc in enumerate(pieces(text[i + 1:j])):
                        pos = dedent_match(pc, fl, pos)
                        if pos < 0:
                            print(f"{where}: {m.group(1)}: piece {k + 1} "
                                  f"(starting {pc[0].strip()[:50]!r}) not found in order")
                            bad += 1
                            break
            i = j + 1
            prev = ""
            continue
        if line.strip():
            prev = line
        i += 1
    return bad


def main():
    args = sys.argv[1:]
    tag = None
    if "--tag" in args:
        k = args.index("--tag")
        if k + 1 >= len(args):
            sys.exit("--tag needs a tag name, e.g. --tag ch04")
        tag = args[k + 1]
        del args[k:k + 2]
    tree = Tree(tag)
    files = [os.path.relpath(os.path.abspath(f), ROOT) for f in args] or tree.chapters()
    bad = 0
    for rel in files:
        # with a tag, the chapter text comes from the tag too, so the check is of the snapshot as committed
        text = tree.read(rel) if tag and rel in tree.files else open(os.path.join(ROOT, rel)).read()
        bad += check(tree, rel, text)
    print(f"{len(files)} chapter(s), {bad} listing problem(s)" + (f" at {tag}" if tag else ""))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
