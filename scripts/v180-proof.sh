#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v180-proof.sh — owner screenshot defects 2026-12-15:
# (1) Dock unresponsive over full-screen/maximised apps;
# (2) Settings card attached to heading; (3) scrolled
# elements escaping their area (duplicated/overlapping
# rows); (4) Dock icons sitting high, not centred.
# Real GUI: comp-off dark (owner RDP config) + comp-on
# light, Settings maximised then true-fullscreen, Dock
# hover label + click launch over both, mid-scroll
# captures with pixel clip checks, DOCK_GEOMETRY gaps.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.180
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT/exclusions.json"
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v180-home-$RUN_ID"
export TMPDIR="$PWD/target/v180-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail() { echo "V180_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock"
    if [ -z "${V180_KEEP:-}" ]; then rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true;
    else echo "V180_KEEP tmp=$TMPDIR home=$HOME"; rm -rf "$LOCKDIR"; fi
}
trap cleanup EXIT
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$TMPDIR/xvfb.log" 2>&1 &
PIDS="$PIDS $!"; sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
shot() {
    if ! sh scripts/ov-capture.sh "$OUT/$1" 1280 720 2>/dev/null; then
        # Comp-off has no overlay: capture the root.
        ROOT_ID=$(xwininfo -root | awk "/Window id:/ {print \$4}")
        OV_ID="$ROOT_ID" OV_W=1280 OV_H=720 OV_OUT="$TMPDIR/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "shot $1"
        python3 -c "
from PIL import Image
d = open('$TMPDIR/root.rgb','rb').read()
assert len(d) == 1280*720*4, len(d)
Image.frombytes('RGB', (1280,720), d, 'raw', 'BGRX').save('$OUT/$1')
" || fail "shot $1"
    fi
    [ -s "$OUT/$1" ] || fail "shot $1 empty"
}

