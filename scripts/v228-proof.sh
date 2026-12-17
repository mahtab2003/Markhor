#!/bin/sh
# v228-proof.sh — owner defect round 2 slice 5 (audit C
# C1-C3): human-readable names + About This Computer +
# unnecessary prompts removed. Real surfaces, comp-off:
# About, General hub, Language & Region (+ locale
# modal), Date & Time (+ timezone modal), Storage,
# Sound, Appearance (wallpaper friendly name).
# Dark + light default, dark font17.
# Fixtures (named, screenshot-only): fake pactl with a
# real-shaped `list sinks` Description/Ports reply and
# fake timedatectl reporting Asia/Karachi + NTP on, so
# friendly sink/timezone names photograph in the
# sandbox (no audio server / timedated here). About,
# Storage, Language data are the sandbox's real data.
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
OUT=docs/screenshots/v0.0.228; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json "$OUT"/manifest.json
. scripts/proof-common.sh
export HOME="$PWD/target/v228-home-$RUN_ID"
export TMPDIR="$PWD/target/v228-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/applications" "$HOME/.local/share/markhor" \
  "$TMPDIR/run" "$TMPDIR/bin"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'locale = "en_US.UTF-8"\nlang = "en_US.UTF-8"\n' \
  > "$HOME/.config/markhor/language.toml"
printf 'layout = "us"\nvariant = ""\n' > "$HOME/.config/markhor/keyboard.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export LANG=en_US.UTF-8
CFG="$HOME/.config/markhor"
SW=1280; SH=720; COMP=off
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

# --- named fixtures: pactl + timedatectl replies ---
cat > "$TMPDIR/bin/pactl" <<'EOF'
#!/bin/sh
case "$*" in
  "get-sink-volume @DEFAULT_SINK@")
    echo "Volume: front-left: 32768 /  50% / -18.06 dB,   front-right: 32768 /  50% / -18.06 dB" ;;
  "get-sink-mute @DEFAULT_SINK@") echo "Mute: no" ;;
  "get-default-sink") echo "alsa_output.pci-0000_00_1f.3.analog-stereo" ;;
  "list sinks")
    cat <<'SINKS'
Sink #1
	State: RUNNING
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Ports:
		analog-output-speaker: Speakers (priority: 10000, available)
		analog-output-headphones: Headphones (priority: 9000, available)
	Active Port: analog-output-speaker
Sink #2
	State: SUSPENDED
	Name: bluez_sink.AA_BB_CC_DD_EE_FF.a2dp_sink
	Description: WH-1000XM4
	Active Port: headset-output
SINKS
    ;;
  "list short sinks")
    printf '1\talsa_output.pci-0000_00_1f.3.analog-stereo\tmodule-alsa-card.c\n2\tbluez_sink.AA_BB_CC_DD_EE_FF.a2dp_sink\tmodule-bluez5-device.c\n' ;;
  *) echo "" ;;
esac
exit 0
EOF
cat > "$TMPDIR/bin/timedatectl" <<'EOF'
#!/bin/sh
case "$*" in
  "show -p Timezone --value") echo "Asia/Karachi" ;;
  "show -p NTP --value") echo "yes" ;;
  "list-timezones")
    printf 'Asia/Karachi\nAsia/Dubai\nEurope/London\nAmerica/New_York\nEtc/UTC\nEtc/GMT+5\n' ;;
  *) echo "" ;;
esac
exit 0
EOF
cat > "$TMPDIR/bin/xrandr" <<'EOF'
#!/bin/sh
cat <<'XR'
Screen 0: minimum 8 x 8, current 1280 x 720, maximum 32767 x 32767
Virtual-1 connected primary 1280x720+0+0 0mm x 0mm
   1280x720      60.00*+
   1920x1080     60.00
XR
exit 0
EOF
chmod +x "$TMPDIR/bin/pactl" "$TMPDIR/bin/timedatectl" "$TMPDIR/bin/xrandr"
export PATH="$TMPDIR/bin:$PATH"
echo "V228_FIXTURES pactl=description-ports timedatectl=Asia/Karachi xrandr=Virtual-1-720p60"

