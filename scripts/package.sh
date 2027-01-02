#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the markhor .deb by deterministic dpkg-deb staging.
# (Deviation recorded in STATUS.md: cargo-deb is not installed on the
# build machine, so the package is staged by hand; the layout is the
# one cargo-deb would produce.)
#
# Usage: sh scripts/package.sh [amd64|arm64|armhf|i386]
#   No argument = native architecture (the historical behaviour).
#   A foreign architecture cross-compiles against a Debian sysroot
#   (see docs/MULTI-ARCH.md; create one with scripts/make-sysroot.sh).
#   The native architecture also builds against a sysroot when one
#   exists (MARKHOR_SYSROOT set, or ~/workspace/multiarch-sysroots/
#   <arch> present): the 0.1.4/0.1.4.1 amd64 releases are built that way
#   against bookworm, so its required symbols stay at bookworm's
#   level (only markhor-session keeps weak GLIBC_2.39 pidfd refs
#   from Rust std; see docs/MULTI-ARCH.md).
# Environment:
#   MARKHOR_SYSROOT  sysroot dir for cross builds
#                    (default: ~/workspace/multiarch-sysroots/<arch>,
#                     falling back to ./sysroots/<arch>)
#   MARKHOR_OUT_DIR  where the .deb lands (default: repo root)
#   CARGO_TARGET_DIR honoured as usual
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}

# Single version source: repo-root VERSION (0.1.4.1-style small
# steps are not Cargo semver; Cargo.toml keeps the 0.1.4 base).
# markhor_core::version() reads the same file.
VERSION=${MARKHOR_VERSION_OVERRIDE:-$(tr -d ' \t\r\n' < VERSION)}
[ -n "$VERSION" ] || { echo "package.sh: empty VERSION file" >&2; exit 1; }
ARCH=${1:-$(dpkg --print-architecture)}
# Debian arch -> Rust target, GNU triplet (linker + multiarch lib
# dir), and the ELF Machine string readelf must report, so a
# wrong-architecture binary can never be staged silently.
case "$ARCH" in
    amd64) TARGET=x86_64-unknown-linux-gnu;   TRIPLET=x86_64-linux-gnu; GCC=x86_64-linux-gnu-gcc; ELF_MACHINE="Advanced Micro Devices X86-64" ;;
    arm64) TARGET=aarch64-unknown-linux-gnu;  TRIPLET=aarch64-linux-gnu; GCC=aarch64-linux-gnu-gcc; ELF_MACHINE="AArch64" ;;
    armhf) TARGET=armv7-unknown-linux-gnueabihf; TRIPLET=arm-linux-gnueabihf; GCC=arm-linux-gnueabihf-gcc; ELF_MACHINE="ARM" ;;
    i386)  TARGET=i686-unknown-linux-gnu;     TRIPLET=i386-linux-gnu; GCC=i686-linux-gnu-gcc; ELF_MACHINE="Intel 80386" ;;
    *) echo "package.sh: unsupported architecture '$ARCH' (amd64|arm64|armhf|i386)" >&2; exit 2 ;;
esac
OUT="${MARKHOR_OUT_DIR:-.}/markhor_${VERSION}_${ARCH}.deb"
STAGE=$(mktemp -d "${TMPDIR:-/tmp}/markhor-pkg.XXXXXX")
# R30: guard the cleanup like install.sh — only ever remove
# our own verified mktemp dir (never a home/root/empty path).
case "$STAGE" in
    */markhor-pkg.*) trap 'rm -rf "$STAGE"' EXIT ;;
    *) echo "package.sh: unexpected temp dir: $STAGE" >&2; exit 1 ;;
esac
TARGET_DIR=${CARGO_TARGET_DIR:-target}

