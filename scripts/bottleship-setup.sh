#!/bin/sh
# Sets up Bottleship, Caddy and Ghostship on this machine (#513). Get it and run it:
#
#   podman run --rm ghcr.io/theneighborhoodnerd/bottleship:latest setup-script > setup.sh
#   sh setup.sh
#
# It looks first, shows everything it would change, and asks once. If anything goes wrong, or
# you press Ctrl-C, it puts everything back. `sh setup.sh undo` takes it all out again later.
# It never restarts a running Caddy, presses "Go online", or touches a router or firewall.
set -u
umask 022

USAGE='Usage: sh setup.sh [plan|install|undo] [choices]

  plan      Show what would change. Changes nothing.
  install   Set everything up (what it does if you leave this out).
  undo      Take out what this script set up.

Choices:
  --address ADDRESS   The web address for Bottleship, like home.example.com
  --replace           If a site in Caddy has that address already, replace it
  --ghostship WHICH   none, readings, or containers (full control of this machine)
  --image IMAGE       Which Bottleship to install, if it is not installed yet
  --yes               Ask nothing
'

# --- Where things are -------------------------------------------------------------------------

# Only the tests set this: a folder that stands in for /.
ROOT=${BOTTLESHIP_SETUP_TEST_ROOT:-}
DIR=/opt/bottleship/caddy
SOCKET=$DIR/admin/admin.sock
ETC=$ROOT/etc/caddy
CADDYFILE=$ETC/Caddyfile
STATE=${HOME:?}/.local/state/bottleship-setup
USER_UNITS=$HOME/.config/containers/systemd
SYSTEM_UNITS=$ROOT/etc/containers/systemd
COMPOSE_NEW=$HOME/bottleship
CONTAINER=bottleship
DEFAULT_IMAGE=ghcr.io/theneighborhoodnerd/bottleship:latest
# https://www.cloudflare.com/ips (2026-12-11)
CLOUDFLARE='173.245.48.0/20 103.21.244.0/22 103.22.200.0/22 103.31.4.0/22 141.101.64.0/18 108.162.192.0/18 190.93.240.0/20 188.114.96.0/20 197.234.240.0/22 198.41.128.0/17 162.158.0.0/15 104.16.0.0/13 104.24.0.0/14 172.64.0.0/13 131.0.72.0/22 2400:cb00::/32 2606:4700::/32 2803:f800::/32 2405:b500::/32 2405:8100::/32 2a06:98c0::/29 2c0f:f248::/32'

XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export XDG_RUNTIME_DIR

# --- Talking ----------------------------------------------------------------------------------

say() { printf '%s\n' "$*"; }

# Before anything was changed.
refuse() {
    printf '\nStopped: %s\nNothing was changed.\n' "$*" >&2
    exit 3
}

# ask QUESTION DEFAULT(y or n): true for yes.
ask() {
    if [ "$2" = y ]; then hint='[Y/n]'; else hint='[y/N]'; fi
    printf '%s %s ' "$1" "$hint"
    read -r reply || reply=
    [ -t 0 ] || echo
    case ${reply:-$2} in [Yy]*) return 0 ;; *) return 1 ;; esac
}

# Tests don't wait.
pause() { [ -n "$ROOT" ] || sleep "$1"; }

# version_at_least HAVE WANT
version_at_least() {
    [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n 1)" = "$2" ]
}

# --- Putting things back ----------------------------------------------------------------------

# Every change writes a line in $BACKUP/<part>.steps before it is made, so stopping at any
# moment can undo it. The parts: "main" (Bottleship and Caddy) and "ghostship".
BACKUP=
PART=main
CHANGING=

note() { printf '%s\n' "$*" >> "$BACKUP/$PART.steps"; }

kept_name() { printf '%s' "$1" | tr '/' '%'; }

