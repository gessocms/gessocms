#!/usr/bin/env bash
# Fail if the editor's initial JS (what index.html loads up front) or the
# separately loaded sign-in entry exceeds its gzipped size budget.
#
# Initial JS = every <script src> and <link rel="modulepreload"> in
# editor/dist/index.html, plus the chunks those files import statically.
# assets/signin.js is loaded on demand by main.tsx, so it has its own budget.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="${ROOT}/editor/dist"
# 15 KB gzipped for the initial bundle. Raise this on purpose when a feature needs more JS, and say
# why in the PR; do not let the bundle grow by accident.
MAX_BYTES="${EDITOR_JS_BUDGET_BYTES:-15360}"
SIGNIN_BUDGET="${SIGNIN_BUDGET_BYTES:-4096}"
SIGNIN="${DIST}/assets/signin.js"
INDEX="${DIST}/index.html"

if [[ ! -f "$INDEX" ]]; then
  echo "editor/dist/index.html is missing; run 'npm run build' in editor/ first" >&2
  exit 1
fi

# Map a URL found in a file to a path under dist (the app is served at /editor/).
to_path() { # <url> <dir of the referencing file>
  local url="${1%%[?#]*}"
  case "$url" in
    /editor/*) echo "${DIST}/${url#/editor/}" ;;
    /*) echo "${DIST}${url}" ;;
    http:* | https:* | //*) return 1 ;;
    *) realpath -m "$2/$url" ;;
  esac
}

# Files named by index.html: script src + modulepreload href.
mapfile -t html_refs < <(
  { grep -oE '<script[^>]*>' "$INDEX" | grep -oE 'src="[^"]+"' || true
    grep -oE '<link[^>]*>' "$INDEX" | grep 'modulepreload' | grep -oE 'href="[^"]+"' || true
  } | sed -E 's/^(src|href)="//; s/"$//'
)

declare -A seen=()
queue=()
for ref in "${html_refs[@]}"; do
  p="$(to_path "$ref" "$DIST")" || continue
  [[ "$p" == *.js ]] || continue
  queue+=("$p")
done

# Follow static imports (`from"./x.js"`, `import"./x.js"`), not import().
while ((${#queue[@]})); do
  f="${queue[0]}"
  queue=("${queue[@]:1}")
  [[ -n "${seen[$f]:-}" ]] && continue
  if [[ ! -f "$f" ]]; then
    echo "index.html references ${f#"$ROOT"/} but it does not exist" >&2
    exit 1
  fi
  seen[$f]=1
  while IFS= read -r spec; do
    [[ -n "$spec" ]] || continue
    queue+=("$(realpath -m "$(dirname "$f")/$spec")")
  done < <(grep -oE '(from|import) ?"\.{1,2}/[^"]+\.js"' "$f" | sed -E 's/^(from|import) ?"//; s/"$//' || true)
done

if ((${#seen[@]} == 0)); then
  echo "no JS files found for editor/dist/index.html" >&2
  exit 1
fi
if [[ -n "${seen[$SIGNIN]:-}" ]]; then
  echo "assets/signin.js is loaded up front; it must stay a separate on-demand entry" >&2
  exit 1
fi

total=0
echo "gzip -9 sizes (initial load):"
while IFS= read -r f; do
  size="$(gzip -c -9 "$f" | wc -c)"
  printf '  %8d  %s\n' "$size" "${f#"$ROOT"/}"
  total=$((total + size))
done < <(printf '%s\n' "${!seen[@]}" | sort)
printf '  %8d  total initial gzipped JS (budget %d)\n' "$total" "$MAX_BYTES"

status=0
if ((total > MAX_BYTES)); then
  echo "editor initial JS is ${total} bytes gzipped; budget is ${MAX_BYTES}" >&2
  status=1
fi

if [[ ! -f "$SIGNIN" ]]; then
  echo "editor/dist/assets/signin.js is missing" >&2
  exit 1
fi
signin_size="$(gzip -c -9 "$SIGNIN" | wc -c)"
printf '  %8d  assets/signin.js (loaded on demand; budget %d)\n' "$signin_size" "$SIGNIN_BUDGET"
if ((signin_size > SIGNIN_BUDGET)); then
  echo "assets/signin.js is ${signin_size} bytes gzipped; budget is ${SIGNIN_BUDGET}" >&2
  status=1
fi

exit "$status"
