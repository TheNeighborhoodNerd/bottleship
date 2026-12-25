#!/bin/sh
# Tests scripts/bottleship-setup.sh against pretend Podman, Docker, systemd and Caddy, in a
# folder that stands in for the whole machine. Changes nothing outside it.
#
#   sh scripts/test-bottleship-setup.sh
# shellcheck disable=SC2086 # $address is two words.
set -u

here=$(cd "$(dirname "$0")" && pwd)
setup=$here/bottleship-setup.sh
tests=$(mktemp -d) || exit 1
trap 'rm -rf "${tests:?}"' EXIT
failures=0
count=0

# ----- the pretend programs -------------------------------------------------------------------

bin=$tests/bin
# Programs some machines don't have.
some=$tests/some
# The real programs the script may use, and no others: not this machine's own Podman or Caddy.
tools=$tests/tools
mkdir "$bin" "$some" "$tools"
for tool in awk cat chgrp chmod cmp cp cut date diff dirname env find grep head hostname install kill mkdir \
    mktemp mv perl rm rmdir sed sh sha256sum sleep sort stat tac tail test timeout tr true uname wc; do
    if [ -x "/usr/bin/$tool" ]; then ln -s "/usr/bin/$tool" "$tools/"; else ln -s "/bin/$tool" "$tools/"; fi
done

# fake NAME [FOLDER]
fake() {
    { echo '#!/bin/sh'; cat "$tests/common"; cat; } > "${2:-$bin}/$1"
    chmod +x "${2:-$bin}/$1"
}

# Every call is written down, and the script can be stopped at any one of them.
cat > "$tests/common" <<'COMMON'
# One line each, or the count below would be wrong.
printf '%s %s\n' "${0##*/}" "$*" | head -n 1 >> "$T/log"
if [ -n "${STOP_AT:-}" ] && [ "$(wc -l < "$T/log")" = "$STOP_AT" ]; then
    kill -TERM "$(cat "$T/pid")"
fi
COMMON

fake sudo <<'FAKE'
export SUDO=yes
if [ -n "${SUDO_FAILS_AT:-}" ] && [ "$(wc -l < "$T/log")" -ge "$SUDO_FAILS_AT" ]; then
    echo "sudo: a password is required" >&2
    exit 1
fi
case $1 in
    stat)
        case $3:$4 in %u:*Caddyfile) cat "$T/state/caddyfile-owner" 2> /dev/null || echo 0; exit 0 ;; esac
        [ "$3" != %u ] || { cat "$T/state/opt-owner" 2> /dev/null || echo 0; exit 0; } ;;
    install)
        # There are no other users here, so no -o and -g. None of the words has a space.
        shift
        set -- $(echo "$*" | sed 's/-[og] [a-z0-9]* //g')
        exec install "$@"
        ;;
    chown)
        if [ "$2" = 0 ]; then rm -f "$T/state/caddyfile-owner"; else echo "$2" > "$T/state/caddyfile-owner"; fi
        exit 0
        ;;
    useradd) exit 0 ;;
esac
exec "$@"
FAKE

# One Bottleship, in $T/state/<engine>.bottleship while it runs.
cat > "$bin/engine" <<'FAKE'
#!/bin/sh
kind=$1
shift
thing() { for word; do :; done; echo "$word"; }
case $1 in
    info | pull) exit 0 ;;
    version) cat "$T/state/docker-version" 2> /dev/null || echo 26.1.5; exit 0 ;;
    --version) echo "podman version $(cat "$T/state/podman-version")"; exit 0 ;;
    compose)
        case $2 in
            version) exit 0 ;;
            ps) [ -e "$T/state/other-project" ] || echo 0123abcd; exit 0 ;;
            config) echo "proxy $(cat "$T/state/hash" 2> /dev/null || echo aa11)"; exit 0 ;;
            up)
                case $* in *" proxy") exec "$BIN/start-proxy" "$HOME/proxy/compose.override.yaml" ;; esac
                exec "$BIN/start" "$kind"
                ;;
            down) rm -f "$T/state/$kind.bottleship" ;;
        esac
        ;;
    ps)
        # The ids of all: Traefik, and an app with labels for it.
        if [ "$2" = -q ]; then echo 0123abcd; echo app; else cat "$T/state/$kind.ps" 2> /dev/null; fi
        exit 0
        ;;
    image) cat "$T/state/image" 2> /dev/null || echo sha256:one; exit 0 ;;
    port) echo "0.0.0.0:8585" ;;
    rm) rm -f "$T/state/$kind.ghostship" ;;
    container)
        name=$(thing "$@")
        case $name:$* in
            app:*Labels*) cat "$T/state/labels" 2> /dev/null; exit 0 ;;
            app:*NetworkMode*) cat "$T/state/shares" 2> /dev/null; exit 0 ;;
            app:* | 0123abcd:*) exit 0 ;;
        esac
        [ -e "$T/state/$kind.$name" ] || exit 1
        [ "$name" = bottleship ] || case $* in
            *working_dir*) echo "$HOME/proxy"; exit 0 ;;
            *config_files*) echo "$HOME/proxy/compose.yaml"; exit 0 ;;
            *compose.service*) echo proxy; exit 0 ;;
            *config-hash*) echo aa11; exit 0 ;;
            *Config.Image*) echo traefik:v3.8; exit 0 ;;
            *.Image*) echo sha256:one; exit 0 ;;
            *.Id*) echo 0123abcd; exit 0 ;;
            *Created.Unix*) date +%s; exit 0 ;;
            *State.Running*) echo true; exit 0 ;;
            *swarm*) cat "$T/state/swarm" 2> /dev/null; exit 0 ;;
            *PODMAN_SYSTEMD_UNIT*) echo proxy.service; exit 0 ;;
            *"json ."*) echo '{"Config":{"Env":["SECRET=hunter2"]}}'; exit 0 ;;
        esac
        # Where the script put it, on a machine that had none.
        ship=$HOME/ship
        [ -d "$ship" ] || ship=$HOME/bottleship
        case $* in
            *NetworkSettings*) cat "$T/state/has" 2> /dev/null ;;
            *NetworkMode*) cat "$T/state/network-mode" 2> /dev/null || echo bridge ;;
            *compose.project}}* | *'compose.project"}}'*) echo ship ;;
            *Config.Image*) echo "example.com/bottleship:1" ;;
            *Config.Env*) cat "$T/state/env" 2> /dev/null ;;
            *.Mounts*) cat "$T/state/mounts" 2> /dev/null ;;
            *State.Pid*) echo 42 ;;
            *PODMAN_SYSTEMD_UNIT*) echo bottleship.service ;;
            *working_dir*) echo "$ship" ;;
            *config_files*) echo "$ship/compose.yaml" ;;
            *compose.service*) echo bottleship ;;
        esac
        ;;
    run)
        case $* in
            *traefik-look*)
                cat > "$T/looked"
                [ ! -e "$T/state/too-old" ] || { echo "did not understand" >&2; exit 1; }
                file=$(sed 1d "$T/looked")
                rm "$T/looked"
                case $* in
                    *files) echo /srv/traefik.yml ;;
                    *api-file) echo sesame40; echo "# only the hash" ;;
                    # Its settings file, when it came along, is the only source.
                    *) if [ -n "$file" ]; then echo "$file"; else cat "$T/state/how"; fi ;;
                esac
                ;;
            *caddy-edit*)
                shift 6
                [ ! -e "$T/state/too-old" ] || { echo "did not understand" >&2; exit 1; }
                case $2 in
                    connect)
                        cat > "$T/edit.$$"
                        if grep -q 'admin off' "$T/edit.$$"; then echo "it has admin off" >&2; exit 3; fi
                        grep -q 'admin unix/' "$T/edit.$$" \
                            || printf '{\n\tadmin unix//opt/bottleship/caddy/admin/admin.sock|0660\n}\nimport /opt/bottleship/caddy/*.caddy\n'
                        cat "$T/edit.$$"
                        ;;
                    who-has) sed -n "s/^$3 goes to //p" | grep . ;;
                    remove-site) sed "/^$3 goes to /d" ;;
                    in-ranges) [ "$4" = 104.16.0.1 ] ;;
                esac
                ;;
            *ghostship*) : > "$T/state/$kind.ghostship" ;;
        esac
        ;;
    exec)
        # `exec -i`: standard input goes through.
        [ "$2" != -i ] || shift
        [ -e "$T/state/$kind.$2" ] || exit 1
        case "$2 $3" in
            "proxy test") [ -e "$T/state/settings-inside" ]; exit ;;
            "proxy cat") cat "$T/state/settings-inside"; exit ;;
        esac
        case "$2 $4" in
            "bottleship healthcheck")
                # As if its new lines stop it working.
                [ ! -e "$T/state/unhealthy" ] || ! grep -q ADMIN "$T/state/env" 2> /dev/null
                ;;
            "bottleship has-admin") [ -e "$T/state/admin" ] ;;
            "bottleship setup-code") echo "Setup code: ABCD" ;;
            "bottleship caddy-connect")
                [ ! -e "$T/state/connect-fails" ] || { echo "Caddy didn't take it: ambiguous" >&2; exit 1; }
                echo "# $*" > "$ROOTDIR/opt/bottleship/caddy/bottleship.caddy"
                ;;
            "proxy version") echo "Version:      $(cat "$T/state/traefik-version")" ;;
            "bottleship traefik-look") [ -e "$T/state/uses-traefik" ] ;;
            "bottleship traefik-connect")
                read -r password
                [ "$password" = "$(cat "$T/state/password" 2> /dev/null)" ] || { echo "Bottleship could not do that: wrong password" >&2; exit 1; }
                # As if it was stopped halfway: the file is there before anything else is known.
                echo "# $*" > "$ROOTDIR/srv/traefik/bottleship.yml"
                [ ! -e "$T/state/connect-fails" ] || { echo "Bottleship could not do that: plex already has a router" >&2; exit 1; }
                : > "$T/state/uses-traefik"
                echo "Traefik now sends it to Bottleship."
                ;;
            "bottleship traefik-disconnect")
                # Only with its folder.
                grep -q TRAEFIK_DIR "$T/state/env" 2> /dev/null || { echo "no folder" >&2; exit 1; }
                if [ "$5" = --look ]; then cat "$T/state/opens" 2> /dev/null; exit 0; fi
                rm -f "$ROOTDIR/srv/traefik/bottleship.yml" "$T/state/uses-traefik"
                ;;
            "bottleship machine-add") echo AAAA-BBBB-CCCC-DDDD ;;
            "ghostship status") if [ -e "$T/state/paired" ]; then echo "Paired"; else echo "Not paired."; fi ;;
            "ghostship pair")
                # The code comes in on standard input: never as an argument.
                [ "$5" = - ] || { echo "the code was given as an argument" >&2; exit 1; }
                read -r code
                [ "$code" = AAAA-BBBB-CCCC-DDDD ] || { echo "the code didn't come in on standard input" >&2; exit 1; }
                [ ! -e "$T/state/pair-fails" ] || { echo "the code is wrong" >&2; exit 1; }
                : > "$T/state/paired"
                ;;
            "ghostship healthcheck") exit 0 ;;
            *) exit 1 ;;
        esac
        ;;
