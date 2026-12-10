#!/usr/bin/env bash
# Pin gitleaks and scan the git history. Uses the MIT-licensed CLI instead of
# gitleaks-action, which requires a commercial license for GitHub orgs.
set -euo pipefail

VERSION="8.30.1"
ARCHIVE="gitleaks_${VERSION}_linux_x64.tar.gz"
SHA256="551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb"
URL="https://github.com/gitleaks/gitleaks/releases/download/v${VERSION}/${ARCHIVE}"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -sSLf -o "${tmp}/${ARCHIVE}" "$URL"
echo "${SHA256}  ${tmp}/${ARCHIVE}" | sha256sum -c -
tar -xzf "${tmp}/${ARCHIVE}" -C "$tmp" gitleaks

"${tmp}/gitleaks" detect --source . --verbose --redact --no-banner
