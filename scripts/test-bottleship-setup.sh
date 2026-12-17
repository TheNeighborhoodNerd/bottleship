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
for tool in awk cat chmod cmp cp cut date diff dirname env find grep head hostname install kill mkdir \
    mktemp mv perl rm rmdir sed sh sha256sum sleep sort stat tac tail test tr true uname wc; do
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
    --version) echo "podman version $(cat "$T/state/podman-version")"; exit 0 ;;
    compose)
        case $2 in
            version) exit 0 ;;
            up) exec "$BIN/start" "$kind" ;;
            down) rm -f "$T/state/$kind.bottleship" ;;
        esac
        ;;
    ps) cat "$T/state/$kind.ps" 2> /dev/null; exit 0 ;;
    port) echo "0.0.0.0:8585" ;;
    rm) rm -f "$T/state/$kind.ghostship" ;;
    container)
        name=$(thing "$@")
        [ -e "$T/state/$kind.$name" ] || exit 1
        case $* in
            *Config.Image*) echo "example.com/bottleship:1" ;;
            *Config.Env*) cat "$T/state/env" 2> /dev/null ;;
            *State.Pid*) echo 42 ;;
            *PODMAN_SYSTEMD_UNIT*) echo bottleship.service ;;
            *working_dir*) echo "$HOME/ship" ;;
            *config_files*) echo "$HOME/ship/compose.yaml" ;;
            *compose.service*) echo bottleship ;;
        esac
        ;;
    run)
        case $* in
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
    | sed -n 's/^.*\(BOTTLESHIP_CADDY_ADMIN\)[=:] *\(.*\)$/\1=\2/p' > "$T/state/env"
FAKE
chmod +x "$bin/engine" "$bin/start"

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
expect_said "Nothing to do"
expect_same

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
! grep -q 'podman.sock:' "$HOME/.config/containers/systemd/ghostship.container" || failed "the single socket file is mounted (a restart of the socket would leave it behind)"
machine rootful
run install $address --yes --ghostship containers
expect_code 0
grep -q '^Volume=/etc/containers/systemd:/quadlets:ro$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it can't see the stacks (rootful)"
grep -q '^Volume=/run/podman:/run/podman$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it doesn't get Podman's socket folder (rootful)"
grep -q '^Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock$' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "it isn't told where the socket is (rootful)"
! grep -q 'podman.sock:' "$ROOTDIR/etc/containers/systemd/ghostship.container" || failed "the single socket file is mounted (rootful)"
# The folder is root-only at boot: opened to Ghostship's group each time the socket starts.
grep -q '^ExecStartPost=/usr/bin/chgrp ghostship /run/podman$' "$ROOTDIR/etc/systemd/system/podman.socket.d/ghostship.conf" || failed "the socket's folder isn't opened to the group"
grep -q '^ExecStartPost=/usr/bin/chmod 0750 /run/podman$' "$ROOTDIR/etc/systemd/system/podman.socket.d/ghostship.conf" || failed "the socket's folder has the wrong rights"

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
