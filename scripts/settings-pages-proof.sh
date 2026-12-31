#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# settings-pages-proof.sh <outdir> [theme]
# r100fix1: Settings pages at default (920x640), wide (1600x950,
# maximised-class) and narrow (760x620) window sizes, demo Alex,
# plus a desktop shot whose Dock carries foreign-app icon proxies
# (pack google-chrome + a full-bleed absolute-path PNG like
# Chrome's product logo). PROOF_SLOW=1 puts fake nmcli/
# bluetoothctl first in PATH (power reads instant, list reads
# sleep 4 s) and captures Wi-Fi/Bluetooth 1.2 s after launch —
# time-to-controls evidence for the Reading… fix.
set -e
cd "$(dirname "$0")/.."
OUT="${1:?usage: settings-pages-proof.sh <outdir> [theme]}"
THEME="${2:-light}"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
mkdir -p "$OUT"
. scripts/proof-common.sh
RUN="$PWD/target/settings-pages-run-$RUN_ID"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.local/share/applications" \
    "$RUN/run" "$RUN/bin"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$RUN/home/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$RUN/home/.config/markhor/wm.toml"
printf 'mode = "%s"\n' "$THEME" > "$RUN/home/.config/markhor/theme.toml"
# Foreign-app Dock proxies: pack-resolved Chrome, and a
# full-bleed circle PNG via absolute Icon= path (Chrome's
# /opt/google/chrome/product_logo_256.png shape).
python3 - "$RUN/fullbleed.png" <<'PYEOF'
import sys
from PIL import Image, ImageDraw
im = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.ellipse([2, 2, 253, 253], fill=(66, 133, 244, 255))
d.ellipse([88, 88, 167, 167], fill=(255, 255, 255, 255))
d.ellipse([104, 104, 151, 151], fill=(66, 133, 244, 255))
im.save(sys.argv[1])
PYEOF
cat > "$RUN/home/.local/share/applications/google-chrome.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Google Chrome
Exec=/bin/true
Icon=google-chrome
Categories=Network;WebBrowser;
EOF
cat > "$RUN/home/.local/share/applications/fullbleed-proxy.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Fullbleed Proxy
Exec=/bin/true
Icon=$RUN/fullbleed.png
Categories=Network;WebBrowser;
EOF
printf 'pinned = ["files", "launchpad", "google-chrome", "fullbleed-proxy", "terminal", "settings"]\n' \
    > "$RUN/home/.config/markhor/dock.toml"
if [ -n "$PROOF_SLOW" ]; then
    cat > "$RUN/bin/nmcli" <<'EOF'
#!/bin/sh
case "$*" in
  *"radio wifi") echo enabled ;;
  *"device wifi list") sleep 4; printf 'yes:HomeNet:82:WPA2\nno:Cafe:40:WPA2\n' ;;
  *"connection show"*) sleep 2; printf 'HomeNet:uuid-1:802-11-wireless:wlan0:yes\n' ;;
  *) echo "" ;;
esac
EOF
    cat > "$RUN/bin/bluetoothctl" <<'EOF'
#!/bin/sh
case "$1" in
  show) printf 'Controller 00:11:22:33:44:55 (public)\n\tName: markhor-demo\n\tPowered: yes\n\tDiscoverable: no\n\tPairable: yes\n' ;;
  devices) sleep 4; echo "Device AA:BB:CC:DD:EE:FF Headphones" ;;
  info) printf '\tConnected: no\n\tPaired: yes\n\tTrusted: yes\n\tIcon: audio-headphones\n' ;;
  *) echo "" ;;
esac
EOF
    chmod +x "$RUN/bin/nmcli" "$RUN/bin/bluetoothctl"
    export PATH="$RUN/bin:$PATH"
fi
export HOME="$RUN/home" XDG_RUNTIME_DIR="$RUN/run"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISP" -screen 0 1920x1080x24 >/dev/null 2>&1 & XV=$!
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    kill "$XV" 2>/dev/null || true
    rm -f "/tmp/.X${DISP#:}-lock"
    rm -rf "$LOCKDIR" "$RUN"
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
shot() { sh scripts/ov-capture.sh "$1" 1920 1080 || echo "PROOF_WARN shot $1"; }
# Resize the Settings window (title match) via libX11.
resize_win() {
    python3 - "$1" "$2" <<'PYEOF'
import ctypes, sys, time
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
dpy = X.XOpenDisplay(None)
root = X.XDefaultRootWindow(ctypes.c_void_p(dpy))
def children(win):
    r, p = ctypes.c_ulong(), ctypes.c_ulong()
    kids, n = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    if not X.XQueryTree(ctypes.c_void_p(dpy), ctypes.c_ulong(win),
            ctypes.byref(r), ctypes.byref(p), ctypes.byref(kids), ctypes.byref(n)):
        return []
    out = [kids[i] for i in range(n.value)]
    if n.value: X.XFree(kids)
    return out
def name(win):
    s = ctypes.c_char_p()
    if X.XFetchName(ctypes.c_void_p(dpy), ctypes.c_ulong(win), ctypes.byref(s)) and s.value:
        v = s.value.decode(errors="replace"); X.XFree(s); return v
    return ""
target = None
stack = [root]
while stack:
    w = stack.pop()
    if "Settings" in name(w):
        target = w
    stack.extend(children(w))
if target:
    X.XMoveResizeWindow(ctypes.c_void_p(dpy), ctypes.c_ulong(target),
        60, 40, int(sys.argv[1]), int(sys.argv[2]))
    X.XFlush(ctypes.c_void_p(dpy))
    print(f"RESIZED {sys.argv[1]}x{sys.argv[2]}")
else:
    print("RESIZE_FAIL no Settings window")
time.sleep(0.8)
PYEOF
}
shot "$OUT/desktop-dock-$THEME.png"
PAGES="${PROOF_PAGES:-appearance wallpaper desktop-dock general wifi bluetooth sound displays screen-saver}"
for page in $PAGES; do
    markhor-settings --page "$page" >"$RUN/settings-$page.log" 2>&1 & AP=$!
    if [ -n "$PROOF_SLOW" ]; then sleep 1.2; else sleep 2.2; fi
    shot "$OUT/$page-default-$THEME.png"
    if [ -z "$PROOF_SLOW" ]; then
        resize_win 1600 950
        shot "$OUT/$page-wide-$THEME.png"
        resize_win 760 620
        shot "$OUT/$page-narrow-$THEME.png"
    fi
    grep -hE "SETTINGS_HOST_SNAP|SETTINGS_SNAP_TIMING" "$RUN/settings-$page.log" | tail -2 || true
    kill "$AP" 2>/dev/null || true; sleep 0.4; kill -9 "$AP" 2>/dev/null || true
done
echo "SETTINGS_PAGES_PROOF_OK $OUT theme=$THEME slow=${PROOF_SLOW:-0}"
