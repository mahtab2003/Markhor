#!/bin/sh
# v244-proof.sh — Time Zone modal preview-column text
# overlap at font20/480 (STATUS v0.0.243 honest gap,
# pre-existing): the generic host-picker preview in
# paint_modal_preview advanced by fixed offsets
# (label +64, sample one card_row_height) regardless
# of wrapped height, and the detail block was not
# bounded by the body, so wrapped label/sample/detail
# lines overprinted each other and the pinned caption.
# Fix: sequential advance by measured wrapped height
# (draw_text_multiline return) + spacing tokens, line
# caps derived from remaining body height.
# SETTINGS_MODAL_PREVIEW logs measured geometry.
# PREFIX=before- captures preserved pre-fix evidence
# (skips log assertions; clicks still run). Comp-off.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.244; mkdir -p "$OUT"
PREFIX="${PREFIX:-}"
# before-*.png are the preserved pre-fix evidence.
if [ -z "$PREFIX" ]; then
    for f in "$OUT"/*.png; do
        case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
    done
fi
. scripts/proof-common.sh
export HOME="$PWD/target/v244-home-$RUN_ID"
export TMPDIR="$PWD/target/v244-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V244_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$PREFIX$1')" || fail "capture $1"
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
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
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
resize_to() { # $1 width $2 label
    xdotool windowsize "$WID" "$1" 620; sleep 2; alive "$2"; win_geo
    [ "$WW" = "$1" ] || fail "$2 window width $WW != $1"
}
open_tz_modal() { # real click on the Time zone button
    GEOM=$(grep "SETTINGS_HOST_GEOM page=date-time action=modal:timezone" "$TMPDIR/settings.log" | tail -1)
    CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
    CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
    [ -n "$CX" ] && [ -n "$CY" ] || fail "no timezone geometry"
    xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
    alive "timezone click"
    grep -q "SETTINGS_MODAL open kind=timezone" "$TMPDIR/settings.log" \
        || fail "timezone modal did not open"
}

# Light font20: modal at 480 (proven defect state),
# selection moved Down twice, modal at 640.
start_session light 20
launch date-time
resize_to 480 "font20 date-time 480"
open_tz_modal
shot light-font20-timezone-modal-480.png
xdotool key Down Down; sleep 1; alive "modal down"
shot light-font20-timezone-modal-480-down.png
xdotool key Escape; sleep 1; alive "modal escape"
grep -q "SETTINGS_MODAL cancel kind=timezone" "$TMPDIR/settings.log" \
    || fail "modal escape did not cancel"
echo "GUI_TIMEZONE_MODAL_OK"
resize_to 640 "font20 date-time 640"
open_tz_modal
shot light-font20-timezone-modal-640.png
xdotool key Escape; sleep 1; alive "modal escape 640"
cp "$TMPDIR/settings.log" "$TMPDIR/light.log"
kill_pid "$APP_PID"; APP_PID=""; sleep 1
stop_session
# Dark default-font regression at normal width.
start_session dark
launch date-time
open_tz_modal
shot dark-default-timezone-modal-800.png
xdotool key Escape; sleep 1; alive "modal escape dark"
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
kill_pid "$APP_PID"; APP_PID=""; sleep 1
stop_session
if [ -z "$PREFIX" ]; then
python3 - "$TMPDIR/light.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "preview geometry"
import re, sys
def rows(path):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith("SETTINGS_MODAL_PREVIEW "):
            d = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
            d["kind"] = re.search(r"kind=([\w-]+)", l).group(1)
            out.append(d)
    return out
light, dark = rows(sys.argv[1]), rows(sys.argv[2])
assert light and dark, ("missing preview logs", light, dark)
for d in light + dark:
    # Sequential measured advance: every block ends
    # inside the body, above the pinned caption.
    assert d["end_off"] <= d["body_h"], d
    assert d["label_h"] > 0 and (d["detail_h"] > 0 or d["caption_detail_h"] > 0), d
    assert d["sample_h"] > 0, d  # timezone live sample
at = lambda w: [d for d in light if d["w"] == w][-1]
r480, r640 = at(480), at(640)
rd = dark[-1]
# The proven defect state: label wraps past the old
# fixed 64 offset and/or sample wraps past one row.
assert r480["label_h"] + r480["gap"] > 64 or r480["sample_h"] > r480["row_h"], r480
print("GUI_MODAL_PREVIEW_OK r480=%s r640=%s dark=%s" % (r480, r640, rd))
PYEOF
fi
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V244_PROOF_OK prefix=${PREFIX:-none} shots=4"
