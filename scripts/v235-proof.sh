#!/bin/sh
# v235-proof.sh — Settings narrow-width responsive layout
# (STATUS v234 honest gap: below ~640px controls clipped;
# sidebar was fixed 232 and content controls at fixed
# offsets ran off the card). Token-driven: sidebar shrinks
# toward settings_sidebar_min_width to preserve
# settings_content_min_width, then collapses to an icon
# rail (settings_sidebar_rail_width); Appearance rows
# reflow (accent Custom wraps, segmented widths shrink,
# Themes grid 2-col). Asserts SETTINGS_LAYOUT geometry at
# 640/560/480/400 comp-off dark (owner config) + light
# font17 480, clicks the Mode button at 400 (modal must
# open: control reachable, not clipped) and a rail icon
# (page switch), screenshots each state.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.235; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v235-home-$RUN_ID"
export TMPDIR="$PWD/target/v235-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V235_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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
# expect_layout w eff cw rail
expect_layout() {
    grep -q "SETTINGS_LAYOUT w=$1 sidebar_eff=$2 cw=$3 rail=$4" \
        "$TMPDIR/settings.log" || { grep SETTINGS_LAYOUT "$TMPDIR/settings.log" | tail -3; fail "layout w=$1 eff=$2 cw=$3 rail=$4"; }
    echo "GUI_NARROW_LAYOUT_OK w=$1 sidebar_eff=$2 cw=$3 rail=$4"
}

# Dark comp-off (owner path).
start_session dark
launch appearance
shot dark-appearance-default.png
expect_layout 800 232 520 0
for spec in "640 232 360 0" "560 160 352 0" "480 56 376 1" "400 56 296 1"; do
    set -- $spec
    xdotool windowsize "$WID" "$1" 520; sleep 2; alive "dark narrow $1"; win_geo
    [ "$WW" = "$1" ] || fail "window width $WW != $1"
    expect_layout "$1" "$2" "$3" "$4"
    shot "dark-appearance-narrow-$1.png"
done
# At 400 (rail) the Mode control must be reachable:
# click its logged centre, selection modal must open.
win_geo
_geom=$(grep "SETTINGS_HOST_GEOM page=appearance action=modal:mode" \
    "$TMPDIR/settings.log" | tail -1)
[ -n "$_geom" ] || fail "modal:mode geometry not logged"
_cx=$(echo "$_geom" | sed 's/.*cx=\([0-9-]*\).*/\1/')
_cy=$(echo "$_geom" | sed 's/.*cy=\([0-9-]*\).*/\1/')
xdotool mousemove $((WX + _cx)) $((WY + _cy)) click 1; sleep 2
alive "mode modal at 400"
grep -q "SETTINGS_MODAL open kind=theme-mode" "$TMPDIR/settings.log" \
    || fail "mode modal did not open from 400px click"
echo "GUI_NARROW_CONTROL_OK mode-modal-open w=400 cx=$_cx cy=$_cy"
shot dark-appearance-narrow-400-mode-modal.png
xdotool key Escape; sleep 1
# Rail icon click switches page (General is the first
# rail row; icon centre rel ~28,91).
win_geo
xdotool mousemove $((WX + 28)) $((WY + 91)) click 1; sleep 2
alive "rail general click"
shot dark-general-narrow-400-rail.png
# Back to Appearance (second rail row, centre ~28,123).
xdotool mousemove $((WX + 28)) $((WY + 123)) click 1; sleep 2
alive "rail appearance click"
shot dark-appearance-narrow-400-rail-back.png
# Widening restores the full sidebar (preferred width
# was never overwritten by the responsive shrink).
xdotool windowsize "$WID" 800 620; sleep 2; alive "rewiden"; win_geo
expect_layout 800 232 520 0
shot dark-appearance-rewidened.png
stop_session
# Light font17 narrow.
start_session light 17
launch appearance
xdotool windowsize "$WID" 480 520; sleep 2; alive "light font17 narrow"; win_geo
# font17 scales spacing tokens: chrome 54, cw=370.
expect_layout 480 56 370 1
shot light-font17-appearance-narrow-480.png
stop_session
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V235_PROOF_OK shots=10"
