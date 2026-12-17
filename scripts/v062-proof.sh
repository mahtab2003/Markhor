#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v062-proof.sh — v0.0.62 proof: Music EQ slider drag +
# seek-bar drag (the v0.0.61 deferred item "EQ slider drag
# (click-to-set only, like the seek bar)").
#
# Audit: both were ButtonPress-only; MotionNotify only set
# the cursor and there was no ButtonRelease handler at all
# (the window mask already carried BUTTON_RELEASE +
# POINTER_MOTION). v0.0.62: press starts a drag, motion
# previews live (EQ gain / seek target, no commit), release
# commits exactly once (EQ: persist + restart in place
# preserving position/paused; seek: one seek, paused
# preserved). A plain click is a zero-length drag.
#
# Deterministic gate: GUI under Xvfb, xdotool performs real
# press-move-release drags (not clicks): EQ 16k band from
# -10 dB up to +6 dB while playing — mid-drag the store must
# still say Flat (commit on release only), after release
# the store says Custom with 16k=+6.0, exactly one MUSIC_EQ
# commit line, position keeps advancing; seek bar dragged
# 10% -> 50% (preview clock/bar mid-drag, one MUSIC_SEEK on
# release, position lands near half of the 30 s fixture);
# dark run drags the 32 Hz band back to 0 dB with the
# persisted Custom curve. Captures docs/screenshots/v0.0.62/
# (light + dark). Cleanup is PID-scoped only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.62
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v062-home-$RUN_ID"
export TMPDIR="$PWD/target/v062-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V062_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/music.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${MUS_PID:-}"; MUS_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V062_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V062_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture tracks (30 s, tagged). ---
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=30" \
  -metadata title="Drag Fixture Tone" -metadata artist="Markhor Test Ensemble" \
  -metadata album="Gate Fixtures" "$HOME/Music/drag-fixture.wav" \
  || fail "ffmpeg fixture track"
ffmpeg -v error -y -f lavfi -i "sine=frequency=660:duration=30" \
  -metadata title="Second Fixture" -metadata artist="Markhor Test Ensemble" \
  -metadata album="Gate Fixtures" "$HOME/Music/second.wav" \
  || fail "ffmpeg second track"
echo "FIXTURE_MEDIA_OK tracks=2"

