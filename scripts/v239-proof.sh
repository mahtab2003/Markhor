#!/bin/sh
# v239-proof.sh — wrapped switch label second line sits
# tight to the next row (STATUS v0.0.238 honest gap):
# at font_size 17 / 480 rail the Appearance switch
# labels wrap to two lines inside the single-line row
# pitch, centred on the control span, so "apps" /
# "theme" nearly touch the next row's ink. Fix:
# switch_row paints the first line on the control line,
# wrapped lines flow below, and returns the extra
# height (lines-1)*line_height so sequential callers
# shift rows below (wrap_extra convention); single-line
# geometry unchanged. SETTINGS_APPEARANCE logs measured
# switch geometry. States: light font17 800 (+ real
# macicons switch click), 640, 480 rail (+ scrolled to
# switches, then to themes), dark default 800.
# Comp-off (owner config).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.239; mkdir -p "$OUT"
# before-*.png are the preserved pre-fix evidence.
for f in "$OUT"/*.png; do
    case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
done
. scripts/proof-common.sh
export HOME="$PWD/target/v239-home-$RUN_ID"
export TMPDIR="$PWD/target/v239-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V239_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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

# Drag the content scrollbar thumb down ~half track.
scroll_down() {
    win_geo
    eval "$(python3 - "$TMPDIR/settings.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_VIEWPORT "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k in ("max", "sb_track_x", "sb_track_y", "sb_track_h", "sb_thumb_y", "sb_thumb_h"):
    print("V_%s=%d" % (k.upper(), last.get(k, 0)))
PYEOF
)"
    [ "${V_MAX:-0}" -gt 0 ] || fail "content does not overflow (max=${V_MAX:-?})"
    _tx=$((WX + V_SB_TRACK_X + 3))
    _ty=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
    xdotool mousemove "$_tx" "$_ty" mousedown 1
    xdotool mousemove "$_tx" $((_ty + V_SB_TRACK_H / ${1:-2})); sleep 0.5
    xdotool mouseup 1; sleep 1
    echo "GUI_SCROLL_OK max=$V_MAX"
}

# Light font17, normal width: switch labels one line.
start_session light 17
launch appearance
grep SETTINGS_APPEARANCE "$TMPDIR/settings.log" | tail -1 || true
shot light-font17-appearance-800.png
scroll_down 4; alive "font17 800 switches"
# Real click on the Mac-style icons switch (geometry
# log centre): toggles off and persists to metrics.toml.
GEOM=$(grep "SETTINGS_HOST_GEOM page=appearance action=macicons" "$TMPDIR/settings.log" | tail -1)
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
[ -n "$CX" ] && [ -n "$CY" ] || fail "no macicons geometry"
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
alive "switch click"
grep -q "SETTINGS_MAC_ICONS false" "$TMPDIR/settings.log" \
    || fail "switch click did not toggle macicons"
grep -q "mac_style_icons = false" "$CFG/metrics.toml" \
    || fail "switch click did not persist: $(cat "$CFG/metrics.toml" 2>/dev/null)"
shot light-font17-appearance-800-switches.png
# Narrower: 640, then 480 icon rail where labels wrap.
xdotool windowsize "$WID" 640 620; sleep 2; alive "font17 640"; win_geo
[ "$WW" = "640" ] || fail "window width $WW != 640"
shot light-font17-appearance-640.png
xdotool windowsize "$WID" 480 520; sleep 2; alive "font17 480"; win_geo
[ "$WW" = "480" ] || fail "window width $WW != 480"
shot light-font17-appearance-480.png
scroll_down 4; alive "font17 480 switches"
shot light-font17-appearance-480-switches.png
scroll_down; alive "font17 480 scrolled"
shot light-font17-appearance-480-scrolled.png
grep SETTINGS_APPEARANCE "$TMPDIR/settings.log" | tail -3 || true
cp "$TMPDIR/settings.log" "$TMPDIR/font17.log"
stop_session
# Dark default-font regression at normal width.
start_session dark
launch appearance
grep SETTINGS_APPEARANCE "$TMPDIR/settings.log" | tail -1 || true
shot dark-default-appearance-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
python3 - "$TMPDIR/font17.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "switch wrap geometry"
import re, sys
def rows(path):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith("SETTINGS_APPEARANCE "):
            out.append(dict((k, int(v)) for k, v in
                            re.findall(r"(\w+)=(-?\d+)", l)))
    return out
f = rows(sys.argv[1])
assert f, "no SETTINGS_APPEARANCE log (font17)"
for r in f:
    # Extra height is exactly the wrapped lines beyond
    # the first; the layout gap to the next row's first
    # line equals the single-line row gap (pitch-extra
    # is the form pitch, less one line height).
    assert r["switch_extra"] == (r["switch_lines"] - 1) * r["switch_lh"], r
    assert r["switch_gap"] == r["switch_pitch"] - r["switch_block"], r
    assert r["switch_gap"] == (r["switch_pitch"] - r["switch_extra"]) - r["switch_lh"], r
    assert r["switch_gap"] >= 20, r
at = lambda w: [r for r in f if r["w"] == w][-1]
r800, r480 = at(800), at(480)
# 800/font17: labels whole on one line, no extra shift.
assert r800["switch_lines"] == 1 and r800["switch_extra"] == 0, r800
# 480 rail: labels wrap and rows below shift by a line.
assert r480["switch_lines"] == 2 and r480["switch_extra"] == r480["switch_lh"] > 0, r480
d = rows(sys.argv[2])
assert d, "no SETTINGS_APPEARANCE log (dark)"
rd = [r for r in d if r["w"] == 800][-1]
assert rd["switch_lines"] == 1 and rd["switch_extra"] == 0, rd
print("GUI_SWITCH_WRAP_OK font17_800=%s font17_480=%s dark=%s" % (r800, r480, rd))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V239_PROOF_OK shots=7"