esac
FAKE

# Starting Bottleship reads its files again.
cat > "$bin/start" <<'FAKE'
#!/bin/sh
: > "$T/state/$1.bottleship"
cat "$HOME/ship/"*.yaml "$HOME/bottleship/"*.yaml "$HOME/.config/containers/systemd/"bottleship* \
    "$HOME/.config/containers/systemd/bottleship.container.d/"* \
    "$ROOTDIR/etc/containers/systemd/"bottleship* "$ROOTDIR/etc/containers/systemd/bottleship.container.d/"* 2> /dev/null \
    | sed -nE 's/^.*(BOTTLESHIP_CADDY_ADMIN|BOTTLESHIP_TRAEFIK_DIR)[=:] *(.*)$/\1=\2/p' > "$T/state/env"
FAKE
# start-proxy FILE: Traefik, with that file if it is there.
cat > "$bin/start-proxy" <<'FAKE'
#!/bin/sh
if [ -e "$1" ]; then echo with; else echo without; fi >> "$T/restarts"
[ ! -e "$T/state/no-restart" ] || [ ! -e "$1" ] || { echo "no such thing" >&2; exit 1; }
if [ -e "$1" ] && [ -e "$T/state/site-breaks" ]; then : > "$T/broken"; else rm -f "$T/broken"; fi
FAKE
chmod +x "$bin/engine" "$bin/start" "$bin/start-proxy"

fake podman "$some" <<'FAKE'
if [ -n "${SUDO:-}" ]; then kind=rootful; else kind=rootless; fi
exec "$BIN/engine" "$kind" "$@"
FAKE
fake docker <<'FAKE'
exec "$BIN/engine" docker "$@"
FAKE

fake systemctl <<'FAKE'
if [ "$1" = --user ]; then kind=rootless; shift; else kind=rootful; fi
case "$*" in
    "cat caddy.service") [ -e "$T/state/caddy" ] ;;
    "is-active --quiet caddy.service") [ "$(cat "$T/state/caddy")" = on ] ;;
    "is-enabled caddy.service") echo disabled; exit 1 ;;
    "stop caddy.service") echo off > "$T/state/caddy" ;;
    "enable --now caddy.service") echo on > "$T/state/caddy" ;;
    "show -p ExecStart --value caddy.service") cat "$T/state/caddy-runs" ;;
    "show -p User --value caddy.service") echo caddy ;;
    "show -p MainPID --value caddy.service") echo 0 ;;
    "show -p SourcePath"*proxy.service)
        if [ "$kind" = rootless ]; then echo "$HOME/.config/containers/systemd/traefik.container"
        else echo "$ROOTDIR/etc/containers/systemd/traefik.container"; fi ;;
    "restart proxy.service") exec "$BIN/start-proxy" "$HOME/.config/containers/systemd/traefik.container.d/bottleship.conf" ;;
    "show -p SourcePath"*)
        if [ "$kind" = rootless ]; then echo "$HOME/.config/containers/systemd/bottleship.container"
        else echo "$ROOTDIR/etc/containers/systemd/bottleship.container"; fi ;;
    *start*bottleship.service) exec "$BIN/start" "$kind" ;;
    "start ghostship.service") : > "$T/state/$kind.ghostship" ;;
    "stop "*) name=${2%.service}; rm -f "$T/state/$kind.${name:?}" ;;
esac
FAKE

fake caddy "$some" <<'FAKE'
case $1 in
    version) echo "v$(cat "$T/state/caddy-version") h1:x=" ;;
    reload)
        # Caddy listens where its settings now say, and only there.
        [ "$7" = "$(cat "$T/state/listens")" ] || { echo "connection refused" >&2; exit 1; }
        if [ -e "$T/state/caddy-refuses" ] && grep -q 'admin unix' "$3"; then echo "Error: bad line" >&2; exit 1; fi
        if grep -q 'admin unix' "$3"; then
            : > "$ROOTDIR/opt/bottleship/caddy/admin/admin.sock"
            echo unix//opt/bottleship/caddy/admin/admin.sock > "$T/state/listens"
        else
            echo localhost:2019 > "$T/state/listens"
        fi
        ;;
esac
FAKE

fake ss <<'FAKE'
case $* in
    *:8585*) cat "$T/state/on-8585" 2> /dev/null ;;
    *) cat "$T/state/on-443" 2> /dev/null ;;
esac
exit 0
FAKE
fake setpriv <<'FAKE'
[ ! -e "$T/state/no-writing" ]
FAKE
fake getent <<'FAKE'
[ "$1" != ahosts ] || [ "$2" != behind.example.com ] || echo "104.16.0.1 STREAM"
FAKE
fake getenforce <<'FAKE'
cat "$T/state/selinux" 2> /dev/null || echo Disabled
FAKE
fake loginctl <<'FAKE'
case $1 in
    show-user) cat "$T/state/linger" 2> /dev/null ;;
    enable-linger) echo yes > "$T/state/linger" ;;
    disable-linger) rm -f "$T/state/linger" ;;
esac
FAKE
fake apt-get <<'FAKE'
case $* in
    *"-y caddy")
        echo on > "$T/state/caddy"
        mkdir -p "$ROOTDIR/etc/caddy"
        cp "$SOME/caddy" "$T/bin/caddy"
        echo ":80 {}" > "$ROOTDIR/etc/caddy/Caddyfile"
        ;;
esac
FAKE
fake curl <<'FAKE'
case $* in
    *--resolve*)
        # Only ever this machine.
        case $* in *"--noproxy * "*:80:127.0.0.1*:443:127.0.0.1*) ;; *) exit 1 ;; esac
        for url; do :; done
        if [ -e "$T/state/silent" ]; then code=000; elif [ -e "$T/broken" ]; then code=502; else code=200; fi
        echo "${url%%:*} $code"
        exit 0
        ;;
esac
while [ $# -gt 0 ]; do [ "$1" != -o ] || echo x > "$2"; shift; done
FAKE
fake gpg <<'FAKE'
while [ $# -gt 0 ]; do [ "$1" != -o ] || echo x > "$2"; shift; done
FAKE
# Never root, even where the tests run as root.
fake id <<'FAKE'
case $* in
    -u | -g) echo 1000 ;;
    -un) echo tester ;;
    *) echo 990 ;;
esac
FAKE

# ----- a pretend machine ----------------------------------------------------------------------

