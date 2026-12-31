#!/usr/bin/env bash
# One part of all Rust tests, so that several computers can share them:
#
#   test-part.sh <which part, from 1> <how many parts>
#
# The unit tests take nearly all of the time. Each part gets every nth of them, since
# neighbours take about as long as each other. The first part gets everything else too.
set -euo pipefail
part=$1
parts=$2
((part >= 1 && part <= parts))

# Always the whole workspace: with only some of its packages the dependencies can have
# other features, and cargo would compile all of it again.
unit=(cargo test --workspace --lib --locked)
if ((part == 1)); then cargo test --workspace --locked --no-run; else "${unit[@]}" --no-run; fi

all="$("${unit[@]}" -- --list --format terse | sed -n 's/: test$//p')"
total="$(wc -l <<<"$all")"
mine="$(awk -v part="$part" -v parts="$parts" 'NR % parts == part - 1' <<<"$all")"
echo "part $part of $parts: $(($(wc -l <<<"$mine"))) of $((total)) unit tests"
((total > 1000))
# A name that two crates have runs in both of them.
# shellcheck disable=SC2086 # a name has no spaces
"${unit[@]}" --no-fail-fast -- --exact $mine

if ((part == 1)); then
  cargo test --workspace --bins --test '*' --locked --no-fail-fast
  cargo test --workspace --doc --locked
fi
