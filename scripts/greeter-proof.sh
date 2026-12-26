#!/bin/bash
# Greeter proof: --check must report liblightdm presence
# honestly, real mode must refuse (not hang/black-screen)
# when LightDM is absent, and --demo must render the login
# card under Xvfb (screenshot kept when scrot exists).
# A real LightDM seat test is still owed — this script
# cannot prove the daemon conversation.
# Usage: scripts/greeter-proof.sh [path-to-markhor-greeter] [shot.png]
set -u
BIN="${1:-target/debug/markhor-greeter}"
SHOT="${2:-/tmp/markhor-greeter-demo.png}"
[ -x "$BIN" ] || { echo "GREETER_PROOF_FAIL no binary $BIN"; exit 1; }

OUT=$("$BIN" --check); CODE=$?
echo "GREETER_PROOF check: $OUT (exit $CODE)"
if echo "$OUT" | grep -q "missing"; then
    [ "$CODE" = "2" ] || { echo "GREETER_PROOF_FAIL check exit"; exit 1; }
    OUT=$("$BIN" 2>&1); CODE=$?
    echo "GREETER_PROOF real-mode without LightDM: $OUT (exit $CODE)"
    [ "$CODE" = "1" ] || { echo "GREETER_PROOF_FAIL real mode must refuse"; exit 1; }
fi

DISP=:97
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
XPID=$!
sleep 1
DISPLAY=$DISP HOME="$(mktemp -d)" "$BIN" --demo > /tmp/markhor-greeter-demo.log 2>&1 &
GPID=$!
sleep 2
if ! kill -0 $GPID 2>/dev/null; then
    echo "GREETER_PROOF_FAIL demo exited early"; cat /tmp/markhor-greeter-demo.log
    kill $XPID 2>/dev/null; exit 1
fi
grep -q GREETER_DEMO_READY /tmp/markhor-greeter-demo.log \
    || { echo "GREETER_PROOF_FAIL no demo ready"; kill $GPID $XPID; exit 1; }
if command -v scrot >/dev/null; then
    DISPLAY=$DISP scrot -o "$SHOT" && echo "GREETER_PROOF screenshot=$SHOT"
fi
kill $GPID $XPID 2>/dev/null
echo "GREETER_PROOF_OK (demo render only; real LightDM seat unproven)"
