#!/bin/sh
# Bottleship memory watch: records how much memory a running Bottleship
# container uses, once a second, until you press Ctrl-C or the container stops.
#
#   scripts/pi/memory-watch.sh <container> [file.csv]
#
# With a CSV, the summary is also saved as <file>-summary.txt.
#
# BOTTLESHIP_PI_BOARD_MB=1850 judges the numbers as a board with that much memory
# (run-checks.sh sets it while hold-memory.py holds the rest).
#
# Works on a stock Raspberry Pi, where the memory cgroup is off: Bottleship is
# one process (distroless image, no init), so its own counters in
# /proc/<pid>/status are the container's. VmHWM is the kernel's record of the
# most memory the process ever held, so a spike between samples isn't missed.
set -eu
. "$(dirname "$0")/engine.sh"

name=${1:?usage: scripts/pi/memory-watch.sh <container> [file.csv]}
csv=${2:-/dev/null}

pid=$("$engine" inspect --format '{{.State.Pid}}' "$name")
[ "$pid" != "0" ] || { echo "Container $name is not running" >&2; exit 1; }

kb() { awk -v key="$1:" '$1 == key {print $2}' "$2" 2>/dev/null; }
mb() { echo $(( ${1:-0} / 1024 )); }

swap_used_kb() { echo $(( $(kb SwapTotal /proc/meminfo) - $(kb SwapFree /proc/meminfo) )); }

total_kb=$(kb MemTotal /proc/meminfo)
[ -z "${BOTTLESHIP_PI_BOARD_MB:-}" ] || total_kb=$(( BOTTLESHIP_PI_BOARD_MB * 1024 ))
lowest_available_kb=$total_kb
# Swap already in use before the run says nothing about Bottleship; count only what's added.
swap_start_kb=$(swap_used_kb)
most_swap_kb=0
peak_kb=0
samples=0
stopped=""

# The verdict for one run: is this much memory safe on this board?
# Gets numbers in MB: the process's peak, the board's total, the lowest the
# board's free memory (MemAvailable) fell to, and the swap added during the run.
# Prints one line, starting with PASS, WARN or FAIL. The first rule that
# matches wins, worst first.
#
# - FAIL when free memory falls below 5 % of the board (and never under 48 MB):
#   that close, the kernel starts killing programs. Or when Bottleship alone
#   takes half the board.
# - WARN when Bottleship takes more than a quarter of the board (a homelab Pi
#   runs other apps too), free memory falls below 15 %, or the board swaps more
#   than 16 MB: swap on an SD card is slow and wears it out.
verdict() {
    peak=$1 total=$2 lowest_available=$3 swap_added=$4
    floor=$(( total * 5 / 100 ))
    [ "$floor" -ge 48 ] || floor=48
    if [ "$lowest_available" -lt "$floor" ]; then
        echo "FAIL  free memory fell to $lowest_available MB (under $floor MB): close to running out"
    elif [ $(( peak * 2 )) -ge "$total" ]; then
        echo "FAIL  Bottleship used $peak MB, half or more of the board's $total MB"
    elif [ $(( peak * 4 )) -gt "$total" ]; then
        echo "WARN  Bottleship used $peak MB, more than a quarter of the board's $total MB"
    elif [ $(( lowest_available * 100 )) -lt $(( total * 15 )) ]; then
        echo "WARN  free memory fell to $lowest_available MB, under 15 % of the board"
    elif [ "$swap_added" -gt 16 ]; then
        echo "WARN  the board swapped $swap_added MB during the run"
    else
        echo "PASS  Bottleship peaked at $peak MB; the board kept $lowest_available MB free"
    fi
}

report() {
    echo "Samples:                 $samples"
    echo "Bottleship's peak:       $(mb "$peak_kb") MB"
    echo "Board total:             $(mb "$total_kb") MB"
    echo "Lowest free (available): $(mb "$lowest_available_kb") MB"
    echo "Swap added (most):       $(mb "$most_swap_kb") MB"
    # Numbers from a run that never got going, or whose Bottleship died partway, prove
    # nothing: a container killed for lack of memory would otherwise look like a PASS.
    if [ "$samples" -eq 0 ]; then
        echo "FAIL  no samples: Bottleship was gone before the watch began"
    elif [ -n "$stopped" ]; then
        echo "FAIL  Bottleship stopped during the run ($stopped)"
    else
        verdict "$(mb "$peak_kb")" "$(mb "$total_kb")" "$(mb "$lowest_available_kb")" "$(mb "$most_swap_kb")"
    fi
}

# Ctrl-C reaches every program in the pipeline, so a `| tee` would be gone by
# now: the summary is written to its own file next to the CSV instead.
summary() {
    trap - INT TERM
    [ "$peak_kb" -gt 0 ] || peak_kb=$(kb VmHWM "/proc/$pid/status" || echo 0)
    text=$(report)
    printf '\n%s\n' "$text"
    [ "$csv" = /dev/null ] || printf '%s\n' "$text" >"${csv%.csv}-summary.txt"
    exit 0
}
trap summary INT TERM

echo "time,rss_mb,peak_mb,available_mb,swap_added_mb" >"$csv"
echo "Watching $name (pid $pid). Press Ctrl-C to stop and see the summary."
while [ -r "/proc/$pid/status" ]; do
    rss_kb=$(kb VmRSS "/proc/$pid/status") || break
    hwm_kb=$(kb VmHWM "/proc/$pid/status") || break
    [ -n "$hwm_kb" ] || break
    available_kb=$(kb MemAvailable /proc/meminfo)
    swap_kb=$(( $(swap_used_kb) - swap_start_kb ))
    [ "$swap_kb" -ge 0 ] || swap_kb=0

    peak_kb=$hwm_kb
    [ "$available_kb" -lt "$lowest_available_kb" ] && lowest_available_kb=$available_kb
    [ "$swap_kb" -gt "$most_swap_kb" ] && most_swap_kb=$swap_kb
    samples=$((samples + 1))

    echo "$(date +%T),$(mb "$rss_kb"),$(mb "$hwm_kb"),$(mb "$available_kb"),$(mb "$swap_kb")" >>"$csv"
    printf '\r%s  now %4s MB  peak %4s MB  board free %5s MB  swap %4s MB ' \
        "$(date +%T)" "$(mb "$rss_kb")" "$(mb "$hwm_kb")" "$(mb "$available_kb")" "$(mb "$swap_kb")"
    sleep 1
done
echo
# The loop ends by itself only when Bottleship's process is gone.
killed=$("$engine" inspect --format '{{.State.OOMKilled}}' "$name" 2>/dev/null || echo unknown)
code=$("$engine" inspect --format '{{.State.ExitCode}}' "$name" 2>/dev/null || echo unknown)
stopped="exit code $code, killed for lack of memory: $killed"
echo "The container stopped: $stopped"
summary
