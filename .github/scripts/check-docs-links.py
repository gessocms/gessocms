#!/usr/bin/env python3
"""Check that every link inside docs-site leads to a page and a heading that exist,
and that the menu leads to every page.

    python3 .github/scripts/check-docs-links.py

Zola checks this too when it builds. This needs nothing installed.
"""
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


pages = {path.name: path.read_text() for path in sorted(content.glob("*.md"))}
known = {name: anchors(text) for name, text in pages.items()}
paths = {"/"} | {f"/{name.removesuffix('.md')}/" for name in pages if name != "_index.md"}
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
            ok = page in paths or (root / "docs-site/static" / page[1:]).is_file()
        else:
            continue
        count += 1
        if not ok:
            wrong.append(f"docs-site/content/{name}: {target}")
menu = set(re.findall(r'path = "([^"]+)"', (root / "docs-site/zola.toml").read_text()))
count += len(menu)
wrong += [f"docs-site/zola.toml: {path}" for path in sorted(menu - paths)]
wrong += [f"docs-site/zola.toml: the menu does not lead to {path}" for path in sorted(paths - menu)]
print(*wrong, f"{count} links, {len(wrong)} wrong", sep="\n")
sys.exit(bool(wrong))
