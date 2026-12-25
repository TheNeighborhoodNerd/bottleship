#!/bin/sh
# Bottleship on a real Pi: checks the board, runs the release smoke test on an
# ARM image built elsewhere (nothing is built by this script), then starts a
# Bottleship (with Podman, or Docker: see engine.sh) and records its memory and timings during a load test: a big
# website upload, a backup with the website files, and many sign-ins at once.
#
#   scripts/pi/run-checks.sh <image> [expected version]
#   e.g. scripts/pi/run-checks.sh ghcr.io/theneighborhoodnerd/bottleship:0.0.2 0.0.2
#
# The image is pulled unless it's already on this machine (sign in to the
# registry first if it needs it: podman login <registry>). Results go to
# ~/bottleship-pi-results/<board>-<date>/, never into the repository.
#
# Settings:
#   BOTTLESHIP_PI_PORT=8585   the port for the load test's Bottleship (change it
#                             on a Pi that already runs one)
#   BOTTLESHIP_PI_SITE_MB=2048  size of the test website (needs about 3x free space)
#   BOTTLESHIP_PI_MANUAL=1    do the load by hand in a browser instead
#   BOTTLESHIP_PI_BOARD_MB=1850  stand in for a board with less memory (1850 is a 2 GB Pi):
#                             the rest is held for the whole run (hold-memory.py)
set -eu
. "$(dirname "$0")/engine.sh"

image=${1:?usage: scripts/pi/run-checks.sh <image> [expected version]}
expected=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
board=$(tr -d '\0' </proc/device-tree/model 2>/dev/null | tr -c 'A-Za-z0-9.\n' '-' | tr -s '-')
results="$HOME/bottleship-pi-results/${board:-board}-$(date +%Y-%m-%d-%H%M%S)"
[ -z "${BOTTLESHIP_PI_BOARD_MB:-}" ] || results="$results-as-${BOTTLESHIP_PI_BOARD_MB}mb"
mkdir -p "$results"
name="bottleship-pi-load"
volume="bottleship-pi-load"
port=${BOTTLESHIP_PI_PORT:-8585}
# A fresh Bottleship asks for a setup code (#497); the load test sends this one.
setup_code=PI-CHECKS-SETUP-CODE-0000
export BOTTLESHIP_SETUP_CODE="$setup_code"
site_mb=${BOTTLESHIP_PI_SITE_MB:-2048}

echo "== 1. The board"
"$here/check-board.sh" | tee "$results/board.txt"
# check-board.sh's exit code is lost in the pipe, so read its FAIL lines instead.
if grep -q '^FAIL' "$results/board.txt"; then
    echo "Fix the FAIL lines above first." >&2
    exit 1
fi

echo "== 2. The image"
if "$engine" image inspect "$image" >/dev/null 2>&1; then
    echo "Already on this machine: $image"
else
    "$engine" pull --platform linux/arm64 "$image"
fi
"$engine" image inspect --format 'Image: {{.Id}} ({{.Architecture}})' "$image" | tee "$results/image.txt"

watcher=""
holder=""
remove_test() {
    "$engine" rm -f "$name" >/dev/null 2>&1 || true
    "$engine" volume rm "$volume" >/dev/null 2>&1 || true
}
clean_up() {
    [ -z "$watcher" ] || kill "$watcher" 2>/dev/null || true
    [ -z "$holder" ] || kill "$holder" 2>/dev/null || true
    remove_test
}
trap clean_up EXIT
# dash skips the EXIT trap when a signal kills the script, which would leave the container,
# its volume (gigabytes on the SD card) and the memory watch behind. Exiting runs it.
trap 'exit 130' INT
trap 'exit 143' TERM
if [ -n "${BOTTLESHIP_PI_BOARD_MB:-}" ]; then
    python3 -I "$here/hold-memory.py" "$BOTTLESHIP_PI_BOARD_MB" "$results/held.csv" >"$results/held.txt" 2>&1 &
    holder=$!
    until grep -q '^held ' "$results/held.txt"; do
        kill -0 "$holder" 2>/dev/null || { cat "$results/held.txt" >&2; holder=""; exit 1; }
        sleep 1
    done
    echo "Standing in for a board with $BOTTLESHIP_PI_BOARD_MB MB: $(cat "$results/held.txt") MB"
