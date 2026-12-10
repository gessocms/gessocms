#!/usr/bin/env bash
# Fail if the editor's initial JS (what index.html loads up front) or a
# separately loaded on-demand entry exceeds its gzipped size budget.
#
# Initial JS = every <script src> and <link rel="modulepreload"> in
# editor/dist/index.html, plus the chunks those files import statically.
# ON_DEMAND entries are loaded by URL from the main bundle. They are the only
# assets an initial file may load at runtime.
#
# Runtime loads are detected by scanning every initial file for:
#   - import(...) calls: a plain string/template literal must resolve to an
#     ON_DEMAND asset; any other specifier (a variable, a concatenation, a
#     literal that names another file) fails, since it cannot be vouched for.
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
# name:budget — one line per on-demand entry (alphabetical).
ON_DEMAND=(
  "content:${CONTENT_BUDGET_BYTES:-12288}"
  "design:${DESIGN_BUDGET_BYTES:-6144}"
  "frame:${FRAME_BUDGET_BYTES:-4096}"
  "signin:${SIGNIN_BUDGET_BYTES:-4096}"
)
INDEX="${DIST}/index.html"

if [[ ! -f "$INDEX" ]]; then
  echo "editor/dist/index.html is missing; run 'npm run build' in editor/ first" >&2
  exit 1
fi

declare -A ON_PATH=()
declare -A ON_BUDGET=()
for spec in "${ON_DEMAND[@]}"; do
  name="${spec%%:*}"
  budget="${spec##*:}"
  ON_PATH[$name]="${DIST}/assets/${name}.js"
  ON_BUDGET[$name]="$budget"
done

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

is_on_demand() {
  local p="$1"
  local n
  for n in "${!ON_PATH[@]}"; do
    [[ "$p" == "${ON_PATH[$n]}" ]] && return 0
  done
  return 1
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
for n in "${!ON_PATH[@]}"; do
  if [[ -n "${seen[${ON_PATH[$n]}]:-}" ]]; then
    echo "assets/${n}.js is loaded up front; it must stay a separate on-demand entry" >&2
    exit 1
  fi
done

status=0

# Fail on any runtime load of a dist asset other than ON_DEMAND (see header).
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
      is_on_demand "$target" && continue
      echo "${rel} loads ${spec} at runtime; only on-demand entries may be loaded that way" >&2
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

while IFS= read -r n; do
  f="${ON_PATH[$n]}"
  if [[ ! -f "$f" ]]; then
    echo "editor/dist/assets/${n}.js is missing" >&2
    exit 1
  fi
  size="$(gzip -c -9 "$f" | wc -c)"
  budget="${ON_BUDGET[$n]}"
  printf '  %8d  assets/%s.js (loaded on demand; budget %d)\n' "$size" "$n" "$budget"
  if ((size > budget)); then
    echo "assets/${n}.js is ${size} bytes gzipped; budget is ${budget}" >&2
    status=1
  fi
done < <(printf '%s\n' "${!ON_PATH[@]}" | sort)

exit "$status"
