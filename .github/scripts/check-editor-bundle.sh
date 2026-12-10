#!/usr/bin/env bash
# Fail if the editor's initial JS (what index.html loads up front) or a
# separately loaded on-demand entry exceeds its gzipped size budget.
#
# Initial JS = every <script src> and <link rel="modulepreload"> in
# editor/dist/index.html, plus the chunks those files import statically.
# assets/signin.js is loaded on demand by main.tsx (only when nobody is signed
# in). assets/design.js is loaded on demand by the Design tab. Those two are
# the only assets an initial file may load at runtime.
#
# Runtime loads are detected by scanning every initial file for:
#   - import(...) calls: a plain string/template literal must resolve to
#     assets/signin.js or assets/design.js; any other specifier (a variable, a
#     concatenation, a literal that names another file) fails, since it cannot
#     be vouched for.
#     Each import( must also be parseable (no nested parentheses in its
#     argument), otherwise the script fails rather than guess.
#   - import.meta.url (new URL(..., import.meta.url) asset/worker loads) and
#     Vite's preload helper (__vitePreload / __vite__mapDeps), which load files
#     named in dependency lists.
# Not detectable: a URL assembled at runtime and passed to fetch() or inserted
# as a <script>; the minified output has no reliable shape for that. Code review
# must keep such loads out of the initial entry.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DIST="${ROOT}/editor/dist"
# 15 KB gzipped for the initial bundle. Raise this on purpose when a feature needs more JS, and say
# why in the PR; do not let the bundle grow by accident.
MAX_BYTES="${EDITOR_JS_BUDGET_BYTES:-15360}"
SIGNIN_BUDGET="${SIGNIN_BUDGET_BYTES:-4096}"
DESIGN_BUDGET="${DESIGN_BUDGET_BYTES:-16384}"
SIGNIN="${DIST}/assets/signin.js"
DESIGN="${DIST}/assets/design.js"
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
if [[ -n "${seen[$DESIGN]:-}" ]]; then
  echo "assets/design.js is loaded up front; it must stay a separate on-demand entry" >&2
  exit 1
fi

status=0

# Fail on any runtime load of a dist asset other than signin.js / design.js (see header).
call_re='(^|[^A-Za-z0-9_$.])import[[:space:]]*\('
lit_re="^([\"'\`])([^\"'\`\$]+)\1\$"
for f in "${!seen[@]}"; do
  rel="${f#"$ROOT"/}"
  n_all="$(grep -oE "$call_re" "$f" | wc -l || true)"
  n_ok=0
  while IFS= read -r call; do
    [[ -n "$call" ]] || continue
    n_ok=$((n_ok + 1))
    arg="${call#*(}"
    arg="${arg%)}"
    arg="${arg//[[:space:]]/}"
    if [[ "$arg" =~ $lit_re ]]; then
      spec="${BASH_REMATCH[2]}"
      target="$(to_path "$spec" "$(dirname "$f")" || true)"
      [[ "$target" == "$SIGNIN" || "$target" == "$DESIGN" ]] && continue
      echo "${rel} loads ${spec} at runtime; only assets/signin.js and assets/design.js may be loaded on demand" >&2
    else
      echo "${rel} has a dynamic import with a non-literal specifier: import(${arg})" >&2
    fi
    status=1
  done < <(grep -oE "${call_re}[^()]*\)" "$f" | sed -E 's/^[^i]*//' || true)
  if ((n_ok != n_all)); then
    echo "${rel} has an import( call this check cannot parse" >&2
    status=1
  fi
  if grep -qE 'import\.meta\.url|__vitePreload|__vite__mapDeps' "$f"; then
    echo "${rel} uses import.meta.url or the Vite preload helper, which load assets at runtime" >&2
    status=1
  fi
done

total=0
echo "gzip -9 sizes (initial load):"
while IFS= read -r f; do
  size="$(gzip -c -9 "$f" | wc -c)"
  printf '  %8d  %s\n' "$size" "${f#"$ROOT"/}"
  total=$((total + size))
done < <(printf '%s\n' "${!seen[@]}" | sort)
printf '  %8d  total initial gzipped JS (budget %d)\n' "$total" "$MAX_BYTES"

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

if [[ ! -f "$DESIGN" ]]; then
  echo "editor/dist/assets/design.js is missing" >&2
  exit 1
fi
design_size="$(gzip -c -9 "$DESIGN" | wc -c)"
printf '  %8d  assets/design.js (loaded on demand; budget %d)\n' "$design_size" "$DESIGN_BUDGET"
if ((design_size > DESIGN_BUDGET)); then
  echo "assets/design.js is ${design_size} bytes gzipped; budget is ${DESIGN_BUDGET}" >&2
  status=1
fi

exit "$status"
