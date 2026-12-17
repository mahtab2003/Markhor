#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v035-proof.sh — v0.0.35 proof: three named rows.
#  (1) Voice Notes waveform trim: selection on the waveform,
#      Save Trimmed Copy + Replace with undo backup (ffmpeg).
#  (2) Maps transit directions: real Transitous itineraries
#      (Berlin), honest no-coverage (Lahore), disk cache.
#  (3) XDND INCR: external source serves >64 KiB uri-list in
#      chunks to the desktop target; Files serves a >64 KiB
#      drag payload via INCR to an external target.
# Real comp-on session under Xvfb; captures
# docs/screenshots/v0.0.35/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.35
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V035_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    for f in "$TMPDIR"/voicememos*.log "$TMPDIR"/maps*.log "$TMPDIR"/files*.log "$TMPDIR"/incr*.log; do
        [ -f "$f" ] && { echo "--- $f"; tail -10 "$f"; }
    done
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v035-home-$RUN_ID"
export TMPDIR="$PWD/target/v035-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor/memos" "$HOME/.cache/markhor" \
  "$HOME/Pictures" "$HOME/Documents" "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

# --- Fixtures: a 6 s memo (three tones), INCR file sets ---
ffmpeg -y -loglevel error \
  -f lavfi -i "sine=frequency=440:duration=2" \
  -f lavfi -i "sine=frequency=660:duration=2" \
  -f lavfi -i "sine=frequency=880:duration=2" \
  -filter_complex "[0][1][2]concat=n=3:v=0:a=1" \
  "$HOME/.local/share/markhor/memos/proof-memo.wav"
cp "$HOME/.local/share/markhor/memos/proof-memo.wav" \
   "$HOME/.local/share/markhor/memos/cli-memo.wav"
mkdir -p "$HOME/incr-src" "$HOME/incr-many"
python3 - "$HOME" "$TMPDIR" <<'PYEOF'
import os, sys
home, tmp = sys.argv[1], sys.argv[2]
paths = []
for i in range(1200):
    p = os.path.join(home, "incr-src", f"incr-file-{i:04d}-with-a-longer-name.txt")
    open(p, "w").write(f"incr {i}\n")
    paths.append(p)
open(os.path.join(tmp, "incr-list.txt"), "w").write("\n".join(paths) + "\n")
for i in range(1200):
    p = os.path.join(home, "incr-many", f"many-file-{i:04d}-with-a-longer-name.txt")
    open(p, "w").write(f"many {i}\n")
PYEOF

# --- (1) Voice trim CLI: save-as, replace+backup, undo ---
markhor-voicememos --trim cli-memo 1 4 > "$TMPDIR/trim1.log" 2>&1; cat "$TMPDIR/trim1.log"
grep -q "VOICEMEMOS_TRIM_OK" "$TMPDIR/trim1.log" || fail "CLI trim save-as"
[ -f "$HOME/.local/share/markhor/memos/cli-memo trimmed.wav" ] || fail "trimmed copy missing"
python3 - "$TMPDIR/trim1.log" <<'PYEOF' || fail "trimmed duration not ~3s"
import re, sys
m = re.search(r"duration=([0-9.]+)", open(sys.argv[1]).read())
assert m and abs(float(m.group(1)) - 3.0) < 0.3, m
PYEOF
markhor-voicememos --trim cli-memo 0 2 --replace > "$TMPDIR/trim2.log" 2>&1; cat "$TMPDIR/trim2.log"
grep -q "mode=replace" "$TMPDIR/trim2.log" || fail "CLI trim replace"
ls "$HOME/.local/share/markhor/memos/.trim-backups/" | grep -q "cli-memo__" \
    || fail "replace left no undo backup"
markhor-voicememos --undo-trim cli-memo > "$TMPDIR/trim3.log" 2>&1; cat "$TMPDIR/trim3.log"
grep -q "VOICEMEMOS_UNDO_TRIM_OK" "$TMPDIR/trim3.log" || fail "undo trim"
python3 - "$TMPDIR/trim3.log" <<'PYEOF' || fail "undo did not restore ~6s"
import re, sys
m = re.search(r"duration=([0-9.]+)", open(sys.argv[1]).read())
assert m and abs(float(m.group(1)) - 6.0) < 0.3, m
PYEOF
# Invalid range refused honestly.
if markhor-voicememos --trim cli-memo 5 4 > "$TMPDIR/trim4.log" 2>&1; then
    fail "invalid trim range accepted"
