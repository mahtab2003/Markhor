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
#   Right seek, M mute/unmute, Speed/Subtitles/volume
#   slider, seek-bar click, Play/Pause button, F
#   fullscreen + Esc, window resize (stage and embedded
#   video follow), Open via the path field.
#   PLAYER_PROOF_BACKEND=mpv|ffplay forces the backend
#   (default: player detection). Under mpv every control
#   must be LIVE IPC on the same pid (PLAYER_LIVE +
#   PLAYER_IPC_OK, zero PLAYER_RESTART_IN_PLACE, one
#   PLAYER_PLAY); under ffplay the restart-in-place
#   fallback is asserted instead, plus pre-map adoption:
#   every PLAYER_EMBED was_mapped=false and the WM log
#   shows WM_ADOPT_HOLD (never a separate visible window).
#   PLAYER_PROOF_MPV_DIR prepends a workspace-local mpv
#   (bin/ + lib/) to PATH/LD_LIBRARY_PATH.
# Screenshots land in docs/screenshots/dev-fixes/.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
if [ -n "${PLAYER_PROOF_MPV_DIR:-}" ]; then
  export PATH="$PLAYER_PROOF_MPV_DIR/bin:$PATH"
  export LD_LIBRARY_PATH="$PLAYER_PROOF_MPV_DIR/lib:$LD_LIBRARY_PATH"
fi
BACKEND="${PLAYER_PROOF_BACKEND:-}"
if [ -n "$BACKEND" ]; then export MARKHOR_PLAYER_BACKEND="$BACKEND"; fi
# ffplay: delay adoption 800ms so the WM pre-map hold is
# exercised deterministically instead of raced (the player
# tick usually adopts before the WM maps; the hold is the
# guarantee when the WM wins). was_mapped=false + the WM
# log line then prove no separate window was ever visible.
if [ "$BACKEND" = "ffplay" ]; then export MARKHOR_PLAYER_EMBED_DELAY_MS=800; fi
SHOT_PREFIX="player-integrated${BACKEND:+-$BACKEND}"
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
if [ -n "$BACKEND" ]; then
  grep -q "PLAYER_READY backend=$BACKEND" "$PROOF_TMP/player.log" || fail "backend not $BACKEND: $(grep PLAYER_READY "$PROOF_TMP/player.log")"
  grep -q "PLAYER_PLAY .*backend=$BACKEND" "$PROOF_TMP/player.log" || fail "playback backend not $BACKEND"
fi
if [ "$BACKEND" = "ffplay" ]; then
  grep -q "PLAYER_EMBED backend=ffplay .*was_mapped=false" "$PROOF_TMP/player.log" || fail "ffplay window was mapped before adoption (flash): $(grep PLAYER_EMBED "$PROOF_TMP/player.log")"
  for i in $(seq 1 20); do grep -q "WM_ADOPT_HOLD" "$PROOF_TMP/session.log" && break; sleep 0.25; done
  grep -q "WM_ADOPT_HOLD" "$PROOF_TMP/session.log" || fail "WM did not hold ffplay window pre-map"
  echo "PREMAP_OK ffplay held unmapped by WM, adopted into stage"
fi
sleep 3
shot "$SHOT_PREFIX-playing.png"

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
# R114: click points from the CURRENT layout (R89 header +
# floating bar): stage_y=52, lists hidden, bar_h=90,
# bar_y=h-136, seek_y=bar_y+12, transport_y=bar_y+44,
# bar_x=40, bar_w=w-80, transport natural widths below with
# spare width added to the volume slider (segment 9).
clicks=$(python3 - "$X" "$Y" "$WIDTH" "$HEIGHT" <<'PYEOF'
import sys
x, y, w, h = map(int, sys.argv[1:5])
stage_h = h - 52 - 34
bar_y = 52 + stage_h - 90 - 12
seek_y = bar_y + 12
transport_y = bar_y + 44
bar_x, bar_w = 40, w - 80
natural = [40, 52, 40, 40, 56, 44, 44, 52, 40, 110, 40, 44, 44]
start, right = bar_x + 12, bar_x + bar_w - 12
ws = list(natural)
extra = (right - start) - (sum(ws) + 8 * (len(ws) - 1))
if extra > 0:
    ws[9] += extra
xs = []
cx = start
for bw in ws:
    xs.append(cx); cx += bw + 8
def centre(i):
    return x + xs[i] + ws[i] // 2, y + transport_y + 13
play = centre(1); speed = centre(4); sub = centre(5)
mute = centre(8); vol = centre(9)
print(f"STAGE_CX={x + w//2} STAGE_CY={y + 52 + (stage_h - 114)//2}")
print(f"SEEK_X={x + bar_x + 68 + (bar_w - 180)//2} SEEK_Y={y + seek_y + 8}")
print(f"PLAY_X={play[0]} PLAY_Y={play[1]}")
print(f"MUTE_X={mute[0]} MUTE_Y={mute[1]}")
print(f"SPEED_X={speed[0]} SPEED_Y={speed[1]}")
print(f"SUB_X={sub[0]} SUB_Y={sub[1]}")
print(f"VOL_X={vol[0]} VOL_Y={vol[1]}")
PYEOF
)
eval "$clicks"
echo "CLICKS stage=$STAGE_CX,$STAGE_CY seek=$SEEK_X,$SEEK_Y play=$PLAY_X,$PLAY_Y mute=$MUTE_X,$MUTE_Y"