# as_owner PATH COMMAND...: as me for files of mine, with sudo for the rest.
as_owner() {
    owned=$1
    shift
    case $owned in
        "$HOME"/*) "$@" ;;
        *) sudo "$@" ;;
    esac
}

# there PATH: yes or no, or nothing when sudo can't answer.
# shellcheck disable=SC2016 # For the other shell.
there() { sudo sh -c 'if [ -e "$1" ]; then echo yes; else echo no; fi' sh "$1"; }

# keep PATH: a copy to put back later, or a note that there was none.
keep() {
    case $(there "$1") in
        yes)
            sudo cp -a "$1" "$BACKUP/files/$(kept_name "$1")" || return 1
            note "file $1"
            ;;
        no) note "made $1" ;;
        *) return 1 ;;
    esac
}

# A file that was there before.
restore() {
    target=${1:?}
    kept=$BACKUP/files/$(kept_name "$target")
    # The copies are in a folder of mine, so looking needs no sudo.
    [ -e "$kept" ] || return 1
    as_owner "$target" cp -a "$kept" "$target"
}

# A file this script made.
remove_made() {
    target=${1:?}
    as_owner "$target" rm -f "${target:?}" || return 1
    folder=$(dirname "$target")
    case $folder in
        *.d | "$COMPOSE_NEW") as_owner "$target" rmdir "$folder" 2> /dev/null ;;
    esac
    return 0
}

# put NEW PATH: writes a file, keeping the owner and mode of one that was there.
put() {
    keep "$2" || return 1
    as_owner "$2" mkdir -p "$(dirname "$2")" || return 1
    if as_owner "$2" test -e "$2"; then
        as_owner "$2" cp "$1" "$2"
    else
        as_owner "$2" install -m 644 "$1" "$2"
    fi
}

# put_back PART: undoes that part's steps, last first. What fails stays in the list, so
# `undo` can try it again.
put_back() {
    trap '' INT TERM HUP
    [ -f "$BACKUP/$1.steps" ] || return 0
    # The steps are read from 3, so nothing that runs can eat them.
    tac "$BACKUP/$1.steps" > "$BACKUP/$1.back"
    : > "$BACKUP/$1.left"
    while read -r what arg <&3; do
        put_back_step "$what" "$arg" || printf '%s %s\n' "$what" "$arg" >> "$BACKUP/$1.left"
    done 3< "$BACKUP/$1.back"
    rm -f "$BACKUP/$1.done"
    if [ -s "$BACKUP/$1.left" ]; then
        tac "$BACKUP/$1.left" > "$BACKUP/$1.steps"
        return 1
    fi
    mv "$BACKUP/$1.steps" "$BACKUP/$1.undone"
}

put_back_step() {
    case $1 in
        file) restore "$2" ;;
        made) remove_made "$2" ;;
        caddyfile) put_back_caddyfile ;;
        caddyfile-owner) ! sudo test -e "$CADDYFILE" || sudo chown "${2:?}" "$CADDYFILE" ;;
        caddy-reload)
            reload_wherever && return 0
            say "Caddy couldn't be told about its settings. Restart it when it suits you: sudo systemctl restart caddy"
            ;;
        caddy-start)
            # Much later, Caddy may be in use.
            [ "$COMMAND" != undo ] || return 0
            sudo systemctl stop caddy.service || return 1
            [ "$2" = enabled ] || sudo systemctl disable caddy.service
            ;;
        caddy-installed) return 0 ;;
        restart) restart_bottleship > /dev/null 2>&1 ;;
        reload) services daemon-reload ;;
        podman-socket) sudo systemctl daemon-reload && sudo systemctl try-restart podman.socket ;;
        new-bottleship) remove_container bottleship ;;
        new-ghostship) remove_container ghostship ;;
        linger)
            # Much later, other containers may need it.
            [ "$COMMAND" != undo ] || return 0
            sudo loginctl disable-linger "$(id -un)"
            ;;
        folder)
            # Nothing is removed through a link: one put where a folder was is taken out as the
            # link it is, and the files in it are left alone.
            if ! sudo test -L "$ROOT/opt/bottleship" && ! sudo test -L "$ROOT$DIR"; then
                sudo rm -f "${ROOT}${DIR:?}/bottleship.caddy" || return 1
                if ! sudo test -L "$ROOT$DIR/admin"; then sudo rm -f "${ROOT}${SOCKET:?}" || return 1; fi
            fi
            for folder in "$DIR/admin" "$DIR/sites" "$DIR" /opt/bottleship; do
                if sudo test -L "$ROOT$folder"; then
                    sudo rm -f "$ROOT$folder" || return 1
                else
                    sudo rmdir "$ROOT$folder" 2> /dev/null || true
                fi
            done
            ;;
    esac
}

# Caddy loads its Caddyfile, at whichever address it listens on now.
reload_wherever() {
    caddy_reload "$CADDYFILE" "unix/$SOCKET" > /dev/null 2>&1 && return 0
    caddy_reload "$CADDYFILE" localhost:2019 > /dev/null 2>&1
}

put_back_caddyfile() {
    sudo rm -f "${CADDYFILE:?}.bottleship-new"
    restore "$CADDYFILE" || return 1
    reload_wherever && return 0
    say "Caddy did not take its old settings again. Look at: sudo systemctl status caddy" >&2
    return 1
}

# After a change was begun.
fail() {
    trap '' INT TERM HUP
    CHANGING=
    printf '\nThat did not work: %s\n' "$*" >&2
    if [ "$PART" = ghostship ]; then
        if put_back ghostship; then
            say "Bottleship and Caddy are set up. Only Ghostship failed, and was taken out again." >&2
        else
            say "Bottleship and Caddy are set up. Ghostship failed, and some of it is still there." >&2
        fi
        exit 1
    fi
    stays=
    if [ -f "$BACKUP/main.steps" ] && grep -q '^caddy-installed' "$BACKUP/main.steps" && command -v caddy > /dev/null; then
        stays=" Caddy stays installed."
    fi
    if put_back main; then
        say "Everything was put back.$stays" >&2
    else
        say "Not everything could be put back. To try again: sh setup.sh undo" >&2
        say "The old files are in $BACKUP/files" >&2
    fi
    exit 1
}

stopped() {
    # It may come while something's words go to a file.
    exec 1>&8 2>&9
    [ -z "$CHANGING" ] || fail "it was stopped."
    exit 1
}

# This part is done: keeps what undo needs, and how the files look now.
seal() {
    [ -f "$BACKUP/$PART.steps" ] || return 0
    sed -nE 's/^(file|made) //p' "$BACKUP/$PART.steps" | sort -u > "$WORK/paths"
    while read -r path <&3; do
        # Better no list than a wrong one.
        now=$(sum "$path") || return 0
        printf '%s %s\n' "$now" "$path"
    done 3< "$WORK/paths" > "$WORK/sums"
    cp "$WORK/sums" "$BACKUP/$PART.sums"
    : > "$BACKUP/$PART.done"
}

# The way a file is now, in one word.
# shellcheck disable=SC2024 # What sudo reads is written as me.
sum() {
    case $(there "$1") in
        yes) sudo cat "$1" > "$WORK/summed" || return 1 ;;
        no)
            say none
            return
            ;;
        *) return 1 ;;
    esac
    whole=$(sha256sum < "$WORK/summed") || return 1
    say "${whole%% *}"
}

# --- Podman, Docker, Caddy --------------------------------------------------------------------

# How Bottleship runs here: rootless, rootful or docker.
MODE=
NEW=
UNIT=bottleship.service
UNIT_FILE=
COMPOSE_DIR=
SERVICE=bottleship
DOCKER=docker

engine() {
    case $MODE in
        rootless) podman "$@" ;;
        rootful) sudo podman "$@" ;;
        docker) $DOCKER "$@" ;;
    esac
}

compose() { (cd "$COMPOSE_DIR" && $DOCKER compose "$@"); }

# A Bottleship that only reads and prints: no network, nothing kept.
tool() { engine run --rm -i --network none "$IMAGE" "$@"; }

bottleship() { engine exec "$CONTAINER" bottleship "$@"; }

services() {
    case $MODE in
        rootless) systemctl --user "$@" ;;
        *) sudo systemctl "$@" ;;
    esac
}

restart_bottleship() {
    case $MODE in
        docker) compose up -d "$SERVICE" ;;
        *) services daemon-reload && services restart "$UNIT" ;;
    esac
}

# Stops a container this script made. Its data stays.
remove_container() {
    which=${1:?}
    case $MODE:$which in
        docker:bottleship) [ ! -e "$COMPOSE_DIR/compose.yaml" ] || compose down > /dev/null 2>&1 ;;
        docker:*) ! has_container "$which" || $DOCKER rm -f "$which" > /dev/null ;;
        *)
            [ "$MODE" = rootless ] || sudo true || return 1
            services stop "$which.service" 2> /dev/null
            # Podman removes it when it stops.
            ! has_container "$which"
            ;;
    esac
}

wait_until_healthy() {
    tries=0
    until engine exec "$1" "$1" healthcheck > /dev/null 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 60 ] || return 1
        pause 1
    done
}

# caddy_reload FILE ADDRESS: asks the running Caddy to load FILE. Caddy tests it first and
# keeps the old settings if anything is wrong. Run with the service's own environment, which
# may hold tokens the file names; they never show in the list of running programs.
caddy_reload() {
    # As Caddy's own user from the start: root must not run with settings that user chose.
    # shellcheck disable=SC2016 # The dollars are Perl's.
    sudo perl -e '
        my ($test, $pid) = (shift, shift);
        my %theirs;
        if (open my $file, "<", "/proc/$pid/environ") {
            local $/;
            for (split /\0/, <$file>) {
                my ($name, $value) = split /=/, $_, 2;
                $theirs{$name} = $value if defined $value && $name ne "PATH";
            }
        }
        if (!$test) {
            my ($user, $group) = (getpwnam "caddy")[2, 3];
            exit 1 unless $user && $group;
            my @more;
            while (my @entry = getgrent) {
                push @more, $entry[2] if grep { $_ eq "caddy" } split " ", $entry[3];
            }
            $) = join " ", $group, $group, @more;
            $( = $group;
            $< = $user;
            $> = $user;
            exit 1 if $< != $user || $> != $user || $( != $group || $) != $group;
        }
        %ENV = (%ENV, %theirs);
        exec @ARGV or exit 1;
    ' "$ROOT" "$(systemctl show -p MainPID --value caddy.service)" \
        caddy reload --config "$1" --adapter caddyfile --address "$2"
}

podman_version() { podman --version | awk '{ print $3 }'; }

lingers() { [ "$(loginctl show-user "$(id -un)" -p Linger --value 2> /dev/null)" = yes ]; }

# --- Looking ----------------------------------------------------------------------------------

PORT=8585
# Nothing when Bottleship may save to the Caddyfile. Only that file in there is its to write.
READ_ONLY=:ro

container_lines() {
    cat <<LINES
Volume=$DIR:$DIR
Volume=/etc/caddy:/etc/caddy$READ_ONLY
Environment=BOTTLESHIP_CADDY_DIR=$DIR
Environment=BOTTLESHIP_CADDYFILE=/etc/caddy/Caddyfile
Environment=BOTTLESHIP_CADDY_ADMIN=unix:$SOCKET
Environment=BOTTLESHIP_CADDY_UPSTREAM=localhost:$PORT
LINES
}

refuse_by_hand() {
    {
        say
        say "To connect Bottleship to your Caddy by hand, follow"
        say "https://github.com/TheNeighborhoodNerd/bottleship/blob/main/docs/CADDY.md"
        say "Bottleship's container needs these, or your own folders in their place:"
        say
        container_lines
        say
        say "And the Caddyfile needs these:"
        say
        say "{"
        say "	admin unix/$SOCKET|0660"
        say "}"
        say "import $DIR/*.caddy"
    } >&2
    refuse "$@"
}

look_at_machine() {
    [ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || refuse "this script is for Linux on x86 only."
    [ "$(id -u)" != 0 ] || refuse "run this as your own account, not as root. It asks for sudo when it needs to."
    [ -d "$ROOT/run/systemd/system" ] || refuse "this machine doesn't use systemd."
    command -v sudo > /dev/null || refuse "this script needs sudo."
    # shellcheck source=/dev/null
    system=$(. "$ROOT/etc/os-release" 2> /dev/null && echo "${ID:-} ${VERSION_ID:-0}")
    case $system in
        "debian "*) version_at_least "${system#* }" 12 || refuse "this script needs Debian 12 or newer." ;;
        "ubuntu "*) version_at_least "${system#* }" 24.04 || refuse "this script needs Ubuntu 24.04 or newer." ;;
        *) refuse "this script is for Debian and Ubuntu only. To do it by hand: https://github.com/TheNeighborhoodNerd/bottleship/blob/main/docs/INSTALL.md" ;;
    esac
    if command -v getenforce > /dev/null && [ "$(getenforce)" = Enforcing ]; then
        refuse "SELinux is on, and this script doesn't know how to work with it yet."
    fi
    sudo true || refuse "it needs sudo to look around."
    if command -v docker > /dev/null && ! docker info > /dev/null 2>&1; then
        DOCKER='sudo docker'
    fi
}

# Whether this machine has the engine $MODE needs.
has_engine() {
    case $MODE in
        docker) command -v docker > /dev/null ;;
        *) command -v podman > /dev/null ;;
    esac
}

has_container() { engine container inspect "$1" > /dev/null 2>&1; }

look_for_bottleship() {
    for MODE in rootless rootful docker; do
        if has_engine && has_container "$CONTAINER"; then
            look_at_bottleship
            return
        fi
    done

    NEW=yes
    for file in "$USER_UNITS/bottleship.container" "$SYSTEM_UNITS/bottleship.container" "$COMPOSE_NEW/compose.yaml"; do
        if sudo test -e "$file"; then
            refuse "Bottleship is set up ($file) but isn't running. Start it, then run this again."
        fi
    done
    IMAGE=${IMAGE:-$DEFAULT_IMAGE}
    if command -v podman > /dev/null && version_at_least "$(podman_version)" 4.4; then
        MODE=rootless
        UNIT_FILE=$USER_UNITS/bottleship.container
    elif command -v docker > /dev/null && $DOCKER compose version > /dev/null 2>&1; then
        MODE=docker
        COMPOSE_DIR=$COMPOSE_NEW
    else
        refuse "it needs Podman 4.4 or newer. Install it (sudo apt install podman), then run this again."
    fi
    using=$(sudo ss -Hltn "sport = :$PORT" 2> /dev/null)
    [ -z "$using" ] || refuse "something already uses port $PORT. If that is Bottleship, its container must be named \"bottleship\"."
}

label() { engine container inspect --format "{{index .Config.Labels \"$1\"}}" "$CONTAINER" 2> /dev/null; }

# Bottleship's Caddy settings: none yet, "ours", or "theirs" (set by hand, and left alone).
CONNECTED=
set_edit=
look_at_bottleship() {
    [ -z "$IMAGE" ] || say "Bottleship is already installed, so --image is left out."
    IMAGE=$(engine container inspect --format '{{.Config.Image}}' "$CONTAINER")
    set_env=$(engine container inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$CONTAINER")
    set_admin=$(say "$set_env" | sed -n 's/^BOTTLESHIP_CADDY_ADMIN=//p')
    set_edit=$(say "$set_env" | sed -n 's/^BOTTLESHIP_CADDYFILE_EDIT=//p')
    case $set_admin in
        '') ;;
        "unix:$SOCKET") CONNECTED=ours ;;
        *) CONNECTED=theirs ;;
    esac
    published=$(engine port "$CONTAINER" 8585/tcp 2> /dev/null | sed -n 's/.*://p' | head -n 1)
    PORT=${published:-$PORT}
    if [ "$MODE" = docker ]; then
        COMPOSE_DIR=$(label com.docker.compose.project.working_dir)
        files=$(label com.docker.compose.project.config_files)
    else
        UNIT=$(label PODMAN_SYSTEMD_UNIT)
        UNIT_FILE=
        [ -z "$UNIT" ] || UNIT_FILE=$(services show -p SourcePath --value "$UNIT")
    fi
    [ -z "$CONNECTED" ] || return 0

    if [ "$MODE" = docker ]; then
        [ -n "$COMPOSE_DIR" ] || refuse_by_hand "Bottleship wasn't started with Docker Compose."
        case $files in
            *,* | *override*) refuse_by_hand "Bottleship's Docker Compose already has more than one file." ;;
            */compose.yaml | */compose.yml | */docker-compose.yaml | */docker-compose.yml) ;;
            *) refuse_by_hand "Bottleship's Docker Compose file has an unusual name ($files)." ;;
        esac
        for file in compose.override.yaml compose.override.yml docker-compose.override.yaml docker-compose.override.yml; do
            [ ! -e "$COMPOSE_DIR/$file" ] || refuse_by_hand "there is a $COMPOSE_DIR/$file already."
        done
        SERVICE=$(label com.docker.compose.service)
    else
        case $UNIT_FILE in
            *.container) ;;
            *) refuse_by_hand "Bottleship wasn't started from a .container file." ;;
        esac
    fi
}