USE_SYSROOT=1
if [ "${MARKHOR_NO_SYSROOT:-}" = 1 ]; then USE_SYSROOT=0; fi
if [ "$ARCH" = "$(dpkg --print-architecture)" ] && [ -z "${MARKHOR_SYSROOT:-}" ] \
   && [ ! -e "$HOME/workspace/multiarch-sysroots/$ARCH/usr/lib/$TRIPLET/libcairo.so" ]; then
    USE_SYSROOT=0
fi
if [ "${MARKHOR_NO_SYSROOT:-}" = 1 ]; then USE_SYSROOT=0; fi
if [ "$USE_SYSROOT" = 0 ]; then
    cargo build --release
    BIN="$TARGET_DIR/release"
else
    SYSROOT=${MARKHOR_SYSROOT:-}
    if [ -z "$SYSROOT" ]; then
        if [ -d "$HOME/workspace/multiarch-sysroots/$ARCH" ]; then
            SYSROOT="$HOME/workspace/multiarch-sysroots/$ARCH"
        else
            SYSROOT="$(pwd)/sysroots/$ARCH"
        fi
    fi
    if [ ! -e "$SYSROOT/usr/lib/$TRIPLET/libcairo.so" ]; then
        echo "package.sh: no $ARCH sysroot at $SYSROOT" >&2
        echo "  create one: sh scripts/make-sysroot.sh $ARCH $SYSROOT" >&2
        echo "  (needs the $GCC cross compiler + rustup target $TARGET)" >&2
        exit 1
    fi
    command -v "$GCC" >/dev/null || {
        echo "package.sh: $GCC not installed" >&2; exit 1; }
    # Linker wrapper: cross gcc against the Debian sysroot, so the
    # binaries link the target's cairo/pango/glib/PAM and glibc
    # (bookworm sysroot = runs on bookworm and newer).
    # Stable wrapper path (not in the mktemp stage): cargo's
    # fingerprint includes the linker path, so a random stage
    # path would recompile the whole workspace on every package.
    mkdir -p target
    LINKER="$(pwd)/target/markhor-link-$ARCH.sh"
    printf '#!/bin/sh\nexec %s --sysroot=%s "$@"\n' "$GCC" "$SYSROOT" > "$LINKER"
    chmod +x "$LINKER"
    # Cargo wants the linker env var upper-cased with _ for -.
    LINKER_VAR=$(printf '%s' "$TARGET" | tr 'a-z-' 'A-Z_')
    env "CARGO_TARGET_${LINKER_VAR}_LINKER=$LINKER" \
        PKG_CONFIG_ALLOW_CROSS=1 \
        PKG_CONFIG_SYSROOT_DIR="$SYSROOT" \
        PKG_CONFIG_LIBDIR="$SYSROOT/usr/lib/$TRIPLET/pkgconfig:$SYSROOT/usr/share/pkgconfig" \
        cargo build --release --target "$TARGET"
    BIN="$TARGET_DIR/$TARGET/release"
fi
mkdir -p "$STAGE/usr/bin" \
         "$STAGE/usr/share/xsessions" \
         "$STAGE/usr/share/markhor/icons" \
         "$STAGE/usr/share/markhor/wallpapers" \
         "$STAGE/usr/share/icons" \
         "$STAGE/usr/share/doc/markhor" \
         "$STAGE/etc/pam.d" \
         "$STAGE/DEBIAN"

for b in markhor markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher \
         markhor-settings markhor-files markhor-notify markhor-control markhor-lock markhor-saver markhor-widgets \
         markhor-theme markhor-plugin-hello markhor-proof-window markhorctl \
         markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store \
         markhor-calculator markhor-clock markhor-weather markhor-preview markhor-screenshot \
         markhor-contacts markhor-stickies markhor-maps markhor-podcasts markhor-voicememos \
         markhor-fonts markhor-player markhor-polkit-agent markhor-portal \
         markhor-secrets markhor-greeter markhor-clipboard markhor-welcome markhor-terminal markhor-mail \
         markhor-textedit markhor-activity markhor-dictionary markhor-books markhor-grapher markhor-chess markhor-freeboard markhor-photobooth markhor-disks markhor-console markhor-timevault markhor-passwords markhor-wallet markhor-home markhor-shortcuts markhor-voyager; do
    install -m 0755 "$BIN/$b" "$STAGE/usr/bin/$b"
