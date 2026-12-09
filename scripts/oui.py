#!/usr/bin/env python3
"""Makes src/network/oui.tsv, the device makers list (step 52, f150).

The source is the IEEE's public list of hardware address blocks (MA-L, the
first three bytes of an address), downloaded by hand from
https://standards-oui.ieee.org/oui/oui.csv. The list is not downloaded at
build time, so every build of a commit is the same; run this again now and
then to bring the list up to date, and commit the result.

IEEE does not assert any copyright in the OUI public listing or restrict
its distribution (as Debian's ieee-data package records); it asks users to
get the list from IEEE itself, which this script's input is.

Each line of the output: six upper-case hex digits, a tab, and a short
form of the maker's name (legal endings like "Co., Ltd." taken off, at most
48 characters). Sorted by the hex digits. Entries named "Private" (blocks
whose owner asked not to be listed) are left out.

Usage: python3 -I scripts/oui.py path/to/oui.csv > src/network/oui.tsv
"""

import csv
import re
import sys

MAX_CHARS = 48

# Legal endings, taken off the end again and again ("Foo Co., Ltd." -> "Foo").
ENDINGS = re.compile(
    r"[\s,.]*\b(co|corp|corporation|company|inc|incorporated|ltd|limited|llc|l\.l\.c|"
    r"gmbh|ag|sa|s\.a|srl|s\.r\.l|spa|s\.p\.a|bv|b\.v|nv|n\.v|oy|ab|as|a/s|kg|plc|pty|"
    r"pte|sdn\s+bhd|bhd|kk|k\.k|co\.?\s*,?\s*ltd)\.?\s*$",
    re.IGNORECASE,
)


def short(name: str) -> str:
    name = " ".join(name.split())
    # Only printable text, no tabs or line breaks (the file's separators).
    name = "".join(c for c in name if c.isprintable() and c not in "\t\r\n")
    while True:
        cut = ENDINGS.sub("", name).strip(" ,.-")
        if cut == name or not cut:
            break
        name = cut
    if len(name) > MAX_CHARS:
        name = name[:MAX_CHARS].rstrip(" ,.-")
    return name


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    rows = {}
    with open(sys.argv[1], newline="", encoding="utf-8") as source:
        for row in csv.DictReader(source):
            if row.get("Registry") != "MA-L":
                continue
            prefix = (row.get("Assignment") or "").strip().upper()
            if not re.fullmatch(r"[0-9A-F]{6}", prefix):
                continue
            name = short(row.get("Organization Name") or "")
            if not name or name.lower() == "private":
                continue
            rows[prefix] = name
    out = sys.stdout
    out.write("# Device makers by the first three bytes of a hardware address.\n")
    out.write("# From the IEEE's public MA-L list (standards-oui.ieee.org/oui/oui.csv),\n")
    out.write("# made by scripts/oui.py. IEEE asserts no copyright in the list.\n")
    for prefix in sorted(rows):
        out.write(f"{prefix}\t{rows[prefix]}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