# --- stage click pauses, Space resumes ---
xdotool mousemove $STAGE_CX $STAGE_CY click 1; sleep 1
grep -q "PLAYER_STAGE_CLICK" "$PROOF_TMP/player.log" || fail "stage click not received"
grep -q "PLAYER_PAUSE paused=true" "$PROOF_TMP/player.log" || fail "stage click did not pause"
shot "$SHOT_PREFIX-paused.png"
xdotool key space; sleep 1
grep -q "PLAYER_PAUSE paused=false" "$PROOF_TMP/player.log" || fail "Space did not resume"

# --- Right arrow seeks +5s, M mutes/unmutes ---
xdotool key Right; sleep 1.5
grep -q "PLAYER_SEEK_BY delta=5" "$PROOF_TMP/player.log" || fail "Right did not seek"
xdotool key m; sleep 1.5
grep -q "PLAYER_MUTE muted=true" "$PROOF_TMP/player.log" || fail "M did not mute"
xdotool mousemove $MUTE_X $MUTE_Y click 1; sleep 1.5
grep -q "PLAYER_MUTE muted=false" "$PROOF_TMP/player.log" || fail "Mute button did not unmute"

# --- Speed menu, Subtitles menu, volume slider ---
# R114: speed/subtitle buttons open picker menus at
# (click_x, transport_y); item height 26, card padding 5.
# Speed items [0.5,0.75,1,1.25,1.5,2]: 1.25 is index 3.
# Subtitle items [Off, track0]: track 0 is index 1.
xdotool mousemove $SPEED_X $SPEED_Y click 1; sleep 1
xdotool mousemove $((SPEED_X + 60)) $((SPEED_Y - 13 + 5 + 3 * 26 + 13)) click 1; sleep 1.5
grep -q "PLAYER_SPEED speed=1.25" "$PROOF_TMP/player.log" || fail "Speed menu did not set 1.25x: $(tail -5 "$PROOF_TMP/player.log")"
xdotool mousemove $SUB_X $SUB_Y click 1; sleep 1
xdotool mousemove $((SUB_X + 60)) $((SUB_Y - 13 + 5 + 1 * 26 + 13)) click 1; sleep 1.5
grep -q "PLAYER_SUBTITLES sel=Some(0)" "$PROOF_TMP/player.log" || fail "Subtitles menu did not select track 0: $(tail -5 "$PROOF_TMP/player.log")"
xdotool mousemove $VOL_X $VOL_Y click 1; sleep 1.5
grep -q "PLAYER_VOLUME volume=" "$PROOF_TMP/player.log" || fail "volume slider did not commit: $(tail -5 "$PROOF_TMP/player.log")"
shot "$SHOT_PREFIX-controls.png"

# --- seek-bar click, Play/Pause button ---
xdotool mousemove $SEEK_X $SEEK_Y click 1; sleep 1.5
grep -q "PLAYER_SEEK frac=" "$PROOF_TMP/player.log" || fail "seek bar click did not seek"
shot "$SHOT_PREFIX-seeked.png"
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

# --- backend control mechanism: live IPC vs restart ---
python3 - "$PROOF_TMP/player.log" "$BACKEND" <<'PYEOF' || fail "backend control mechanism assertion"
import re, sys
log = open(sys.argv[1]).read()
backend = sys.argv[2]
plays = re.findall(r'PLAYER_PLAY .*backend=(\w+) pid=(\d+)', log)
assert plays, "no PLAYER_PLAY"
first_backend, first_pid = plays[0]
if backend:
    assert first_backend == backend, plays
