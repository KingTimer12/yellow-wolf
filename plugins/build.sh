#!/usr/bin/env sh
# Builds the source plugins for wasm32-wasip2 and copies them, with their manifests, to dist/.
set -eu
cd "$(dirname "$0")"
cargo build --release --target wasm32-wasip2 -p itch
mkdir -p dist
cp target/wasm32-wasip2/release/itch.wasm dist/itch.wasm
cp itch/itch.toml dist/itch.toml
ls -l dist