# machine rootless|rootful|docker|bare [podman version]
machine() {
    T=$tests/machine$((count = count + 1))
    ROOTDIR=$T/root
    HOME=$T/home
    BIN=$bin
    SOME=$some
    export T ROOTDIR HOME BIN SOME
    state=$T/state
    caddyfile=$ROOTDIR/etc/caddy/Caddyfile
    mkdir -p "$T/bin" "$state" "$HOME" "$ROOTDIR/run/systemd/system" "$ROOTDIR/proc/42" "$ROOTDIR/etc/caddy" \
        "$ROOTDIR/etc/containers/systemd" "$ROOTDIR/opt" "$ROOTDIR/usr/share/keyrings" "$ROOTDIR/etc/apt/sources.list.d"
    printf 'ID=debian\nVERSION_ID="13"\n' > "$ROOTDIR/etc/os-release"
    printf 'Uid:\t1001\t1001\nGid:\t1001\t1001\n' > "$ROOTDIR/proc/42/status"
    echo "${2:-5.4.2}" > "$state/podman-version"
    echo 2.11.9 > "$state/caddy-version"
    echo localhost:2019 > "$state/listens"
    echo "{ path=/usr/bin/caddy ; argv[]=/usr/bin/caddy run --environ --config /etc/caddy/Caddyfile ; }" > "$state/caddy-runs"
    mkdir -p "$ROOTDIR/run/user/1000"
    : > "$ROOTDIR/run/user/1000/bus"
    : > "$T/log"
    cp "$some/podman" "$T/bin/podman"
    [ "$1" != bare ] || return 0
    cp "$some/caddy" "$T/bin/caddy"
    echo on > "$state/caddy"
    printf '# mine\r\nold.example.com goes to localhost:9000\nimport /etc/caddy/more' > "$caddyfile"
    : > "$state/admin"
    : > "$state/$1.bottleship"
    case $1 in
        rootless) units=$HOME/.config/containers/systemd ;;
        rootful) units=$ROOTDIR/etc/containers/systemd ;;
        docker) units=$HOME/ship ;;
    esac
    mkdir -p "$units"
    if [ "$1" = docker ]; then
        printf 'services: {}\n' > "$units/compose.yaml"
    else
        printf '[Unit]\nDescription=Mine\n[Container]\nImage=x\n' > "$units/bottleship.container"
    fi
}

# run WORDS...: the script, with nobody at the keyboard (or $answers).
answers=
run() {
    printf '%b' "$answers" | BOTTLESHIP_SETUP_TEST_ROOT=$ROOTDIR XDG_RUNTIME_DIR=/run/user/1000 PATH=$T/bin:$bin:$tools \
        sh -c 'echo $$ > "$T/pid"; exec sh "$@"' sh "$setup" "$@" > "$T/out" 2>&1
    code=$?
}

# Everything on the machine, but not the script's own notes.
snapshot() {
    (cd "$T" && find root home state -path home/.local -prune -o -print | sort | while read -r path; do
        if [ -f "$path" ]; then echo "$path $(sha256sum < "$path")"; else echo "$path"; fi
    done)
}

# Traefik in a container has the ports, and there is no Caddy.
with_traefik() {
    rm -f "$state/caddy" "$T/bin/caddy" "$caddyfile"
    : > "$state/$1.proxy"
    printf 'other docker.io/library/nginx:1\nproxy docker.io/library/traefik:v3.8\n' > "$state/$1.ps"
    echo 'LISTEN 0 511 *:443 *:* users:(("docker-proxy",pid=7,fd=6))' > "$state/on-443"
    echo 3.8.3 > "$state/traefik-version"
    printf 'folder /srv/traefik\napi 8080\nnetwork web\n' > "$state/how"
    printf 'ship_default\n' > "$state/has"
    mkdir -p "$ROOTDIR/srv/traefik"
    echo "mine" > "$ROOTDIR/srv/traefik/own.yml"
}

# lacks_settings ENGINE: that Traefik has no folder, and its API is off.
lacks_settings() {
    printf 'folder-unset\napi-off\nnetwork web\nroom-api 8099 unset\n' > "$state/how"
    # shellcheck disable=SC2016 # Traefik's own quotes.
    echo '{"traefik.http.routers.a.rule":"Host(`app.example.com`)"}' > "$state/labels"
    echo sesame40 > "$state/password"
    if [ "$1" = docker ]; then
        mkdir "$HOME/proxy"
        echo 'services: {}' > "$HOME/proxy/compose.yaml"
    else
        mkdir -p "$HOME/.config/containers/systemd"
        echo '[Container]' > "$HOME/.config/containers/systemd/traefik.container"
        touch -d '1 hour ago' "$HOME/.config/containers/systemd/traefik.container"
    fi
}

failed() {
    failures=$((failures + 1))
    echo "FAIL: $doing: $*"
    sed 's/^/    /' "$T/out"
}

doing=
try() { doing=$*; }
expect_code() { [ "$code" = "$1" ] || failed "exit code $code, not $1"; }
expect_said() { grep -qF -- "$1" "$T/out" || failed "it didn't say \"$1\""; }
expect_not_said() { ! grep -qF -- "$1" "$T/out" || failed "it said \"$1\""; }
expect_same() { [ "$before" = "$(snapshot)" ] || { failed "the machine changed"; snapshot > "$T/after"; echo "$before" | diff - "$T/after"; }; }
expect_caddy_never_stopped() {
    ! grep -E '(restart|stop|reload) caddy' "$T/log" | grep -q systemctl || failed "Caddy was stopped or restarted"
}
refused() { expect_code 3; expect_said "$1"; expect_same; }
address="--address ship.example.com"

# ----- the tests ------------------------------------------------------------------------------

for kind in rootless rootful docker bare; do
    try "plan changes nothing ($kind)"
    machine $kind
    before=$(snapshot)
    run plan
    expect_code 0
    expect_said "This is what will change"
    expect_same
    ! grep -q '^sudo \(cp\|mv\|rm\|install\|tee\|sed\)' "$T/log" || failed "it changed something"
done

for kind in "rootless 5.4.2" "rootless 4.9.3" "rootful 5.4.2" "rootful 4.9.3" "docker 5.4.2"; do
    try "install, again, and undo ($kind)"
    # shellcheck disable=SC2086 # Two words.
    machine $kind
    before=$(snapshot)
    run install $address --ghostship none --yes
    expect_code 0
    expect_said "press Go online"
    expect_caddy_never_stopped
    grep -q '^import /opt' "$caddyfile" || failed "the Caddyfile isn't connected"
    grep -q 'CADDY_ADMIN=unix:/opt' "$state/env" || failed "Bottleship's container isn't connected"
    grep -q 'caddy-connect ship.example.com$' "$T/log" || failed "the address wasn't sent"
    connected=$(snapshot)
    run install $address --ghostship none --yes
    expect_code 0
    expect_said "Nothing to do"
    [ "$connected" = "$(snapshot)" ] || failed "a second run changed something"
    run undo --yes
    expect_code 0
    : > "$state/env"
    before=$(echo "$before"; echo "state/env $(sha256sum < /dev/null)")
    [ "$(echo "$before" | sort)" = "$(snapshot | sort)" ] || { failed "undo left something"; snapshot > "$T/after"; echo "$before" | sort | diff - "$T/after"; }
    expect_caddy_never_stopped
    run undo --yes
    expect_said "Nothing to do"
done

for kind in podman docker; do
    try "a machine with nothing ($kind)"
    machine bare
    [ "$kind" = podman ] || rm "$T/bin/podman"
    run install $address --yes --ghostship none
    expect_code 0
    expect_said "Setup code: ABCD"
    expect_said "Run this script again"
    ! grep -q caddy-connect "$T/log" || failed "it went on with no Admin"
    grep -q ':80 {}' "$caddyfile" || failed "no Caddy"
    : > "$state/admin"
    run install $address --yes --ghostship none
    expect_code 0
    expect_said "press Go online"
    grep -q '^import /opt' "$caddyfile" || failed "the Caddyfile isn't connected"
    run undo --yes
    expect_code 0
    [ "$(cat "$caddyfile")" = ":80 {}" ] || failed "the Caddyfile wasn't put back"
    [ ! -e "$ROOTDIR/opt/bottleship" ] || failed "the folder is still there"
    [ -z "$(find "$HOME" -name 'bottleship.container' -o -name compose.yaml)" ] || failed "its file is still there"
done

try "stopped at any moment, everything is put back"
at=1
while :; do
    machine rootless
    before=$(snapshot)
    STOP_AT=$at
    export STOP_AT
    run install $address --yes --ghostship none
    unset STOP_AT
    [ "$code" != 0 ] || break
    expect_code 1
    if [ -n "$(find "$HOME" -name main.undone)" ]; then expect_said "it was stopped"; fi
    rm -f "$state/env"
    expect_same
    expect_caddy_never_stopped
    at=$((at + 1))
done
[ "$at" -gt 40 ] || failed "it was only stopped $at times"
run undo --yes
expect_code 0

