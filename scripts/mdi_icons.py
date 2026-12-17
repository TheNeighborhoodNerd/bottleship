#!/usr/bin/env python3
"""Makes src/icons/mdi.deflate, the symbols behind Homepage's `mdi-` names (#512).

Usage: scripts/mdi_icons.py path/to/@mdi/svg/svg

Reads the unpacked npm package @mdi/svg (Material Design Icons by Pictogrammers,
Apache-2.0) and writes one "name path" line for each symbol, sorted and deflated.
Stops at any file that isn't a single plain path, so nothing else gets in.
"""

import pathlib
import re
import sys
import zlib

SHAPE = re.compile(
    r'<svg xmlns="http://www\.w3\.org/2000/svg" id="mdi-[a-z0-9-]+" viewBox="0 0 24 24">'
    r'<path d="([A-Za-z0-9 ,.-]+)" /></svg>\s*'
)


def main() -> None:
    lines = []
    for file in sorted(pathlib.Path(sys.argv[1]).glob("*.svg")):
        found = SHAPE.fullmatch(file.read_text(encoding="utf-8"))
        if not found or not re.fullmatch(r"[a-z0-9-]+", file.stem):
            sys.exit(f"not a plain symbol: {file}")
        lines.append(f"{file.stem} {found.group(1)}\n")
    packer = zlib.compressobj(9, zlib.DEFLATED, -15)
    data = packer.compress("".join(lines).encode()) + packer.flush()
    out = pathlib.Path(__file__).parent.parent / "src/icons/mdi.deflate"
    out.write_bytes(data)
    print(f"{len(lines)} symbols, {len(data)} bytes")


if __name__ == "__main__":
    main()
