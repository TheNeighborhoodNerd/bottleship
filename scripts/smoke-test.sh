#!/bin/sh
# Bottleship smoke test: runs a built image the way an owner would and checks
# that it starts, answers, refuses a restore beside itself, stops cleanly,
# and keeps its data across a restart. Used by CI and before each release.
#
#   scripts/smoke-test.sh <image> [expected version]
#
# Needs Docker, and pulls the small curl image once. Cleans up its own
# container and volume, even when a check fails.
set -eu

# Docker unless the caller picks Podman (the Pi checks do: scripts/pi/engine.sh).
# CI runs this on runners that only have the docker command.
engine=${BOTTLESHIP_ENGINE:-docker}

image=${1:?usage: scripts/smoke-test.sh <image> [expected version]}
expected=${2:-}
# Unique per run, so two runs on one Docker (two CI jobs) never clash.
run_id="$$-$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')"
name="bottleship-smoke-$run_id"
volume="bottleship-smoke-$run_id"
curl_image="docker.io/curlimages/curl:8.11.1"
# Podman's Docker-compatible API (the CI runner on Ci-host uses it) reads the Docker CLI's
# default of "no pids limit" as a limit of zero, so a container there cannot start a thread
# ("getaddrinfo() thread failed to start"). An explicit limit works on Docker and Podman alike.
pids="--pids-limit=2048"
password="smoke test password"

clean_up() {
    status=$?
    # Anything that stops the script without `fail` (set -e) still says where.
    if [ "$status" -ne 0 ] && [ -z "${failed:-}" ]; then
        echo "FAIL: stopped (exit $status) during step ${step:-?}" >&2
    fi
    "$engine" rm -f "$name" >/dev/null 2>&1 || true
    "$engine" volume rm "$volume" >/dev/null 2>&1 || true
}
trap clean_up EXIT
# dash skips the EXIT trap when a signal kills the script; exiting runs it.
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
    failed=1
    echo "FAIL: $*" >&2
    "$engine" logs "$name" >&2 2>/dev/null || true
    exit 1
}

# The same limits as compose.yaml.
# A fresh Bottleship asks for a setup code (#497); this run sets its own.
setup_code=SMOKE-TEST-SETUP-CODE-0000
start() {
    # --log-driver: the CI runner's Podman keeps logs in the system journal, which its jobs
    # can't read, so `logs` came back empty there. A file works on Docker and Podman alike.
    "$engine" run -d $pids --name "$name" --log-driver json-file \
        --read-only --cap-drop ALL --security-opt no-new-privileges:true \
        -e BOTTLESHIP_SETUP_CODE="$setup_code" \
        -v "$volume:/data" "$image" >/dev/null
}

# Runs curl inside the container's network, so Bottleship sees a visitor at home.
# ASK_SECONDS is curl's time limit (5 s, enough for a page).
ask() {
    "$engine" run --rm $pids --network "container:$name" "$curl_image" -s \
        --max-time "${ASK_SECONDS:-5}" "$@"
}

# A form that hashes a password (Argon2, 19 MiB). Natively that is well under a second, but
# under ARM emulation on a busy runner it took longer than 5 s (Pi image run 1931,
# 2026-11-23), and the failed curl then ended the script with no word under `set -e`.
# So: a minute's limit, and a failure says what curl answered.
ask_form() {
    ASK_SECONDS=60 ask -o /dev/null -w '%{http_code}' "$@" || echo " (no answer, curl exit $?)"
}

wait_until_healthy() {
    attempt=0
    while [ "$attempt" -lt 30 ]; do
        if [ "$(ask http://127.0.0.1:8585/healthz || true)" = "ok" ]; then
            return 0
        fi
        attempt=$((attempt + 1))
        sleep 1
    done
    fail "Bottleship did not answer /healthz with ok"
}

stop_cleanly() {
    "$engine" stop "$name" >/dev/null
    code=$("$engine" inspect --format '{{.State.ExitCode}}' "$name")
    [ "$code" = "0" ] || fail "Bottleship stopped with exit code $code, not 0"
    "$engine" rm "$name" >/dev/null
}

step=1
echo "1. The version"
version=$("$engine" run --rm $pids "$image" --version)
case "$version" in
    "bottleship "*) ;;
    *) fail "--version printed '$version'" ;;
esac
if [ -n "$expected" ] && [ "$version" != "bottleship $expected" ]; then
    fail "expected 'bottleship $expected', got '$version'"
fi
echo "   $version"

# Step 1 too: the setup script it prints is the one here (#513).
"$engine" run --rm $pids "$image" setup-script \
    | cmp -s - "$(dirname "$0")/bottleship-setup.sh" \
    || fail "setup-script doesn't print scripts/bottleship-setup.sh"

step=2
echo "2. It starts read-only and answers"
start
wait_until_healthy

step=3
echo "3. Commands run inside the running container (as the guides say)"
inside=$("$engine" exec "$name" bottleship --version)
[ "$inside" = "$version" ] || fail "$engine exec ... bottleship --version printed '$inside'"

# The log says the code is needed, and warns about forwarding the port.
log=$("$engine" logs "$name" 2>&1) || fail "reading the log failed: $log"
case "$log" in
    *"Setup code:"*"never forward port 8585"*) ;;
    *) fail "the start-up log has no setup code block with the port warning; it says: $log" ;;
esac

step=4
echo "4. The first admin can be made (the data folder is writable)"
made=$(ask_form -H 'Host: bottleship.lan:8585' \
    -H 'Sec-Fetch-Site: same-origin' \
    --data-urlencode "setup_code=$setup_code" --data-urlencode "username=Sam" --data-urlencode "password=$password" \
    --data-urlencode "password_again=$password" http://127.0.0.1:8585/setup)
[ "$made" = "303" ] || fail "making the first admin answered $made, not 303"

step=5
echo "5. A restore beside the running Bottleship is refused"
if refused=$("$engine" run --rm $pids -v "$volume:/data" -e BOTTLESHIP_BACKUP_PASSPHRASE=unused \
    --entrypoint /usr/local/bin/bottleship "$image" restore /data/bottleship.db 2>&1); then
    fail "a restore ran beside the running Bottleship"
fi
case "$refused" in
    *"Bottleship is running on this data folder"*) ;;
    *) fail "the restore was refused for another reason: $refused" ;;
esac

step=6
echo "6. It stops cleanly"
stop_cleanly

step=7
echo "7. It starts again with its data"
start
wait_until_healthy
signed_in=$(ask_form -H 'Host: bottleship.lan:8585' \
    -H 'Sec-Fetch-Site: same-origin' \
    --data-urlencode "username=Sam" --data-urlencode "password=$password" \
    http://127.0.0.1:8585/login)
[ "$signed_in" = "303" ] || fail "Sam could not sign in after a restart ($signed_in)"
stop_cleanly

step=8
echo "8. Password checks hand their memory back (issue #36)"
# Without this setting glibc keeps each freed 19 MiB Argon2 block, and Bottleship grows by
# hundreds of MB with sign-ins: fatal on a 1 GB Raspberry Pi. See the Dockerfile.
tunables=$("$engine" image inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$image" \
    | sed -n 's/^GLIBC_TUNABLES=//p')
case ":$tunables:" in
    *":glibc.malloc.mmap_threshold=1048576:"*) ;;
    *) fail "the image does not set GLIBC_TUNABLES=glibc.malloc.mmap_threshold=1048576 (got '$tunables')" ;;
esac

echo "All checks passed."
