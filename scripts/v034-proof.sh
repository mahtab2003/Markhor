#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v034-proof.sh — v0.0.34 proof: three FEATURE-MATRIX rows.
#  (1) Preview PDF rotate-save: Rotate Right on page 2 persists
#      /Rotate into the file (incremental update), survives
#      reopen, pdfinfo agrees, file stays a valid PDF.
#  (2) Weather radar + alerts: RainViewer precipitation tiles
#      over OSM base centred on the place, frame stepping, zoom;
#      NWS alerts for a US place, honest no-feed line for Lahore.
#  (3) Terminal split panes: markhor-terminal --split opens two real
#      tmux panes in one window.
# Real comp-on session under Xvfb; captures
# docs/screenshots/v0.0.34/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.34
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V034_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    for f in "$TMPDIR"/preview*.log "$TMPDIR"/weather*.log "$TMPDIR"/terminal*.log; do
        [ -f "$f" ] && { echo "--- $f"; tail -10 "$f"; }
    done
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v034-home-$RUN_ID"
export TMPDIR="$PWD/target/v034-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/Pictures" "$HOME/Documents" \
  "$HOME/Desktop" "$HOME/Downloads" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
cat > "$HOME/.config/markhor/weather.toml" <<'EOF'
fahrenheit = false
[[locations]]
name = "Lahore, Pakistan"
lat = 31.558
lon = 74.351
[[locations]]
name = "New York, United States"
lat = 40.7128
lon = -74.006
EOF

# --- Fixture: two-page PDF with readable page text ---
python3 - "$HOME" <<'PYEOF'
import os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
for i, (label, bg) in enumerate([("PAGE ONE", (250, 250, 252)), ("PAGE TWO", (225, 238, 250))], 1):
    img = Image.new("RGB", (612, 792), bg)
    d = ImageDraw.Draw(img)
    d.rectangle([40, 40, 572, 752], outline=(40, 40, 60), width=4)
    d.rectangle([40, 40, 572, 150], fill=(30, 90, 180))
    d.text((70, 300), label, fill=(20, 20, 30))
    d.text((70, 360), "Rotate this page and reopen:", fill=(20, 20, 30))
    d.text((70, 400), "the orientation must persist.", fill=(20, 20, 30))
    img.save(os.path.join(home, "Documents", f"page{i}.png"))
PYEOF
convert "$HOME/Documents/page1.png" "$HOME/Documents/page2.png" "$HOME/Documents/rotate-me.pdf"
PDF="$HOME/Documents/rotate-me.pdf"

# --- (1) PDF rotate CLI: page 2 only, pdfinfo agrees, reopen ---
markhor-preview --pdf-rotations "$PDF" > "$TMPDIR/rot0.log" 2>&1; cat "$TMPDIR/rot0.log"
grep -q "rotations=\[0, 0\]" "$TMPDIR/rot0.log" || fail "initial rotations not [0, 0]"
markhor-preview --rotate "$PDF" 2 > "$TMPDIR/rot1.log" 2>&1; cat "$TMPDIR/rot1.log"
grep -q "PREVIEW_PDF_ROTATE_OK page=2 rotate=90 pages=2" "$TMPDIR/rot1.log" || fail "CLI rotate page 2"
markhor-preview --pdf-rotations "$PDF" > "$TMPDIR/rot2.log" 2>&1; cat "$TMPDIR/rot2.log"
grep -q "rotations=\[0, 90\]" "$TMPDIR/rot2.log" || fail "rotation did not persist on reopen"
pdfinfo -f 1 -l 2 "$PDF" > "$TMPDIR/pdfinfo.log" 2>&1; cat "$TMPDIR/pdfinfo.log"
grep -aq "Page    2 rot:   90" "$TMPDIR/pdfinfo.log" || fail "pdfinfo disagrees on page 2 rotation"
grep -aq "Page    1 rot:   0" "$TMPDIR/pdfinfo.log" || fail "pdfinfo disagrees on page 1 rotation"
pdftoppm -png -r 40 -f 2 -l 2 "$PDF" "$TMPDIR/render" || fail "rotated PDF no longer renders"
ls "$TMPDIR"/render*.png >/dev/null || fail "rotated page render missing"
# Rotate back for the GUI part (GUI will rotate page 2 itself).
markhor-preview --rotate-ccw "$PDF" 2 > "$TMPDIR/rot3.log" 2>&1; cat "$TMPDIR/rot3.log"
grep -q "rotate=0" "$TMPDIR/rot3.log" || fail "rotate back to 0"
echo "PREVIEW_PDF_ROTATE_CLI_OK"

