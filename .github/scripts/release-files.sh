#!/usr/bin/env bash
# Check the built binaries in a folder against their .sha256 files, write one
# SHA256SUMS for the installer (with the SBOM, if it is there), and name the
# targets that are missing.
#
#   release-files.sh <folder>
set -euo pipefail
shopt -s nullglob

mkdir -p "$1"
cd "$1"
sums=(gesso-*.sha256)
if ((${#sums[@]} == 0)); then
  echo "::error::No binary was built, so there is nothing to release."
  exit 1
fi
{
  cat "${sums[@]}" | tr -d '\r'
  if [[ -f gesso.cdx.json ]]; then
    if command -v sha256sum >/dev/null; then sha256sum gesso.cdx.json; else shasum -a 256 gesso.cdx.json; fi
  fi
} | sort > SHA256SUMS
if command -v sha256sum >/dev/null; then sha256sum -c SHA256SUMS; else shasum -a 256 -c SHA256SUMS; fi

for name in \
  gesso-x86_64-unknown-linux-musl \
  gesso-aarch64-unknown-linux-musl \
  gesso-aarch64-apple-darwin \
  gesso-x86_64-apple-darwin \
  gesso-x86_64-pc-windows-msvc.exe; do
  [[ -f "$name" ]] || echo "::warning::${name} is missing from this release."
done
