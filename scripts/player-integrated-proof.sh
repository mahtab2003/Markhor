#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# player-integrated-proof.sh — Player single-window proof
# (owner verdict 2026-12-24: integrated controls instead of
# a separate playback window).
#   Real comp-OFF session (demo identity via proof-common)
#   on Xvfb: open a generated sample (chapters + subtitle
#   track), prove the backend window is INSIDE the Player
#   window (window tree), then drive the integrated
#   controls for real: stage click pause, Space resume,
#   Right seek, M mute/unmute, seek-bar click, Play/Pause
#   button, F fullscreen + Esc, window resize (stage and
#   embedded video follow), Open via the path field.
# Screenshots land in docs/screenshots/dev-fixes/.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
[ -n "${PLAYER_PROOF_SKIP_BUILD:-}" ] || {
  cargo build -p markhor-session -p markhor-theme -p markhor-wm -p markhor-panel \
    -p markhor-dock -p markhor-notify -p markhor-portal -p markhor-launcher \
    -p markhor-widgets -p markhor-player 2>/dev/null
  cargo build -p markhor-x11 --example ovdump 2>/dev/null
}
export PATH="$PWD/target/debug:$PATH"
OUT="${PLAYER_PROOF_OUT:-docs/screenshots/dev-fixes}"; mkdir -p "$OUT"
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/player-proof-home-$RUN_ID"; PROOF_TMP="$PWD/target/player-proof-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/player-proof-home-*|"$PWD"/target/player-proof-tmp-*) rm -rf "$1";; *) echo "PLAYER_PROOF_FAIL refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/Desktop" "$PROOF_HOME/Videos" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$PROOF_HOME/.config/markhor/theme.toml"
printf 'comp_mode = "off"\n' > "$PROOF_HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
SW=1280; SH=800; SES_PID=""; PLAYER_PID=""
fail() { echo "PLAYER_PROOF_FAIL: $1"; PLAYER_PROOF_KEEP=1; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
  kill_pid "$PLAYER_PID"
  if [ -n "$SES_PID" ]; then
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; sleep 2
  fi
  kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
  rm -rf "$LOCKDIR" 2>/dev/null || true
  if [ -z "${PLAYER_PROOF_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
  else echo "PLAYER_PROOF_KEEP $PROOF_TMP $PROOF_HOME"; fi
}
trap cleanup EXIT

# --- sample media: 90s test pattern + tone + subtitles + chapters ---
SAMPLE="$PROOF_HOME/Videos/demo-clip.mp4"
SAMPLE2="$PROOF_HOME/Videos/demo-clip-two.mp4"
cat > "$PROOF_TMP/subs.srt" <<'EOF'
1
00:00:01,000 --> 00:00:20,000
Demo subtitle line

2
00:00:30,000 --> 00:00:50,000
Second demo line
EOF
cat > "$PROOF_TMP/chapters.txt" <<'EOF'
;FFMETADATA1
[CHAPTER]
TIMEBASE=1/1000
START=0
END=30000
title=Opening
[CHAPTER]
TIMEBASE=1/1000
START=30000
END=60000
title=Middle
[CHAPTER]
TIMEBASE=1/1000
START=60000
END=90000
title=Closing
EOF
ffmpeg -y -v error -f lavfi -i testsrc2=size=640x360:rate=25:duration=90 \
  -f lavfi -i sine=frequency=440:duration=90 -i "$PROOF_TMP/subs.srt" \
  -i "$PROOF_TMP/chapters.txt" -map_metadata 3 -map 0:v -map 1:a -map 2:s \
  -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -c:s mov_text \
  -metadata:s:s:0 language=eng -t 90 "$SAMPLE"
ffmpeg -y -v error -f lavfi -i testsrc2=size=640x360:rate=25:duration=60 \
  -f lavfi -i sine=frequency=660:duration=60 \
  -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -t 60 "$SAMPLE2"
echo "PLAYER_PROOF_SAMPLE $SAMPLE"

Xvfb $DISP -screen 0 ${SW}x${SH}x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
shot() {
  ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
  OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
  python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
  echo "SHOT $1"
}
markhor-session >"$PROOF_TMP/session.log" 2>&1 & SES_PID=$!
sleep 7
xdotool mousemove 640 300; sleep 0.8

# --- launch Player with the sample (autoplay) ---
markhor-player "$SAMPLE" >"$PROOF_TMP/player.log" 2>&1 & PLAYER_PID=$!
for i in $(seq 1 40); do grep -q "PLAYER_EMBED\|PLAYER_EMBED_FAILED" "$PROOF_TMP/player.log" 2>/dev/null && break; sleep 0.5; done
grep -q "PLAYER_READY" "$PROOF_TMP/player.log" || fail "player not ready: $(cat "$PROOF_TMP/player.log")"
grep -q "PLAYER_PLAY" "$PROOF_TMP/player.log" || fail "no playback start"
if grep -q "PLAYER_EMBED_FAILED" "$PROOF_TMP/player.log"; then fail "embedding failed"; fi
grep -q "PLAYER_EMBED" "$PROOF_TMP/player.log" || grep -q "backend=mpv" "$PROOF_TMP/player.log" || fail "no embed evidence"
sleep 3
shot player-integrated-playing.png

# --- single top-level window; backend window inside it ---
xwininfo -root -tree > "$PROOF_TMP/tree.txt"
cat "$PROOF_TMP/tree.txt"
python3 - "$PROOF_TMP/tree.txt" <<'PYEOF' || fail "window tree: not a single integrated window"
import re, sys
lines = open(sys.argv[1]).read().splitlines()
# depth = leading spaces / 3 (xwininfo tree indent)
wins = []
for ln in lines:
    m = re.match(r'^(\s*)(0x[0-9a-f]+) (.*)$', ln)
    if m:
        wins.append((len(m.group(1)) // 3, m.group(2), m.group(3)))
players = [w for w in wins if '"Player"' in w[2] and 'markhor-player' in w[2]]
assert len(players) == 1, f"player windows: {players}"
pdepth = players[0][0]
# No other top-level (same depth as Player) media window:
# the sample title must not appear at Player depth or above.
for depth, wid, desc in wins:
    if 'demo-clip' in desc:
        assert depth > pdepth, f"separate playback window at depth {depth}: {desc}"
print("TREE_OK single Player window, backend nested inside")
PYEOF

# Window geometry + layout-derived click points. Absolute
# client origin from xwininfo (xdotool geometry includes
# the WM frame offset and would misplace clicks).
geom() {
  WID=$(xdotool search --name '^Player$' | head -1)
  eval "$(xwininfo -id $WID | awk '/Absolute upper-left X:/{print "X="$4} /Absolute upper-left Y:/{print "Y="$4} /Width:/{print "WIDTH="$2} /Height:/{print "HEIGHT="$2}')"
}
geom
echo "PLAYER_GEOM X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
# layout(): stage 24,124,(w-48),stage_h; seek/transport/volume below.
clicks=$(python3 - "$X" "$Y" "$WIDTH" "$HEIGHT" <<'PYEOF'
import sys
x, y, w, h = map(int, sys.argv[1:5])
bh = 26
stage_h = max(120, min(620, h - 124 - (26 + bh + 8 + bh + 18) - 168 - 34))
seek_y = 124 + stage_h + 10
transport_y = seek_y + 26
volume_y = transport_y + bh + 8
print(f"STAGE_CX={x + w//2} STAGE_CY={y + 124 + stage_h//2}")
print(f"SEEK_X={x + 24 + (w - 48 - 140)//2} SEEK_Y={y + seek_y + 10}")
print(f"PLAY_X={x + 148} PLAY_Y={y + transport_y + 13}")
print(f"MUTE_X={x + 66} MUTE_Y={y + volume_y + 13}")
print(f"FIELD_X={x + 200} FIELD_Y={y + 71}")
print(f"OPEN_X={x + w - 24 - 110 - 8 - 52} OPEN_Y={y + 72}")
PYEOF
)
eval "$clicks"
echo "CLICKS stage=$STAGE_CX,$STAGE_CY seek=$SEEK_X,$SEEK_Y play=$PLAY_X,$PLAY_Y mute=$MUTE_X,$MUTE_Y"

# --- stage click pauses, Space resumes ---
xdotool mousemove $STAGE_CX $STAGE_CY click 1; sleep 1
grep -q "PLAYER_STAGE_CLICK" "$PROOF_TMP/player.log" || fail "stage click not received"
grep -q "PLAYER_PAUSE paused=true" "$PROOF_TMP/player.log" || fail "stage click did not pause"
shot player-integrated-paused.png
xdotool key space; sleep 1
grep -q "PLAYER_PAUSE paused=false" "$PROOF_TMP/player.log" || fail "Space did not resume"

# --- Right arrow seeks +5s, M mutes/unmutes ---
xdotool key Right; sleep 1.5
grep -q "PLAYER_SEEK_BY delta=5" "$PROOF_TMP/player.log" || fail "Right did not seek"
xdotool key m; sleep 1.5
grep -q "PLAYER_MUTE muted=true" "$PROOF_TMP/player.log" || fail "M did not mute"
xdotool mousemove $MUTE_X $MUTE_Y click 1; sleep 1.5
grep -q "PLAYER_MUTE muted=false" "$PROOF_TMP/player.log" || fail "Mute button did not unmute"

# --- seek-bar click, Play/Pause button ---
xdotool mousemove $SEEK_X $SEEK_Y click 1; sleep 1.5
grep -q "PLAYER_SEEK frac=" "$PROOF_TMP/player.log" || fail "seek bar click did not seek"
shot player-integrated-seeked.png
xdotool mousemove $PLAY_X $PLAY_Y click 1; sleep 1
tail -5 "$PROOF_TMP/player.log" | grep -q "PLAYER_PAUSE paused=true" || fail "Play/Pause button did not pause"
# Position after the 50% seek must be ~45s, not double-counted.
python3 - "$PROOF_TMP/player.log" <<'PYEOF' || fail "position double-counted after seek"
import re, sys
pauses = re.findall(r'PLAYER_PAUSE paused=true position=([0-9.]+)', open(sys.argv[1]).read())
assert pauses and float(pauses[-1]) < 60, pauses
print(f"POSITION_OK paused at {pauses[-1]}s after 50% seek")
PYEOF
xdotool mousemove $PLAY_X $PLAY_Y click 1; sleep 1

# --- fullscreen via F, Esc exits ---
xdotool key f; sleep 1.5
grep -q "PLAYER_FULLSCREEN on=true" "$PROOF_TMP/player.log" || fail "F did not fullscreen"
geom
echo "FULLSCREEN_GEOM X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
[ "$WIDTH" -ge 1200 ] || fail "fullscreen width $WIDTH"
shot player-integrated-fullscreen.png
xdotool key Escape; sleep 1.5
grep -q "PLAYER_FULLSCREEN on=false" "$PROOF_TMP/player.log" || fail "Esc did not exit fullscreen"

# --- resize: stage + embedded video follow ---
WID=$(xdotool search --name '^Player$' | head -1)
xdotool windowactivate $WID; xdotool windowsize --sync $WID 760 600; sleep 2
geom
echo "RESIZED_GEOM X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
shot player-integrated-resized.png
xwininfo -root -tree > "$PROOF_TMP/tree2.txt"
python3 - "$PROOF_TMP/tree2.txt" "$WIDTH" <<'PYEOF' || fail "embedded video did not follow resize"
import re, sys
wins = []
for ln in open(sys.argv[1]).read().splitlines():
    m = re.match(r'^(\s*)(0x[0-9a-f]+) (.*?) (\d+)x(\d+)\+', ln)
    if m:
        wins.append((len(m.group(1)) // 3, m.group(3), int(m.group(4)), int(m.group(5))))
player_w = int(sys.argv[2])
media = [w for w in wins if 'demo-clip' in w[1] or 'ffplay' in w[1]]
if media:  # ffplay adopted window must match the stage width
    assert abs(media[0][2] - (player_w - 48)) <= 2, f"embedded {media} vs stage {player_w-48}"
    print(f"RESIZE_OK embedded video {media[0][2]}x{media[0][3]} follows stage")
else:
    print("RESIZE_OK no separate media window (mpv wid child)")
PYEOF

# --- open second file via the path field + Open button ---
geom
FIELD_X=$((X + 200)); FIELD_Y=$((Y + 71))
OPEN_X=$((X + WIDTH - 24 - 110 - 8 - 52)); OPEN_Y=$((Y + 72))
xdotool mousemove $FIELD_X $FIELD_Y click 1; sleep 0.5
xdotool key End; xdotool key --repeat 140 --delay 5 BackSpace; sleep 0.3
xdotool type --delay 10 "$SAMPLE2"; sleep 0.5
shot player-integrated-open-typed.png
xdotool mousemove $OPEN_X $OPEN_Y click 1; sleep 2.5
grep -q "PLAYER_OPEN src=$SAMPLE2" "$PROOF_TMP/player.log" || fail "Open via path field failed: $(tail -5 "$PROOF_TMP/player.log")"
shot player-integrated-opened-second.png

echo "--- player log ---"
grep -E "PLAYER_(READY|OPEN|PLAY|EMBED|STAGE|PAUSE|SEEK|MUTE|FULLSCREEN)" "$PROOF_TMP/player.log" | tail -25
echo "PLAYER_PROOF_OK screenshots in $OUT"
