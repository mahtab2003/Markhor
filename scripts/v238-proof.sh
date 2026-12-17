#!/bin/sh
# v238-proof.sh — Motion page stepper values/labels
# ellipsise at font_size 17 / 800 wide with the v237
# widened sidebar (STATUS v0.0.237 honest gap): fixed
# 110 label / 86 value boxes in a forced 2-column grid
# (cell 260 > cw/2) overflowed the content column.
# Fix: measured label/value columns (spacing_xs gaps),
# 2 columns only when two measured cells fit cw, else
# one column of 8 rows (page scrolls to the preview);
# Animation speed / Frame rate rows via segmented_row
# (measured button needs, "120 fps" whole). Default
# geometry unchanged (2 cols, cell 260, pitch 36).
# SETTINGS_MOTION logs measured geometry. States:
# light font17 800 (+ real + stepper click, scrolled
# to preview), 640, 480 rail, dark default 800.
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
OUT=docs/screenshots/v0.0.238; mkdir -p "$OUT"
# before-*.png are the preserved pre-fix evidence.
for f in "$OUT"/*.png; do
    case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
done
. scripts/proof-common.sh
export HOME="$PWD/target/v238-home-$RUN_ID"
export TMPDIR="$PWD/target/v238-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V238_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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

# Light font17, normal width: Motion steppers whole.
start_session light 17
launch motion
grep SETTINGS_MOTION "$TMPDIR/settings.log" | tail -1 || true
shot light-font17-motion-800.png
# Real click on the Minimise + stepper (geometry log
# centre): value steps 300 -> 320 and persists.
GEOM=$(grep "SETTINGS_HOST_GEOM page=motion action=host:motion-dur:minimise_animation_ms:+" "$TMPDIR/settings.log" | tail -1)
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
[ -n "$CX" ] && [ -n "$CY" ] || fail "no minimise + geometry"
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
alive "stepper click"
grep -q "minimise_animation_ms = 320" "$CFG/metrics.toml" \
    || fail "stepper click did not persist 320: $(cat "$CFG/metrics.toml" 2>/dev/null)"
shot light-font17-motion-stepped-800.png
# Wheel the content down: note + live preview reachable.
xdotool mousemove $((WX + 550)) $((WY + 300))
i=0; while [ $i -lt 8 ]; do xdotool click 5; sleep 0.3; i=$((i+1)); done
sleep 1; alive "content scroll"
shot light-font17-motion-scrolled.png
# Narrower: 640, then 480 icon rail.
xdotool windowsize "$WID" 640 620; sleep 2; alive "font17 640"; win_geo
[ "$WW" = "640" ] || fail "window width $WW != 640"
shot light-font17-motion-640.png
xdotool windowsize "$WID" 480 520; sleep 2; alive "font17 480"; win_geo
[ "$WW" = "480" ] || fail "window width $WW != 480"
shot light-font17-motion-480-rail.png
cp "$TMPDIR/settings.log" "$TMPDIR/font17.log"
stop_session
# Dark default-font regression at normal width.
start_session dark
launch motion
grep SETTINGS_MOTION "$TMPDIR/settings.log" | tail -1 || true
shot dark-default-motion-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
python3 - "$TMPDIR/font17.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "motion stepper geometry"
import re, sys
def rows(path, tag):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith(tag + " "):
            out.append(dict((k, int(v)) for k, v in
                            re.findall(r"(\w+)=(-?\d+)", l)))
    return out
f = rows(sys.argv[1], "SETTINGS_MOTION")
assert f, "no SETTINGS_MOTION log (font17)"
at = lambda w: [r for r in f if r["w"] == w][-1]
for w in (800, 640, 480):
    r = at(w)
    # Longest label + widest value whole, grid inside cw.
    assert r["label_w"] <= r["label_col"], r
    assert r["value_w"] <= r["value_box"], r
    assert r["end"] <= r["cw"], r
    assert r["cols"] == 1 and r["rows"] == 8, r
r800 = at(800)
# Frame-rate button whole at font17/800, row inside cw.
assert r800["frame_btn"] >= r800["frame_ink"], r800
assert r800["frame_end"] <= r800["cw"], r800
d = rows(sys.argv[2], "SETTINGS_MOTION")
assert d, "no SETTINGS_MOTION log (dark)"
rd = [r for r in d if r["w"] == 800][-1]
# Default font: geometry exactly as before the fix.
assert (rd["cols"], rd["cell"], rd["label_col"], rd["value_box"],
        rd["pitch"], rd["rows"], rd["frame_btn"], rd["frame_end"]) == \
       (2, 260, 109, 87, 36, 4, 76, 444), rd
assert rd["label_w"] <= rd["label_col"] and rd["value_w"] <= rd["value_box"], rd
print("GUI_MOTION_STEPPERS_OK font17=%s dark=%s" % (r800, rd))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V238_PROOF_OK shots=6"
