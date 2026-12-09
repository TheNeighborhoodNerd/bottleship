#!/bin/sh
# Bottleship disk writes: how much the whole board writes to the disk that holds
# the container engine's data (Podman's, or Docker's), over a few minutes. SD cards wear out with writes, so the Pi
# guide's advice (data on a USB SSD or not) rests on this number.
#
#   scripts/pi/disk-writes.sh [minutes] [partition, e.g. mmcblk0p2]
#
# Run it once with Bottleship idle and once while using it. It counts every
# program's writes, so stop anything else on the test card first. Reads the
# kernel's counter (/sys/class/block/<partition>/stat), so it needs no root.
set -eu
. "$(dirname "$0")/engine.sh"

minutes=${1:-10}
partition=${2:-}
case "$minutes" in
    ''|*[!0-9]*|0) echo "Minutes must be a whole number above 0, not '$minutes'" >&2; exit 1 ;;
esac
if [ -z "$partition" ]; then
    root=$(engine_storage)
    partition=$(basename "$(df --output=source "$root" | tail -n 1)")
fi
stat="/sys/class/block/$partition/stat"
[ -r "$stat" ] || { echo "No disk counter at $stat" >&2; exit 1; }

# Field 7 is sectors written; a sector here is always 512 bytes.
sectors() { awk '{print $7}' "$stat"; }

before=$(sectors)
echo "Counting writes to $partition for $minutes minute(s)..."
sleep $(( minutes * 60 ))
after=$(sectors)

kb=$(( (after - before) / 2 ))
per_day_mb=$(( kb * 60 * 24 / minutes / 1024 ))
echo "Written: $kb KB in $minutes minute(s), about $per_day_mb MB a day at this rate"
