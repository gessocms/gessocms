#!/usr/bin/env bash
# Print the section of CHANGELOG.md for one version, and how to check the files.
# A pre-release without a section of its own shows what is not released yet.
#
#   release-notes.sh <version>
set -euo pipefail

version="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"

section() {
  awk -v name="$1" '
    /^## / { inside = index($0, "## [" name "]") == 1; next }
    /^\[[^]]*\]: / { inside = 0 }
    inside { print }
  ' "$root/CHANGELOG.md"
}

text="$(section "$version")"
if [[ -z "${text//[[:space:]]/}" && "$version" == *-* ]]; then
  text="$(section Unreleased)"
fi
if [[ -z "${text//[[:space:]]/}" ]]; then
  echo "CHANGELOG.md has no section for ${version}" >&2
  exit 1
fi
# On the page of a release every line break shows, so a paragraph becomes one
# line. A link into the repository leads to the file as it was at this tag.
printf '%s\n' "$text" | awk '
  function out() { if (line != "") print line; line = "" }
  /^```/ { out(); code = !code; print; next }
  code { print; next }
  /^[[:space:]]*$/ { out(); print ""; next }
  /^(#|\|)/ { out(); print; next }
  /^[[:space:]]*([-*]|[0-9]+\.) / { out(); line = $0; next }
  { sub(/^[[:space:]]+/, ""); line = line == "" ? $0 : line " " $0 }
  END { out() }
' | sed -E "s#\]\(([A-Za-z][A-Za-z0-9._/-]*(\#[^)]*)?)\)#](https://github.com/gessocms/gessocms/blob/v${version}/\1)#g"
cat <<EOF

### Check what you downloaded

\`install.sh\` and Homebrew check the checksum. \`install.sh\` also checks the signature, if [cosign](https://docs.sigstore.dev) is installed. Neither checks the attestations, which say where the files were built. By hand:

\`\`\`sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify gesso-x86_64-unknown-linux-musl --repo gessocms/gessocms
gh attestation verify oci://ghcr.io/gessocms/gessocms:v${version} --repo gessocms/gessocms
\`\`\`

\`gesso.cdx.json\` lists the crates and npm packages that are inside the program (CycloneDX).
EOF