# --- (2) Weather radar/alerts CLI (real services) ---
markhor-weather --tile 31.558 74.351 7 > "$TMPDIR/tile.log" 2>&1; cat "$TMPDIR/tile.log"
grep -q "WEATHER_TILE_OK z=7 x=90 y=52" "$TMPDIR/tile.log" || fail "Lahore tile coords"
markhor-weather --radar-info > "$TMPDIR/radar-info.log" 2>&1 || true; cat "$TMPDIR/radar-info.log"
grep -q "WEATHER_RADAR_OK" "$TMPDIR/radar-info.log" || {
    sleep 3; markhor-weather --radar-info > "$TMPDIR/radar-info.log" 2>&1 || true; cat "$TMPDIR/radar-info.log"; }
grep -q "WEATHER_RADAR_OK .*frames=[1-9]" "$TMPDIR/radar-info.log" || fail "RainViewer frame index"
markhor-weather --alerts 40.7128 -74.006 > "$TMPDIR/alerts-nyc.log" 2>&1 || true; cat "$TMPDIR/alerts-nyc.log"
grep -q "WEATHER_ALERTS_OK count=" "$TMPDIR/alerts-nyc.log" || fail "NWS alerts for NYC"
markhor-weather --alerts 31.558 74.351 > "$TMPDIR/alerts-lhr.log" 2>&1; cat "$TMPDIR/alerts-lhr.log"
grep -q "WEATHER_ALERTS_NO_FEED" "$TMPDIR/alerts-lhr.log" || fail "Lahore must be honest no-feed"
echo "WEATHER_RADAR_ALERTS_CLI_OK"

