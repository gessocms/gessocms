#!/usr/bin/env bash
# Actions are named by commit, images by digest, and so is the program that
# reads a Dockerfile if one is asked for. A tag can be moved to other code, these
# cannot. What has no fixed version is listed in SECURITY.md.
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
done < <(grep -rnE '^[[:space:]]*(- )?uses:' .github/workflows .github/actions)

while IFS=: read -r file line text; do
  # An earlier stage of the same file, an image that is built here, or none at all.
  [[ "$text" =~ (gessocms/gessocms|gesso:|bench/[a-z-]+:|\$\{|FROM[[:space:]]+(scratch$|builder[[:space:]])) ]] && continue
  [[ "$text" == *"@sha256:"* ]] || complain "${file}:${line}: name the image by its digest"
done < <(
  find Dockerfile deploy bench \( -name '*.y*ml' -o -name 'Dockerfile*' -o -name '*.Dockerfile' \) -not -path '*/node_modules/*' -not -path 'bench/out/*' -print0 2>/dev/null |
    xargs -0 grep -nHE '^[[:space:]]*(image:|FROM )'
)

while IFS=: read -r file line text; do
  [[ "$text" == *"@sha256:"* ]] || complain "${file}:${line}: leave the syntax line out, or name the image by its digest"
done < <(
  find Dockerfile deploy bench \( -name 'Dockerfile*' -o -name '*.Dockerfile' \) -not -path '*/node_modules/*' -not -path 'bench/out/*' -print0 2>/dev/null |
    xargs -0 grep -niHE '^#[[:space:]]*syntax[[:space:]]*='
)

for file in .github/workflows/*.yml; do
  grep -qE '^permissions:' "$file" || complain "${file}: say which rights the jobs have"
done
((bad == 0)) && echo "actions and images are pinned"
exit "$bad"
