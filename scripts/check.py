#!/usr/bin/env python3
"""Run the checks that a change needs, and no others.

    scripts/check.py               what differs from main, with what is not committed
    scripts/check.py --plan        only say what would run
    scripts/check.py --base REF    compare with another branch or commit
    scripts/check.py --all         everything, with the browser tests

The short way is for the work in between. Before a merge, run --all: an effect
that no rule here knows of only shows there.

A crate brings along every crate that uses it. A file brings along whatever
names it in its code, such as a test that reads a page of the docs. A file that
no rule knows brings everything.
"""

import argparse
import functools
import re
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
E2E = "npx --no-install e2e run --strict-cache --config"
# Whatever decides how every crate is built.
RUST_ROOTS = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", ".cargo/")
RELEASE = (".github/", "deploy/", "bench/", "scripts/", "install.sh", "Dockerfile", ".dockerignore", "deny.toml",
           ".gitleaks.toml", ".gitleaksignore", ".gitattributes")
# Only people read these. A test that reads one all the same names it, see `named_in`.
WORDS = ("docs/", "assets/", "README.md", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md",
         "CODE_OF_CONDUCT.md", "LICENSE", ".gitignore")
# Where each area keeps code that may read files of the others.
READERS = {
    "editor": ("editor/src", "editor/checks", "editor/scripts", "editor/vite.config.ts"),
    "website": ("website/src", "website/scripts", "website/test"),
    "client": ("packages/client/src", "packages/client/test"),
}
PLACES = r"(?:crates|editor|templates|gallery|examples|docs-site|docs|deploy|website|packages|assets|bench|scripts)"
NAMED = re.compile(rf"""["'`][^"'`\n]*?(\.\./)?\b({PLACES}/[^"'`\n?#]*|(?:README|CHANGELOG|SECURITY|CONTRIBUTING)\.md|install\.sh)""")
CODE = {".rs", ".ts", ".tsx", ".mjs", ".js"}


def git(*args):
    done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True, check=True)
    return [line for line in done.stdout.split("\0") if line]


def changed(base):
    """Files that differ from where this branch left `base`, with new and unsaved ones."""
    start = subprocess.run(["git", "-C", str(ROOT), "merge-base", base, "HEAD"], capture_output=True, text=True)
    if start.returncode:
        sys.exit(f"There is no {base} here. Name another one with --base.")
    # Without renames, a file that moved counts in its old place too.
    return sorted({*git("diff", "--name-only", "--no-renames", "-z", start.stdout.strip()),
                   *git("ls-files", "--others", "--exclude-standard", "-z")})


@functools.cache
def crates():
    """Each crate, with the crates of ours that it uses."""
    out = {}
    for file in sorted(ROOT.glob("crates/*/Cargo.toml")):
        crate = tomllib.loads(file.read_text())
        uses = {name for part in ("dependencies", "dev-dependencies", "build-dependencies") for name in crate.get(part, {})}
        out[file.parent.name] = uses
    return {name: uses & out.keys() for name, uses in out.items()}


def with_users(names):
    found = set(names)
    while more := {name for name, uses in crates().items() if uses & found} - found:
        found |= more
    return found


@functools.cache
def named_in():
    """What the code of an area names of other places: (area, start of a path)."""
    out = set()
    folders = {name: (f"crates/{name}",) for name in crates()} | READERS
    for area, places in folders.items():
        for place in places:
            path = ROOT / place
            files = [path] if path.is_file() else path.rglob("*")
            for file in files:
                if file.suffix not in CODE or {"node_modules", "target", "dist"} & set(file.parts):
                    continue
                for up, name in NAMED.findall(file.read_text(errors="replace")):
                    # A name with a gap, such as words/{language}/server.json, counts up to the gap.
                    whole = re.split(r"[{$*]", name)[0]
                    name = whole if whole == name else whole.rpartition("/")[0]
                    name = name.rstrip("/")
                    # "/editor/" alone is an address of the program, "../editor" is the folder.
                    if ("/" in name or "." in name or up) and not name.startswith(place) and (ROOT / name).exists():
                        out.add((area, name))
    return out


def readers(file):
    return {area for area, name in named_in() if file == name or file.startswith(name + "/")}


