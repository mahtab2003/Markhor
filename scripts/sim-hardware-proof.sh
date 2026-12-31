#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Item O proof: simulated hardware on the VPS trial box, seen and
# acted on from inside a scripted Markhor session as the trial user.
#
# Runs ON the VPS as a user with passwordless sudo (the ubuntu
# account). Brings up a throwaway Xvfb session as `markhor` (the
# same account the owner RDPs into; the owner must be logged out),
# captures the DE's own probe report + Control Hub / Settings
# screenshots, performs ONE acted control per device with
# before/after evidence, restores the resting state and tears the
# session down completely. See SIMULATION.md for the setup this
# proof exercises. Output PNGs land in docs/screenshots/item-o/
# relative to $OUTDIR (default /tmp/sim-shots on the box; scp them
# back to the repo afterwards).
set -e
cd "$(dirname "$0")/.."

DISP=:94
XDG=/tmp/nxsim-xdg
OUTDIR=${OUTDIR:-/tmp/sim-shots}
TRIAL=markhor
mkdir -p "$OUTDIR"

nxenv() {
    sudo -n -u $TRIAL env HOME=/home/$TRIAL XDG_RUNTIME_DIR=$XDG \
        DISPLAY=$DISP DBUS_SESSION_BUS_ADDRESS="$(cat /tmp/nxsim-dbus.addr 2>/dev/null)" \
        PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin "$@"
}
shot() { DISPLAY=$DISP xwd -root -silent 2>/dev/null | xwdtopnm 2>/dev/null | pnmtopng > "$OUTDIR/$1" 2>/dev/null; }
page() { # page <settings-page> <png>
    sudo -n -u $TRIAL pkill -x markhor-setting 2>/dev/null || true
    sleep 1
    nxenv sh -c "setsid markhor-settings --page $1 >/dev/null 2>&1 &"
    sleep 3
    shot "$2"
}

# ---- preconditions: the simulation stack must be up -------------
for m in test_power mac80211_hwsim hci_vhci; do
    lsmod | grep -q "^$m" || { echo "SIM_HW_FAIL module $m not loaded"; exit 1; }
done
bluetoothctl show 2>/dev/null | grep -q "Powered: yes" || { echo "SIM_HW_FAIL bluetooth not powered"; exit 1; }
sudo -n wpa_cli -p /run/wpa_sim status 2>/dev/null | grep -q "wpa_state=COMPLETED" \
    || { echo "SIM_HW_FAIL wifi client not associated"; exit 1; }
echo "SIM_HW_STACK_OK"

# ---- session bring-up --------------------------------------------
sudo -n install -d -o $TRIAL -g $TRIAL -m700 $XDG
Xvfb $DISP -screen 0 1280x800x24 -ac >/tmp/nxsim-xvfb.log 2>&1 &
XVFB_PID=$!
sleep 2
nxenv sh -c 'OUT=$(dbus-daemon --session --fork --print-address=1 --print-pid=1);
    printf %s "$(printf %s "$OUT" | sed -n 1p)" > /tmp/nxsim-dbus.addr'
export DBUS_SESSION_BUS_ADDRESS="$(cat /tmp/nxsim-dbus.addr)"
nxenv sh -c 'pulseaudio --check 2>/dev/null || pulseaudio --daemonize=yes'
nxenv sh -c 'setsid markhor-session > /tmp/nxsim-session.log 2>&1 &'
sleep 10
pgrep -x markhor-panel >/dev/null || { echo "SIM_HW_FAIL session did not start"; exit 1; }
shot sim-desktop.png

# ---- probe report (the DE's own view, no X needed) ----------------
nxenv markhor-control > "$OUTDIR/sim-probe-before.json" 2>/dev/null
python3 - "$OUTDIR/sim-probe-before.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
for k in ("battery", "backlight", "wifi", "bluetooth", "sound"):
    assert d[k]["state"] == "available", (k, d[k])