done
# Multi-arch guard: every staged ELF must really be $ARCH.
# R81: markhor-terminal is an own binary in the list above.
if command -v readelf >/dev/null; then
    for f in "$STAGE"/usr/bin/markhor*; do
        machine=$(readelf -h "$f" 2>/dev/null | sed -n 's/.*Machine:[[:space:]]*//p')
        if [ "$machine" != "$ELF_MACHINE" ]; then
            echo "package.sh: $f is '$machine', expected '$ELF_MACHINE' ($ARCH)" >&2
            exit 1
        fi
    done
    echo "ELF_ARCH_OK $ARCH ($ELF_MACHINE)"
fi
# Ecosystem apps (v0.0.8): .desktop entries in the system
# applications dir so Dock/Markpad/Moonlight find them.
mkdir -p "$STAGE/usr/share/applications"
cp assets/applications/*.desktop "$STAGE/usr/share/applications/"
# First-party app icons (v0.0.12 item N4): branded SVGs in the
# freedesktop fallback theme, so every markhor-* Icon= resolves on
# any install even without a mac-style theme present.
mkdir -p "$STAGE/usr/share/icons/hicolor/scalable/apps"
cp assets/icons/hicolor/scalable/apps/*.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/"
install -m 0644 packaging/markhor.desktop "$STAGE/usr/share/xsessions/markhor.desktop"
# Polkit authentication agent (v0.0.230): markhor-session starts and
# supervises it explicitly (lxpolkit fallback on registration
# failure); the autostart entry covers session managers that
# are not markhor-session and is filtered out of markhor-session's own
# autostart pass so the agent never double-registers.
mkdir -p "$STAGE/etc/xdg/autostart"
install -m 0644 packaging/markhor-polkit-agent.desktop "$STAGE/etc/xdg/autostart/markhor-polkit-agent.desktop"
install -m 0644 packaging/markhor.pam "$STAGE/etc/pam.d/markhor"
cp -r assets/glyphs "$STAGE/usr/share/markhor/glyphs"
mkdir -p "$STAGE/usr/share/markhor/themes"
cp assets/themes/*.toml "$STAGE/usr/share/markhor/themes/"
install -m 0644 assets/icon-remap.json "$STAGE/usr/share/markhor/icon-remap.json"
mkdir -p "$STAGE/usr/share/markhor/sounds"
install -m 0644 assets/sounds/*.wav "$STAGE/usr/share/markhor/sounds/"
# Mac-styled terminal (v0.0.10): profiles, shell styling, launcher.
mkdir -p "$STAGE/usr/share/markhor/terminal" "$STAGE/usr/share/markhor/shell"
install -m 0644 assets/terminal/pro.terminalrc assets/terminal/basic.terminalrc assets/terminal/markhor.tmux.conf "$STAGE/usr/share/markhor/terminal/"
install -m 0644 assets/shell/markhor.bashrc assets/shell/.zshrc "$STAGE/usr/share/markhor/shell/"
cp -r assets/icons/WhiteSur "$STAGE/usr/share/markhor/icons/WhiteSur"
cp -r assets/icons/MacTahoe "$STAGE/usr/share/markhor/icons/MacTahoe"
# Original Markhor-drawn brand tiles (v0.0.37): resolver searches
# markhor-extra after both vendored themes.
cp -r assets/icons/markhor-extra "$STAGE/usr/share/markhor/icons/markhor-extra"
cp -r assets/cursors/WhiteSur "$STAGE/usr/share/icons/WhiteSur"
# v0.0.233 (audit E2.3): icon packs must resolve for
# GTK apps too — Net/IconThemeName=WhiteSur (or the
# selected MacTahoe) previously pointed at themes that
# only existed under /usr/share/markhor/icons, which GTK
# lookup never searches. Link the flat packs into the
# standard layout (scalable/apps) with a real
# index.theme; WhiteSur keeps its cursors/ alongside.
for pack in WhiteSur MacTahoe; do
    mkdir -p "$STAGE/usr/share/icons/$pack/scalable"
    ln -s "../../../markhor/icons/$pack" \
        "$STAGE/usr/share/icons/$pack/scalable/apps"
    cat > "$STAGE/usr/share/icons/$pack/index.theme" <<EOF2
[Icon Theme]
Name=$pack
Comment=macOS-style icons (Markhor)
Inherits=hicolor
Directories=scalable/apps

[scalable/apps]
Size=48
MinSize=8
MaxSize=512
Type=Scalable
Context=Applications
EOF2
done
# v0.0.233 (audit E2.2): xdg-desktop-portal backend —
# .portal descriptor, portals.conf preference for the
# Markhor desktop, D-Bus activation service. The
# frontend itself is Recommends below.
mkdir -p "$STAGE/usr/share/xdg-desktop-portal/portals" \
         "$STAGE/usr/share/dbus-1/services"
install -m 0644 packaging/markhor.portal \
    "$STAGE/usr/share/xdg-desktop-portal/portals/markhor.portal"
install -m 0644 packaging/markhor-portals.conf \
    "$STAGE/usr/share/xdg-desktop-portal/markhor-portals.conf"
install -m 0644 packaging/org.freedesktop.impl.portal.desktop.markhor.service \
    "$STAGE/usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.markhor.service"
# All bundled wallpapers (Aurora pair + the 0.1.3 logo set from
# tools/make_logo_wallpapers.py).  The gallery auto-discovers this
# directory (markhor_theme::wallpaper::wallpaper_files), so a glob
# keeps packaging and the gallery from ever drifting apart.
install -m 0644 assets/wallpapers/*.png "$STAGE/usr/share/markhor/wallpapers/"
mkdir -p "$STAGE/usr/share/markhor/logo"
cp assets/logo/*.svg assets/logo/*.png "$STAGE/usr/share/markhor/logo/"
# v0.0.249 opt-in LightDM/xrdp login styling (never auto-applied).
mkdir -p "$STAGE/usr/share/markhor/greeter"
cp packaging/greeter/* "$STAGE/usr/share/markhor/greeter/"
# Own LightDM greeter (opt-in): xgreeters entry so LightDM
# can select it, but greeter-session is never changed by
# the package — the admin copies the snippet in
# /usr/share/markhor/greeter (see its README). The greeter
# dlopens liblightdm-gobject-1, so no hard Depends.
mkdir -p "$STAGE/usr/share/xgreeters"
install -m 0644 packaging/markhor-greeter.desktop \
    "$STAGE/usr/share/xgreeters/markhor-greeter.desktop"
# Own Secret Service: markhor-session starts
# markhor-secrets. No /usr/share/dbus-1/services file:
# gnome-keyring owns org.freedesktop.secrets.service
# there (dpkg file conflict); the opt-in user-level
# activation override ships as a snippet instead.
mkdir -p "$STAGE/usr/share/markhor/secrets"
cp packaging/secrets/* "$STAGE/usr/share/markhor/secrets/"
cp -r assets/licences "$STAGE/usr/share/doc/markhor/licences"
install -m 0644 LICENSE "$STAGE/usr/share/doc/markhor/copyright"
install -m 0644 README.md "$STAGE/usr/share/doc/markhor/README.md"
install -m 0644 THIRD_PARTY.md "$STAGE/usr/share/doc/markhor/THIRD_PARTY.md"
install -m 0644 docs/USER-GUIDE.md "$STAGE/usr/share/doc/markhor/USER-GUIDE.md"
install -m 0644 docs/MULTI-ARCH.md "$STAGE/usr/share/doc/markhor/MULTI-ARCH.md"
install -m 0644 docs/CUSTOMISATION.md "$STAGE/usr/share/doc/markhor/CUSTOMISATION.md"
install -m 0644 CONTRIBUTING.md "$STAGE/usr/share/doc/markhor/CONTRIBUTING.md"

# 2026-12-20 audit S11-006 + settings batch: Depends are
# the commands Markhor code spawns on core paths (xclip
# screenshot copy, notify-send test notification, xinput/
# setxkbmap input settings, curl weather/store, gio,
# fc-list fonts, xfce4-terminal+xfconf the Terminal app).
# Recommends are service-bound (udisks2 disks, nmcli,
# bluetoothctl, pactl, lp/lpstat, playerctl, archives):
# absent, those pages say so honestly instead of breaking.
cat > "$STAGE/DEBIAN/control" <<EOF
Package: markhor
Version: $VERSION
Section: x11
Priority: optional
Architecture: $ARCH
Maintainer: NXTSDEV
Provides: nxdesk
Replaces: nxdesk
Conflicts: nxdesk
Depends: fonts-inter, libpam0g, x11-xserver-utils, x11-xkb-utils, xinput, xclip, libnotify-bin, curl, xdg-utils, libglib2.0-bin, fontconfig, xfce4-terminal, xfconf, librsvg2-bin, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libwebkit2gtk-4.1-0, libgtk-3-0, rsync, libgobject-2.0-0 | libglib2.0-0 | libglib2.0-0t64
Recommends: xdg-desktop-portal, udisks2, network-manager, bluez, pulseaudio-utils, alsa-utils, playerctl, cups-client, zip, unzip, file, power-profiles-daemon, tmux, mousepad, ristretto, ffmpeg, mpv, poppler-utils, imagemagick, qt5-gtk-platformtheme, qt6-gtk-platformtheme, polkitd, lxpolkit | mate-polkit | polkit-kde-agent-1
Description: Markhor — macOS-inspired desktop environment for Linux (X11)
 A framing window manager with an integrated compositor, menu-bar
 panel, Dock, Markpad, Moonlight, Mission Deck with Places,
 Notice Center, Control Hub, the Minder file manager and a PAM
 lock screen. Visual values are theme tokens (TOML, live-reloaded);
 icons and cursors are the open-source WhiteSur sets (GPL-3.0) and
 the user-interface font is Inter (OFL, via fonts-inter).
EOF

# R30: /etc files are conffiles — without this, an upgrade
# silently overwrites admin edits to the PAM service and
# the polkit autostart entry, and remove deletes them
# instead of leaving them for purge (Debian policy 10.7).
# There are deliberately NO maintainer scripts: install
# must not touch the existing desktop (Xfce) at all.
cat > "$STAGE/DEBIAN/conffiles" <<'EOF3'
/etc/pam.d/markhor
/etc/xdg/autostart/markhor-polkit-agent.desktop
EOF3
for script in preinst postinst prerm postrm; do
    [ ! -e "$STAGE/DEBIAN/$script" ] || {
        echo "package.sh: maintainer script $script staged — refusing" >&2
        exit 1
    }
done

# Normalise permissions: the build VM's umask (0007) would otherwise
# ship 770 directories that non-root users cannot read.
# 00755, not 0755: staging under a setgid directory (e.g. a
# workspace TMPDIR) inherits the setgid bit, plain 0755 does not
# clear it, and dpkg-deb rejects a 2755 control directory.
find "$STAGE" -type d -exec chmod 00755 {} +
find "$STAGE/usr/share" "$STAGE/etc" -type f -exec chmod 0644 {} +
chmod 0755 "$STAGE/usr/bin"/*
dpkg-deb --build --root-owner-group "$STAGE" "$OUT"
echo "PACKAGE_OK $OUT"
dpkg-deb --info "$OUT" | sed -n '1,12p'
