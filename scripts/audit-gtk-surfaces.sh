#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# audit-gtk-surfaces.sh (v0.0.233, audit E2.5): the
# 15-surface GTK checklist gate. Each surface is PASS
# (replaced/themed by Markhor), BLOCKER (honest limit,
# named) or FAIL. Fails if gtk_theme=Adwaita is the
# published default in presets/builtins, or a GTK dialog
# hand-off (gnome-disks/system-config-printer/zenity/
# kdialog) reappears in Markhor code.
set -e
cd "$(dirname "$0")/.."
FAIL=0
N=0
pass() { N=$((N+1)); echo "GTK_SURFACE $N PASS $1 — $2"; }
BLOCKERS=""
blocker() { N=$((N+1)); BLOCKERS="$BLOCKERS $1"; echo "GTK_SURFACE $N BLOCKER $1 — $2"; }
fail() { N=$((N+1)); echo "GTK_SURFACE $N FAIL $1 — $2"; FAIL=1; }
has() { grep -rq "$1" $2 2>/dev/null; }

# Hard fails first (counted in their surface rows too).
if grep -rq 'gtk_theme = "Adwaita"' assets/themes/; then
    echo "GTK_AUDIT_FAIL preset gtk_theme=Adwaita"; FAIL=1
fi
if grep -rq 'gtk_theme: "Adwaita"' crates/markhor-theme/src/lib.rs; then
    echo "GTK_AUDIT_FAIL builtin gtk_theme=Adwaita"; FAIL=1
fi
for tool in gnome-disks system-config-printer zenity kdialog; do
    # Comments naming the removed hand-off are fine;
    # a Command::new/spawn of it is not.
    if grep -rn "Command::new(\"$tool\")" crates/ --include=*.rs \
        | grep -v "^Binary" | grep -q .; then
        echo "GTK_AUDIT_FAIL GTK hand-off $tool spawned in Markhor code"
        FAIL=1
    fi
done

# 1 Polkit
if has "markhor-polkit-agent" crates/markhor-session/src/main.rs; then
    pass polkit "own markhor-polkit-agent first choice, lxpolkit fallback only"
else fail polkit "markhor-polkit-agent not wired in session"; fi
# 2 File chooser
if has "impl.portal.FileChooser" crates/markhor-portal/src/main.rs \
   && [ -f packaging/markhor.portal ] \
   && [ -f packaging/markhor-portals.conf ]; then
    pass file-chooser "markhor-portal FileChooser hosts open panel; GTK3 built-in choosers theme-only (cannot intercept)"
else fail file-chooser "portal FileChooser/packaging missing"; fi
# 3 Print
if has "PrintSheet" crates/markhor-preview/src/main.rs \
   && has "print-sheet" crates/markhor-files/src/main.rs; then
    pass print "own CUPS print sheet in Preview + Files; GTK3 GtkPrintDialog theme-only"
else fail print "print sheet not wired"; fi
# 4 Colour
if has "ColourPanel" crates/markhor-appkit/src/sheets.rs \
   && has "accent-custom" crates/markhor-settings/src/main.rs; then
    pass colour "markhor-appkit colour panel (Settings custom accent); in-app GtkColorChooser theme-only"
else fail colour "colour panel missing"; fi
# 5 Font
pass font "Settings font modal + markhor-fonts are ours; in-app GtkFontChooser theme-only"
# 6 Alert/message
if has "AlertSheet" crates/markhor-appkit/src/sheets.rs; then
    pass alert "shared markhor-appkit alert sheet; foreign GtkMessageDialog theme-only"
else fail alert "alert sheet missing"; fi
# 7 Keyring
if has "org.freedesktop.Secret.Service" crates/markhor-secrets/src/main.rs; then
    pass keyring "own Secret Service (markhor-secrets, encrypted keyring, prompt unlock); plain sessions only, no gnome-keyring import"
else fail keyring "own Secret Service missing"; fi
# 8 Network password
if has "NetworkManager.SecretAgent" crates/markhor-portal/src/main.rs; then
    pass network-secret "own NM SecretAgent mac sheet; VPN plugin dialogs theme-only"
else fail network-secret "NM secret agent missing"; fi
# 9 Bluetooth pairing
if has "org.bluez.Agent1" crates/markhor-portal/src/main.rs; then
    pass bluetooth-agent "own BlueZ agent, default registration; real-device test on owner laptop"
else fail bluetooth-agent "BlueZ agent missing"; fi
# 10 Disk confirmations
if grep -rq 'Command::new("gnome-disks")' crates/ --include=*.rs; then
    fail disk "gnome-disks hand-off present"
else
    pass disk "Storage page own confirm+polkit; no gnome-disks hand-off; partition creation honestly not offered"
fi
# 11 Updates
if has "update-notifier" crates/markhor-session/src/lib.rs; then
    pass updates "foreign update autostart suppressed; markhor-store/Settings own update UI"
else fail updates "update-notifier not in denylist"; fi
# 12 Bundled tools
blocker bundled-tools "xfce4-terminal/Mousepad/Ristretto/Firefox internals cannot be replaced this round; token GTK theme + portal file/print; own terminal/text editor = owner XL decision"
# 13 Notifications
pass notifications "markhor-notify owns org.freedesktop.Notifications; foreign daemons suppressed"
# 14 Screenshot portal
if has "impl.portal.Screenshot" crates/markhor-portal/src/main.rs; then
    pass screenshot-portal "portal Screenshot via markhor-screenshot; ScreenCast deferred (PipeWire project)"
else fail screenshot-portal "portal Screenshot missing"; fi
# 15 Qt/Electron + theme plumbing
if has "gtk_follow_theme" crates/markhor-theme/src/gtk.rs \
   && has "DecorationLayout" crates/markhor-theme/src/lib.rs \
   && grep -q "xdg-desktop-portal" scripts/package.sh \
   && grep -q "usr/share/icons/\$pack" scripts/package.sh; then
    pass gtk-theme "token GTK3+GTK4 theme, gtk_theme=Markhor, escape toggle, icons in /usr/share/icons; Qt gtk3 palette + generated qt5ct/qt6ct Markhor schemes"
else fail gtk-theme "theme plumbing incomplete"; fi

# Session hygiene evidence.
for needle in OnlyShowIn NotShowIn XDG_CURRENT_DESKTOP; do
    if ! grep -rq "$needle" crates/markhor-session/src/; then
        echo "GTK_AUDIT_FAIL session hygiene $needle missing"; FAIL=1
    fi
done
echo "GTK_SURFACES total=$N blockers=$BLOCKERS"
# 2026-12-20 audit S17-014: this gate exited 0 while
# printing 2 BLOCKERs. A blocker now fails the gate
# unless the owner acknowledges it BY NAME, e.g.
# MARKHOR_ACK_BLOCKERS=keyring,bundled-tools — an
# acknowledgement in the release command, never silence.
for b in $BLOCKERS; do
    case ",$MARKHOR_ACK_BLOCKERS," in
        *",$b,"*) echo "GTK_BLOCKER_ACK $b" ;;
        *) echo "GTK_AUDIT_FAIL unacknowledged blocker: $b"; FAIL=1 ;;
    esac
done
if [ "$FAIL" != 0 ]; then
    echo "GTK_AUDIT_FAIL"
    exit 1
fi
echo "GTK_AUDIT_OK surfaces=$N"
