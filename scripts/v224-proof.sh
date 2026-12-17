#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v224-proof.sh — owner defect round 2 slice 1:
# (1) Scrollbar thumb drag / track click was painted but
#     unwired on Settings main content (drag explicitly
#     deferred, paint ignored scrollbar_visibility),
#     Settings selection modal (press selected the row
#     under the thumb), app menus, panel dropdowns, and
#     Control Hub had no thumb at all. All now share
#     markhor-appkit scrollbar_thumb/drag/click + visibility.
# (2) Moonlight Up/Down were hardcoded evdev keycodes
#     111/116 — dead on the owner's RDP keymap. Now
#     keysym decode via the server keymap (refreshed on
#     show), grab status logged, unmatched keys logged.
# (3) Dock icons sat a bit upward (group centred, dot
#     row all below): resting top biased +2 px comp-off
#     / +1 px comp-on (dot-row token derived).
# Gate: real xdotool press-move-release drags + track
# clicks asserting offset changes on every surface,
# remapped-keymap Moonlight (Up on keycode 200, KP_Down
# on 201, evdev 111 no longer Up), Dock geometry at
# icon 48/54 comp-off + comp-on, dark comp-off (owner
# path) + light + font17 screenshots. Wi-Fi list seeded
# via an nmcli PATH shim (20 networks) + a user-namespace
# tmpfs /sys/class/net/wlan0 (the VM has no wireless
# iface, so the tile is honestly Unavailable without it;
# real markhor-control code path, shims disclosed).
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.224; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
export HOME="$PWD/target/v224-home-$RUN_ID"
export TMPDIR="$PWD/target/v224-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor/notes" "$HOME/.local/share/applications" \
  "$TMPDIR/run" "$TMPDIR/bin"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
# xdg-open shim records Moonlight activation.
cat > "$TMPDIR/bin/xdg-open" <<EOF
#!/bin/sh
echo "\$@" >> "$TMPDIR/xdg-open.log"
EOF
# nmcli shim: 20 Wi-Fi networks for the Control Hub list.
cat > "$TMPDIR/bin/nmcli" <<'EOF'
#!/bin/sh
i=1
while [ $i -le 20 ]; do
  printf 'no:Net%02d:%d:WPA2\n' "$i" $((100 - i))
  i=$((i + 1))
done
EOF
chmod +x "$TMPDIR/bin/xdg-open" "$TMPDIR/bin/nmcli"
export PATH="$TMPDIR/bin:$PATH"
python3 - <<'PYEOF' || { echo "V224_FAIL seed"; exit 1; }
import json, os
home = os.environ["HOME"]
# Contacts: 40 groups (long panel/context menus).
groups = [{"name": "Group %02d" % i, "members": []} for i in range(1, 41)]
groups[0]["members"] = ["c-ada"]
contacts = [
    {"id": "c-ada", "first": "Ada", "last": "Lovelace", "phones": ["555-0102"],
     "emails": [], "address": "", "birthday": "", "org": "", "notes": ""},
    {"id": "c-zulu", "first": "Zulu", "last": "Zed", "phones": ["555-0140"],
     "emails": [], "address": "", "birthday": "", "org": "", "notes": ""},
]
json.dump({"groups": groups, "sort": "first", "contacts": contacts},
          open(os.path.join(home, ".local/share/markhor/contacts.json"), "w"))
# Moonlight "zqx": 6 apps + 3 notes + 1 file = 10 results.
for i in range(1, 7):
    open(os.path.join(home, ".local/share/applications",
                      "zqxapp%02d.desktop" % i), "w").write(
        "[Desktop Entry]\nType=Application\nName=Zqxapp%02d\n"
        "Exec=/bin/true\nIcon=utilities-terminal\n"
        "Categories=Utility;\nTerminal=false\n" % i)
for i in range(1, 4):
    open(os.path.join(home, ".local/share/markhor/notes",
                      "zqxnote%02d.txt" % i), "w").write("note\n")
open(os.path.join(home, "Documents/zqxfile99.txt"), "w").write("file\n")
print("V224_SEED_OK groups=40 spotlight_results=10 wifi=20")
PYEOF

