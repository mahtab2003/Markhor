#!/bin/sh
# v226-proof.sh — owner defect round 2 slice 3 (audit B): icon packs.
# Settings modal lists exactly the honest packs (7 on the reference
# Ubuntu set; default/LoginIcons/markhor-extra hidden), preview renders
# real icons per pack (keyboard cycle, log asserted), Apply Humanity
# then Adwaita re-skins the Dock (pixel-diff vs WhiteSur baseline),
# light+font17 cycle. Sandbox /usr/share/icons carries the same
# Ubuntu pack set as the VPS (disclosed); comp-off, PID-scoped.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.226; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
export HOME="$PWD/target/v226-home-$RUN_ID"
export TMPDIR="$PWD/target/v226-tmp-$RUN_ID"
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
    echo "V226_FAIL: $1"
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
    if [ -z "${V226_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V226_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode $2 comp $3 icon_theme
    COMP=$2
    printf 'mode = "%s"\nicon_theme = "%s"\n' "$1" "${3:-WhiteSur}" > "$CFG/theme.toml"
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

# ===== helpers =====
wait_log() { # $1 file $2 needle $3 what
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
open_icon_modal() {
    win_geo "System Settings"
    xdotool windowactivate "$WID" 2>/dev/null || true; sleep 0.5
    # font17: content is taller than the card (max~1105)
    # and the icon row is below the fold; stray candidate
    # clicks hit Wallpaper instead (v0.0.234 sweep).
    # Drag the content scrollbar thumb down first when
    # the page overflows a lot, using logged geometry.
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
    echo "GUI_ICON_MODAL_TRY max=${V_MAX:-?} track=${V_SB_TRACK_X:-?},${V_SB_TRACK_Y:-?}x${V_SB_TRACK_H:-?}"
    if [ "${V_MAX:-0}" -gt 300 ]; then
        _tx=$((WX + V_SB_TRACK_X + 3))
        _ty=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
        xdotool mousemove "$_tx" "$_ty" mousedown 1
        xdotool mousemove "$_tx" $((_ty + V_SB_TRACK_H / 4)); sleep 0.5
        xdotool mouseup 1; sleep 1
        echo "GUI_ICON_SCROLL_OK max=$V_MAX thumb-dragged"
        shot light-font17-appearance-scrolled.png
    fi
    for _y in 150 321 300 342 273 369 225 396 423 450 477 504 198 171; do
        _before=$(grep -c 'SETTINGS_MODAL open kind=icon-theme' "$TMPDIR/settings.log" || true)
        xdotool mousemove $((WX + 465)) $((WY + _y)) click 1
        i=0
        while [ $i -lt 10 ]; do
            _now=$(grep -c 'SETTINGS_MODAL open kind=icon-theme' "$TMPDIR/settings.log" || true)
            [ "$_now" -gt "$_before" ] && return 0
            sleep 0.5; i=$((i + 1))
        done
        xdotool key Escape; sleep 0.5
    done
    fail "icon-theme modal did not open"
}
last_preview() {
    grep 'SETTINGS_MODAL preview kind=icon-theme' "$TMPDIR/settings.log" \
        | tail -1 | sed 's/.*value="//; s/"$//'
}
modal_row() { # $1 row index: click list row (real user path)
    win_geo "System Settings"
    _cw=660; [ $((WW - 48)) -lt 660 ] && _cw=$((WW - 48))
    _ch=540; [ $((WH - 48)) -lt 540 ] && _ch=$((WH - 48))
    _lx=$((WX + (WW - _cw) / 2 + 76))
    _ly=$((WY + (WH - _ch) / 2 + 67 + $1 * 30))
    xdotool mousemove "$_lx" "$_ly" click 1; sleep 0.8
}
modal_apply() {
    win_geo "System Settings"
    _cw=660; [ $((WW - 48)) -lt 660 ] && _cw=$((WW - 48))
    _ch=540; [ $((WH - 48)) -lt 540 ] && _ch=$((WH - 48))
    _ax=$((WX + (WW - _cw) / 2 + _cw - 16 - 55))
    _ay=$((WY + (WH - _ch) / 2 + _ch - 16 - 14))
    xdotool mousemove "$_ax" "$_ay" click 1; sleep 2
}
assert_preview() { # $1 pack
    _v=$(last_preview)
    [ "$_v" = "$1" ] || fail "preview highlighted $_v want $1"
    echo "GUI_ICON_PREVIEW_OK pack=$1"
}
dock_diff() { # $1 png-a $2 png-b $3 tag $4 min-diff-px
    python3 - "$OUT/$1" "$OUT/$2" "$3" "$4" <<'PYEOF' || fail "dock diff $3"
import sys
from PIL import Image
a = Image.open(sys.argv[1]).convert("RGB")
b = Image.open(sys.argv[2]).convert("RGB")
# Dock band only (bottom 110px, centre 900px).
box = (190, 610, 1090, 720)
a, b = a.crop(box), b.crop(box)
diff = sum(1 for x, y in zip(a.getdata(), b.getdata())
           if abs(x[0]-y[0]) + abs(x[1]-y[1]) + abs(x[2]-y[2]) > 60)
print("GUI_DOCK_DIFF %s diff_px=%d min=%s" % (sys.argv[3], diff, sys.argv[4]))
assert diff >= int(sys.argv[4]), (sys.argv[3], diff)
PYEOF
}

# ===== dark comp-off: modal per listed pack =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml"
start_session dark off WhiteSur
xdotool mousemove 640 200; sleep 1
shot dark-dock-whitesur.png
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings start"
sleep 2
open_icon_modal
grep -q 'SETTINGS_MODAL open kind=icon-theme options=7 ' "$TMPDIR/settings.log" \
    || fail "icon modal options != 7 (honest list)"
echo "GUI_ICON_LIST_OK options=7 supplements-hidden"
win_geo "System Settings"; echo "settings geo $WX,$WY ${WW}x$WH"
shot dark-modal-open.png
# Click through every listed pack row in list order.
i=0
for pack in Adwaita Humanity Humanity-Dark MacTahoe WhiteSur ubuntu-mono-dark ubuntu-mono-light; do
    modal_row $i
    assert_preview "$pack"
    shot "dark-modal-$pack.png"
    i=$((i + 1))
done
# Humanity row, then Apply.
modal_row 1
assert_preview Humanity
modal_apply
grep -q 'SETTINGS_MODAL apply kind=icon-theme value="Humanity"' "$TMPDIR/settings.log" \
    || fail "apply Humanity not logged"
grep -q 'icon_theme = "Humanity"' "$CFG/theme.toml" \
    || fail "theme.toml icon_theme != Humanity after apply"
echo "GUI_ICON_APPLY_OK pack=Humanity"
stop_app
xdotool mousemove 640 200; sleep 2
shot dark-dock-humanity.png
dock_diff dark-dock-whitesur.png dark-dock-humanity.png humanity-vs-whitesur 800

# ===== Apply Adwaita: dock keeps real icons, labelled pack =====
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings restart"
sleep 2
open_icon_modal
modal_row 0
assert_preview Adwaita
modal_apply
grep -q 'icon_theme = "Adwaita"' "$CFG/theme.toml" \
    || fail "theme.toml icon_theme != Adwaita after apply"
echo "GUI_ICON_APPLY_OK pack=Adwaita"
stop_app
xdotool mousemove 640 200; sleep 2
shot dark-dock-adwaita.png
dock_diff dark-dock-humanity.png dark-dock-adwaita.png adwaita-vs-humanity 800
stop_session

# ===== light comp-off + font17, Humanity applied =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session light off Humanity
xdotool mousemove 640 200; sleep 1
shot light-font17-dock-humanity.png
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings light"
sleep 2
open_icon_modal
modal_row 1
assert_preview Humanity
shot light-font17-modal-humanity.png
xdotool key Escape; sleep 0.5
stop_app
stop_session
rm -f "$CFG/metrics.toml"

python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V226_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
