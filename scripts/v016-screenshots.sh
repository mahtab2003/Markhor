#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v016-screenshots.sh — v0.0.16 full visual re-audit capture set.
# One comp-ON session at 1920x1080; every surface captured in BOTH
# light and dark appearance into docs/screenshots/v0.0.16/<mode>/.
# Best-effort per surface: a failed capture is logged, not fatal,
# so one broken app cannot hide the rest of the audit.
# Usage: sh scripts/v016-screenshots.sh [light|dark|both]
set -u
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null || { echo "V016_SHOTS_FAIL: cargo build"; exit 1; }
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.16
mkdir -p "$OUT/light" "$OUT/dark"

. "$(dirname "$0")/proof-common.sh"

W=1920; H=1080
export HOME=/tmp/markhor-v016-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Pictures" "$HOME/Music" "$HOME/Downloads"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["clock", "calendar", "weather", "reminders", "upnext"]\n' \
  > "$HOME/.config/markhor/widgets.toml"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
# Seed realistic user content so apps show real states, not only empty ones.
echo "Quarterly report draft" > "$HOME/Documents/quarterly-report.txt"
echo "Meeting notes" > "$HOME/Documents/meeting-notes.md"
echo "todo" > "$HOME/Desktop/todo.txt"
for p in assets/wallpapers/*.png; do cp "$p" "$HOME/Pictures/" 2>/dev/null && break; done
python3 - "$HOME" <<'PYEOF'
import math, struct, sys, wave
home = sys.argv[1]
w = wave.open(home + "/Music/sample-tone.wav", "wb")
w.setnchannels(1); w.setsampwidth(2); w.setframerate(22050)
frames = b"".join(struct.pack("<h", int(6000 * math.sin(2 * math.pi * 440 * i / 22050)))
                   for i in range(22050 * 3))
w.writeframes(frames); w.close()
PYEOF

for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-lock; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-lock \
             markhor-calculator markhor-calendar markhor-clock markhor-contacts markhor-files markhor-fonts markhor-maps markhor-music \
             markhor-notes markhor-photos markhor-player markhor-podcasts markhor-preview markhor-reminders markhor-settings \
             markhor-stickies markhor-store markhor-voicememos markhor-weather markhor-control; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
export XDG_RUNTIME_DIR=/tmp/markhor-v016-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID

MODE=light
cap() {
    # Comp-ON session: capture the compositor overlay via GetImage
    # (ovdump); rootdump would miss composited content and its
    # default size is 1280x800.
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    if [ -n "$_ov" ]; then
        DISPLAY=$DISPLAY OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="/tmp/v016-$RUN_ID-cap.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || { echo "CAP_FAIL $MODE/$1"; return; }
    else
        DISPLAY=$DISPLAY RD_W=$W RD_H=$H RD_OUT="/tmp/v016-$RUN_ID-cap.rgb" \
            target/debug/examples/rootdump >/dev/null 2>&1 || { echo "CAP_FAIL $MODE/$1"; return; }
    fi
    python3 -c "
from PIL import Image
d = open('/tmp/v016-$RUN_ID-cap.rgb', 'rb').read()
Image.frombytes('RGB', ($W, $H), d, 'raw', 'BGRX').save('$OUT/$MODE/$1.png')
" && echo "CAP_OK $MODE/$1" || echo "CAP_FAIL $MODE/$1"
    rm -f "/tmp/v016-$RUN_ID-cap.rgb"
}
ipc() {
    python3 - "$XDG_RUNTIME_DIR" "$1" "$2" <<'PYEOF' 2>/dev/null
import socket, struct, sys
rt, comp, payload = sys.argv[1], sys.argv[2], sys.argv[3]
s = socket.socket(socket.AF_UNIX); s.settimeout(5)
s.connect(f"{rt}/markhor/{comp}.sock")
data = payload.encode()
s.sendall(struct.pack("<I", len(data)) + data)
hdr = s.recv(4); n = struct.unpack("<I", hdr)[0]
body = b""
while len(body) < n: body += s.recv(n - len(body))
print(body.decode())
PYEOF
}
esc() { xdotool key Escape 2>/dev/null; sleep 0.8; }
click() { xdotool mousemove "$1" "$2" click "${3:-1}" 2>/dev/null; sleep "${4:-1.2}"; }

markhor-session >/tmp/markhor-v016-session-$RUN_ID.log 2>&1 &
sleep 8
grep -q "SESSION_STARTED" /tmp/markhor-v016-session-$RUN_ID.log || { echo "V016_SHOTS_FAIL: session did not start"; tail -20 /tmp/markhor-v016-session-$RUN_ID.log; exit 1; }
echo "SESSION_OK"

run_mode() {
    MODE=$1
    printf 'mode = "%s"\n' "$MODE" > "$HOME/.config/markhor/theme.toml"
    sleep 3
    xdotool mousemove 960 540 2>/dev/null; sleep 1
    cap desktop
    # Panel menus: Markhor menu, app menu area, right-side status/clock menu.
    click 30 14; cap panel-markhor-menu; esc
    click 110 14; cap panel-app-menu; esc
    click 1855 14; cap panel-clock-menu; esc
    # Dock hover label + context menus (dock centred bottom).
    xdotool mousemove 820 1035 2>/dev/null; sleep 1.6; cap dock-hover
    click 820 1035 3 1.4; cap dock-item-menu; esc
    click 960 1062 3 1.4; cap dock-empty-menu; esc
    xdotool mousemove 960 540 2>/dev/null; sleep 0.6
    # Desktop context menu.
    click 700 600 3 1.4; cap desktop-menu; esc
    # Markpad / Moonlight.
    ipc launcher '{"cmd":"launchpad"}' >/dev/null; sleep 2; cap launchpad; esc
    ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1.6; cap spotlight
    xdotool type "calc" 2>/dev/null; sleep 1.2; cap spotlight-results; esc
    # Control Hub + Notice Center + banner.
    setsid markhor-control gui >/tmp/v016-$RUN_ID-control.log 2>&1 &
    sleep 2; cap control-center; esc; pkill -x markhor-control 2>/dev/null; sleep 0.6
    notify-send -a "Markhor Audit" "Update available" \
      "A longer notification body that exercises banner wrapping and truncation behaviour across multiple lines of text in the banner card." 2>/dev/null
    sleep 1.6; cap banner
    ipc notify '{"cmd":"toggle-center"}' >/dev/null; sleep 1.6; cap notification-center; esc
    # Mission Deck with a couple of windows open.
    setsid markhor-calculator >/dev/null 2>&1 &
    setsid markhor-notes >/dev/null 2>&1 &
    sleep 3
    ipc wm '{"cmd":"mission-control"}' >/dev/null; sleep 2; cap mission-control; esc
    pkill -x markhor-calcula 2>/dev/null; pkill -x markhor-notes 2>/dev/null; sleep 1
    # Settings: every page.
    for page in appearance motion desktop-dock panel-items network bluetooth sound \
                displays keyboard mouse scrolling battery privacy lockscreen \
                notifications spotlight users about; do
        setsid markhor-settings --page $page >/tmp/v016-$RUN_ID-settings.log 2>&1 &
        sleep 2.2; cap "settings-$page"
        pkill -x markhor-setting 2>/dev/null; sleep 0.7
    done
    # Files: default view + context menu.
    setsid env MARKHOR_FILES_GEOMETRY=240,90,1440,880 markhor-files >/tmp/v016-$RUN_ID-files.log 2>&1 &
    sleep 3; cap files
    click 900 500 3 1.4; cap files-context-menu; esc
    pkill -x markhor-files 2>/dev/null; sleep 0.8
    # Every Markhor app main window.
    for app in calculator calendar clock contacts fonts maps music notes photos \
               player podcasts reminders stickies store voicememos weather; do
        if [ "$app" = stickies ]; then
            setsid markhor-stickies --new >/tmp/v016-$RUN_ID-$app.log 2>&1 &
        else
            setsid markhor-$app >/tmp/v016-$RUN_ID-$app.log 2>&1 &
        fi
        sleep 3; cap "app-$app"
        pkill -x "$(printf %.15s "markhor-$app")" 2>/dev/null; sleep 0.8
    done
    # Preview with a real image, screenshot tool UI if it has one.
    IMG=$(ls "$HOME"/Pictures/*.png 2>/dev/null | head -1)
    if [ -n "$IMG" ]; then
        setsid markhor-preview "$IMG" >/tmp/v016-$RUN_ID-preview.log 2>&1 &
        sleep 3; cap app-preview; pkill -x markhor-preview 2>/dev/null; sleep 0.8
    fi
    xdotool mousemove 960 540 2>/dev/null; sleep 1
    cap desktop-final
}

case "${1:-both}" in
    light) run_mode light ;;
    dark) run_mode dark ;;
    *) run_mode light; run_mode dark ;;
esac

# Lock screen last (it grabs the display): light only, then kill.
MODE=light
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid markhor-lock >/tmp/v016-$RUN_ID-lock.log 2>&1 &
sleep 3; cap lock-screen
pkill -x markhor-lock 2>/dev/null

echo "V016_SHOTS_DONE light=$(ls $OUT/light/*.png 2>/dev/null | wc -l) dark=$(ls $OUT/dark/*.png 2>/dev/null | wc -l)"
