#!/bin/sh
# v234-proof.sh — owner round 2 final sweep fixes:
# (1) Settings Appearance panicked (clamp min>max on the
#     wallpaper change button) at narrow widths — resize
#     480/400 comp-off dark + light font17, assert alive,
#     no panic, screenshot each.
# (2) Login Items: gnome-keyring hidden reason is honest
#     ("no Secret Service yet", not "replaced"),
#     and toggling a hidden item writes no shadow and
#     logs SETTINGS_LOGIN_ITEM_HIDDEN. Fixture autostart
#     entry in the proof HOME (disclosed).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.234; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v234-home-$RUN_ID"
export TMPDIR="$PWD/target/v234-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.config/autostart" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf '[Desktop Entry]\nType=Application\nName=GNOME Keyring\nExec=gnome-keyring-daemon --start\n' \
  > "$HOME/.config/autostart/gnome-keyring.desktop"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V234_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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

# Dark comp-off (owner path): narrow Appearance.
start_session dark
launch appearance
shot dark-appearance-default.png
for w in 480 400; do
    xdotool windowsize "$WID" $w 420; sleep 2; alive "dark narrow $w"; win_geo
    echo "GUI_NARROW_APPEARANCE_OK dark w=$WW"
    shot "dark-appearance-narrow-$w.png"
done
kill_pid "$APP_PID"; APP_PID=""; sleep 1
# Login Items hidden toggle: click the switch row area
# (first row; switch at right edge of the card).
launch login-items
shot dark-login-items.png
win_geo
_before=$(md5sum "$HOME/.config/autostart/gnome-keyring.desktop" | cut -d' ' -f1)
# Switch sits after the label, not at the card edge
# (measured from the proof screenshot: rel ~577,90).
for _x in 577 560 595 540 615; do
    xdotool mousemove $((WX + _x)) $((WY + 90)) click 1; sleep 0.6
    grep -q SETTINGS_LOGIN_ITEM_HIDDEN "$TMPDIR/settings.log" && break
done
grep -q "SETTINGS_LOGIN_ITEM_HIDDEN gnome-keyring.desktop no Secret Service yet" \
    "$TMPDIR/settings.log" || fail "hidden login item toggle not guarded/honest"
_after=$(md5sum "$HOME/.config/autostart/gnome-keyring.desktop" | cut -d' ' -f1)
[ "$_before" = "$_after" ] || fail "hidden toggle wrote a shadow"
echo "GUI_LOGIN_ITEM_HIDDEN_OK reason-honest no-shadow-write"
alive "login-items"
stop_session
# Light font17 narrow Appearance.
start_session light 17
launch appearance
xdotool windowsize "$WID" 480 420; sleep 2; alive "light font17 narrow"; win_geo
echo "GUI_NARROW_APPEARANCE_OK light-font17 w=$WW"
shot light-font17-appearance-narrow-480.png
stop_session
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V234_PROOF_OK shots=5"
