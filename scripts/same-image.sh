#!/bin/sh
# Whether a published image, for one platform, is the image that was tested
# (used by the release workflow). The tested image's id is its config digest
# (Docker's classic image store) or its manifest digest (the containerd
# store); either must match the published image for that platform.
#
# Usage: scripts/same-image.sh <tested local image> <published image:tag> <amd64|arm64>
set -eu

tested=$1
published=$2
arch=$3

id=$(docker image inspect --format '{{.Id}}' "$tested")
# A multi-platform push is a list of manifests. A single-platform push may be one plain
# manifest instead: then its digest is the hash of its own bytes.
manifest=$(docker buildx imagetools inspect --raw "$published" | python3 -c '
import hashlib, json, sys
arch = sys.argv[1]
raw = sys.stdin.buffer.read()
doc = json.loads(raw)
for entry in doc.get("manifests", []):
    platform = entry.get("platform", {})
    if platform.get("os") == "linux" and platform.get("architecture") == arch:
        print(entry["digest"])
        break
else:
    if "manifests" not in doc and "config" in doc:
        print("sha256:" + hashlib.sha256(raw).hexdigest())
' "$arch")
[ -n "$manifest" ] || { echo "no linux/$arch image in $published"; exit 1; }
config=$(docker buildx imagetools inspect --raw "${published%:*}@$manifest" \
    | python3 -c 'import json, sys; print(json.load(sys.stdin)["config"]["digest"])')

echo "$arch tested: $id"
echo "$arch published: manifest $manifest, config $config"
[ "$id" = "$config" ] || [ "$id" = "$manifest" ]
