#!/usr/bin/env python3
"""Write a CycloneDX 1.6 list of everything that is inside the gesso binary.

    sbom.py > gesso.cdx.json

Read from `cargo tree`, Cargo.lock and editor/package-lock.json: the crates
that are linked into the program on any system it is released for, and the
packages of the editor that is embedded in it. Build tools and test
tools are left out, because they are not in the program. The same commit
always gives the same file.
"""

import json
import re
import subprocess
import sys
import tomllib
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGETS = [
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
]


def crates():
    """What `cargo tree` says is linked: with the features in use, and without
    build scripts, tests and macros, which only run in the compiler."""
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    sums = {(p["name"], p["version"]): p.get("checksum") for p in lock["package"]}
    parts, needs, root = {}, {}, None
    for target in TARGETS:
        out = subprocess.run(
            ["cargo", "tree", "--locked", "-p", "gesso", "-e", "normal,no-proc-macro",
             "--target", target, "--prefix", "depth", "-f", "|{p}|{l}|"],
            cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True,
        ).stdout
        above = []
        for line in out.splitlines():
            if not line:
                continue
            depth, package, license_, _ = line.split("|")
            name, version = package.split()[:2]
            version = version.removeprefix("v")
            ref = f"pkg:cargo/{name}@{version}"
            del above[int(depth):]
            if above:
                needs.setdefault(above[-1], set()).add(ref)
            root = root or ref
            above.append(ref)
            part = {"type": "library", "bom-ref": ref, "name": name, "version": version, "purl": ref}
            if license_:
                # Older crates write MIT/Apache-2.0.
                part["licenses"] = [{"expression": re.sub(r"\s*/\s*", " OR ", license_)}]
            if sums[(name, version)]:
                part["hashes"] = [{"alg": "SHA-256", "content": sums[(name, version)]}]
            parts[ref] = part
    return list(parts.values()), {k: sorted(v) for k, v in needs.items()}, root


def packages():
    """What the editor needs at run time, with every version in use."""
    lock = json.loads((ROOT / "editor/package-lock.json").read_text())
    parts = {}
    for path, p in lock["packages"].items():
        if not path or p.get("dev") or p.get("devOptional") or p.get("optional") or p.get("link"):
            continue
        name = p.get("name") or path.rpartition("node_modules/")[2]
        ref = f"pkg:npm/{name.replace('@', '%40')}@{p['version']}"
        part = {"type": "library", "bom-ref": ref, "name": name, "version": p["version"], "purl": ref}
        if isinstance(p.get("license"), str):
            part["licenses"] = [{"expression": p["license"]}]
        parts[ref] = part
    return list(parts.values())


def main():
    rust, needs, root = crates()
    editor = packages()
    main_part = next(p for p in rust if p["bom-ref"] == root)
    rust.remove(main_part)
    main_part = {**main_part, "type": "application", "name": "gesso"}
    needs[root] = sorted(needs.get(root, []) + [p["bom-ref"] for p in editor])
    everything = sorted(rust + editor, key=lambda p: p["bom-ref"])
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": {"component": main_part},
        "components": everything,
        "dependencies": [
            {"ref": p["bom-ref"], "dependsOn": needs.get(p["bom-ref"], [])}
            for p in [main_part, *everything]
        ],
    }
    # GitHub attests no list without one. It follows from what is in the list.
    number = uuid.uuid5(uuid.NAMESPACE_URL, json.dumps(bom, sort_keys=True))
    bom["serialNumber"] = f"urn:uuid:{number}"
    json.dump(bom, sys.stdout, indent=1, sort_keys=True)
    print()


if __name__ == "__main__":
    main()
