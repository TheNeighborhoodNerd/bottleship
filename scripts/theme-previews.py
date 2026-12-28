"""Turns the theme screenshots into small WebP files (#469), checks the
size budget, and writes src/theme/previews_list.rs. Called by
scripts/theme-previews.sh: <shots folder> <repository top>."""

import io
import os
import sys

from PIL import Image

MAX_ONE = 48 * 1024
MAX_ALL = 3 * 1024 * 1024
SIZE = (1000, 600)

shots, top = sys.argv[1], sys.argv[2]
themes = os.path.join(top, "themes")
entries = []
pictures = {}
kept = []
# Below this a dashboard's small words smear: said at the end, to be looked at.
POOR = 50
poor = []
total = 0
# Every picture is made before a file changes, so a stop leaves the old ones.
for key in sorted(os.listdir(shots)):
    for shot in sorted(os.listdir(os.path.join(shots, key))):
        name = shot.removesuffix(".png")
        picture = Image.open(os.path.join(shots, key, shot)).convert("RGB").resize(SIZE, Image.Resampling.LANCZOS)
        target = os.path.join(themes, key, "previews", name + ".webp")
        # The best quality that keeps to the budget.
        for quality in range(80, 25, -5):
            encoded = io.BytesIO()
            picture.save(encoded, "WEBP", quality=quality, method=6)
            data = encoded.getvalue()
            if len(data) <= MAX_ONE:
                break
        if len(data) > MAX_ONE:
            problem = f"{key}/{name}: {len(data)} bytes, more than {MAX_ONE}"
            if not os.path.exists(target):
                sys.exit(f"{problem}, and there is no old picture to keep. Nothing was changed.")
            with open(target, "rb") as old:
                data = old.read()
            if len(data) > MAX_ONE:
                sys.exit(f"{problem}, and so is the old picture. Nothing was changed.")
            kept.append(problem)
        elif quality < POOR:
            poor.append(f"{key}/{name}: quality {quality}, under {POOR}")
        total += len(data)
        pictures[target] = data
        entries.append((key, name))
        made = "the old one" if len(encoded.getvalue()) > MAX_ONE else f"quality {quality}"
        print(f"{key}/{name}.webp {len(data) // 1024} KB, {made}")
if total > MAX_ALL:
    sys.exit(f"{total} bytes in all, more than {MAX_ALL}. Nothing was changed.")

for folder in sorted({os.path.dirname(target) for target in pictures}):
    os.makedirs(folder, exist_ok=True)
    for old in os.listdir(folder):
        if old.endswith(".webp") and os.path.join(folder, old) not in pictures:
            os.remove(os.path.join(folder, old))
for target, data in pictures.items():
    with open(target, "wb") as out:
        out.write(data)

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
for problem in kept:
    print(f"Kept the old picture. {problem}", file=sys.stderr)
for problem in poor:
    print(f"Look at this one. {problem}", file=sys.stderr)
