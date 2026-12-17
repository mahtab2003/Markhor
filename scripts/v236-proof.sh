#!/bin/sh
# v236-proof.sh — font17 label ellipsising on Settings
# Appearance rows (STATUS v234/v235 honest gap). At
# font_size 17 the Wallpaper change-button label and
# the long switch-row labels ("Mac-style icons for
# Linux apps") ellipsised instead of reflowing. Fix:
# Appearance rows stack/wrap token-driven (existing
# label_control_gap/spacing tokens, no new tokens) so
# every label paints whole; SETTINGS_APPEARANCE logs
# measured label need vs painted width per row.
# States: light font17 800 top+scrolled, light font17
# 480 (rail) top+scrolled, dark default-font 800
# regression. Comp-off (owner config).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.236; mkdir -p "$OUT"
# before-*.png are the preserved pre-fix evidence.
for f in "$OUT"/*.png; do
    case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
done
. scripts/proof-common.sh
export HOME="$PWD/target/v236-home-$RUN_ID"
export TMPDIR="$PWD/target/v236-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V236_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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

# Light font17, normal width.
start_session light 17
launch appearance
shot light-font17-appearance-800.png
# Narrow to rail width (scroll still at top).
xdotool windowsize "$WID" 480 520; sleep 2; alive "font17 480"; win_geo
[ "$WW" = "480" ] || fail "window width $WW != 480"
shot light-font17-appearance-480.png
scroll_down 4; alive "font17 480 mid-scroll"
shot light-font17-appearance-480-switches.png
scroll_down; alive "font17 480 scrolled"
shot light-font17-appearance-480-scrolled.png
# Widen back; scroll offset retained/clamped.
xdotool windowsize "$WID" 800 620; sleep 2; alive "font17 rewiden"; win_geo
shot light-font17-appearance-800-scrolled.png
grep SETTINGS_LINES "$TMPDIR/settings.log" | tail -1 || true
grep SETTINGS_APPEARANCE "$TMPDIR/settings.log" | tail -3 || true
# Every logged Appearance state must paint labels whole:
# wp_need<=wp_avail and switch_need<=switch_avail
# (avail accounts for wrap/stack reflow).
python3 - "$TMPDIR/settings.log" <<'PYEOF' || fail "appearance label geometry"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_APPEARANCE "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no SETTINGS_APPEARANCE log"
for r in rows:
    assert r["wp_need"] <= r["wp_avail"], r
    # Switch label whole on one line, or wrapped to
    # exactly 2 lines inside the row pitch.
    assert r["switch_need"] <= r["switch_avail"] \
        or r["switch_lines"] == 2, r
    assert r["themes_need"] <= r["themes_avail"], r
    assert r["label_need"] <= r["label_avail"], r
print("GUI_FONT17_LABELS_OK states=%d" % len(rows), rows[-1])
PYEOF
stop_session
# Dark default-font regression at normal width.
start_session dark
launch appearance
shot dark-appearance-800.png
grep SETTINGS_APPEARANCE "$TMPDIR/settings.log" | tail -1 || true
stop_session
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V236_PROOF_OK shots=6"
