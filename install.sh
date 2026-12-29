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
# A newer gesso that is there already stays, unless GESSO_VERSION names the older
# one to install.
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
  # Not in a pipe: that would hide that curl failed.
  found=$(get -o /dev/null -w '%{url_effective}' "${BASE}/latest") ||
    err "could not ask GitHub for the latest release. Check the connection and try again, or name a release with GESSO_VERSION"
  found=${found##*/}
  # Without a release GitHub answers with the list of releases.
  case "$found" in
    v[0-9]*) printf '%s\n' "$found" ;;
    *) err "there is no release yet. Build from source: https://github.com/${REPO}#run-locally" ;;
  esac
}

# Whether version $1 comes after version $2. A pre-release comes before its
# release (https://semver.org/#spec-item-11).
newer() {
  awk -v a="$1" -v b="$2" '
    function order(x, y) {
      if (x ~ /^[0-9]+$/ && y ~ /^[0-9]+$/) return (x + 0 > y + 0) - (x + 0 < y + 0)
      if (x ~ /^[0-9]+$/) return -1
      if (y ~ /^[0-9]+$/) return 1
      return ((x "") > (y "")) - ((x "") < (y ""))
    }
    function split_up(v, out,   dash) {
      sub(/\+.*/, "", v)
      dash = index(v, "-")
      out["pre"] = dash ? substr(v, dash + 1) : ""
      out["core"] = dash ? substr(v, 1, dash - 1) : v
    }
    BEGIN {
      split_up(a, A); split_up(b, B)
      split(A["core"], x, "."); split(B["core"], y, ".")
      for (i = 1; i <= 3; i++) if (d = order(x[i] + 0, y[i] + 0)) exit !(d > 0)
      if (A["pre"] == B["pre"]) exit 1
      if (A["pre"] == "") exit 0
      if (B["pre"] == "") exit 1
      n = split(A["pre"], x, "."); m = split(B["pre"], y, ".")
      for (i = 1; i <= n && i <= m; i++) if (d = order(x[i], y[i])) exit !(d > 0)
      exit !(n > m)
    }'
}

# Everything about the place of the program that would stop the installation,
# told before anything is downloaded.
check_place() {
  [ ! -d "$DEST/gesso" ] || err "$DEST/gesso is a folder. Move it away, or choose another place with GESSO_INSTALL_DIR"
  mkdir -p "$DEST" 2>/dev/null || err "cannot create the folder $DEST. Choose another place with GESSO_INSTALL_DIR"
  new=$(mktemp "$DEST/.gesso.XXXXXX" 2>/dev/null) || err "cannot write to $DEST. Choose another place with GESSO_INSTALL_DIR"

  [ -x "$DEST/gesso" ] || return 0
  there=$("$DEST/gesso" --version 2>/dev/null) || return 0
  there=${there#gesso }
  case "$there" in
    [0-9]*.[0-9]*.[0-9]*) ;;
    *) return 0 ;;
  esac
  newer "$there" "${tag#v}" || return 0
  [ "$VERSION" != latest ] || err "the gesso in $DEST is version ${there}, which is newer than ${tag}, the latest release. It was left as it is. An older gesso does not open a site that a newer one has changed. To install the older one anyway, set GESSO_VERSION=${tag}"
  printf '%s is older than the %s it replaces. It does not open a site that %s has changed.\n' "$tag" "$there" "$there"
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
  new=""
  trap 'rm -rf "$tmp"; [ -z "$new" ] || rm -f "$new"' EXIT
  trap 'exit 1' INT HUP TERM
  check_place

  get "${BASE}/download/${tag}/SHA256SUMS" -o "$tmp/SHA256SUMS" || err "could not download SHA256SUMS for ${tag}"
  expected=$(awk -v name="$asset" '$2 == name { print $1; exit }' "$tmp/SHA256SUMS")
  [ -n "$expected" ] || err "release ${tag} has no build for this computer (${asset}). Set GESSO_VERSION to an older release from ${BASE}, or build from source: https://github.com/${REPO}#run-locally"
  get "${BASE}/download/${tag}/${asset}" -o "$tmp/$asset" || err "could not download ${asset} for ${tag}"

  actual=$(sha256 "$tmp/$asset") || exit 1
  [ "$actual" = "$expected" ] || err "SHA-256 mismatch for ${asset} (got ${actual}, expected ${expected}); nothing was installed"
  check_signature

  # Try it before it replaces a working one, and where it will be: programs may not
  # run from the folder for temporary files.
  install -m 755 "$tmp/$asset" "$new" || err "could not write to $DEST; nothing was installed"
  says=$("$new" --version 2>"$tmp/why") ||
    err "the downloaded ${asset} does not run in $DEST ($(head -n 1 "$tmp/why")); nothing was installed"
  [ "$says" = "gesso ${tag#v}" ] || err "the downloaded ${asset} says it is '${says}', not ${tag}; nothing was installed"

  # Rename, so that a running gesso keeps its file and the swap is all or nothing.
  mv -f "$new" "$DEST/gesso" || err "could not write $DEST/gesso; nothing was installed"
  new=""

  printf 'Installed %s (%s) to %s/gesso\n' "$tag" "$asset" "$DEST"
  if ! command -v gesso >/dev/null 2>&1; then
    printf 'Add %s to PATH to run gesso.\n' "$DEST"
  fi
}

main "$@"
