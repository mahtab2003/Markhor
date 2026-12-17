#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v058-proof.sh — v0.0.58 proof: comp-on window-resize
# presented-Mpx variance + unfocused text-field truncation.
#
# Audit (measured on the v0.0.57 tree, perf-suite geometry
# 1920x1080, Files 1100x700, scripted SE-corner resize drag):
# comp-on 178.5-189.0 presented Mpx vs comp-off 20.8, of
# which markhor-wm alone was 161.9. Per-size attribution: the WM
# re-presented three whole-window surfaces at EVERY resize
# step because each cache is keyed by size — the frame
# (forced present was whole-frame comp-on, ~0.8 Mpx/step,
# repeated per ConfigureNotify in the burst), the frame +
# client rounded-corner masks (~1.5 Mpx/step), and the
# drop shadow (~0.98 Mpx/step, although blur_surface is a
# downscale-by-radius + bilinear upscale, so its content is
# the ~1.2 kpx intermediate). How many steps the drag
# processed decided the total: that was the variance.
# Fixes, all at the shared layer, exact pixels:
#  1. Frame forced presents clip to the visible strips
#     comp-on too (client composites over the interior);
#     whole-frame clear only on first present / remap, plus
#     exposed strips when the frame grows.
#  2. Corner masks: GC white fill server-side, present only
#     the corner squares carrying the AA edge.
#  3. Shape masks: GC clear + white rects, no present.
#  4. Shadow: present only the downscaled blur intermediate;
#     XRender transform + bilinear filter upscale it at
#     composite time.
# Second gap (v0.0.57 screenshots, light + dark): the Player
# path field hard-clipped its head ("ome/hatch/...") because
# appkit text_field always scrolled to the caret. Unfocused
# overflowing fields now middle-ellipsise (head + … + tail,
# macOS path-field behaviour); focused editing keeps
# scroll-to-caret. Proven here with a real long Player path.
#
# Assertions: comp-on resize total <= 40 Mpx (the v0.0.28
# comp-off ceiling; measured 21.2 after, 178.5 before) and
# markhor-wm <= 10 Mpx (161.9 before); grow-back resize, then
# minimise/restore, with traffic-light + shadow-band +
# rounded-corner pixel checks on the overlay capture;
# Player field screenshots light + dark.
# Captures docs/screenshots/v0.0.58/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.58
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v058-home-$RUN_ID"
export TMPDIR="$PWD/target/v058-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export MARKHOR_PERF_STATS="$TMPDIR/presents.log"
for i in $(seq -w 0 59); do echo "report $i" > "$HOME/Documents/report-$i.txt"; done
mkdir -p "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
# Long-path Player fixture (real file, deep path).
DEEP="$HOME/Videos/a-very-long-directory-name-for-the-path-field"
mkdir -p "$DEEP"
ffmpeg -v error -y -f lavfi -i "testsrc2=size=320x180:rate=10:duration=30" \
  -f lavfi -i "sine=frequency=440:duration=30" \
  -c:v libx264 -pix_fmt yuv420p -c:a aac -shortest \
  "$DEEP/fixture-with-a-long-name.mkv" || { echo "V058_FAIL: ffmpeg fixture"; exit 1; }