start_session() { # $1 mode $2 comp
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$2" > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!; PIDS="$PIDS $SES_PID"
    i=0
    while [ $i -lt 60 ]; do grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session start $1/$2"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill "$c" 2>/dev/null || true; done
    kill "$SES_PID" 2>/dev/null || true; sleep 1
}
win_geo() { # $1 name -> WX WY WW WH WID
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    GEO=$(xdotool getwindowgeometry "$WID")
    WX=$(echo "$GEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
    WY=$(echo "$GEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
    WW=$(echo "$GEO" | sed -n 's/.*Geometry: \([0-9]*\)x.*/\1/p' | head -1)
    WH=$(echo "$GEO" | sed -n 's/.*Geometry: [0-9]*x\([0-9]*\).*/\1/p' | head -1)
}
dock_centre() { # $1 key -> DX DY from _MARKHOR_DOCK_ICON_CENTERS
    eval "$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | python3 -c '
import re,sys
data=sys.stdin.read()
key=sys.argv[1]
for line in re.findall(r"\"([^\"]*)\"", data):
    for part in line.split("\\n"):
        f=part.split("\\t")
        if len(f)==3 and f[0]==key:
            print("DX=%s DY=%s" % (f[1], f[2])); raise SystemExit
' "$1")"
    [ -n "${DX:-}" ] || fail "dock centre $1"
}
check_dock_geometry() { # $1 tag
    python3 - "$TMPDIR/session.log" "$1" <<'PY' || fail "dock geometry $1"
import re, sys
lines = [l for l in open(sys.argv[1], errors="replace") if l.startswith("DOCK_GEOMETRY")]
assert lines, "no DOCK_GEOMETRY"
g = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", lines[-1]))
assert abs(g["top_gap"] - g["bottom_gap"]) <= 1, g
assert g["icon_top"] > g["card_y"], g
print("GUI_DOCK_CENTRED_OK %s %s" % (sys.argv[2], lines[-1].strip()))
PY
}
# Pixel clip check: no accent-blue slider pixels in the
# content pane above the card top or below the card
# bottom (rows escaping the viewport paint there).
check_clip() { # $1 png $2 tag — uses WY + SETTINGS_VIEWPORT
    eval "$(grep SETTINGS_VIEWPORT "$TMPDIR/settings.log" | tail -1 | python3 -c '
import re,sys
g=dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)", sys.stdin.read()))
print("CARD_Y=%d CARD_H=%d SCROLL=%d MAX=%d PAD=%d" % (g["card_y"],g["card_h"],g["scroll"],g["max"],g["pad"]))
')"
    python3 - "$OUT/$1" "$2" "$WX" "$WY" "$WW" "$CARD_Y" "$CARD_H" "$SCROLL" "$WH" <<'PY' || fail "clip $2"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
tag, wx, wy, ww, cy, ch, scroll, wh = sys.argv[2], *map(int, sys.argv[3:])
def blue(x0, y0, x1, y1):
    n = 0
    for y in range(max(0,y0), min(720,y1)):
        for x in range(max(0,x0), min(1280,x1)):
            r, g, b = im.getpixel((x, y))
            if b > 150 and b > r + 60 and g > 80:
                n += 1
    return n
above = blue(wx + 300, wy, wx + ww - 20, wy + cy)
below = blue(wx + 300, wy + cy + ch, wx + ww - 20, wy + wh - 8)
inside = blue(wx + 300, wy + cy, wx + ww - 20, wy + cy + ch)
print("GUI_CLIP %s scroll=%d above=%d below=%d inside=%d" % (tag, scroll, above, below, inside))
assert above == 0 and below == 0, (above, below)
assert scroll == 0 or inside > 200, inside
PY
}

run_case() { # $1 mode $2 comp $3 tag
    start_session "$1" "$2"
    : > "$TMPDIR/settings.log"
    markhor-settings --page theme-editor >"$TMPDIR/settings.log" 2>&1 &
    SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
    win_geo "System Settings"
    echo "settings $3 at $WX,$WY ${WW}x$WH"
    shot "$3-settings-top.png"
    check_clip "$3-settings-top.png" "$3-top"
    # Maximise via green traffic light (frame titlebar).
    xdotool windowactivate "$WID" 2>/dev/null || true; sleep 1
    markhorctl wm zoom >/dev/null 2>&1 || fail "zoom $3"; sleep 2
    win_geo "System Settings"
    echo "settings $3 maximised $WX,$WY ${WW}x$WH"
    [ "$WW" -ge 1200 ] || fail "not maximised $3 ($WW)"
    shot "$3-settings-maximised.png"
    # Scroll deep into Geometry sliders (owner shot area).
    i=0; while [ $i -lt 14 ]; do xdotool mousemove 800 360 click 5; sleep 0.4; i=$((i+1)); done
    sleep 1
    shot "$3-settings-scrolled.png"
    check_clip "$3-settings-scrolled.png" "$3-scrolled"
    grep -q "SETTINGS_CONTENT_SCROLL" "$TMPDIR/settings.log" || fail "no content scroll $3"
    # Dock hover (label) + click Files over maximised app.
    DX=""; dock_centre files
    xdotool mousemove "$DX" "$DY"; sleep 1
    shot "$3-dock-hover-maximised.png"
    xdotool click 1; sleep 2
    FILES_WID=$(xdotool search --name "Files" 2>/dev/null | head -1)
    [ -n "$FILES_WID" ] || FILES_WID=$(xdotool search --class "Markhor-files" 2>/dev/null | head -1)
    [ -n "$FILES_WID" ] || fail "dock click over maximised did not open Files $3"
    echo "GUI_DOCK_MAXIMISED_OK $3 files=$FILES_WID centre=$DX,$DY"
    shot "$3-dock-click-maximised.png"
    xdotool windowclose "$FILES_WID" 2>/dev/null || true; sleep 1
    # True fullscreen Settings, then Dock click Notes.
    win_geo "System Settings"
    xdotool windowactivate "$WID" 2>/dev/null || true; sleep 1
    markhorctl wm fullscreen >/dev/null 2>&1 || fail "fullscreen $3"; sleep 2
    win_geo "System Settings"
    echo "settings $3 fullscreen $WX,$WY ${WW}x$WH"
    shot "$3-settings-fullscreen.png"
    DX=""; dock_centre terminal
    xdotool mousemove "$DX" "$DY"; sleep 1
    shot "$3-dock-hover-fullscreen.png"
    xdotool click 1; sleep 2
    NOTES_WID=$(xdotool search --name "Terminal" 2>/dev/null | head -1)
    [ -n "$NOTES_WID" ] || NOTES_WID=$(xdotool search --class "Xfce4-terminal" 2>/dev/null | head -1)
    [ -n "$NOTES_WID" ] || fail "dock click over fullscreen did not open Terminal $3"
    echo "GUI_DOCK_FULLSCREEN_OK $3 terminal=$NOTES_WID centre=$DX,$DY"
    shot "$3-dock-click-fullscreen.png"
    # Terminal interior is legitimately near-black content:
    # record its bounds for the broken-spaces audit.
    # Pick the widest Terminal-named window (helpers are 10x10).
    BEST=""; BESTW=0
    for w in $(xdotool search --name "Terminal" 2>/dev/null); do
        gw=$(xdotool getwindowgeometry "$w" 2>/dev/null | sed -n 's/.*Geometry: \([0-9]*\)x.*/\1/p' | head -1)
        if [ -n "$gw" ] && [ "$gw" -gt "$BESTW" ]; then BESTW=$gw; BEST=$w; fi
    done
    [ -n "$BEST" ] && NOTES_WID=$BEST
    TGEO=$(xdotool getwindowgeometry "$NOTES_WID")
    TX=$(echo "$TGEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
    TY=$(echo "$TGEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
    TW=$(echo "$TGEO" | sed -n 's/.*Geometry: \([0-9]*\)x.*/\1/p' | head -1)
    TH=$(echo "$TGEO" | sed -n 's/.*Geometry: [0-9]*x\([0-9]*\).*/\1/p' | head -1)
    python3 - "$OUT/exclusions.json" "$3-dock-click-fullscreen.png" "$TX" "$TY" "$TW" "$TH" <<'PYEOF'
import json, os, sys
path, name = sys.argv[1], sys.argv[2]
box = [int(v) for v in sys.argv[3:]]
data = json.load(open(path)) if os.path.exists(path) else {}
data[name] = [box]
json.dump(data, open(path, "w"), indent=1)
print("exclusion", name, box)
PYEOF
    check_dock_geometry "$3"
    kill "$SET_PID" 2>/dev/null || true
    stop_session
    sleep 1
}

run_case dark off dark-compoff
run_case light on light-compon

python3 - <<'PY' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.180/*.png"))
assert len(files) == 16, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) >= 14, "too many duplicate screenshots"
print("V180_SHOTS_OK", len(files), "distinct", len(hashes))
PY
python3 scripts/audit-broken-spaces.py "$OUT" "$OUT/exclusions.json" || fail "broken spaces audit"
echo "V180_PROOF_OK"