fi
grep -q "VOICEMEMOS_TRIM_FAIL" "$TMPDIR/trim4.log" || fail "invalid trim not refused"
echo "VOICEMEMOS_TRIM_CLI_OK"

# --- (2) Transit CLI: Berlin real, Lahore no-coverage ---
markhor-maps --transit 52.525 13.369 52.52 13.405 > "$TMPDIR/transit-berlin.log" 2>&1 || true
cat "$TMPDIR/transit-berlin.log"
grep -q "MAPS_TRANSIT_OK" "$TMPDIR/transit-berlin.log" || {
    sleep 3
    markhor-maps --transit 52.525 13.369 52.52 13.405 > "$TMPDIR/transit-berlin.log" 2>&1 || true
    cat "$TMPDIR/transit-berlin.log"; }
grep -q "MAPS_TRANSIT_OK points=[1-9]" "$TMPDIR/transit-berlin.log" || fail "Berlin transit"
grep -q "MAPS_TRANSIT_STEP" "$TMPDIR/transit-berlin.log" || fail "Berlin transit steps"
markhor-maps --transit 31.55 74.34 31.52 74.36 > "$TMPDIR/transit-lahore.log" 2>&1; cat "$TMPDIR/transit-lahore.log"
grep -q "MAPS_TRANSIT_NO_COVERAGE" "$TMPDIR/transit-lahore.log" || fail "Lahore must be honest no-coverage"
echo "MAPS_TRANSIT_CLI_OK"

# Seed Maps state: centre Berlin Hauptbahnhof, pin at Hackescher Markt.
mkdir -p "$HOME/.local/share/markhor"
cat > "$HOME/.local/share/markhor/maps.json" <<'EOF'
{"lat": 52.525, "lon": 13.369, "zoom": 14,
 "pins": [{"lat": 52.52, "lon": 13.405, "label": "Hackescher Markt"}],
 "favourites": [{"lat": 52.52, "lon": 13.405, "label": "Hackescher Markt"}],
 "map_type": "standard"}
