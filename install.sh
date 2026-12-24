#!/bin/sh
# Install the gesso binary from a GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/gessocms/gessocms/main/install.sh | sh
#
# What is checked before anything is installed:
#   1. The SHA-256 of the binary against SHA256SUMS of the same release.
#   2. With cosign (https://docs.sigstore.dev) on this computer: that
#      SHA256SUMS was signed by the release workflow of this repository. The
#      checksum alone finds a broken download, not a release somebody replaced.
#   3. That the binary runs here and is the version it says it is.
#
# Optional environment:
#   GESSO_VERSION             Release tag (default: latest)
#   GESSO_INSTALL_DIR         Install directory (default: ~/.local/bin)
#   GESSO_REPO                owner/name (default: gessocms/gessocms)
#   GESSO_REQUIRE_SIGNATURE   1 stops when the signature cannot be checked

set -eu

err() {
  printf 'install.sh: %s\n' "$*" >&2
  exit 1
}

need() {
  command -v "$1" >/dev/null 2>&1 || err "need $1"
}

get() {
  curl --proto '=https' --tlsv1.2 -fsSL "$@"
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{ print $1 }'
  else
    err "need sha256sum or shasum"
  fi
}

# A pre-release is only installed when somebody asks for it by name.
latest_tag() {
  found=$(get -o /dev/null -w '%{url_effective}' "${BASE}/latest" | sed 's|.*/||')
  # Without a release GitHub answers with the list of releases.
  case "$found" in
    v[0-9]*) printf '%s\n' "$found" ;;
    *) err "there is no release yet. Build from source: https://github.com/${REPO}#run-locally" ;;
  esac
}

check_signature() {
  if ! command -v cosign >/dev/null 2>&1; then
    [ "${GESSO_REQUIRE_SIGNATURE:-}" != 1 ] || err "GESSO_REQUIRE_SIGNATURE is set, and cosign is not installed"
    printf 'The checksum is right. The signature was not checked, because cosign is not installed.\n'
    return
  fi
  get "${BASE}/download/${tag}/SHA256SUMS.sigstore.json" -o "$tmp/SHA256SUMS.sigstore.json" ||
    err "release ${tag} has no signature (SHA256SUMS.sigstore.json); nothing was installed"
  cosign verify-blob \
    --bundle "$tmp/SHA256SUMS.sigstore.json" \
    --certificate-identity "https://github.com/${REPO}/.github/workflows/release.yml@refs/tags/${tag}" \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com \
    "$tmp/SHA256SUMS" >"$tmp/cosign.log" 2>&1 || {
    cat "$tmp/cosign.log" >&2
    err "the signature of ${tag} is not from the release workflow of ${REPO}; nothing was installed"
  }
  printf 'The signature is right: made by the release workflow of %s for %s.\n' "$REPO" "$tag"
}

# In a function, so that a download of this script that breaks off runs nothing.
main() {
  REPO="${GESSO_REPO:-gessocms/gessocms}"
  VERSION="${GESSO_VERSION:-latest}"
  DEST="${GESSO_INSTALL_DIR:-${HOME}/.local/bin}"
  BASE="https://github.com/${REPO}/releases"

  need curl
  need uname
  need mktemp
  need awk

  os=$(uname -s | tr '[:upper:]' '[:lower:]')
  arch=$(uname -m)

  case "$os" in
    linux) rust_os="unknown-linux-musl" ;;
    darwin) rust_os="apple-darwin" ;;
    mingw* | msys* | cygwin*)
      err "Windows: download gesso-x86_64-pc-windows-msvc.exe from ${BASE} and verify SHA256SUMS"
      ;;
    *) err "unsupported OS: $os" ;;
  esac

  case "$arch" in
    x86_64 | amd64) rust_arch="x86_64" ;;
    arm64 | aarch64) rust_arch="aarch64" ;;
    *) err "unsupported architecture: $arch" ;;
  esac

  asset="gesso-${rust_arch}-${rust_os}"

  if [ "$VERSION" = "latest" ]; then
    tag=$(latest_tag) || exit 1
  else
    tag=$VERSION
  fi
  # The tag becomes part of addresses and of the signer's name.
  case "$tag" in
    v[0-9]*) ;;
    *) err "GESSO_VERSION is a tag like v0.1.0, not ${tag}" ;;
  esac
  case "$tag" in
    *[!A-Za-z0-9.+-]*) err "GESSO_VERSION is a tag like v0.1.0, not ${tag}" ;;
  esac

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT INT HUP TERM

  get "${BASE}/download/${tag}/SHA256SUMS" -o "$tmp/SHA256SUMS" || err "could not download SHA256SUMS for ${tag}"
  expected=$(awk -v name="$asset" '$2 == name { print $1; exit }' "$tmp/SHA256SUMS")
  [ -n "$expected" ] || err "release ${tag} has no build for this computer (${asset}). Set GESSO_VERSION to an older release from ${BASE}, or build from source: https://github.com/${REPO}#run-locally"
  get "${BASE}/download/${tag}/${asset}" -o "$tmp/$asset" || err "could not download ${asset} for ${tag}"

  actual=$(sha256 "$tmp/$asset") || exit 1
  [ "$actual" = "$expected" ] || err "SHA-256 mismatch for ${asset} (got ${actual}, expected ${expected}); nothing was installed"
  check_signature

  # Try it before it replaces a working one.
  chmod 755 "$tmp/$asset"
  says=$("$tmp/$asset" --version 2>/dev/null) || err "the downloaded ${asset} does not run on this computer; nothing was installed"
  [ "$says" = "gesso ${tag#v}" ] || err "the downloaded ${asset} says it is '${says}', not ${tag}; nothing was installed"

  mkdir -p "$DEST"
  # Rename, so that a running gesso keeps its file and the swap is all or nothing.
  install -m 755 "$tmp/$asset" "$DEST/.gesso.new"
  mv -f "$DEST/.gesso.new" "$DEST/gesso"

  printf 'Installed %s (%s) to %s/gesso\n' "$tag" "$asset" "$DEST"
  if ! command -v gesso >/dev/null 2>&1; then
    printf 'Add %s to PATH to run gesso.\n' "$DEST"
  fi
}

main "$@"
