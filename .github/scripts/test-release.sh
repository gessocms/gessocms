#!/usr/bin/env bash
# Try the rules of a release on this computer: which tags are accepted, and that
# nothing that is published changes. "gh", "docker" and the remote are stand-ins.
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

# expect <ok|fail> <text in the output> <name> <command...>
expect() {
  local want="$1" text="$2" name="$3" got=ok
  shift 3
  "$@" > "$work/out" 2>&1 || got=fail
  if [[ "$got" == "$want" && "$(cat "$work/out")" == *"$text"* ]]; then
    echo "ok $name"
  else
    echo "FAILED $name: $got" >&2
    cat "$work/out" >&2
    failures=$((failures + 1))
  fi
}
same() {
  if [[ "$2" == "$3" ]]; then echo "ok $1"; else
    echo "FAILED $1: '$2' is not '$3'" >&2
    failures=$((failures + 1))
  fi
}
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

echo "-- migrations"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@localhost GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@localhost
old="$work/migrations"
git init -q -b main "$old"
folder="$old/crates/gesso-db/migrations"
mkdir -p "$folder"
echo one > "$folder/0001_a.sql"
echo two > "$folder/0003_c.sql"
git -C "$old" add . && git -C "$old" commit -q -m before
migrations() { (cd "$old" && git add . && git commit -q --allow-empty -m next && bash "$scripts/check-migrations.sh" "${1:-main~1}"; code=$?; git reset -q --hard main~1; exit $code); }
expect ok "2 published" "nothing new" migrations
echo new > "$folder/0004_d.sql"
expect ok "2 published" "a new one" migrations
echo other > "$folder/0001_a.sql"
expect fail "0001_a.sql" "a changed one" migrations
rm "$folder/0003_c.sql"
expect fail "0003_c.sql" "a deleted one" migrations
mv "$folder/0003_c.sql" "$folder/0004_c.sql"
expect fail "0003_c.sql" "a renamed one" migrations
echo late > "$folder/0002_b.sql"
expect fail "0002_b.sql" "a number before the last" migrations
expect fail "not here" "an unknown commit" migrations 1111111111111111111111111111111111111111

echo "-- tags"
repo="$work/repo"
git init -q -b main "$repo"
tag_check() { (cd "$repo" && bash "$scripts/check-tag.sh" "$1" "$2" "${3:-main}"); }
commit() { git -C "$repo" commit -q --allow-empty -m "$1"; }
commit one
git -C "$repo" tag v1.0.0
expect ok "on main" "a commit of main" tag_check v1.0.0 1.0.0
expect fail "does not match" "another version" tag_check v1.0.0 1.0.1
expect fail "nobody can tell" "a clone without main" tag_check v1.0.0 1.0.0 origin/main
commit two
expect fail "was moved" "not the commit that is built" tag_check v1.0.0 1.0.0
git -C "$repo" checkout -q v1.0.0
expect ok "on main" "an older commit of main" tag_check v1.0.0 1.0.0
git -C "$repo" checkout -q -b side
commit side
git -C "$repo" tag -a -m side v1.0.1
expect fail "is not on main" "a commit beside main" tag_check v1.0.1 1.0.1

