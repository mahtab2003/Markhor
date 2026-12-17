#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# dock-perf.sh — v0.1.4 in-app Dock frame-time measurement.
# Real markhor-wm + markhor-dock in Xvfb 1280x720, magnification
# ON, 10 pinned apps + separator + Trash. MARKHOR_DOCK_PERF logs
# every Dock draw (monotonic t, draw duration, nodes painted,
# presented px); pointersweep drives evenly paced 120 Hz motion
# (2 s across the Dock and back). Burst 1 is warm-up (icon
# caches); later bursts are the measurement. This separates
# product jank from capture artefacts: a 24 fps recording of a
# 60 fps interface manufactures steppy motion on its own.
# Usage: dock-perf.sh LABEL COMP(off|on) [PROFILE=debug] [OUTDIR]
set -e
cd "$(dirname "$0")/.."
LABEL="${1:-run}"; COMP="${2:-off}"; PROFILE="${3:-debug}"
OUT="${4:-$PWD/target/dock-perf}"; mkdir -p "$OUT"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
if [ "$PROFILE" = release ]; then
  cargo build --release -p markhor-dock -p markhor-wm 2>/dev/null
  BIN="$PWD/target/release"
else
  cargo build -p markhor-dock -p markhor-wm 2>/dev/null
  BIN="$PWD/target/debug"
