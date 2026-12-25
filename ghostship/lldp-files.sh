#!/bin/sh
# Puts Debian's own lldpcli and the libraries it needs in one folder
# (ghostship/Dockerfile runs this in a build stage), for asking the host's
# lldpd which switch port each network port is plugged into. Only the client:
# lldpd itself stays on the host. Usage: lldp-files.sh <folder>
set -eu
to=$1
mkdir -p "$to/lib" "$to/licences"
cp /usr/sbin/lldpcli "$to/lldpcli"
note() {
    cp -L "/usr/share/doc/$1/copyright" "$to/licences/$1"
    dpkg-query -W -f '${source:Package} ${source:Version} (${Package})\n' "$1" >> "$to/licences/SOURCES"
}
note lldpd
for file in $(ldd /usr/sbin/lldpcli | awk '$3 ~ /^\// { print $3 }' | sort -u); do
    # The image it goes in has the C library already.
    case "$(basename "$file")" in
        libc.so.* | libm.so.* | libdl.so.* | libpthread.so.* | librt.so.* | ld-linux*) continue ;;
    esac
    cp -L "$file" "$to/lib/"
    real=$(readlink -f "$file")
    package=$(dpkg -S "$real" 2>/dev/null || dpkg -S "/usr$real" 2>/dev/null || dpkg -S "${real#/usr}")
    package=$(echo "$package" | head -n 1 | cut -d: -f1)
    test -f "$to/licences/$package" || note "$package"
done
# The full licences Debian's files above only name.
for text in GPL-3 GPL-2 LGPL-2.1 LGPL-2; do
    cp -L "/usr/share/common-licenses/$text" "$to/licences/$text.txt"
done
