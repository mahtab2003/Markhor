#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Markhor desktop installer.
#
# Downloads the .deb for your architecture from the GitHub release,
# verifies it against the release SHA256SUMS file, then installs it
# with apt (which pulls the dependencies). With --from-source it
# clones the repo, builds the .deb with scripts/package.sh, and
# installs that instead.
#
# Usage:
#   sh install.sh [options]
#   curl -fsSL https://raw.githubusercontent.com/mahtab2003/Markhor/dev/install.sh | sh -s -- [options]
#
# Options:
#   --help            Show this help and exit.
#   --version <ver>   Release to install, e.g. 0.1.4.1 (default: latest).
#                     With --from-source, builds tag v<ver> instead of dev.
#   --arch <arch>     amd64 | arm64 | armhf | i386 (default: detected).
#   --from-source     Build from source instead of downloading a release.
#   --dry-run         Print what would happen; download/install nothing.
#   --yes, -y         Do not ask for confirmation; pass -y to apt.
#
# Safety: works in a fresh mktemp directory, removed on exit; never
# deletes anything else. A checksum mismatch aborts before install.
set -eu

REPO="mahtab2003/Markhor"
VERSION=""
ARCH=""
FROM_SOURCE=0
DRY_RUN=0
YES=0

usage() {
    sed -n '3,25p' "$0" 2>/dev/null | sed 's/^# \{0,1\}//' || cat <<'EOF'
Markhor desktop installer.
Usage: sh install.sh [--version <ver>] [--arch <arch>]
                     [--from-source] [--dry-run] [--yes]
EOF
}

die() { echo "install.sh: $*" >&2; exit 1; }
say() { echo "==> $*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --help|-h) usage; exit 0 ;;
        --version) [ $# -ge 2 ] || die "--version needs a value"; VERSION=$2; shift 2 ;;
        --version=*) VERSION=${1#--version=}; shift ;;
        --arch) [ $# -ge 2 ] || die "--arch needs a value"; ARCH=$2; shift 2 ;;
        --arch=*) ARCH=${1#--arch=}; shift ;;
        --from-source) FROM_SOURCE=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        --yes|-y) YES=1; shift ;;
        *) die "unknown option: $1 (try --help)" ;;
    esac
done

# R30: the version goes into a URL and a filename — reject
# anything that is not a plain version string up front
# (path traversal / whitespace / shell surprises), before
# the dry-run plan even prints it.
VERSION=${VERSION#v}
case "$VERSION" in
    ''|*[!0-9A-Za-z.+~-]*)
        [ -z "$VERSION" ] || die "invalid version: $VERSION" ;;
esac

# --- architecture ---------------------------------------------------
if [ -z "$ARCH" ]; then
    if command -v dpkg >/dev/null 2>&1; then
        ARCH=$(dpkg --print-architecture)
    else
        case "$(uname -m)" in
            x86_64|amd64) ARCH=amd64 ;;
            aarch64|arm64) ARCH=arm64 ;;
            armv7l|armv8l) ARCH=armhf ;;
            i386|i686) ARCH=i386 ;;
            *) die "cannot detect architecture for $(uname -m); pass --arch" ;;
        esac
    fi
fi
case "$ARCH" in
    amd64|arm64|armhf|i386) ;;
    *) die "unsupported architecture '$ARCH' (amd64|arm64|armhf|i386)" ;;
esac

if [ "$DRY_RUN" = 1 ]; then
    if [ "$FROM_SOURCE" = 1 ]; then
        REF=${VERSION:+v$VERSION}; REF=${REF:-dev}
        say "Plan: clone $REPO@$REF, build markhor .deb for $ARCH, apt install it"
    else
        say "Plan: download markhor ${VERSION:-latest} ($ARCH) from github.com/$REPO releases,"
        say "      verify SHA-256 against the release SHA256SUMS, then apt install it"
    fi
    say "Dry run: nothing downloaded, built, or installed."
    exit 0
fi

# --- prerequisites --------------------------------------------------
command -v apt-get >/dev/null 2>&1 || die "apt-get not found; Markhor packages target Debian/Ubuntu"
if [ "$FROM_SOURCE" = 0 ]; then
    command -v sha256sum >/dev/null 2>&1 || die "sha256sum not found (coreutils)"
    if command -v curl >/dev/null 2>&1; then DL=curl
    elif command -v wget >/dev/null 2>&1; then DL=wget
    else die "need curl or wget to download the release"; fi
