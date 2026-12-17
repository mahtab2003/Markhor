#!/bin/sh
# v246-proof.sh — owner order 2026-12-17: "the issue with
# dock not acting as overlaying area if auto hide is off
# instead of taking full area". The Dock is a floating
# OVERLAY by default: no reserved work-area band in either
# auto-hide mode (_NET_WORKAREA / maximise / tile use the
# full area below the menu bar), the card floats above
# maximised windows and stays clickable, clicks beside
# the card (and through its transparent magnification
# headroom) reach the app underneath, true fullscreen
# hides it with bottom-edge reveal, and the opt-in
# Settings "Reserve space for Dock" toggle (dock.toml
# reserve_space, default off) re-lays maximised windows
# live both ways. Dark comp-off (owner RDP config) +
# light comp-off + dark comp-on, measured px throughout.
# PID-scoped cleanup only; cleanup paths are explicit
# guarded temp dirs (never a home directory).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.246; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v246-home-$RUN_ID"
PROOF_TMP="$PWD/target/v246-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/v246-home-*|"$PWD"/target/v246-tmp-*) rm -rf "$1" ;;
        *) echo "V246_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
export HOME="$PROOF_HOME"
export TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" "$PROOF_HOME/Desktop" \
  "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$PROOF_HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"
SW=1280; SH=720; COMP=off
fail() {
    echo "V246_FAIL: $1"
    tail -30 "$PROOF_TMP/session.log" 2>/dev/null || true
    tail -15 "$PROOF_TMP/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; PROBE_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app; kill_pid "$PROBE_PID"
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V246_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V246_KEEP tmp=$PROOF_TMP"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode $2 comp
    COMP=$2
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$2" > "$CFG/wm.toml"
    : > "$PROOF_TMP/session.log"
    markhor-session >"$PROOF_TMP/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" || fail "session $1/$2"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    if [ "$COMP" = "on" ]; then
        sh scripts/ov-capture.sh "$OUT/$1" $SW $SH || fail "capture $1"
    else
        ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
        OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
        python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    fi
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
win_geo() { # $1 name -> WID WX WY WW WH
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
dock_geo() {
    DID=$(xdotool search --name "markhor-dock" 2>/dev/null | head -1)
    [ -n "$DID" ] || fail "dock window not found"
    DX=$(xwininfo -id "$DID" | awk '/Absolute upper-left X/ {print $4}')
    DY=$(xwininfo -id "$DID" | awk '/Absolute upper-left Y/ {print $4}')
    DW=$(xwininfo -id "$DID" | awk '/Width:/ {print $2}')
    DH=$(xwininfo -id "$DID" | awk '/Height:/ {print $2}')
}
workarea_is() { # $1 expected "0, 28, 1280, 692" $2 tag
    WA=$(xprop -root _NET_WORKAREA | sed 's/.*= //')
    echo "V246_WORKAREA $2 = $WA"
    [ "$WA" = "$1" ] || fail "workarea $2 '$WA' != '$1'"
}
black_corners() { # $1 png $2 tag $3 x $4 y $5 w $6 h $7 corner
    python3 - "$OUT/$1" "$2" "$3" "$4" "$5" "$6" "$7" <<'PYEOF' || fail "black corners $2"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
tag = sys.argv[2]
x, y, w, h, c = map(int, sys.argv[3:8])
n = 0
for yy in range(max(0, y), min(im.height, y + h)):
    for xx in list(range(max(0, x), min(im.width, x + c))) + \
              list(range(max(0, x + w - c), min(im.width, x + w))):
        if im.getpixel((xx, yy)) == (0, 0, 0):
            n += 1
print("GUI_BLACK_CORNERS %s black=%d rect=%d,%d %dx%d corner=%d" % (tag, n, x, y, w, h, c))
assert n == 0, (tag, n)
PYEOF
}
dock_centre() { # $1 id -> DXC DYC
    DXC=""; DYC=""
    eval "$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | WANT="$1" python3 -c '
import os,re,sys
for line in re.findall(r"\"([^\"]*)\"", sys.stdin.read()):
    for part in line.split("\\n"):
        f=part.split("\\t")
        if len(f)==3 and f[0]==os.environ["WANT"]:
            print("DXC=%s DYC=%s" % (f[1], f[2])); raise SystemExit
')"
    [ -n "$DXC" ] || fail "dock centre $1"
}

# Click-logging probe client (ctypes X11, v225 precedent):
# paints a footer stripe at its very bottom and logs every
# ButtonPress root coordinate, so "click reached the app
# under/beside the Dock" is measured, not eyeballed.
cat > "$PROOF_TMP/probe.py" <<'PYEOF'
import ctypes, os, struct, sys
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
X.XCreateGC.restype = ctypes.c_void_p
d = ctypes.c_void_p(X.XOpenDisplay(os.environ["DISPLAY"].encode()))
assert d
root = X.XDefaultRootWindow(d)
scr = X.XDefaultScreen(d)
win = X.XCreateSimpleWindow(d, root, 80, 80, 900, 560, 0, 0, 0x2E3440)
X.XStoreName(d, win, b"Markhor Overlay Probe")
X.XSelectInput(d, win, (1 << 15) | (1 << 2) | (1 << 17))  # Exposure|ButtonPress|StructureNotify
gc = ctypes.c_void_p(X.XCreateGC(d, win, 0, None))
log = open(sys.argv[1], "a", buffering=1)
def paint():
    rr=ctypes.c_ulong();x=ctypes.c_int();y=ctypes.c_int()
    w=ctypes.c_uint();h=ctypes.c_uint();bw=ctypes.c_uint();dep=ctypes.c_uint()
    X.XGetGeometry(d, win, ctypes.byref(rr), ctypes.byref(x), ctypes.byref(y),
                   ctypes.byref(w), ctypes.byref(h), ctypes.byref(bw), ctypes.byref(dep))
    X.XSetForeground(d, gc, 0x2E3440); X.XFillRectangle(d, win, gc, 0, 0, w.value, h.value)
    X.XSetForeground(d, gc, 0x88C0D0); X.XFillRectangle(d, win, gc, 0, h.value-44, w.value, 44)
    X.XSetForeground(d, gc, 0xECEFF4); X.XFillRectangle(d, win, gc, 24, 24, 420, 18)
    X.XFlush(d)
X.XMapWindow(d, win); X.XFlush(d)
ev = ctypes.create_string_buffer(192)
while True:
    X.XNextEvent(d, ev)
    typ = struct.unpack_from("i", ev.raw, 0)[0]
    if typ == 4:  # ButtonPress
        xr, yr = struct.unpack_from("ii", ev.raw, 72)
        log.write("PROBE_CLICK x=%d y=%d\n" % (xr, yr))
    elif typ in (12, 22):  # Expose / ConfigureNotify
        paint()
PYEOF

# ===== A: dark comp-off (owner RDP config), NO dock.toml =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml"
start_session dark off
: > "$PROOF_TMP/settings.log"
markhor-settings --page desktop-dock >"$PROOF_TMP/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom"
sleep 2
win_geo "System Settings"; dock_geo
# Overlay default: menu bar 28 + titlebar 28, client to the
# screen bottom (was 628 = 720-92 reserved band in v245).
echo "V246_OVERLAY_DEFAULT geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH)) dock_win=$DX,$DY ${DW}x$DH dock_bottom=$((DY+DH))"
[ $((WY+WH)) -eq 720 ] || fail "overlay maximised bottom $((WY+WH)) != 720"
[ "$WY" -eq 56 ] || fail "overlay maximised y $WY != 56"
[ "$DW" -lt 1280 ] || fail "dock is a full-width slab w=$DW"
[ "$DY" -lt 700 ] || fail "dock not shown autohide-off"
workarea_is "0, 28, 1280, 692" overlay-default
xdotool mousemove 640 300; sleep 0.5
shot dark-compoff-overlay-max-autohide-off.png
black_corners dark-compoff-overlay-max-autohide-off.png overlay-card "$DX" "$DY" "$DW" 18 18

# ---- real Settings toggle click: Reserve space ON ----
GEOM=$(grep "SETTINGS_HOST_GEOM page=desktop-dock action=dock:reserve_space" "$PROOF_TMP/settings.log" | tail -1)
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9-]*\).*/\1/p')
CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9-]*\).*/\1/p')
[ -n "$CX" ] && [ -n "$CY" ] || fail "no reserve_space geometry"
echo "V246_TOGGLE centre=$CX,$CY window=$WX,$WY"
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
grep -q 'reserve_space = true' "$CFG/dock.toml" || fail "toggle did not write reserve_space=true"
win_geo "System Settings"; dock_geo
echo "V246_RESERVE_ON bottom=$((WY+WH)) dock_win=$DX,$DY ${DW}x$DH"
[ $((WY+WH)) -eq 628 ] || fail "reserve-on bottom $((WY+WH)) != 628 (720-92)"
workarea_is "0, 28, 1280, 600" reserve-on
shot dark-compoff-reserve-on.png
# ---- same toggle OFF: full height again, live ----
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
grep -q 'reserve_space = false' "$CFG/dock.toml" || fail "toggle did not write reserve_space=false"
win_geo "System Settings"
echo "V246_RESERVE_OFF bottom=$((WY+WH))"
[ $((WY+WH)) -eq 720 ] || fail "reserve-off bottom $((WY+WH)) != 720"
workarea_is "0, 28, 1280, 692" reserve-off
xdotool mousemove 640 300; sleep 0.5
shot dark-compoff-settings-toggle-overlay.png
echo "GUI_TOGGLE_LIVE_OK overlay=720 reserve=628 overlay=720 real_clicks"

