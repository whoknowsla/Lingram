#!/usr/bin/env python3
"""Check the documentation's structure and links without building it.

For each mdBook under docs/ (user-guide, developer) it checks that:

* every page SUMMARY.md lists exists, and every page in the book is listed;
* every relative link in docs/ points at a file that exists, and every
  `#anchor` names a heading that exists in its target page;
* no page links outside docs/, where the built book could not follow;
* no page names a path on someone's machine (/home/..., ~/git/...).

Only the Python standard library is used. Exit status 1 lists every problem.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
BOOKS = [DOCS / "user-guide", DOCS / "developer"]

LINK = re.compile(r"(?<!!)\[(?P<text>[^\]]*)\]\((?P<target>[^)\s]+)(?:\s+\"[^\"]*\")?\)")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
PRIVATE_PATH = re.compile(r"/home/[a-z_][a-z0-9_-]*/|~/git/")


def strip_code(text):
    """Blank out fenced blocks and inline code so their contents are not links."""
    text = re.sub(r"^```.*?^```", lambda m: "\n" * m.group(0).count("\n"),
                  text, flags=re.S | re.M)
    return re.sub(r"`[^`\n]*`", "code", text)


def anchor(heading):
    """mdBook's heading id: alphanumerics, '-' and '_' kept, spaces to '-'."""
    heading = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    heading = heading.replace("`", "").replace("*", "")
    out = []
    for ch in heading:
        if ch.isalnum() or ch in "-_":
            out.append(ch.lower() if ch.isascii() else ch)
        elif ch.isspace():
            out.append("-")
    return "".join(out)


def anchors(page, cache={}):
    if page not in cache:
        seen, ids = {}, set()
        for line in strip_code(page.read_text(encoding="utf-8")).splitlines():
            m = HEADING.match(line)
            if not m:
                continue
            base = anchor(m.group(2))
            n = seen.get(base, 0)
            seen[base] = n + 1
            ids.add(base if n == 0 else f"{base}-{n}")
        cache[page] = ids
    return cache[page]


def summary_pages(book):
    text = strip_code((book / "SUMMARY.md").read_text(encoding="utf-8"))
    return [m.group("target") for m in LINK.finditer(text)]


def main():
    problems = []

    for book in BOOKS:
        name = book.relative_to(ROOT)
        listed = summary_pages(book)
        for target in listed:
            if not (book / target).is_file():
                problems.append(f"{name}/SUMMARY.md lists missing page {target}")
        if len(listed) != len(set(listed)):
            problems.append(f"{name}/SUMMARY.md lists a page twice")
        for page in sorted(book.glob("*.md")):
            if page.name != "SUMMARY.md" and page.name not in listed:
                problems.append(f"{name}/{page.name} is not listed in SUMMARY.md")
        if list(book.glob("*/*.md")):
            problems.append(f"{name} has pages in subdirectories; keep pages flat")

    for page in sorted(DOCS.rglob("*.md")):
        rel = page.relative_to(ROOT)
        raw = page.read_text(encoding="utf-8")
        for n, line in enumerate(raw.splitlines(), 1):
            if PRIVATE_PATH.search(line):
                problems.append(f"{rel}:{n}: names a path on a developer's machine")
        text = strip_code(raw)
        for m in LINK.finditer(text):
            target = m.group("target")
            if re.match(r"[a-z][a-z0-9+.-]*:", target):
                continue  # https:, mailto: and other absolute URLs
            if not m.group("text").strip():
                problems.append(f"{rel}: link to {target} has no text")
            path, _, frag = target.partition("#")
            dest = (page.parent / path).resolve() if path else page
            if path and DOCS.resolve() not in dest.parents:
                problems.append(f"{rel}: link {target} leaves docs/")
                continue
            if not dest.exists():
                problems.append(f"{rel}: link {target} points at nothing")
                continue
            if frag:
                if dest.suffix != ".md":
                    problems.append(f"{rel}: anchor on a non-page link {target}")
                elif frag not in anchors(dest):
                    problems.append(f"{rel}: no heading #{frag} in {dest.relative_to(ROOT)}")

    for p in problems:
        print(p)
    if problems:
        print(f"{len(problems)} documentation problem(s)")
        return 1
    print("documentation structure and links: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
