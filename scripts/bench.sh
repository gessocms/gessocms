#!/usr/bin/env bash
# Reproducible performance runner: render, HTTP, publishing and search suites, optional Criterion,
# editor JS/CSS gzip budgets. Writes Markdown and JSON summaries.
#
#   scripts/bench.sh --mode ci
#   scripts/bench.sh --mode full --out target/perf
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

MODE="ci"
OUT="${GESSO_BENCH_OUT:-$ROOT/target/perf}"
RUN_EDITOR=1
RUN_CRITERION=0

usage() {
  cat <<'EOF'
Usage: scripts/bench.sh [--mode ci|full] [--out DIR] [--skip-editor] [--criterion]

  --mode ci       Fast speed gate (default). Custom suites + bundle budgets.
  --mode full     More samples. Also runs Criterion render benches.
  --out DIR       Write summary.md and summary.json here (default: target/perf).
  --skip-editor   Do not build the editor or check bundle size.
  --criterion     Run cargo bench -p gesso-render --bench render even in ci.

  GESSO_BENCH_DATA=DIR  Keep the data of the suites there. In memory (/dev/shm on Linux)
                        the numbers are those of Gesso, without the disk.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --mode) MODE="${2:-}"; shift 2 ;;
    --mode=*) MODE="${1#--mode=}"; shift ;;
    --out) OUT="${2:-}"; shift 2 ;;
    --out=*) OUT="${1#--out=}"; shift ;;
    --skip-editor) RUN_EDITOR=0; shift ;;
    --criterion) RUN_CRITERION=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage; exit 2 ;;
  esac
done

if [[ "$MODE" != "ci" && "$MODE" != "full" ]]; then
  echo "--mode must be ci or full" >&2
  exit 2
fi
if [[ "$MODE" == "full" ]]; then
  RUN_CRITERION=1
fi

mkdir -p "$OUT"
# Each suite runs in the folder of its crate.
OUT="$(cd "$OUT" && pwd)"
HOST="$(uname -srm 2>/dev/null || echo unknown)"
RUSTC="$(rustc -V 2>/dev/null || echo rustc-unknown)"
COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
if [[ -n "$(git status --porcelain 2>/dev/null)" ]]; then COMMIT="$COMMIT with changes"; fi
STARTED_UNIX="$(date +%s)"
STARTED_UTC="$(date -u +"%Y-%m-%dT%H:%M:%SZ")"

echo "==> GessoCMS bench ($MODE)  $STARTED_UTC"
echo "    host  $HOST"
echo "    rustc $RUSTC"
echo "    code  $COMMIT"
echo "    out   $OUT"

if [[ "$RUN_EDITOR" == 1 ]]; then
  echo "==> editor build + JS/CSS gzip budgets"
  if [[ ! -d "$ROOT/editor/node_modules" ]]; then
    (cd "$ROOT/editor" && npm ci)
  fi
  (cd "$ROOT/editor" && npm run build)
  set +e
  BUNDLE_LOG="$OUT/bundle.txt"
  bash "$ROOT/scripts/check-editor-bundle.sh" | tee "$BUNDLE_LOG"
  BUNDLE_STATUS=${PIPESTATUS[0]}
  set -e
else
  BUNDLE_STATUS=0
  BUNDLE_LOG=""
  echo "==> skipping editor bundle check"
fi

echo "==> build all suites"
SUITES=("suite render" "http http" "publish publish" "search search")
# All in one, so that cargo builds the crates once, and the suites side by side. The
# packages are named each time: other packages can mean other features, and another build.
PACKAGES=(-p gesso-render -p gesso-server)
NAMES=()
for one in "${SUITES[@]}"; do NAMES+=(--bench "${one% *}"); done
cargo bench "${PACKAGES[@]}" "${NAMES[@]}" --locked --no-run
sync

# How long the disk alone takes to keep 20 KB. Each save and each publish waits for that at least once.
python3 - "${GESSO_BENCH_DATA:-${TMPDIR:-/tmp}}" "${TMPDIR:-/tmp}" <<'PY'
import os, sys, tempfile, time
for name, folder in zip(("data of the suites", "disk"), sys.argv[1:]):
    os.makedirs(folder, exist_ok=True)
    took = []
    with tempfile.TemporaryFile(dir=folder) as file:
        for _ in range(500):
            began = time.perf_counter()
            file.write(b"x" * 20_000)
            file.flush()
            os.fsync(file.fileno())
            took.append((time.perf_counter() - began) * 1000)
    took.sort()
    print(f"    {name} ({folder}): 20 KB kept in {took[250]:.2f} ms, p99 {took[495]:.2f} ms, longest {took[-1]:.2f} ms")
PY

for one in "${SUITES[@]}"; do
  read -r bench name <<<"$one"
  echo "==> $name suite"
  TMPDIR="${GESSO_BENCH_DATA:-${TMPDIR:-/tmp}}" cargo bench "${PACKAGES[@]}" --bench "$bench" --locked -- --mode "$MODE" --json-out "$OUT/$name.json"
done