# ---- auto-hide ON: still full height, hide/reveal/leave ----
printf 'autohide = true\n' > "$CFG/dock.toml"; sleep 2
win_geo "System Settings"
[ $((WY+WH)) -eq 720 ] || fail "autohide-on bottom $((WY+WH)) != 720"
xdotool mousemove 640 300; sleep 2
dock_geo; echo "V246_AUTOHIDE_HIDDEN dock_y=$DY"
[ "$DY" -ge 716 ] || fail "dock not hidden autohide (y=$DY)"
shot dark-compoff-max-autohide-hidden.png
black_corners dark-compoff-max-autohide-hidden.png hidden-strip "$DX" 716 "$DW" 4 16
xdotool mousemove 640 719; sleep 2
dock_geo
[ "$DY" -lt 700 ] || fail "dock did not reveal on edge hover (y=$DY)"
shot dark-compoff-max-autohide-revealed.png
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "dock stayed after leave (y=$DY)"
echo "GUI_AUTOHIDE_OK bottom=720 hidden reveal hides"
# Existing config WITHOUT the key, auto-hide off = overlay.
printf 'icon_size = 48\nautohide = false\n' > "$CFG/dock.toml"; sleep 2
win_geo "System Settings"; dock_geo
[ $((WY+WH)) -eq 720 ] && [ "$DY" -lt 700 ] || fail "keyless config not overlay bottom=$((WY+WH)) dock_y=$DY"
echo "GUI_KEYLESS_CONFIG_OK overlay bottom=720"