# --- Known start: Flat via CLI. ---
markhor-music --eq flat > "$TMPDIR/eq-flat.log" 2>&1 || fail "--eq flat"
grep -q "filter=none" "$TMPDIR/eq-flat.log" || fail "flat has no filter"
echo "CLI_EQ_OK flat start"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_music() {
    : > "$TMPDIR/music.log"
    MARKHOR_MUSIC_GEOMETRY=110,60,900,580 markhor-music >"$TMPDIR/music.log" 2>&1 &
    MUS_PID=$!
    sleep 3
    grep -q "MUSIC_READY tracks=2 backend=ffplay" "$TMPDIR/music.log" \
      || fail "music did not start"
    PWID=$(xdotool search --class Markhor-music | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Music | head -1)
    [ -n "$PWID" ] || fail "music window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "MUSIC_WINDOW x=$WX y=$WY"
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Client coords (900x580, sidebar 224, content x=248 w=628):
# track row1 ~400,88; EQ button 568,559; panel x=248 y=210;
# slider track y=371..455 (84px: top +12, centre 413 = 0,
# bottom -12), band col centres x=279+62*i; seek track
# x=248..876, hit y=532..554 (bar at y=540).

run_light() {
    printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (light)"
    start_music
    # Play the fixture (first click selects, second plays).
    click_rel 400 88 1
    click_rel 400 88 3
    grep -q "MUSIC_POS" "$TMPDIR/music.log" || fail "playback position advancing"
    # Open the equaliser panel (Flat from the CLI reset).
    click_rel 568 559 1
    grep -q "MUSIC_EQ_PANEL open=true" "$TMPDIR/music.log" || fail "EQ panel opens"
    sh scripts/ov-capture.sh "$OUT/light-eq-flat.png" || fail "capture light flat"

    # --- Real drag: 16k band press at y=448 (-10 dB), move
    # up in steps to y=392 (+6 dB), hold, then release. ---
    xdotool mousemove $(($WX + 837)) $(($WY + 448)) mousedown 1
    sleep 0.5
    xdotool mousemove $(($WX + 837)) $(($WY + 434)); sleep 0.4
    xdotool mousemove $(($WX + 837)) $(($WY + 420)); sleep 0.4
    xdotool mousemove $(($WX + 837)) $(($WY + 406)); sleep 0.4
    xdotool mousemove $(($WX + 837)) $(($WY + 392)); sleep 0.6
    grep -q "MUSIC_EQ_DRAG band=9 label=16k gain=+6.0" "$TMPDIR/music.log" \
      || fail "drag preview reached +6.0"
    DRAG_LINES=$(grep -c "MUSIC_EQ_DRAG band=9" "$TMPDIR/music.log")
    [ "$DRAG_LINES" -ge 3 ] || fail "drag motion steps logged ($DRAG_LINES)"
    # Commit-on-release: mid-drag the store still says Flat
    # and no MUSIC_EQ commit line exists yet.
    if grep -q "^MUSIC_EQ preset=" "$TMPDIR/music.log"; then
        fail "EQ committed before release"
    fi
    python3 - "$HOME" <<'PYEOF' || fail "store must be untouched mid-drag"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/music.json"))
assert st["eq_preset"] == "Flat", st.get("eq_preset")
print("STORE_OK mid-drag still Flat (commit on release only)")
PYEOF
    sh scripts/ov-capture.sh "$OUT/light-eq-dragging.png" || fail "capture light dragging"
    xdotool mousemove $(($WX + 837)) $(($WY + 392)) mouseup 1
    sleep 2
    grep -q "MUSIC_EQ_DRAG_END band=9 label=16k gain=+6.0" "$TMPDIR/music.log" \
      || fail "drag end at +6.0"
    grep -q 'MUSIC_EQ preset="Custom"' "$TMPDIR/music.log" || fail "release commits Custom"
    COMMITS=$(grep -c "^MUSIC_EQ preset=" "$TMPDIR/music.log")
    [ "$COMMITS" -eq 1 ] || fail "exactly one EQ commit on release (got $COMMITS)"
    python3 - "$HOME" <<'PYEOF' || fail "store after EQ drag"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/music.json"))
assert st["eq_preset"] == "Custom", st.get("eq_preset")
assert abs(st["eq_gains"][9] - 6.0) <= 0.5, st["eq_gains"]
print("STORE_OK custom persisted, 16k=%s" % st["eq_gains"][9])
PYEOF
    P1=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    sleep 3
    P2=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    [ "$P2" -gt "$P1" ] || fail "playback continues after drag commit ($P1->$P2)"
    echo "GUI_EQ_DRAG_OK steps=$DRAG_LINES commits=$COMMITS position $P1->$P2"
    sh scripts/ov-capture.sh "$OUT/light-eq-dragged.png" || fail "capture light dragged"

    # --- Seek drag: press at 10% (x=311), drag to 50%
    # (x=562), hold for the preview shot, release = one seek
    # to ~15 s of the 30 s fixture. ---
    click_rel 568 559 1
    grep -q "MUSIC_EQ_PANEL open=false" "$TMPDIR/music.log" || fail "EQ panel closes"
    xdotool mousemove $(($WX + 311)) $(($WY + 543)) mousedown 1
    sleep 0.5
    xdotool mousemove $(($WX + 400)) $(($WY + 543)); sleep 0.4
    xdotool mousemove $(($WX + 480)) $(($WY + 543)); sleep 0.4
    xdotool mousemove $(($WX + 562)) $(($WY + 543)); sleep 0.6
    grep -q "MUSIC_SEEK_DRAG frac=0.500" "$TMPDIR/music.log" \
      || fail "seek drag preview at 50%"
    if grep -q "^MUSIC_SEEK frac=" "$TMPDIR/music.log"; then
        fail "seek committed before release"
    fi
    sh scripts/ov-capture.sh "$OUT/light-seek-dragging.png" || fail "capture light seek dragging"
    xdotool mousemove $(($WX + 562)) $(($WY + 543)) mouseup 1
    sleep 2
    grep -q "^MUSIC_SEEK frac=0.500" "$TMPDIR/music.log" || fail "one seek on release"
    SEEKS=$(grep -c "^MUSIC_SEEK frac=" "$TMPDIR/music.log")
    [ "$SEEKS" -eq 1 ] || fail "exactly one seek commit (got $SEEKS)"
    P3=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    [ "$P3" -ge 14 ] || fail "position landed near seek target (pos=$P3)"
    sleep 2
    P4=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    [ "$P4" -gt "$P3" ] || fail "playback advancing after seek drag ($P3->$P4)"
    echo "GUI_SEEK_DRAG_OK seeks=$SEEKS position $P3->$P4"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (dark)"
    start_music
    click_rel 568 559 1
    grep -q "MUSIC_EQ_PANEL open=true" "$TMPDIR/music.log" || fail "EQ panel opens (dark)"
    # Persisted Custom curve from the light run is loaded;
    # drag the 32 Hz band from near the top (+11) to centre
    # (0 dB) and release.
    xdotool mousemove $(($WX + 279)) $(($WY + 375)) mousedown 1
    sleep 0.5
    xdotool mousemove $(($WX + 279)) $(($WY + 394)); sleep 0.4
    xdotool mousemove $(($WX + 279)) $(($WY + 413)); sleep 0.5
    xdotool mousemove $(($WX + 279)) $(($WY + 413)) mouseup 1
    sleep 2
    grep -q "MUSIC_EQ_DRAG_END band=0 label=32 gain=+0.0" "$TMPDIR/music.log" \
      || fail "dark drag end at 0.0"
    python3 - "$HOME" <<'PYEOF' || fail "store after dark drag"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/music.json"))
assert st["eq_preset"] == "Custom", st.get("eq_preset")
assert abs(st["eq_gains"][0] - 0.0) <= 0.5, st["eq_gains"]
assert abs(st["eq_gains"][9] - 6.0) <= 0.5, st["eq_gains"]
print("STORE_OK dark drag persisted, 32=%s 16k=%s" % (st["eq_gains"][0], st["eq_gains"][9]))
PYEOF
    sh scripts/ov-capture.sh "$OUT/dark-eq-dragged.png" || fail "capture dark dragged"
    echo "GUI_EQ_DRAG_OK dark band drag with persisted Custom curve"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.62/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V062_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V062_PROOF_OK"
