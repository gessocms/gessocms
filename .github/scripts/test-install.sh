#!/usr/bin/env bash
# Run install.sh against made-up releases: a good one, and every kind of bad
# one. curl and cosign are stand-ins, so nothing is downloaded.
#
#   test-install.sh [shell to run install.sh with, default sh]
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
shell="${1:-sh}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

case "$(uname -m)" in
  arm64 | aarch64) cpu=aarch64 ;;
  *) cpu=x86_64 ;;
esac
case "$(uname -s)" in
  Darwin) system=apple-darwin ;;
  *) system=unknown-linux-musl ;;
esac
asset="gesso-${cpu}-${system}"

mkdir -p "$work/bin" "$work/cosign" "$work/web"
# Serves $work/web and understands the options install.sh uses.
cat > "$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
out=/dev/stdout url="" write=""
while (($#)); do
  case "$1" in
    --proto | -o | -w)
      [[ "$1" == -o ]] && out="$2"
      [[ "$1" == -w ]] && write="$2"
      [[ "$1" != --proto || "$2" == "=https" ]] || exit 90
      shift 2 ;;
    -*) shift ;;
    *) url="$1"; shift ;;
  esac
done
[[ "$url" == https://github.com/gessocms/gessocms/releases/* ]] || exit 91
path="${url#https://github.com/gessocms/gessocms/releases/}"
if [[ "$path" == latest ]]; then
  # As curl says that it reached nobody.
  [[ -f "$FAKE_WEB/latest" ]] || { echo "curl: (7) Failed to connect" >&2; exit 7; }
  latest="$(cat "$FAKE_WEB/latest")"
  [[ "$write" == '%{url_effective}' ]] || exit 92
  printf '%s' "https://github.com/gessocms/gessocms/${latest}"
  exit 0
fi
[[ -f "$FAKE_WEB/$path" ]] || exit 22
cat "$FAKE_WEB/$path" > "$out"
STUB
# Accepts a bundle that holds the word "good" and names the right signer.
cat > "$work/cosign/cosign" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == verify-blob ]] || exit 90
args=" $* "
[[ "$args" == *" --certificate-identity https://github.com/gessocms/gessocms/.github/workflows/release.yml@refs/tags/v1.2.3 "* ]] || exit 91
[[ "$args" == *" --certificate-oidc-issuer https://token.actions.githubusercontent.com "* ]] || exit 92
bundle="${args#* --bundle }"
grep -qx good "${bundle%% *}"
STUB
chmod +x "$work/bin/curl" "$work/cosign/cosign"

sum() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | awk '{ print $1 }'
}

release() {
  rm -rf "$work/web" "$work/home"
  local dir="$work/web/download/v1.2.3"
  mkdir -p "$dir" "$work/home"
  echo "releases/tag/v1.2.3" > "$work/web/latest"
  printf '#!/bin/sh\necho "gesso 1.2.3"\n' > "$dir/$asset"
  echo "$(sum "$dir/$asset")  $asset" > "$dir/SHA256SUMS"
  echo good > "$dir/SHA256SUMS.sigstore.json"
  there=""
}

# A program is in place already and says it is <version>.
installed() {
  there="gesso $1"
  mkdir -p "$work/home/.local/bin"
  printf '#!/bin/sh\necho "%s"\n' "$there" > "$work/home/.local/bin/gesso"
  chmod 755 "$work/home/.local/bin/gesso"
}

failures=0
# expect <ok|fail> <text in the output> <name> [VAR=value...]
expect() {
  local want="$1" text="$2" name="$3" out code=0 got=ok
  shift 3
  out="$(env -i HOME="$work/home" FAKE_WEB="$work/web" PATH="${stubs}:/usr/bin:/bin:/usr/sbin:/sbin" "$@" \
    "$shell" "$root/install.sh" 2>&1)" || code=$?
  ((code == 0)) || got=fail
  if [[ "$got" != "$want" || "$out" != *"$text"* ]]; then
    printf 'FAILED %s: exit %s\n%s\n' "$name" "$code" "$out" >&2
    failures=$((failures + 1))
    return
  fi
  if [[ "$want" == ok ]]; then
    [[ "$("$work/home/.local/bin/gesso")" == "gesso 1.2.3" ]] || { echo "FAILED $name: not installed" >&2; failures=$((failures + 1)); return; }
  elif [[ "$("$work/home/.local/bin/gesso" 2>/dev/null || true)" != "$there" ]]; then
    echo "FAILED $name: something was installed" >&2
    failures=$((failures + 1))
    return
  fi
  if [[ -n "$(find "$work/home" -name '.gesso.*')" ]]; then
    echo "FAILED $name: a temporary file is left" >&2
    failures=$((failures + 1))
    return
  fi
  echo "ok $name"
}