CADDY=
OLD_ADMIN=localhost:2019
look_for_caddy() {
    if ! systemctl cat caddy.service > /dev/null 2>&1; then
        for with in podman 'sudo podman' "$DOCKER"; do
            command -v "${with##* }" > /dev/null || continue
            in_container=$($with ps --format '{{.Names}} {{.Image}}' 2> /dev/null | grep -i caddy | head -n 1)
            [ -z "$in_container" ] || refuse_by_hand "your Caddy runs in a container (${in_container%% *}), and this script only connects a Caddy that runs as a service."
        done
        ! sudo test -e "$CADDYFILE" || refuse "there is an /etc/caddy/Caddyfile, but Caddy isn't installed. Install Caddy (sudo apt install caddy) or move that file away, then run this again."
        ! command -v caddy > /dev/null || refuse_by_hand "Caddy is installed, but not as a service called caddy.service."
        CADDY=missing
    else
        case $(systemctl show -p ExecStart --value caddy.service) in
            *"--config /etc/caddy/Caddyfile"*) ;;
            *) refuse_by_hand "your Caddy doesn't run from /etc/caddy/Caddyfile." ;;
        esac
        [ "$(systemctl show -p User --value caddy.service)" = caddy ] || refuse_by_hand "your Caddy doesn't run as the user \"caddy\"."
        version=$(caddy version | sed 's/^v//; s/[ -].*//')
        version_at_least "$version" 2.8 || refuse_by_hand "your Caddy is $version. Bottleship needs 2.8 or newer."
        [ ! -L "$CADDYFILE" ] || refuse_by_hand "/etc/caddy/Caddyfile is a link to another file."
        sudo test -f "$CADDYFILE" || refuse_by_hand "there is no /etc/caddy/Caddyfile."
        for path in "$ETC" "$CADDYFILE"; do
            case $(sudo stat -c %a "$path") in
                *[4-7]) ;;
                *) refuse_by_hand "Bottleship can't read $path. If nothing in it is secret, let it: sudo chmod o+rX $path" ;;
            esac
        done
        CADDY=running
        systemctl is-active --quiet caddy.service || CADDY=stopped
    fi
    [ "$CADDY" != running ] || return 0
    holder=$(sudo ss -Hltnp 'sport = :80 or sport = :443' 2> /dev/null | sed -n 's/.*(("\([^"]*\)".*/\1/p' | sort -u | tr '\n' ' ')
    [ -z "$holder" ] || refuse "Caddy needs ports 80 and 443, but something else uses them: $holder"
}

