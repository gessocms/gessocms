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
  elif [[ -e "$work/home/.local/bin/gesso" ]]; then
    echo "FAILED $name: something was installed" >&2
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

stubs="$work/cosign:$work/bin"
release; expect ok "The signature is right" "signature" GESSO_REQUIRE_SIGNATURE=1
release; echo bad > "$dir/SHA256SUMS.sigstore.json"; expect fail "nothing was installed" "a wrong signature"
release; rm "$dir/SHA256SUMS.sigstore.json"; expect fail "has no signature" "a missing signature"

((failures == 0)) || exit 1
