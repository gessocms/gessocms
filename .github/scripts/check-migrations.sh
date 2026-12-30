#!/usr/bin/env bash
# Every database remembers the text of the migrations it ran, and does not open
# with a program that has another text under the same number. So what is on main
# never changes, and a new migration comes after all of them.
#
#   check-migrations.sh [commit to compare with, default origin/main]
set -euo pipefail

before="${1:-origin/main}"
folder=crates/gesso-db/migrations

git rev-parse --verify --quiet "${before}^{commit}" >/dev/null || {
  echo "::error::${before} is not here, so nobody can tell which migrations are published."
  exit 1
}
# Where this branch began: what came to main since is not missing here.
base="$(git merge-base "$before" HEAD)"
failed=0
while IFS=$'\t' read -r kind file; do
  [[ -n "$kind" && "$kind" != A ]] || continue
  echo "::error file=${file}::${file} is published and must stay as it is. Write a new migration."
  failed=1
done < <(git diff --name-status --no-renames "$base" HEAD -- "$folder")

published="$(git ls-tree --name-only "$base" "$folder/" | sed 's|.*/||' | sort)"
last="$(tail -n 1 <<<"$published")"
while read -r file; do
  if [[ -n "$file" && "${file%%_*}" < "${last%%_*}" || "${file%%_*}" == "${last%%_*}" ]]; then
    echo "::error file=${folder}/${file}::${file} comes before ${last}, which is published. Give it the next number."
    failed=1
  fi
done < <(git diff --name-only --no-renames --diff-filter=A "$base" HEAD -- "$folder" | sed 's|.*/||')
[[ "$failed" == 0 ]] || exit 1
echo "$(grep -c . <<<"$published") published migrations are as they were"
