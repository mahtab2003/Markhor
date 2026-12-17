#!/bin/sh
# widgets-toggle-proof.sh — owner order 2026-12-17: "add
# options in settings to disable / enable desktop widgets".
# Settings -> Desktop & Dock -> Desktop Widgets: a master
# switch plus one switch per card (Clock, Calendar, Weather,
# Reminders, Up Next), writing widgets.toml through the shared
# markhor_core::widgets model that markhor-widgets polls live.
#
# Proved with REAL clicks on the logged switch centres, never
# by editing the file behind the GUI's back (except seeding
# the large-text run): missing file = Clock + Calendar, master
# off = zero widget windows with the selection kept, a card
# chosen while off appears when the master returns, a card
# switched off/on returns to its canonical stack place, and
# master-off survives a full session restart. Widget presence
# is counted from the X window tree (markhor-widget-<kind>),
# not from logs alone. Dark comp-off (owner RDP config) at the
# default size, then light font20 at 640 wide.
# PID-scoped cleanup only; cleanup paths are explicit guarded
# temp dirs (never a home directory).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT="${WIDGETS_PROOF_OUT:-docs/screenshots/widgets-toggle}"
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/widgets-toggle-home-$RUN_ID"
PROOF_TMP="$PWD/target/widgets-toggle-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/widgets-toggle-home-*|"$PWD"/target/widgets-toggle-tmp-*) rm -rf "$1" ;;
        *) echo "WIDGETS_FAIL: refusing cleanup of '$1'"; exit 1 ;;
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
CFG="$PROOF_HOME/.config/markhor"; SW=1280; SH=720
fail() {
    echo "WIDGETS_FAIL: $1"
    echo "--- widgets.toml:"; cat "$CFG/widgets.toml" 2>/dev/null || echo "(missing)"
    echo "--- settings.log tail:"; tail -25 "$PROOF_TMP/settings.log" 2>/dev/null || true
    echo "--- session.log widgets:"; grep -i widget "$PROOF_TMP/session.log" 2>/dev/null | tail -15 || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""
cleanup() {
    kill_pid "$APP_PID"
    if [ -n "$SES_PID" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${WIDGETS_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "WIDGETS_KEEP tmp=$PROOF_TMP home=$PROOF_HOME"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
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
    : > "$PROOF_TMP/session.log"
    markhor-session >"$PROOF_TMP/session.log" 2>&1 & SES_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SESSION_STARTED "$PROOF_TMP/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SESSION_STARTED "$PROOF_TMP/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    kill_pid "$APP_PID"; APP_PID=""
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
launch_settings() {
    : > "$PROOF_TMP/settings.log"
    markhor-settings --page desktop-dock >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SETTINGS_WIDGETS_GEOM "$PROOF_TMP/settings.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SETTINGS_WIDGETS_GEOM "$PROOF_TMP/settings.log" || fail "settings widgets section never painted"
    sleep 1; win_geo
    # Keep the right-hand widget stack in frame beside Settings.
    xdotool windowmove "$WID" 24 56 2>/dev/null || true; sleep 1; win_geo
}
# Wheel the content pane to its end (clamped by the app), so
# the Desktop Widgets section below Hot Edges is in view.
scroll_to_end() {
    win_geo
    xdotool mousemove $((WX + WW / 2)) $((WY + WH / 2))
    i=0; while [ $i -lt 14 ]; do xdotool click 5; sleep 0.2; i=$((i+1)); done
    sleep 1; win_geo
    grep SETTINGS_CONTENT_SCROLL "$PROOF_TMP/settings.log" | tail -1 || true
    grep SETTINGS_WIDGETS_GEOM "$PROOF_TMP/settings.log" | tail -1 || true
}
click_action() { # $1 action — real click on the logged centre
    win_geo
    GEOM=$(grep "SETTINGS_HOST_GEOM page=desktop-dock action=$1 " "$PROOF_TMP/settings.log" | tail -1)
    [ -n "$GEOM" ] || fail "no geometry for $1"
    CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9-]*\).*/\1/p')
    CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9-]*\).*/\1/p')
    [ -n "$CX" ] && [ -n "$CY" ] || fail "bad geometry for $1: $GEOM"
    [ "$CY" -ge 0 ] && [ "$CY" -lt "$WH" ] || fail "$1 centre y=$CY outside window h=$WH (scroll?)"
    echo "WIDGETS_CLICK $1 centre=$CX,$CY window=$WX,$WY ${WW}x$WH"
    xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 1
    kill -0 "$APP_PID" 2>/dev/null || fail "settings died on $1"
}
# Widget card windows actually on the X tree, sorted, comma list.
widget_windows() {
    xwininfo -root -tree 2>/dev/null \
        | sed -n 's/.*"markhor-widget-\([a-z]*\)".*/\1/p' | sort | tr '\n' ',' | sed 's/,$//'
}
wait_widgets() { # $1 expected sorted list $2 label
    i=0
    while [ $i -lt 40 ]; do
        [ "$(widget_windows)" = "$1" ] && break
        sleep 0.5; i=$((i+1))
    done
    GOT=$(widget_windows)
    echo "WIDGETS_WINDOWS $2 expected=[$1] got=[$GOT]"
    [ "$GOT" = "$1" ] || fail "$2: widget windows [$GOT] != [$1]"
}
cfg_has() { grep -q "$1" "$CFG/widgets.toml" || fail "widgets.toml missing '$1'"; }
check_geom() { # $1 label — switch inside the card, token rhythm
    python3 - "$PROOF_TMP/settings.log" "$1" <<'PYEOF' || fail "widgets geometry $1"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_WIDGETS_GEOM "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)(?:\s|$)", l)))
