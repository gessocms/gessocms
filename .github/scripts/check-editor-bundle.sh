#!/usr/bin/env bash
# Fail if the built editor JS exceeds the gzipped size budget.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="${ROOT}/editor/dist"
# ~15 KB gzipped (the editor is ~8.4 KB today). Raise this on purpose when a feature needs more JS, and say
# why in the PR; do not let the bundle grow by accident.
MAX_BYTES="${EDITOR_JS_BUDGET_BYTES:-15360}"

if [[ ! -d "$DIST" ]]; then
  echo "editor/dist is missing; run 'npm run build' in editor/ first" >&2
  exit 1
fi

mapfile -t files < <(find "$DIST" -type f -name '*.js' | sort)
if [[ ${#files[@]} -eq 0 ]]; then
  echo "no .js files under editor/dist" >&2
  exit 1
fi

total=0
echo "gzip -9 sizes:"
for f in "${files[@]}"; do
  size="$(gzip -c -9 "$f" | wc -c)"
  printf '  %8d  %s\n' "$size" "${f#"$ROOT"/}"
  total=$((total + size))
done
printf '  %8d  total gzipped JS (budget %d)\n' "$total" "$MAX_BYTES"

if (( total > MAX_BYTES )); then
  echo "editor JS bundle is ${total} bytes gzipped; budget is ${MAX_BYTES}" >&2
  exit 1
fi