if first_backend == "mpv":
    # One process the whole time: every control live IPC.
    assert len(plays) == 1, f"mpv restarted: {plays}"
    assert "PLAYER_RESTART_IN_PLACE" not in log, "mpv fell back to restart"
    live = re.findall(r'PLAYER_LIVE backend=mpv action=(\w+) id=(\d+) pid=(\d+)', log)
    actions = {a for a, _, _ in live}
    for need in ("pause", "seek", "mute", "volume", "speed", "sid"):
        assert need in actions, f"no live {need}: {live}"
    assert all(pid == first_pid for _, _, pid in live), f"live pid changed: {live} vs {first_pid}"
    ok_ids = {int(i) for i in re.findall(r'PLAYER_IPC_OK id=(\d+)', log)}
    sent_ids = {int(i) for _, i, _ in live}
    assert sent_ids <= ok_ids, f"unacked IPC commands: sent {sorted(sent_ids)} ok {sorted(ok_ids)}"
    assert "PLAYER_IPC_ERR" not in log, "mpv rejected a live command"
    print(f"LIVE_OK mpv pid={first_pid} actions={sorted(actions)} ipc_ok={len(ok_ids)} restarts=0")
else:
    # ffplay has no control channel: restart-in-place is
    # the documented fallback, and every re-embed must
    # again be pre-map held (was_mapped=false).
    assert "PLAYER_RESTART_IN_PLACE backend=ffplay" in log, "ffplay fallback not exercised"
    embeds = re.findall(r'PLAYER_EMBED backend=ffplay .*was_mapped=(\w+) delay_ms=(\d+)', log)
    assert embeds and all(m == "false" for m, _ in embeds), f"flash on re-embed: {embeds}"
    print(f"FFPLAY_OK restarts={log.count('PLAYER_RESTART_IN_PLACE')} embeds={embeds} all pre-map held")
PYEOF

# --- fullscreen via F, Esc exits ---
xdotool key f; sleep 1.5
grep -q "PLAYER_FULLSCREEN on=true" "$PROOF_TMP/player.log" || fail "F did not fullscreen"
geom
echo "FULLSCREEN_GEOM X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
[ "$WIDTH" -ge 1200 ] || fail "fullscreen width $WIDTH"
shot "$SHOT_PREFIX-fullscreen.png"
xdotool key Escape; sleep 1.5
grep -q "PLAYER_FULLSCREEN on=false" "$PROOF_TMP/player.log" || fail "Esc did not exit fullscreen"

# --- resize: stage + embedded video follow ---
WID=$(xdotool search --name '^Player$' | head -1)
xdotool windowactivate $WID; xdotool windowsize --sync $WID 760 600; sleep 2
geom
echo "RESIZED_GEOM X=$X Y=$Y WIDTH=$WIDTH HEIGHT=$HEIGHT"
shot "$SHOT_PREFIX-resized.png"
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

# --- open second file via Open URL modal path field ---
# R114: header actions are right-aligned (Open File, Open
# URL, Up Next, Trim, Output; natural 104/96/84/64/168,
# 8px gaps, ay=12); the path field lives in the modal
# (460x176 centred, field cy+56, Open button bottom-right).
geom
clicks=$(python3 - "$X" "$Y" "$WIDTH" "$HEIGHT" <<'PYEOF'
import sys
x, y, w, h = map(int, sys.argv[1:5])
natural = [104, 96, 84, 64, 168]
total = sum(natural) + 32
hx = max(24, w - 24 - total)
xs = []
cx = hx
for bw in natural:
    xs.append(cx); cx += bw + 8
print(f"URLBTN_X={x + xs[1] + natural[1]//2} URLBTN_Y={y + 25}")
cw = min(460, w - 32); ch = 176
mcx, mcy = (w - cw)//2, (h - ch)//2
bw = (cw - 56)//3
print(f"FIELD_X={x + mcx + cw//2} FIELD_Y={y + mcy + 56 + 13}")
print(f"OPEN_X={x + mcx + 36 + bw*2 + bw//2} OPEN_Y={y + mcy + ch - 52 + 13}")
PYEOF
)
eval "$clicks"
xdotool mousemove $URLBTN_X $URLBTN_Y click 1; sleep 1
xdotool mousemove $FIELD_X $FIELD_Y click 1; sleep 0.5
xdotool key End; xdotool key --repeat 140 --delay 5 BackSpace; sleep 0.3
xdotool type --delay 10 "$SAMPLE2"; sleep 0.5
shot "$SHOT_PREFIX-open-typed.png"
xdotool mousemove $OPEN_X $OPEN_Y click 1; sleep 2.5
grep -q "PLAYER_OPEN src=$SAMPLE2" "$PROOF_TMP/player.log" || fail "Open via path field failed: $(tail -5 "$PROOF_TMP/player.log")"
shot "$SHOT_PREFIX-opened-second.png"

echo "--- player log ---"
grep -E "PLAYER_(READY|OPEN|PLAY|EMBED|STAGE|PAUSE|SEEK|MUTE|FULLSCREEN|LIVE|IPC|RESTART|SPEED|SUBTITLES|VOLUME)" "$PROOF_TMP/player.log" | tail -40
echo "PLAYER_PROOF_OK backend=${BACKEND:-auto} screenshots in $OUT"
