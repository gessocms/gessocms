#!/usr/bin/env bash
# Put the files of a release on GitHub, or add those that were missing.
#
#   publish-release.sh check  <tag> <folder>
#   publish-release.sh upload <tag> <folder> <notes file>
#
# What people may have downloaded already never changes: a file that is listed
# in the SHA256SUMS of the published release must be the same in the folder. So
# a tag that is moved, or a build that gives something else, needs a new
# version. "check" runs before anything is signed.
set -euo pipefail

mode="$1"
tag="$2"
dist="$3"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail() {
  echo "::error::$1"
  exit 1
}

# One name in each line, and nothing if there is no such release.
published() {
  if gh release view "$tag" --json assets --jq '.assets[].name' > "$work/names" 2> "$work/error"; then
    echo yes
  elif grep -qi 'not found' "$work/error"; then
    echo no
  else
    cat "$work/error" >&2
    return 1
  fi
}

there="$(published)" || fail "GitHub does not say whether ${tag} is published."
if [[ "$there" == yes && -s "$work/names" ]]; then
  grep -qx SHA256SUMS "$work/names" ||
    fail "${tag} is published without SHA256SUMS, so nobody can tell what may be added. Look at it by hand."
  gh release download "$tag" --pattern SHA256SUMS --dir "$work"
  while read -r sum name; do
    grep -qxF "${sum}  ${name}" "$dist/SHA256SUMS" ||
      fail "${name} is published in ${tag} already, and this build gives another file. Make a new version."
  done < "$work/SHA256SUMS"
  while read -r name; do
    [[ "$name" != gesso-* ]] || grep -qF "  ${name}" "$work/SHA256SUMS" ||
      fail "${name} is published in ${tag} without a checksum. Look at it by hand."
  done < "$work/names"
fi
if [[ "$mode" == check ]]; then
  echo "${tag}: nothing that is published would change"
  exit 0
fi

notes="$4"
# They are in SHA256SUMS.
rm -f "$dist"/gesso-*.sha256
if [[ "$there" == no ]]; then
  # Semver prereleases contain a hyphen (v1.2.0-rc.1). The installer
  # follows "latest", which skips prereleases.
  kind=()
  [[ "$tag" != *-* ]] || kind=(--prerelease)
  gh release create "$tag" "$dist"/* \
    --title "$tag" \
    --notes-file "$notes" \
    --verify-tag \
    ${kind[@]+"${kind[@]}"}
  exit 0
fi
# The checksums first. If this stops in between, the next run adds the rest.
if [[ -s "$work/names" ]]; then
  gh release upload "$tag" "$dist/SHA256SUMS" "$dist/SHA256SUMS.sigstore.json" --clobber
fi
new=()
for file in "$dist"/*; do
  name="$(basename "$file")"
  grep -qxF "$name" "$work/names" || [[ -s "$work/names" && "$name" == SHA256SUMS* ]] || new+=("$file")
done
if ((${#new[@]} > 0)); then
  gh release upload "$tag" "${new[@]}"
fi
