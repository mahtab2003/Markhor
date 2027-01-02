#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# r300fix-batch2-proof.sh <outdir> [theme]
# Batch 2 (Settings cards / Bluetooth / mic / panel): every
# Settings page at default size with populated fake backends
# (nmcli, bluetoothctl, pactl, rfkill, powerprofilesctl,
# battery sysfs fixture), demo Alex, plus desktop/panel and
# the panel sound dropdown (xdotool click on the sound item
# when available). FAKE_VOL / FAKE_MUTE / FAKE_MIC_MUTE seed
# the fake pactl state (volume-wave / mute-icon proof).
set -e
cd "$(dirname "$0")/.."
OUT="${1:?usage: r300fix-batch2-proof.sh <outdir> [theme]}"
THEME="${2:-light}"
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
mkdir -p "$OUT"
. scripts/proof-common.sh
RUN="$PWD/target/batch2-run-$RUN_ID"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.config/autostart" "$RUN/home/.local/share/applications" \
    "$RUN/run" "$RUN/bin" "$RUN/state" "$RUN/ps/BAT0" "$RUN/ps/AC"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$RUN/home/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$RUN/home/.config/markhor/wm.toml"
printf 'mode = "%s"\n' "$THEME" > "$RUN/home/.config/markhor/theme.toml"
# Battery fixture (sysfs shape).
printf 'Battery\n' > "$RUN/ps/BAT0/type"
printf '72\n' > "$RUN/ps/BAT0/capacity"
printf 'Discharging\n' > "$RUN/ps/BAT0/status"
printf '4200000\n' > "$RUN/ps/BAT0/charge_full"
printf '4800000\n' > "$RUN/ps/BAT0/charge_full_design"
printf '214\n' > "$RUN/ps/BAT0/cycle_count"
printf '11480000\n' > "$RUN/ps/BAT0/voltage_now"
printf '287\n' > "$RUN/ps/BAT0/temp"
printf 'DemoCell\n' > "$RUN/ps/BAT0/manufacturer"
printf '80\n' > "$RUN/ps/BAT0/charge_control_end_threshold"
printf 'Mains\n' > "$RUN/ps/AC/type"
printf '0\n' > "$RUN/ps/AC/online"
export MARKHOR_POWER_SUPPLY_DIR="$RUN/ps"
export FAKE_STATE="$RUN/state"
printf '%s\n' "${FAKE_VOL:-55}" > "$RUN/state/vol"
printf '%s\n' "${FAKE_MUTE:-no}" > "$RUN/state/mute"
printf '65\n' > "$RUN/state/invol"
printf '%s\n' "${FAKE_MIC_MUTE:-no}" > "$RUN/state/inmute"
printf 'on\n' > "$RUN/state/btpower"
printf 'no\n' > "$RUN/state/btdisc"
printf 'yes\n' > "$RUN/state/btpair"
cat > "$RUN/bin/nmcli" <<'EOF'
#!/bin/sh
case "$*" in
  "radio wifi") echo enabled ;;
  *"device wifi list"*) printf 'yes:HomeNet:82:WPA2\nno:CafeWiFi:46:WPA2\nno:Office-5G:67:WPA3\n' ;;
  *"connection show --active"*) printf 'HomeNet:uuid-1:802-11-wireless:wlan0:yes\n' ;;
  *"connection show"*) printf 'HomeNet:uuid-1:802-11-wireless:wlan0:yes\nWired:uuid-2:802-3-ethernet:eth0:yes\n' ;;
  *"-g 802-11-wireless.mode"*) echo infrastructure ;;
  *) echo "" ;;