assert rows, "no SETTINGS_WIDGETS_GEOM"
g = rows[-1]
assert g["switch_end"] <= g["cw"], ("switch leaves card", g)
assert g["label_max"] > 0, g
assert g["heading_y"] < g["master_y"] < g["first_y"] <= g["last_y"] < g["note_y"], g
# Five card rows: at least four token pitches first->last,
# master at least one pitch above the first card (wrap extra
# only ever adds).
assert g["first_y"] - g["master_y"] >= g["pitch"], g
assert g["last_y"] - g["first_y"] >= 4 * g["pitch"], g
print("GUI_WIDGETS_GEOM_OK %s w=%d cw=%d pitch=%d master=%d first=%d last=%d note=%d switch_end=%d label_max=%d extra=%d"
      % (sys.argv[2], g["w"], g["cw"], g["pitch"], g["master_y"],
         g["first_y"], g["last_y"], g["note_y"], g["switch_end"],
         g["label_max"], g["extra"]))
PYEOF
}

# ===== A: dark comp-off, NO widgets.toml (historical default) =====
rm -f "$CFG/widgets.toml"
start_session dark
wait_widgets "calendar,clock" "default-no-file"
launch_settings
scroll_to_end
check_geom "dark-default"
shot dark-compoff-widgets-on.png

# ---- master OFF: every card window goes, selection kept ----
click_action "widgets:enabled"
cfg_has 'enabled = false'
grep -q "SETTINGS_WIDGETS enabled=false selected=clock,calendar effective=$" \
    "$PROOF_TMP/settings.log" || fail "master-off log/selection"
wait_widgets "" "master-off"
shot dark-compoff-widgets-off.png
echo "GUI_WIDGETS_MASTER_OFF_OK windows=0 selection=clock,calendar"

# ---- choose Weather while off: saved, still no windows ----
click_action "widgets:kind:weather"
grep -q "SETTINGS_WIDGETS enabled=false selected=clock,calendar,weather effective=$" \
    "$PROOF_TMP/settings.log" || fail "weather-while-off selection"
wait_widgets "" "weather-chosen-while-off"

# ---- master ON: the kept + newly chosen cards appear live ----
click_action "widgets:enabled"
cfg_has 'enabled = true'
wait_widgets "calendar,clock,weather" "master-back-on"
shot dark-compoff-widgets-on-again.png
echo "GUI_WIDGETS_MASTER_ON_OK windows=clock,calendar,weather live"

# ---- per-card: Clock off, then on (canonical place, not last) ----
click_action "widgets:kind:clock"
wait_widgets "calendar,weather" "clock-off"
click_action "widgets:kind:clock"
wait_widgets "calendar,clock,weather" "clock-back-on"
grep -q "SETTINGS_WIDGETS enabled=true selected=clock,calendar,weather" \
    "$PROOF_TMP/settings.log" || fail "clock did not return to the top of the stack"
echo "GUI_WIDGETS_PER_CARD_OK clock off/on order=clock,calendar,weather"

# ---- master off again, then a full session restart ----
click_action "widgets:enabled"
wait_widgets "" "off-before-relogin"
stop_session
start_session dark
wait_widgets "" "off-after-relogin"
cfg_has 'enabled = false'
shot dark-compoff-widgets-off-after-relogin.png
echo "GUI_WIDGETS_PERSISTENCE_OK master-off survives session restart"
stop_session

# ===== B: light font20, 640 wide (large text / narrow) =====
printf 'enabled = true\nwidgets = ["clock", "calendar", "weather", "reminders", "upnext"]\n' \
    > "$CFG/widgets.toml"
start_session light 20
launch_settings
xdotool windowsize "$WID" 640 620; sleep 2; win_geo
[ "$WW" = "640" ] || fail "window width $WW != 640"
scroll_to_end
check_geom "light-font20-640"
shot light-font20-widgets-640.png
kill -0 "$APP_PID" 2>/dev/null || fail "settings died at font20/640"
grep -q panicked "$PROOF_TMP/settings.log" && fail "settings panicked at font20/640"
echo "GUI_WIDGETS_LARGE_TEXT_OK font20 640 switch inside card"
stop_session

echo "WIDGETS_TOGGLE_PROOF_OK shots=$OUT"
ls "$OUT"