# None of the folders this script makes may be a link somebody put there: sudo would make files
# and change owners in whatever the link leads to.
no_links_in_folders() {
    for folder in /opt/bottleship "$DIR" "$DIR/sites" "$DIR/admin"; do
        ! sudo test -L "$ROOT$folder" || refuse "$folder is a link to another place."
    done
}

# sudo makes folders in there, so nobody else may have put something in its way.
look_at_folder() {
    parent=$ROOT/opt/bottleship
    no_links_in_folders
    sudo test -e "$parent" || return 0
    if [ "$(sudo stat -c %u "$parent")" != 0 ] || [ -n "$(sudo find "$parent" -mindepth 1 -maxdepth 1 ! -name caddy)" ]; then
        refuse "/opt/bottleship is used for something else. Move it away, then run this again."
    fi
}

GHOSTSHIP_THERE=
look_for_ghostship() {
    mode=$MODE
    for MODE in rootless rootful docker; do
        if has_engine && has_container ghostship; then GHOSTSHIP_THERE=yes; fi
    done
    MODE=$mode
    for file in "$USER_UNITS/ghostship.container" "$SYSTEM_UNITS/ghostship.container"; do
        ! sudo test -e "$file" || GHOSTSHIP_THERE=yes
    done
}

describe() {
    case $MODE in
        rootless) how="Podman" ;;
        rootful) how="Podman (root)" ;;
        docker) how="Docker" ;;
    esac
    if [ -n "$NEW" ]; then found="no Bottleship yet ($how will run it)"; else found="Bottleship in $how"; fi
    case $CADDY in
        missing) found="$found, no Caddy yet" ;;
        '') ;;
        *) found="$found, Caddy $version" ;;
    esac
    if [ -n "$GHOSTSHIP_THERE" ]; then found="$found, Ghostship"; else found="$found, no Ghostship"; fi
    say "Found: $found."
}

# --- Deciding ---------------------------------------------------------------------------------

# Cloudflare's proxy stands before the address, by its own name records.
BEHIND=
look_up_address() {
    for ip in $(getent ahosts "$ADDRESS" 2> /dev/null | awk '{ print $1 }' | sort -u); do
        if tool caddy-edit in-ranges "$CLOUDFLARE" "$ip" < /dev/null 2> /dev/null; then
            BEHIND=yes
            return
        fi
    done
}

# What the Caddyfile becomes: $WORK/new from $WORK/old. $WORK/why says why not.
TAKEN=
edit_caddyfile() {
    # shellcheck disable=SC2024 # The copy is mine.
    sudo cat "$CADDYFILE" > "$WORK/old" 2> "$WORK/why" || return 1
    set -- --folder "$DIR"
    [ -z "$BEHIND" ] || set -- "$@" --cloudflare "$CLOUDFLARE"
    tool caddy-edit connect "$@" < "$WORK/old" > "$WORK/new" 2> "$WORK/why" || return 1
    TAKEN=
    [ -n "$ADDRESS" ] || return 0
    if goes_to=$(tool caddy-edit who-has "$ADDRESS" < "$WORK/old" 2> /dev/null); then
        TAKEN=${goes_to:-another page}
        tool caddy-edit remove-site "$ADDRESS" < "$WORK/new" > "$WORK/removed" 2> "$WORK/why" || return 1
        mv "$WORK/removed" "$WORK/new"
    fi
}

# Whether Bottleship has sent its address to Caddy before.
sent_before() { sudo test -s "$ROOT$DIR/bottleship.caddy"; }

choose_address() {
    if sent_before; then
        [ -z "$ADDRESS" ] || say "Bottleship is connected to Caddy already. To change its address, use Settings, then Proxy."
        ADDRESS=
        return
    fi
    SEND=yes
    if [ -z "$ADDRESS" ] && [ -z "$YES" ] && [ "$COMMAND" != plan ]; then
        printf 'The web address for Bottleship (like home.example.com): '
        read -r ADDRESS || ADDRESS=
        [ -t 0 ] || echo
    fi
    ADDRESS=$(printf '%s' "$ADDRESS" | tr -d ' ' | tr '[:upper:]' '[:lower:]' | sed 's#^https\{0,1\}://##; s#/*$##')
    case $ADDRESS in
        '') [ "$COMMAND" = plan ] || refuse "it needs a web address for Bottleship: --address home.example.com" ;;
        *[!a-z0-9.-]* | .* | -* | *.) refuse "\"$ADDRESS\" isn't a web address." ;;
        *.*) look_up_address ;;
        *) refuse "\"$ADDRESS\" isn't a web address: it needs a dot in it." ;;
    esac
}

# Whether Bottleship may save to the Caddyfile (2026-12-11), by owning it.
SAVE_WORK=
look_at_saving() {
    case $set_edit in *[Oo][Ff][Ff]*) return ;; esac
    who_is_bottleship || refuse "it couldn't tell which user Bottleship runs as."
    # As root it could write to everything in there.
    [ "$OWNER" != 0 ] || return 0
    if [ "$CADDY" = missing ]; then owner=0; else owner=$(sudo stat -c %u "$CADDYFILE"); fi
    case $owner in
        "$OWNER") READ_ONLY= ;;
        0)
            READ_ONLY=
            SAVE_WORK=yes
            ;;
        *) say "Bottleship will only read your Caddyfile, because it belongs to $(sudo stat -c %U "$CADDYFILE"), not root." ;;
    esac
}