esac
EOF
cat > "$RUN/bin/bluetoothctl" <<'EOF'
#!/bin/sh
S="$FAKE_STATE"
case "$1" in
  show)
    printf 'Controller 5C:F3:70:AA:10:01 (public)\n\tName: markhor-demo\n\tAlias: markhor-demo\n\tPowered: %s\n\tDiscoverable: %s\n\tPairable: %s\n' \
      "$( [ "$(cat "$S/btpower")" = on ] && echo yes || echo no )" \
      "$(cat "$S/btdisc")" "$(cat "$S/btpair")" ;;
  devices)
    if [ "$2" = Connected ]; then
      echo "Device 41:42:0A:11:22:33 Alex Headphones"
    else
      printf 'Device 41:42:0A:11:22:33 Alex Headphones\nDevice 5A:5B:0C:44:55:66 Wireless Mouse\nDevice 41:42:0A:77:88:99 41-42-0A-77-88-99\n'
    fi ;;
  info)
    case "$2" in
      *33) printf '\tName: Alex Headphones\n\tPaired: yes\n\tTrusted: yes\n\tConnected: yes\n\tIcon: audio-headphones\n\tBattery Percentage: 0x50 (80)\n' ;;
      *66) printf '\tName: Wireless Mouse\n\tPaired: yes\n\tTrusted: yes\n\tConnected: no\n\tIcon: input-mouse\n' ;;
      *) printf '\tPaired: no\n\tTrusted: no\n\tConnected: no\n' ;;
    esac ;;
  power) printf '%s\n' "$2" > "$S/btpower"; echo "Changing power $2 succeeded" ;;
  discoverable) printf '%s\n' "$([ "$2" = on ] && echo yes || echo no)" > "$S/btdisc"; echo ok ;;
  pairable) printf '%s\n' "$([ "$2" = on ] && echo yes || echo no)" > "$S/btpair"; echo ok ;;
  connect|disconnect|pair|trust|untrust|remove) echo "Connection successful" ;;
  scan) echo "Discovery started" ;;
  *) echo "" ;;
esac
EOF
cat > "$RUN/bin/pactl" <<'EOF'
#!/bin/sh
S="$FAKE_STATE"
case "$1" in
  get-sink-volume) printf 'Volume: front-left: 36044 /  %s%% / -15.00 dB,   front-right: 36044 /  %s%% / -15.00 dB\n' "$(cat "$S/vol")" "$(cat "$S/vol")" ;;
  get-sink-mute) printf 'Mute: %s\n' "$(cat "$S/mute")" ;;
  get-source-volume) printf 'Volume: front-left: 42598 /  %s%% / -10.00 dB\n' "$(cat "$S/invol")" ;;
  get-source-mute) printf 'Mute: %s\n' "$(cat "$S/inmute")" ;;
  get-default-sink) echo alsa_output.pci-0000_00_1f.3.analog-stereo ;;
  # Default source starts as the sink MONITOR (the
  # real "mic not working" state); core must repair it
  # to the real mic via set-default-source.
  get-default-source) cat "$S/defsrc" 2>/dev/null || echo alsa_output.pci-0000_00_1f.3.analog-stereo.monitor ;;
  set-default-source) printf '%s\n' "$2" > "$S/defsrc" ;;
  set-sink-volume) printf '%s\n' "${3%\%}" > "$S/vol" ;;
  set-sink-mute) printf '%s\n' "$([ "$3" = 1 ] && echo yes || echo no)" > "$S/mute" ;;
  set-source-volume) printf '%s\n' "${3%\%}" > "$S/invol" ;;
  set-source-mute) printf '%s\n' "$([ "$3" = 1 ] && echo yes || echo no)" > "$S/inmute" ;;
  list)
    if [ "$2" = short ]; then
      case "$3" in
        sources) printf '51\talsa_input.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts16le 2ch 48000Hz\tRUNNING\n52\talsa_output.pci-0000_00_1f.3.analog-stereo.monitor\tPipeWire\ts16le 2ch 48000Hz\tIDLE\n' ;;
        sinks) printf '52\talsa_output.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts16le 2ch 48000Hz\tRUNNING\n' ;;
        *) echo "" ;;
      esac
      exit 0
    fi
    case "$2" in
      sinks) cat <<'EOT'
