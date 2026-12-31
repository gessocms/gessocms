#!/usr/bin/env bash
# The tests of the server that touch files, paths and locks, for the systems that
# are not Linux. Several computers can share them:
#
#   test-files.sh <which part, from 1> <how many parts>
set -euo pipefail
part=$1
parts=$2

tests=(cargo test -p gesso-server --lib --locked --)
# Neighbours take about as long as each other, so each part gets every nth one.
names="$("${tests[@]}" --list --format terse backup:: config:: datadir:: startup:: publish:: |
  tr -d '\r' | sed -n 's/: test$//p' | awk -v part="$part" -v parts="$parts" 'NR % parts == part - 1')"
count="$(wc -w <<<"$names")"
echo "part $part of $parts: $((count)) tests"
((count > 0))
# shellcheck disable=SC2086 # a name has no spaces
"${tests[@]}" --exact $names
