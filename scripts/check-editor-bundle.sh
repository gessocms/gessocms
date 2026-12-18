#!/usr/bin/env bash
# User-facing wrapper around the editor JS/CSS gzip budget check.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec bash "${ROOT}/.github/scripts/check-editor-bundle.sh" "$@"