CADDY_WORK=
SEND=
decide() {
    look_at_machine
    for steps in "$STATE"/*/*.steps; do
        [ ! -f "$steps" ] || [ -f "${steps%.steps}.done" ] \
            || refuse "an earlier run didn't finish. First take out what it did: sh setup.sh undo"
    done
    look_for_bottleship
    [ "$CONNECTED" = theirs ] || look_for_caddy
    [ -n "$CONNECTED" ] || look_at_folder
    [ "$CONNECTED" = theirs ] || look_at_saving
    look_for_ghostship
    describe

    if ! tool caddy-edit connect --folder "$DIR" < /dev/null > /dev/null 2> "$WORK/why"; then
        tail -n 3 "$WORK/why" | sed 's/^/  /' >&2
        refuse "this Bottleship is too old for this script, or its image couldn't be fetched. Update Bottleship first."
    fi

    if [ "$CONNECTED" != theirs ]; then
        choose_address
        if [ "$CADDY" = missing ]; then
            CADDY_WORK=yes
        else
            edit_caddyfile || refuse_by_hand "$(tail -n 1 "$WORK/why")"
            # Its control address until now, for the reload.
            ! grep -qF "admin unix/$SOCKET" "$WORK/old" || OLD_ADMIN=unix/$SOCKET
            cmp -s "$WORK/old" "$WORK/new" || CADDY_WORK=yes
        fi
        if [ -n "$TAKEN" ] && [ -z "$REPLACE" ] && [ "$COMMAND" != plan ]; then
            [ -z "$YES" ] || refuse "$ADDRESS already goes to $TAKEN. To replace it with Bottleship, add --replace."
            ask "$ADDRESS already goes to $TAKEN. Replace it with Bottleship?" n || refuse "$ADDRESS is taken."
            REPLACE=yes
        fi
    fi

    if [ -n "$GHOSTSHIP_THERE" ]; then
        GHOSTSHIP=none
    elif [ -z "$GHOSTSHIP" ]; then
        GHOSTSHIP=readings
        if [ -z "$YES" ] && [ "$COMMAND" != plan ]; then
            if ! ask "Set up Ghostship on this machine too? It shows how the machine is doing." y; then
                GHOSTSHIP=none
            elif ask "Let it see your containers? This gives Ghostship full control of this machine." n; then
                GHOSTSHIP=containers
            fi
        fi
    fi
}

# Every change, in words. False when there are none.
show_plan() {
    {
        case $NEW:$MODE in
            yes:rootless)
                say "- Install Bottleship with Podman ($IMAGE), in $UNIT_FILE"
                lingers || say "- Keep it running when you're signed out (linger)"
                ;;
            yes:docker) say "- Install Bottleship with Docker ($IMAGE), in $COMPOSE_DIR" ;;
        esac
        case $CADDY in
            missing) say "- Install Caddy, from Caddy's own package source" ;;
            stopped) say "- Start Caddy" ;;
        esac
        if [ -z "$CONNECTED" ]; then
            say "- Make the folder $DIR, shared by Bottleship and Caddy"
            say "- Give Bottleship's container these, and restart it (a few seconds):"
            container_lines | sed 's/^/      /'
        fi
        case $CADDY_WORK:$CADDY in
            yes:missing) say "- Connect Caddy to Bottleship, in /etc/caddy/Caddyfile" ;;
            yes:*)
                say "- Change /etc/caddy/Caddyfile. Caddy tests it first, and your sites stay up:"
                diff -u "$WORK/old" "$WORK/new" | sed '1,2d; s/^/      /'
                ;;
        esac
        [ -z "$SAVE_WORK" ] || say "- Let Bottleship save to /etc/caddy/Caddyfile (it becomes the file's owner)"
        if [ -n "$SEND" ]; then
            say "- Tell Caddy to send ${ADDRESS:-the web address you give} to Bottleship"
            [ -z "$BEHIND" ] || say "  ($ADDRESS is behind Cloudflare's proxy, so Caddy trusts it to say who the visitor is)"
        fi
        case $GHOSTSHIP in
            readings) say "- Install Ghostship, which reads how the machine is doing" ;;
            containers) say "- Install Ghostship, with full control of this machine's containers" ;;
        esac
    } > "$WORK/plan"
    [ -s "$WORK/plan" ] || return 1
    say
    say "This is what will change:"
    cat "$WORK/plan"
    say
}

# --- Doing ------------------------------------------------------------------------------------

start_bottleship() {
    if [ "$MODE" = docker ]; then
        # Put back last first: the container goes, then its file.
        note "made $COMPOSE_DIR/compose.yaml"
        note new-bottleship
        mkdir -p "$COMPOSE_DIR"
        cat > "$COMPOSE_DIR/compose.yaml" <<COMPOSE || fail "$COMPOSE_DIR/compose.yaml couldn't be written."
services:
  bottleship:
    image: $IMAGE
    container_name: bottleship
    restart: unless-stopped
    ports:
      - "$PORT:8585"
    volumes:
      # Everything Bottleship remembers lives here. Keep it on a local disk.
      - bottleship-data:/data
    # These lines lock the container down. Leave them as they are.
    read_only: true
    cap_drop:
      - ALL
    security_opt:
      - no-new-privileges:true

volumes:
  bottleship-data:
COMPOSE
        return
    fi

    note reload
    note "made $UNIT_FILE"
    note new-bottleship
    mkdir -p "$USER_UNITS"
    # Podman 4 hides who the visitor is unless told to use pasta.
    network=
    if ! version_at_least "$(podman_version)" 5.0 && command -v pasta > /dev/null; then
        network=Network=pasta
    fi
    cat > "$UNIT_FILE" <<QUADLET || fail "$UNIT_FILE couldn't be written."
[Unit]
Description=Bottleship

[Container]
Image=$IMAGE
ContainerName=bottleship
PublishPort=$PORT:8585
# Everything Bottleship remembers lives here. Keep it on a local disk.
Volume=bottleship-data:/data
# These lines lock the container down. Leave them as they are.
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
# Bottleship's files on this computer (like backups on another disk) belong to you.
UserNS=keep-id:uid=65532,gid=65532
# Lets Status send pings (ping checks). Podman allows only root by default.
Sysctl="net.ipv4.ping_group_range=65532 65532"
$network

[Service]
Restart=always

[Install]
WantedBy=default.target
QUADLET
    if ! lingers; then
        note linger
        sudo loginctl enable-linger "$(id -un)" || fail "linger couldn't be turned on."
    fi
}

# The user and group Bottleship's container has on this machine.
who_is_bottleship() {
    case $NEW:$MODE in
        yes:rootless) OWNER=$(id -u) GROUP=$(id -g) ;;
        yes:*) OWNER=65532 GROUP=65532 ;;
        *)
            pid=$(engine container inspect --format '{{.State.Pid}}' "$CONTAINER")
            OWNER=$(awk '/^Uid:/ { print $2 }' "$ROOT/proc/$pid/status")
            GROUP=$(awk '/^Gid:/ { print $2 }' "$ROOT/proc/$pid/status")
            ;;
    esac
    case $OWNER:$GROUP in
        *[!0-9:]* | :* | *:) return 1 ;;
    esac
}

make_folder() {
    who_is_bottleship || fail "it couldn't tell which user Bottleship runs as."
    sudo test -d "$ROOT$DIR" || note folder
    # Bottleship's container gets the inner folder itself, so only Caddy comes through here.
    # Ghostship may run as the same number as Bottleship and sees every disk: it mustn't.
    mode=755
    case $OWNER:$GROUP in 65532:* | *:65532) mode=750 ;; esac
    # Again, right before: the check at the start was a while ago.
    no_links_in_folders
    {
        sudo install -d -o root -g caddy -m "$mode" "$ROOT/opt/bottleship" \
            && sudo install -d -o "$OWNER" -g caddy -m 2750 "$ROOT$DIR" "$ROOT$DIR/sites" \
            && sudo install -d -o caddy -g "$GROUP" -m 2750 "$ROOT$DIR/admin"
    } || fail "the folder $DIR couldn't be made."
}

connect_container() {
    # Before the file, so that putting back restarts it after the file is as it was.
    [ -n "$NEW" ] || note restart
    case $MODE in
        docker)
            cat > "$WORK/lines" <<OVERRIDE
# Made by Bottleship's setup script: connects Bottleship to Caddy.
services:
  $SERVICE:
    volumes:
      - $DIR:$DIR
      - /etc/caddy:/etc/caddy$READ_ONLY
    environment:
      BOTTLESHIP_CADDY_DIR: $DIR
      BOTTLESHIP_CADDYFILE: /etc/caddy/Caddyfile
      BOTTLESHIP_CADDY_ADMIN: unix:$SOCKET
      BOTTLESHIP_CADDY_UPSTREAM: localhost:$PORT
OVERRIDE
            put "$WORK/lines" "$COMPOSE_DIR/compose.override.yaml"
            ;;
        *)
            if version_at_least "$(podman_version)" 5.0; then
                {
                    say "# Made by Bottleship's setup script: connects Bottleship to Caddy."
                    say "[Container]"
                    container_lines
                } > "$WORK/lines"
                put "$WORK/lines" "$UNIT_FILE.d/caddy.conf"
            else
                {
                    say "# bottleship-setup: start"
                    container_lines
                    say "# bottleship-setup: end"
                } > "$WORK/lines"
                sudo cat "$UNIT_FILE" | awk -v lines="$WORK/lines" '
                    { print }
                    /^\[Container\]/ && !done {
                        while ((getline line < lines) > 0) print line
                        done = 1
                    }' > "$WORK/unit"
                put "$WORK/unit" "$UNIT_FILE"
            fi
            ;;
    esac || fail "Bottleship's container couldn't be given its new lines."
    say "Starting Bottleship..."
    if ! restart_bottleship > "$WORK/why" 2>&1; then
        tail -n 5 "$WORK/why" >&2
        fail "Bottleship didn't start."
    fi
    wait_until_healthy "$CONTAINER" || fail "Bottleship didn't come up."
}

install_caddy() {
    say "Installing Caddy..."
    note caddy-installed
    keyring=/usr/share/keyrings/caddy-stable-archive-keyring.gpg
    from=https://dl.cloudsmith.io/public/caddy/stable
    {
        sudo apt-get update \
            && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y curl gpg ca-certificates \
            && curl -fsSL "$from/gpg.key" -o "$WORK/key" \
            && curl -fsSL "$from/debian.deb.txt" -o "$WORK/list" \
            && sudo gpg --batch --yes --dearmor -o "$ROOT$keyring" "$WORK/key" \
            && sudo install -m 644 "$WORK/list" "$ROOT/etc/apt/sources.list.d/caddy-stable.list" \
            && sudo chmod 644 "$ROOT$keyring" \
            && sudo apt-get update \
            && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y caddy
    } > "$WORK/why" 2>&1 < /dev/null || {
        tail -n 5 "$WORK/why" >&2
        fail "Caddy couldn't be installed."
    }
}

change_caddyfile() {
    edit_caddyfile || fail "$(tail -n 1 "$WORK/why")"
    [ -z "$TAKEN" ] || [ -n "$REPLACE" ] || fail "$ADDRESS already goes to $TAKEN. To replace it with Bottleship, add --replace."
    ! cmp -s "$WORK/old" "$WORK/new" || return 0
    keep "$CADDYFILE" || fail "the Caddyfile couldn't be copied."
    note caddyfile
    # Beside the old one, with its owner and mode.
    new=$CADDYFILE.bottleship-new
    { sudo cp -a "$CADDYFILE" "$new" && sudo cp "$WORK/new" "$new"; } || fail "the new Caddyfile couldn't be written."
    say "Connecting Caddy..."
    if ! caddy_reload "$new" "$OLD_ADMIN" > "$WORK/why" 2>&1; then
        grep -v '"level":"\(info\|warn\)"' "$WORK/why" | tail -n 5 >&2
        fail "Caddy didn't take the new Caddyfile."
    fi
    sudo mv "$new" "$CADDYFILE" || fail "the new Caddyfile couldn't be put in place."
    tries=0
    until sudo test -e "$ROOT$SOCKET"; do
        tries=$((tries + 1))
        [ "$tries" -lt 10 ] || fail "Caddy didn't open $SOCKET."
        pause 1
    done
}

let_it_save() {
    [ -n "$SAVE_WORK" ] || return 0
    note "caddyfile-owner $(sudo stat -c %u "$CADDYFILE")"
    { sudo chown "$OWNER" "$CADDYFILE" && sudo chmod u+w "$CADDYFILE"; } || fail "Bottleship couldn't be let to save to the Caddyfile."
}

# True once there is an Admin with two-factor; otherwise asks for one.
wait_for_admin() {
    bottleship has-admin > /dev/null 2>&1 && return 0
    ip=$(hostname -I 2> /dev/null | awk '{ print $1 }')
    say
    say "Bottleship is running. Before it goes further:"
    say "  1. Open http://${ip:-this machine}:$PORT"
    if bottleship setup-code > "$WORK/code" 2> /dev/null; then
        say "  2. Make your account with this code:"
        sed 's/^/     /' "$WORK/code"
    else
        say "  2. Sign in as the Admin."
    fi
    say "  3. Turn on two-factor, on the page Your account."
    [ -z "$YES" ] || return 1
    while :; do
        printf 'Press Enter when that is done, or type "later": '
        read -r reply || return 1
        [ "$reply" != later ] || return 1
        bottleship has-admin > /dev/null 2>&1 && return 0
        say "There is no Admin with two-factor yet."
    done
}

# Right after Podman is installed, the part of your sign-in it needs isn't running yet.
wake_session() {
    [ "$MODE" = rootless ] || return 0
    bus=$ROOT$XDG_RUNTIME_DIR/bus
    [ ! -e "$bus" ] || return 0
    { systemctl --user daemon-reload && systemctl --user start dbus.socket; } 2> /dev/null
    [ -e "$bus" ] || refuse "Podman was installed after you signed in. Sign out and in again (or restart this machine), then run this again."
}

install_all() {
    wake_session
    run=$(date +%Y%m%d-%H%M%S)
    { mkdir -p "$STATE" && chmod 700 "$STATE"; } || refuse "$STATE couldn't be made."
    # Two runs in one second are still two runs.
    until mkdir "$STATE/$run" 2> /dev/null; do
        [ -d "$STATE/$run" ] || refuse "$STATE/$run couldn't be made."
        run=$run.2
    done
    BACKUP=$STATE/$run
    mkdir "$BACKUP/files" || refuse "$BACKUP couldn't be made."
    printf '%s\n' "$MODE" "$UNIT" "$COMPOSE_DIR" "$SERVICE" > "$BACKUP/how"
    CHANGING=yes

    if [ "$CONNECTED" != theirs ]; then
        [ "$CADDY" != missing ] || install_caddy
        if ! systemctl is-active --quiet caddy.service; then
            note "caddy-start $(systemctl is-enabled caddy.service 2> /dev/null)"
            sudo systemctl enable --now caddy.service || fail "Caddy didn't start."
        fi
        [ -z "$NEW" ] || start_bottleship
        if [ -z "$CONNECTED" ]; then
            make_folder
            connect_container
        fi
        if [ -n "$SEND" ] && ! wait_for_admin; then
            seal
            CHANGING=
            say
            say "Run this script again once you have an account with two-factor."
            exit 0
        fi
        # That may have taken longer than sudo remembers.
        sudo true || fail "it needs sudo."
        change_caddyfile
        let_it_save
        if [ -n "$SEND" ]; then
            set -- caddy-connect "$ADDRESS"
            [ -z "$BEHIND" ] || set -- "$@" --front-proxy
            bottleship "$@" > "$WORK/why" 2>&1 || fail "$(tail -n 1 "$WORK/why")"
        fi
    fi
    seal

    if [ "$GHOSTSHIP" != none ]; then
        PART=ghostship
        install_ghostship
        seal
    fi
    CHANGING=
    say
    if [ -n "$SEND" ]; then
        say "Done. In Bottleship, open Settings, then Proxy, and press Go online."
        say "Your router must send ports 80 and 443 to this machine. Never forward port $PORT."
    else
        say "Done."
    fi
}

# --- Ghostship --------------------------------------------------------------------------------

install_ghostship() {
    say "Installing Ghostship..."
    case $IMAGE in
        *@*) ghost_image=ghcr.io/theneighborhoodnerd/ghostship:latest ;;
        */bottleship:*) ghost_image=${IMAGE%/bottleship:*}/ghostship:${IMAGE##*:} ;;
        */bottleship) ghost_image=${IMAGE%/bottleship}/ghostship:latest ;;
        *) ghost_image=ghcr.io/theneighborhoodnerd/ghostship:latest ;;
    esac
    allow=stats,temperatures,disks
    [ "$GHOSTSHIP" = readings ] || allow=$allow,containers
    case $MODE in
        rootless) ghost_unit=$USER_UNITS/ghostship.container ;;
        rootful) ghost_unit=$SYSTEM_UNITS/ghostship.container ;;
        docker) ghost_unit= ;;
    esac
    if [ -n "$ghost_unit" ]; then
        note reload
        note "made $ghost_unit"
    fi
    # A copy kept from before may be too old for this script. One made on this machine can't be
    # fetched: it is used as it is.
    engine pull "$ghost_image" > /dev/null 2>&1 || true
    note new-ghostship
    case $MODE in
        rootless) ghostship_rootless ;;
        rootful) ghostship_rootful ;;
        docker) ghostship_docker ;;
    esac
    tries=0
    until state=$(engine exec ghostship ghostship status 2> /dev/null); do
        tries=$((tries + 1))
        [ "$tries" -lt 30 ] || fail "Ghostship didn't come up."
        pause 1
    done
    case $state in
        *"Not paired"*)
            code=$(bottleship machine-add "$(uname -n)" 2> "$WORK/why") || fail "$(tail -n 1 "$WORK/why")"
            # The code goes in on standard input, so it is in no process list.
            printf '%s\n' "$code" | engine exec -i ghostship ghostship pair - > "$WORK/why" 2>&1 || fail "$(tail -n 1 "$WORK/why")"
            ;;
    esac
    wait_until_healthy ghostship || fail "Ghostship didn't connect to Bottleship."
}

