#!/bin/sh
# Build the site beside the current one, then switch to it at once.
set -eu
next="/out/$(date +%s%N)"
zola build --output-dir "$next" >/dev/null
find "$next" -type f \( -name '*.html' -o -name '*.css' -o -name '*.xml' \) -exec gzip -9 --keep {} +
old="$(readlink /out/current || true)"
ln -s "$next" /out/new
mv -T /out/new /out/current
[ -z "$old" ] || rm -rf "$old"