fail() {
    echo "V228_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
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
    if [ -z "${V228_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V228_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode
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
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
log_vars() {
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
launch_settings() { # $1 page
    : > "$TMPDIR/settings.log"
    MARKHOR_SETTINGS_TEST_STATUS="Automatic time couldn't be completed — authentication was not authorised." \
        markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings $1"
    sleep 2
    win_geo
    log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
    echo "settings $1 geo $WX,$WY ${WW}x$WH card=$V_CARD_X,$V_CARD_Y ${V_CARD_W}x$V_CARD_H page_top=$V_PAGE_TOP pad=$V_PAD status_band=$V_STATUS_BAND"
}
status_check() { # $1 file
    win_geo
    log_vars "$TMPDIR/settings.log" "SETTINGS_VIEWPORT " V
    _sb=$((V_CARD_X - 8))
    add_check "{\"file\":\"$1\",\"kind\":\"status\",\"band\":[$((WX + _sb)),$((WY + WH - V_STATUS_BAND)),$((WW - _sb)),$V_STATUS_BAND]}"
}
# Open a modal by probing click rows (log-gated).
open_modal_probe() { # $1 kind $2 click x offset
    win_geo
    xdotool windowactivate "$WID" 2>/dev/null || true; sleep 0.5
    for _y in 150 170 190 210 230 250 130 270 290 310; do
        _before=$(grep -c "SETTINGS_MODAL open kind=$1" "$TMPDIR/settings.log" || true)
        xdotool mousemove $((WX + $2)) $((WY + _y)) click 1
        i=0
        while [ $i -lt 6 ]; do
            _now=$(grep -c "SETTINGS_MODAL open kind=$1" "$TMPDIR/settings.log" || true)
            [ "$_now" -gt "$_before" ] && return 0
            sleep 0.5; i=$((i + 1))
        done
        xdotool key Escape; sleep 0.3
    done
    fail "modal $1 did not open"
}
page_shot() { # $1 page $2 file
    launch_settings "$1"
    shot "$2"
    status_check "$2"
    stop_app
}

# ===== dark default comp-off =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml"
start_session dark
launch_settings about
[ "$V_PAGE_TOP" -eq 64 ] || fail "page_top $V_PAGE_TOP != 64"
[ "$V_PAD" -eq 16 ] || fail "pad $V_PAD != 16"
shot dark-settings-about.png
status_check dark-settings-about.png
stop_app
page_shot general dark-settings-general.png
launch_settings language
shot dark-settings-language.png
status_check dark-settings-language.png
open_modal_probe locale 520; sleep 1
shot dark-settings-language-modal.png
xdotool key Escape; sleep 0.5
stop_app
launch_settings date-time
shot dark-settings-date-time.png
status_check dark-settings-date-time.png
open_modal_probe timezone 520; sleep 1
shot dark-settings-timezone-modal.png
xdotool key Escape; sleep 0.5
stop_app
page_shot storage dark-settings-storage.png
page_shot sound dark-settings-sound.png
page_shot appearance dark-settings-appearance.png
stop_session

# ===== light default comp-off =====
start_session light
page_shot about light-settings-about.png
page_shot language light-settings-language.png
page_shot date-time light-settings-date-time.png
page_shot storage light-settings-storage.png
page_shot sound light-settings-sound.png
stop_session

# ===== dark font17 comp-off =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
launch_settings about
[ "$V_PAD" -eq 19 ] || fail "font17 pad $V_PAD != 19"
echo "GUI_FONT17_SPACING_OK pad=$V_PAD status_band=$V_STATUS_BAND page_top=$V_PAGE_TOP"
shot dark-font17-settings-about.png
status_check dark-font17-settings-about.png
stop_app
page_shot language dark-font17-settings-language.png
page_shot date-time dark-font17-settings-date-time.png
page_shot storage dark-font17-settings-storage.png
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V228_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
