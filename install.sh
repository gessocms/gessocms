#!/bin/sh
# Install the gesso binary from the latest GitHub release.
# Verifies SHA-256 against SHA256SUMS from the same release.
#
#   curl -fsSL https://raw.githubusercontent.com/gessocms/gessocms/main/install.sh | sh
#
# Optional environment:
#   GESSO_VERSION       Release tag (default: latest)
#   GESSO_INSTALL_DIR   Install directory (default: ~/.local/bin)
#   GESSO_REPO          owner/name (default: gessocms/gessocms)

set -eu

REPO="${GESSO_REPO:-gessocms/gessocms}"
VERSION="${GESSO_VERSION:-latest}"
DEST="${GESSO_INSTALL_DIR:-${HOME}/.local/bin}"
BASE="https://github.com/${REPO}/releases"

err() {
  printf 'install.sh: %s\n' "$*" >&2
  exit 1
}

need() {
  command -v "$1" >/dev/null 2>&1 || err "need $1"
}

need curl
need uname
need mktemp

os=$(uname -s | tr '[:upper:]' '[:lower:]')
arch=$(uname -m)

case "$os" in
  linux) rust_os="unknown-linux-musl" ;;
  darwin) rust_os="apple-darwin" ;;
  mingw*|msys*|cygwin*)
    err "Windows: download gesso-x86_64-pc-windows-msvc.exe from ${BASE} and verify SHA256SUMS"
    ;;
  *) err "unsupported OS: $os" ;;
esac

case "$arch" in
  x86_64|amd64) rust_arch="x86_64" ;;
  arm64|aarch64) rust_arch="aarch64" ;;
  *) err "unsupported architecture: $arch" ;;
esac

asset="gesso-${rust_arch}-${rust_os}"

if [ "$VERSION" = "latest" ]; then
  tag=$(curl -fsSL -o /dev/null -w '%{url_effective}' "${BASE}/latest" | sed 's|.*/||')
  [ -n "$tag" ] && [ "$tag" != "latest" ] || err "no GitHub release found yet. Build from source: https://github.com/${REPO}#run-locally"
else
  tag=$VERSION
fi

sums_url="${BASE}/download/${tag}/SHA256SUMS"
bin_url="${BASE}/download/${tag}/${asset}"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT HUP

curl -fsSL "$sums_url" -o "$tmp/SHA256SUMS" || err "could not download SHA256SUMS for ${tag}"
expected=$(awk -v name="$asset" '$2 == name { print $1; exit }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || err "release ${tag} has no build for this computer (${asset}). Set GESSO_VERSION to an older release from ${BASE}, or build from source: https://github.com/${REPO}#run-locally"
curl -fsSL "$bin_url" -o "$tmp/$asset" || err "could not download ${asset} for ${tag}"

if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp/$asset" | awk '{ print $1 }')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')
else
  err "need sha256sum or shasum"
fi

[ "$actual" = "$expected" ] || err "SHA-256 mismatch for ${asset} (got ${actual}, expected ${expected})"

# Try it before it replaces a working one.
chmod 755 "$tmp/$asset"
"$tmp/$asset" --version >/dev/null || err "the downloaded ${asset} does not run on this computer; nothing was installed"

mkdir -p "$DEST"
# Rename, so that a running gesso keeps its file and the swap is all or nothing.
install -m 755 "$tmp/$asset" "$DEST/.gesso.new"
mv -f "$DEST/.gesso.new" "$DEST/gesso"

printf 'Installed %s (%s) to %s/gesso\n' "$tag" "$asset" "$DEST"
if ! command -v gesso >/dev/null 2>&1; then
  printf 'Add %s to PATH to run `gesso`.\n' "$DEST"
fi
