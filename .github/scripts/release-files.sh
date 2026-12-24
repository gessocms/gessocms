#!/usr/bin/env bash
# Check the built binaries in a folder against their .sha256 files, write the
# Homebrew formula and one SHA256SUMS for all files, and name the targets that
# are missing. Only what SHA256SUMS lists is signed.
#
#   release-files.sh <folder> <version>
set -euo pipefail
shopt -s nullglob

here="$(cd "$(dirname "$0")" && pwd)"
version="$2"
mkdir -p "$1"
cd "$1"
sums=(gesso-*.sha256)
if ((${#sums[@]} == 0)); then
  echo "::error::No binary was built, so there is nothing to release."
  exit 1
fi
sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}
cat "${sums[@]}" | tr -d '\r' | sort > SHA256SUMS
sha256 -c SHA256SUMS

rm -f gesso.rb
if bash "$here/homebrew-formula.sh" SHA256SUMS "$version" > "../gesso.rb.$$"; then
  mv "../gesso.rb.$$" gesso.rb
else
  rm -f "../gesso.rb.$$"
  echo "::warning::No formula: a macOS or Linux binary is missing."
fi
for name in gesso.cdx.json gesso.rb; do
  [[ ! -f "$name" ]] || sha256 "$name" >> SHA256SUMS
done
sort -o SHA256SUMS SHA256SUMS
sha256 -c SHA256SUMS

for name in \
  gesso-x86_64-unknown-linux-musl \
  gesso-aarch64-unknown-linux-musl \
  gesso-aarch64-apple-darwin \
  gesso-x86_64-apple-darwin \
  gesso-x86_64-pc-windows-msvc.exe; do
  [[ -f "$name" ]] || echo "::warning::${name} is missing from this release."
done