fi

echo "== 3. The release smoke test, timed"
started=$(date +%s)
"$here/../smoke-test.sh" "$image" "$expected" 2>&1 | tee "$results/smoke-test.txt"
echo "Smoke test took $(( $(date +%s) - started )) s" | tee -a "$results/smoke-test.txt"
# The pipe into tee hides smoke-test.sh's exit code; it prints this line only when all passed.
grep -q '^All checks passed\.$' "$results/smoke-test.txt" || { echo "The smoke test failed." >&2; exit 1; }

echo "== 4. Memory and timings under load"
remove_test
# The same limits as INSTALL.md's quadlet and compose.yaml.
started=$(date +%s)
"$engine" run -d --pids-limit=2048 --name "$name" -p "127.0.0.1:$port:8585" \
    --read-only --cap-drop ALL --security-opt no-new-privileges:true \
    -e BOTTLESHIP_SETUP_CODE="$setup_code" -v "$volume:/data" "$image" >/dev/null
until [ "$("$engine" exec "$name" bottleship healthcheck 2>/dev/null)" = "ok" ]; do
    if [ $(( $(date +%s) - started )) -ge 120 ]; then
        echo "Bottleship did not start within 2 minutes. Its log:" >&2
        "$engine" logs "$name" 2>&1 | tee "$results/start-failed-log.txt" >&2 || true
        exit 1
    fi
    sleep 1
done
echo "Started and answering after $(( $(date +%s) - started )) s" | tee "$results/start.txt"

if [ "${BOTTLESHIP_PI_MANUAL:-}" = "1" ]; then
    address=$(hostname -I 2>/dev/null | cut -d' ' -f1)
    echo "Bottleship is at http://127.0.0.1:$port (on this Pi only; use an SSH tunnel from another"
    echo "computer: ssh -L $port:127.0.0.1:$port ${address:-this-pi}). Make the admin, turn on"
    echo "two-factor, upload a big site, make a backup with the website files, sign in from"
    echo "several browsers. Press Ctrl-C here when you're done."
    # A trap with a command (not an ignore) lets memory-watch.sh still get Ctrl-C and
    # print its summary, while this script carries on afterwards to clean up.
    trap ':' INT
    "$here/memory-watch.sh" "$name" "$results/memory.csv" || true
    trap 'exit 130' INT
else
    # In the background, a shell ignores Ctrl-C for the job, so the watch is stopped with TERM.
    "$here/memory-watch.sh" "$name" "$results/memory.csv" >"$results/memory-live.txt" 2>&1 &
    watcher=$!
    python3 -I "$here/load-test.py" "$port" "$name" --site-mb "$site_mb" --results "$results" \
        | tee "$results/load-test.txt"
    # The watch may have ended already, if Bottleship stopped during the load test.
    kill -TERM "$watcher" 2>/dev/null || true
    wait "$watcher" || true
    watcher=""
    echo
    cat "$results/memory-summary.txt"
    # The pipe into tee hides load-test.py's exit code; it writes load-test.json only on success.
    [ -f "$results/load-test.json" ] || { echo "The load test failed (see above)." >&2; exit 1; }
fi
if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then
    echo "The held memory was let go partway, so this run doesn't count as a smaller board." >&2
    exit 1
fi
# Alive isn't enough: pages pushed out to swap would hand their memory back to the board.
if [ -n "$holder" ]; then
    held_mb=$(sed -n 's/^held //p' "$results/held.txt")
    lowest_mb=$(awk -F, '$2 ~ /^[0-9]+$/ && (low == "" || $2 + 0 < low) { low = $2 + 0 } END { print low + 0 }' "$results/held.csv")
    if [ "$lowest_mb" -lt $(( held_mb * 95 / 100 )) ]; then
        echo "Only $lowest_mb of the $held_mb MB stayed in memory, so this run doesn't count as a smaller board." >&2
        exit 1
    fi
    echo "Held at least $lowest_mb of $held_mb MB in memory for the whole run."
fi
echo "Results are in $results"
if grep -q '^FAIL' "$results/memory-summary.txt" 2>/dev/null; then
    echo "The memory check failed (see the summary above)." >&2
    exit 1
fi
