#!/usr/bin/env bash
# Try the parts of a release that need no build: pins, installer, formula,
# SBOM, notes, and the deploy and benchmark files.
set -euo pipefail
cd "$(dirname "$0")/../.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

echo "== pins"
bash .github/scripts/check-pins.sh

echo "== scripts"
while IFS= read -r file; do bash -n "$file"; done < <(git ls-files '*.sh')

echo "== what scripts/check.py runs for a change"
python3 scripts/check_test.py

echo "== installer"
bash .github/scripts/test-install.sh sh

echo "== SBOM"
python3 .github/scripts/sbom.py > "$work/gesso.cdx.json"
python3 - "$work/gesso.cdx.json" <<'PY'
import json, sys
bom = json.load(open(sys.argv[1]))
# What actions/attest asks for. It runs only for a tag, so a rehearsal does not show it.
assert bom["bomFormat"] == "CycloneDX" and bom["specVersion"], "not a list that can be attested"
assert bom["serialNumber"].startswith("urn:uuid:"), "GitHub attests no list without a number"
parts = bom["components"]
known = {p["bom-ref"] for p in parts} | {bom["metadata"]["component"]["bom-ref"]}
names = {p["name"] for p in parts}
assert {"tokio", "libsqlite3-sys", "preact"} <= names, "something that is inside is not listed"
assert not {"criterion", "vitest", "typescript", "serde_derive"} & names, "a build tool is listed"
assert all("licenses" in p for p in parts), "a part without a license"
assert all(d in known for e in bom["dependencies"] for d in e["dependsOn"])
print(len(parts), "parts")
PY

echo "== checksums and formula"
mkdir "$work/dist"
cp "$work/gesso.cdx.json" "$work/dist/"
for name in x86_64-unknown-linux-musl aarch64-unknown-linux-musl aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc.exe; do
  echo "$name" > "$work/dist/gesso-$name"
  (cd "$work/dist" && if command -v sha256sum >/dev/null; then sha256sum "gesso-$name"; else shasum -a 256 "gesso-$name"; fi > "gesso-$name.sha256")
done
warnings="$(bash .github/scripts/release-files.sh "$work/dist" 1.2.3 | grep '::warning::' || true)"
[[ -z "$warnings" ]] || { echo "$warnings"; exit 1; }
grep -q ' gesso.cdx.json$' "$work/dist/SHA256SUMS"
# Only what is listed here is signed.
grep -q ' gesso.rb$' "$work/dist/SHA256SUMS"
[[ "$(grep -c 'sha256 "' "$work/dist/gesso.rb")" == 4 ]]
if command -v ruby >/dev/null; then ruby -c "$work/dist/gesso.rb"; fi

echo "== tag, publishing, image"
bash .github/scripts/test-release.sh

echo "== notes"
version="$(awk -F'"' '/^\[/ { section = $0 } section == "[workspace.package]" && /^version/ { print $2 }' Cargo.toml)"
# Of this version, or, when it has no section yet, of what comes next.
{ bash .github/scripts/release-notes.sh "$version" 2>/dev/null ||
  bash .github/scripts/release-notes.sh "${version}-check"; } > "$work/notes.md"
grep -q 'gh attestation verify' "$work/notes.md"
# A link into the repository would lead nowhere from the page of a release.
if grep -oE '\]\([^)]*\)' "$work/notes.md" | grep -vE '^\]\((https?:|#)'; then
  echo "the notes link to a file without its address"; exit 1
fi

echo "== benchmark scripts"
if command -v node >/dev/null; then
  while IFS= read -r file; do node --check "$file"; done < <(git ls-files 'bench/*.mjs')
  node --test "bench/lib/*.test.mjs"
fi

echo "== compose files"
if docker compose version >/dev/null 2>&1; then
  # Reads the files. Starts nothing and loads nothing.
  while IFS= read -r file; do
    env GESSO_SECRET=check-check-check-check GESSO_ORIGIN=https://cms.example.com GESSO_RP_ID=cms.example.com GESSO_VERSION=v0.0.0 SERVICE_URL_GESSO=https://example.com SERVICE_FQDN_GESSO=example.com \
      docker compose -f "$file" config --quiet && echo "ok $file"
  done < <(git ls-files 'deploy/*compose*.y*ml' 'deploy/**/*compose*.y*ml' 'bench/*compose*.y*ml' 'bench/**/*compose*.y*ml' | sort -u)
else
  echo "skipped: docker compose is not here"
fi