ghostship_rootless() {
    {
        ghost_head true
        if [ "$GHOSTSHIP" = containers ]; then
            say "UserNS=keep-id"
            say "User=%U:%G"
            # The folder, not the single file: a restarted socket is a new file.
            say "Volume=%t/podman:/run/podman"
            say "Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock"
            say "Volume=%t/bus:/run/user-bus"
            say "Environment=GHOSTSHIP_SYSTEMD=unix:path=/run/user-bus"
            say "Volume=%h/.config/containers/systemd:/quadlets:ro"
            say "Environment=GHOSTSHIP_QUADLETS=/quadlets"
        fi
        # For readings, not as your account: it can't open what is yours.
        ghost_tail default.target
    } > "$WORK/unit"
    if [ "$GHOSTSHIP" = containers ]; then
        # Missing until a restart when it was installed just now; Ghostship mounts it.
        [ -e "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/bus" ] || systemctl --user start dbus.socket 2> /dev/null || true
        systemctl --user enable --now podman.socket 2> /dev/null || fail "Podman's socket couldn't be turned on."
    fi
    { mkdir -p "$USER_UNITS" && install -m 644 "$WORK/unit" "$USER_UNITS/ghostship.container"; } || fail "Ghostship's file couldn't be written."
    { services daemon-reload && services start ghostship.service; } || fail "Ghostship didn't start."
}