try "Caddy refuses"
machine rootless
before=$(snapshot)
: > "$state/caddy-refuses"
run install $address --yes --ghostship none
expect_code 1
expect_said "Error: bad line"
expect_said "Everything was put back"
rm -f "$state/caddy-refuses" "$state/env"
expect_same
expect_caddy_never_stopped

try "Caddy refuses the address"
machine rootful
before=$(snapshot)
: > "$state/connect-fails"
run install $address --yes --ghostship none
expect_code 1
expect_said "ambiguous"
rm -f "$state/connect-fails" "$state/env"
expect_same

try "Bottleship doesn't come up again"
machine rootless 4.9.3
before=$(snapshot)
: > "$state/unhealthy"
run install $address --yes --ghostship none
expect_code 1
expect_said "Bottleship didn't come up"
rm -f "$state/unhealthy" "$state/env"
expect_same
[ -e "$state/rootless.bottleship" ] || failed "Bottleship isn't running"

try "connected by hand"
machine rootful
echo "BOTTLESHIP_CADDY_ADMIN=unix:/run/mine.sock" > "$state/env"
before=$(snapshot)
run install --yes --ghostship none
expect_code 0
expect_said "this script leaves Caddy alone"
expect_said "press Go online"
expect_not_said "everything is set up"
expect_same
run install --yes --ghostship readings
expect_code 0
expect_said "Done."
expect_said "press Go online"

try "Caddy already listens on the socket"
machine rootless
run install $address --yes --ghostship none
: > "$ROOTDIR/opt/bottleship/caddy/bottleship.caddy"
run install --address new.example.com --yes --ghostship none
expect_code 0

try "Bottleship saved to the Caddyfile before undo"
machine rootless
run install $address --yes --ghostship none
[ "$(cat "$state/caddyfile-owner")" = 1001 ] || failed "Bottleship can't save to the Caddyfile"
grep -rq '^Volume=/etc/caddy:/etc/caddy$' "$HOME/.config/containers" || failed "Bottleship can't save from its container"
echo "more" >> "$caddyfile"
run undo --yes
expect_code 0
expect_said "kept what was changed since"
grep -q '^old.example.com' "$caddyfile" || failed "a line was lost"
grep -q 'more$' "$caddyfile" || failed "the change was lost"
! grep -q /opt/bottleship "$caddyfile" || failed "the script's lines stayed"
[ ! -e "$caddyfile.bottleship-new" ] || failed "a copy was left"
[ ! -e "$state/caddyfile-owner" ] || failed "Bottleship can still save"
[ ! -e "$ROOTDIR/opt/bottleship" ] || failed "the folder is still there"
expect_caddy_never_stopped

try "a site needs Bottleship when it is undone"
machine rootless
run install $address --yes --ghostship none
printf '\nimport /opt/bottleship/caddy/other' >> "$caddyfile"
before=$(snapshot)
run undo --yes
refused "by hand"

for why in "its owner isn't root" "editing is off" "Bottleship runs as root"; do
    try "Bottleship only reads the Caddyfile: $why"
    machine rootful
    case $why in
        its*) echo 1234 > "$state/caddyfile-owner" ;;
        editing*) echo BOTTLESHIP_CADDYFILE_EDIT=off > "$state/env" ;;
        *) printf 'Uid:\t0\t0\nGid:\t0\t0\n' > "$ROOTDIR/proc/42/status" ;;
    esac
    run install $address --yes --ghostship none
    expect_code 0
    expect_not_said "Let Bottleship save"
    ! grep -q 'sudo chown' "$T/log" || failed "it changed the owner"
    grep -rq '^Volume=/etc/caddy:/etc/caddy:ro$' "$ROOTDIR/etc/containers" || failed "it can write"
done

try "the container's file was changed before undo"
machine rootless 4.9.3
run install $address --yes --ghostship none
echo "Label=mine" >> "$HOME/.config/containers/systemd/bottleship.container"
run undo --yes
expect_code 0
grep -q Label=mine "$HOME/.config/containers/systemd/bottleship.container" || failed "the change was lost"
! grep -q BOTTLESHIP_CADDY "$HOME/.config/containers/systemd/bottleship.container" || failed "the script's lines stayed"

# refuses REASON: after the machine was changed to have it.
try "SELinux"
machine rootless; echo Enforcing > "$state/selinux"; before=$(snapshot)
run install $address --yes
refused "SELinux"

try "another system"
machine rootless; echo ID=fedora > "$ROOTDIR/etc/os-release"; before=$(snapshot)
run install $address --yes
refused "Debian and Ubuntu only"

try "an old Ubuntu"
machine rootless; printf 'ID=ubuntu\nVERSION_ID="22.04"\n' > "$ROOTDIR/etc/os-release"; before=$(snapshot)
run install $address --yes
refused "Ubuntu 24.04"

try "an old Caddy"
machine rootless; echo 2.6.2 > "$state/caddy-version"; before=$(snapshot)
run install $address --yes
refused "your Caddy is 2.6.2"

try "an old Bottleship"
machine rootless; : > "$state/too-old"; before=$(snapshot)
run install $address --yes
refused "too old"

try "Caddy in a container"
machine rootless; rm "$state/caddy" "$T/bin/caddy"
echo "proxy docker.io/library/caddy:2" > "$state/docker.ps"; before=$(snapshot)
run install $address --yes
refused "runs in a container (proxy)"
expect_said "Volume=/opt/bottleship/caddy"

try "Caddy run from another file"
machine rootless; echo "argv[]=/usr/bin/caddy run --config /srv/Caddyfile" > "$state/caddy-runs"; before=$(snapshot)
run install $address --yes
refused "doesn't run from /etc/caddy/Caddyfile"

try "a Caddyfile only Caddy can read"
machine rootless; chmod 640 "$caddyfile"; before=$(snapshot)
run install $address --yes
refused "can't read"

try "a Caddyfile that can't be connected"
machine rootless; echo "admin off" > "$caddyfile"; before=$(snapshot)
run install $address --yes
refused "it has admin off"

try "a compose.override.yaml"
machine docker; : > "$HOME/ship/compose.override.yaml"; before=$(snapshot)
run install $address --yes
refused "compose.override.yaml already"

try "nginx on port 443"
machine bare; echo 'LISTEN 0 511 *:443 *:* users:(("nginx",pid=7,fd=6))' > "$state/on-443"; before=$(snapshot)
run install $address --yes
refused "nginx"

try "port 8585 is taken"
machine bare; echo 'LISTEN 0 511 *:8585' > "$state/on-8585"; before=$(snapshot)
run install $address --yes
refused "already uses port 8585"

try "Bottleship is stopped"
machine rootless; rm "$state/rootless.bottleship"; before=$(snapshot)
run install $address --yes
refused "isn't running"

try "Podman was only just installed"
machine rootless; rm "$ROOTDIR/run/user/1000/bus"; before=$(snapshot)
run install $address --yes
refused "Sign out and in again"

try "no address"
machine rootless; before=$(snapshot)
run install --yes
refused "needs a web address"
run install --address 'nonsense' --yes
refused "needs a dot"
# shellcheck disable=SC2016
run install --address '$(x).com' --yes
refused "isn't a web address"

try "the address is taken"
machine rootless; before=$(snapshot)
run install --address old.example.com --yes --ghostship none
refused "already goes to localhost:9000"
answers='n\n'
run install --address old.example.com --ghostship none
refused "is taken"
answers='y\ny\n'
run install --address HTTPS://Old.example.com/ --ghostship none
expect_code 0
! grep -q '^old.example.com' "$caddyfile" || failed "the old site is still there"
grep -q '^# mine' "$caddyfile" || failed "another line was lost"
answers=

try "answering no"
machine rootless; before=$(snapshot)
answers='ship.example.com\nn\nn\n'
run install
refused "you said no"
answers=

try "behind Cloudflare"
machine rootless
run install --address behind.example.com --yes --ghostship none
expect_code 0
expect_said "behind Cloudflare's proxy"
grep -q 'caddy-connect behind.example.com --front-proxy' "$T/log" || failed "it didn't say so to Bottleship"

for kind in rootless rootful docker; do
    try "Ghostship ($kind)"
    machine $kind
    run install $address --yes
    expect_code 0
    [ -e "$state/$kind.ghostship" ] || failed "no Ghostship"
    [ -e "$state/paired" ] || failed "it isn't paired"
    ! grep -rq 'GHOSTSHIP_ALLOW=.*containers' "$HOME" "$ROOTDIR" "$T/log" || failed "--yes let it see the containers"
    ! grep -rqE '(podman|docker)\.sock' "$HOME/.config" "$ROOTDIR/etc" 2> /dev/null || failed "--yes gave it the socket"
    ! grep -rq AAAA-BBBB "$HOME" "$ROOTDIR" || failed "the code was left in a file"
    run install --yes --ghostship containers
    expect_said "Nothing to do"
    run undo --yes
    expect_code 0
    [ ! -e "$state/$kind.ghostship" ] || failed "Ghostship is still there"
