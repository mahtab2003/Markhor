#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v059-proof.sh — v0.0.59 proof: app windows keep the
# changed-block-diff baseline across a pure resize.
#
# Deferred item from v0.0.58: "Files (and other
# frame_present_changed apps) full-present per resize step —
# the v0.0.53 size-change rule; restoring block-diff across a
# resize needs proof the retained overlap is trustworthy on
# every path, not assumed."
#
# Audit: two mechanisms forced the full present, not one.
# (1) Scene::frame_present_changed_finish dropped the
# baseline whenever the size changed (v0.0.53 precaution).
# (2) Every resizable app called invalidate_present() on ANY
# expose, and a resize-growth expose arrives per drag step.
# Fix at the shared layer: the baseline now survives a size
# change (changed_rects diffs the overlap X kept in the same
# window and presents the growth strips); it is dropped when
# the window identity changes (recreated popup reusing a
# Scene) or when pixels were actually lost, reported via
# invalidate_present (show/uncover, unchanged for shell
# popups) or the new Scene::note_expose, which forces a full
# present only when an expose rect touches the previously
# presented area — growth strips alone keep the baseline.
# 18 resizable apps + Settings + Files + Sticky Notes report
# every expose rect through note_expose.
#
# Assertions: measured shrink + grow-back resize drags of a
# real Files window (1920x1080, 1100x700 start, perf-suite
# geometry) comp-on/light and comp-off/dark (the owner's RDP
# path), presented-Mpx ceilings per mode; after the grow, a
# fresh Files window at the same geometry (full first
# present) must match the block-diff capture pixel-for-pixel
# over the client area — the retained overlap is proven,
# not assumed. Root cause found by measurement: app windows
# had the default ForgetGravity bit-gravity, so the server
# discarded contents and exposed the WHOLE window at every
# resize step (and apps only redrew on expose). Fix:
# NorthWestGravity in markhor-x11's window helpers + redraw on
# ConfigureNotify size change in every resizable app (a
# shrink now sends no expose at all).
# Captures docs/screenshots/v0.0.59/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.59
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v059-home-$RUN_ID"
export TMPDIR="$PWD/target/v059-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export MARKHOR_PERF_STATS="$TMPDIR/presents.log"
for i in $(seq -w 0 59); do echo "report $i" > "$HOME/Documents/report-$i.txt"; done
mkdir -p "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
fail() {
    echo "V059_FAIL: $1"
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
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V059_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V059_KEEP tmp=$TMPDIR home=$HOME"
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

measure() { # label ceiling_total ceiling_files — since $TMPDIR/t0
    python3 - "$TMPDIR/presents.log" "$TMPDIR/t0" "$1" "$2" "$3" <<'PYEOF' || fail "resize presented-Mpx ceiling ($1)"
import collections, os, sys
t0 = int(open(sys.argv[2]).read())
label, ceil_total, ceil_files = sys.argv[3], float(sys.argv[4]), float(sys.argv[5])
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
print(f"RESIZE_PRESENTED {label} " + " ".join(f"{k}={v:.2f}" for k, v in agg.most_common())
      + f" total={total:.2f} Mpx")
assert total <= ceil_total, f"total {total:.2f} > {ceil_total} Mpx ceiling"
assert agg.get("markhor-files", 0) <= ceil_files, f"markhor-files {agg.get('markhor-files',0):.2f} > {ceil_files} Mpx"
print("RESIZE_MPX_OK", label)
PYEOF
}

capture() { # out comp
    if [ "$2" = "on" ]; then
        sh scripts/ov-capture.sh "$1" 1920 1080 || fail "capture $1"
    else
        scrot -o "$1" || fail "capture $1"
    fi
}

run_mode() { # mode comp ceiling_total ceiling_files
    mode=$1; comp=$2; ceil_total=$3; ceil_files=$4
    printf 'mode = "%s"\n' "$mode" > "$HOME/.config/markhor/theme.toml"
    printf 'comp_mode = "%s"\n' "$comp" > "$HOME/.config/markhor/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($mode)"
    if [ "$comp" = "on" ]; then
        grep -q "COMPOSITOR_ON" "$TMPDIR/session.log" || fail "compositor not on ($mode)"
    fi
    MARKHOR_FILES_GEOMETRY=300,180,1100,700 markhor-files "$HOME/Documents" \
      >"$TMPDIR/files.log" 2>&1 &
    FILES_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start ($mode)"
    # Move, then the measured shrink + grow-back drags.
    drag 700 166 950 300; sleep 1
    python3 -c "import time; print(int(time.time()*1000))" > "$TMPDIR/t0"
    drag 1648 978 1450 830; sleep 1
    FWID=$(xdotool search --class Markhor-files | head -1)
    [ -n "$FWID" ] || fail "files window not found ($mode)"
    eval "$(xdotool getwindowgeometry --shell "$FWID")"
    # Grow back via the east edge (the shrink drag's zone).
    drag $((X + WIDTH - 2)) $((Y + HEIGHT / 2)) $((X + WIDTH + 198)) $((Y + HEIGHT / 2))
    sleep 1
    measure "$mode-comp$comp" "$ceil_total" "$ceil_files"
    # Block-diff capture; then a FRESH Files window at the
    # same geometry (full first present, no retained overlap)
    # must match it pixel-for-pixel over the client area.
    xdotool mousemove 100 900; sleep 0.5
    capture "$OUT/$mode-resized-files.png" "$comp"
    eval "$(xdotool getwindowgeometry --shell "$FWID")"
    echo "$X $Y $WIDTH $HEIGHT" > "$TMPDIR/geom-$mode"
    [ "$WIDTH" -gt 1000 ] || fail "grow drag did not widen Files ($mode, width $WIDTH)"
    kill_pid "$FILES_PID"; FILES_PID=""; sleep 1
    # Geometry Y is the frame top; client sits 28px below it.
    MARKHOR_FILES_GEOMETRY=$X,$((Y - 28)),$WIDTH,$HEIGHT markhor-files "$HOME/Documents" \
      >"$TMPDIR/files2.log" 2>&1 &
    FILES_PID=$!
    sleep 3
    grep -q "FILES_READY" "$TMPDIR/files2.log" || fail "fresh files did not start ($mode)"
    xdotool mousemove 100 900; sleep 0.5
    capture "$TMPDIR/$mode-fresh.png" "$comp"
    FWID2=$(xdotool search --class Markhor-files | head -1)
    eval "$(xdotool getwindowgeometry --shell "$FWID2")"
    echo "$X $Y $WIDTH $HEIGHT" > "$TMPDIR/geom2-$mode"
    python3 - "$OUT/$mode-resized-files.png" "$TMPDIR/$mode-fresh.png" \
      "$TMPDIR/geom-$mode" "$TMPDIR/geom2-$mode" "$mode" <<'PYEOF' || fail "block-diff vs full-present pixel identity ($mode)"
import sys
from PIL import Image
a = Image.open(sys.argv[1]).convert("RGB")
b = Image.open(sys.argv[2]).convert("RGB")
x, y, w, h = map(int, open(sys.argv[3]).read().split())
x2, y2, w2, h2 = map(int, open(sys.argv[4]).read().split())
assert (w, h) == (w2, h2), f"size mismatch {(w,h)} vs {(w2,h2)}"
# Inset 4px: frame edge/shadow antialiasing is the WM's, the
# client interior is what the block diff must get exact.
ca = a.crop((x + 4, y + 4, x + w - 4, y + h - 4))
cb = b.crop((x2 + 4, y2 + 4, x2 + w - 4, y2 + h - 4))
diff = sum(1 for pa, pb in zip(ca.getdata(), cb.getdata()) if pa != pb)
print(f"PIXEL_IDENTITY {sys.argv[5]} client={w}x{h} diff_px={diff}")
assert diff == 0, f"{diff} client pixels differ from fresh full present"
print("PIXEL_IDENTITY_OK", sys.argv[5])
PYEOF
    kill_pid "$FILES_PID"; FILES_PID=""; sleep 0.5
    stop_session
}

# Ceilings: v0.0.58 measured comp-on shrink-only total
# 21.0-22.0 Mpx (markhor-wm 4.5-5.2, the rest mostly Files full
# presents). This proof measures shrink+grow-back; measured
# on the fixed tree: light/comp-on total 11.5 (Files 4.3),
# dark/comp-off total 3.9 (Files 1.6). Ceilings sit ~40%
# above measured and well under the old shrink-only total.
run_mode light on 16 7
run_mode dark off 6 3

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
echo "V059_PROOF_OK"
