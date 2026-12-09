#!/usr/bin/env bash
# Download what chapter 11 runs and was not written for dunlin, check
# each file's SHA-256, and unpack it. Each download goes into its own
# empty folder under code/lab/cache/ (not in git):
#   busybox/  Alpine's static busybox for riscv64 (env.sh pins it)
#   debian/   Debian 13's netboot Linux kernel for riscv64, to compare
#             against on the same QEMU (section 11.8)
# Run it once; it does nothing for a file that is already there.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../lab/env.sh"
LINUX_URL=${LINUX_URL:-https://deb.debian.org/debian/dists/trixie/main/installer-riscv64/current/images/netboot/debian-installer/riscv64/linux}
LINUX_SHA256=${LINUX_SHA256:-6666d20333fbc37f4ed797cbce0e790abb73abba0c9a6ca8734e676dbbc05127}

fetch() {  # fetch FOLDER URL SHA256 FILE
    local dir=$CACHE/$1 url=$2 sum=$3 file=$4
    if [[ -f $dir/$file ]]; then return; fi
    rm -rf "$dir" && mkdir -p "$dir"
    curl -fsSL -o "$dir/$file" "$url"
    if ! echo "$sum  $dir/$file" | shasum -a 256 -c - >/dev/null; then
        echo "get.sh: $file: SHA-256 does not match; deleted" >&2
        rm -rf "$dir"
        exit 1
    fi
    echo "get.sh: $file: $(wc -c <"$dir/$file" | tr -d ' ') bytes, SHA-256 ok"
}

# (env.sh builds BUSYBOX_APK with "v$ALPINE", and ALPINE is already
# "v3.25": the same URL, spelled out here.)
APK=https://dl-cdn.alpinelinux.org/alpine/$ALPINE/main/riscv64/busybox-static-$BUSYBOX_STATIC.apk
fetch busybox "$APK" "$BUSYBOX_SHA256" busybox.apk
if [[ ! -f $CACHE/busybox/bin/busybox.static ]]; then
    # An .apk is gzip'd tar streams; we want one file out of it.
    tar -xzf "$CACHE/busybox/busybox.apk" -C "$CACHE/busybox" \
        bin/busybox.static 2>/dev/null
fi
fetch debian "$LINUX_URL" "$LINUX_SHA256" linux