done

try "Ghostship with the containers"
machine rootless
run install $address --yes --ghostship containers
expect_code 0
grep -q 'GHOSTSHIP_ALLOW=.*containers' "$HOME/.config/containers/systemd/ghostship.container" || failed "it can't see them"
grep -q '^Volume=%h/.config/containers/systemd:/quadlets:ro$' "$HOME/.config/containers/systemd/ghostship.container" || failed "it can't see the stacks"
grep -q '^Volume=%t/podman:/run/podman$' "$HOME/.config/containers/systemd/ghostship.container" || failed "it doesn't get Podman's socket folder"
grep -q '^Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock$' "$HOME/.config/containers/systemd/ghostship.container" || failed "it isn't told where the socket is"
! grep -q 'src=/,' "$HOME/.config/containers/systemd/ghostship.container" || failed "it gets the whole system disk"
grep -q '^Mount=type=bind,src=/etc/machine-id,dst=/disks/system/etc/machine-id,ro=true$' "$HOME/.config/containers/systemd/ghostship.container" || failed "it can't tell the system disk"
! grep -q 'podman.sock:' "$HOME/.config/containers/systemd/ghostship.container" || failed "the single socket file is mounted (a restart of the socket would leave it behind)"
machine rootful
run install $address --yes --ghostship containers
expect_code 0
grep -q '^Volume=/etc/containers/systemd:/quadlets:ro$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it can't see the stacks (rootful)"
grep -q '^Volume=/run/podman:/run/podman$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it doesn't get Podman's socket folder (rootful)"
grep -q '^Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it isn't told where the socket is (rootful)"
! grep -q 'src=/,' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it gets the whole system disk (rootful)"
grep -q '^Mount=type=bind,src=/etc/machine-id,dst=/disks/system/etc/machine-id,ro=true$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it can't tell the system disk (rootful)"
! grep -q 'podman.sock:' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "the single socket file is mounted (rootful)"
# It works with Podman as installed: root, with nothing changed on the host.
grep -q '^User=0:0$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it can't open Podman's socket (rootful)"
grep -q '^SecurityLabelDisable=true$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "SELinux would keep it from the socket (rootful)"
[ ! -e "$ROOTDIR/etc/systemd/system/podman.socket.d" ] || failed "Podman's socket was changed"

machine docker
run install $address --yes
expect_code 0
! grep -q 'src=/,' "$T/log" || failed "it gets the whole system disk (docker)"
grep -q 'type=bind,src=/etc/os-release,dst=/disks/system/etc/os-release,readonly' "$T/log" || failed "it can't tell the system disk (docker)"
grep -q 'GHOSTSHIP_NAME=[^ ]' "$T/log" || failed "it can't tell this machine's name (docker)"
! grep -q 'src=/etc/machine-id' "$T/log" || failed "Docker is given a file this machine hasn't got"

# with_disks: two disks, and much that isn't one to offer.
with_disks() {
    cat > "$ROOTDIR/proc/mounts" <<'MOUNTS'
/dev/sda2 / ext4 rw 0 0
/dev/sda2 /srv/same-disk ext4 rw 0 0
/dev/sda1 /boot ext4 rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/sdb1 /mnt/films/inside xfs rw 0 0
/dev/sdb1 /mnt/films xfs rw 0 0
/dev/sdc1 /srv/photos btrfs rw 0 0
/dev/sdd1 /media/stick exfat rw 0 0
/dev/sde1 /mnt/with\040space ext4 rw 0 0
/dev/sdf1 /mnt/a,b ext4 rw 0 0
/dev/sdg1 /mnt/gone ext4 rw 0 0
nas:/share /mnt/share nfs4 rw 0 0
/dev/sdh1 /var/lib/docker ext4 rw 0 0
MOUNTS
    disks_there
}
# disks_there: a folder for each, but for the one that is gone.
disks_there() {
    awk '$2 !~ /[\\,]|gone/ { print $2 }' "$ROOTDIR/proc/mounts" | while read -r folder; do mkdir -p "$ROOTDIR$folder"; done
}
# given FOLDER NAME: whether Ghostship gets that disk, on any engine.
given() {
    grep -qF -- "type=bind,src=$1,dst=/disks/$2,readonly,bind-recursive=disabled" "$T/log" \
        || grep -rsqxF "Mount=type=bind,src=$1,dst=/disks/$2,ro=true,bind-nonrecursive=true,bind-propagation=private" \
            "$HOME/.config/containers/systemd" "$ROOTDIR/etc/containers/systemd"
}
# How many disks it gets; the three files of the system disk are not among them.
disks_given() {
    { cat "$T/log"; find "$HOME/.config" "$ROOTDIR/etc/containers" -name ghostship.container -exec cat {} + 2> /dev/null; } \
        | grep -oE 'dst=/disks/[^,]*' | grep -vc '^dst=/disks/system/'
}

for kind in rootless rootful docker; do
    try "other disks ($kind)"
    machine $kind
    with_disks
    before=$(snapshot)
    run plan
    expect_code 0
    expect_said "/srv/photos  (photos)"
    expect_said "To add them, read-only: --disks"
    expect_not_said "It can't show"
    expect_same
    run install $address --yes
    expect_code 0
    expect_said "To add them, read-only: --disks"
    expect_not_said "It can't show"
    [ "$(disks_given)" = 0 ] || failed "--yes gave it disks"

    machine $kind
    with_disks
    run install $address --yes --disks
    expect_code 0
    given /srv/photos photos || failed "no photos"
    if [ $kind = rootless ]; then
        # With something else mounted inside, Podman would refuse it.
        ! given /mnt/films films || failed "a folder with another inside"
        expect_said "It can't show /mnt/films: something else is mounted inside it"
        [ "$(disks_given)" = 1 ] || failed "$(disks_given) disks, not 1"
    else
        given /mnt/films films || failed "no films"
        expect_not_said "It can't show"
        [ "$(disks_given)" = 2 ] || failed "$(disks_given) disks, not 2"
    fi
    expect_said "doesn't start while the folder of one is missing"
    [ $kind = docker ] || expect_said "ghostship.container too."
    run undo --yes
    expect_code 0
    [ ! -e "$state/$kind.ghostship" ] || failed "Ghostship is still there"

    # Ghostship: yes; the containers: no; the disks; do this.
    for answer in y n; do
        machine $kind
        with_disks
        answers="y\nn\n$answer\ny\n"
        run install $address
        answers=
        expect_code 0
        expect_said "it can read files there, never change them"
        if [ $answer = y ]; then given /srv/photos photos || failed "yes gave it no disks"
        else [ "$(disks_given)" = 0 ] || failed "no gave it disks"; fi
        if [ $answer = y ] && [ $kind = rootless ]; then expect_said "It can't show /mnt/films"
        else expect_not_said "It can't show"; fi
    done
done

try "other disks: the only one is left out"
machine rootless
printf '%s rw 0 0\n' "/dev/sda2 / ext4" "/dev/sdb1 /mnt/films ext4" "tmpfs /mnt/films/inside tmpfs" > "$ROOTDIR/proc/mounts"
disks_there
run plan
expect_code 0
expect_not_said "It can't show"
run plan --disks
expect_code 0
expect_said "It can't show /mnt/films"

try "other disks: names"
machine docker
printf '/dev/%s ext4 rw 0 0\n' "a / " "b /mnt/one/data" "c /mnt/two/data" "d /system" "e /mnt/system" | sed 's/  */ /g' > "$ROOTDIR/proc/mounts"
printf 'tank/%s zfs rw 0 0\n' "b /tank/b" "a /tank" >> "$ROOTDIR/proc/mounts"
disks_there
run install $address --yes --disks
expect_code 0
for disk in "/mnt/one/data mnt-one-data" "/mnt/two/data mnt-two-data" "/system disk-system" "/mnt/system mnt-system" "/tank tank"; do
    # shellcheck disable=SC2086 # Two words.
    given $disk || failed "not $disk"
done
[ "$(disks_given)" = 5 ] || failed "$(disks_given) disks, not 5"

try "other disks: an older Docker"
machine docker
with_disks
echo 24.0.9 > "$state/docker-version"
run install $address --yes --disks
expect_code 0
grep -qF 'src=/mnt/films,dst=/disks/films,readonly,bind-nonrecursive=true' "$T/log" || failed "a word this Docker doesn't know"

try "other disks, but no Ghostship"
machine docker
with_disks
run install $address --yes --disks --ghostship none
expect_code 0
expect_not_said "disks"

try "no other disks"
machine docker
printf '/dev/sda2 / ext4 rw 0 0\n' > "$ROOTDIR/proc/mounts"
run plan --disks
expect_code 0
expect_not_said "disks"

