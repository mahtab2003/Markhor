#!/bin/sh
# v227-proof.sh — owner defect round 2 slice 4 (audit D):
# spacing consistency + clipping. Real surfaces, comp-off:
# Settings Appearance top/scrolled (wheel pitch-multiple),
# icon-theme modal (24px controls, preview fills body),
# narrow modal, Language long multi-line status fixture
# (one ellipsised line in the status band), Theme Editor,
# General, About, panel Group menu (menu_padding_x inset),
# Control Hub (cc_gap/card_padding), Weather seeded
# offline. Dark + light default, dark font17, narrow.
# Pixel geometry asserted by audit-surface-geometry.py
# against a manifest built from live window/log geometry.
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
OUT=docs/screenshots/v0.0.227; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json "$OUT"/manifest.json
. scripts/proof-common.sh
export HOME="$PWD/target/v227-home-$RUN_ID"
export TMPDIR="$PWD/target/v227-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/applications" "$HOME/.local/share/markhor" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
SW=1280; SH=720; COMP=off
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

python3 - "$HOME" <<'PYEOF' || { echo "V227_FAIL seed"; exit 1; }
import datetime, json, os, sys, time
home = sys.argv[1]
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
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 21.0,
        "relative_humidity_2m": 40, "apparent_temperature": 20.0,
        "weather_code": 1, "wind_speed_10m": 8.0, "pressure_msl": 1015.0},
        "hourly": {"time": hours,
        "temperature_2m": [18.0 + (i % 8) for i in range(48)],
        "apparent_temperature": [17.0 + (i % 8) for i in range(48)],
        "weather_code": [1] * 48, "precipitation_probability": [10] * 48,
        "precipitation": [0.0] * 48, "wind_speed_10m": [8.0] * 48,
        "relative_humidity_2m": [40] * 48, "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d)) for d in range(10)],
        "weather_code": [1, 2, 3, 61, 1, 2, 1, 3, 2, 1],
        "temperature_2m_max": [20.0 + d for d in range(10)],
        "temperature_2m_min": [10.0 + d for d in range(10)],
        "sunrise": [str(today) + "T06:30"] * 10,
        "sunset": [str(today) + "T18:45"] * 10,
        "uv_index_max": [5.0] * 10}}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("V227_SEED_OK groups=40 weather=offline-fixture")
PYEOF