ghostship_rootful() {
    user=65532:65532
    if [ "$GHOSTSHIP" = containers ]; then
        getent passwd ghostship > /dev/null \
            || sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin ghostship \
            || fail "the user ghostship couldn't be made."
        user=$(id -u ghostship):$(id -g ghostship)
        # Podman makes /run/podman root-only at boot: opened to the group each time the socket starts.
        printf '[Socket]\nSocketGroup=ghostship\nExecStartPost=/usr/bin/chgrp ghostship /run/podman\nExecStartPost=/usr/bin/chmod 0750 /run/podman\n' > "$WORK/socket"
        note podman-socket
        {
            put "$WORK/socket" "$ROOT/etc/systemd/system/podman.socket.d/ghostship.conf" \
                && sudo systemctl daemon-reload \
                && sudo systemctl enable --now podman.socket 2> /dev/null \
                && sudo systemctl restart podman.socket
        } || fail "Podman's socket couldn't be turned on."
    fi
    {
        ghost_head true,bind-nonrecursive=true
        say "User=$user"
        if [ "$GHOSTSHIP" = containers ]; then
            say "Volume=/run/podman:/run/podman"
            say "Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock"
            say "Volume=/etc/containers/systemd:/quadlets:ro"
            say "Environment=GHOSTSHIP_QUADLETS=/quadlets"
        fi
        ghost_tail multi-user.target
    } > "$WORK/unit"
    { sudo mkdir -p "$SYSTEM_UNITS" && sudo install -m 644 "$WORK/unit" "$SYSTEM_UNITS/ghostship.container"; } || fail "Ghostship's file couldn't be written."
    { services daemon-reload && services start ghostship.service; } || fail "Ghostship didn't start."
}

ghostship_docker() {
    set -- -d --name ghostship --restart unless-stopped --read-only --cap-drop ALL \
        --security-opt no-new-privileges:true \
        --add-host host.docker.internal:host-gateway \
        --mount type=bind,src=/,dst=/disks/system,readonly,bind-recursive=disabled \
        -v ghostship-data:/data -e "GHOSTSHIP_ALLOW=$allow" \
        -e "GHOSTSHIP_BOTTLESHIP=http://host.docker.internal:$PORT"
    if [ "$GHOSTSHIP" = containers ]; then
        set -- "$@" -v /var/run/docker.sock:/var/run/docker.sock --group-add "$(stat -c %g "$ROOT/var/run/docker.sock")"
    fi
    $DOCKER run "$@" "$ghost_image" > "$WORK/why" 2>&1 || fail "$(tail -n 1 "$WORK/why")"
}

# ghost_head READONLY
ghost_head() {
    cat <<QUADLET
[Unit]
Description=Ghostship

[Container]
Image=$ghost_image
ContainerName=ghostship
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
Mount=type=bind,src=/,dst=/disks/system,ro=$1
Volume=ghostship-data:/data:U
Environment=GHOSTSHIP_BOTTLESHIP=http://host.containers.internal:$PORT
Environment=GHOSTSHIP_ALLOW=$allow
HealthCmd=["/usr/local/bin/ghostship","healthcheck"]
HealthInterval=60s
HealthStartPeriod=20s
QUADLET
}

ghost_tail() {
    printf '\n[Service]\nRestart=always\n\n[Install]\nWantedBy=%s\n' "$1"
}

# --- Undo -------------------------------------------------------------------------------------

