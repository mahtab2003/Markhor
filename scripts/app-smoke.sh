#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# app-smoke.sh <binary> <shot-name> [wait-seconds] [extra-args...]
# Standalone Xvfb run of one app with HOME=/tmp/nxapp-home
# (prepared by the caller); captures the root window via the
# rootdump example + PIL to /tmp/<shot-name>.png and prints the
# app's stdout.
BIN="$1"; SHOT="$2"; WAIT="${3:-3}"; shift 3 2>/dev/null || shift $#
export HOME=/tmp/nxapp-home
REPO=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
Xvfb :91 -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB_PID=$!
sleep 1
DISPLAY=:91 "$REPO/target/debug/$BIN" "$@" >"/tmp/$SHOT.log" 2>&1 &
APP_PID=$!
sleep "$WAIT"
DISPLAY=:91 RD_OUT="/tmp/$SHOT.rgb" "$REPO/target/debug/examples/rootdump" >/dev/null 2>&1
python3 - "/tmp/$SHOT.rgb" "/tmp/$SHOT.png" <<'PYEOF'
import sys
from PIL import Image
raw, out = sys.argv[1], sys.argv[2]
d = open(raw, 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
img.save(out)
PYEOF
kill $APP_PID 2>/dev/null
kill $XVFB_PID 2>/dev/null
cat "/tmp/$SHOT.log"
