#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v037-proof.sh — v0.0.37 proof: icon round.
# (1) scripts/icon-audit.py: 21 first-party + 70 third-party,
#     missing/generic must be 0.
# (2) Contact sheet of the 21 first-party + 3 markhor-extra tiles
#     rendered from the shipped SVGs.
# (3) Real comp-on session under Xvfb at 1920x1080: Dock
#     (desktop), Markpad, Moonlight, Files — light + dark.
# Captures docs/screenshots/v0.0.37/.
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.37
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V037_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
python3 scripts/icon-audit.py > "$TMPDIR/icon-audit.log" 2>&1 \
    || fail "icon audit"
grep -q "missing/generic list (0)" "$TMPDIR/icon-audit.log" \
    || { cat "$TMPDIR/icon-audit.log"; fail "icon audit missing/generic nonzero"; }
grep -E "^==|totals" "$TMPDIR/icon-audit.log"
echo "ICON_AUDIT_OK"
# Contact sheet from shipped SVGs (rsvg-convert + PIL).
python3 - "$OUT/contact-sheet.png" <<'PYEOF' || fail "contact sheet"
import glob, io, os, subprocess, sys
from PIL import Image, ImageDraw
files = sorted(glob.glob("assets/icons/hicolor/scalable/apps/markhor-*.svg")) \
    + sorted(glob.glob("assets/icons/markhor-extra/*.svg"))
assert len(files) == 24, files
cell, cols = 160, 6
rows = (len(files) + cols - 1) // cols
sheet = Image.new("RGB", (cols * cell, rows * (cell + 24)), (240, 240, 242))
draw = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    png = subprocess.run(["rsvg-convert", "-w", "128", "-h", "128", f],
                         capture_output=True, check=True).stdout
    icon = Image.open(io.BytesIO(png)).convert("RGBA")
    x, y = (i % cols) * cell, (i // cols) * (cell + 24)
    sheet.paste(icon, (x + 16, y + 8), icon)
    draw.text((x + 16, y + cell - 8),
              os.path.basename(f).replace(".svg", ""), fill=(30, 30, 30))
sheet.save(sys.argv[1])
print("CONTACT_SHEET_OK", len(files))
PYEOF
W=1920; H=1080
export HOME="$PWD/target/v037-home-$RUN_ID"
export TMPDIR="$PWD/target/v037-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for p in $APP_PIDS; do
        for c in $(pgrep -P "$p" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$p"
    done
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"; echo "CAP_OK $1"
}
shots() {
    cap "$1-desktop-dock"
    markhorctl launcher launchpad >/dev/null 2>&1 || true
    sleep 2.5; cap "$1-launchpad"
    xdotool key Escape; sleep 1.2
    markhorctl launcher spotlight >/dev/null 2>&1 || true
    sleep 1.5; xdotool type --delay 100 "calc"; sleep 1.2
    cap "$1-spotlight"
    xdotool key Escape; sleep 0.8
    markhor-files "$HOME/Documents" >"$TMPDIR/files-$1.log" 2>&1 &
    FPID=$!; APP_PIDS="$APP_PIDS $FPID"
    sleep 3; cap "$1-files"
    kill_pid "$FPID"; sleep 0.8
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 4
shots light
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
shots dark
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.37/*.png"))
assert len(files) == 9, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 9, "duplicate screenshots"
print("V037_SHOTS_OK", len(files))
PYEOF
echo "V037_PROOF_OK"