undo_all() {
    look_at_machine
    # What is still to take out, newest first. A run that was cut off counts too.
    runs=$(find "$STATE" -maxdepth 2 -name '*.steps' 2> /dev/null | sed 's#/[^/]*$##; s#.*/##' | sort -ru)
    if [ -z "$runs" ]; then
        say "Nothing to do: this script set up nothing here, or it was taken out already."
        exit 0
    fi
    # The newest run that changed the Caddyfile says how it would be if nobody, and not
    # Bottleship either, had saved to it since.
    clean=
    for run in $runs; do
        [ -f "$STATE/$run/main.sums" ] || continue
        grep -q '^caddyfile *$' "$STATE/$run/main.steps" 2> /dev/null || continue
        was=$(sed -n "s# $CADDYFILE\$##p" "$STATE/$run/main.sums")
        if [ "$(sum "$CADDYFILE")" != "$was" ] && connected_by_caddyfile; then clean=$STATE/$run/files; fi
        break
    done

    say "This takes out:"
    for run in $runs; do cat "$STATE/$run"/*.steps; done | sort -u | while read -r what arg; do
        case $what in
            caddyfile) say "- Bottleship's lines in /etc/caddy/Caddyfile (Caddy keeps running)" ;;
            restart) say "- The Caddy lines of Bottleship's container, which restarts" ;;
            new-bottleship) say "- Bottleship's container (what it remembers is kept)" ;;
            new-ghostship) say "- Ghostship's container" ;;
            folder) say "- The folder $DIR" ;;
            linger) say "  (Your containers keep running when you're signed out. To stop that: sudo loginctl disable-linger $(id -un))" ;;
        esac
    done
    say "Caddy itself stays installed."
    [ -n "$YES" ] || ask "Do this?" n || refuse "you said no."

    [ -z "$clean" ] || clean_caddyfile
    worked=yes
    for run in $runs; do
        BACKUP=$STATE/$run
        { read -r MODE; read -r UNIT; read -r COMPOSE_DIR; read -r SERVICE; } < "$BACKUP/how"
        for PART in ghostship main; do
            [ -f "$BACKUP/$PART.steps" ] || continue
            if leave_changed_files; then put_back "$PART" || worked=; else worked=; fi
        done
    done
    if [ -z "$worked" ]; then
        say "Some of it could not be taken out. You can run undo again. The old files are in $STATE" >&2
        exit 1
    fi
    say "Done."
}

# The Caddyfile was saved to since, so only the script's own lines go. Caddy tests it first.
clean_caddyfile() {
    by_hand="Take the lines with $DIR out of /etc/caddy/Caddyfile by hand (the one from before is in $clean), then run undo again."
    socket=$(printf '%s' "$SOCKET" | sed 's/[.]/[.]/g')
    sudo cat "$CADDYFILE" | sed -E \
        -e "\\#^[[:space:]]*admin[[:space:]]+unix/$socket([|]0660)?[[:space:]]*\$#d" \
        -e "\\#^[[:space:]]*import[[:space:]]+$DIR/[*][.]caddy[[:space:]]*\$#d" > "$WORK/clean"
    if [ ! -s "$WORK/clean" ] || grep -qF "$DIR" "$WORK/clean"; then refuse "$by_hand"; fi
    new=$CADDYFILE.bottleship-new
    if ! { sudo cp -a "$CADDYFILE" "$new" && sudo cp "$WORK/clean" "$new" \
        && caddy_reload "$new" "unix/$SOCKET" > "$WORK/why" 2>&1; }; then
        grep -v '"level":"\(info\|warn\)"' "$WORK/why" 2> /dev/null | tail -n 5 >&2
        sudo rm -f "${CADDYFILE:?}.bottleship-new"
        refuse "Caddy doesn't take your Caddyfile without Bottleship's lines. $by_hand"
    fi
    sudo mv "$new" "$CADDYFILE" || refuse "the Caddyfile couldn't be saved. $by_hand"
    say "Took Bottleship's lines out of /etc/caddy/Caddyfile, and kept what was changed since. The one from before is in $clean"
}

connected_by_caddyfile() { sudo grep -qF -e "unix/$SOCKET" -e "import $DIR/" "$CADDYFILE"; }

# A file changed since is not this script's to put back. One this script made goes, but the
# owner's changes to it are kept.
leave_changed_files() {
    steps=$BACKUP/$PART.steps
    sed -nE 's/^(file|made) //p' "$steps" | sort -u > "$WORK/paths"
    while read -r path <&3; do
        now=$(sum "$path") || return 1
        # A run that was cut off doesn't know how it left its files.
        was=unknown
        [ ! -f "$BACKUP/$PART.sums" ] || was=$(awk -v path="$path" '{ sum = $1; sub(/^[^ ]* /, "") } $0 == path { print sum }' "$BACKUP/$PART.sums")
        [ "$now" != "$was" ] || continue
        if [ "$was" = unknown ] || grep -qxF "made $path" "$steps"; then
            [ "$now" != none ] || continue
            yours=$BACKUP/files/$(kept_name "$path").yours
            sudo cp -a "$path" "$yours" || return 1
            [ "$was" = unknown ] || say "You changed $path. It goes too, and your copy is $yours"
            continue
        fi
        if sudo grep -q '^# bottleship-setup: start$' "$path" 2> /dev/null; then
            # Podman 4: only this script's own lines go.
            as_owner "$path" sed -i '/^# bottleship-setup: start$/,/^# bottleship-setup: end$/d' "$path"
        elif [ "$path" != "$CADDYFILE" ] || [ -z "$clean" ]; then
            say "Left alone, because it was changed since: $path"
        fi
        if [ "$path" = "$CADDYFILE" ]; then
            sed 's/^caddyfile *$/caddy-reload/' "$steps"
        else
            cat "$steps"
        fi | grep -vxF "file $path" > "$WORK/steps"
        cp "$WORK/steps" "$steps"
    done 3< "$WORK/paths"
}

# --- Start ------------------------------------------------------------------------------------

COMMAND=install
ADDRESS=
IMAGE=
GHOSTSHIP=
REPLACE=
YES=

wrong() {
    printf '%s\n\n%s' "$1" "$USAGE" >&2
    exit 2
}

case ${1:-} in
    plan | install | undo)
        COMMAND=$1
        shift
        ;;
esac
while [ $# -gt 0 ]; do
    case $1 in
        --address | --image | --ghostship)
            [ $# -gt 1 ] || wrong "$1 needs something after it."
            case $1 in
                --address) ADDRESS=$2 ;;
                --image) IMAGE=$2 ;;
                --ghostship) GHOSTSHIP=$2 ;;
            esac
            shift
            ;;
        --replace) REPLACE=yes ;;
        --yes) YES=yes ;;
        -h | --help)
            printf '%s' "$USAGE"
            exit 0
            ;;
        *) wrong "It did not understand \"$1\"." ;;
    esac
    shift
done
case $GHOSTSHIP in
    '' | none | readings | containers) ;;
    *) wrong "--ghostship is none, readings or containers." ;;
esac

WORK=$(mktemp -d) || exit 1
trap 'rm -rf "${WORK:?}"' EXIT
exec 8>&1 9>&2
trap stopped INT TERM HUP

if [ "$COMMAND" = undo ]; then
    undo_all
    exit 0
fi
decide
if ! show_plan; then
    say "Nothing to do: everything is set up."
    exit 0
fi
[ "$COMMAND" = install ] || exit 0
[ -n "$YES" ] || ask "Do this?" n || refuse "you said no."
install_all