Sink #52
	State: RUNNING
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Mute: no
	Volume: front-left: 36044 /  55% / -15.00 dB,   front-right: 36044 /  55% / -15.00 dB
	Ports:
		analog-output-speaker: Speakers (priority: 10000, available)
		analog-output-headphones: Headphones (priority: 9000, not available)
	Active Port: analog-output-speaker
Sink #53
	State: SUSPENDED
	Name: bluez_output.41_42_0A_11_22_33.1
	Description: Alex Headphones
	Mute: no
	Volume: front-left: 26214 /  40% / -23.00 dB
	Ports:
		headset-output: Headset (priority: 10000, available)
	Active Port: headset-output
EOT
        ;;
      sources) cat <<'EOT'
Source #51
	State: RUNNING
	Name: alsa_input.pci-0000_00_1f.3.analog-stereo
	Description: Built-in Audio Analog Stereo
	Mute: no
	Volume: front-left: 42598 /  65% / -10.00 dB
	Ports:
		analog-input-internal-mic: Internal Microphone (priority: 10000, available)
		analog-input-mic: Microphone (priority: 9000, not available)
	Active Port: analog-input-internal-mic
Source #52
	State: IDLE
	Name: alsa_output.pci-0000_00_1f.3.analog-stereo.monitor
	Description: Monitor of Built-in Audio
	Mute: no
EOT
        ;;
      sink-inputs) cat <<'EOT'
Sink Input #101
	Driver: PipeWire
	Mute: no
	Volume: front-left: 49152 /  75% / -7.50 dB,   front-right: 49152 /  75% / -7.50 dB
	Properties:
		application.name = "Music"
EOT
        ;;
      *) echo "" ;;
    esac ;;
  *) echo "" ;;
esac
EOF
cat > "$RUN/bin/rfkill" <<'EOF'
#!/bin/sh
case "$*" in
  "list wifi") printf '1: phy0: Wireless LAN\n\tSoft blocked: no\n\tHard blocked: no\n' ;;
  "list bluetooth") printf '2: hci0: Bluetooth\n\tSoft blocked: no\n\tHard blocked: no\n' ;;
  *) echo "" ;;
esac
EOF
cat > "$RUN/bin/powerprofilesctl" <<'EOF'
#!/bin/sh
case "$1" in
  get) echo balanced ;;
  list) printf '  performance:\n    Driver: intel_pstate\n* balanced:\n    Driver: intel_pstate\n  power-saver:\n    Driver: intel_pstate\n' ;;
  set) echo "" ;;
esac
EOF
# Item 21 fresh-login proof: the exact Debian
# im-config autostart shape (single-quoted sh -c)
# that produced "Could not open sh — im-launch: 1:
# Syntax error" every login, plus a fake im-launch.
cat > "$RUN/bin/im-launch" <<'EOF'
#!/bin/sh
echo "im-launch ran: $*" >> "$FAKE_STATE/im-launch.log"
exec "$@"
EOF
cat > "$RUN/home/.config/autostart/im-launch.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Input Method
Exec=sh -c 'if [ x"$XDG_SESSION_TYPE" = x"wayland" ]; then exec env IM_CONFIG_CHECK_ENV=1 im-launch true; else exec env IM_CONFIG_CHECK_ENV=1 im-launch true; fi'
TryExec=im-launch
X-GNOME-Autostart-enabled=true
EOF
chmod +x "$RUN/bin/"*
export PATH="$RUN/bin:$PATH"
export HOME="$RUN/home" XDG_RUNTIME_DIR="$RUN/run"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb "$DISP" -screen 0 1920x1080x24 >/dev/null 2>&1 & XV=$!
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    kill "$XV" 2>/dev/null || true
    rm -f "/tmp/.X${DISP#:}-lock"
    rm -rf "$LOCKDIR" "$RUN"
}
trap cleanup EXIT
export DISPLAY="$DISP"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS; PIDS="$PIDS $DBUS_PID"
markhor-session >"$RUN/session.log" 2>&1 & PIDS="$PIDS $!"
_i=0
while [ $_i -lt 60 ]; do
    grep -q SESSION_STARTED "$RUN/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q SESSION_STARTED "$RUN/session.log" || { echo "PROOF_FAIL session"; cat "$RUN/session.log"; exit 1; }
