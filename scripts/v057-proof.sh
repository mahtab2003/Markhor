#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v057-proof.sh — v0.0.57 proof: Player embedded subtitle
# selection under mpv.
#
# Audit findings fixed this round:
#  1. subtitle_tracks() stored ffprobe's GLOBAL stream index
#     (video 0, audio 1, subtitles 2, 3) and play() passed it
#     as mpv --sid=<idx>. mpv --sid is the per-type track ID
#     (1 = first subtitle track; --ff-sid is the FFmpeg stream
#     index), so embedded selection picked nothing / the wrong
#     track. Fix: SubtitleTrack keeps stream_index AND
#     mpv_sid (1-based ordinal among subtitle tracks).
#  2. scripts/package.sh Recommends lacked mpv, so a normal
#     install never got the embedded-subtitle backend.
#  3. mpv position/duration: --no-terminal silences mpv's
#     terminal status line completely, and the stderr parser
#     only knew ffplay's "Duration:"/"A-V:" lines, so the seek
#     bar never moved under mpv. Fix: JSON IPC socket
#     (--input-ipc-server, get_property time-pos/duration).
#
# Real fixture: ffmpeg-muxed mkv, video+audio+eng srt+urd srt
# (streams 0,1,2,3). mpv is not installed system-wide on this
# box; when an extracted real mpv tree exists at
# target/mpv-real/root (apt-get download mpv + deps, dpkg-deb
# -x, no system install) the proof runs REAL mpv through a
# thin argv-recording wrapper. Otherwise it falls back to a
# labelled PATH SHIM named mpv that records argv and serves
# the JSON IPC socket (time-pos 3.0 / duration 12.0, with an
# interleaved event line) - command-construction + IPC proof
# only, no subtitle rendering. The ffplay sidecar path is
# proven with real ffplay either way.
# Captures docs/screenshots/v0.0.57/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.57
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v057-home-$RUN_ID"
export TMPDIR="$PWD/target/v057-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
fail() {
    echo "V057_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/player.log" 2>/dev/null || true
    cat "$TMPDIR/mpv-shim.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${PLAYER_PID:-}"; PLAYER_PID=""
    sleep 1
}
cleanup() {
    stop_session
    if [ -f "$TMPDIR/mpv-shim.pids" ]; then
        for p in $(cat "$TMPDIR/mpv-shim.pids"); do kill_pid "$p"; done
    fi
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V057_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V057_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Real fixture: mkv with 2 embedded subtitle tracks. ---
FIX="$HOME/Videos/fixture.mkv"
printf '1\n00:00:00,500 --> 00:00:11,000\nENGLISH subtitle track one\n' > "$TMPDIR/eng.srt"
printf '1\n00:00:00,500 --> 00:00:11,000\nURDU subtitle track two\n' > "$TMPDIR/urd.srt"
ffmpeg -v error -y \
  -f lavfi -i "testsrc2=size=320x180:rate=10:duration=12" \
  -f lavfi -i "sine=frequency=440:duration=12" \
  -i "$TMPDIR/eng.srt" -i "$TMPDIR/urd.srt" \
  -map 0:v -map 1:a -map 2:s -map 3:s \
  -c:v libx264 -pix_fmt yuv420p -c:a aac -c:s srt \
  -metadata:s:s:0 language=eng -metadata:s:s:1 language=urd \
  "$FIX" || fail "ffmpeg fixture mux"
ffprobe -v quiet -print_format json -show_streams "$FIX" > "$TMPDIR/streams.json"
python3 - "$TMPDIR/streams.json" <<'PYEOF' || fail "fixture stream layout"
import json, sys
st = json.load(open(sys.argv[1]))["streams"]
kinds = [(s["index"], s["codec_type"]) for s in st]
assert kinds == [(0, "video"), (1, "audio"), (2, "subtitle"), (3, "subtitle")], kinds
langs = [s["tags"]["language"] for s in st if s["codec_type"] == "subtitle"]
assert langs == ["eng", "urd"], langs
print("FIXTURE_OK streams=0:video,1:audio,2:subtitle/eng,3:subtitle/urd")
PYEOF

# --- mpv: real extracted tree via argv wrapper, else shim. ---
SHIMDIR="$TMPDIR/shim"; mkdir -p "$SHIMDIR"
export MPV_SHIM_LOG="$TMPDIR/mpv-shim.log" MPV_SHIM_PIDS="$TMPDIR/mpv-shim.pids"
: > "$MPV_SHIM_LOG"; : > "$MPV_SHIM_PIDS"
REAL_MPV="$PWD/target/mpv-real/root/usr/bin/mpv"
if [ -x "$REAL_MPV" ] && LD_LIBRARY_PATH="$PWD/target/mpv-real/root/usr/lib/x86_64-linux-gnu" "$REAL_MPV" --version >/dev/null 2>&1; then
    MPV_REAL=1
    cat > "$SHIMDIR/mpv" <<WRAPEOF
#!/bin/sh
# argv-recording wrapper around REAL mpv (extracted tree).
echo "ARGV \$*" >> "$MPV_SHIM_LOG"
echo \$\$ >> "$MPV_SHIM_PIDS"
LD_LIBRARY_PATH="$PWD/target/mpv-real/root/usr/lib/x86_64-linux-gnu" exec "$REAL_MPV" "\$@"
WRAPEOF
    chmod +x "$SHIMDIR/mpv"
    echo "MPV_BACKEND_NOTE real mpv via extracted tree (argv wrapper)"
    "$SHIMDIR/mpv" --version | head -1
else
    MPV_REAL=0
    cat > "$SHIMDIR/mpv" <<'PYEOF'
#!/usr/bin/env python3
# mpv SHIM for v057 proof (real mpv not installed on this box):
# records argv, answers --version, serves the JSON IPC socket
# with time-pos=3.0 / duration=12.0 and one interleaved event.
import json, os, socket, sys
args = sys.argv[1:]
if args and args[0] in ("--version", "-version"):
    print("mpv shim (v057 proof)")
    sys.exit(0)
with open(os.environ["MPV_SHIM_LOG"], "a") as f:
    f.write("ARGV " + " ".join(args) + "\n")
with open(os.environ["MPV_SHIM_PIDS"], "a") as f:
    f.write(str(os.getpid()) + "\n")
ipc = [a.split("=", 1)[1] for a in args if a.startswith("--input-ipc-server=")]
if not ipc:
    sys.exit(3)
srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(ipc[0]); srv.listen(1)
conn, _ = srv.accept()
conn.sendall(b'{"event":"playback-restart"}\n')
buf = b""
while True:
    data = conn.recv(4096)
    if not data:
        break
    buf += data
    while b"\n" in buf:
        line, buf = buf.split(b"\n", 1)
        if not line.strip():
            continue
        req = json.loads(line)
        prop = req["command"][1]
        val = 3.0 if prop == "time-pos" else 12.0
        conn.sendall((json.dumps(
            {"error": "success", "data": val,
             "request_id": req.get("request_id")}) + "\n").encode())
PYEOF
    chmod +x "$SHIMDIR/mpv"
    echo "MPV_BACKEND_NOTE real mpv absent; using labelled PATH shim for argv+IPC proof"
fi
export PATH="$SHIMDIR:$PATH"

# CLI: both tracks listed, global index AND per-type sid.
markhor-player --subtitles "$FIX" > "$TMPDIR/subs.log" 2>&1 || fail "player --subtitles"
cat "$TMPDIR/subs.log"
grep -q "PLAYER_SUBTITLE_TRACK index=2 sid=1 label=eng" "$TMPDIR/subs.log" || fail "eng track index/sid"
grep -q "PLAYER_SUBTITLE_TRACK index=3 sid=2 label=urd" "$TMPDIR/subs.log" || fail "urd track index/sid"
grep -q "PLAYER_SUBTITLES_OK tracks=2 backend=mpv" "$TMPDIR/subs.log" || fail "subtitles ok line"
echo "SUBTITLE_TRACKS_OK index=2/sid=1/eng index=3/sid=2/urd"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_player() { # $1 = extra PATH prefix mode: mpv|ffplay
    : > "$TMPDIR/player.log"
    if [ "$1" = "ffplay" ]; then
        env PATH="$PWD/target/debug:/usr/bin:/bin" \
          MARKHOR_PLAYER_GEOMETRY=120,70,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
          markhor-player "$FIX" >"$TMPDIR/player.log" 2>&1 &
    else
        MARKHOR_PLAYER_GEOMETRY=120,70,860,560 MARKHOR_PLAYER_NO_AUTOPLAY=1 \
          markhor-player "$FIX" >"$TMPDIR/player.log" 2>&1 &
    fi
    PLAYER_PID=$!
    sleep 3
    grep -q "PLAYER_READY" "$TMPDIR/player.log" || fail "player did not start"
    grep -q "PLAYER_OPEN .* subtitles=2" "$TMPDIR/player.log" || fail "player open subtitles!=2"
    PWID=$(xdotool search --class Markhor-player | head -1)
    [ -n "$PWID" ] || fail "player window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PLAYER_WINDOW x=$WX y=$WY"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
move_video_window() { # keep Player visible; video bottom-right
    VWID=$(xdotool search --name "fixture" 2>/dev/null | head -1)
    if [ -n "$VWID" ]; then xdotool windowmove "$VWID" 920 545 2>/dev/null || true; sleep 2; fi
}
# Button centres (client coords): Play 148,220  Stop 250,220
# Subtitles 325,256.
seek_filled() { # $1 = png; filled seek-bar pixels (IPC pos proof)
    python3 - "$1" "$WX" "$WY" <<'PYEOF'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
x0, y = int(sys.argv[2]) + 24, int(sys.argv[3]) + 172
row = [im.getpixel((x, y)) for x in range(x0, x0 + 812)]
# Accent fill is saturated; track/border is near-grey.
filled = sum(1 for r, g, b in row if max(r, g, b) - min(r, g, b) > 60)
print("SEEK_FILLED_PX", filled, "of", len(row))
assert filled > 30, "seek bar not filled: IPC position did not land"
PYEOF
}

run_mode() {
    mode=$1
    printf 'mode = "%s"\n' "$mode" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($mode)"

    start_player mpv
    grep -q "PLAYER_READY backend=mpv" "$TMPDIR/player.log" || fail "backend not mpv ($mode)"
    # Off -> eng (track 1), then Play: shim argv must carry --sid=1.
    click_rel 325 256
    grep -q "PLAYER_SUBTITLES sel=Some(0) label=eng" "$TMPDIR/player.log" || fail "sel eng ($mode)"
    click_rel 148 220 2
    grep -q "PLAYER_PLAY .* backend=mpv sid=1 " "$TMPDIR/player.log" || fail "play sid=1 log ($mode)"
    grep -q -- "--sid=1" "$MPV_SHIM_LOG" || fail "shim argv --sid=1 ($mode)"
    grep -q -- "--input-ipc-server=" "$MPV_SHIM_LOG" || fail "shim argv ipc ($mode)"
    if grep -q -- "--sid=2" "$MPV_SHIM_LOG" && [ "$mode" = "light" ]; then
        fail "shim argv --sid=2 before urd selected"
    fi
    move_video_window
    sh scripts/ov-capture.sh "$OUT/$mode-player-eng.png" || fail "capture eng $mode"
    seek_filled "$OUT/$mode-player-eng.png" || fail "IPC position/seek ($mode)"
    echo "MPV_SID1_IPC_OK $mode"
    # eng -> urd (track 2): restart in place, --sid=2 + --start.
    click_rel 325 256 2
    grep -q "PLAYER_SUBTITLES sel=Some(1) label=urd" "$TMPDIR/player.log" || fail "sel urd ($mode)"
    grep -q "PLAYER_PLAY .* backend=mpv sid=2 " "$TMPDIR/player.log" || fail "play sid=2 log ($mode)"
    grep -q -- "--sid=2" "$MPV_SHIM_LOG" || fail "shim argv --sid=2 ($mode)"
    grep -qE -- "--start=[0-9]" "$MPV_SHIM_LOG" || fail "restart --start from IPC pos ($mode)"
    move_video_window
    sh scripts/ov-capture.sh "$OUT/$mode-player-urd.png" || fail "capture urd $mode"
    echo "MPV_SID2_OK $mode"
    if [ "$mode" = "light" ]; then
        # urd -> Off: restart with --sid=no. Full cycle proven.
        click_rel 325 256 2
        grep -q "PLAYER_SUBTITLES sel=None label=Off" "$TMPDIR/player.log" || fail "sel off"
        grep -q -- "--sid=no" "$MPV_SHIM_LOG" || fail "shim argv --sid=no"
        move_video_window
        sh scripts/ov-capture.sh "$OUT/light-player-off.png" || fail "capture off"
        echo "SUBTITLE_CYCLE_OK Off->eng(sid=1)->urd(sid=2)->Off(sid=no)"
    fi
    click_rel 250 220 1   # Stop: kills the shim child
    kill_pid "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5

    if [ "$mode" = "light" ]; then
        # ffplay sidecar regression with REAL ffplay: sidecar
        # .srt beside the fixture, no mpv on PATH.
        cp "$TMPDIR/eng.srt" "$HOME/Videos/fixture.srt"
        start_player ffplay
        grep -q "PLAYER_READY backend=ffplay" "$TMPDIR/player.log" || fail "backend not ffplay"
        click_rel 325 256
        grep -q "PLAYER_SUBTITLES sel=Some(0) label=eng (subrip) backend=ffplay" "$TMPDIR/player.log" \
          || fail "ffplay subtitle selection"
        click_rel 148 220 3
        grep -q "PLAYER_PLAY .* backend=ffplay" "$TMPDIR/player.log" || fail "ffplay play log"
        FF_PID=$(pgrep -P "$PLAYER_PID" | head -1)
        [ -n "$FF_PID" ] || fail "ffplay child not running"
        tr '\0' ' ' < "/proc/$FF_PID/cmdline" > "$TMPDIR/ffplay-cmdline.txt"
        cat "$TMPDIR/ffplay-cmdline.txt"; echo
        grep -q "subtitles=.*fixture.srt" "$TMPDIR/ffplay-cmdline.txt" \
          || fail "ffplay sidecar filter not in argv"
        move_video_window
        sh scripts/ov-capture.sh "$OUT/light-player-ffplay-sidecar.png" || fail "capture ffplay"
        echo "FFPLAY_SIDECAR_OK"
        click_rel 250 220 1   # Stop ffplay
        kill_pid "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5
        rm -f "$HOME/Videos/fixture.srt"
    fi
    stop_session
}
run_mode light
run_mode dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.57/*.png"))
assert len(files) == 6, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 6, "duplicate screenshots"
print("V057_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V057_PROOF_OK"