else
    command -v git >/dev/null 2>&1 || die "--from-source needs git"
    command -v cargo >/dev/null 2>&1 || die "--from-source needs cargo (Rust); see https://rustup.rs"
fi

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    command -v sudo >/dev/null 2>&1 || die "not root and sudo not found"
    SUDO=sudo
fi

fetch() { # fetch <url> <dest>
    if [ "$DL" = curl ]; then curl -fsSL --retry 3 -o "$2" "$1"
    else wget -q -O "$2" "$1"; fi
}

# --- plan -----------------------------------------------------------
if [ "$FROM_SOURCE" = 1 ]; then
    REF=${VERSION:+v$VERSION}; REF=${REF:-dev}
    say "Plan: clone $REPO@$REF, build markhor .deb for $ARCH, apt install it"
else
    say "Plan: download markhor ${VERSION:-latest} ($ARCH) from github.com/$REPO releases,"
    say "      verify SHA-256 against the release SHA256SUMS, then apt install it"
fi
if [ "$DRY_RUN" = 1 ]; then
    say "Dry run: nothing downloaded, built, or installed."
    exit 0
fi
if [ "$YES" = 0 ]; then
    printf 'Continue? [y/N] '
    read -r reply </dev/tty 2>/dev/null || reply=""
    case "$reply" in y|Y|yes|YES) ;; *) die "aborted" ;; esac
fi

WORK=$(mktemp -d "${TMPDIR:-/tmp}/markhor-install.XXXXXX")
# Remove only our own verified temp dir, never anything else.
case "$WORK" in
    */markhor-install.*) trap 'rm -rf "$WORK"' EXIT ;;
    *) die "unexpected temp dir: $WORK" ;;
esac

# --- obtain the .deb ------------------------------------------------
if [ "$FROM_SOURCE" = 1 ]; then
    say "Cloning $REPO@$REF"
    git clone --depth 1 --branch "$REF" "https://github.com/$REPO.git" "$WORK/src"
    say "Building .deb for $ARCH (this takes a while)"
    (cd "$WORK/src" && MARKHOR_OUT_DIR="$WORK" sh scripts/package.sh "$ARCH")
    DEB=$(ls "$WORK"/markhor_*_"$ARCH".deb 2>/dev/null | head -n 1)
    [ -n "$DEB" ] && [ -f "$DEB" ] || die "build produced no markhor_*_$ARCH.deb"
else
    if [ -z "$VERSION" ]; then
        say "Resolving latest release"
        fetch "https://api.github.com/repos/$REPO/releases/latest" "$WORK/latest.json"
        VERSION=$(grep -o '"tag_name"[[:space:]]*:[[:space:]]*"v[^"]*"' "$WORK/latest.json" \
                  | head -n 1 | sed 's/.*"v//; s/"$//')
        [ -n "$VERSION" ] || die "could not resolve latest release version"
    fi
    VERSION=${VERSION#v}
    BASE="https://github.com/$REPO/releases/download/v$VERSION"
    DEB_NAME="markhor_${VERSION}_${ARCH}.deb"
    say "Downloading $DEB_NAME (Markhor $VERSION)"
    fetch "$BASE/$DEB_NAME" "$WORK/$DEB_NAME" \
        || die "download failed: $BASE/$DEB_NAME (does v$VERSION ship $ARCH?)"
    fetch "$BASE/SHA256SUMS-$VERSION" "$WORK/SHA256SUMS-$VERSION" \
        || die "download failed: SHA256SUMS-$VERSION"
    say "Verifying SHA-256"
    grep -F " $DEB_NAME" "$WORK/SHA256SUMS-$VERSION" > "$WORK/checksums" \
        || die "$DEB_NAME not listed in SHA256SUMS-$VERSION; refusing to install"
    (cd "$WORK" && sha256sum -c checksums) \
        || die "checksum mismatch for $DEB_NAME; refusing to install"
    DEB="$WORK/$DEB_NAME"
fi

# --- install --------------------------------------------------------
say "Installing $(basename "$DEB") with apt"
if [ "$YES" = 1 ]; then
    $SUDO apt-get install -y "$DEB"
else
    $SUDO apt-get install "$DEB"
fi
say "Done. Log out and pick Markhor in your display manager's session menu."
say "Remove any time with: sudo apt remove markhor"