try "Ghostship doesn't pair"
machine rootless
: > "$state/pair-fails"
run install $address --yes
expect_code 1
expect_said "Only Ghostship failed"
[ ! -e "$state/rootless.ghostship" ] || failed "Ghostship is still there"
grep -q '^import /opt' "$caddyfile" || failed "Caddy was put back too"
rm "$state/pair-fails"
run install --yes
expect_code 0

try "sudo stops answering"
machine rootless 4.9.3
run install $address --yes --ghostship none
calls=$(wc -l < "$T/log")
unit=.config/containers/systemd/bottleship.container
at=10
while [ "$at" -lt "$calls" ]; do
    machine rootless 4.9.3
    old=$(cat "$HOME/$unit")
    SUDO_FAILS_AT=$at
    export SUDO_FAILS_AT
    run install $address --yes --ghostship none
    unset SUDO_FAILS_AT
    [ -e "$HOME/$unit" ] || failed "at $at: the owner's file is gone"
    if [ "$(cat "$HOME/$unit")" != "$old" ]; then expect_not_said "Everything was put back"; fi
    # Once sudo works again, undo finishes the job.
    run undo --yes
    expect_code 0
    [ "$(cat "$HOME/$unit")" = "$old" ] || failed "at $at: undo left the owner's file changed"
    ! grep -q '/opt/bottleship' "$caddyfile" || failed "at $at: undo left the Caddyfile changed"
    [ ! -e "$ROOTDIR/opt/bottleship" ] || failed "at $at: undo left the folder"
    at=$((at + 3))
done

try "cut off in the middle, with no time to put anything back"
machine rootless
run install $address --yes --ghostship none
calls=$(grep -n '^caddy reload' "$T/log" | head -n 1 | cut -d : -f 1)
machine rootless
before=$(snapshot)
sed 's/kill -TERM/kill -KILL/' "$some/caddy" > "$T/bin/caddy"
STOP_AT=$calls
export STOP_AT
run install $address --yes --ghostship none
unset STOP_AT
[ "$code" = 137 ] || failed "it wasn't cut off ($code)"
sleep 1
run install $address --yes --ghostship none
expect_code 3
expect_said "an earlier run didn't finish"
run undo --yes
expect_code 0
rm -f "$state/env"
expect_same
run undo --yes
expect_said "Nothing to do"

try "an old Caddyfile, but no Caddy"
machine bare
echo 'ship.example.com goes to localhost:9000' > "$caddyfile"
before=$(snapshot)
run install $address --yes --ghostship none
refused "Caddy isn't installed"

for kind in rootless rootful docker; do
    try "Bottleship's data is in /opt/bottleship ($kind)"
    machine $kind
    mkdir -p "$ROOTDIR/opt/bottleship/data" "$ROOTDIR/opt/bottleship/files/sites"
    echo keep > "$ROOTDIR/opt/bottleship/data/bottleship.db"
    printf '/opt/bottleship/data\n/opt/bottleship/files/sites\n/var/lib/elsewhere\n' > "$state/mounts"
    run plan $address --ghostship none
    expect_code 0
    expect_said "What is already in /opt/bottleship stays as it is"
    run install $address --yes --ghostship none
    expect_code 0
    expect_said "Done."
    run undo --yes
    expect_code 0
    [ "$(cat "$ROOTDIR/opt/bottleship/data/bottleship.db")" = keep ] || failed "the data was touched"
    [ -d "$ROOTDIR/opt/bottleship/files/sites" ] || failed "a mounted folder was removed"
    [ ! -e "$ROOTDIR/opt/bottleship/caddy" ] || failed "the script's folder stayed"
done

# The folder outlives undo when it holds the owner's data: it gets its group and mode back.
for ends in undo failure; do
    try "/opt/bottleship is as it was after $ends"
    machine rootful
    mkdir -p "$ROOTDIR/opt/bottleship/data"
    chmod 711 "$ROOTDIR/opt/bottleship"
    echo /opt/bottleship/data > "$state/mounts"
    [ "$ends" != failure ] || : > "$state/connect-fails"
    run install $address --yes --ghostship none
    if [ "$ends" = undo ]; then
        expect_code 0
        [ "$(stat -c %a "$ROOTDIR/opt/bottleship")" = 755 ] || failed "Caddy can't get through"
        run undo --yes
        expect_code 0
    else
        expect_code 1
    fi
    [ "$(stat -c %a "$ROOTDIR/opt/bottleship")" = 711 ] || failed "the mode is $(stat -c %a "$ROOTDIR/opt/bottleship"), not 711"
    grep -qx "sudo chgrp $(id -g) $ROOTDIR/opt/bottleship" "$T/log" || failed "the group wasn't put back"
done

try "a folder there that Bottleship doesn't mount"
machine rootless
mkdir -p "$ROOTDIR/opt/bottleship/data" "$ROOTDIR/opt/bottleship/data-old"
echo /opt/bottleship/data > "$state/mounts"
before=$(snapshot)
run install $address --yes --ghostship none
refused "/opt/bottleship/data-old"

try "/opt/bottleship is someone else's"
machine rootless
mkdir "$ROOTDIR/opt/bottleship"
echo 1000 > "$state/opt-owner"
before=$(snapshot)
run install $address --yes --ghostship none
refused "used for something else"
rm "$state/opt-owner"
: > "$ROOTDIR/opt/bottleship/mine"
before=$(snapshot)
run install $address --yes --ghostship none
refused "used for something else"
rm "$ROOTDIR/opt/bottleship/mine"
rmdir "$ROOTDIR/opt/bottleship"
ln -s /tmp "$ROOTDIR/opt/bottleship"
before=$(snapshot)
run install $address --yes --ghostship none
refused "is a link"

for inside in caddy caddy/sites caddy/admin; do
    try "$inside in /opt/bottleship is a link"
    machine rootless
    mkdir -p "$ROOTDIR/opt/bottleship"
    [ "$inside" = caddy ] || mkdir "$ROOTDIR/opt/bottleship/caddy"
    ln -s /tmp "$ROOTDIR/opt/bottleship/$inside"
    before=$(snapshot)
    run install $address --yes --ghostship none
    refused "/opt/bottleship/$inside is a link"
done

try "a link where a folder was is taken out by undo, and not followed"
machine rootless
: > "$state/admin"
run install $address --yes --ghostship none
expect_code 0
mkdir "$T/elsewhere"
: > "$T/elsewhere/keep"
: > "$T/elsewhere/bottleship.caddy"
rmdir "$ROOTDIR/opt/bottleship/caddy/sites"
ln -s "$T/elsewhere" "$ROOTDIR/opt/bottleship/caddy/sites"
run undo --yes
expect_code 0
[ ! -e "$ROOTDIR/opt/bottleship/caddy/sites" ] && [ ! -L "$ROOTDIR/opt/bottleship/caddy/sites" ] || failed "the link was left"
[ -e "$T/elsewhere/keep" ] || failed "undo followed the link"
rm -rf "$T/elsewhere"

try "the folder isn't open to Ghostship"
machine docker
printf 'Uid:\t65532\t65532\nGid:\t65532\t65532\n' > "$ROOTDIR/proc/42/status"
run install $address --yes --ghostship none
expect_code 0
[ "$(stat -c %a "$ROOTDIR/opt/bottleship")" = 750 ] || failed "others can look in /opt/bottleship"
grep -q 'compose up -d bottleship$' "$T/log" || failed "it started more than Bottleship"

try "a file this script made was changed before undo"
machine bare
: > "$state/admin"
run install $address --yes --ghostship none
echo "Volume=/mine:/mine" >> "$HOME/.config/containers/systemd/bottleship.container"
run undo --yes
expect_code 0
expect_said "your copy is"
[ ! -e "$HOME/.config/containers/systemd/bottleship.container" ] || failed "it is still there"
grep -rq 'Volume=/mine' "$HOME/.local/state/bottleship-setup" || failed "the change was lost"
! grep -q disable-linger "$T/log" || failed "it turned linger off"
expect_said "disable-linger"

try "the owner took the lines out of the Caddyfile"
machine rootless
run install $address --yes --ghostship none
run undo --yes < /dev/null
echo "mine alone" > "$caddyfile"
run install $address --yes --ghostship none
echo "mine, by hand" > "$caddyfile"
run undo --yes
expect_code 0
[ "$(cat "$caddyfile")" = "mine, by hand" ] || failed "the owner's Caddyfile was changed"
[ "$(cat "$state/listens")" = localhost:2019 ] || failed "Caddy still listens in the folder that is gone"
[ ! -e "$ROOTDIR/opt/bottleship" ] || failed "the folder is still there"

try "a stopped Caddy is stopped again"
machine rootless
echo off > "$state/caddy"
before=$(snapshot)
: > "$state/connect-fails"
run install $address --yes --ghostship none
expect_code 1
rm -f "$state/connect-fails" "$state/env"
expect_same

