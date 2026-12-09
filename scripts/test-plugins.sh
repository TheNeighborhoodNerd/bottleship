#!/bin/sh
# Builds the step 36 test plugins (tests/plugins/) to WebAssembly and puts them in
# tests/data/plugins/, where the tests read them. `--check` builds and fails if the
# committed files differ (so they always match their source).
# Needs: rustup target add wasm32-unknown-unknown
set -eu
cd "$(dirname "$0")/../tests/plugins"
target="${CARGO_TARGET_DIR:-$PWD/target}"
CARGO_TARGET_DIR="$target" cargo build --locked --release --target wasm32-unknown-unknown
for name in friendly hostile; do
    built="$target/wasm32-unknown-unknown/release/$name.wasm"
    kept="../data/plugins/$name.wasm"
    if [ "${1:-}" = "--check" ]; then
        cmp -s "$built" "$kept" || { echo "$kept doesn't match its source: run scripts/test-plugins.sh" >&2; exit 1; }
    else
        cp "$built" "$kept"
    fi
done
echo "Test plugins are up to date."
