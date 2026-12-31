#!/usr/bin/env bash
# Says "program=false" when a pull request only changes what is not in the program:
# the website, the docs, the comparison with other systems and the browser tests.
# Everything that is not on the list counts as part of the program.
#
#   what-changed.sh [<from> <to>]   without them always "program=true"
set -euo pipefail
program=true
if [[ $# == 2 ]]; then
  # Without --no-renames a file that moves out of the program would not be named.
  files="$(git diff --name-only --no-renames "$1" "$2")"
  if [[ -n "$files" ]] && ! grep -qvE '^(website|docs-site|docs|bench|e2e)/|^[^/]+\.md$' <<<"$files"; then
    program=false
  fi
fi
echo "program=$program"