try "a machine with nothing, and it fails"
machine bare
: > "$state/admin"
: > "$state/connect-fails"
run install $address --yes --ghostship none
expect_code 1
expect_said "Caddy stays installed"

for kind in "rootless 5.4.2" "rootless 4.9.3" "rootful 5.4.2" "docker 5.4.2"; do
    try "Traefik: install, again, and undo ($kind)"
    # shellcheck disable=SC2086 # Two words.
    machine $kind
    with_traefik "${kind% *}"
    before=$(snapshot)
    run plan $address --ghostship none
    expect_code 0
    expect_said "Traefik's API has no password"
    expect_said "1 other files or folders"
    expect_same
    run install $address --ghostship none --yes
    expect_code 0
    expect_said "press Go online"
    expect_not_said Caddy
    grep -q 'traefik-connect ship.example.com http://proxy:8080$' "$T/log" || failed "the address wasn't sent"
    grep -q 'TRAEFIK_DIR=/etc/traefik/dynamic' "$state/env" || failed "Bottleship doesn't have the folder"
    grep -rqE 'UPSTREAM[=:] ?bottleship:8585' "$HOME" "$ROOTDIR/etc" || failed "Traefik couldn't find Bottleship"
    ! grep -E 'apt-get|(stop|restart|rm|up) .*proxy|sudo ch(own|mod|grp)' "$T/log" || failed "it did something to the owner's own"
    ! grep -rq hunter2 "$T/log" "$HOME" "$ROOTDIR" || failed "Traefik's own keys were left somewhere"
    connected=$(snapshot)
    run install $address --ghostship none --yes
    expect_code 0
    expect_said "Nothing to do"
    [ "$connected" = "$(snapshot)" ] || failed "a second run changed something"
    run undo --yes
    expect_code 0
    expect_not_said "Caddy itself"
    rm -f "$state/env"
    expect_same
    run undo --yes
    expect_said "Nothing to do"
done

try "Traefik: Bottleship's file for Docker Compose"
machine docker
with_traefik docker
run install $address --ghostship none --yes
expect_code 0
cat > "$T/want" <<'WANT'
# Made by Bottleship's setup script: connects Bottleship to Traefik.
services:
  bottleship:
    volumes:
      - /srv/traefik:/etc/traefik/dynamic
    environment:
      BOTTLESHIP_TRAEFIK_DIR: /etc/traefik/dynamic
      BOTTLESHIP_CADDY_UPSTREAM: bottleship:8585
    networks:
      - default
      - bottleship-traefik
networks:
  bottleship-traefik:
    external: true
    name: web
WANT
diff "$T/want" "$HOME/ship/compose.override.yaml" || failed "the file is different"

try "Traefik: they share a network already"
machine rootless
with_traefik rootless
echo web > "$state/has"
run install $address --ghostship none --yes
expect_code 0
! grep -q Network "$HOME/.config/containers/systemd/bottleship.container.d/traefik.conf" || failed "it joined another"

try "Traefik: Podman's own kind of network makes room"
machine rootless
with_traefik rootless
echo pasta > "$state/network-mode"
run install $address --ghostship none --yes
expect_code 0
grep -A 1 '^Network=$' "$HOME/.config/containers/systemd/bottleship.container.d/traefik.conf" | grep -q '^Network=web$' || failed "it wouldn't start"

for kind in rootless docker; do
    try "Traefik: a machine with no Bottleship ($kind)"
    machine bare
    with_traefik $kind
    run install $address --yes --ghostship none
    expect_code 0
    expect_said "Run this script again"
    ! grep -q traefik-connect "$T/log" || failed "it went on with no Admin"
    [ -e "$state/$kind.bottleship" ] || failed "Bottleship isn't where Traefik is"
    : > "$state/admin"
    run install $address --yes --ghostship none
    expect_code 0
    expect_said "press Go online"
    run undo --yes
    expect_code 0
    [ -z "$(find "$HOME" -name 'bottleship.container' -o -name compose.yaml)" ] || failed "its file is still there"
    [ ! -e "$ROOTDIR/srv/traefik/bottleship.yml" ] || failed "its file is still in Traefik"
done

for kind in rootless docker; do
    try "Traefik: stopped at any moment, everything is put back ($kind)"
    at=1
    while :; do
        machine $kind
        with_traefik $kind
        before=$(snapshot)
        STOP_AT=$at
        export STOP_AT
        run install $address --yes --ghostship none
        unset STOP_AT
        if [ "$code" = 0 ]; then
            [ "$(wc -l < "$T/log")" -ge "$at" ] || break
            # Two programs of one pipe came at once, so neither was this one.
            at=$((at + 1))
            continue
        fi
        expect_code 1
        rm -f "$state/env"
        expect_same
        at=$((at + 1))
    done
    [ "$at" -gt 25 ] || failed "it was only stopped $at times"
done

try "Traefik has a router in the way"
machine docker
with_traefik docker
before=$(snapshot)
: > "$state/connect-fails"
run install $address --yes --ghostship none
expect_code 1
expect_said "plex already has a router"
expect_said "Everything was put back"
rm -f "$state/connect-fails" "$state/env"
expect_same

try "Traefik's API has a password"
machine rootless
with_traefik rootless
printf 'folder /srv/traefik\napi-routed\nnetwork web\n' > "$state/how"
echo 'open sesame' > "$state/password"
before=$(snapshot)
run install $address --yes --ghostship none
refused "Add it: --traefik-api"
expect_said "--traefik-api https://"
answers='open sesame\n'
run install $address --yes --ghostship none --traefik-api https://proxy.example.com --traefik-user me
expect_code 0
grep -q 'traefik-connect ship.example.com https://proxy.example.com --name me$' "$T/log" || failed "it asked elsewhere"
rm "$state/password"
! grep -rq sesame "$T" || failed "the password was left somewhere"
machine rootless
with_traefik rootless
printf 'folder /srv/traefik\napi-routed\nnetwork web\n' > "$state/how"
echo 'open sesame' > "$state/password"
answers='https://proxy.example.com\nme\nopen sesame\ny\n'
run install $address --ghostship none
expect_code 0
expect_not_said sesame
answers=

try "Traefik: apps would become open"
machine docker
with_traefik docker
run install $address --yes --ghostship none
echo "Plex (plex.example.com), through your router plex@docker" > "$state/opens"
before=$(snapshot)
run undo --yes
expect_code 3
expect_said "plex@docker"
expect_said "--even-open"
expect_same
answers='n\n'
run undo
expect_code 3
expect_same
answers=
rm "$state/docker.bottleship"
before=$(snapshot)
run undo --yes --even-open
refused "must be running"
: > "$state/docker.bottleship"
run undo --yes --even-open
expect_code 0
[ ! -e "$HOME/ship/compose.override.yaml" ] || failed "the container still has the folder"

new_folder=.local/share/bottleship-traefik
for kind in rootless docker; do
    try "Traefik gets its start settings, and undo ($kind)"
    machine $kind; with_traefik $kind; lacks_settings $kind
    before=$(snapshot)
    run plan $address --ghostship none
    expect_code 0
    expect_said "TRAEFIK RESTARTS ONCE"
    expect_said "--entrypoints.traefik.address=:8099"
    expect_same
    [ ! -e "$T/restarts" ] || failed "it restarted Traefik"
    run install $address --ghostship none --yes
    expect_code 0
    expect_said "Your sites are back"
    expect_said "press Go online"
    [ "$(cat "$T/restarts")" = with ] || failed "Traefik restarted another number of times"
    grep -q 'traefik-connect ship.example.com http://proxy:8099 --name bottleship$' "$T/log" || failed "it asked elsewhere"
    grep -q "only the hash" "$HOME/$new_folder/bottleship-api.yml" || failed "the API has no password"
    [ "$(stat -c %a "$HOME/$new_folder/bottleship-api.yml")" = 600 ] || failed "others can read the hash"
    rm "$state/password"
    ! grep -rq sesame40 "$T" || failed "the password was left somewhere"
    rm "$ROOTDIR/srv/traefik/bottleship.yml"
    run undo --yes
    expect_code 0
    expect_said "TRAEFIK RESTARTS ONCE MORE"
    [ "$(tr '\n' ' ' < "$T/restarts")" = "with without " ] || failed "Traefik isn't as it was"
    [ ! -e "$HOME/$new_folder" ] || failed "the folder is still there"
    echo sesame40 > "$state/password"
    rm -f "$state/env"
    expect_same

    try "Traefik: stopped at any moment of its restart, everything is put back ($kind)"
    at=1
    while :; do
        machine $kind; with_traefik $kind; lacks_settings $kind
        before=$(snapshot)
        STOP_AT=$at
        export STOP_AT
        run install $address --yes --ghostship none
        unset STOP_AT
        if [ "$code" = 0 ]; then
            [ "$(wc -l < "$T/log")" -ge "$at" ] || break
            # Two programs of one pipe came at once, so neither was this one.
            at=$((at + 1))
            continue
        fi
        expect_code 1
        rm -f "$state/env"
        expect_same
        [ ! -e "$HOME/$new_folder" ] || failed "the folder is still there"
        [ ! -e "$T/restarts" ] || [ "$(tail -n 1 "$T/restarts")" = without ] || failed "Traefik kept the settings"
        at=$((at + 1))
    done
    [ "$at" -gt 40 ] || failed "it was only stopped $at times"

    for how in site-breaks no-restart connect-fails; do
        try "Traefik: $how, so it goes back ($kind)"
        machine $kind; with_traefik $kind; lacks_settings $kind
        : > "$state/$how"
        before=$(snapshot)
        run install $address --yes --ghostship none
        expect_code 1
        case $how in
            site-breaks) expect_said "https://app.example.com (200 before, 502 now)" ;;
            no-restart) expect_said "Traefik didn't restart" ;;
        esac
        expect_said "Everything was put back"
        [ "$(tr '\n' ' ' < "$T/restarts")" = "with without " ] || failed "Traefik isn't as it was"
        rm -f "$state/env"
        expect_same
    done
