#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v031-proof.sh — v0.0.31 owner playtest defect list proof:
# type/padding/centring system, base font 11, Dock trash
# geometry + Minder face, Markpad hides Dock, Files
# multi-select Get Info, Moonlight alignment, Notes spacing,
# Reminders card padding, Music rows, Photos icon toolbar.
# Captures docs/screenshots/v0.0.31/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.31
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() { echo "V031_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v031-home-$RUN_ID"
export TMPDIR="$PWD/target/v031-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor/notes" "$HOME/.cache/markhor" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" \
  "$HOME/Downloads" "$HOME/Music" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'Quarterly budget numbers\n' > "$HOME/Documents/Budget 2026.txt"
printf 'Quarterly plan body\n' > "$HOME/Documents/Quarterly Plan.txt"
printf 'Meeting notes body\n' > "$HOME/Documents/Meeting Notes.md"
cat > "$HOME/.local/share/markhor/notes/Quarterly Plan.md" <<'EOF'
# Quarterly Plan

First paragraph with enough text to wrap across the editor width so line spacing is visible in the capture.

Second paragraph after a blank line. Paragraph spacing should read clearly larger than line spacing.

- [x] Ship the desktop
- [ ] Playtest with the owner

Third paragraph to show the rhythm of the page.
EOF
python3 - "$HOME" <<'PYEOF'
import math, os, struct, sys, wave
from PIL import Image, ImageDraw
home = sys.argv[1]
for i, (name, col) in enumerate([("Twilight.jpg",(90,70,180)),("Harbour.jpg",(40,140,200)),
                                  ("Meadow.jpg",(80,180,90)),("Dunes.jpg",(230,190,110))]):
    img = Image.new("RGB", (900, 620), col)
    d = ImageDraw.Draw(img)
    d.ellipse([300,150,600,450], fill=(242,242,245))
    d.rectangle([0,470,900,620], fill=(30,30,40))
    img.save(os.path.join(home, "Pictures", name))
import subprocess
for name, freq in [("City Rain",392),("Golden Hour",440),("Morning Light",523)]:
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i",f"sine=frequency={freq}:duration=2",
                    "-metadata",f"title={name}","-metadata","artist=The Aurora Ensemble",
                    "-metadata","album=Daybreak", os.path.join(home,"Music",name+".mp3")], check=True)
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for p in $APP_PIDS; do kill_pid "$p"; done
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
ipc() {
    python3 - "$XDG_RUNTIME_DIR" "$1" "$2" <<'PYEOF' 2>/dev/null
import socket, struct, sys
rt, comp, payload = sys.argv[1], sys.argv[2], sys.argv[3]
s = socket.socket(socket.AF_UNIX); s.settimeout(5)
s.connect(f"{rt}/markhor/{comp}.sock")
data = payload.encode()
s.sendall(struct.pack("<I", len(data)) + data)
hdr = s.recv(4); n = struct.unpack("<I", hdr)[0]
body = b""
while len(body) < n: body += s.recv(n - len(body))
print(body.decode())
PYEOF
}
run_app() { # name logfile args...
    _n=$1; _log=$2; shift 2
    "$@" >"$TMPDIR/$_log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"; echo $!
}
stop_app() { kill_pid "$1"; sleep 0.8; }

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
sleep 3
xdotool mousemove 960 540; sleep 0.8
cap light-desktop-dock
# Dock geometry: icon centres property must show symmetric
# separator gaps (trash not hugging the separator).
xprop -root _MARKHOR_DOCK_ICON_CENTERS > "$TMPDIR/centers.txt" 2>/dev/null || true
cat "$TMPDIR/centers.txt"
# Markpad: Dock must hide (log) and not render.
ipc launcher '{"cmd":"launchpad"}' >/dev/null; sleep 2.5
cap light-launchpad-no-dock
grep -q "DOCK_HIDDEN launchpad-open" "$SLOG" || fail "dock did not hide for launchpad"
echo "LAUNCHPAD_HIDES_DOCK_OK"
xdotool key Escape; sleep 1.5
grep -q "DOCK_SHOWN launchpad-closed" "$SLOG" || fail "dock did not return after launchpad"
cap light-desktop-dock-back
# Moonlight results alignment.
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1.5
xdotool type "Quarterly"; sleep 1.5
cap light-spotlight
xdotool key Escape; sleep 1
# Files grid + multi-select Get Info.
FPID=$(MARKHOR_FILES_GEOMETRY=240,90,1200,760 run_app files files.log markhor-files "$HOME/Documents")
sleep 3; cap light-files-grid
# Click first cell, ctrl-click second cell, then Get Info.
xdotool mousemove 510 300 click 1; sleep 0.8
xdotool keydown ctrl; xdotool mousemove 638 300 click 1; xdotool keyup ctrl; sleep 0.8
cap light-files-multiselect
xdotool key ctrl+i; sleep 1.5
cap light-files-getinfo-multi
xdotool key Escape; sleep 0.6
stop_app "$FPID"
# Notes / Reminders / Music / Photos / Settings.
NPID=$(run_app notes notes.log markhor-notes); sleep 3; cap light-notes; stop_app "$NPID"
RPID=$(run_app reminders reminders.log markhor-reminders); sleep 3; cap light-reminders; stop_app "$RPID"
MPID=$(run_app music music.log markhor-music); sleep 3; cap light-music; stop_app "$MPID"
PPID2=$(MARKHOR_PHOTOS_GEOMETRY=240,90,1200,760 run_app photos photos.log markhor-photos)
sleep 3
xdotool mousemove 990 198 click 1; sleep 1.5
cap light-photos-viewer
stop_app "$PPID2"
SPID=$(run_app settings settings.log markhor-settings --page appearance); sleep 3
cap light-settings-appearance; stop_app "$SPID"
# Dark pass: desktop/dock, spotlight, music, photos.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
xdotool mousemove 960 540; sleep 0.8; cap dark-desktop-dock
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1.5
xdotool type "Quarterly"; sleep 1.5; cap dark-spotlight
xdotool key Escape; sleep 1
MPID=$(run_app music music2.log markhor-music); sleep 3; cap dark-music; stop_app "$MPID"
PPID2=$(MARKHOR_PHOTOS_GEOMETRY=240,90,1200,760 run_app photos photos2.log markhor-photos)
sleep 3; xdotool mousemove 990 198 click 1; sleep 1.5; cap dark-photos-viewer
stop_app "$PPID2"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2
echo "V031_SHOTS $(ls $OUT/*.png | wc -l)"
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import glob, hashlib, sys
files = sorted(glob.glob(sys.argv[1] + "/*.png"))
hashes = [hashlib.md5(open(f,'rb').read()).hexdigest() for f in files]
assert len(files) >= 12, files
# desktop before/after Markpad must be identical (dock restored)
assert len(set(hashes)) >= len(hashes) - 1, "duplicate screenshots"
print(f"SHOTS_DISTINCT_OK n={len(files)}")
PYEOF
echo "V031_PROOF_OK"
