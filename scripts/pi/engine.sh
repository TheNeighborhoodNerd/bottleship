# Which container engine the Pi checks drive (sourced by the scripts here).
# Podman when it is installed, as the install guide recommends (rootless, a
# quadlet; 2026-11-22: "you should be using podman not docker"), else Docker.
# BOTTLESHIP_ENGINE=docker (or podman) picks one.
if [ -z "${BOTTLESHIP_ENGINE:-}" ]; then
    if command -v podman >/dev/null 2>&1; then
        BOTTLESHIP_ENGINE=podman
    else
        BOTTLESHIP_ENGINE=docker
    fi
fi
case "$BOTTLESHIP_ENGINE" in
    podman|docker) ;;
    *) echo "BOTTLESHIP_ENGINE must be podman or docker, not '$BOTTLESHIP_ENGINE'" >&2; exit 1 ;;
esac
engine=$BOTTLESHIP_ENGINE
export BOTTLESHIP_ENGINE

# Where the engine keeps images and containers (to see if it's the SD card).
engine_storage() {
    if [ "$engine" = podman ]; then
        podman info --format '{{.Store.GraphRoot}}' 2>/dev/null
    else
        docker info --format '{{.DockerRootDir}}' 2>/dev/null || echo /var/lib/docker
    fi
}