echo "-- files"
mkdir "$work/bin"
cat > "$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
# A release is the folder $HUB.
set -euo pipefail
echo "$2" >> "$HUB.log"
case "$2" in
  view)
    [[ ! -f "$HUB.down" ]] || { echo "connection refused" >&2; exit 1; }
    [[ -d "$HUB" ]] || { echo "release not found" >&2; exit 1; }
    ls "$HUB" ;;
  download) cp "$HUB/SHA256SUMS" "$7/" ;;
  create | upload)
    clobber=0
    [[ "$*" != *--clobber* ]] || clobber=1
    mkdir -p "$HUB"
    for file in "$@"; do
      [[ "$file" == */* && -f "$file" && "$file" != *notes.md ]] || continue
      [[ ! -e "$HUB/$(basename "$file")" || "$clobber" == 1 ]] || { echo "asset exists" >&2; exit 1; }
      cp "$file" "$HUB/"
    done ;;
esac
STUB
chmod 755 "$work/bin/gh"
export HUB="$work/hub"
echo notes > "$work/notes.md"
build() { # <text in the programs> <target...>
  local text="$1" name
  shift
  rm -rf "$work/dist"
  mkdir "$work/dist"
  for name in "$@"; do
    echo "$name $text" > "$work/dist/gesso-$name"
    (cd "$work/dist" && sha256 "gesso-$name" > "gesso-$name.sha256")
  done
  echo '{}' > "$work/dist/gesso.cdx.json"
  bash "$scripts/release-files.sh" "$work/dist" 1.2.3 > /dev/null
  echo "signed $*" > "$work/dist/SHA256SUMS.sigstore.json"
}
release() { PATH="$work/bin:$PATH" bash "$scripts/publish-release.sh" "$1" v1.2.3 "$work/dist" "$work/notes.md"; }
some="aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl"
all="$some aarch64-unknown-linux-musl"
# shellcheck disable=SC2086
{
  build first $some
  expect ok "nothing that is published" "a new release" release check
  release upload > /dev/null
  same "no lists of single files" "$(find "$HUB" -name '*.sha256')" ""
  same "no formula without all files" "$(find "$HUB" -name gesso.rb)" ""

  build first $all
  expect ok "nothing that is published" "a target that was missing" release check
  expect ok "" "it is added" release upload
  same "all is there and matches" "$(cd "$HUB" && sha256 -c SHA256SUMS > /dev/null && ls | wc -l | tr -d ' ')" 8
  same "the signature is of the new list" "$(cat "$HUB/SHA256SUMS.sigstore.json")" "signed $all"

  : > "$HUB.log"
  build second $all
  expect fail "gives another file" "a tag that was moved" release check
  expect fail "gives another file" "also when the check was left out" release upload
  same "nothing was written" "$(grep -cE 'upload|create' "$HUB.log" || true)" 0
  build first $some
  expect fail "gives another file" "a file less than before" release check

  build first $all
  touch "$HUB.down"
  expect fail "does not say" "GitHub does not answer" release check
  rm "$HUB.down"
  rm "$HUB/SHA256SUMS"
  expect fail "by hand" "published without checksums" release check
}

echo "-- image"
cat > "$work/bin/docker" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  *"inspect --raw"*) [[ -f "$REG" ]] || { echo "ERROR: ${REG_SAYS:-not found}" >&2; exit 1; }; cat "$REG" ;;
  *"imagetools create"*) echo "$*" >> "$REG.log" ;;
  *"--format"*) echo '{"digest":"sha256:list"}' ;;
esac
STUB
cat > "$work/bin/git" <<'STUB'
#!/usr/bin/env bash
for tag in v1.2.3 v1.10.0-rc.1 ${NEWER:-}; do printf 'abc\trefs/tags/%s\n' "$tag"; done
STUB
chmod 755 "$work/bin/docker" "$work/bin/git"
export REG="$work/registry"
image() { PATH="$work/bin:$PATH" bash "$scripts/tag-image.sh" img "$1" "$work/digests"; }
if command -v jq >/dev/null; then
  mkdir "$work/digests"
  expect fail "No image was built" "no image" image v1.2.3
  echo sha256:aaa > "$work/digests/amd64"
  expect ok "sha256:list" "one architecture" image v1.2.3
  same "latest waits for both" "$(grep -c latest "$REG.log" || true)" 0
  echo '{"manifests":[{"digest":"sha256:aaa"}]}' > "$REG"
  echo sha256:bbb > "$work/digests/arm64"
  expect ok "sha256:list" "the other one is added" image v1.2.3
  same "and is the latest" "$(grep -c 'img:latest' "$REG.log")" 1
  NEWER=v1.2.4 expect ok "sha256:list" "an older version again" image v1.2.3
  same "latest does not go back" "$(grep -c 'img:latest' "$REG.log")" 1
  rm "$REG"
  expect ok "sha256:list" "a pre-release" image v1.10.0-rc.1
  same "is never the latest" "$(grep -c 'img:latest' "$REG.log")" 1
  before="$(wc -l < "$REG.log")"
  echo '{"manifests":[{"digest":"sha256:aaa"},{"digest":"sha256:ccc"}]}' > "$REG"
  expect fail "with another image" "a tag that was moved" image v1.2.3
  echo '{"config":{}}' > "$REG"
  expect fail "with another image" "a single other image" image v1.2.3
  echo "sha256:$(sha256 "$REG" | cut -d' ' -f1)" > "$work/digests/amd64"
  rm "$REG"
  REG_SAYS="503 unavailable" expect fail "does not say" "the registry does not answer" image v1.2.3
  same "nothing was tagged" "$(wc -l < "$REG.log")" "$before"
  echo '{"config":{}}' > "$REG"
  expect ok "sha256:list" "a single image that is ours" image v1.2.3
else
  echo "skipped: jq is not here"
fi

[[ "$failures" == 0 ]] || { echo "$failures failed" >&2; exit 1; }