# ---- true fullscreen: hidden, edge reveal, leave, exit ----
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm fullscreen >/dev/null 2>&1 || fail "fullscreen on"
sleep 2
win_geo "System Settings"
echo "V246_FULLSCREEN geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
[ $((WY+WH)) -eq 720 ] || fail "fullscreen bottom $((WY+WH))"
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "dock not hidden in fullscreen (y=$DY)"
grep -q "reason=fullscreen-hidden" "$PROOF_TMP/session.log" || fail "no fullscreen-hidden log"
shot dark-compoff-fullscreen-hidden.png
xdotool mousemove 8 719; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "corner pointer revealed in fullscreen"
xdotool mousemove 640 719; sleep 2
dock_geo; [ "$DY" -lt 700 ] || fail "dock did not reveal in fullscreen (y=$DY)"
grep -q "reason=fullscreen-reveal-zone" "$PROOF_TMP/session.log" || fail "no fs reveal log"
shot dark-compoff-fullscreen-revealed.png
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "dock stayed over fullscreen"
markhorctl wm fullscreen >/dev/null 2>&1 || fail "fullscreen off"
sleep 2
win_geo "System Settings"; dock_geo
echo "V246_FS_EXIT bottom=$((WY+WH)) dock_y=$DY"
[ $((WY+WH)) -eq 720 ] && [ "$DY" -lt 700 ] || fail "fs exit not overlay+shown"
echo "GUI_FULLSCREEN_OK hidden x-scoped-edge-reveal hides_on_leave exit_overlay"
stop_app

# ---- input shape + tile + Dock click over maximised probe ----
printf 'magnification = true\nautohide = false\n' > "$CFG/dock.toml"; sleep 1
: > "$PROOF_TMP/probe.log"
python3 "$PROOF_TMP/probe.py" "$PROOF_TMP/probe.log" >"$PROOF_TMP/probe.out" 2>&1 &
PROBE_PID=$!; sleep 2
win_geo "Markhor Overlay Probe"; PROBE_WID=$WID
xdotool windowactivate "$PROBE_WID" 2>/dev/null || true; sleep 0.5
# Tile left: full height below the menu bar, under the Dock.
markhorctl wm tile left >/dev/null 2>&1 || fail "tile"
sleep 2; win_geo "Markhor Overlay Probe"
echo "V246_TILE geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
[ $((WY+WH)) -eq 720 ] && [ "$WW" -eq 640 ] || fail "tile not full-height half"
shot dark-compoff-tile-left-overlay.png
xdotool windowactivate "$PROBE_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "probe zoom"
sleep 2; win_geo "Markhor Overlay Probe"; dock_geo
echo "V246_PROBE_MAX bottom=$((WY+WH)) dock_win=$DX,$DY ${DW}x$DH"
[ $((WY+WH)) -eq 720 ] || fail "probe maximised (magnification) bottom $((WY+WH))"
# Clicks beside the card at Dock height reach the app.
LX=$((DX - 30)); RX=$((DX + DW + 30))
xdotool mousemove $LX 700 click 1; sleep 0.5
xdotool mousemove $RX 700 click 1; sleep 0.5
grep -q "PROBE_CLICK x=$LX y=700" "$PROOF_TMP/probe.log" || fail "click left of Dock did not reach app"
grep -q "PROBE_CLICK x=$RX y=700" "$PROOF_TMP/probe.log" || fail "click right of Dock did not reach app"
echo "GUI_CLICK_BESIDE_DOCK_OK left=$LX,700 right=$RX,700 dock_win=$DX..$((DX+DW))"
# Transparent magnification headroom INSIDE the Dock window
# (above the 640 card top) is click-through via input shape.
if [ "$DY" -lt 630 ]; then
    HY=$((DY + 5))
    xdotool mousemove 640 $HY click 1; sleep 0.5
    grep -q "PROBE_CLICK x=640 y=$HY" "$PROOF_TMP/probe.log" || fail "headroom click-through failed y=$HY"
    echo "GUI_INPUT_SHAPE_OK headroom y=$HY inside dock window y=$DY reached app"
