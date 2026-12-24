#!/usr/bin/env bash
# Everything that is loaded from elsewhere has a fixed version: actions by
# commit, images by digest. A tag can be moved to other code, these cannot.
set -euo pipefail
cd "$(dirname "$0")/../.."

bad=0
complain() {
  echo "::error::$1"
  bad=1
}

while IFS=: read -r file line text; do
  [[ "$text" =~ uses:[[:space:]]+\./ ]] && continue
  [[ "$text" =~ uses:[[:space:]]+[^@[:space:]]+@[0-9a-f]{40}[[:space:]]+#[[:space:]] ]] ||
    complain "${file}:${line}: name the action by its full commit, with the version as a comment"
done < <(grep -rnE '^[[:space:]]*(- )?uses:' .github/workflows)

while IFS=: read -r file line text; do
  # An earlier stage of the same file, or an image that is built here.
  [[ "$text" =~ (gessocms/gessocms|gesso:|bench/[a-z-]+:|\$\{) ]] && continue
  [[ "$text" == *"@sha256:"* ]] || complain "${file}:${line}: name the image by its digest"
done < <(
  find Dockerfile deploy bench \( -name '*.y*ml' -o -name 'Dockerfile*' -o -name '*.Dockerfile' \) -not -path '*/node_modules/*' -print0 2>/dev/null |
    xargs -0 grep -nHE '^[[:space:]]*(image:|FROM )'
)

for file in .github/workflows/*.yml; do
  grep -qE '^permissions:' "$file" || complain "${file}: say which rights the jobs have"
done
((bad == 0)) && echo "everything is pinned"
exit "$bad"