EOF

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
run_app() {
    _log=$1; shift
    "$@" >"$TMPDIR/$_log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"; echo $!
}
stop_app() {
    for c in $(pgrep -P "$1" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$1"; sleep 0.8
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 3
i=0; while [ $i -lt 40 ]; do grep -q "DESKTOP_DROP_READY" "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q "DESKTOP_DROP_READY" "$SLOG" || fail "desktop drop target not ready"
xprop -root _MARKHOR_DESKTOP_WINDOW > "$TMPDIR/desktopwin.txt" 2>&1; cat "$TMPDIR/desktopwin.txt"
DESKTOP_WIN=$(grep -o "[0-9][0-9]*$" "$TMPDIR/desktopwin.txt" | head -1)
[ -n "$DESKTOP_WIN" ] || fail "no _MARKHOR_DESKTOP_WINDOW published"

# --- (3a) INCR: external source -> desktop target (1200 files) ---
python3 scripts/xdnd-incr-source.py "$DESKTOP_WIN" "$TMPDIR/incr-list.txt" copy 1650 700 \
    > "$TMPDIR/incr-desktop.log" 2>&1 || { cat "$TMPDIR/incr-desktop.log"; fail "INCR drop to desktop failed"; }
cat "$TMPDIR/incr-desktop.log"
grep -q "EXTERNAL_XDND_INCR_OK action=copy" "$TMPDIR/incr-desktop.log" || fail "INCR desktop not ok"
grep -q "DESKTOP_XDND_INCR_DONE" "$SLOG" || fail "WM did not assemble INCR payload"
COUNT=$(ls "$HOME/Desktop" | wc -l)
echo "DESKTOP_INCR_COUNT $COUNT"
[ "$COUNT" = "1200" ] || fail "expected 1200 files on Desktop, got $COUNT"
echo "XDND_INCR_DESKTOP_OK"
# Clear the desktop for clean captures (fixture files only).
rm -f "$HOME/Desktop"/incr-file-*.txt

# --- (1) GUI: Voice Notes trim selection + save copy ---
VPID=$(MARKHOR_VOICEMEMOS_GEOMETRY=240,90,860,600 run_app voicememos.log markhor-voicememos)
sleep 3
grep -q "VOICEMEMOS_READY" "$TMPDIR/voicememos.log" || fail "voicememos did not start"
cap light-voicememos
# Trim… button: window 240,90 + (24+55, 128+14).
xdotool mousemove 319 232 click 1; sleep 1
grep -q "VOICEMEMOS_TRIM_MODE on=true" "$TMPDIR/voicememos.log" || fail "trim mode did not open"
# Waveform y: window + (600-104+40)=626. Press at 25% (start
# handle), then at 75% (end handle). Waveform x 264..1076.
xdotool mousemove 467 626 click 1; sleep 0.7
xdotool mousemove 873 626 click 1; sleep 0.7
grep -q "VOICEMEMOS_TRIM_SELECT" "$TMPDIR/voicememos.log" || fail "trim selection not set"
cap light-voicememos-trim
# Save Trimmed Copy: window + (330+75, 128+14).
xdotool mousemove 625 232 click 1; sleep 2
grep -q "mode=save-as" "$TMPDIR/voicememos.log" || fail "GUI save trimmed copy"
ls "$HOME/.local/share/markhor/memos/" | grep -q "trimmed" || fail "GUI trimmed file missing"
echo "VOICEMEMOS_TRIM_GUI_OK"
stop_app "$VPID"

# --- (2) GUI: Maps transit Berlin ---
MPID=$(MARKHOR_MAPS_GEOMETRY=240,90,1100,700 run_app maps.log markhor-maps)
sleep 5
grep -q "MAPS_READY" "$TMPDIR/maps.log" || fail "maps did not start"
# Transit button: window + (672+60, 60+14).
xdotool mousemove 972 164 click 1; sleep 8
grep -q "MAPS_TRANSIT points=" "$TMPDIR/maps.log" || fail "GUI transit did not route"
cap light-maps-transit
echo "MAPS_TRANSIT_GUI_OK"
stop_app "$MPID"

# --- (3b) INCR: Files drag (1200 selected) -> external target ---
TPID=$(run_app incr-target.log python3 scripts/xdnd-incr-target.py 1420 200 360 260)
sleep 2
grep -q "XDND_INCR_TARGET_READY" "$TMPDIR/incr-target.log" || fail "incr target not ready"
FPID=$(MARKHOR_FILES_GEOMETRY=240,90,1100,760 run_app files.log markhor-files "$HOME/incr-many")
sleep 5
grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start"
cap light-files-many
xdotool mousemove 700 400 click 1; sleep 0.7
xdotool key ctrl+a; sleep 1.5
# Drag from first cell area to the external target centre.
xdotool mousemove 510 300; sleep 0.5
xdotool mousedown 1; sleep 0.6
xdotool mousemove 900 400; sleep 0.7
xdotool mousemove 1250 350; sleep 0.7
xdotool mousemove 1600 330; sleep 1.2
cap light-files-incr-drag
xdotool mouseup 1; sleep 3
cat "$TMPDIR/incr-target.log"
grep -q "XDND_INCR_TARGET_OK" "$TMPDIR/incr-target.log" || fail "external target got no payload"
grep -q "incr=1" "$TMPDIR/incr-target.log" || fail "Files did not serve via INCR"
grep -q "FILES_XDND_SOURCE_INCR_BEGIN" "$TMPDIR/files.log" || fail "Files INCR begin not logged"
grep -q "FILES_XDND_SOURCE_INCR_DONE" "$TMPDIR/files.log" || fail "Files INCR not completed"
echo "XDND_INCR_FILES_SOURCE_OK"
stop_app "$FPID"
stop_app "$TPID"

# --- Dark pass ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
VPID=$(MARKHOR_VOICEMEMOS_GEOMETRY=240,90,860,600 run_app voicememos-dark.log markhor-voicememos)
sleep 3
xdotool mousemove 319 232 click 1; sleep 1
xdotool mousemove 467 626 click 1; sleep 0.7
xdotool mousemove 873 626 click 1; sleep 0.7
cap dark-voicememos-trim
stop_app "$VPID"
MPID=$(MARKHOR_MAPS_GEOMETRY=240,90,1100,700 run_app maps-dark.log markhor-maps)
sleep 5
xdotool mousemove 972 164 click 1; sleep 8
grep -q "MAPS_TRANSIT points=" "$TMPDIR/maps-dark.log" || fail "dark GUI transit"
cap dark-maps-transit
stop_app "$MPID"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2

echo "V035_SHOTS $(ls $OUT/*.png | wc -l)"
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import glob, hashlib, sys
files = sorted(glob.glob(sys.argv[1] + "/*.png"))
hashes = [hashlib.md5(open(f,'rb').read()).hexdigest() for f in files]
assert len(files) >= 6, files
assert len(set(hashes)) == len(hashes), "duplicate screenshots"
print(f"SHOTS_DISTINCT_OK n={len(files)}")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V035_PROOF_OK"
