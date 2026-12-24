#!/usr/bin/env bash
# Build the released gesso for one target. editor/dist has to be there.
#
#   build-release.sh <target>
#
# The settings keep the time and the place of the build out of the program, so
# that anybody with the same commit, compiler and system can build it again
# and compare. Nobody has compared two computers yet: see docs/RELEASING.md.
set -euo pipefail

target="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
test -f editor/dist/index.html || { echo "editor/dist is missing: run npm ci && npm run build in editor/" >&2; exit 1; }

# The time stamps of the embedded files.
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
flags=("--remap-path-prefix=${root}=/gesso" "--remap-path-prefix=${cargo_home}=/cargo")
map="-ffile-prefix-map=${root}=/gesso -ffile-prefix-map=${cargo_home}=/cargo"

case "$target" in
  *-musl)
    flags+=(-Ctarget-feature=+crt-static -Crelocation-model=static)
    name="$(tr 'a-z-' 'A-Z_' <<<"$target")"
    export "CARGO_TARGET_${name}_LINKER=musl-gcc"
    ;;
  *-apple-darwin)
    # The linker makes the ID of the program from a list of object files with
    # their full paths, unless it leaves that list out.
    flags+=(-Clink-arg=-Wl,-S)
    ;;
  *-windows-msvc)
    # Paths there have two spellings. The linker writes the time otherwise.
    native="$(cygpath -w "$root")"
    native_home="$(cygpath -w "$cargo_home")"
    flags+=("--remap-path-prefix=${native}=/gesso" "--remap-path-prefix=${native_home}=/cargo" -Clink-arg=/Brepro)
    map=""
    ;;
esac

separator=$'\x1f'
CARGO_ENCODED_RUSTFLAGS="$(IFS="$separator"; echo "${flags[*]}")"
export SOURCE_DATE_EPOCH CARGO_ENCODED_RUSTFLAGS CARGO_INCREMENTAL=0 SQLX_OFFLINE=true
if [[ -n "$map" ]]; then export CFLAGS="${CFLAGS:-} ${map}"; fi
unset RUSTFLAGS
cargo build --release --locked --target "$target" -p gesso-server
