#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v061-proof.sh — v0.0.61 proof: Music equaliser.
#
# Audit: markhor-music had NO EQ (FEATURE-MATRIX row Out); playback
# is one ffplay subprocess launched from Player::play (play /
# next / prev / seek / volume-restart / repeat all funnel
# through it). ffplay's -af equalizer chain was verified
# empirically before building: a 60 Hz + 8 kHz mix rendered
# through ffmpeg with the same filter showed +12 dB at the
# boosted band, and ffplay accepted the chain (an invalid
# filter errors in the filtergraph instead).
#
# Deterministic gate: CLI preset list/set/show/gains + honest
# failure on an unknown preset; the exact filter strings the
# CLI prints are rendered through ffmpeg over a two-tone mix
# and band energy is measured (Goertzel) — Bass Booster must
# raise the 60 Hz / 8 kHz ratio, Treble Booster must invert
# it; GUI: play a real track, open the EQ panel, pick Bass
# Booster mid-playback (restart in place, position keeps
# advancing, store persisted), click a band slider (Custom),
# back to Flat; dark run with Rock preset. Captures
# docs/screenshots/v0.0.61/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.61
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v061-home-$RUN_ID"
export TMPDIR="$PWD/target/v061-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V061_FAIL: $1"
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
    if [ -z "${V061_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V061_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- Fixture tracks: two-tone mix (60 Hz + 8 kHz), tagged. ---
ffmpeg -v error -y -f lavfi -i "sine=frequency=60:duration=30" \
  -f lavfi -i "sine=frequency=8000:duration=30" \
  -filter_complex "[0][1]amix=inputs=2:normalize=0,volume=0.3" \
  -metadata title="EQ Fixture Tone" -metadata artist="Markhor Test Ensemble" \
  -metadata album="Gate Fixtures" "$HOME/Music/eq-fixture.wav" \
  || fail "ffmpeg fixture track"
ffmpeg -v error -y -f lavfi -i "sine=frequency=440:duration=30" \
  -metadata title="Second Fixture" -metadata artist="Markhor Test Ensemble" \
  -metadata album="Gate Fixtures" "$HOME/Music/second.wav" \
  || fail "ffmpeg second track"
cp "$HOME/Music/eq-fixture.wav" "$TMPDIR/mix.wav"
echo "FIXTURE_MEDIA_OK tracks=2"

# --- CLI: list / set / show / gains / honest failure. ---
markhor-music --eq-list > "$TMPDIR/eq-list.log" 2>&1 || fail "--eq-list"
grep -q "MUSIC_EQ_LIST_OK presets=11" "$TMPDIR/eq-list.log" || fail "preset count"
grep -q "MUSIC_EQ_PRESET Bass Booster" "$TMPDIR/eq-list.log" || fail "bass preset listed"
markhor-music --eq bass-booster > "$TMPDIR/eq-bass.log" 2>&1 || fail "--eq bass-booster"
grep -q 'MUSIC_EQ_OK preset="Bass Booster" filter=volume=-7.0dB,equalizer=f=32' \
  "$TMPDIR/eq-bass.log" || fail "bass filter string"
markhor-music --eq-show > "$TMPDIR/eq-show.log" 2>&1 || fail "--eq-show"
grep -q 'preset="Bass Booster"' "$TMPDIR/eq-show.log" || fail "show bass"
if markhor-music --eq loudness-max > "$TMPDIR/eq-bad.log" 2>&1; then
    fail "unknown preset must fail honestly"
fi
grep -q "MUSIC_EQ_FAIL" "$TMPDIR/eq-bad.log" || fail "unknown preset FAIL line"
markhor-music --eq treble-booster > "$TMPDIR/eq-treble.log" 2>&1 || fail "--eq treble-booster"
markhor-music --eq-gains "12,0,0,0,0,0,0,0,0,-12" > "$TMPDIR/eq-gains.log" 2>&1 \
  || fail "--eq-gains"
grep -q 'preset="Custom"' "$TMPDIR/eq-gains.log" || fail "custom gains"
if markhor-music --eq-gains "1,2,3" > "$TMPDIR/eq-gains-bad.log" 2>&1; then
    fail "short --eq-gains must fail honestly"
fi
markhor-music --eq flat > "$TMPDIR/eq-flat.log" 2>&1 || fail "--eq flat"
grep -q "filter=none" "$TMPDIR/eq-flat.log" || fail "flat has no filter"
echo "CLI_EQ_OK list=11 set/show/gains + honest failures"

# --- Measured band energy with the exact CLI filter strings. ---
BASS_AF=$(sed -n 's/.*filter=//p' "$TMPDIR/eq-bass.log")
TREBLE_AF=$(sed -n 's/.*filter=//p' "$TMPDIR/eq-treble.log")
ffmpeg -v error -y -i "$TMPDIR/mix.wav" -af "$BASS_AF" "$TMPDIR/bass.wav" \
  || fail "render bass"
ffmpeg -v error -y -i "$TMPDIR/mix.wav" -af "$TREBLE_AF" "$TMPDIR/treble.wav" \
  || fail "render treble"
python3 - "$TMPDIR" <<'PYEOF' || fail "band energy measurement"
import math, struct, sys, wave
def band(path, freq):
    w = wave.open(path); n = w.getnframes(); sr = w.getframerate()
    ch = w.getnchannels(); raw = w.readframes(n)
    d = struct.unpack(f"<{len(raw)//2}h", raw)[::ch]
    k = 2 * math.pi * freq / sr; c = 2 * math.cos(k); s1 = s2 = 0.0
    for x in d:
        s0 = x + c * s1 - s2; s2 = s1; s1 = s0
    return math.sqrt(max(s1*s1 + s2*s2 - c*s1*s2, 0)) / len(d)
tmp = sys.argv[1]
flat_lo, flat_hi = band(f"{tmp}/mix.wav", 60), band(f"{tmp}/mix.wav", 8000)
bass_lo, bass_hi = band(f"{tmp}/bass.wav", 60), band(f"{tmp}/bass.wav", 8000)
treb_lo, treb_hi = band(f"{tmp}/treble.wav", 60), band(f"{tmp}/treble.wav", 8000)
print(f"BAND_ENERGY flat 60Hz={flat_lo:.0f} 8kHz={flat_hi:.0f} "
      f"bass 60Hz={bass_lo:.0f} 8kHz={bass_hi:.0f} "
      f"treble 60Hz={treb_lo:.0f} 8kHz={treb_hi:.0f}")
assert 0.7 < flat_lo / flat_hi < 1.4, "fixture tones balanced"
# Despite the -7 dB headroom cut, the boosted band ends up
# louder than flat in absolute terms and the spectral tilt
# more than doubles.
assert bass_lo > flat_lo and bass_lo / bass_hi > 2.2 * (flat_lo / flat_hi), "bass preset tilts low"
assert treb_hi > flat_hi and treb_hi / treb_lo > 2.2 * (flat_hi / flat_lo), "treble preset tilts high"
print("EQ_BAND_ENERGY_OK bass and treble presets measurably tilt the spectrum")
PYEOF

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
# preset row1 y=256 (Flat 326, Bass Booster 466); slider
# track y=371..455, band cols centres x=279+62*i.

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
    # Pick Bass Booster mid-playback: restart in place.
    click_rel 466 256 2
    grep -q 'MUSIC_EQ preset="Bass Booster" filter=volume=-7.0dB' "$TMPDIR/music.log" \
      || fail "GUI bass booster applied"
    python3 - "$HOME" <<'PYEOF' || fail "store after GUI preset"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/music.json"))
assert st["eq_preset"] == "Bass Booster", st.get("eq_preset")
assert st["eq_gains"][0] == 7.0 and st["eq_gains"][1] == 6.0, st["eq_gains"]
print("STORE_OK eq_preset=Bass Booster persisted")
PYEOF
    P1=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    sleep 3
    P2=$(grep "MUSIC_POS" "$TMPDIR/music.log" | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
    [ "$P2" -gt "$P1" ] || fail "playback continues after EQ restart ($P1->$P2)"
    echo "GUI_EQ_RESTART_OK position $P1->$P2 after preset change"
    sh scripts/ov-capture.sh "$OUT/light-eq-bass.png" || fail "capture light bass"
    # Click the 16k band near the top: Custom curve.
    click_rel 837 374 2
    grep -q 'MUSIC_EQ preset="Custom"' "$TMPDIR/music.log" || fail "slider click -> Custom"
    python3 - "$HOME" <<'PYEOF' || fail "store after slider click"
import json, sys
st = json.load(open(sys.argv[1] + "/.local/share/markhor/music.json"))
assert st["eq_preset"] == "Custom", st.get("eq_preset")
assert st["eq_gains"][9] >= 10.0, st["eq_gains"]
print("STORE_OK custom gains persisted, 16k=%s" % st["eq_gains"][9])
PYEOF
    sh scripts/ov-capture.sh "$OUT/light-eq-custom.png" || fail "capture light custom"
    # Back to Flat for the dark run's known start.
    click_rel 326 256 1
    grep -q 'MUSIC_EQ preset="Flat" filter=none' "$TMPDIR/music.log" || fail "GUI flat"
    echo "GUI_EQ_OK light panel/preset/slider/flat"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_light

run_dark() {
    markhor-music --eq rock >/dev/null 2>&1 || fail "CLI rock for dark run"
    printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start (dark)"
    start_music
    click_rel 568 559 1
    grep -q "MUSIC_EQ_PANEL open=true" "$TMPDIR/music.log" || fail "EQ panel opens (dark)"
    sh scripts/ov-capture.sh "$OUT/dark-eq-rock.png" || fail "capture dark rock"
    echo "GUI_EQ_OK dark panel with persisted Rock preset"
    kill_pid "$MUS_PID"; MUS_PID=""; sleep 0.5
    stop_session
}
run_dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.61/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V061_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V061_PROOF_OK"