export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    [ -n "${TMUX_SESSION:-}" ] && tmux kill-session -t "$TMUX_SESSION" 2>/dev/null || true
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
run_app() { # logfile args...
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

# --- (1) GUI: Preview page 2, Rotate Right button, saved ---
PPID=$(MARKHOR_PREVIEW_GEOMETRY=240,90,860,600 run_app preview.log markhor-preview "$PDF")
sleep 3
grep -q "PREVIEW_READY .*kind=pdf items=2" "$TMPDIR/preview.log" || fail "preview did not open PDF"
# Next page button: window 240,90 + (806,23).
xdotool mousemove 1046 113 click 1; sleep 1.5
grep -q "PREVIEW_PAGE page=2" "$TMPDIR/preview.log" || fail "preview page 2"
cap light-preview-pdf-page2
# Rotate Right glyph button: window + (686+18, 47+13).
xdotool mousemove 944 150 click 1; sleep 2
grep -q "PREVIEW_PDF_ROTATE_SAVED page=2 rotate=90" "$TMPDIR/preview.log" || fail "GUI rotate not saved"
cap light-preview-pdf-rotated
stop_app "$PPID"
markhor-preview --pdf-rotations "$PDF" > "$TMPDIR/rot4.log" 2>&1; cat "$TMPDIR/rot4.log"
grep -q "rotations=\[0, 90\]" "$TMPDIR/rot4.log" || fail "GUI rotation did not persist"
echo "PREVIEW_PDF_ROTATE_GUI_OK"
# Reopen: page 2 must come up rotated from the file itself.
PPID=$(MARKHOR_PREVIEW_GEOMETRY=240,90,860,600 run_app preview2.log markhor-preview "$PDF")
sleep 3
xdotool mousemove 1046 113 click 1; sleep 1.5
cap light-preview-pdf-reopened
stop_app "$PPID"

# --- (2) GUI: Weather radar, Lahore (no-feed) then NYC (NWS) ---
WPID=$(MARKHOR_WEATHER_GEOMETRY=240,90,900,600 run_app weather.log markhor-weather)
sleep 4
# Radar button: window 240,90 + (618+40, 16+13).
xdotool mousemove 898 119 click 1; sleep 7
grep -q "WEATHER_VIEW radar=true" "$TMPDIR/weather.log" || fail "radar view did not open"
grep -q "WEATHER_RADAR frames=" "$TMPDIR/weather.log" || fail "radar frames not fetched in GUI"
grep -q "WEATHER_ALERTS_NO_FEED" "$TMPDIR/weather.log" || fail "Lahore no-feed not stated in GUI"
cap light-weather-radar-lahore
# Frame step back: controls row window + (266+18, 460+13).
xdotool mousemove 524 563 click 1; sleep 3
grep -q "WEATHER_RADAR_FRAME" "$TMPDIR/weather.log" || fail "frame step"
# Zoom in: window + (834+18, 460+13).
xdotool mousemove 1092 563 click 1; sleep 4
grep -q "WEATHER_RADAR_ZOOM zoom=8" "$TMPDIR/weather.log" || fail "radar zoom in"
cap light-weather-radar-zoomed
# Switch to New York (second place row): window + (100, 80+15).
xdotool mousemove 340 185 click 1; sleep 7
grep -q "WEATHER_ALERTS count=" "$TMPDIR/weather.log" || fail "NWS alerts not fetched for NYC in GUI"
cap light-weather-radar-nyc
echo "WEATHER_RADAR_GUI_OK"

# --- (3) Terminal split panes ---
TPID=$(run_app terminal.log markhor-terminal --split)
sleep 4
cat "$TMPDIR/terminal.log"
TMUX_SESSION=$(grep -o "session=[^ ]*" "$TMPDIR/terminal.log" | head -1 | cut -d= -f2)
[ -n "$TMUX_SESSION" ] || fail "markhor-terminal --split did not report a session"
PANES=$(tmux list-panes -t "$TMUX_SESSION" 2>/dev/null | wc -l)
echo "TMUX_PANES session=$TMUX_SESSION panes=$PANES"
[ "$PANES" = "2" ] || fail "expected 2 split panes, got $PANES"
cap light-terminal-split
echo "TERMINAL_SPLIT_OK"
stop_app "$WPID"

# Dark pass: split terminal first, then close it so its black
# interior cannot peek into the other dark captures.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
cap dark-terminal-split
tmux kill-session -t "$TMUX_SESSION" 2>/dev/null || true
stop_app "$TPID"; sleep 1
WPID=$(MARKHOR_WEATHER_GEOMETRY=240,90,900,600 MARKHOR_WEATHER_RADAR=1 run_app weather-dark.log markhor-weather)
sleep 7
grep -q "WEATHER_RADAR frames=" "$TMPDIR/weather-dark.log" || fail "dark radar frames"
cap dark-weather-radar-lahore
stop_app "$WPID"
PPID=$(MARKHOR_PREVIEW_GEOMETRY=240,90,860,600 run_app preview-dark.log markhor-preview "$PDF")
sleep 3
xdotool mousemove 1046 113 click 1; sleep 1.5
cap dark-preview-pdf-rotated
stop_app "$PPID"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2

echo "V034_SHOTS $(ls $OUT/*.png | wc -l)"
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import glob, hashlib, sys
files = sorted(glob.glob(sys.argv[1] + "/*.png"))
hashes = [hashlib.md5(open(f,'rb').read()).hexdigest() for f in files]
assert len(files) >= 8, files
assert len(set(hashes)) == len(hashes), "duplicate screenshots"
print(f"SHOTS_DISTINCT_OK n={len(files)}")
PYEOF
# Broken-spaces audit; the split-terminal captures exclude the
# terminal interior bounds (a real black terminal background is
# content, not a broken space — see audit script header).
cat > "$TMPDIR/exclusions.json" <<'EOF'
{"light-terminal-split.png": [[80, 110, 840, 500]],
 "dark-terminal-split.png": [[80, 110, 840, 500]]}
EOF
python3 scripts/audit-broken-spaces.py "$OUT" "$TMPDIR/exclusions.json" || fail "broken spaces"
echo "V034_PROOF_OK"
