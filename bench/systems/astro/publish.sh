#!/bin/sh
# Take the files that are named, or all, then build the site beside the current one
# and switch to it at once. For the volume see ../static/publish.sh.
set -eu
if [ $# = 0 ]; then cp -R /new/. /content/; else (cd /new && cp -- "$@" /content/); fi
next="/out/$(date +%s%N)"
node node_modules/astro/bin/astro.mjs build --root site --outDir "$next" >/dev/null
find "$next" -type f \( -name '*.html' -o -name '*.css' \) -print0 | xargs -0 -P 2 -n 500 gzip -9 --keep
old="$(readlink /out/current || true)"
ln -s "$next" /out/new
mv -T /out/new /out/current
[ -z "$old" ] || rm -rf "$old"
