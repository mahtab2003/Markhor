#!/bin/sh
# v232-proof.sh — owner round 2 slice 9: Settings depth
# wave 2 (Network/Users/Date&Time/Printers/Keyboard/
# Mouse complete + Battery + thin pages) on HostSnap.
# Fixtures (named, disclosed): stateful fake nmcli/ip/iw/
# gsettings/timedatectl/CUPS tools/scanimage/xinput/xset/
# xmodmap/setxkbmap/powerprofilesctl/systemctl/pkexec
# (scripts/v232-fixtures.py) + passwd/group/lightdm/
# power_supply fixture dirs via MARKHOR_*_FILE/DIR env —
# sandbox has no NM/CUPS/battery hardware. pkexec execs
# the real argv into fixture dirs. Real paths smoked on
# the VPS after install.
# Clicks are real xdotool clicks at SETTINGS_HOST_GEOM
# centres; destructive paths are cancel-only except
# fixture-backed label/check/grow/trim (recorded argv).
# Dark+light default, dark font17, comp-off.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.232; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/*.json
. scripts/proof-common.sh
export HOME="$PWD/target/v232-home-$RUN_ID"
export TMPDIR="$PWD/target/v232-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/.local/share/applications" "$HOME/.local/share/Trash/files" \
  "$HOME/.local/share/sounds/freedesktop/stereo" \
  "$TMPDIR/run" "$TMPDIR/bin" "$TMPDIR/state"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = false\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'layout = "us"\nvariant = ""\nrepeat_delay = 500\nrepeat_rate = 30\n' > "$HOME/.config/markhor/keyboard.toml"
mkdir -p "$HOME/.local/share/markhor"
printf '[{"app":"Mail"}]\n' > "$HOME/.local/share/markhor/notifications.json"
python3 -c "
from PIL import Image
Image.new('RGB',(96,96),(64,128,255)).save('$HOME/Pictures/avatar.png')"
# Fixture account/lightdm/battery dirs (disclosed).
mkdir -p "$TMPDIR/lightdm" "$TMPDIR/power/BAT0"
cat > "$TMPDIR/passwd" <<EOF
root:x:0:0:root:/root:/bin/bash
mahtab:x:1000:1000:Mahtab Hassan:$HOME:/bin/bash
bob:x:1001:1001:Bob Example:/home/bob:/bin/bash
EOF
cat > "$TMPDIR/group" <<EOF
sudo:x:27:mahtab
mahtab:x:1000:
bob:x:1001:
EOF
export USER=mahtab
export MARKHOR_PASSWD_FILE="$TMPDIR/passwd"
export MARKHOR_GROUP_FILE="$TMPDIR/group"
export MARKHOR_LIGHTDM_DIR="$TMPDIR/lightdm"
export MARKHOR_POWER_SUPPLY_DIR="$TMPDIR/power"
for kv in "type Battery" "capacity 73" "status Discharging" \
          "charge_full 4200000" "charge_full_design 5000000" \
          "cycle_count 212" "voltage_now 11400000" "temp 305" \
          "manufacturer FixtureCells" \
          "charge_control_end_threshold 80"; do
    set -- $kv; printf '%s\n' "$2" > "$TMPDIR/power/BAT0/$1"
done
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export LANG=en_US.UTF-8
CFG="$HOME/.config/markhor"
SW=1280; SH=720
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

# --- named fixtures ---
export NX232_STATE="$TMPDIR/state" NX232_LOG="$TMPDIR/fixture.log"
: > "$NX232_LOG"
for tool in nmcli ip iw gsettings timedatectl lpstat lpoptions lp \
            cancel lpadmin scanimage xinput xset xmodmap setxkbmap \
            powerprofilesctl systemctl notify-send pkexec usermod \
            gpasswd chfn xfce4-terminal; do
    cp scripts/v232-fixtures.py "$TMPDIR/bin/$tool"
    chmod +x "$TMPDIR/bin/$tool"
done
export PATH="$TMPDIR/bin:$PATH"
echo "V232_FIXTURES stateful nmcli/CUPS/xinput/gsettings/timedatectl/pkexec + passwd/lightdm/battery dirs (sandbox has no such hardware)"