dir="$work/web/download/v1.2.3"
stubs="$work/bin"
release; expect ok "signature was not checked" "checksum only"
release; expect ok "Installed v1.2.3" "a named version" GESSO_VERSION=v1.2.3
release; expect fail "cosign is not installed" "signature wanted, no cosign" GESSO_REQUIRE_SIGNATURE=1
release; echo "releases" > "$work/web/latest"; expect fail "there is no release yet" "no release at all"
release; rm "$work/web/latest"; expect fail "could not ask GitHub" "GitHub out of reach"
release; echo more >> "$dir/$asset"; expect fail "SHA-256 mismatch" "a changed binary"
release; echo "0  other" > "$dir/SHA256SUMS"; expect fail "no build for this computer" "a missing build"
release; expect fail "is a tag like" "a tag that is a path" GESSO_VERSION=v1/../../x
release; expect fail "is a tag like" "a tag without v" GESSO_VERSION=1.2.3
release; expect fail "could not download SHA256SUMS" "an unknown tag" GESSO_VERSION=v9.9.9
release
printf '#!/bin/sh\necho "gesso 1.2.2"\n' > "$dir/$asset"; echo "$(sum "$dir/$asset")  $asset" > "$dir/SHA256SUMS"
expect fail "says it is 'gesso 1.2.2'" "an old binary under a new name"
release
printf '#!/bin/sh\nexit 1\n' > "$dir/$asset"; echo "$(sum "$dir/$asset")  $asset" > "$dir/SHA256SUMS"
expect fail "does not run" "a binary that does not run"
# As where programs may not run from the folder for temporary files.
release
printf '#!/bin/sh\ncase "$0" in */.local/bin/*) echo "gesso 1.2.3" ;; *) exit 126 ;; esac\n' > "$dir/$asset"
echo "$(sum "$dir/$asset")  $asset" > "$dir/SHA256SUMS"
expect ok "Installed v1.2.3" "tried where it will be"

for old in 1.2.2 1.2.3-rc.1 0.99.99 "" "nonsense"; do
  release; installed "$old"; expect ok "Installed v1.2.3" "over '$old'"
done
release; installed 1.2.3; expect ok "Installed v1.2.3" "the same again"
for new in 9.9.9 1.2.4 1.10.0 1.3.0-rc.1 1.2.10; do
  release; installed "$new"; expect fail "is newer than v1.2.3" "not over $new"
done
release; installed 9.9.9; expect fail "is newer than v1.2.3" "latest by name is no wish" GESSO_VERSION=latest
release; installed 9.9.9; expect ok "older than the 9.9.9" "an older one on purpose" GESSO_VERSION=v1.2.3

release; mkdir -p "$work/home/.local/bin/gesso"; expect fail "is a folder" "a folder of that name"
[[ -z "$(ls -A "$work/home/.local/bin/gesso")" ]] || { echo "FAILED: a file was put into the folder" >&2; failures=$((failures + 1)); }
release; mkdir "$work/home/.local"; echo > "$work/home/.local/bin"; expect fail "cannot create the folder" "a file in place of the folder"
if [[ "$(id -u)" != 0 ]]; then
  release; installed 1.2.2; chmod 555 "$work/home/.local/bin"
  # Told before anything is downloaded.
  rm "$dir/SHA256SUMS"; expect fail "cannot write to" "a folder without write access"
  chmod 755 "$work/home/.local/bin"
fi

stubs="$work/cosign:$work/bin"
release; expect ok "The signature is right" "signature" GESSO_REQUIRE_SIGNATURE=1
release; echo bad > "$dir/SHA256SUMS.sigstore.json"; expect fail "nothing was installed" "a wrong signature"
release; rm "$dir/SHA256SUMS.sigstore.json"; expect fail "has no signature" "a missing signature"

((failures == 0)) || exit 1
