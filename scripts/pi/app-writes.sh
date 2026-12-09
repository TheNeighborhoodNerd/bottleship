#!/bin/sh
# Bottleship's own disk writes over a few minutes, apart from everything else on the board.
#
#   scripts/pi/app-writes.sh <container> [minutes]
#
# disk-writes.sh counts the whole disk, so it needs a quiet test card. This one counts only
# what the Bottleship process wrote, so it works on a busy board too. It reads the kernel's
# per-process counter (/proc/<pid>/io, write_bytes minus cancelled_write_bytes) from a small
# helper container that joins Bottleship's process namespace as the same user: Bottleship's
# image has no shell, and another user's counter can't be read without root.
#
# The engine's own block-I/O figure (podman or docker stats) is no use here: Raspberry Pi OS turns the
# memory cgroup off (#32), and without it the kernel books buffered writes to the whole board,
# not to the container that made them.
#
# It counts what Bottleship hands to the file system, not the file system's own extra
# (journal, metadata), so the card sees somewhat more. Run disk-writes.sh on a quiet card
# for that figure.
set -eu
. "$(dirname "$0")/engine.sh"

name=${1:-}
minutes=${2:-10}
helper=${HELPER_IMAGE:-docker.io/curlimages/curl:8.11.1}
[ -n "$name" ] || { echo "Usage: $0 <container> [minutes]" >&2; exit 1; }
case "$minutes" in
    ''|*[!0-9]*|0) echo "Minutes must be a whole number above 0, not '$minutes'" >&2; exit 1 ;;
esac

pid=$("$engine" inspect -f '{{.State.Pid}}' "$name" 2>/dev/null || echo 0)
[ "$pid" -gt 0 ] || { echo "Container '$name' isn't running" >&2; exit 1; }

if [ "$engine" = podman ]; then
    # Rootless Podman: the container's processes belong to this account's own user
    # namespace, and `podman unshare` reads their counters from inside it. No helper.
    in_view() { podman unshare "$@"; }
    io=/proc/$pid/io
    comm_file=/proc/$pid/comm
else
    # Same user *and* group, or the kernel won't show one process's counters to another.
    user=$(awk '/^Uid:/ {u = $2} /^Gid:/ {g = $2} END {print u ":" g}' "/proc/$pid/status")
    in_view() {
        program=$1
        shift
        docker run --rm --pids-limit=2048 --network none --pid "container:$name" --user "$user" \
            --entrypoint "$program" "$helper" "$@"
    }
    io=/proc/1/io
    comm_file=/proc/1/comm
fi

# Bytes written so far by the container's first process (all its threads together).
written() {
    in_view awk '/^write_bytes:/ {w = $2} /^cancelled_write_bytes:/ {c = $2} END {print w - c}' "$io"
}

comm=$(in_view cat "$comm_file")
case "$comm" in
    bottleship*) ;;
    *) echo "The container's first process is '$comm', not bottleship" >&2; exit 1 ;;
esac

before=$(written)
started=$("$engine" inspect -f '{{.State.StartedAt}}' "$name")
echo "Counting $name's writes for $minutes minute(s)..."
sleep $(( minutes * 60 ))
[ "$("$engine" inspect -f '{{.State.StartedAt}}' "$name" 2>/dev/null)" = "$started" ] \
    || { echo "$name stopped or restarted while counting" >&2; exit 1; }
after=$(written)

kb=$(( (after - before) / 1024 ))
per_day_mb=$(( kb * 60 * 24 / minutes / 1024 ))
echo "Bottleship wrote $kb KB in $minutes minute(s), about $per_day_mb MB a day at this rate"
