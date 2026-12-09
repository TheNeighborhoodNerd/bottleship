#!/bin/sh
# Starts a Ghostship image, locked down as the guide runs it, and checks its
# health line: the image declares one, and `ghostship healthcheck` says it is
# running and waiting to be paired (it has no code, so it never pairs here).
# Used by CI and by the release workflow.
#
# Usage: scripts/ghostship-health-test.sh <image> [platform, like linux/arm64]
set -eu

image=$1
platform=${2:-}
name="ghostship-health-$$"
volume="ghostship-health-data-$$"

cleanup() {
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker volume rm "$volume" >/dev/null 2>&1 || true
}
trap cleanup EXIT

fail() {
    echo "FAIL: $1"
    docker logs "$name" 2>&1 | tail -20 || true
    exit 1
}

declared=$(docker image inspect --format '{{json .Config.Healthcheck}}' "$image")
case "$declared" in
    *healthcheck*) ;;
    null)
        # A Podman engine (CI's runner) stores a locally built image in OCI format, which has
        # no place for HEALTHCHECK, so the image reads as having none. Then the Dockerfile's
        # own line stands in; the run below still proves the command works.
        dockerfile="$(dirname "$0")/../ghostship/Dockerfile"
        grep -q '^HEALTHCHECK ' "$dockerfile" ||
            fail "the Dockerfile declares no health check"
        echo "Note: this engine does not keep HEALTHCHECK in a local image; the Dockerfile has it."
        ;;
    *) fail "the image declares an unexpected health check ($declared)" ;;
esac

# --pids-limit: Podman's Docker-compatible API reads the Docker CLI's default as
# a limit of zero (see the CI step that runs `status`).
# shellcheck disable=SC2086
docker run -d --name "$name" ${platform:+--platform "$platform"} --pids-limit=2048 \
    --read-only --cap-drop ALL --security-opt no-new-privileges:true \
    -v "$volume:/data" "$image" >/dev/null

# Its first heartbeat is written as it starts; emulated ARM can be slow.
said=""
for _ in $(seq 1 30); do
    if said=$(docker exec "$name" /usr/local/bin/ghostship healthcheck 2>&1); then
        break
    fi
    said=""
    sleep 2
done
[ -n "$said" ] || fail "its health check never said it was running"
echo "$said"
case "$said" in
    *"waiting to be paired"*) ;;
    *) fail "expected it to say it is waiting to be paired" ;;
esac
echo "Ghostship health check: ok"
