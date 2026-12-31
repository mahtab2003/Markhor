#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# r100fix1-apps-proof.sh <outdir> [theme]
# Screenshots: Mail 3-pane, TextEdit, Activity, Contacts editor,
# Calendar/Reminders/Clock pickers, Minder views, Player open
# panel + aspect menu, panel dropdowns, indicator window hidden,
# SNI item in panel, fullscreen below panel. Demo Alex.
set -e
cd "$(dirname "$0")/.."
OUT="${1:?usage: r100fix1-apps-proof.sh <outdir> [theme]}"
THEME="${2:-light}"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PWD/target/debug/examples:$PATH"
mkdir -p "$OUT"
. scripts/proof-common.sh
RUN="$PWD/target/r100fix1-run-$RUN_ID"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.local/share/applications" \
    "$RUN/home/.local/share/markhor/mail" "$RUN/home/Documents" \
    "$RUN/home/Videos" "$RUN/home/Pictures" "$RUN/home/Music" \
    "$RUN/home/Downloads" "$RUN/home/Desktop" "$RUN/run"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$RUN/home/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$RUN/home/.config/markhor/wm.toml"
printf 'mode = "%s"\n' "$THEME" > "$RUN/home/.config/markhor/theme.toml"
# Mail fixtures
cat > "$RUN/home/.local/share/markhor/mail/msg1.eml" <<'EOF'
From: Sara Khan <sara@example.com>
To: alex@markhor-demo
Subject: Project update for Friday
Date: Thu, 31 Dec 2026 10:15:00 +0500

Hi Alex,

The new build is ready for review. Screenshots and the change
list are attached in the shared folder.

Thanks,
Sara
EOF
cat > "$RUN/home/.local/share/markhor/mail/msg2.eml" <<'EOF'
From: Build Bot <bot@example.com>
To: alex@markhor-demo
Subject: Nightly build finished
Date: Thu, 31 Dec 2026 09:02:00 +0500

All 901 tests passed. Package is in your_files.
EOF
cat > "$RUN/home/.local/share/markhor/mail/draft-1.eml" <<'EOF'
From: alex@markhor-demo
To: team@example.com
Subject: Draft: release notes
Date: Wed, 30 Dec 2026 18:40:00 +0500

Draft body here.
EOF
# Minder + media fixtures
python3 - "$RUN/home" <<'PYEOF'
import os, sys
home = sys.argv[1]
docs = os.path.join(home, "Documents")
for name in ["Report.pdf", "Notes.txt", "Budget.xlsx", "Slides.pptx",
             "Archive.zip", "Photo.png", "Letter.docx", "Data.csv"]:
    open(os.path.join(docs, name), "wb").write(b"fixture " * 200)
os.makedirs(os.path.join(docs, "Projects"), exist_ok=True)
open(os.path.join(home, "notes.txt"), "w").write(
    "Markhor fix list\n\n1. Icons even\n2. Settings grouped\n"
    "3. Player aspect\n4. Panel clicks\n\nThe quick brown fox.\n" * 3)
PYEOF
# Media: one real video + many copies + images (hang proof)
if command -v ffmpeg >/dev/null; then
    ffmpeg -v error -f lavfi -i testsrc=duration=6:size=640x360:rate=15 \
        -f lavfi -i sine=frequency=440:duration=6 -shortest \
        -c:v libx264 -pix_fmt yuv420p -c:a aac \
        "$RUN/home/Videos/clip.mp4" 2>/dev/null || true
    i=1; while [ $i -le 120 ]; do
        cp "$RUN/home/Videos/clip.mp4" "$RUN/home/Videos/clip-$i.mp4" 2>/dev/null || break
        i=$((i + 1))
    done
fi
python3 - "$RUN/home/Pictures" <<'PYEOF'
import os, sys
from PIL import Image
for i in range(40):
    Image.new("RGB", (800, 600), (i * 5 % 255, 90, 160)).save(
        os.path.join(sys.argv[1], f"photo-{i}.jpg"))
PYEOF
export HOME="$RUN/home" XDG_RUNTIME_DIR="$RUN/run"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISP" -screen 0 1920x1080x24 >/dev/null 2>&1 & XV=$!
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    kill "$XV" 2>/dev/null || true
    rm -f "/tmp/.X${DISP#:}-lock"
    rm -rf "$LOCKDIR"
    echo "RUN_DIR $RUN"
}
trap cleanup EXIT
export DISPLAY="$DISP"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS; PIDS="$PIDS $DBUS_PID"
markhor-session >"$RUN/session.log" 2>&1 & PIDS="$PIDS $!"
_i=0
while [ $_i -lt 60 ]; do
    grep -q SESSION_STARTED "$RUN/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q SESSION_STARTED "$RUN/session.log" || { echo "PROOF_FAIL session"; cat "$RUN/session.log"; exit 1; }