done

try "Traefik gets its start settings: the file for Docker Compose"
machine docker; with_traefik docker; lacks_settings docker
run install $address --ghostship none --yes
cat > "$T/want" <<WANT
# Made by Bottleship's setup script: start settings for Traefik, before its own.
services:
  proxy:
    entrypoint: ["/entrypoint.sh", "--providers.file.directory=/etc/traefik/bottleship", "--providers.file.watch=true", "--api=true", "--entrypoints.traefik.address=:8099"]
    volumes:
      - $HOME/$new_folder:/etc/traefik/bottleship:ro
WANT
diff "$T/want" "$HOME/proxy/compose.override.yaml" || failed "the file is different"

try "Traefik's start settings, changed by the owner since"
echo "# mine" >> "$HOME/proxy/compose.override.yaml"
before=$(snapshot)
run undo --yes
refused "you changed $HOME/proxy/compose.override.yaml"
mv "$HOME/proxy/compose.override.yaml" "$T/away"
run undo --yes
expect_code 0

try "Traefik has the folder, and only its API is off"
machine docker; with_traefik docker; lacks_settings docker
printf 'folder /srv/traefik\napi-off\nnetwork web\nroom-api 8080 unset\n' > "$state/how"
before=$(snapshot)
run install $address --ghostship none --yes
expect_code 0
expect_not_said "--providers.file"
[ -e "$ROOTDIR/srv/traefik/bottleship-api.yml" ] || failed "the API has no password"
run undo --yes
expect_code 0
rm -f "$state/env"
expect_same

try "Traefik gets its start settings: no Admin yet"
machine bare; with_traefik docker; lacks_settings docker
run install $address --yes --ghostship none
expect_code 0
expect_said "Run this script again"
[ ! -e "$T/restarts" ] || failed "it restarted Traefik too soon"
: > "$state/admin"
run install $address --yes --ghostship none
expect_code 0
expect_said "press Go online"

# without WHAT SAYS: after the machine was changed.
without() {
    before=$(snapshot)
    run install $address --yes --ghostship none
    refused "$1"
    ! grep -q traefik-connect "$T/log" || failed "it went on"
}
try "Traefik has no settings folder"
machine docker; with_traefik docker; printf 'folder-unset\napi-off\nnetwork web\n' > "$state/how"
without "doesn't read settings files from a folder"
expect_said "--providers.file.directory=/etc/traefik/dynamic"
expect_said "--api=true"
try "Traefik's API is off"
machine docker; with_traefik docker; printf 'folder /srv/traefik\napi-off\nnetwork web\n' > "$state/how"
without "API is off"
expect_not_said "--providers.file"
# alone WHY: it can't add the start settings itself, and says so.
alone() {
    without "This script can't add that by itself: $1"
    expect_said "--providers.file.directory=/etc/traefik/dynamic"
    [ ! -e "$T/restarts" ] || failed "it restarted Traefik"
}
lacking() { machine "$1"; with_traefik "$1"; lacks_settings "$1"; }
try "Traefik can't be given start settings"
lacking docker; printf 'folder-unset\napi-off\nnetwork web\nno-room it has a settings file\n' > "$state/how"
alone "it has a settings file"
for kind in rootless docker; do
    # Not on the machine, as in a volume or in the image: the arguments alone would say yes.
    lacking $kind; printf 'folder-unset\napi-off\nnetwork web\nno-room a file inside\n' > "$state/settings-inside"
    alone "a file inside"
done
lacking docker; echo mine > "$HOME/proxy/compose.override.yaml"
alone "there is a $HOME/proxy/compose.override.yaml already"
lacking docker; echo bb22 > "$state/hash"
alone "its Docker Compose file isn't as it was"
lacking docker; echo sha256:two > "$state/image"
alone "a restart would change its version"
lacking docker; echo container:0123abcd > "$state/shares"
alone "another container uses Traefik's network"
lacking docker; : > "$state/silent"
alone "none of your sites answered"
lacking docker; echo '{"traefik.enable":"true"}' > "$state/labels"
alone "it couldn't find your sites' addresses"
lacking rootless; echo 4.9.3 > "$state/podman-version"
alone "that needs Podman 5"
lacking rootless; touch -d '1 hour' "$HOME/.config/containers/systemd/traefik.container"
alone "its .container file was changed"
lacking rootless; echo "Pull=newer" >> "$HOME/.config/containers/systemd/traefik.container"
touch -d '1 hour ago' "$HOME/.config/containers/systemd/traefik.container"
alone "it fetches a newer Traefik"
try "Traefik's settings file is only in its container, and has all it needs"
machine docker; with_traefik docker
cp "$state/how" "$state/settings-inside"
printf 'folder-unset\napi-off\nnetwork web\n' > "$state/how"
run install $address --ghostship none --yes
expect_code 0
expect_said "press Go online"
try "Traefik's folder is only in its container"
machine docker; with_traefik docker; printf 'folder-inside /dynamic\napi 8080\nnetwork web\n' > "$state/how"
without "only inside its container"
try "Traefik's folder is in a volume"
machine docker; with_traefik docker; printf 'folder-unusual /dynamic\napi 8080\nnetwork web\n' > "$state/how"
without "can't tell where that is"
try "Traefik on the machine's own network"
machine docker; with_traefik docker; printf 'folder /srv/traefik\napi 8080\n' > "$state/how"
without "on no network of its own"
try "Traefik 2"
machine docker; with_traefik docker; echo 2.11.0 > "$state/traefik-version"
without "your Traefik is 2.11.0"
try "Traefik in Swarm"
machine docker; with_traefik docker; echo stack_proxy > "$state/swarm"
without "Docker Swarm"
try "two Traefiks"
machine docker; with_traefik docker; echo "second traefik:v3" >> "$state/docker.ps"
without "more than one Traefik"
try "Traefik in another engine"
machine rootless; with_traefik docker
without "don't run in the same place"
try "Traefik as root, and no Bottleship"
machine bare; with_traefik rootful
without "Install it as root first"
try "Traefik: Bottleship may not write there"
machine docker; with_traefik docker; : > "$state/no-writing"
without "sudo chgrp 1001 /srv/traefik && sudo chmod g+rwx /srv/traefik"
try "Traefik, and a compose.override.yaml"
machine docker; with_traefik docker; echo mine > "$HOME/ship/compose.override.yaml"
without "compose.override.yaml already"
expect_said "BOTTLESHIP_TRAEFIK_DIR: "
expect_not_said "/etc/caddy"
try "Traefik, and a drop-in of that name"
machine rootless; with_traefik rootless
mkdir "$HOME/.config/containers/systemd/bottleship.container.d"
echo "# mine" > "$HOME/.config/containers/systemd/bottleship.container.d/traefik.conf"
without "traefik.conf already"
try "Traefik, and Compose with another project name"
machine docker; with_traefik docker; : > "$state/other-project"
without "another project name"
try "Traefik, and Bottleship on the machine's own network"
machine docker; with_traefik docker; echo host > "$state/network-mode"
without "(host)"
try "Traefik, and an old Bottleship"
machine docker; with_traefik docker; : > "$state/too-old"
without "too old"

try "Traefik on other ports leaves Caddy as it is"
machine bare; with_traefik docker; rm "$state/on-443"; : > "$state/admin"
run install $address --yes --ghostship none
expect_code 0
expect_said "so this is about Caddy"
expect_said "press Go online"
[ -e "$state/caddy" ] || failed "no Caddy"

try "wrong words"
machine bare; before=$(snapshot)
run dance
expect_code 2
run install --ghostship everything
expect_code 2
run install --address
expect_code 2
expect_same

if [ "$failures" -gt 0 ]; then
    echo "$failures failed."
    exit 1
fi
echo "All $count machines behaved."