if [[ "$RUN_CRITERION" == 1 ]]; then
  echo "==> Criterion render benches"
  if [[ "$MODE" == "ci" ]]; then
    export GESSO_BENCH_QUICK=1
  fi
  cargo bench -p gesso-render --bench render --locked -- --output-format bencher | tee "$OUT/criterion.txt"
  unset GESSO_BENCH_QUICK || true
fi

python3 - "$OUT" "$MODE" "$HOST" "$RUSTC" "$STARTED_UTC" "$STARTED_UNIX" "$BUNDLE_STATUS" "$BUNDLE_LOG" "$COMMIT" <<'PY'
import json, os, re, sys, time
from pathlib import Path

out, mode, host, rustc, started_utc, started_unix, bundle_status, bundle_log, commit = sys.argv[1:10]
out = Path(out)
measurements = []
for name in ("render.json", "http.json", "publish.json", "search.json"):
    path = out / name
    if path.exists():
        data = json.loads(path.read_text())
        measurements.extend(data.get("measurements") or [])

bundle = {"checked": False}
if bundle_log:
    text = Path(bundle_log).read_text()
    bundle["checked"] = True
    bundle["ok"] = bundle_status == "0"
    bundle["log"] = text
    js = re.search(r"total initial gzipped JS \(budget (\d+)\)", text)
    css = re.search(r"total initial gzipped CSS \(budget (\d+)\)", text)
    js_total = re.search(r"^\s+(\d+)\s+total initial gzipped JS", text, re.M)
    css_total = re.search(r"^\s+(\d+)\s+total initial gzipped CSS", text, re.M)
    if js and js_total:
        bundle["js_gzip_bytes"] = int(js_total.group(1))
        bundle["js_budget_bytes"] = int(js.group(1))
    if css and css_total:
        bundle["css_gzip_bytes"] = int(css_total.group(1))
        bundle["css_budget_bytes"] = int(css.group(1))

process = {}
http_path = out / "http.json"
if http_path.exists():
    process = json.loads(http_path.read_text()).get("process") or {}

summary = {
    "suite": "gessocms",
    "mode": mode,
    "generated_at": started_utc,
    "generated_at_unix": int(started_unix),
    "host": host,
    "rustc": rustc,
    "commit": commit,
    "measurements": measurements,
    "bundle": bundle,
    "process": process,
}

failed = [m["name"] for m in measurements if m.get("ok") is False]
if bundle.get("checked") and not bundle.get("ok"):
    failed.append("editor_bundle")
summary["ok"] = not failed
summary["failed"] = failed

(out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")

def ms(ns):
    ns = ns or 0
    return f"{ns:.0f} ns" if ns < 1000 else f"{ns / 1_000_000:.3f} ms"

lines = [
    f"# GessoCMS performance ({mode})",
    "",
    f"- generated: `{started_utc}`",
    f"- host: `{host}`",
    f"- rustc: `{rustc}`",
    f"- commit: `{commit}`",
    f"- gate: **{'pass' if summary['ok'] else 'FAIL'}**",
    "",
    "## Measurements",
    "",
    "| name | n | p50 | p95 | p99 | mean | rps | budget p99 | ok |",
    "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |",
]
for m in measurements:
    budget = "—" if m.get("budget_p99_ns") is None else ms(m["budget_p99_ns"])
    ok = "yes" if m.get("ok") else "NO"
    rps = m.get("throughput_rps") or 0
    lines.append(
        f"| `{m['name']}` | {m.get('samples', 0)} | {ms(m.get('p50_ns'))} | {ms(m.get('p95_ns'))} | {ms(m.get('p99_ns'))} | {ms(m.get('mean_ns'))} | {rps:.0f} | {budget} | {ok} |"
    )

if process:
    lines += ["", "## Process", ""]
    if "cold_start_ns" in process:
        lines.append(f"- cold start (connect + first `/healthz`): {ms(process['cold_start_ns'])}")
    if "rss_bytes" in process:
        lines.append(
            f"- RSS after warmup: {process['rss_bytes'] // 1024} KiB "
            f"(budget {process.get('rss_budget_bytes', 0) // 1024} KiB, "
            f"{'ok' if process.get('rss_ok') else 'FAIL'})"
        )

if bundle.get("checked"):
    lines += ["", "## Editor bundle", ""]
    if "js_gzip_bytes" in bundle:
        lines.append(
            f"- initial JS gzip -9: **{bundle['js_gzip_bytes']}** bytes "
            f"(budget {bundle['js_budget_bytes']})"
        )
    if "css_gzip_bytes" in bundle:
        lines.append(
            f"- initial CSS gzip -9: **{bundle['css_gzip_bytes']}** bytes "
            f"(budget {bundle['css_budget_bytes']})"
        )
    lines.append(f"- budget check: **{'pass' if bundle.get('ok') else 'FAIL'}**")

lines += ["", "Re-run with `scripts/bench.sh --mode " + mode + "`.", ""]
(out / "summary.md").write_text("\n".join(lines))
print((out / "summary.md").read_text())
if failed:
    print("FAILED:", ", ".join(failed), file=sys.stderr)
    sys.exit(1)
PY
