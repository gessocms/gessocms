#!/bin/sh
# Fills the database on the first start. Later starts leave it as it is.
set -eu
if [ ! -e data/filled ]; then
  rm -f data/data.db*
  node node_modules/emdash/dist/cli/index.mjs seed /content/emdash/seed.json --database ./data/data.db --uploads-dir ./data/uploads
  node fill.mjs data/data.db "$BENCH_TOKEN"
  touch data/filled
fi
exec node ./dist/server/entry.mjs
