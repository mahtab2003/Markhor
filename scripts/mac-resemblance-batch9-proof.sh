#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Batch 9 proof: Settings > Mouse & Trackpad libinput
# click/scroll methods + toggles, and the honest X11
# gesture limit with keyboard equivalents.
# Fixture disclosed: this Xvfb host has no trackpad, so a
# stub xinput reports one pointer with libinput props.
# Real hardware remains unproven. Xvfb + demo identity.
set -eu
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
OUT=docs/screenshots/mac-resemblance
mkdir -p "$OUT"
DEMO=$(mktemp -d /tmp/markhor-demo.XXXXXX)
trap 'kill ${XVFB:-} ${WM:-} ${SET:-} 2>/dev/null || true; rm -rf "$DEMO"' EXIT
mkdir -p "$DEMO/.config/markhor" "$DEMO/bin"
cat > "$DEMO/bin/xinput" <<'EOF'
#!/bin/sh
case "$1" in
  list)
    echo "Demo Trackpad id=10 [slave pointer (2)]"
    ;;
  list-props)
    cat <<'PROPS'
Device 'Demo Trackpad':
	libinput Natural Scrolling Enabled (285):	1
	libinput Tapping Enabled (300):	1
	libinput Accel Speed (290):	0.000000
	libinput Accel Profile Enabled (291):	1, 0
	libinput Click Method Enabled (310):	0, 1
	libinput Scroll Method Enabled (312):	1, 0, 0
	libinput Middle Emulation Enabled (313):	0
	libinput Disable While Typing Enabled (314):	1
	libinput Tapping Drag Enabled (315):	1
	libinput Tapping Drag Lock Enabled (316):	0
	libinput Left Handed Enabled (317):	0
PROPS
    ;;
  set-prop)
    echo "$@" >> "$HOME/xinput.log"
    ;;
esac
EOF
chmod +x "$DEMO/bin/xinput"
export PATH="$DEMO/bin:$PATH"
Xvfb "$DISP" -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB=$!
sleep 1
export DISPLAY="$DISP" HOME="$DEMO" USER=alex HOSTNAME=markhor-demo
markhor-wm >"$DEMO/wm.log" 2>&1 &
WM=$!
sleep 2
markhor-settings --page mouse >"$DEMO/settings.log" 2>&1 &
SET=$!
sleep 5
# New trackpad rows sit below the fold: scroll the
# Settings content column down to them.
xdotool mousemove 700 400
for i in 1 2 3 4; do xdotool click 5; sleep 0.2; done
sleep 1
import -window root "$OUT/batch9-settings-trackpad.png"
echo "BATCH9_PROOF_OK"
