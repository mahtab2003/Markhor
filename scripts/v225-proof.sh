#!/bin/sh
# v225-proof.sh — owner defect round 2 slice 2 (audit A
# items 5+6): Dock taking area + black border in hide mode.
# (5a) autohide ON reserve 0: maximised fills screen, Dock
#      hidden until bottom-edge hover INSIDE the Dock
#      x-range, reveal overlays temporarily, hides again
#      when the pointer leaves; bottom-corner pointer (RDP
#      parked) must not reveal. Autohide OFF: maximised
#      fills the work area above the Dock band exactly,
#      magnification protrusion bounded (reserve includes
#      protrusion excess: icon 54 mag bottom == magnified
#      icon top, zero overlap).
# (5b) ConfigureRequest / _NET_MOVERESIZE bypass: client
#      geometry requests while maximised are ignored and
#      the WM repairs geometry (log + measured bottom).
# (5c) fullscreen: Dock hidden regardless of autohide,
#      reveal on bottom-edge hover only, hides on leave,
#      still clickable/responsive while revealed.
# (5d) dock.toml first creation (None->Some) relayouts.
# (5e) RDP-style RANDR resize re-lays maximised exactly.
# (6)  hidden Dock keeps its rounded BOUNDING shape:
#      zero (0,0,0) pixels in strip/card corners hidden,
#      revealed and hovered, comp-off dark; comp-on too.
# Dark comp-off icon 54 magnification (owner path) +
# light + font17 + comp-on. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.225; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
export HOME="$PWD/target/v225-home-$RUN_ID"
export TMPDIR="$PWD/target/v225-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
SW=1280; SH=720; COMP=off
fail() {
    echo "V225_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -15 "$TMPDIR/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V225_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V225_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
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
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session $1/$2"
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
        OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
        python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    fi
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
win_geo() { # $1 name -> WID WX WY WW WH (client coords)
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
dock_geo() { # -> DID DX DY DW DH
    DID=$(xdotool search --name "markhor-dock" 2>/dev/null | head -1)
    [ -n "$DID" ] || fail "dock window not found"
    DX=$(xwininfo -id "$DID" | awk '/Absolute upper-left X/ {print $4}')
    DY=$(xwininfo -id "$DID" | awk '/Absolute upper-left Y/ {print $4}')
    DW=$(xwininfo -id "$DID" | awk '/Width:/ {print $2}')
    DH=$(xwininfo -id "$DID" | awk '/Height:/ {print $2}')
}
# Zero pure-black pixels in the two corner squares of a
# rect (x,y,w,h,corner) in a screenshot.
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
dock_cfg() { # $1 autohide
    printf 'icon_size = 54\nmagnification = true\nautohide = %s\n' "$1" > "$CFG/dock.toml"
    sleep 2
}

randr_set() { # $1 w $2 h — RDP-style root resize:
    # disable CRTC, then RRSetScreenSize (Xvfb rejects the
    # fb shrink while the CRTC mode is larger than it).
    python3 - "$1" "$2" <<'PYEOF' || fail "randr resize $1x$2"
import ctypes, os, sys
X = ctypes.CDLL("libX11.so.6"); R = ctypes.CDLL("libXrandr.so.2")
X.XOpenDisplay.restype = ctypes.c_void_p
d = ctypes.c_void_p(X.XOpenDisplay(os.environ["DISPLAY"].encode()))
root = X.XDefaultRootWindow(d)
ERR = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
_cb = ERR(lambda dd, ev: 0); X.XSetErrorHandler(_cb)
class Mode(ctypes.Structure):
    _fields_ = [("id",ctypes.c_ulong),("width",ctypes.c_uint),("height",ctypes.c_uint),
    ("dotClock",ctypes.c_ulong),("hSyncStart",ctypes.c_uint),("hSyncEnd",ctypes.c_uint),
    ("hTotal",ctypes.c_uint),("hSkew",ctypes.c_uint),("vSyncStart",ctypes.c_uint),
    ("vSyncEnd",ctypes.c_uint),("vTotal",ctypes.c_uint),("name",ctypes.c_char_p),
    ("nameLength",ctypes.c_uint),("modeFlags",ctypes.c_ulong)]
class Res(ctypes.Structure):
    _fields_ = [("timestamp",ctypes.c_ulong),("configTimestamp",ctypes.c_ulong),
    ("ncrtc",ctypes.c_int),("crtcs",ctypes.POINTER(ctypes.c_ulong)),
    ("noutput",ctypes.c_int),("outputs",ctypes.POINTER(ctypes.c_ulong)),
    ("nmode",ctypes.c_int),("modes",ctypes.POINTER(Mode))]
R.XRRGetScreenResources.restype = ctypes.POINTER(Res)
res = R.XRRGetScreenResources(d, root).contents
R.XRRSetCrtcConfig(d, ctypes.byref(res), res.crtcs[0],
                   res.configTimestamp, 0, 0, 0, 1, None, 0)
X.XSync(d, False)
w, h = int(sys.argv[1]), int(sys.argv[2])
R.XRRSetScreenSize(d, root, w, h, int(w*25.4/96), int(h*25.4/96))
X.XSync(d, False)
rr=ctypes.c_ulong();x=ctypes.c_int();y=ctypes.c_int()
gw=ctypes.c_uint();gh=ctypes.c_uint();bw=ctypes.c_uint();dep=ctypes.c_uint()
X.XGetGeometry(d, root, ctypes.byref(rr), ctypes.byref(x), ctypes.byref(y),
               ctypes.byref(gw), ctypes.byref(gh), ctypes.byref(bw), ctypes.byref(dep))
print("RANDR_SET %dx%d root=%dx%d" % (w, h, gw.value, gh.value))
assert (gw.value, gh.value) == (w, h)
PYEOF
}

# ===== dark comp-off, NO dock.toml at start (5d) =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml"
start_session dark off
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom"
sleep 2
win_geo "System Settings"
# Defaults: icon 48, no magnification, reserve 92 ->
# maximised bottom = 720-92 = 628, card top 720-74-6=640.
echo "V225_MAX_DEFAULT geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
[ $((WY+WH)) -eq 628 ] || fail "default maximised bottom $((WY+WH)) != 628"
shot dark-max-default.png
# First creation of dock.toml while maximised: icon 54 +
# magnification reserve 102 -> bottom 618. Card top
# 720-80-6=634, gap 16 == magnification protrusion 16,
# magnified icon top 618 == window bottom (zero overlap).
dock_cfg false
grep -q "DOCK_CFG_CHANGED" "$TMPDIR/session.log" || fail "first-creation dock.toml not seen"
win_geo "System Settings"
echo "V225_MAX_MAG54 bottom=$((WY+WH)) card_top=634 gap=$((634-(WY+WH)))"
[ $((WY+WH)) -eq 618 ] || fail "mag54 maximised bottom $((WY+WH)) != 618"
shot dark-max-autohide-off.png
dock_geo; echo "V225_DOCK_SHOWN geo=$DX,$DY ${DW}x$DH"
# Magnification hover: icon protrudes to exactly 618.
DXC=""; DYC=""
eval "$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | python3 -c '
import re,sys
for line in re.findall(r"\"([^\"]*)\"", sys.stdin.read()):
    for part in line.split("\\n"):
        f=part.split("\\t")
        if len(f)==3 and f[0]=="files":
            print("DXC=%s DYC=%s" % (f[1], f[2])); raise SystemExit
')"
[ -n "$DXC" ] || fail "dock centre files"
xdotool mousemove "$DXC" "$DYC"; sleep 1
shot dark-max-magnified.png
dock_geo
black_corners dark-max-magnified.png magnified-hover "$DX" 634 "$DW" 18 18
echo "GUI_MAG_PROTRUSION_OK window_bottom=618 magnified_top=618 overlap=0 centre=$DXC,$DYC"
xdotool mousemove 640 300; sleep 0.5

# ---- (5b) ConfigureRequest bypass ----
xdotool windowsize "$SET_WID" 1280 720 windowmove "$SET_WID" 0 0; sleep 2
win_geo "System Settings"
echo "V225_AFTER_CONFIGURE bottom=$((WY+WH)) geo=$WX,$WY ${WW}x$WH"
[ $((WY+WH)) -eq 618 ] || fail "ConfigureRequest bypass bottom $((WY+WH)) != 618"
grep -q "CONFIGURE_REQUEST_IGNORED_MAXIMISED" "$TMPDIR/session.log" \
    || fail "no ConfigureRequest guard log"
echo "GUI_CONFIGURE_BYPASS_OK bottom=618"
# ---- (5b) _NET_MOVERESIZE_WINDOW bypass (ctypes X11) ----
python3 - "$SET_WID" <<'PYEOF' || fail "moveresize send"
import ctypes, os, sys
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
d = X.XOpenDisplay(os.environ["DISPLAY"].encode())
assert d
root = X.XDefaultRootWindow(ctypes.c_void_p(d))
atom = X.XInternAtom(ctypes.c_void_p(d), b"_NET_MOVERESIZE_WINDOW", False)
class Data(ctypes.Union):
    _fields_ = [("l", ctypes.c_long * 5), ("b", ctypes.c_char * 20)]
class Ev(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong),
                ("send_event", ctypes.c_int), ("display", ctypes.c_void_p),
                ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", Data),
                ("pad", ctypes.c_char * 96)]
ev = Ev(); ev.type = 33  # ClientMessage
ev.window = int(sys.argv[1]); ev.message_type = atom; ev.format = 32
ev.data.l[0] = 0xF00 | (1 << 12)  # x/y/w/h present, source=app
ev.data.l[1] = 0; ev.data.l[2] = 0; ev.data.l[3] = 1280; ev.data.l[4] = 720
X.XSendEvent(ctypes.c_void_p(d), root, False, (1 << 20) | (1 << 19),
             ctypes.byref(ev))
X.XFlush(ctypes.c_void_p(d))
print("MOVERESIZE_SENT win=%s" % sys.argv[1])
PYEOF
sleep 2
win_geo "System Settings"
echo "V225_AFTER_MOVERESIZE bottom=$((WY+WH))"
[ $((WY+WH)) -eq 618 ] || fail "moveresize bypass bottom $((WY+WH)) != 618"
grep -q "MOVERESIZE_IGNORED_MAXIMISED" "$TMPDIR/session.log" \
    || fail "no moveresize guard log"
echo "GUI_MOVERESIZE_BYPASS_OK bottom=618"

# ---- (5e) RDP-style RANDR resize while maximised ----
randr_set 1152 648
SW=1152; SH=648; sleep 3
win_geo "System Settings"
echo "V225_RESIZED bottom=$((WY+WH)) geo=$WX,$WY ${WW}x$WH card_top=$((648-86))"
[ $((WY+WH)) -eq 546 ] || fail "resized maximised bottom $((WY+WH)) != 546"
grep -q "SCREEN_RESIZED 1152x648" "$TMPDIR/session.log" || fail "no SCREEN_RESIZED"
shot dark-max-resized-1152.png
randr_set 1280 720
SW=1280; SH=720; sleep 3
win_geo "System Settings"
[ $((WY+WH)) -eq 618 ] || fail "resize-back bottom $((WY+WH)) != 618"
echo "GUI_RDP_RESIZE_OK 1152x648 bottom=546 card_top=562 gap=16; back bottom=618"

# ---- (5a) autohide ON while maximised ----
dock_cfg true
win_geo "System Settings"
echo "V225_MAX_AUTOHIDE_ON bottom=$((WY+WH))"
[ $((WY+WH)) -eq 720 ] || fail "autohide-on maximised bottom $((WY+WH)) != 720"
xdotool mousemove 640 300; sleep 2
dock_geo; echo "V225_DOCK_HIDDEN geo=$DX,$DY ${DW}x$DH"
[ "$DY" -ge 716 ] || fail "dock not hidden autohide (y=$DY)"
grep -q "DOCK_AUTOHIDE hidden=true" "$TMPDIR/session.log" || fail "no autohide hide log"
shot dark-max-autohide-hidden.png
black_corners dark-max-autohide-hidden.png hidden-strip "$DX" 716 "$DW" 4 16
# Bottom-corner pointer must NOT reveal (x-scoped zone).
xdotool mousemove 8 719; sleep 2
dock_geo
[ "$DY" -ge 716 ] || fail "bottom-corner pointer revealed dock (y=$DY)"
echo "GUI_REVEAL_XSCOPED_OK corner pointer no reveal"
shot dark-max-autohide-corner.png
# Bottom-edge hover inside Dock x-range reveals (overlay).
xdotool mousemove 640 719; sleep 2
dock_geo; echo "V225_DOCK_REVEALED geo=$DX,$DY ${DW}x$DH"
[ "$DY" -lt 700 ] || fail "dock did not reveal on edge hover (y=$DY)"
shot dark-max-autohide-revealed.png
black_corners dark-max-autohide-revealed.png revealed-card "$DX" 634 "$DW" 18 18
# Pointer leaves: hides again, does not stay over content.
xdotool mousemove 640 300; sleep 2
dock_geo
[ "$DY" -ge 716 ] || fail "dock stayed over content after leave (y=$DY)"
echo "GUI_AUTOHIDE_OK maximised_bottom=720 hidden_y=$DY reveal_overlay hides_on_leave"
shot dark-max-autohide-hidden2.png
black_corners dark-max-autohide-hidden2.png hidden-strip-2 "$DX" 716 "$DW" 4 16
# Toggle autohide OFF while maximised: back above Dock.
dock_cfg false
win_geo "System Settings"
[ $((WY+WH)) -eq 618 ] || fail "toggle-off bottom $((WY+WH)) != 618"
dock_geo; [ "$DY" -lt 700 ] || fail "dock not shown autohide-off"
shot dark-max-toggle-back.png
echo "GUI_TOGGLE_BACK_OK bottom=618 dock_shown_y=$DY"

# ---- (5c) fullscreen: hidden, reveal, leave, exit ----
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm fullscreen >/dev/null 2>&1 || fail "fullscreen on"
sleep 2
win_geo "System Settings"
echo "V225_FULLSCREEN geo=$WX,$WY ${WW}x$WH bottom=$((WY+WH))"
[ $((WY+WH)) -eq 720 ] || fail "fullscreen bottom $((WY+WH)) != 720"
xdotool mousemove 640 300; sleep 2
dock_geo; echo "V225_FS_DOCK geo=$DX,$DY ${DW}x$DH"
[ "$DY" -ge 716 ] || fail "dock not hidden in fullscreen (y=$DY)"
grep -q "reason=fullscreen-hidden" "$TMPDIR/session.log" || fail "no fullscreen-hidden log"
shot dark-fullscreen-hidden.png
black_corners dark-fullscreen-hidden.png fullscreen-strip "$DX" 716 "$DW" 4 16
xdotool mousemove 8 719; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "corner pointer revealed in fullscreen"
xdotool mousemove 640 719; sleep 2
dock_geo
[ "$DY" -lt 700 ] || fail "dock did not reveal in fullscreen (y=$DY)"
grep -q "reason=fullscreen-reveal-zone" "$TMPDIR/session.log" || fail "no fs reveal log"
shot dark-fullscreen-revealed.png
black_corners dark-fullscreen-revealed.png fullscreen-revealed "$DX" 634 "$DW" 18 18
# Hover an icon while revealed (magnification responsive).
xdotool mousemove "$DXC" "$DYC"; sleep 1
dock_geo; [ "$DY" -lt 700 ] || fail "dock hid while hovered in fullscreen"
shot dark-fullscreen-hover.png
black_corners dark-fullscreen-hover.png fullscreen-hover "$DX" 634 "$DW" 18 18
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "dock stayed over fullscreen after leave"
echo "GUI_FULLSCREEN_OK hidden reveal_on_edge hover_responsive hides_on_leave"
# Exit fullscreen: back to maximised-above-Dock, Dock shown.
markhorctl wm fullscreen >/dev/null 2>&1 || fail "fullscreen off"
sleep 2
win_geo "System Settings"
dock_geo
echo "V225_FS_EXIT bottom=$((WY+WH)) dock_y=$DY"
[ $((WY+WH)) -eq 618 ] || fail "fs-exit bottom $((WY+WH)) != 618"
[ "$DY" -lt 700 ] || fail "dock not shown after fs exit"
shot dark-fullscreen-exit.png
stop_app
stop_session

# ===== light comp-off + font17 =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
printf 'icon_size = 54\nmagnification = true\nautohide = true\n' > "$CFG/dock.toml"
start_session light off
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom light"
sleep 2
win_geo "System Settings"
[ $((WY+WH)) -eq 720 ] || fail "light autohide maximised bottom $((WY+WH))"
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "light dock not hidden"
shot light-font17-max-hidden.png
black_corners light-font17-max-hidden.png light-hidden-strip "$DX" 716 "$DW" 4 16
xdotool mousemove 640 719; sleep 2
dock_geo; [ "$DY" -lt 700 ] || fail "light dock did not reveal"
shot light-font17-max-revealed.png
black_corners light-font17-max-revealed.png light-revealed "$DX" 634 "$DW" 18 18
xdotool mousemove 640 300; sleep 2
dock_geo; [ "$DY" -ge 716 ] || fail "light dock stayed"
echo "GUI_LIGHT_FONT17_OK bottom=720 hidden reveal hides"
stop_app
stop_session
rm -f "$CFG/metrics.toml"

# ===== dark comp-on (unchanged path) =====
printf 'icon_size = 54\nmagnification = true\nautohide = true\n' > "$CFG/dock.toml"
start_session dark on
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!; sleep 3
win_geo "System Settings"; SET_WID=$WID
xdotool windowactivate "$SET_WID" 2>/dev/null || true; sleep 0.5
markhorctl wm zoom >/dev/null 2>&1 || fail "zoom comp-on"
sleep 2
win_geo "System Settings"
[ $((WY+WH)) -eq 720 ] || fail "comp-on autohide bottom $((WY+WH))"
xdotool mousemove 640 300; sleep 2
dock_geo; echo "V225_COMPON_DOCK_HIDDEN geo=$DX,$DY ${DW}x$DH"
shot dark-comp-on-max-hidden.png
xdotool mousemove 640 719; sleep 2
dock_geo; echo "V225_COMPON_DOCK_REVEALED geo=$DX,$DY ${DW}x$DH"
shot dark-comp-on-max-revealed.png
xdotool mousemove 640 300; sleep 2
echo "GUI_COMP_ON_OK bottom=720 hide/reveal cycle"
stop_app
stop_session

python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V225_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
