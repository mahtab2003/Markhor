#!/bin/sh
# v237-proof.sh — sidebar "Motion & Anim…" ellipsising
# at font_size 17 / 800 wide (STATUS v0.0.236 honest
# gap). The fixed 232 sidebar gives labels 180 px;
# the longest page labels need more at font17. Fix:
# the effective sidebar grows to the measured longest
# label need (existing settings_sidebar_max_width /
# settings_content_min_width tokens cap it; narrow
# widths still shrink to budget then the icon rail),
# stored preferred width never overwritten.
# SETTINGS_SIDEBAR logs measured label need vs avail.
# States: light font17 800 (Appearance + Motion click
# in the widened strip + sidebar scrolled to the long
# labels), 640 budget-capped, 480 rail, dark default
# 800 regression. Comp-off (owner config).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.237; mkdir -p "$OUT"
# before-*.png are the preserved pre-fix evidence.
for f in "$OUT"/*.png; do
    case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
done
. scripts/proof-common.sh
export HOME="$PWD/target/v237-home-$RUN_ID"
export TMPDIR="$PWD/target/v237-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V237_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""
cleanup() {
    kill_pid "$APP_PID"
    if [ -n "$SES_PID" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
}
win_geo() {
    WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window System Settings not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
start_session() { # $1 mode $2 font(optional)
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\n' "$1" > "$CFG/theme.toml"
    if [ -n "${2:-}" ]; then printf 'font_size = %s\n' "$2" > "$CFG/metrics.toml";
    else rm -f "$CFG/metrics.toml"; fi
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SESSION_STARTED "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    kill_pid "$APP_PID"; APP_PID=""
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
launch() { # $1 page
    : > "$TMPDIR/settings.log"
    markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SETTINGS_VIEWPORT "$TMPDIR/settings.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SETTINGS_VIEWPORT "$TMPDIR/settings.log" || fail "settings $1 start"
    sleep 2; win_geo
}
alive() { kill -0 "$APP_PID" 2>/dev/null || fail "settings died ($1)"; \
    grep -q panicked "$TMPDIR/settings.log" && fail "settings panicked ($1)"; true; }
eff_now() {
    grep SETTINGS_SIDEBAR "$TMPDIR/settings.log" 2>/dev/null | tail -1 \
        | sed -n 's/.* eff=\([0-9]*\).*/\1/p'
}

# Light font17, normal width: sidebar labels whole.
start_session light 17
launch appearance
grep SETTINGS_SIDEBAR "$TMPDIR/settings.log" | tail -1 || true
shot light-font17-800.png
# Click the Motion row near the sidebar's right edge
# (inside the widened strip past the old 232 divider;
# row index 6, list top 80, pitch ~39 at font17).
EFF=$(eff_now); EFF=${EFF:-232}
xdotool mousemove $((WX + EFF - 24)) $((WY + 325)) click 1; sleep 2
alive "motion click"
grep -qE "SETTINGS_PAGE motion|SETTINGS_HOST_GEOM page=motion" "$TMPDIR/settings.log" \
    || fail "motion row click did not open Motion page (eff=$EFF)"
shot light-font17-motion-800.png
# Wheel the sidebar down to the long labels
# (Scrolling & Pagination, Printers & Scanners).
xdotool mousemove $((WX + 100)) $((WY + 325))
i=0; while [ $i -lt 6 ]; do xdotool click 5; sleep 0.3; i=$((i+1)); done
sleep 1; alive "sidebar scroll"
shot light-font17-sidebar-scrolled.png
# Budget-capped at 640, icon rail at 480.
xdotool windowsize "$WID" 640 620; sleep 2; alive "font17 640"; win_geo
[ "$WW" = "640" ] || fail "window width $WW != 640"
shot light-font17-640.png
xdotool windowsize "$WID" 480 520; sleep 2; alive "font17 480"; win_geo
[ "$WW" = "480" ] || fail "window width $WW != 480"
shot light-font17-480-rail.png
cp "$TMPDIR/settings.log" "$TMPDIR/font17.log"
stop_session
# Dark default-font regression at normal width.
start_session dark
launch appearance
grep SETTINGS_SIDEBAR "$TMPDIR/settings.log" | tail -1 || true
shot dark-default-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
python3 - "$TMPDIR/font17.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "sidebar label geometry"
import re, sys
def rows(path, tag):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith(tag + " "):
            out.append(dict((k, int(v)) for k, v in
                            re.findall(r"(\w+)=(-?\d+)", l)))
    return out
f = rows(sys.argv[1], "SETTINGS_SIDEBAR")
assert f, "no SETTINGS_SIDEBAR log (font17)"
at = lambda w: [r for r in f if r["w"] == w][-1]
r800, r640, r480 = at(800), at(640), at(480)
# Longest label whole at 800/font17, sidebar grew
# past the stored 232 to the measured need.
assert r800["rail"] == 0 and r800["label_w"] <= r800["label_avail"], r800
assert r800["eff"] > 232 and r800["eff"] >= r800["need"], r800
assert r800["preferred"] == 232, r800
# 640: budget-capped (content minimum preserved),
# 480: icon rail unchanged.
# (234 measured: spacing tokens scale with text size)
assert 232 <= r640["eff"] < r640["need"] and r640["rail"] == 0, r640
assert r480["eff"] == 56 and r480["rail"] == 1, r480
lay = rows(sys.argv[1], "SETTINGS_LAYOUT")
cw640 = [r for r in lay if r["w"] == 640][-1]["cw"]
assert cw640 >= 352, cw640
d = rows(sys.argv[2], "SETTINGS_SIDEBAR")
assert d, "no SETTINGS_SIDEBAR log (dark)"
rd = [r for r in d if r["w"] == 800][-1]
# Default font: geometry unchanged, labels whole.
assert rd["eff"] == 232 and rd["label_w"] <= rd["label_avail"], rd
print("GUI_SIDEBAR_LABELS_OK font17=%s dark=%s" % (r800, rd))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V237_PROOF_OK shots=6"