fi
cargo build -p markhor-x11 --example pointersweep 2>/dev/null
. scripts/proof-common.sh
RUN="$PWD/target/dock-perf-run-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/dock-perf-run-*) rm -rf "$1" ;; *) echo "refusing $1"; exit 1;; esac; }
safe_rm "$RUN"
mkdir -p "$RUN/home/.config/markhor" "$RUN/home/.local/share/applications" "$RUN/run"
cp assets/applications/*.desktop "$RUN/home/.local/share/applications/" 2>/dev/null || true
cat > "$RUN/home/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
EOF
printf 'comp_mode = "%s"\n' "$COMP" > "$RUN/home/.config/markhor/wm.toml"
export HOME="$RUN/home" XDG_RUNTIME_DIR="$RUN/run"; chmod 700 "$XDG_RUNTIME_DIR"
export PATH="$BIN:$PATH"
Xvfb "$DISP" -screen 0 1280x720x24 >/dev/null 2>&1 & XV=$!
PIDS=""
cleanup() { for p in $PIDS; do kill "$p" 2>/dev/null || true; done; kill "$XV" 2>/dev/null || true; }
trap cleanup EXIT
sleep 1; export DISPLAY="$DISP"
echo "PERF_ENV label=$LABEL comp=$COMP profile=$PROFILE load=$(cut -d' ' -f1-3 /proc/loadavg) cpus=$(nproc)"
"$BIN/markhor-wm" >"$RUN/wm.log" 2>&1 & PIDS="$PIDS $!"
sleep 2
MARKHOR_DOCK_PERF="$OUT/$LABEL-$COMP-$PROFILE.perf" "$BIN/markhor-dock" >"$RUN/dock.log" 2>&1 &
DOCK=$!; PIDS="$PIDS $DOCK"
: > "$OUT/$LABEL-$COMP-$PROFILE.perf"
i=0; while ! grep -q DOCK_READY "$RUN/dock.log" 2>/dev/null && [ $i -lt 60 ]; do sleep 0.5; i=$((i+1)); done
grep -q DOCK_READY "$RUN/dock.log" || { echo "DOCK_PERF_FAIL no dock"; cat "$RUN/dock.log"; exit 1; }
SWEEP="$PWD/target/debug/examples/pointersweep"
# Card centre y=677 (720 - 6 margin - 74/2); bar spans ~313..966
# resting, wider magnified. Sweep inside it, 120 Hz, 2 s/pass.
"$SWEEP" 360 920 677 1500 120 2          # warm-up burst
sleep 1
"$SWEEP" 360 920 677 2000 120 4          # measured: 8 s of motion
sleep 1
"$SWEEP" 640 640 300 10 120 1            # park pointer away (leave/settle)
sleep 1
# Idle CPU: utime+stime jiffies over 3 s settled.
T0=$(awk '{print $14+$15}' "/proc/$DOCK/stat"); sleep 3
T1=$(awk '{print $14+$15}' "/proc/$DOCK/stat")
echo "PERF_IDLE dock_jiffies_3s=$((T1-T0)) hz=$(getconf CLK_TCK) load=$(cut -d' ' -f1-3 /proc/loadavg)"
cp "$RUN/dock.log" "$OUT/$LABEL-$COMP-$PROFILE.dock.log" 2>/dev/null || true
python3 - "$OUT/$LABEL-$COMP-$PROFILE.perf" "$LABEL $COMP $PROFILE" <<'PYEOF'
import sys, statistics as st
path, label = sys.argv[1], sys.argv[2]
frames = []
for line in open(path):
    d = dict(kv.split('=', 1) for kv in line.split()[1:] if '=' in kv)
    frames.append({k: (v if '/' in v else float(v) if '.' in v else int(v)) for k, v in d.items()})
q = lambda v, p: sorted(v)[min(len(v)-1, int(len(v)*p))] if v else 0
# Motion period: first draw that saw motion to the last draw
# whose motion counter still moved (expose tails after the
# pointer stops are reported separately — they are backlog).
mov = [f for f in frames if f['motion'] > 0]
if not mov: print(f"PERF {label}: NO MOTION FRAMES"); sys.exit(1)
last_move = max(i for i in range(1, len(frames)) if frames[i]['motion'] > frames[i-1]['motion'])
b = [f for f in frames[:last_move+1] if f['motion'] > 0]
tail = frames[last_move+1:]
span = (b[-1]['t_us'] - b[0]['t_us']) / 1e6
iv = [(b[j+1]['t_us'] - b[j]['t_us']) / 1000 for j in range(len(b)-1)]
dr = [f['draw_us'] / 1000 for f in b]
# Event age growth: (dock clock - X motion timestamp) minus its
# first value. Rising = the Dock is drawing ever-older pointer
# positions (queue backlog), the visible "slow / laggy" Dock.
ages = [f['t_us']/1000 - f['motion_xtime'] for f in b if f['motion_xtime']]
age0 = ages[0]; ages = [a - age0 for a in ages]
px = sum(f['presented_px'] for f in b)
active = sum(v for v in iv if v < 200) / 1000
print(f"PERF {label}: {len(b)} draws, active {active:.2f}s = {len(b)/active:.1f} fps (span {span:.2f}s incl. inter-sweep sleep); "
      f"motion events {b[-1]['motion']} exposes {b[-1]['expose']} "
      f"({b[-1]['expose']/max(1,b[-1]['motion']):.1f} exposes/motion)")
print(f"  frame interval ms med {st.median(iv):.2f} p90 {q(iv,.9):.2f} p99 {q(iv,.99):.2f} max {max(iv):.1f} "
      f">16.7 {sum(1 for v in iv if v>16.7)}/{len(iv)} >33.4 {sum(1 for v in iv if v>33.4)}")
print(f"  draw ms med {st.median(dr):.2f} p90 {q(dr,.9):.2f} p99 {q(dr,.99):.2f} max {max(dr):.1f}; "
      f"painted nodes med {st.median([int(str(f['painted']).split('/')[0]) for f in b]):.0f}")
print(f"  presented {px/1e6:.1f} Mpx total = {px*4/1e6/span:.1f} MB/s PutImage, med {st.median([f['presented_px'] for f in b]):.0f} px/frame")
print(f"  pointer-event age growth ms med {st.median(ages):.0f} p90 {q(ages,.9):.0f} max {max(ages):.0f}")
print(f"  after pointer stopped: {len(tail)} extra draws over "
      f"{((tail[-1]['t_us']-b[-1]['t_us'])/1000 if tail else 0):.0f} ms (backlog/settle)")
PYEOF
safe_rm "$RUN"
