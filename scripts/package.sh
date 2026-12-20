#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the markhor .deb by deterministic dpkg-deb staging.
# (Deviation recorded in STATUS.md: cargo-deb is not installed on the
# build machine, so the package is staged by hand; the layout is the
# one cargo-deb would produce.)
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}

VERSION=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')
# 0.1 scheme: Cargo 0.1.0 -> package 0.1 (0.1.1 unchanged)
VERSION=${VERSION%.0}
ARCH=$(dpkg --print-architecture)
OUT="markhor_${VERSION}_${ARCH}.deb"
STAGE=$(mktemp -d "${TMPDIR:-/tmp}/markhor-pkg.XXXXXX")
trap 'rm -rf "$STAGE"' EXIT

cargo build --release
BIN=target/release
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
         markhor-fonts markhor-player markhor-polkit-agent markhor-portal; do
    install -m 0755 "$BIN/$b" "$STAGE/usr/bin/$b"
done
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
# Mac-styled terminal (v0.0.10): profiles, shell styling, launcher.
mkdir -p "$STAGE/usr/share/markhor/terminal" "$STAGE/usr/share/markhor/shell"
install -m 0644 assets/terminal/pro.terminalrc assets/terminal/basic.terminalrc assets/terminal/markhor.tmux.conf "$STAGE/usr/share/markhor/terminal/"
install -m 0644 assets/shell/markhor.bashrc assets/shell/.zshrc "$STAGE/usr/share/markhor/shell/"
install -m 0755 assets/terminal/markhor-terminal "$STAGE/usr/bin/markhor-terminal"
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
cp -r assets/licences "$STAGE/usr/share/doc/markhor/licences"
install -m 0644 LICENSE "$STAGE/usr/share/doc/markhor/copyright"
install -m 0644 README.md "$STAGE/usr/share/doc/markhor/README.md"
install -m 0644 THIRD_PARTY.md "$STAGE/usr/share/doc/markhor/THIRD_PARTY.md"
install -m 0644 docs/USER-GUIDE.md "$STAGE/usr/share/doc/markhor/USER-GUIDE.md"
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
Depends: fonts-inter, libpam0g, x11-xserver-utils, x11-xkb-utils, xinput, xclip, libnotify-bin, curl, xdg-utils, libglib2.0-bin, fontconfig, xfce4-terminal, xfconf, librsvg2-bin, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libgobject-2.0-0 | libglib2.0-0 | libglib2.0-0t64
Recommends: xdg-desktop-portal, udisks2, network-manager, bluez, pulseaudio-utils, alsa-utils, playerctl, cups-client, zip, unzip, file, power-profiles-daemon, tmux, mousepad, ristretto, ffmpeg, mpv, poppler-utils, imagemagick, qt5-gtk-platformtheme, qt6-gtk-platformtheme, polkitd, lxpolkit | mate-polkit | polkit-kde-agent-1
Description: Markhor — macOS-inspired desktop environment for Linux (X11)
 A framing window manager with an integrated compositor, menu-bar
 panel, Dock, Markpad, Moonlight, Mission Deck with Places,
 Notice Center, Control Hub, the Minder file manager and a PAM
 lock screen. Visual values are theme tokens (TOML, live-reloaded);
 icons and cursors are the open-source WhiteSur sets (GPL-3.0) and
 the user-interface font is Inter (OFL, via fonts-inter).
EOF

# Normalise permissions: the build VM's umask (0007) would otherwise
# ship 770 directories that non-root users cannot read.
find "$STAGE" -type d -exec chmod 0755 {} +
find "$STAGE/usr/share" "$STAGE/etc" -type f -exec chmod 0644 {} +
chmod 0755 "$STAGE/usr/bin"/*
dpkg-deb --build --root-owner-group "$STAGE" "$OUT"
echo "PACKAGE_OK $OUT"
dpkg-deb --info "$OUT" | sed -n '1,12p'
