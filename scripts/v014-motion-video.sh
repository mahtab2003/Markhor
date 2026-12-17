#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v014-motion-video.sh — 0.1.4 motion proof clip, captured
# properly: 60 fps x11grab, 1280x720, compositor OFF (the
# owner XRDP path), release binaries, default animation
# tokens (scale 1.0), evenly paced 120 Hz synthetic pointer
# (pointersweep), x264 crf 18, NO speedup. The earlier
# 24 fps capture manufactured steppy motion on top of the
# real Dock defect; this one does not.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$PWD/target/release:$PATH"
OUT="${V014_VIDEO:-$PWD/target/markhor-014-motion-720p.mp4}"
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v014v-home-$RUN_ID"; PROOF_TMP="$PWD/target/v014v-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/v014v-home-*|"$PWD"/target/v014v-tmp-*) rm -rf "$1";; *) echo "refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/Desktop" "$PROOF_HOME/Documents" \
  "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
cat > "$PROOF_HOME/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
minimise_effect = "genie"
EOF
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"; SES_PID=""; FF_PID=""; APP_PID=""; LOCK_PID=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
  kill_pid "$LOCK_PID"; kill_pid "$APP_PID"
  if [ -n "$SES_PID" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi
  sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" 2>/dev/null || true
  safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
printf 'mode = "light"\n' > "$CFG/theme.toml"
printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
markhor-session >"$PROOF_TMP/session.log" 2>&1 & SES_PID=$!
sleep 7
xdotool mousemove 640 320; sleep 0.5
echo "LOAD_BEFORE $(cut -d' ' -f1-3 /proc/loadavg)"
ffmpeg -y -loglevel info -f x11grab -framerate 60 -video_size 1280x720 -draw_mouse 1 \
  -i "$DISP" -c:v libx264 -preset veryfast -crf 18 -pix_fmt yuv420p -r 60 "$OUT" \
  >"$PROOF_TMP/ffmpeg.log" 2>&1 & FF_PID=$!
sleep 1.5
mark() { echo "TOUR $1 $(date +%s.%N)"; }
# Dock magnification: evenly paced sweeps, then settle
mark dock-sweep
target/debug/examples/pointersweep 360 920 677 2600 120 4
target/debug/examples/pointersweep 640 640 320 10 120 1; sleep 1
# Window open / maximise / minimise / restore
mark window
markhor-notes >"$PROOF_TMP/notes.log" 2>&1 & APP_PID=$!
sleep 2
markhorctl wm zoom >/dev/null; sleep 1.4
markhorctl wm zoom >/dev/null; sleep 1.4
markhorctl wm minimise >/dev/null; sleep 1.6
NW=$(xdotool search --name "Notes" | head -1)
xdotool windowactivate "$NW" 2>/dev/null || true; sleep 1.6
# Places (workspace) slide there and back
mark workspace
markhorctl wm space 1 >/dev/null; sleep 1.4
markhorctl wm space 0 >/dev/null; sleep 1.4
# Moonlight + results
mark moonlight
markhorctl launcher spotlight >/dev/null; sleep 1
xdotool type --delay 60 "no"; sleep 1.4
xdotool key Escape; sleep 0.8
# Markpad
mark markpad
markhorctl launcher launchpad >/dev/null; sleep 2
markhorctl launcher launchpad >/dev/null; sleep 1
# Mission Deck
mark mission-deck
markhorctl wm mission-control >/dev/null; sleep 2
markhorctl wm mission-control >/dev/null; sleep 1
# Panel menu
mark menu
xdotool mousemove 24 12 click 1; sleep 1.4
xdotool key Escape; sleep 0.8
# Banner + Notice Center in/out
mark notice
notify-send -a Markhor "Motion proof" "Banner slides in from the right" || true
sleep 1.6
markhorctl notify center >/dev/null; sleep 1.8
markhorctl notify center >/dev/null; sleep 1.2
# Lock entrance + shake
mark lock
markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & LOCK_PID=$!
sleep 1.8
xdotool type --delay 50 "wrong"; xdotool key Return; sleep 2
kill_pid "$LOCK_PID"; LOCK_PID=""; sleep 1.2
# Final Dock sweep to close
mark dock-final
target/debug/examples/pointersweep 360 920 677 2600 120 2
target/debug/examples/pointersweep 640 640 320 10 120 1; sleep 1
kill -INT "$FF_PID"; wait "$FF_PID" 2>/dev/null || true
grep -E "frame=|drop|dup" "$PROOF_TMP/ffmpeg.log" | tail -3
cp "$PROOF_TMP/session.log" "$PWD/target/v014-video-session.log" 2>/dev/null || true
cp "$PROOF_TMP/ffmpeg.log" "$PWD/target/v014-video-ffmpeg.log" 2>/dev/null || true
echo "LOAD_AFTER $(cut -d' ' -f1-3 /proc/loadavg)"
echo "V014_VIDEO_OK $OUT"
