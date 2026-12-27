#!/bin/sh
# Takes the screenshots of every built-in theme for the Look page (#469): a
# dashboard filled with invented data, on a throwaway server. Writes
# src/theme/previews_list.rs. See docs/THEMES.md.
#
#   cargo build && scripts/theme-previews.sh [path to bottleship]
#
# Needs: Chromium (CHROMIUM=/usr/bin/chromium), Node with the `playwright`
# package on NODE_PATH, Python 3 with Pillow, and the internet for the app
# icons (or ICONS_DB=<a database that has them>).
# Run it on a build computer, never on the Pi.
set -eu
top=$(cd "$(dirname "$0")/.." && pwd)
binary=${1:-${CARGO_TARGET_DIR:-$top/target}/debug/bottleship}
port=${PREVIEW_PORT:-8599}
work=$(mktemp -d)
server=
trap '[ -z "$server" ] || kill "$server" 2>/dev/null || true; rm -rf "$work"' EXIT INT TERM

mkdir -p "$work/data" "$work/shots"
# The icons first, so a computer that can't get them stops before anything starts.
if [ -n "${ICONS_DB:-}" ] && [ ! -f "$ICONS_DB" ]; then
    echo "ICONS_DB: there is no file $ICONS_DB" >&2
    exit 1
fi
icons=${ICONS_DB:-$work/icons.db}
python3 -I "$top/scripts/theme-previews-demo.py" icons "$top" "$icons"

BOTTLESHIP_SETUP_CODE="PREVIEW-SETUP-CODE-0000" BOTTLESHIP_DATA_DIR="$work/data" BOTTLESHIP_PORT="$port" "$binary" >"$work/server.log" 2>&1 &
server=$!
tries=0
until curl -fs -o /dev/null "http://127.0.0.1:$port/login"; do
    tries=$((tries + 1))
    if [ "$tries" -gt 100 ]; then
        echo "Bottleship didn't start:" >&2
        cat "$work/server.log" >&2
        exit 1
    fi
    sleep 0.2
done

node "$top/scripts/theme-previews.mjs" "http://127.0.0.1:$port" "$work/data/bottleship.db" "$icons" "$work/shots"
python3 -I "$top/scripts/theme-previews.py" "$work/shots" "$top"
