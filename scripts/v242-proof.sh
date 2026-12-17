#!/bin/sh
# v242-proof.sh — Appearance "… — change" buttons
# (Mode / Font / Icon theme) ellipsise at 640 px /
# font20 (STATUS v0.0.241 honest gap: "640 Icon theme
# button still ellipsises"): the button was clamped to
# the label-column remainder (cw - loff), so a long
# legitimately-installed icon theme name ("WhiteSur
# Dark Rounded", seeded as a user icon theme with an
# index.theme Name=) truncated. Fix: same stacking
# pattern as the v0.0.236 Wallpaper row — when the
# measured label need exceeds the column remainder,
# the button stacks full-content-width under its
# label row instead of ellipsising.
# SETTINGS_CHANGE_ROW logs measured need/avail/btn_w
# per row. Also captures the remaining fixed-offset
# switch pages (Mouse/Network/Bluetooth/Sound/
# Date & Time) at font20/480 as evidence their short
# labels fit one line / host switches are absent in
# the sandbox. Comp-off (owner config).
# PREFIX=before- captures preserved pre-fix evidence
# (skips the change-row log assertions + click).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.242; mkdir -p "$OUT"
PREFIX="${PREFIX:-}"
# before-*.png are the preserved pre-fix evidence.
if [ -z "$PREFIX" ]; then
    for f in "$OUT"/*.png; do
        case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
    done
fi
. scripts/proof-common.sh
export HOME="$PWD/target/v242-home-$RUN_ID"
export TMPDIR="$PWD/target/v242-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor" "$TMPDIR/run" \
  "$HOME/.local/share/icons/WhiteSurDarkRounded"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
# A legitimately installed user icon theme with a long
# display name (index.theme Name= is what the button
# shows via theme_friendly).
printf '[Icon Theme]\nName=WhiteSur Dark Rounded\nComment=Seeded long-name theme\nDirectories=48x48/apps\n\n[48x48/apps]\nSize=48\nType=Fixed\n' \
  > "$HOME/.local/share/icons/WhiteSurDarkRounded/index.theme"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V242_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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
    printf 'mode = "%s"\nicon_theme = "WhiteSurDarkRounded"\n' "$1" > "$CFG/theme.toml"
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

# Light font20: Appearance at 800/640/480 (640 is the
# pinch: full sidebar + narrow content), then the
# remaining fixed-offset switch pages at 480.
start_session light 20
launch appearance
shot light-font20-appearance-800.png
resize_to 640 "font20 appearance 640"
shot light-font20-appearance-640.png
grep SETTINGS_CHANGE_ROW "$TMPDIR/settings.log" | tail -6 || true
if [ -z "$PREFIX" ]; then
    # Real click on the stacked Mode button at 640
    # (visible above the fold): modal must open.
    GEOM=$(grep "SETTINGS_HOST_GEOM page=appearance action=modal:mode" "$TMPDIR/settings.log" | tail -1)
    CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
    CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
    [ -n "$CX" ] && [ -n "$CY" ] || fail "no mode geometry"
    xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
    alive "mode click"
    shot light-font20-appearance-640-mode-modal.png
    xdotool key Escape; sleep 1; alive "modal escape"
    echo "GUI_MODE_MODAL_OK"
    # Scroll the Icon theme row into view and shoot it.
    xdotool mousemove $((WX + 450)) $((WY + 300))
    i=0; while [ $i -lt 3 ]; do xdotool click 5; sleep 0.3; i=$((i+1)); done
    sleep 1; alive "appearance scroll"
    shot light-font20-appearance-640-scrolled.png
fi
resize_to 480 "font20 appearance 480"
shot light-font20-appearance-480.png
cp "$TMPDIR/settings.log" "$TMPDIR/appearance.log"
kill_pid "$APP_PID"; APP_PID=""; sleep 1
for page in mouse network bluetooth sound date-time; do
    launch "$page"
    resize_to 480 "font20 $page 480"
    shot "light-font20-$page-480.png"
    kill_pid "$APP_PID"; APP_PID=""; sleep 1
done
stop_session
# Dark default-font regression at normal width (short
# WhiteSur name via default theme would need a second
# seed; long name at default font must also fit).
start_session dark
launch appearance
shot dark-default-appearance-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
if [ -z "$PREFIX" ]; then
python3 - "$TMPDIR/appearance.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "change row geometry"
import re, sys
def rows(path):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith("SETTINGS_CHANGE_ROW "):
            d = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
            d["row"] = re.search(r"row=([\w-]+)", l).group(1)
            out.append(d)
    return out
app, dark = rows(sys.argv[1]), rows(sys.argv[2])
assert app and dark, "no SETTINGS_CHANGE_ROW log"
for d in app + dark:
    # The button is never narrower than the measured
    # label need (no ellipsis), and stacking happens
    # exactly when the column remainder cannot fit it.
    assert d["btn_w"] >= d["need"], d
    assert d["stacked"] == (1 if d["orig_need"] > d["avail"] else 0), d
    assert d["btn_w"] <= d["cw"], d
icon = [d for d in app if d["row"] == "icon-theme"]
at = lambda w: [d for d in icon if d["w"] == w][-1]
r800, r640, r480 = at(800), at(640), at(480)
assert r640["stacked"] == 1 and r640["orig_need"] > r640["avail"], r640
rd = [d for d in dark if d["row"] == "icon-theme"][-1]
assert rd["stacked"] == 0, rd
print("GUI_CHANGE_ROW_OK icon800=%s icon640=%s icon480=%s dark=%s"
      % (r800, r640, r480, rd))
PYEOF
fi
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V242_PROOF_OK prefix=${PREFIX:-none} shots=11"
