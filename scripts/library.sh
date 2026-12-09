#!/bin/sh
# Builds and signs the official plugin library (step 32).
#   scripts/library.sh <Ed25519 private key (PEM)> <out folder>
# Zips each folder in library/, writes index.json and signs it with openssl.
set -eu
key="$1"; out="$2"
here=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"
entries=""
for folder in "$here"/library/*/; do
    name=$(basename "$folder")
    version=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$folder/plugin.json")
    file="$name-$version.zip"
    rm -f "$out/$file"
    # The same bytes every time: sorted names, fixed dates.
    python3 -I - "$folder" "$out/$file" <<'PY'
import os, sys, zipfile
folder, target = sys.argv[1], sys.argv[2]
names = sorted(os.path.relpath(os.path.join(root, f), folder)
               for root, _, files in os.walk(folder) for f in files)
with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as z:
    for name in names:
        info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, open(os.path.join(folder, name), "rb").read())
PY
    entry=$(python3 -I - "$folder/plugin.json" "$out/$file" "$file" <<'PY'
import hashlib, json, os, sys
manifest = json.load(open(sys.argv[1]))
data = open(sys.argv[2], "rb").read()
print(json.dumps({"key": manifest["key"], "name": manifest["name"], "version": manifest["version"],
                  "description": manifest.get("description", ""), "file": sys.argv[3],
                  "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data)}))
PY
)
    entries="$entries${entries:+,}$entry"
done
made=$(date -u +%Y-%m-%dT%H:%M:%SZ)
# The list's number goes up every time (seconds since 1970): Bottleship
# refuses a list older than one it has seen.
serial=$(date -u +%s)
printf '{"format":1,"serial":%s,"made":"%s","plugins":[%s]}' "$serial" "$made" "$entries" > "$out/index.json"
openssl pkeyutl -sign -inkey "$key" -rawin -in "$out/index.json" -out "$out/index.json.sig"
# The library's home page for people (#426): what it is and what's in it.
# Bottleship never reads it; it checks only the signed list.
python3 -I - "$out/index.json" "$out/index.html" <<'PY'
import html, json, sys
index = json.load(open(sys.argv[1]))
rows = "\n".join(
    "<li><h2>{}</h2><p>{}</p><p class=\"meta\">Version {} · {} · <a href=\"{}\">download</a>"
    " · SHA-256 <code>{}</code></p></li>".format(
        html.escape(p["name"]), html.escape(p["description"]), html.escape(p["version"]),
        "{:,} bytes".format(p["bytes"]), html.escape(p["file"], quote=True), p["sha256"])
    for p in sorted(index["plugins"], key=lambda p: p["name"].lower()))
page = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="dark light">
<title>Bottleship plugin library</title>
<style>
body{{font:16px/1.55 system-ui,sans-serif;max-width:46rem;margin:0 auto;padding:2rem 1.25rem;background:#09090c;color:#e8e8ee}}
a{{color:#8cc8ff}} h1{{font-size:1.8rem;margin:0 0 .5rem}} h2{{font-size:1.15rem;margin:0}}
ul{{list-style:none;padding:0}} li{{border:1px solid #2a2a33;border-radius:.6rem;padding:1rem;margin:0 0 .8rem}}
li p{{margin:.35rem 0 0}} .meta{{color:#a6a6b3;font-size:.875rem;overflow-wrap:anywhere}}
code{{font-size:.8rem}}
</style>
</head>
<body>
<main>
<h1>Bottleship plugin library</h1>
<p>The official plugins for <a href="/">Bottleship</a>. The easy way to get them: in Bottleship,
go to <strong>Settings → Plugins</strong>, press <strong>Check the library</strong>, then
<strong>Get</strong> the ones you want. You can also download one below and upload it on the
same page.</p>
<p>Bottleship checks the list's signature with keys built into it, and each plugin's SHA-256
against the signed list, before it installs anything. A file changed on the way is refused.</p>
<ul>
{rows}
</ul>
<p class="meta">List number {serial}, made {made}. {count} plugins.</p>
</main>
</body>
</html>
""".format(rows=rows, serial=index["serial"], made=html.escape(index["made"]),
           count=len(index["plugins"]))
open(sys.argv[2], "w").write(page)
PY
echo "Library written to $out ($(ls "$out" | wc -l) files), signed. Copy every file in it to the site's /library/ folder."
