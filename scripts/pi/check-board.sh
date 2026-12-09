#!/bin/sh
# Bottleship Pi board check: reads (never changes) what matters before testing
# Bottleship on a Raspberry Pi, and says how to fix each problem.
#
#   scripts/pi/check-board.sh
#
# Exits 1 if the board can't run Bottleship at all (a FAIL line). WARN lines
# still let the tests run, but say what makes the results less trustworthy.
set -u
. "$(dirname "$0")/engine.sh"

failed=0
pass() { echo "PASS  $*"; }
warn() { echo "WARN  $*"; }
fail() { echo "FAIL  $*"; failed=1; }

model=$(tr -d '\0' </proc/device-tree/model 2>/dev/null || echo "unknown board")
echo "Board: $model"

# 1. A 64-bit system. A 64-bit kernel can still run a 32-bit system, so check both.
kernel=$(uname -m)
system=$(dpkg --print-architecture 2>/dev/null || echo unknown)
if [ "$kernel" = "aarch64" ] && [ "$system" = "arm64" ]; then
    pass "64-bit system (kernel $kernel, system $system)"
else
    fail "Bottleship needs a 64-bit system; this is kernel $kernel, system $system." \
        "Flash 'Raspberry Pi OS Lite (64-bit)' with Raspberry Pi Imager."
fi

# 2. Memory, and whether config.txt limits it (total_mem= stands in for a smaller board).
total_mb=$(awk '/^MemTotal:/ {print int($2 / 1024)}' /proc/meminfo)
config=/boot/firmware/config.txt
[ -f "$config" ] || config=/boot/config.txt
limit=$(grep -E '^[[:space:]]*total_mem=' "$config" 2>/dev/null | tail -n 1 | cut -d= -f2)
if [ -n "$limit" ]; then
    pass "Memory: $total_mb MB usable (limited by total_mem=$limit in $config)"
else
    pass "Memory: $total_mb MB usable (no total_mem limit)"
fi

# Bottleship supports the Pi 4 (2 GB or more) and Pi 5 (2026-11-19). Smaller boards are a
# warning, not a failure: the same card tests the Ghostship agent on them. A 2 GB board shows
# about 1,850 MB usable.
case "$model" in
    *"Pi 3"*|*"Zero"*) warn "$model: not supported for Bottleship (Pi 4 with 2 GB or more, or Pi 5);" \
        "fine for the Ghostship agent" ;;
    *) [ "$total_mb" -ge 1700 ] || warn "Under 2 GB of memory: not supported for Bottleship" \
        "(Pi 4 with 2 GB or more, or Pi 5)" ;;
esac

# 3. The memory cgroup. Raspberry Pi OS turns it off by default, so Podman and
# Docker ignore memory limits and their stats show no memory. memory-watch.sh
# still works without it (it reads the process's own numbers).
if grep -qw memory /sys/fs/cgroup/cgroup.controllers 2>/dev/null; then
    pass "Memory cgroup on: container memory limits work"
else
    warn "Memory cgroup off (Raspberry Pi OS default): container memory limits are ignored." \
        "To turn it on, add ' cgroup_enable=memory' to the end of the single line in" \
        "/boot/firmware/cmdline.txt and reboot."
fi

# 4. The container engine. Podman, rootless, is what the install guide
# recommends; Docker still works (BOTTLESHIP_ENGINE=docker).
if [ "$engine" = podman ]; then
    if ! podman info >/dev/null 2>&1; then
        fail "Podman is installed but doesn't run for this account (try: podman info)"
    else
        version=$(podman version --format '{{.Client.Version}}' 2>/dev/null)
        case "$version" in
            [0-3].*|4.[0-3]|4.[0-3].*) warn "Podman $version: the guide's quadlet needs 4.4 or newer" ;;
            *) pass "Podman $version" ;;
        esac
        if [ "$(podman info --format '{{.Host.Security.Rootless}}' 2>/dev/null)" = true ]; then
            pass "Podman runs rootless (as $(id -un), no root service)"
        else
            warn "Podman runs as root here: the guide runs it as your own account"
        fi
        if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" = yes ]; then
            pass "Lingering on: Bottleship keeps running when you sign out"
        else
            warn "Lingering off: Bottleship's quadlet stops when you sign out." \
                "Once: sudo loginctl enable-linger \$USER"
        fi
    fi
elif ! command -v docker >/dev/null 2>&1; then
    fail "No container engine: sudo apt install podman (the guide's way), or Docker"
elif ! docker info >/dev/null 2>&1; then
    fail "Docker is installed but this account can't use it:" \
        "sudo usermod -aG docker \$USER, then sign out and in again"
else
    pass "Docker $(docker version --format '{{.Server.Version}}' 2>/dev/null)"
    if docker compose version >/dev/null 2>&1; then
        pass "Docker Compose"
    else
        warn "Docker Compose missing (the guide's Docker way uses it): sudo apt install docker-compose"
    fi
fi

# 5. Where the engine keeps its data. An SD card is slow and wears out.
root=$(engine_storage)
if [ -n "$root" ]; then
    device=$(df --output=source "$root" 2>/dev/null | tail -n 1)
    case "$device" in
        /dev/mmcblk*) warn "$engine's data ($root) is on the SD card ($device): fine for tests," \
            "but the guide recommends a USB SSD for real use" ;;
        *) pass "$engine's data ($root) is on $device" ;;
    esac
fi

# 6. Power and heat. Under-voltage or throttling makes every timing meaningless.
if command -v vcgencmd >/dev/null 2>&1; then
    throttled=$(vcgencmd get_throttled 2>/dev/null | cut -d= -f2)
    if [ "$throttled" = "0x0" ]; then
        pass "No under-voltage or throttling since boot"
    else
        warn "Throttling or under-voltage since boot ($throttled): use the official power" \
            "supply, or the timings won't mean much"
    fi
    temp=$(vcgencmd measure_temp 2>/dev/null | cut -d= -f2)
    [ -n "$temp" ] && echo "      Temperature now: $temp"
fi

# 7. Swap, for the record: a board that swaps during a test passes only by luck.
swap_mb=$(awk '/^SwapTotal:/ {print int($2 / 1024)}' /proc/meminfo)
echo "      Swap: $swap_mb MB"

exit "$failed"