sleep 2
shot() { sh scripts/ov-capture.sh "$OUT/$1-$THEME.png" 1920 1080 || echo "PROOF_WARN shot $1"; }
app() { # name cmd...
    _n="$1"; shift
    "$@" >"$RUN/$_n.log" 2>&1 & _p=$!
    sleep 2.5
    shot "$_n"
    grep -hE "READY|_OPEN|PICKER|ASPECT|PLAY|MAIL_" "$RUN/$_n.log" | head -4 || true
    kill "$_p" 2>/dev/null || true; sleep 0.4; kill -9 "$_p" 2>/dev/null || true
}
shot desktop
app mail markhor-mail
app textedit markhor-textedit "$HOME/notes.txt"
app activity markhor-activity
app contacts markhor-contacts
app calendar markhor-calendar
app reminders markhor-reminders
app clock markhor-clock
app files markhor-files "$HOME/Documents"
app player markhor-player "$HOME/Videos/clip.mp4"
# Panel dropdowns: click status items right side + clock.
# Coordinates found from desktop shot geometry (1920x1080).
for spec in "cc 1690" "spotlight 1745" "clock 1840" "applemenu 24"; do
    set -- $spec
    keyburst "click:$2,14" >/dev/null 2>&1 || true
    sleep 1.2
    shot "panel-$1"
    keyburst Escape >/dev/null 2>&1 || true
    sleep 0.5
done
grep -h "PANEL_ACTION\|open-target" "$RUN/session.log" | tail -10 || true

# Interactive: Contacts new-contact editor + birthday picker
markhor-contacts >"$RUN/contacts2.log" 2>&1 & _p=$!
sleep 2; keyburst "click:165,640" >/dev/null 2>&1 || true; sleep 0.6; keyburst "click:165,640" >/dev/null 2>&1 || true; sleep 1
shot contacts-editor
grep -hE "CONTACTS_" "$RUN/contacts2.log" | head -3 || true
kill $_p 2>/dev/null || true; sleep 0.4; kill -9 $_p 2>/dev/null || true
# Player: open panel (Ctrl+O) over many-file Videos, then fullscreen
markhor-player "$HOME/Videos/clip.mp4" >"$RUN/player2.log" 2>&1 & _p=$!
sleep 2.5; keyburst "click:565,85" >/dev/null 2>&1 || true; sleep 2
shot player-open-panel
keyburst Escape >/dev/null 2>&1 || true; sleep 0.5
keyburst "click:700,400" f >/dev/null 2>&1 || true; sleep 1.5
shot player-fullscreen
grep -hE "PLAYER_|FULLSCREEN" "$RUN/player2.log" "$RUN/session.log" | tail -6 || true
kill $_p 2>/dev/null || true; sleep 0.4; kill -9 $_p 2>/dev/null || true
# Indicator window (ibus class) must hide, no Dock tile
python3 - <<'PYEOF' >"$RUN/indicator.log" 2>&1 &
import ctypes, time
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
dpy = X.XOpenDisplay(None)
root = X.XDefaultRootWindow(ctypes.c_void_p(dpy))
win = X.XCreateSimpleWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(root),
    100, 100, 220, 60, 0, 0, 0xFF0000)
class Hint(ctypes.Structure):
    _fields_ = [("res_name", ctypes.c_char_p), ("res_class", ctypes.c_char_p)]
hint = Hint(b"ibus-ui-gtk3", b"Ibus-ui-gtk3")
X.XSetClassHint(ctypes.c_void_p(dpy), ctypes.c_ulong(win), ctypes.byref(hint))
X.XStoreName(ctypes.c_void_p(dpy), ctypes.c_ulong(win), b"IBus Panel")
X.XMapWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(win))
X.XFlush(ctypes.c_void_p(dpy))
print("INDICATOR_MAPPED", flush=True)
time.sleep(30)
PYEOF
PIDS="$PIDS $!"
sleep 2
shot indicator-hidden
grep -h "INDICATOR" "$RUN/session.log" | tail -3 || true
# Fake SNI item via Gio
python3 - <<'PYEOF' >"$RUN/sni.log" 2>&1 &
from gi.repository import Gio, GLib
xml = """
<node><interface name="org.kde.StatusNotifierItem">
<property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/>
<property name="IconName" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
</interface></node>"""
info = Gio.DBusNodeInfo.new_for_xml(xml)
def call(conn, sender, path, iface, method, params, inv):
    print("SNI_CALL", method, flush=True)
    inv.return_value(None)
def get(conn, sender, path, iface, prop):
    return GLib.Variant("s", {"Id":"kdeconnect","Title":"KDE Connect",
        "IconName":"kdeconnect","Status":"Active"}[prop])
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
bus.register_object("/StatusNotifierItem", info.interfaces[0], call, get, None)
def acquired(conn, name):
    watcher = Gio.DBusProxy.new_sync(bus, Gio.DBusProxyFlags.NONE, None,
        "org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher", None)
    watcher.call_sync("RegisterStatusNotifierItem",
        GLib.Variant("(s)", ("org.kde.StatusNotifierItem-4242-1",)),
        Gio.DBusCallFlags.NONE, -1, None)
    print("SNI_REGISTERED", flush=True)
name = Gio.bus_own_name_on_connection(bus, "org.kde.StatusNotifierItem-4242-1",
    Gio.BusNameOwnerFlags.NONE, acquired, None)
GLib.MainLoop().run()
PYEOF
PIDS="$PIDS $!"
sleep 3
shot sni-panel
grep -h "PANEL_SNI" "$RUN/session.log" | tail -3 || true
cat "$RUN/sni.log" || true
echo "R100FIX1_APPS_PROOF_OK $OUT theme=$THEME"
