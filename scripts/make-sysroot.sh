#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Create a Debian cross-compile sysroot for scripts/package.sh.
#
# Usage: sh scripts/make-sysroot.sh <amd64|arm64|armhf|i386> [dest] [suite]
#   amd64 too: the release amd64 .deb is linked against a bookworm
#   sysroot so it runs cleanly on bookworm (no GLIBC_2.39 warnings).
#   dest   default: ~/workspace/multiarch-sysroots/<arch>
#   suite  default: bookworm (glibc 2.36, so the resulting binaries
#          also run on trixie / Raspberry Pi OS trixie; a trixie
#          sysroot would NOT run on bookworm)
#
# How it works: `debootstrap --foreign` downloads the target
# architecture's packages (minbase + the -dev libraries Markhor
# links: cairo, pango, glib, PAM, libc) without running any of
# them; the downloaded .debs are then extracted in place with
# dpkg-deb -x. No maintainer scripts run and nothing is installed
# on the build machine. debootstrap wants root (or fakeroot) for
# device nodes; as a plain user it still produces a usable sysroot
# with mknod warnings.
#
# See docs/MULTI-ARCH.md for the full picture.
set -e
ARCH=${1:-}
case "$ARCH" in
    amd64|arm64|armhf|i386) ;;
    *) echo "usage: sh scripts/make-sysroot.sh <amd64|arm64|armhf|i386> [dest] [suite]" >&2; exit 2 ;;
esac
DEST=${2:-"$HOME/workspace/multiarch-sysroots/$ARCH"}
SUITE=${3:-bookworm}
case "$DEST" in
    /|"$HOME"|"$HOME"/) echo "make-sysroot.sh: refusing dest '$DEST'" >&2; exit 2 ;;
esac
if [ -e "$DEST/usr/lib" ]; then
    echo "make-sysroot.sh: $DEST already looks like a sysroot; remove it first" >&2
    exit 1
fi
command -v debootstrap >/dev/null || {
    echo "make-sysroot.sh: debootstrap not installed (apt install debootstrap)" >&2; exit 1; }

mkdir -p "$(dirname "$DEST")"
debootstrap --foreign --arch="$ARCH" --variant=minbase \
    --include=libc6-dev,libcairo2-dev,libpango1.0-dev,libglib2.0-dev,libpam0g-dev \
    "$SUITE" "$DEST" http://deb.debian.org/debian
# --foreign only extracts the required set; extract every
# downloaded package so the -dev libraries and their dependency
# closure (pixman, harfbuzz, fontconfig, X libs, ...) are present
# for the linker and for qemu-user smoke runs (-L "$DEST").
for d in "$DEST"/var/cache/apt/archives/*.deb; do
    dpkg-deb -x "$d" "$DEST"
done
# A few .so symlinks are absolute (/lib/<triplet>/libpam.so.0);
# point them back inside the sysroot or the cross linker follows
# them onto the build machine.
find "$DEST/usr/lib" "$DEST/lib" -type l -lname '/*' 2>/dev/null |
while read -r link; do
    target=$(readlink "$link")
    if [ -e "$DEST$target" ]; then
        ln -sf "$DEST$target" "$link"
    fi
done
echo "SYSROOT_OK $ARCH $SUITE $DEST"