fail() {
    echo "V232_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -20 "$NX232_LOG" 2>/dev/null || true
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
    if [ -z "${V232_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V232_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() {
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\nwallpaper = "aurora-%s.png"\n' \
      "$1" "$1" > "$CFG/theme.toml"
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
win_geo() {
    WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
wait_log() {
    i=0
    while [ $i -lt 80 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
launch_settings() { # $1 page
    : > "$TMPDIR/settings.log"
    markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 &
    APP_PID=$!
    case "$1" in
      focus|notifications|spotlight|control-center|screen-saver|lockscreen)
        wait_log "$TMPDIR/settings.log" "SETTINGS_READY" "ready $1" ;;
      *)
        wait_log "$TMPDIR/settings.log" "SETTINGS_HOST_SNAP page=$1" "snap $1" ;;
    esac
    sleep 1
    win_geo
    echo "settings $1 geo $WX,$WY ${WW}x$WH"
}
# Click a host control by action id (latest geom centre,
# scrolling the content column until it is in view).
click_action() { # $1 action
    _act="$1"
    i=0
    while [ $i -lt 20 ]; do
        win_geo
        set -- $(python3 - "$TMPDIR/settings.log" "$_act" <<'PYEOF'
import re, sys
found = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_HOST_GEOM") and ("action=%s " % sys.argv[2]) in l:
        m = re.search(r"cx=(\d+) cy=(\d+)", l)
        if m:
            found = (int(m.group(1)), int(m.group(2)))
print("%d %d" % found if found else "-1 -1")
PYEOF
)
        CX=$1; CY=$2
        if [ "$CX" -lt 0 ]; then
            # Geometry may land a frame after the
            # action that created the control.
            sleep 0.7; i=$((i + 1)); continue
        fi
        if [ "$CY" -gt 60 ] && [ "$CY" -lt $((WH - 50)) ]; then
            xdotool windowactivate "$WID" 2>/dev/null || true
            xdotool mousemove $((WX + CX)) $((WY + CY)) click 1
            sleep 1
            return 0
        fi
        # Scroll content toward the control.
        if [ "$CY" -ge $((WH - 50)) ]; then BTN=5; else BTN=4; fi
        xdotool mousemove $((WX + WW / 2)) $((WY + WH / 2)) click $BTN
        sleep 0.7
        i=$((i + 1))
    done
    fail "click_action $_act never in view (cy=$CY wh=$WH)"
}
wait_action() { # $1 action substring
    wait_log "$TMPDIR/settings.log" "SETTINGS_ACTION_COMPLETE action=$1" "complete $1"
}
status_check() {
    _file="$1"
    win_geo
    _sb=$(python3 - "$TMPDIR/settings.log" <<'PYEOF'
import re, sys
band = 40; card_x = 240
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_VIEWPORT"):
        m = re.search(r"status_band=(\d+)", l)
        if m: band = int(m.group(1))
        m = re.search(r"card_x=(\d+)", l)
        if m: card_x = int(m.group(1))
print("%d %d" % (card_x - 8, band))
PYEOF
)
    set -- $_sb
    add_check "{\"file\":\"$_file\",\"kind\":\"status\",\"band\":[$((WX + $1)),$((WY + WH - $2)),$((WW - $1)),$2]}"
}
page_shot() { # $1 page $2 file
    launch_settings "$1"
    shot "$2"
    status_check "$2"
    stop_app
}

log_xy() { # $1 log $2 prefix $3 regex -> "x y"
    python3 - "$1" "$2" "$3" <<'PYEOF'
import re, sys
found = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith(sys.argv[2]):
        m = re.search(sys.argv[3], l)
        if m:
            found = (int(m.group(1)), int(m.group(2)))
if not found:
    sys.exit(1)
print("%d %d" % found)
PYEOF
}
click_log() { # $1 log $2 prefix $3 regex
    win_geo
    set -- $(log_xy "$1" "$2" "$3") || fail "coords $3"
    xdotool windowactivate "$WID" 2>/dev/null || true
    xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1
    sleep 1
}

# ===== dark default comp-off =====
start_session dark

# --- Network depth ---
launch_settings network
grep -q "SETTINGS_HOST_SNAP page=network .*conns=4" "$TMPDIR/settings.log" \
  || fail "network snap conns"
shot dark-settings-network.png; status_check dark-settings-network.png
click_action "host:wifi-rescan"; wait_action "host:wifi-rescan"
grep -q "nmcli device wifi rescan" "$NX232_LOG" || fail "rescan argv"
click_action "host:vpn-up:uuid-3"; wait_action "host:vpn-up"
grep -q "nmcli connection up uuid-3" "$NX232_LOG" || fail "vpn up argv"
echo "V232_VPN_CONNECT ok"
# Forget is cancel-only.
click_action "host:conn-forget:uuid-2"
shot dark-settings-network-forget-confirm.png
click_action "host:confirm-cancel"
grep -q "connection delete" "$NX232_LOG" && fail "forget ran on cancel"
echo "V232_FORGET_CANCEL_ONLY ok"
# Hotspot start (fixture AP).
click_action "host-field:hotspot-ssid"; xdotool type "MarkhorHotspot"; sleep 0.5
click_action "host-field:hotspot-pw"; xdotool type "fixture-hotspot-pw"; sleep 0.5
click_action "host:hotspot-start"; wait_action "host:hotspot-start"
grep -q "device wifi hotspot ssid MarkhorHotspot" "$NX232_LOG" || fail "hotspot argv"
if grep -q "fixture-hotspot-pw" "$TMPDIR/settings.log"; then
    fail "hotspot password leaked into settings log"
fi
echo "V232_HOTSPOT ok password-not-in-settings-log"
# Proxy modal -> manual, then host/port apply.
click_action "modal:proxy-mode"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=proxy-mode" "proxy modal"
shot dark-settings-network-proxy-modal.png
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:proxy-mode"
grep -q "gsettings set org.gnome.system.proxy mode manual" "$NX232_LOG" \
  || fail "proxy mode argv"
click_action "host-field:proxy-host"; xdotool type "proxy.example"; sleep 0.5
click_action "host-field:proxy-port"; xdotool type "3128"; sleep 0.5
click_action "host:proxy-apply"; wait_action "host:proxy-apply"
grep -q "gsettings set org.gnome.system.proxy.http host proxy.example" \
  "$NX232_LOG" || fail "proxy host argv"
echo "V232_PROXY ok"
stop_app

# --- Users depth ---
launch_settings users
grep -q "SETTINGS_HOST_SNAP page=users .*users=2" "$TMPDIR/settings.log" \
  || fail "users snap"
shot dark-settings-users.png; status_check dark-settings-users.png
# Avatar via open panel (search + choose).
click_action "host:user-avatar"
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "avatar panel"
shot dark-settings-users-avatar-panel.png
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'search_xy=(\d+),(\d+)'
xdotool type "avatar"; sleep 1
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)'
wait_log "$TMPDIR/settings.log" "SETTINGS_PANEL_CHOOSE purpose=avatar" "avatar choose"
[ -f "$HOME/.face" ] || fail "avatar not copied to ~/.face"
echo "V232_AVATAR ok"
shot dark-settings-users-avatar.png
# Select bob, full-name edit (pkexec usermod), type -> admin.
click_action "host:user-sel:bob"
click_action "host-field:full-name"
xdotool key End; for i in 1 2 3 4 5 6 7 8 9 10 11 12; do xdotool key BackSpace; done
xdotool type "Robert Example"; sleep 0.5
click_action "host:user-fullname"; wait_action "host:user-fullname"
grep -q "pkexec usermod -c Robert Example bob" "$NX232_LOG" \
  || fail "usermod fullname argv"
click_action "modal:user-type:bob"
wait_log "$TMPDIR/settings.log" "user-type:bob" "user type modal"
shot dark-settings-users-type-modal.png
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:user-type"
grep -q "pkexec usermod -aG sudo bob" "$NX232_LOG" || fail "usermod admin argv"
echo "V232_USER_TYPE ok"
# Autologin + guest toggles write the LightDM drop-in.
click_action "host:autologin-toggle"; wait_action "host:autologin-toggle"
grep -q "autologin-user=mahtab" \
  "$TMPDIR/lightdm/lightdm.conf.d/50-markhor-autologin.conf" \
  || fail "autologin drop-in"
click_action "host:guest-toggle"; wait_action "host:guest-toggle"
grep -q "allow-guest=false" \
  "$TMPDIR/lightdm/lightdm.conf.d/50-markhor-autologin.conf" \
  || fail "guest drop-in"
echo "V232_AUTOLOGIN_GUEST ok"
# Remove bob is cancel-only.
click_action "host:user-remove:bob"
click_action "host:confirm-cancel"
grep -q "userdel" "$NX232_LOG" && fail "userdel ran on cancel"
echo "V232_USER_REMOVE_CANCEL_ONLY ok"
stop_app

# --- Date & Time picker ---
launch_settings date-time
shot dark-settings-date-time.png; status_check dark-settings-date-time.png
# Timezone modal cancel writes nothing.
click_action "modal:timezone"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=timezone" "tz modal"
xdotool key Escape; sleep 1
grep -q "set-timezone" "$NX232_LOG" && fail "tz changed on cancel"
echo "V232_TZ_CANCEL ok"
click_action "host:dt-day:15"
click_action "host:dt-hour:+"
click_action "host:dt-min:+"
shot dark-settings-date-time-picker.png
click_action "host:set-time-picker"; wait_action "host:set-time-picker"
grep -q "timedatectl-set-time .*15 " "$NX232_LOG" || fail "set-time argv"
echo "V232_DATETIME_PICKER ok"
stop_app

# --- Printers & Scanners ---
launch_settings printers
grep -q "SETTINGS_HOST_SNAP page=printers .*printers=2 jobs=1 scanners=1" \
  "$TMPDIR/settings.log" || fail "printers snap"
shot dark-settings-printers.png; status_check dark-settings-printers.png
click_action "host:printer-test:Office"; wait_action "host:printer-test"
grep -q "lp -d Office" "$NX232_LOG" || fail "test page argv"
click_action "host:job-cancel:Office-42"; wait_action "host:job-cancel"
grep -q "^cancel Office-42" "$NX232_LOG" || fail "cancel job argv"
echo "V232_PRINT_TEST_CANCEL ok"
# Add printer via lpadmin fields.
click_action "host-field:printer-name"; xdotool type "Lab"; sleep 0.5
click_action "host-field:printer-uri"
xdotool type "ipp://printer.local/ipp/print"; sleep 0.5
click_action "host:printer-add-lpadmin"; wait_action "host:printer-add-lpadmin"
grep -q "pkexec lpadmin -p Lab -E -v ipp://printer.local/ipp/print -m everywhere" \
  "$NX232_LOG" || fail "lpadmin add argv"
echo "V232_PRINTER_ADD ok"
# Remove is cancel-only; default modal -> PDF.
click_action "host:printer-remove:PDF"
click_action "host:confirm-cancel"
grep -q "lpadmin -x" "$NX232_LOG" && fail "printer remove ran on cancel"
click_action "modal:printer"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=printer" "printer modal"
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:printer-default"
grep -q "lpoptions -d PDF" "$NX232_LOG" || fail "default printer argv"
echo "V232_PRINTER_DEFAULT_REMOVE_CANCEL ok"
stop_app

# --- Keyboard depth ---
launch_settings keyboard
shot dark-settings-keyboard.png; status_check dark-settings-keyboard.png
click_action "hslider:kb-delay"; sleep 1
grep -q "xset r rate" "$NX232_LOG" || fail "xset repeat argv"
grep -q "repeat_delay" "$CFG/keyboard.toml" || fail "repeat_delay token"
click_action "modal:caps-remap"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=caps-remap" "caps modal"
shot dark-settings-keyboard-caps-modal.png
xdotool key Down; sleep 0.3; xdotool key Down; sleep 0.3
xdotool key Return; sleep 1
wait_action "host:caps-remap"
grep -q "xmodmap -e keycode 66 = Escape" "$NX232_LOG" || fail "xmodmap argv"
grep -q 'caps_remap = "escape"' "$CFG/keyboard.toml" || fail "caps token"
echo "V232_KEYBOARD ok"
stop_app

# --- Mouse depth ---
launch_settings mouse
shot dark-settings-mouse.png; status_check dark-settings-mouse.png
click_action "host:natural-scroll"; wait_action "host:natural-scroll"
grep -q "xinput set-prop 10 libinput Natural Scrolling Enabled 1" \
  "$NX232_LOG" || fail "natural scrolling argv"
grep -q "natural_scrolling = true" "$CFG/mouse.toml" || fail "natural token"
click_action "hslider:accel-speed"; sleep 1
grep -q "libinput Accel Speed" "$NX232_LOG" || fail "accel speed argv"
click_action "hslider:dblclick"; sleep 1
grep -q "double_click_ms" "$CFG/metrics.toml" || fail "dblclick token"
# Double-click test: scroll it into view first, then
# two fast clicks on the button.
click_action "host:dbl-test"
win_geo
set -- $(python3 - "$TMPDIR/settings.log" <<'PYEOF'
import re, sys
found = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_HOST_GEOM") and "action=host:dbl-test " in l:
        m = re.search(r"cx=(\d+) cy=(\d+)", l)
        if m:
            found = (int(m.group(1)), int(m.group(2)))
print("%d %d" % found if found else "-1 -1")
PYEOF
)
[ "$1" -gt 0 ] || fail "dbl-test geometry"
xdotool mousemove $(($WX + $1)) $(($WY + $2)) click --repeat 2 --delay 120 1
sleep 1
grep -q "Double-click recognised" "$TMPDIR/settings.log" \
  || fail "double-click test not recognised"
echo "V232_MOUSE ok"
stop_app

# --- Battery depth ---
launch_settings battery
shot dark-settings-battery.png; status_check dark-settings-battery.png
click_action "hslider:charge-limit"; sleep 1
wait_action "hslider:charge-limit"
grep -q "pkexec tee $TMPDIR/power/BAT0/charge_control_end_threshold" \
  "$NX232_LOG" || fail "charge limit argv"
echo "V232_CHARGE_LIMIT value=$(cat "$TMPDIR/power/BAT0/charge_control_end_threshold")"
click_action "host:low-power-auto"; sleep 1
grep -q "low_power_auto = true" "$CFG/battery.toml" || fail "low power token"
click_action "host:low-power-threshold:+"; sleep 1
grep -q "low_power_threshold = 25" "$CFG/battery.toml" \
  || fail "low power threshold token"
echo "V232_BATTERY ok"
stop_app

# --- Thin pages ---
launch_settings focus
shot dark-settings-focus.png; status_check dark-settings-focus.png
click_action "focus-schedule"; sleep 1
grep -q "focus_schedule_enabled = true" "$CFG/notify.toml" \
  || fail "focus schedule token"
click_action "focus-start:+"; sleep 1
grep -q "focus_start_minutes" "$CFG/notify.toml" || fail "focus start token"
echo "V232_FOCUS_SCHEDULE ok"
stop_app

launch_settings privacy
shot dark-settings-privacy.png; status_check dark-settings-privacy.png
click_action "host:notif-history-clear"
click_action "host:confirm-cancel"
[ -f "$HOME/.local/share/markhor/notifications.json" ] \
  || fail "history cleared on cancel"
echo "V232_PRIVACY_HISTORY_CANCEL_ONLY ok"
stop_app

launch_settings notifications
shot dark-settings-notifications.png
status_check dark-settings-notifications.png
click_action "host:notif-test"; wait_action "host:notif-test"
grep -q "notify-send Markhor Test notification" "$NX232_LOG" \
  || fail "notify-send argv"
stop_app

for page in general spotlight control-center screen-saver lockscreen; do
    page_shot "$page" "dark-settings-$page.png"
done
stop_session

# ===== light default + dark font17 (all deepened pages) =====
PAGES="network users date-time printers keyboard mouse battery general privacy focus notifications spotlight control-center screen-saver lockscreen"
start_session light
for page in $PAGES; do
    page_shot "$page" "light-settings-$page.png"
done
stop_session
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
for page in $PAGES; do
    page_shot "$page" "dark-font17-settings-$page.png"
done
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V232_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
