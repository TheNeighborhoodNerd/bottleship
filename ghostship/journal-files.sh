#!/bin/sh
# Puts Debian's own journalctl and the libraries it needs in one folder
# (ghostship/Dockerfile runs this in a build stage), for reading the host's
# system logs. The image it goes in has the C library already, so that is
# left out. Usage: journal-files.sh <folder>
set -eu
to=$1
mkdir -p "$to/lib" "$to/licences"
cp /usr/bin/journalctl "$to/journalctl"

# What it is linked with, and what systemd loads only when a journal needs
# it: the compression a journal was written with, and the text search.
list() {
    ldd /usr/bin/journalctl | awk '$3 ~ /^\// { print $3 }'
    for name in libzstd.so.1 liblz4.so.1 liblzma.so.5 libpcre2-8.so.0; do
        ldconfig -p | awk -v name="$name" '$1 == name { print $NF; exit }'
    done
}
for file in $(list | sort -u); do
    case "$(basename "$file")" in
        libc.so.* | libm.so.* | libdl.so.* | libpthread.so.* | librt.so.* | ld-linux*) continue ;;
    esac
    cp -L "$file" "$to/lib/"
    real=$(readlink -f "$file")
    package=$(dpkg -S "$real" 2>/dev/null || dpkg -S "/usr$real" 2>/dev/null || dpkg -S "${real#/usr}")
    package=$(echo "$package" | head -n 1 | cut -d: -f1)
    cp -L "/usr/share/doc/$package/copyright" "$to/licences/$package"
    dpkg-query -W -f '${source:Package} ${source:Version} (${Package})\n' "$package" >> "$to/licences/SOURCES"
done
cp -L /usr/share/doc/systemd/copyright "$to/licences/systemd"
dpkg-query -W -f '${source:Package} ${source:Version} (${Package})\n' systemd >> "$to/licences/SOURCES"
# The full licences Debian's files above only name.
for text in LGPL-2.1 LGPL-2 GPL-2 Apache-2.0; do
    cp -L "/usr/share/common-licenses/$text" "$to/licences/$text.txt"
done
# Fails the build, not the first question, if something is missing.
for name in libzstd.so.1 liblz4.so.1 liblzma.so.5 libpcre2-8.so.0; do
    test -f "$to/lib/$name"
done
