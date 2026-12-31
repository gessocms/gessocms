#!/usr/bin/env bash
# One part of all Rust tests, so that several computers can share them:
#
#   test-part.sh <which part, from 1> <how many parts>
#
# The unit tests of the server take nearly all of the time. Each part gets every nth
# of them, since neighbours take about as long as each other. The first part gets
# everything else too.
set -euo pipefail
part=$1
parts=$2
((part >= 1 && part <= parts))

# The first part builds everything at once, which is faster than one after the other.
if ((part == 1)); then cargo test --workspace --locked --no-run; fi

list=(cargo test -p gesso-server --lib --locked --)
all="$("${list[@]}" --list --format terse | sed -n 's/: test$//p')"
total="$(wc -l <<<"$all")"
mine="$(awk -v part="$part" -v parts="$parts" 'NR % parts == part - 1' <<<"$all")"
echo "part $part of $parts: $(($(wc -l <<<"$mine"))) of $((total)) tests of the server"
((total > 1000))
# shellcheck disable=SC2086 # a name has no spaces
"${list[@]}" --exact $mine

if ((part == 1)); then
  cargo test --workspace --exclude gesso-server --locked
  cargo test -p gesso-server --test '*' --locked
  cargo test -p gesso-server --doc --locked
fi
