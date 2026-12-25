#!/usr/bin/env bash
# Build the program and make one file of the add-on.
# Needs `rustup target add wasm32-unknown-unknown` once, and gesso in the PATH or in $GESSO.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown --manifest-path program/Cargo.toml
cp "${CARGO_TARGET_DIR:-program/target}/wasm32-unknown-unknown/release/entry_notes.wasm" program.wasm
"${GESSO:-gesso}" addon . "$@"
