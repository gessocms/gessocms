#!/bin/sh
# Take the files that are named, or all, then build the site beside the current one
# and switch to it at once. The content lies in a volume: reading thousands of files
# from the folder of a Mac takes seconds that a server with Linux does not need.
set -eu
if [ $# = 0 ]; then cp -R /new/. /site/content/; else (cd /new && cp -- "$@" /site/content/); fi
next="/out/$(date +%s%N)"
zola build --output-dir "$next" >/dev/null
find "$next" -type f \( -name '*.html' -o -name '*.css' -o -name '*.xml' \) -print0 | xargs -0 -P 2 -n 500 gzip -9 --keep
old="$(readlink /out/current || true)"
ln -s "$next" /out/new
mv -T /out/new /out/current
[ -z "$old" ] || rm -rf "$old"
