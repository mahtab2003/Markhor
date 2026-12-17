#!/bin/sh
# v231-proof.sh — owner round 2 slice 8: Settings depth
# wave (Storage + Bluetooth + Displays + Sound complete;
# remaining host pages checkpointed for v0.0.232) on the
# HostSnap + async-dispatch architecture.
# Fixtures (named, disclosed): stateful fake
# bluetoothctl/pactl/xrandr/udisksctl/lsblk/paplay/
# systemctl/pkexec + label/fsck/grow tools
# (scripts/v231-fixtures.py) — the sandbox has no
# Bluetooth/audio/udisks hardware. df/du/trash/cache
# sizes are the sandbox's real data. Real hardware
# paths are smoked on the VPS (sim bt/sound + real
# storage/displays) after install.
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
OUT=docs/screenshots/v0.0.231; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/*.json
. scripts/proof-common.sh
export HOME="$PWD/target/v231-home-$RUN_ID"
export TMPDIR="$PWD/target/v231-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/.local/share/applications" "$HOME/.local/share/Trash/files" \
  "$HOME/.local/share/sounds/freedesktop/stereo" \
  "$TMPDIR/run" "$TMPDIR/bin" "$TMPDIR/state"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'layout = "us"\nvariant = ""\n' > "$HOME/.config/markhor/keyboard.toml"
# Real files so usage/cleanup sizes are real.
dd if=/dev/zero of="$HOME/Downloads/big-download.bin" bs=1024 count=2048 2>/dev/null
dd if=/dev/zero of="$HOME/.local/share/Trash/files/old.bin" bs=1024 count=512 2>/dev/null
dd if=/dev/zero of="$HOME/.cache/cache.bin" bs=1024 count=1024 2>/dev/null
: > "$HOME/.local/share/sounds/freedesktop/stereo/bell.oga"
: > "$HOME/.local/share/sounds/freedesktop/stereo/message.oga"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export LANG=en_US.UTF-8
CFG="$HOME/.config/markhor"
SW=1280; SH=720
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

# --- named fixtures ---
export NX231_STATE="$TMPDIR/state" NX231_LOG="$TMPDIR/fixture.log"
: > "$NX231_LOG"
for tool in bluetoothctl pactl xrandr udisksctl lsblk paplay \
            systemctl pkexec e2label e2fsck fsck.fat resize2fs fstrim; do
    cp scripts/v231-fixtures.py "$TMPDIR/bin/$tool"
    chmod +x "$TMPDIR/bin/$tool"
done
export PATH="$TMPDIR/bin:$PATH"
echo "V231_FIXTURES stateful bluetoothctl/pactl/xrandr/udisksctl/lsblk (sandbox has no such hardware); df/du real"

fail() {
    echo "V231_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -20 "$NX231_LOG" 2>/dev/null || true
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
    if [ -z "${V231_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V231_KEEP tmp=$TMPDIR home=$HOME"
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
    wait_log "$TMPDIR/settings.log" "SETTINGS_HOST_SNAP page=$1" "snap $1"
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

# ===== dark default comp-off: Storage depth =====
rm -f "$CFG/dock.toml" "$CFG/metrics.toml" "$CFG/display.toml" "$CFG/sound.toml"
start_session dark
launch_settings storage
grep -q "SETTINGS_HOST_SNAP page=storage disks=6" "$TMPDIR/settings.log" \
  || fail "storage snap disks"
shot dark-settings-storage.png
status_check dark-settings-storage.png
# Details for the internal SSD: SMART + serial + interface.
click_action "host:disk-detail:/dev/sda"
shot dark-settings-storage-detail.png
status_check dark-settings-storage-detail.png
# Format is cancel-only proof.
click_action "modal:format:/dev/sdb1"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=format-fs" "format modal"
shot dark-settings-storage-format-modal.png
xdotool key Return; sleep 1
grep -q "Confirm formatting" "$TMPDIR/settings.log" \
  || fail "format confirm not armed"
shot dark-settings-storage-format-confirm.png
click_action "host:confirm-cancel"
grep -q "Cancelled" "$TMPDIR/settings.log" || fail "format cancel"
if grep -q "mkfs" "$NX231_LOG"; then fail "mkfs ran on cancel path"; fi
echo "V231_FORMAT_CANCEL_ONLY ok"
# Label rename on sda2 (fixture e2label via pkexec).
click_action "host:disk-detail:/dev/sda2"
click_action "host-field:disk-label"
xdotool key End; for i in 1 2 3 4 5 6 7 8 9 10 11 12; do xdotool key BackSpace; done; xdotool type "Data"; sleep 0.5
click_action "host:disk-label-apply"
grep -q "Confirm renaming" "$TMPDIR/settings.log" || fail "label confirm"
click_action "host:confirm"
wait_action "host:confirm:disk-label"
grep -q "pkexec e2label /dev/sda2 Data" "$NX231_LOG" \
  || fail "e2label argv not recorded"
echo "V231_LABEL_RENAME ok"
# Filesystem check: mounted root refuses; unmounted sdb1 checks.
click_action "host:disk-check:/dev/sda2"
grep -q "is mounted" "$TMPDIR/settings.log" || fail "mounted check refusal"
click_action "host:disk-detail:/dev/sdb1"
click_action "host:disk-check:/dev/sdb1"
click_action "host:confirm"
wait_action "host:confirm:disk-check"
grep -q "pkexec fsck.fat -n /dev/sdb1" "$NX231_LOG" || fail "fsck argv"
echo "V231_FS_CHECK ok"
# Grow sda2 (resize2fs via pkexec, confirm first).
click_action "host:disk-detail:/dev/sda2"
click_action "host:disk-grow:/dev/sda2"
click_action "host:confirm"
wait_action "host:confirm:disk-grow"
grep -q "pkexec resize2fs /dev/sda2" "$NX231_LOG" || fail "grow argv"
echo "V231_GROW ok"
# LUKS unlock: wrong passphrase fails honestly, right succeeds,
# passphrase never in any log.
click_action "host:disk-detail:/dev/sda3"
click_action "host-field:luks-pw"
xdotool type "wrong-pass"; sleep 0.5
click_action "host:luks-unlock"
wait_action "host:luks-unlock"
grep -q "unlock-result bad-passphrase" "$NX231_LOG" || fail "luks wrong pw"
click_action "host-field:luks-pw"
xdotool type "fixture-pass"; sleep 0.5
shot dark-settings-storage-luks.png
click_action "host:luks-unlock"
wait_log "$TMPDIR/settings.log" "Unlock .*done\|unlocked" "luks unlock"
grep -q "unlock-result ok" "$NX231_LOG" || fail "luks unlock ok"
if grep -q "fixture-pass\|wrong-pass" "$TMPDIR/settings.log" "$NX231_LOG"; then
    fail "LUKS passphrase leaked into a log"
fi
echo "V231_LUKS ok passphrase-not-logged"
# Empty Trash cancel-only.
click_action "host:trash-empty"
click_action "host:confirm-cancel"
[ -f "$HOME/.local/share/Trash/files/old.bin" ] || fail "trash emptied on cancel"
echo "V231_TRASH_CANCEL_ONLY ok"
stop_app

# ===== Bluetooth depth + async scan =====
launch_settings bluetooth
shot dark-settings-bluetooth.png
status_check dark-settings-bluetooth.png
click_action "host:bt-scan"
# While the fixture scan blocks for 3s, the UI must answer:
# switch page via sidebar search-free click on Sound row is
# fragile; instead assert status updated + window still
# paints (screenshot) before completion lands.
sleep 1
grep -q "Scan for Bluetooth devices" "$TMPDIR/settings.log" \
  || fail "scan status"
if grep -q "SETTINGS_ACTION_COMPLETE action=host:bt-scan" "$TMPDIR/settings.log"; then
    fail "scan completed instantly — async not proven"
fi
shot dark-settings-bluetooth-scanning.png
wait_action "host:bt-scan"
wait_log "$TMPDIR/settings.log" "SETTINGS_HOST_SNAP page=bluetooth disks=0 bt=3" "bt resnap"
shot dark-settings-bluetooth-discovered.png
echo "V231_BT_SCAN_ASYNC ok discovered=JBL"
# Pair + trust the discovered speaker, forget is cancel-only.
click_action "host:bt-pair:AA:BB:CC:DD:EE:03"
wait_action "host:bt-pair"
grep -q "bluetoothctl pair AA:BB:CC:DD:EE:03" "$NX231_LOG" || fail "pair argv"
click_action "host:bt-forget:AA:BB:CC:DD:EE:02"
click_action "host:confirm-cancel"
grep -q "bluetoothctl remove" "$NX231_LOG" && fail "forget ran on cancel"
echo "V231_BT_PAIR_FORGET_CANCEL ok"
# Discoverable toggle.
click_action "host:bt-discoverable"
wait_action "host:bt-discoverable"
grep -q "bluetoothctl discoverable on" "$NX231_LOG" || fail "discoverable argv"
stop_app

# ===== Sound depth =====
launch_settings sound
shot dark-settings-sound.png
status_check dark-settings-sound.png
# Output port modal: Speakers -> Headphones.
click_action "modal:sound-port-out"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=sound-port-out" "port modal"
shot dark-settings-sound-port-modal.png
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:sink-port"
grep -q "pactl set-sink-port alsa_output.pci.analog-stereo analog-output-headphones" "$NX231_LOG" \
  || fail "sink port argv"
echo "V231_SOUND_PORT ok"
# Input mute + per-app mute.
click_action "host:input-mute-toggle"
wait_action "host:input-mute-toggle"
grep -q "pactl set-source-mute @DEFAULT_SOURCE@ 1" "$NX231_LOG" || fail "input mute argv"
click_action "host:app-mute:42"
wait_action "host:app-mute"
grep -q "pactl set-sink-input-mute 42 1" "$NX231_LOG" || fail "app mute argv"
echo "V231_SOUND_INPUT_APP ok"
# Balance slider click (right of centre) + volume slider.
click_action "hslider:balance"
sleep 1
grep -q "pactl set-sink-volume @DEFAULT_SINK@" "$NX231_LOG" || fail "balance argv"
# Alert sound modal -> message.oga, then play.
click_action "modal:alert-sound"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=alert-sound" "alert modal"
xdotool key Down; sleep 0.3; xdotool key Down; sleep 0.3; xdotool key Return; sleep 1
grep -q "alert_sound" "$CFG/sound.toml" || fail "alert token not saved"
click_action "host:alert-play"
wait_action "host:alert-play"
grep -q "paplay .*message.oga" "$NX231_LOG" || fail "paplay argv"
echo "V231_ALERT_SOUND ok"
stop_app

# ===== Displays depth =====
launch_settings displays
shot dark-settings-displays.png
status_check dark-settings-displays.png
# Resolution modal for HDMI-1: 1920x1080@144 -> @60, Keep.
click_action "modal:display-mode:HDMI-1"
wait_log "$TMPDIR/settings.log" "SETTINGS_MODAL open kind=display-mode:HDMI-1" "mode modal"
shot dark-settings-displays-mode-modal.png
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:disp-mode"
grep -q "xrandr --output HDMI-1 --mode 1920x1080 --rate 60" "$NX231_LOG" \
  || fail "mode argv"
shot dark-settings-displays-keep-revert.png
click_action "host:disp-keep"
grep -q "kept (saved for login)" "$TMPDIR/settings.log" || fail "disp keep"
grep -q 'mode = "1920x1080"' "$CFG/display.toml" || fail "display.toml mode"
echo "V231_DISPLAY_MODE_KEEP ok"
# Rotation with revert (cancel path): apply left, revert now.
click_action "modal:display-rotation:HDMI-1"
wait_log "$TMPDIR/settings.log" "display-rotation" "rotation modal"
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
wait_action "host:disp-rotate"
grep -q "xrandr --output HDMI-1 --rotate left" "$NX231_LOG" || fail "rotate argv"
click_action "host:disp-revert"
wait_action "host:disp-revert"
grep -q "xrandr --output HDMI-1 --rotate normal" "$NX231_LOG" || fail "revert argv"
echo "V231_DISPLAY_ROTATE_REVERT ok"
# Arrange mirror + primary.
click_action "modal:display-arrange:HDMI-1"
wait_log "$TMPDIR/settings.log" "display-arrange" "arrange modal"
xdotool key Return; sleep 1
wait_action "host:disp-arrange"
grep -q "xrandr --output HDMI-1 --same-as Virtual-1" "$NX231_LOG" || fail "mirror argv"
click_action "host:disp-keep"
click_action "host:disp-primary:HDMI-1"
wait_action "host:disp-primary"
grep -q "xrandr --output HDMI-1 --primary" "$NX231_LOG" || fail "primary argv"
click_action "host:disp-keep"
grep -q 'primary = "HDMI-1"' "$CFG/display.toml" || fail "display.toml primary"
echo "V231_DISPLAY_ARRANGE_PRIMARY ok"
stop_app
stop_session

# ===== light default comp-off =====
start_session light
page_shot storage light-settings-storage.png
page_shot bluetooth light-settings-bluetooth.png
page_shot sound light-settings-sound.png
page_shot displays light-settings-displays.png
stop_session

# ===== dark font17 comp-off =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
page_shot storage dark-font17-settings-storage.png
page_shot bluetooth dark-font17-settings-bluetooth.png
page_shot sound dark-font17-settings-sound.png
page_shot displays dark-font17-settings-displays.png
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V231_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
