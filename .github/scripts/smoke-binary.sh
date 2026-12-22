#!/usr/bin/env bash
# Start a built gesso binary the way a new user would, and check that it works:
# version, first start, editor page and script, second start on the same data,
# backup and restore. Runs on Linux, macOS and Windows (Git Bash).
#
#   smoke-binary.sh <path to gesso> [expected version]
#
# SMOKE_PORT (default 4848) must be free.
set -euo pipefail

bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
want="${2:-}"
port="${SMOKE_PORT:-4848}"
base="http://127.0.0.1:${port}"
work="$(mktemp -d)"
# A space and a character that needs escaping in a URL.
data="${work}/my data #1"
pid=""

stop() {
  [[ -n "$pid" ]] || return 0
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=""
}
finish() {
  code=$?
  stop
  if ((code)); then
    echo "smoke test failed; server log:" >&2
    cat "${work}/server.log" >&2 2>/dev/null || true
  fi
  rm -rf "$work"
  exit "$code"
}
trap finish EXIT

start() {
  "$bin" --addr "127.0.0.1:${port}" --data-dir "$data" >>"${work}/server.log" 2>&1 &
  pid=$!
  for _ in $(seq 60); do
    if "$bin" --healthcheck --addr "127.0.0.1:${port}" >/dev/null 2>&1; then return 0; fi
    kill -0 "$pid" 2>/dev/null || { echo "gesso stopped" >&2; return 1; }
    sleep 0.5
  done
  echo "gesso did not become healthy" >&2
  return 1
}

version="$("$bin" --version | tr -d '\r')"
echo "$version"
if [[ -n "$want" && "$version" != "gesso ${want}" ]]; then
  echo "expected gesso ${want}" >&2
  exit 1
fi

start
[[ "$(curl -fsS "${base}/healthz")" == "ok" ]]
page="$(curl -fsS "${base}/editor/")"
script="$(grep -oE '/editor/assets/index-[^"]+\.js' <<<"$page" | head -n 1 || true)"
if [[ -n "$script" ]]; then
  type="$(curl -fsS -o /dev/null -w '%{content_type}' "${base}${script}")"
  [[ "$type" == *javascript* ]] || { echo "${script} is served as ${type}" >&2; exit 1; }
elif [[ -z "${SMOKE_NO_EDITOR:-}" ]]; then
  echo "the editor is not in this binary" >&2
  exit 1
fi
stop

start
stop

"$bin" --data-dir "$data" backup --out "${work}/snap.tar.gz"
"$bin" --data-dir "$data" restore --yes "${work}/snap.tar.gz"
start
[[ "$(curl -fsS "${base}/healthz")" == "ok" ]]
echo "smoke test passed"