fail() {
    echo "V224_FAIL: $1"
    tail -25 "$TMPDIR/session.log" 2>/dev/null || true
    tail -15 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -15 "$TMPDIR/contacts.log" 2>/dev/null || true
    tail -15 "$TMPDIR/control.log" 2>/dev/null || true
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
    if [ -z "${V224_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V224_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

COMP=off
start_session() { # $1 mode $2 comp $3 icon
    COMP=$2
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$2" > "$CFG/wm.toml"
    printf 'icon_size = %s\nmagnification = true\nautohide = false\n' "$3" > "$CFG/dock.toml"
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
    kill_pid "$SES_PID"; SES_PID=""
    sleep 1
}
shot() {
    if [ "$COMP" = "on" ]; then
        sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"
    else
        # Comp-off: root GetImage (no overlay exists).
        ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
        OV_ID="$ROOT_ID" OV_W=1280 OV_H=720 OV_OUT="$TMPDIR/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
        python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==1280*720*4
Image.frombytes('RGB',(1280,720),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    fi
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
# Parse last matching log line into prefixed vars.
log_vars() { # $1 file $2 prefix $3 varprefix
    eval "$(python3 - "$1" "$2" "$3" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith(sys.argv[2]):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k, v in last.items():
    print("%s_%s=%d" % (sys.argv[3], k.upper(), v))
PYEOF
)"
}
win_geo() { # $1 name -> WX WY WW WH
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
# Real pointer drag: press at (x,y1), move in steps to y2, release.
drag_v() { # $1 x $2 y1 $3 y2
    xdotool mousemove "$1" "$2" mousedown 1; sleep 0.5
    _mid=$(( ($2 + $3) / 2 ))
    xdotool mousemove "$1" "$_mid"; sleep 0.4
    xdotool mousemove "$1" "$3"; sleep 0.5
    xdotool mouseup 1; sleep 0.8
}
check_dock() { # $1 tag $2 icon $3 top_gap $4 bottom_gap(group)
    log_vars "$TMPDIR/session.log" "DOCK_GEOMETRY " D
    python3 - "$1" "$2" "$3" "$4" "$D_ICON" "$D_TOP_GAP" "$D_BOTTOM_GAP" \
        "$D_ICON_TOP" "$D_CARD_Y" "$D_CARD_H" "$D_DOT_Y" "$D_MG" <<'PYEOF' || fail "dock geometry $1"
import sys
tag, icon, tg, bg = sys.argv[1], *map(int, sys.argv[2:5])
g_icon, top_gap, bot_gap, icon_top, card_y, card_h, dot_y, mg = map(int, sys.argv[5:])
assert g_icon == icon, (g_icon, icon)
assert (top_gap, bot_gap) == (tg, bg), (top_gap, bot_gap, tg, bg)
icon_bot_gap = (card_y + card_h) - (icon_top + icon)
dot_bot_gap = (card_y + card_h) - (dot_y + 2)
print("GUI_DOCK_OK %s icon=%d mg=%d top_gap=%d icon_bottom_gap=%d "
      "dot_bottom_gap=%d group_bottom_gap=%d" %
      (tag, icon, mg, top_gap, icon_bot_gap, dot_bot_gap, bot_gap))
PYEOF
}

# ============ dark comp-off (owner path) ============
rm -f "$CFG/metrics.toml"
start_session dark off 48
check_dock dark-comp-off-48 48 11 7
shot dark-dock-48.png
printf 'icon_size = 54\nmagnification = true\nautohide = false\n' > "$CFG/dock.toml"
sleep 2
check_dock dark-comp-off-54 54 11 7
shot dark-dock-54.png
# Magnification hover over a Dock icon centre.
DX=""; DY=""
eval "$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | python3 -c '
import re,sys
for line in re.findall(r"\"([^\"]*)\"", sys.stdin.read()):
    for part in line.split("\\n"):
        f=part.split("\\t")
        if len(f)==3 and f[0]=="files":
            print("DX=%s DY=%s" % (f[1], f[2])); raise SystemExit
')"
[ -n "$DX" ] || fail "dock centre files"
xdotool mousemove "$DX" "$DY"; sleep 1
shot dark-dock-54-magnified.png
echo "GUI_DOCK_MAG_OK centre=$DX,$DY"
xdotool mousemove 640 200; sleep 0.5

# ---- Settings content scrollbar ----
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings start"
sleep 2
win_geo "System Settings"
echo "settings at $WX,$WY ${WW}x$WH"
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
[ "$V_MAX" -gt 0 ] || fail "appearance page does not overflow (max=$V_MAX)"
[ "$V_SB_THUMB_H" -ge 28 ] || fail "content thumb geometry"
shot dark-settings-content-top.png
# Drag thumb centre down 90 px: offset must move, no jump at grab.
TX=$((WX + V_SB_TRACK_X + 3))
TY1=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
drag_v "$TX" "$TY1" $((TY1 + 90))
grep -q "SETTINGS_CONTENT_SB_DRAG_BEGIN offset=0 " "$TMPDIR/settings.log" \
    || fail "content drag begin at 0"
log_vars "$TMPDIR/settings.log" "SETTINGS_CONTENT_SB_DRAG_END " E
[ "$E_OFFSET" -gt 0 ] || fail "content drag did not scroll (offset=$E_OFFSET)"
DRAG_OFF=$E_OFFSET
shot dark-settings-content-dragged.png
echo "GUI_SETTINGS_CONTENT_DRAG_OK offset=$DRAG_OFF max=$E_MAX"
# Track click above the thumb: page back towards 0.
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
xdotool mousemove "$TX" $((WY + V_SB_TRACK_Y + 4)) click 1; sleep 1
log_vars "$TMPDIR/settings.log" "SETTINGS_CONTENT_SB_TRACK " T
[ "$T_OFFSET" -lt "$DRAG_OFF" ] || fail "content track page back ($T_OFFSET !< $DRAG_OFF)"
echo "GUI_SETTINGS_CONTENT_TRACK_OK page-back $DRAG_OFF->$T_OFFSET"
# scrollbar_click=position: track click near bottom jumps there.
printf 'scrollbar_click = "position"\n' > "$CFG/metrics.toml"
sleep 2
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
xdotool mousemove "$TX" $((WY + V_SB_TRACK_Y + V_SB_TRACK_H - 4)) click 1; sleep 1
log_vars "$TMPDIR/settings.log" "SETTINGS_CONTENT_SB_TRACK " T
# Position click is proportional: 4px above the track
# bottom lands at ~(1-4/track_h)*max, not exactly max
# (v0.0.234 sweep: 267/270 correct). Assert >=95%.
[ "$T_OFFSET" -ge $((T_MAX * 95 / 100)) ] || fail "position track jump ($T_OFFSET/$T_MAX)"
echo "GUI_SETTINGS_CONTENT_POSITION_OK offset=$T_OFFSET max=$T_MAX"
# scrollbar_visibility=when-scrolling: hidden thumb is not
# grabbable; wheel shows it; then drag works.
printf 'scrollbar_visibility = "when-scrolling"\n' > "$CFG/metrics.toml"
sleep 3
BEFORE=$(grep -c "SETTINGS_CONTENT_SB_DRAG_BEGIN" "$TMPDIR/settings.log" || true)
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
TY1=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
drag_v "$TX" "$TY1" $((TY1 - 60))
AFTER=$(grep -c "SETTINGS_CONTENT_SB_DRAG_BEGIN" "$TMPDIR/settings.log" || true)
[ "$BEFORE" = "$AFTER" ] || fail "hidden when-scrolling thumb was grabbable"
echo "GUI_SETTINGS_WHEN_SCROLLING_HIDDEN_OK begins=$AFTER"
xdotool mousemove $((WX + 500)) $((WY + 300)) click 5; sleep 0.6
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
TY1=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
drag_v "$TX" "$TY1" $((TY1 - 70))
AFTER=$(grep -c "SETTINGS_CONTENT_SB_DRAG_BEGIN" "$TMPDIR/settings.log" || true)
[ "$AFTER" -gt "$BEFORE" ] || fail "shown when-scrolling thumb not draggable"
log_vars "$TMPDIR/settings.log" "SETTINGS_CONTENT_SB_DRAG_END " E
echo "GUI_SETTINGS_WHEN_SCROLLING_SHOWN_OK offset=$E_OFFSET max=$E_MAX"
rm -f "$CFG/metrics.toml"
sleep 2
shot dark-settings-content-when-scrolling.png

# ---- Settings selection modal scrollbar ----
# Scroll content back to the top, then Font Family
# change button (client 465,225 at default metrics,
# measured from dark-settings-content-top.png).
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
xdotool mousemove "$TX" $((WY + V_SB_TRACK_Y + 4)) click 1; sleep 1
xdotool mousemove $((WX + 465)) $((WY + 225)) click 1; sleep 1
if ! grep -q "SETTINGS_MODAL_SB_GEOM" "$TMPDIR/settings.log"; then
    for _y in 273 321 177; do
        xdotool mousemove $((WX + 465)) $((WY + _y)) click 1; sleep 1
        grep -q "SETTINGS_MODAL_SB_GEOM" "$TMPDIR/settings.log" && break
        xdotool key Escape; sleep 0.5
    done
fi
grep -q "SETTINGS_MODAL_SB_GEOM" "$TMPDIR/settings.log" || fail "modal with scrollbar did not open"
log_vars "$TMPDIR/settings.log" "SETTINGS_MODAL_SB_GEOM " MB
shot dark-settings-modal-top.png
PREVIEWS_BEFORE=$(grep -c "SETTINGS_MODAL preview" "$TMPDIR/settings.log" || true)
MTX=$((WX + MB_TRACK_X + 2))
MTY1=$((WY + MB_THUMB_Y + MB_THUMB_H / 2))
drag_v "$MTX" "$MTY1" $((MTY1 + 80))
grep -q "SETTINGS_MODAL_SB_DRAG_BEGIN offset=" "$TMPDIR/settings.log" \
    || fail "modal drag begin"
log_vars "$TMPDIR/settings.log" "SETTINGS_MODAL_SB_DRAG_END " E
[ "$E_OFFSET" -gt 0 ] || fail "modal drag did not scroll (offset=$E_OFFSET)"
PREVIEWS_AFTER=$(grep -c "SETTINGS_MODAL preview" "$TMPDIR/settings.log" || true)
[ "$PREVIEWS_BEFORE" = "$PREVIEWS_AFTER" ] \
    || fail "modal thumb press selected a row (previews $PREVIEWS_BEFORE->$PREVIEWS_AFTER)"
shot dark-settings-modal-dragged.png
echo "GUI_SETTINGS_MODAL_DRAG_OK offset=$E_OFFSET max=$E_MAX sel-unchanged"
# Track click above thumb pages back.
xdotool mousemove "$MTX" $((WY + MB_TRACK_Y + 4)) click 1; sleep 1
log_vars "$TMPDIR/settings.log" "SETTINGS_MODAL_SB_TRACK " T
[ "$T_OFFSET" -lt "$E_OFFSET" ] || fail "modal track page back ($T_OFFSET !< $E_OFFSET)"
echo "GUI_SETTINGS_MODAL_TRACK_OK page-back $E_OFFSET->$T_OFFSET"
xdotool key Escape; sleep 1
stop_app

# ---- Panel dropdown + app menu (Contacts, 40 groups) ----
: > "$TMPDIR/contacts.log"
MARKHOR_CONTACTS_GEOMETRY=190,60,900,572 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/contacts.log" "CONTACTS_READY" "contacts start"
sleep 1
win_geo "Contacts"
xdotool mousemove $((WX + 120)) $((WY + 329)) click 1; sleep 1
# Panel Group menu (title ~305 at 1280 default text).
xdotool mousemove 305 14 click 1; sleep 1
log_vars "$TMPDIR/session.log" "PANEL_MENU_GEOM " P
[ "$P_MAX_SCROLL" -gt 0 ] || fail "panel Group menu does not overflow"
shot dark-panel-menu-top.png
# Thumb: card_x+card_w-10+3, thumb_y = card_y+pad(5), h from
# shared math; drag centre down 120.
PTX=$((P_CARD_X + P_CARD_W - 7))
PTH=$(python3 -c "
track=$P_VIEW_H; view=$P_VIEW_H; mx=$P_MAX_SCROLL
print(max(28, track*view//(view+mx)))")
PTY1=$((P_CARD_Y + 5 + PTH / 2))
drag_v "$PTX" "$PTY1" $((PTY1 + 120))
grep -q "PANEL_MENU_SB_DRAG_BEGIN scroll=0 " "$TMPDIR/session.log" \
    || fail "panel drag begin at 0 (menu may have dismissed)"
log_vars "$TMPDIR/session.log" "PANEL_MENU_SB_DRAG_END " E
[ "$E_SCROLL" -gt 0 ] || fail "panel drag did not scroll ($E_SCROLL)"
shot dark-panel-menu-dragged.png
echo "GUI_PANEL_MENU_DRAG_OK scroll=$E_SCROLL max=$E_MAX_SCROLL"
xdotool mousemove "$PTX" $((P_CARD_Y + 9)) click 1; sleep 1
log_vars "$TMPDIR/session.log" "PANEL_MENU_SB_TRACK " T
[ "$T_SCROLL" -lt "$E_SCROLL" ] || fail "panel track page back ($T_SCROLL !< $E_SCROLL)"
echo "GUI_PANEL_MENU_TRACK_OK page-back $E_SCROLL->$T_SCROLL"
xdotool key Escape; sleep 1
# Context menu Groups submenu drag.
xdotool mousemove $((WX + 120)) $((WY + 329)) click 3; sleep 1
grep -q "CONTACTS_MENU" "$TMPDIR/contacts.log" || fail "context menu open"
xdotool mousemove $((WX + 220)) $((WY + 329 + 122)); sleep 1
log_vars "$TMPDIR/contacts.log" "MENU_GEOM " M
[ "$M_MAX_SCROLL" -gt 0 ] || fail "submenu does not overflow"
shot dark-app-menu-top.png
MTX=$((M_CARD_X + M_CARD_W - 7))
MTH=$(python3 -c "
track=$M_VIEW_H; view=$M_VIEW_H; mx=$M_MAX_SCROLL
print(max(28, track*view//(view+mx)))")
MTY1=$((M_CARD_Y + 5 + MTH / 2))
drag_v "$MTX" "$MTY1" $((MTY1 + 120))
grep -q "MENU_SB_DRAG_BEGIN level=1 scroll=0 " "$TMPDIR/contacts.log" \
    || fail "app menu drag begin"
log_vars "$TMPDIR/contacts.log" "MENU_SB_DRAG_END " E
[ "$E_SCROLL" -gt 0 ] || fail "app menu drag did not scroll ($E_SCROLL)"
shot dark-app-menu-dragged.png
echo "GUI_APP_MENU_DRAG_OK scroll=$E_SCROLL max=$E_MAX_SCROLL"
xdotool mousemove "$MTX" $((M_CARD_Y + 9)) click 1; sleep 1
log_vars "$TMPDIR/contacts.log" "MENU_SB_TRACK " T
[ "$T_SCROLL" -lt "$E_SCROLL" ] || fail "app menu track page back ($T_SCROLL !< $E_SCROLL)"
echo "GUI_APP_MENU_TRACK_OK page-back $E_SCROLL->$T_SCROLL"
xdotool key Escape; sleep 0.5
xdotool key Escape; sleep 1
stop_app

# ---- Control Hub Wi-Fi list scrollbar ----
: > "$TMPDIR/control.log"
unshare -rm --kill-child sh -c '
    mount -t tmpfs tmpfs /sys/class/net
    mkdir -p /sys/class/net/wlan0/wireless
    echo up > /sys/class/net/wlan0/operstate
    exec markhor-control gui' >"$TMPDIR/control.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/control.log" "CONTROL_READY" "control start"
sleep 1
shot dark-control-tiles.png
# Wi-Fi tile body (right of disc): card at 884,36; tile 16,16 169x68.
xdotool mousemove 1034 86 click 1; sleep 1
grep -q "CONTROL_SB_GEOM" "$TMPDIR/control.log" || fail "control list scrollbar geometry"
log_vars "$TMPDIR/control.log" "CONTROL_SB_GEOM " CB
[ "$CB_MAX" -eq 12 ] || fail "control wifi max ($CB_MAX, want 12 = 20-8)"
shot dark-control-wifi-top.png
CTX=$((CB_WIN_X + CB_TRACK_X + 3))
CTY1=$((CB_WIN_Y + CB_THUMB_Y + CB_THUMB_H / 2))
drag_v "$CTX" "$CTY1" $((CTY1 + 90))
grep -q "CONTROL_SB_DRAG_BEGIN offset=0 " "$TMPDIR/control.log" \
    || fail "control drag begin"
log_vars "$TMPDIR/control.log" "CONTROL_SB_DRAG_END " E
[ "$E_OFFSET" -gt 0 ] || fail "control drag did not scroll ($E_OFFSET)"
shot dark-control-wifi-dragged.png
echo "GUI_CONTROL_DRAG_OK offset=$E_OFFSET max=$E_MAX"
xdotool mousemove "$CTX" $((CB_WIN_Y + CB_TRACK_Y + 4)) click 1; sleep 1
log_vars "$TMPDIR/control.log" "CONTROL_SB_TRACK " T
[ "$T_OFFSET" -lt "$E_OFFSET" ] || fail "control track page back ($T_OFFSET !< $E_OFFSET)"
echo "GUI_CONTROL_TRACK_OK page-back $E_OFFSET->$T_OFFSET"
xdotool key Escape; sleep 0.5
stop_app

# ---- Moonlight arrows: normal, then remapped keymap ----
open_spotlight() {
    _before=$(grep -c "SPOTLIGHT_SHOWN" "$TMPDIR/session.log" 2>/dev/null || true)
    markhorctl launcher spotlight >/dev/null 2>&1 || true
    sleep 1.2
    _now=$(grep -c "SPOTLIGHT_SHOWN" "$TMPDIR/session.log" 2>/dev/null || true)
    [ "$_now" -gt "$_before" ] || fail "spotlight did not open"
    grep -q "SPOTLIGHT_GRAB_OK" "$TMPDIR/session.log" || fail "spotlight grab not logged ok"
    xdotool type --delay 60 "zqx"; sleep 1
}
open_spotlight
shot dark-spotlight-top.png
i=0; while [ $i -lt 3 ]; do xdotool key Down; sleep 0.2; i=$((i + 1)); done
grep -q "^SPOTLIGHT_SELECT sel=3 " "$TMPDIR/session.log" || fail "Down x3 sel=3"
shot dark-spotlight-sel3.png
xdotool key Up; sleep 0.5
grep -q "^SPOTLIGHT_SELECT sel=2 " "$TMPDIR/session.log" || fail "Up sel=2"
# Clamp at top: Up x5 stays 0 (no wrap).
i=0; while [ $i -lt 5 ]; do xdotool key Up; sleep 0.15; i=$((i + 1)); done
sleep 0.5
log_vars "$TMPDIR/session.log" "SPOTLIGHT_SELECT " S
[ "$S_SEL" -eq 0 ] || fail "Up clamp at 0 (sel=$S_SEL)"
echo "GUI_SPOTLIGHT_ARROWS_OK down3 up clamp-top"
xdotool key Escape; sleep 0.5
# Remap: Up->keycode 200, KP_Down->201, evdev 111/116 -> F13/F14.
python3 - <<'PYEOF' || fail "keymap remap"
import ctypes
x11 = ctypes.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
dpy = x11.XOpenDisplay(None)
assert dpy
def remap(code, keysym):
    arr = (ctypes.c_ulong * 1)(keysym)
    x11.XChangeKeyboardMapping(ctypes.c_void_p(dpy), code, 1, arr, 1)
remap(200, 0xff52)   # Up
remap(201, 0xff99)   # KP_Down
remap(111, 0xffca)   # F13 (was Up)
remap(116, 0xffcb)   # F14 (was Down)
x11.XFlush(ctypes.c_void_p(dpy))
x11.XCloseDisplay(ctypes.c_void_p(dpy))
print("keymap remapped: Up=200 KP_Down=201 111=F13 116=F14")
PYEOF
open_spotlight
xdotool key KP_Down; sleep 0.3
xdotool key KP_Down; sleep 0.3
xdotool key KP_Down; sleep 0.5
# xdotool may send KP_Down on the pre-existing keypad
# keycode (88) rather than our 201 — either is a
# non-evdev detail proving keysym decode.
KP_LINE=$(grep "^SPOTLIGHT_SELECT sel=3 " "$TMPDIR/session.log" | tail -1)
echo "kp_down_line: $KP_LINE"
case "$KP_LINE" in
    *"detail=116") fail "KP_Down arrived on evdev 116" ;;
    *"detail="*) : ;;
    *) fail "KP_Down did not select" ;;
esac
xdotool key Up; sleep 0.5
grep -q "^SPOTLIGHT_SELECT sel=2 .*detail=200" "$TMPDIR/session.log" \
    || fail "Up on keycode 200 did not select"
shot dark-spotlight-remapped-sel2.png
# Old evdev Up keycode (now F13) must NOT move selection.
xdotool key F13; sleep 0.5
log_vars "$TMPDIR/session.log" "SPOTLIGHT_SELECT " S
[ "$S_SEL" -eq 2 ] || fail "F13 (old 111) moved selection (sel=$S_SEL)"
grep -q "SPOTLIGHT_KEY_UNMATCHED detail=111" "$TMPDIR/session.log" \
    || fail "unmatched F13 not logged"
echo "GUI_SPOTLIGHT_REMAP_OK KP_Down-non-evdev Up@200 F13@111-unmatched"
# Down to the end (clamp), Enter activates last (file).
i=0; while [ $i -lt 12 ]; do xdotool key KP_Down; sleep 0.15; i=$((i + 1)); done
sleep 0.5
log_vars "$TMPDIR/session.log" "SPOTLIGHT_SELECT " S
echo "spotlight end sel=$S_SEL offset=$S_OFFSET max=$S_MAX"
shot dark-spotlight-end.png
xdotool key Return; sleep 1
grep -q "SPOTLIGHT_ACTIVATE" "$TMPDIR/session.log" || fail "Enter did not activate"
grep -q "zqxfile99.txt" "$TMPDIR/xdg-open.log" || fail "Enter did not open last file"
echo "GUI_SPOTLIGHT_ENTER_OK last-result-activated"
stop_session
# Restore the evdev keymap for the remaining cases.
python3 - <<'PYEOF' || fail "keymap restore"
import ctypes
x11 = ctypes.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
dpy = x11.XOpenDisplay(None)
assert dpy
def remap(code, keysym):
    arr = (ctypes.c_ulong * 1)(keysym)
    x11.XChangeKeyboardMapping(ctypes.c_void_p(dpy), code, 1, arr, 1)
remap(111, 0xff52)
remap(116, 0xff54)
remap(200, 0)
remap(201, 0)
x11.XFlush(ctypes.c_void_p(dpy))
x11.XCloseDisplay(ctypes.c_void_p(dpy))
print("keymap restored")
PYEOF

# ============ light comp-off + font17 ============
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session light off 54
check_dock light-font17-54 54 11 7
: > "$TMPDIR/settings.log"
markhor-settings --page appearance >"$TMPDIR/settings.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings light"
sleep 2
win_geo "System Settings"
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
[ "$V_MAX" -gt 0 ] || fail "light font17 appearance overflow"
shot light-font17-settings-top.png
TX=$((WX + V_SB_TRACK_X + 3))
TY1=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
drag_v "$TX" "$TY1" $((TY1 + 90))
log_vars "$TMPDIR/settings.log" "SETTINGS_CONTENT_SB_DRAG_END " E
[ "$E_OFFSET" -gt 0 ] || fail "light font17 content drag ($E_OFFSET)"
shot light-font17-settings-dragged.png
echo "GUI_LIGHT_FONT17_OK settings-drag offset=$E_OFFSET"
stop_app
open_spotlight
xdotool key Down; sleep 0.3
xdotool key Down; sleep 0.5
grep -q "^SPOTLIGHT_SELECT sel=2 " "$TMPDIR/session.log" || fail "light font17 Down"
shot light-font17-spotlight-sel2.png
xdotool key Escape; sleep 0.5
shot light-font17-dock-54.png
stop_session
rm -f "$CFG/metrics.toml"

# ============ comp-on dock geometry ============
start_session dark on 48
log_vars "$TMPDIR/session.log" "DOCK_GEOMETRY " D
[ "$D_MG" -gt 0 ] || fail "comp-on mg=0"
check_dock dark-comp-on-48 48 6 4
shot dark-comp-on-dock-48.png
printf 'icon_size = 54\nmagnification = true\nautohide = false\n' > "$CFG/dock.toml"
sleep 2
check_dock dark-comp-on-54 54 6 4
shot dark-comp-on-dock-54.png
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.224/*.png"))
assert len(files) >= 18, files
hashes = [hashlib.md5(open(f, "rb").read()).hexdigest() for f in files]
assert len(set(hashes)) == len(hashes), "duplicate screenshots"
print("V224_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V224_PROOF_OK"
