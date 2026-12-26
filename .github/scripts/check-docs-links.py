#!/usr/bin/env python3
"""Check that every link inside docs-site leads to a page and a heading that exist,
that every address the docs ever had leads somewhere, and that every page has its picture.

    python3 .github/scripts/check-docs-links.py

Zola checks this too when it builds. This needs nothing installed.
"""
import json
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[2]
content = root / "docs-site/content"
FENCE = re.compile(r"^(```|~~~).*?^\1", re.S | re.M)


def slug(heading: str) -> str:
    heading = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    return re.sub(r"[^a-z0-9]+", "-", heading.lower().replace("’", "").replace("'", "")).strip("-")


def anchors(text: str) -> set[str]:
    found: set[str] = set()
    for heading in re.findall(r"^#{1,6} +(.+?) *$", FENCE.sub("", text), re.M):
        named = re.search(r"\{#([^}]+)\}$", heading)
        base = named.group(1) if named else slug(heading)
        name, n = base, 0
        while name in found:
            n += 1
            name = f"{base}-{n}"
        found.add(name)
    return found


pages = {path.relative_to(content).as_posix(): path.read_text() for path in sorted(content.rglob("*.md"))}
known = {name: anchors(text) for name, text in pages.items()}
paths = {f"/{name.removesuffix('.md').removesuffix('_index').strip('/')}/".replace("//", "/"): name for name in pages}
wrong, count = [], 0
for name, text in pages.items():
    for target in re.findall(r"\]\(([^)\s]+)\)", re.sub(r"`[^`\n]*`", "", FENCE.sub("", text))):
        page, _, anchor = target.partition("#")
        if target.startswith("@/"):
            page = page[2:]
            ok = page in pages and (not anchor or anchor in known[page])
        elif target.startswith("#"):
            ok = anchor in known[name]
        elif target.startswith("/"):
            ok = page in paths and (not anchor or anchor in known[paths[page]]) or (root / "docs-site/static" / page[1:]).is_file()
        else:
            continue
        count += 1
        if not ok:
            wrong.append(f"docs-site/content/{name}: {target}")

# Where the pages went that were there before. A server sends the page on, and static/page.js the section.
static = root / "docs-site/static"
moved = json.loads((static / "moved.json").read_text())
sent = "".join(f"{way} {ends['']} 301\n" for old, ends in moved.items() for way in (old.rstrip("/"), old))
if (static / "_redirects").read_text().split("\n", 1)[1] != sent:
    wrong.append("docs-site/static/_redirects: not the pages of moved.json")
for old, ends in moved.items():
    count += len(ends)
    if old in paths:
        wrong.append(f"docs-site/static/moved.json: {old} is a page again")
    for section, target in ends.items():
        page, _, anchor = target.partition("#")
        if page not in paths or anchor and anchor not in known[paths[page]]:
            wrong.append(f"docs-site/static/moved.json: {old}#{section} leads to {target}")

# Pictures are taken by docs-site/scripts/pictures.mjs, one for each look.
wanted = {
    f"{name.removesuffix('.md').replace('/', '-')}-{look}.webp"
    for name, text in pages.items() if re.search(r"^picture = ", text, re.M) for look in ("light", "dark")
}
there = {path.name for path in (static / "pictures").glob("*")}
wrong += [f"docs-site/static/pictures/{name}: missing" for name in sorted(wanted - there)]
wrong += [f"docs-site/static/pictures/{name}: on no page" for name in sorted(there - wanted)]
wrong += [f"docs-site/content/{name}: does not show its picture" for name, text in pages.items() if ("<!-- picture -->" in text) != bool(re.search(r"^picture = ", text, re.M))]
print(*wrong, f"{count} links, {len(wrong)} wrong", sep="\n")
sys.exit(bool(wrong))