def areas(files):
    """The areas that a change touches. "all" when a file fits no rule."""
    found, suites = set(), set()
    for file in files:
        top = file.split("/")[0]
        if top == "crates":
            found.add(file.split("/")[1])
        elif file.startswith(".sqlx/"):
            found |= {"gesso-db", "gesso-server"}
        elif top == "templates":
            found |= {"gesso-server", "gesso-core"}
        elif top in ("gallery", "examples"):
            found.add("gesso-server")
        elif file.startswith(RUST_ROOTS):
            found |= {*crates(), "release"}
        elif top in ("editor", "website"):
            found.add(top)
        elif top == "docs-site":
            found.add("docs")
        elif top == "packages":
            found.add("client")
        elif top == "e2e":
            if re.fullmatch(r"e2e/(editor-)?tests/.*\.e2e\.ts", file):
                if (ROOT / file).exists():
                    suites.add(file.removeprefix("e2e/"))
            else:
                found.add("e2e")
        elif file.startswith(RELEASE):
            found.add("release")
        elif not file.startswith(WORDS):
            return {"all"}, set()
        found |= readers(file)
    ours = found & crates().keys()
    if found - ours - {"release", "docs", "e2e", "website", "client", "editor"}:
        return {"all"}, set()
    return found | with_users(ours), suites


def steps(found, suites=()):
    """(folder, command) in the order in which they run."""
    everything = "all" in found
    has = lambda name: everything or name in found
    rust = sorted(crates().keys() if everything else found & crates().keys())
    browser = has("e2e") or suites
    out = []
    if has("editor"):
        out += [("editor", "npm run lint"), ("editor", "npm test")]
    # The server takes the built editor into itself.
    if has("editor") or ((browser or "gesso-server" in rust) and not (ROOT / "editor/dist").exists()):
        out += [("editor", "npm run build")]
    if has("editor"):
        out += [(".", "bash .github/scripts/check-editor-bundle.sh")]
    if rust:
        which = "--workspace" if len(rust) == len(crates()) else " ".join(f"-p {name}" for name in rust)
        out += [(".", "cargo fmt --all --check"),
                (".", f"cargo clippy {which} --all-targets --locked -- -D warnings"),
                (".", f"cargo test {which} --locked --no-fail-fast")]
    if has("client"):
        out += [("packages/client", command) for command in ("npm run build", "npm run check", "npm test")]
    if has("website"):
        out += [(".", "node assets/brand/make.mjs --check"), ("website", "npm test")]
    if has("docs"):
        if shutil.which("zola"):
            out += [("docs-site", "zola build --output-dir ../target/docs-check --force"),
                    (".", "node .github/scripts/check-docs-search.mjs target/docs-check")]
        else:
            print("Zola is not here: the docs are not built, and their search is not tried.")
        out += [(".", "python3 .github/scripts/check-docs-links.py")]
    if has("release"):
        out += [(".", "bash .github/scripts/check-release.sh")]
    if browser:
        out += [(".", "cargo build -p gesso --locked")]
    for config, folder in (("e2e.config.ts", "tests/"), ("e2e.editor.config.ts", "editor-tests/")):
        some = sorted(suite for suite in suites if suite.startswith(folder))
        if has("e2e"):
            out += [("e2e", f"{E2E} {config}")]
        elif some:
            out += [("e2e", f"{E2E} {config} {' '.join(some)}")]
    return out


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--all", action="store_true", help="everything, as before a merge")
    ask.add_argument("--plan", action="store_true", help="say what would run, and stop")
    ask.add_argument("--base", default="origin/main", metavar="REF", help="compare with this (default: %(default)s)")
    given = ask.parse_args()

    files = [] if given.all else changed(given.base)
    found, suites = ({"all"}, set()) if given.all else areas(files)
    todo = steps(found, suites)
    if not given.all:
        print(f"{len(files)} changed files. Areas: {', '.join(sorted(found)) or 'none that has checks'}")
    for folder, command in todo:
        print(f"  {'' if folder == '.' else folder + ': '}{command}")
    if given.plan:
        return 0

    failed = []
    for folder, command in todo:
        print(f"\n== {command}", flush=True)
        start = time.monotonic()
        code = subprocess.run(command, shell=True, cwd=ROOT / folder).returncode
        print(f"== {'ok' if code == 0 else f'FAILED ({code})'} after {time.monotonic() - start:.0f} s", flush=True)
        if code:
            failed.append(command)
    print()
    for command in failed:
        print(f"FAILED: {command}")
    if not failed:
        print("All of it passed." if given.all else "What the change needs has passed. Before a merge: scripts/check.py --all")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
