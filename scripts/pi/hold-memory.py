#!/usr/bin/env python3
"""Makes a bigger Pi stand in for a smaller one: holds memory until it is stopped.

    python3 -I scripts/pi/hold-memory.py <board MB> <log file>

Holds everything above <board MB>, so programs and the disk cache get what that
board would have (a 2 GB Pi shows about 1,850 MB). Needs no root and no restart.

- The pages hold random bytes, so zram can't shrink them, and are read again
  every few seconds, so the kernel would rather drop something else.
- It stops when the script that started it does.
- It marks itself as the first thing to stop if memory runs out, and lets go by
  itself if free memory gets very low: the test is spoiled, the machine is not.

Prints "held <MB>" once ready. The log gets how much really stayed in memory.
"""

import mmap
import os
import signal
import sys
import time

MB = 1024 * 1024
CHUNK_MB = 64
TOUCH_SECONDS = 3
LET_GO_BELOW_MB = 64


def read_mb(path, key):
    with open(path, encoding="ascii") as lines:
        for line in lines:
            if line.startswith(key + ":"):
                return int(line.split()[1]) // 1024
    return 0


def main():
    board_mb, log_path = int(sys.argv[1]), sys.argv[2]
    hold_mb = read_mb("/proc/meminfo", "MemTotal") - board_mb
    if hold_mb <= 0:
        sys.exit("This board has no more memory than that: run without it.")
    spare_mb = read_mb("/proc/meminfo", "MemAvailable") - hold_mb
    if spare_mb < 200:
        sys.exit(f"Only {spare_mb} MB would be left free: stop other programs first.")

    with open("/proc/self/oom_score_adj", "w", encoding="ascii") as score:
        score.write("1000")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))

    parent = os.getppid()
    held = []
    # The last chunk is smaller, so the board isn't left with more than was asked for.
    for start in range(0, hold_mb, CHUNK_MB):
        size_mb = min(CHUNK_MB, hold_mb - start)
        chunk = mmap.mmap(-1, size_mb * MB, flags=mmap.MAP_PRIVATE | mmap.MAP_ANONYMOUS)
        for _ in range(size_mb):
            chunk.write(os.urandom(MB))
        held.append(chunk)
    print(f"held {hold_mb}", flush=True)

    with open(log_path, "w", encoding="ascii") as log:
        log.write("time,in_memory_mb,in_swap_mb,available_mb\n")
        while True:
            for chunk in held:
                chunk[:: mmap.PAGESIZE]
            available = read_mb("/proc/meminfo", "MemAvailable")
            log.write(
                f"{time.strftime('%T')},{read_mb('/proc/self/status', 'VmRSS')},"
                f"{read_mb('/proc/self/status', 'VmSwap')},{available}\n"
            )
            log.flush()
            if os.getppid() != parent:
                sys.exit(1)
            if available < LET_GO_BELOW_MB:
                log.write("let go: free memory was nearly gone\n")
                sys.exit(1)
            time.sleep(TOUCH_SECONDS)


if __name__ == "__main__":
    main()