fail() {
    echo "V227_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -15 "$TMPDIR/contacts.log" 2>/dev/null || true
    tail -15 "$TMPDIR/control.log" 2>/dev/null || true
    tail -15 "$TMPDIR/weather.log" 2>/dev/null || true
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
    if [ -z "${V227_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V227_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
win_geo() { # $1 name -> WID WX WY WW WH
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
win_geo_class() { # $1 class -> WID WX WY WW WH
    WID=$(xdotool search --class "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window class $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
wait_log() { # $1 file $2 needle $3 what
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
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
STATUS_TEXT=$(printf 'Error executing command as another user: Not authorized\n\nThis incident has been reported to the administrator. pkexec: authentication failed for org.markhor.settings.language.apply and the operation was not completed.')
launch_settings() { # $1 page $2 status(0/1)
    : > "$TMPDIR/settings.log"
    if [ "${2:-0}" = "1" ]; then
        MARKHOR_SETTINGS_TEST_STATUS="$STATUS_TEXT" markhor-settings --page "$1" \
            >"$TMPDIR/settings.log" 2>&1 &
    else
        markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 &
    fi
    APP_PID=$!
    wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings $1"
    sleep 2
    win_geo "System Settings"
    log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
    echo "settings $1 geo $WX,$WY ${WW}x$WH card=$V_CARD_X,$V_CARD_Y ${V_CARD_W}x$V_CARD_H page_top=$V_PAGE_TOP heading_y=$V_HEADING_Y status_band=$V_STATUS_BAND pad=$V_PAD"
}
status_check() { # $1 file
    win_geo "System Settings"
    log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
    _sb=$((V_CARD_X - 8))
    add_check "{\"file\":\"$1\",\"kind\":\"status\",\"band\":[$((WX + _sb)),$((WY + WH - V_STATUS_BAND)),$((WW - _sb)),$V_STATUS_BAND]}"
}
open_icon_modal() { # $1 first click y (font-dependent row)
    win_geo "System Settings"
    xdotool windowactivate "$WID" 2>/dev/null || true; sleep 0.5
    for _y in "${1:-330}" 330 318 342 306 354 366; do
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
modal_check() { # $1 file $2 pad $3 ctrl
    win_geo "System Settings"
    _cw=660; [ $((WW - 48)) -lt 660 ] && _cw=$((WW - 48))
    _ch=540; [ $((WH - 48)) -lt 540 ] && _ch=$((WH - 48))
    _cx=$((WX + (WW - _cw) / 2)); _cy=$((WY + (WH - _ch) / 2))
    _ix=$((_cx + $2)); _iw=$((_cw - 2 * $2))
    _by=$((_cy + $2 + $3 + 8))
    _bh=$((_cy + _ch - $2 - $3 - 8 - _by))
    _lw=$(((_iw - 8) * 55 / 100))
    _px=$((_ix + _lw + 8)); _pw=$((_iw - _lw - 8))
    echo "modal $1 card=$_cx,$_cy ${_cw}x$_ch list=$_ix,$_by ${_lw}x$_bh preview=$_px,$_by ${_pw}x$_bh footer_h=$3"
    add_check "{\"file\":\"$1\",\"kind\":\"modal\",\"list\":[$_ix,$_by,$_lw,$_bh],\"preview\":[$_px,$_by,$_pw,$_bh],\"footer_h\":$3}"
}
weather_shot() { # $1 file $2 geometry
    : > "$TMPDIR/weather.log"
    MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY="$2" markhor-weather \
        >"$TMPDIR/weather.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/weather.log" "WEATHER_OFFLINE data=true" "weather cache"
    sleep 2
    win_geo_class markhor-weather
    echo "weather $1 geo $WX,$WY ${WW}x$WH"
    shot "$1"
    if [ "$WW" -ge 598 ]; then _side=238; else _side=120; fi
    add_check "{\"file\":\"$1\",\"kind\":\"weather\",\"win\":[$((WX + _side + 2)),$((WY + 44)),$((WW - _side - 2)),$((WH - 44))]}"
    stop_app
}
cc_shot() { # $1 file
    : > "$TMPDIR/control.log"
    markhor-control gui >"$TMPDIR/control.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/control.log" "CONTROL_READY" "control start"
    wait_log "$TMPDIR/control.log" "CC_GEOMETRY" "cc geometry"
    sleep 1
    log_vars "$TMPDIR/control.log" "CC_GEOMETRY " C
    win_geo "markhor-control"
    echo "cc $1 geo $WX,$WY ${WW}x$WH panel=${C_PANEL_W}x$C_PANEL_H pad=$C_PAD gap=$C_GAP tile=${C_TILE_W}x$C_TILE_H"
    shot "$1"
    add_check "{\"file\":\"$1\",\"kind\":\"cc\",\"panel\":[$WX,$WY,$C_PANEL_W,$C_PANEL_H],\"pad\":$C_PAD}"
    stop_app
}

# ===== dark default comp-off =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml"
start_session dark
launch_settings appearance 0
[ "$V_PAGE_TOP" -eq 64 ] || fail "page_top $V_PAGE_TOP != 64"
[ "$V_HEADING_Y" -eq 18 ] || fail "heading_y $V_HEADING_Y != 18"
[ "$V_STATUS_BAND" -eq 40 ] || fail "status_band $V_STATUS_BAND != 40"
shot dark-settings-appearance.png
# One content wheel notch: pitch-multiple step (96 = 2x48).
xdotool windowactivate "$WID" 2>/dev/null || true
xdotool mousemove $((WX + 500)) $((WY + 300)) click 5; sleep 1
grep -q "SETTINGS_CONTENT_SCROLL offset=96 " "$TMPDIR/settings.log" \
    || fail "content wheel step != 96 (pitch multiple)"
echo "GUI_SETTINGS_WHEEL_OK offset=96 pitch=48"
win_geo "System Settings"
log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
shot dark-settings-appearance-scrolled.png
add_check "{\"file\":\"dark-settings-appearance-scrolled.png\",\"kind\":\"scrolled\",\"card\":[$((WX + V_CARD_X)),$((WY + V_CARD_Y)),$V_CARD_W,$V_CARD_H]}"
# Back to top, then icon-theme modal.
xdotool mousemove $((WX + 500)) $((WY + 300)) click 4; sleep 1
open_icon_modal 330; sleep 1
shot dark-settings-icon-modal.png
modal_check dark-settings-icon-modal.png 16 24
# Narrow modal: resize with modal open.
win_geo "System Settings"
xdotool windowsize "$WID" 480 420; sleep 2
win_geo "System Settings"
echo "narrow settings geo $WX,$WY ${WW}x$WH"
shot dark-settings-icon-modal-narrow.png
modal_check dark-settings-icon-modal-narrow.png 16 24
xdotool key Escape; sleep 0.5
stop_app

launch_settings language 1
shot dark-settings-language-status.png
status_check dark-settings-language-status.png
win_geo "System Settings"
xdotool windowsize "$WID" 480 420; sleep 2
shot dark-settings-language-status-narrow.png
status_check dark-settings-language-status-narrow.png
stop_app

launch_settings theme-editor 0
sleep 4
shot dark-settings-theme-editor.png
stop_app
launch_settings general 0
shot dark-settings-general.png
stop_app
launch_settings about 0
shot dark-settings-about.png
stop_app

# Panel Group menu (Contacts, 40 groups).
: > "$TMPDIR/contacts.log"
MARKHOR_CONTACTS_GEOMETRY=190,60,900,572 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/contacts.log" "CONTACTS_READY" "contacts start"
sleep 1
win_geo "Contacts"
xdotool mousemove $((WX + 120)) $((WY + 329)) click 1; sleep 1
xdotool mousemove 305 14 click 1; sleep 1
log_vars "$TMPDIR/session.log" "PANEL_MENU_GEOM " P
[ -n "${P_CARD_W:-}" ] || fail "panel menu geometry not logged"
echo "panel menu card=$P_CARD_X,$P_CARD_Y ${P_CARD_W}x$P_CARD_H max_scroll=$P_MAX_SCROLL"
shot dark-panel-menu.png
add_check "{\"file\":\"dark-panel-menu.png\",\"kind\":\"menu\",\"card\":[$P_CARD_X,$P_CARD_Y,$P_CARD_W,$P_CARD_H],\"inset\":14}"
xdotool key Escape; sleep 0.5
stop_app

cc_shot dark-control-center.png
weather_shot dark-weather.png 140,60,1000,620
weather_shot dark-weather-narrow.png 140,60,480,420
stop_session

# ===== light default comp-off =====
start_session light
launch_settings appearance 0
shot light-settings-appearance.png
open_icon_modal 330; sleep 1
shot light-settings-icon-modal.png
modal_check light-settings-icon-modal.png 16 24
xdotool key Escape; sleep 0.5
stop_app
launch_settings language 1
shot light-settings-language-status.png
status_check light-settings-language-status.png
stop_app
cc_shot light-control-center.png
weather_shot light-weather.png 140,60,1000,620
stop_session

# ===== dark font17 comp-off =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
launch_settings appearance 0
[ "$V_PAD" -eq 19 ] || fail "font17 card_padding $V_PAD != 19"
[ "$V_STATUS_BAND" -eq 46 ] || fail "font17 status_band $V_STATUS_BAND != 46"
echo "GUI_FONT17_SPACING_OK pad=$V_PAD status_band=$V_STATUS_BAND page_top=$V_PAGE_TOP"
shot dark-font17-settings-appearance.png
open_icon_modal 366; sleep 1
shot dark-font17-settings-icon-modal.png
modal_check dark-font17-settings-icon-modal.png 19 30
xdotool key Escape; sleep 0.5
stop_app
launch_settings language 1
shot dark-font17-settings-language-status.png
status_check dark-font17-settings-language-status.png
stop_app
cc_shot dark-font17-control-center.png
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V227_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