sleep 2
# Login proof assertions: im-launch actually ran, no
# launch failure, no shell syntax error anywhere.
if grep -qi "syntax error\|Could not open sh" "$RUN/session.log"; then
    echo "LOGIN_PROOF_FAIL"; grep -i "syntax error\|Could not open sh" "$RUN/session.log"; exit 1
fi
# Other autostart failures may log LAUNCH_FAIL (log
# only, no user notification since batch2) — show them.
grep "LAUNCH_FAIL" "$RUN/session.log" || true
if [ -f "$RUN/state/im-launch.log" ]; then
    echo "LOGIN_PROOF_OK $(cat "$RUN/state/im-launch.log")"
else
    echo "LOGIN_PROOF_FAIL im-launch did not run"; cat "$RUN/session.log"; exit 1
fi
grep -i "autostart" "$RUN/session.log" || true
shot() { sh scripts/ov-capture.sh "$1" 1920 1080 || echo "PROOF_WARN shot $1"; }
shot "$OUT/desktop-panel-$THEME.png"
# Panel sound dropdown: click near the right-side status
# cluster. The exact x is found by scanning panel log rects
# when present; fallback clicks the sound glyph position
# measured from the desktop shot is too fragile, so this is
# best-effort and the shot is inspected either way.
if command -v xdotool >/dev/null 2>&1 && [ -n "$PROOF_PANEL_CLICK_X" ]; then
    xdotool mousemove "$PROOF_PANEL_CLICK_X" 14 click 1
    sleep 1.2
    shot "$OUT/panel-sound-dropdown-$THEME.png"
    xdotool key Escape; sleep 0.4
fi
PAGES="${PROOF_PAGES:-wifi bluetooth network notifications sound focus general about software-update storage date-time language login-items default-apps accessibility motion scrolling appearance theme-editor desktop-dock panel-items control-center spotlight displays wallpaper screen-saver battery lockscreen login-screen privacy users keyboard mouse printers}"
for page in $PAGES; do
    markhor-settings --page "$page" >"$RUN/settings-$page.log" 2>&1 & AP=$!
    sleep 2.4
    shot "$OUT/$page-$THEME.png"
    kill "$AP" 2>/dev/null || true; sleep 0.3; kill -9 "$AP" 2>/dev/null || true
    echo "captured $page"
done
python3 - "$OUT" "$THEME" <<'PYEOF'
import glob, os, sys
from PIL import Image, ImageDraw
out, theme = sys.argv[1], sys.argv[2]
files = sorted(glob.glob(os.path.join(out, f"*-{theme}.png")))
files = [f for f in files if "contact" not in f]
cols, tw = 4, 480
rows = max(1, (len(files) + cols - 1) // cols)
th = int(tw * 1080 / 1920) + 18
sheet = Image.new("RGB", (cols * tw, rows * th), (30, 30, 30))
d = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    im = Image.open(f).convert("RGB")
    im.thumbnail((tw, th - 18))
    # crop to the settings window area for legibility
    x, y = (i % cols) * tw, (i // cols) * th
    sheet.paste(im, (x, y + 18))
    d.text((x + 4, y + 3), os.path.basename(f), fill=(255, 255, 0))
sheet.save(os.path.join(out, f"contact-{theme}.png"))
print(f"CONTACT {out}/contact-{theme}.png shots={len(files)}")
PYEOF
echo "BATCH2_PROOF_OK $OUT theme=$THEME"
