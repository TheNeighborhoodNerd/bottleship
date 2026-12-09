"""Turns the theme screenshots into small WebP files (#469), checks the
size budget, and writes src/theme/previews_list.rs. Called by
scripts/theme-previews.sh: <shots folder> <repository top>."""

import os
import sys

from PIL import Image

MAX_ONE = 48 * 1024
MAX_ALL = 3 * 1024 * 1024
SIZE = (1000, 600)

shots, top = sys.argv[1], sys.argv[2]
themes = os.path.join(top, "themes")
entries = []
total = 0
for key in sorted(os.listdir(shots)):
    folder = os.path.join(themes, key, "previews")
    os.makedirs(folder, exist_ok=True)
    for old in os.listdir(folder):
        if old.endswith(".webp"):
            os.remove(os.path.join(folder, old))
    for shot in sorted(os.listdir(os.path.join(shots, key))):
        name = shot.removesuffix(".png")
        picture = Image.open(os.path.join(shots, key, shot)).convert("RGB").resize(SIZE)
        target = os.path.join(folder, name + ".webp")
        # The best quality that keeps to the budget.
        for quality in (70, 60, 50, 40, 30):
            picture.save(target, "WEBP", quality=quality, method=6)
            if os.path.getsize(target) <= MAX_ONE * 3 // 4:
                break
        size = os.path.getsize(target)
        if size > MAX_ONE:
            sys.exit(f"{key}/{name}: {size} bytes, more than {MAX_ONE}")
        total += size
        entries.append((key, name))
        print(f"{key}/{name}.webp {size // 1024} KB")
if total > MAX_ALL:
    sys.exit(f"{total} bytes in all, more than {MAX_ALL}")

with open(os.path.join(top, "src", "theme", "previews_list.rs"), "w") as out:
    out.write("// Written by scripts/theme-previews.sh (#469). Don't edit by hand.\n&[\n")
    for key, name in entries:
        out.write(
            "    Preview {\n"
            f'        theme: "{key}",\n'
            f'        name: "{name}",\n'
            f'        bytes: include_bytes!("../../themes/{key}/previews/{name}.webp"),\n'
            "    },\n"
        )
    out.write("]\n")
print(f"{len(entries)} pictures, {total // 1024} KB in all")