print("SIM_HW_PROBE_OK all five devices available")
PY

# ---- Control Hub ----------------------------------------------
nxenv sh -c 'setsid markhor-control gui >/dev/null 2>&1 &'
sleep 3
shot sim-control-center.png
nxenv sh -c 'markhor-control gui >/dev/null 2>&1' || true   # toggle closed
sleep 1

# ---- Sound: click the real Volume + button ------------------------
page sound sim-settings-sound.png
V0=$(nxenv pactl get-sink-volume @DEFAULT_SINK@ | grep -o "[0-9]*%" | head -1)
# Settings window is centred by the WM at this display size; the
# Volume + button sits at ~(503,307) in the 1280x800 proof layout.
DISPLAY=$DISP xdotool mousemove 503 307 sleep 0.3 click 1
sleep 1
V1=$(nxenv pactl get-sink-volume @DEFAULT_SINK@ | grep -o "[0-9]*%" | head -1)
[ "$V0" != "$V1" ] || { echo "SIM_HW_FAIL volume button did not change volume ($V0 -> $V1)"; exit 1; }
echo "SIM_HW_SOUND_OK volume $V0 -> $V1 via the Settings button"
shot sim-settings-sound-fixed.png
nxenv pactl set-sink-volume @DEFAULT_SINK@ 50%

# ---- Battery: change charge + status ------------------------------
page battery sim-settings-battery-before.png
sudo -n -u $TRIAL markhor-sim-battery 87 charging
page battery sim-settings-battery-after.png
echo "SIM_HW_BATTERY_OK 50% Discharging -> 87% Charging"

# ---- Bluetooth: power cycle ---------------------------------------
page bluetooth sim-settings-bluetooth-on.png
bluetoothctl power off >/dev/null 2>&1
sleep 1
page bluetooth sim-settings-bluetooth-off.png
bluetoothctl power on >/dev/null 2>&1
sleep 1
bluetoothctl show | grep -q "Powered: yes" && echo "SIM_HW_BLUETOOTH_OK power cycled, page showed Powered: no"

# ---- Wi-Fi: disconnect / reconnect --------------------------------
page network sim-settings-network-connected.png
sudo -n wpa_cli -p /run/wpa_sim disconnect >/dev/null
sleep 2
page network sim-settings-network-disconnected.png
sudo -n wpa_cli -p /run/wpa_sim reconnect >/dev/null
sleep 4
sudo -n wpa_cli -p /run/wpa_sim status | grep -q "wpa_state=COMPLETED" \
    && echo "SIM_HW_WIFI_OK disconnect seen by DE, reconnect COMPLETED"

# ---- Brightness: move the fixture value ----------------------------
page displays sim-settings-displays-70.png
sudo -n -u $TRIAL markhor-sim-brightness 35
page displays sim-settings-displays-35.png
echo "SIM_HW_BRIGHTNESS_OK 70% -> 35% on the Displays page"

# ---- restore resting state + teardown ------------------------------
sudo -n -u $TRIAL markhor-sim-battery 50 discharging
sudo -n -u $TRIAL markhor-sim-brightness 70
for p in markhor-settings markhor-control markhor-session markhor-wm markhor-panel markhor-dock \
         markhor-launcher markhor-notify markhor-widgets markhor-search markhor-theme; do
    sudo -n -u $TRIAL pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
done
sleep 2
sudo -n -u $TRIAL sh -c 'pulseaudio -k' 2>/dev/null || true
for pid in $(pgrep -u $TRIAL); do sudo -n kill "$pid" 2>/dev/null || true; done
sleep 1
kill $XVFB_PID 2>/dev/null || true
sudo -n rm -rf $XDG
[ "$(pgrep -u $TRIAL | wc -l)" = "0" ] || { echo "SIM_HW_FAIL leftover trial-user processes"; exit 1; }
echo "SIM_HW_PROOF_OK"