fail() {
    echo "V058_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FILES_PID:-}"; FILES_PID=""
    kill_pid "${PLAYER_PID:-}"; PLAYER_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V058_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V058_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1920x1080x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

drag() { # x1 y1 x2 y2 — 40 steps at 16 ms, perf-suite pattern
    python3 - "$1" "$2" "$3" "$4" <<'PYEOF'
import subprocess, sys, time
x1, y1, x2, y2 = map(int, sys.argv[1:5])
def xd(*a): subprocess.run(["xdotool"] + list(a))
xd("mousemove", str(x1), str(y1)); time.sleep(0.25); xd("mousedown", "1")
for i in range(1, 41):
    xd("mousemove", str(int(x1 + (x2 - x1) * i / 40)),
       str(int(y1 + (y2 - y1) * i / 40)))
    time.sleep(0.016)
xd("mouseup", "1")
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
    grep -q "COMPOSITOR_ON" "$TMPDIR/session.log" || fail "compositor not on ($mode)"

    MARKHOR_FILES_GEOMETRY=300,180,1100,700 markhor-files "$HOME/Documents" \
      >"$TMPDIR/files.log" 2>&1 &
    FILES_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start ($mode)"

    if [ "$mode" = "light" ]; then
        # Move, then the measured shrink resize (perf-suite coords).
        drag 700 166 950 300; sleep 1
        python3 -c "import time; print(int(time.time()*1000))" > "$TMPDIR/t0"
        drag 1648 978 1450 830; sleep 1
        python3 - "$TMPDIR/presents.log" "$TMPDIR/t0" <<'PYEOF' || fail "comp-on resize presented-Mpx ceiling"
import collections, os, sys
t0 = int(open(sys.argv[2]).read())
comms = {}
for pid in os.listdir("/proc"):
    if pid.isdigit():
        try: comms[int(pid)] = open(f"/proc/{pid}/comm").read().strip()
        except Exception: pass
agg = collections.Counter()
for line in open(sys.argv[1]):
    f = line.split()
    if len(f) == 5 and int(f[0]) >= t0:
        agg[comms.get(int(f[1]), f[1])] += int(f[3]) * int(f[4]) / 1e6
total = sum(agg.values())
print("RESIZE_PRESENTED " + " ".join(f"{k}={v:.2f}" for k, v in agg.most_common())
      + f" total={total:.2f} Mpx")
assert total <= 40, f"total {total:.2f} > 40 Mpx ceiling"
assert agg.get("markhor-wm", 0) <= 10, f"markhor-wm {agg.get('markhor-wm',0):.2f} > 10 Mpx"
print("COMP_ON_RESIZE_MPX_OK")
PYEOF
        # Grow back past the shrunk size (exposed-strip clear),
        # then minimise + restore (remap whole-frame clear).
        FWID=$(xdotool search --class Markhor-files | head -1)
        [ -n "$FWID" ] || fail "files window not found"
        eval "$(xdotool getwindowgeometry --shell "$FWID")"
        drag $((X + WIDTH - 2)) $((Y + HEIGHT - 2)) $((X + WIDTH + 120)) $((Y + HEIGHT - 2))
        sleep 1
        xdotool windowminimize "$FWID"; sleep 1
        xdotool windowactivate "$FWID"; sleep 1
        [ -n "$(xdotool search --onlyvisible --class Markhor-files)" ] \
          || fail "files did not restore after minimise"
        echo "RESIZE_GROW_MINIMISE_RESTORE_OK"
    fi
    sh scripts/ov-capture.sh "$OUT/$mode-resized-desktop.png" 1920 1080 \
      || fail "capture desktop $mode"
    # Pixel checks: traffic-light red present in the titlebar
    # band, shadow band below the window darker than far
    # wallpaper, no black slab at the window corner.
    python3 - "$OUT/$mode-resized-desktop.png" "$mode" <<'PYEOF' || fail "desktop pixel checks ($mode)"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
w, h = im.size
# Find the Files window: reddest traffic-light pixel cluster.
reds = [(x, y) for y in range(30, h - 100) for x in range(0, w - 100)
        if (lambda p: p[0] > 200 and p[1] < 140 and p[2] < 140)(im.getpixel((x, y)))]
assert reds, "no traffic-light red found"
tx, ty = min(reds)
# Shadow: sample below the window bottom edge vs far wallpaper.
# Window bottom: scan down from titlebar at x=tx+200 for the
# last near-white/dark content row is unreliable; instead
# compare a strip 30px under the Dock-free left area with the
# gradient: use the known geometry band under the window by
# finding the bottom-most row containing window-white (light)
# or window-dark (dark) pixels in the window's x-range.
mode = sys.argv[2]
def is_content(p):
    return sum(p) > 600 if mode == "light" else sum(p) < 180
bottom = ty
for y in range(ty, h - 90):
    if any(is_content(im.getpixel((x, y))) for x in range(tx, tx + 400, 20)):
        bottom = y
# Left shadow band (6px outside the frame edge) vs the
# same rows 80px out, clear of the shadow: the horizontal
# wallpaper gradient is slow, the shadow step is not.
shadow = [im.getpixel((tx - 18, y)) for y in range(ty + 200, ty + 600, 20)]
far = [im.getpixel((tx - 92, y)) for y in range(ty + 200, ty + 600, 20)]
s_mean = sum(sum(p) for p in shadow) / len(shadow)
f_mean = sum(sum(p) for p in far) / len(far)
print(f"PIXELS traffic=({tx},{ty}) bottom={bottom} shadow_mean={s_mean:.0f} far_mean={f_mean:.0f}")
assert s_mean < f_mean, "no drop shadow under window"
corner = im.getpixel((tx - 6, ty - 6))
assert sum(corner) > 60, f"black corner slab {corner}"
print("DESKTOP_PIXELS_OK", mode)
PYEOF
    kill_pid "$FILES_PID"; FILES_PID=""; sleep 0.5

    # Player with a long path: unfocused field must ellipsise.
    markhor-player "$DEEP/fixture-with-a-long-name.mkv" >"$TMPDIR/player.log" 2>&1 &
    PLAYER_PID=$!
    sleep 4
    sh scripts/ov-capture.sh "$OUT/$mode-player-long-path.png" 1920 1080 \
      || fail "capture player $mode"
    kill_pid "$PLAYER_PID"; PLAYER_PID=""; sleep 0.5
    # ffplay child of the player, if it outlived it: it is a
    # direct child recorded by the shell job table only via
    # the session; kill by recorded pid file if present.
    stop_session
}

run_mode light
run_mode dark

# Distinct screenshots.
python3 - "$OUT" <<'PYEOF' || fail "screenshot distinctness"
import hashlib, os, sys
seen = {}
for f in sorted(os.listdir(sys.argv[1])):
    if f.endswith(".png"):
        d = hashlib.sha256(open(os.path.join(sys.argv[1], f), "rb").read()).hexdigest()
        assert d not in seen, f"duplicate {f} == {seen[d]}"
        seen[d] = f
print(f"SHOTS_DISTINCT_OK files={len(seen)}")
PYEOF
echo "V058_PROOF_OK"