else
    echo "GUI_INPUT_SHAPE_NOTE no headroom window y=$DY (card-only window)"
fi
# Magnification hover over the maximised app, then a real
# Dock icon click launches Files (Dock responsive above).
dock_centre files
xdotool mousemove "$DXC" "$DYC"; sleep 1
shot dark-compoff-magnified-over-max.png
xdotool click 1; sleep 3
xdotool search --class Markhor-files >/dev/null 2>&1 || fail "Dock Files click over maximised did not launch Files"
grep -q "PROBE_CLICK x=$DXC y=$DYC" "$PROOF_TMP/probe.log" && fail "Dock icon click leaked to app"
echo "GUI_DOCK_CLICK_OK files launched over maximised centre=$DXC,$DYC no leak"
shot dark-compoff-dock-click-files.png
for w in $(xdotool search --class Markhor-files 2>/dev/null || true); do xdotool windowclose "$w" 2>/dev/null || true; done
sleep 1; kill_pid "$PROBE_PID"; PROBE_PID=""
stop_session

# ===== B: light comp-off =====
rm -f "$CFG/dock.toml"
start_session light off
markhor-settings --page desktop-dock >"$PROOF_TMP/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom light"
sleep 2; win_geo "System Settings"; dock_geo
echo "V246_LIGHT bottom=$((WY+WH)) dock_win=$DX,$DY ${DW}x$DH"
[ $((WY+WH)) -eq 720 ] && [ "$DY" -lt 700 ] || fail "light overlay"
xdotool mousemove 640 300; sleep 0.5
shot light-compoff-overlay-max-autohide-off.png
black_corners light-compoff-overlay-max-autohide-off.png light-card "$DX" "$DY" "$DW" 18 18
printf 'autohide = true\n' > "$CFG/dock.toml"; sleep 2
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "light dock not hidden"
win_geo "System Settings"; [ $((WY+WH)) -eq 720 ] || fail "light autohide bottom"
shot light-compoff-max-autohide-hidden.png
echo "GUI_LIGHT_OK overlay=720 autohide hidden"
stop_app; stop_session

# ===== C: dark comp-on =====
rm -f "$CFG/dock.toml"
start_session dark on
markhor-settings --page desktop-dock >"$PROOF_TMP/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom comp-on"
sleep 2; win_geo "System Settings"; dock_geo
echo "V246_COMPON bottom=$((WY+WH)) dock_win=$DX,$DY ${DW}x$DH"
[ $((WY+WH)) -eq 720 ] || fail "comp-on overlay bottom $((WY+WH))"
workarea_is "0, 28, 1280, 692" comp-on-overlay
xdotool mousemove 640 300; sleep 0.5
shot dark-compon-overlay-max-autohide-off.png
printf 'reserve_space = true\n' > "$CFG/dock.toml"; sleep 2
win_geo "System Settings"
echo "V246_COMPON_RESERVE bottom=$((WY+WH))"
[ $((WY+WH)) -eq 628 ] || fail "comp-on reserve bottom $((WY+WH))"
shot dark-compon-reserve-on.png
printf 'autohide = true\n' > "$CFG/dock.toml"; sleep 2
win_geo "System Settings"; [ $((WY+WH)) -eq 720 ] || fail "comp-on autohide bottom"
xdotool mousemove 640 300; sleep 2
shot dark-compon-max-autohide.png
echo "GUI_COMP_ON_OK overlay=720 reserve=628 autohide=720"
stop_app; stop_session

python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V246_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
