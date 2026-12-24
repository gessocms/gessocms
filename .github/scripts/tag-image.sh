#!/usr/bin/env bash
# Give the images of a release their tag. An image that has the tag already
# stays under it: only an architecture that was missing is added.
#
#   tag-image.sh <image> <tag> <folder with a file for each architecture that holds its digest>
#
# Prints the digest of the tagged image.
set -euo pipefail

image="$1"
tag="$2"
digests="$3"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

images=()
for arch in amd64 arm64; do
  if [[ -s "${digests}/${arch}" ]]; then
    images+=("${image}@$(cat "${digests}/${arch}")")
  else
    echo "::warning::No ${arch} image was built." >&2
  fi
done
if ((${#images[@]} == 0)); then
  echo "::error::No image was built." >&2
  exit 1
fi

if docker buildx imagetools inspect --raw "${image}:${tag}" > "$work/there" 2> "$work/error"; then
  jq -r '.manifests[]?.digest' "$work/there" > "$work/tagged"
  # A single image instead of a list. Its digest is the checksum of what was read.
  if [[ ! -s "$work/tagged" ]]; then
    if command -v sha256sum >/dev/null; then sha256sum "$work/there"; else shasum -a 256 "$work/there"; fi |
      awk '{ print "sha256:" $1 }' > "$work/tagged"
  fi
  while read -r digest; do
    if ! grep -qxF "$digest" "$digests"/*; then
      echo "::error::${image}:${tag} is published already with another image (${digest}). Make a new version." >&2
      exit 1
    fi
  done < "$work/tagged"
elif ! grep -qi 'not found' "$work/error"; then
  cat "$work/error" >&2
  echo "::error::The registry does not say whether ${image}:${tag} is published." >&2
  exit 1
fi

tags=(--tag "${image}:${tag}")
# "latest" only moves to a stable version that has every architecture, and not
# back when the run of an older version is repeated.
newest="$(git ls-remote --tags --refs origin 'v*' | sed 's|.*refs/tags/||' | grep -v -- - | sort -V | tail -n 1 || true)"
if [[ "$tag" == "$newest" ]] && ((${#images[@]} == 2)); then
  tags+=(--tag "${image}:latest")
fi
docker buildx imagetools create "${tags[@]}" "${images[@]}" >&2
docker buildx imagetools inspect "${image}:${tag}" --format '{{json .Manifest}}' | jq -er .digest
