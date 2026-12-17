#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v014-stage2-proof.sh — Markhor 0.1.4 stage 2: animations
# everywhere again (owner 2026-12-17). Real session, comp-OFF
# (owner XRDP path), demo user alex. Runs at animation_scale
# 2.5 first so mid-animation frames can be photographed, then
# proves speed (scale 1 vs 2.5 durations), intensity (Notice
# Center window position mid-slide) and off (no ANIM lines,
# instant). Every surface logs ANIM_DONE/WM_ANIM with the
# frames actually presented; assertions read those, never a
# capture's opinion of smoothness.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT="${V014_OUT:-docs/screenshots/v0.1.4}"; mkdir -p "$OUT"
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v014s2-home-$RUN_ID"; PROOF_TMP="$PWD/target/v014s2-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/v014s2-home-*|"$PWD"/target/v014s2-tmp-*) rm -rf "$1";; *) echo "V014_FAIL refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" "$PROOF_HOME/Desktop" \
  "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
cat > "$PROOF_HOME/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
minimise_effect = "genie"
EOF
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"; SW=1280; SH=720
LOG="$PROOF_TMP/session.log"
fail() { echo "V014_FAIL: $1"; grep -h "ANIM_DONE\|WM_ANIM" "$LOG" "$PROOF_TMP"/*.log 2>/dev/null | tail -30; echo "--- keep $PROOF_TMP"; V014_KEEP=1; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""; LOCK_PID=""
cleanup() {
    kill_pid "$APP_PID"; kill_pid "$LOCK_PID"
    if [ -n "$SES_PID" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi
    sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V014_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"; else echo "V014_KEEP $PROOF_TMP $PROOF_HOME"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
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
metrics() { printf '%s\n' "$1" > "$CFG/metrics.toml"; sleep 1.2; }
anim() { grep -h "ANIM_DONE kind=$1 \|WM_ANIM kind=$1 " "$LOG" "$PROOF_TMP"/*.log 2>/dev/null | tail -1; }
need() { L=$(anim "$1"); [ -n "$L" ] || fail "no animation log for $1"; echo "ANIM $L"; }

printf 'mode = "light"\n' > "$CFG/theme.toml"
printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
printf 'animation_scale = 2.5\n' > "$CFG/metrics.toml"
markhor-session >"$LOG" 2>&1 & SES_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$LOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$LOG" || fail session
sleep 4
need widgets

# --- Window open (scale+rise) / maximise / Magic Lamp / restore
markhor-notes >"$PROOF_TMP/notes.log" 2>&1 & APP_PID=$!
sleep 0.35; shot anim-window-open-mid.png; sleep 1.5
need open
markhorctl wm zoom >/dev/null; sleep 0.3; shot anim-maximise-mid.png; sleep 1.5
need maximise
shot anim-maximise-done.png
markhorctl wm zoom >/dev/null; sleep 1.2
markhorctl wm minimise >/dev/null; sleep 0.45; shot anim-magic-lamp-mid.png; sleep 1.5
need minimise
NW=$(xdotool search --name "Notes" | head -1); echo "NOTES_WIN $NW"
xdotool windowactivate "$NW" 2>/dev/null || xdotool mousemove 470 677 click 1
sleep 1.5; need restore
# --- Places slide
markhorctl wm space 1 >/dev/null; sleep 0.4; shot anim-workspace-mid.png; sleep 1.5
need workspace
markhorctl wm space 0 >/dev/null; sleep 1.5

# --- Moonlight + results height, Markpad, Mission Deck
markhorctl launcher spotlight >/dev/null; sleep 0.25; shot anim-moonlight-mid.png; sleep 1
need moonlight
xdotool type --delay 30 "no"; sleep 1.2; shot anim-moonlight-results.png
xdotool key Escape; sleep 0.5
markhorctl launcher launchpad >/dev/null; sleep 1.0; shot anim-markpad-mid.png; sleep 1.2
need markpad
markhorctl launcher launchpad >/dev/null; sleep 0.6
markhorctl wm mission-control >/dev/null; sleep 0.4; shot anim-mission-deck-mid.png; sleep 1.5
need mission-deck
markhorctl wm mission-control >/dev/null; sleep 0.6

# --- Control Hub, banner, Notice Center, panel menu
markhor-control gui >"$PROOF_TMP/control.log" 2>&1 &
sleep 0.25; shot anim-control-hub-mid.png; sleep 1.2
need control-hub
xdotool key Escape; sleep 0.5
notify-send -a Markhor "Animation proof" "Banner slides in from the right" || true
sleep 0.35; shot anim-banner-mid.png; sleep 1.2
need banner
markhorctl notify center >/dev/null; sleep 0.35; shot anim-notice-mid.png; sleep 1.2
need notice-center
shot anim-notice-done.png
markhorctl notify center >/dev/null; sleep 1.2
need notice-center-out
xdotool mousemove 24 12 click 1; sleep 0.2; shot anim-menu-mid.png; sleep 1
need menu
xdotool key Escape; sleep 0.5; xdotool mousemove 640 400 click 1; sleep 0.5

# --- Dock tooltip rise + launch bounce still alive
xdotool mousemove 470 677; sleep 1.2; shot anim-tooltip.png
grep -h "ANIM_DONE kind=dock-tooltip" "$LOG" >/dev/null && echo "ANIM $(anim dock-tooltip)" || echo "TOOLTIP_LOG_MISSING"
xdotool mousemove 6 400; sleep 0.4

# --- Settings: page transition + switch knob
kill_pid "$APP_PID"; APP_PID=""; sleep 0.6
markhor-settings --page desktop-dock >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
sleep 3
WID=$(xdotool search --name "System Settings" | head -1)
WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
echo "SETTINGS_WIN $WX,$WY"
# Sidebar: click a different page row (Appearance area).
xdotool mousemove $((WX + 110)) $((WY + 150)) click 1; sleep 0.95
shot anim-settings-page-mid.png; sleep 1.2
need page
# Back to Desktop & Dock via search-free route: relaunch page arg
kill_pid "$APP_PID"; sleep 0.6
markhor-settings --page desktop-dock >"$PROOF_TMP/settings2.log" 2>&1 & APP_PID=$!
sleep 3
WID=$(xdotool search --name "System Settings" | head -1)
WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
GEOM=$(grep "SETTINGS_HOST_GEOM page=desktop-dock action=dock-bounce " "$PROOF_TMP/settings2.log" | tail -1)
[ -n "$GEOM" ] || fail "no dock-bounce geometry"
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9-]*\).*/\1/p'); CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9-]*\)/\1/p')
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 0.25
shot anim-switch-mid.png; sleep 1.2
need switch
kill_pid "$APP_PID"; APP_PID=""; sleep 0.6

# --- Lock entrance + wrong-password shake
markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & LOCK_PID=$!
sleep 0.4; shot anim-lock-mid.png; sleep 1.5
need lock
xdotool type --delay 20 "wrong"; xdotool key Return; sleep 0.3
shot anim-lock-shake.png
i=0; while [ $i -lt 30 ]; do grep -q "kind=lock-shake" "$PROOF_TMP/lock.log" && break; sleep 0.5; i=$((i+1)); done
need lock-shake
kill_pid "$LOCK_PID"; LOCK_PID=""; sleep 0.8

# --- Frame evidence: intermediate frames + durations near tokens
python3 - "$LOG" "$PROOF_TMP" <<'PYEOF' || fail "frame evidence"
import re, sys, glob
text = ""
for f in [sys.argv[1]] + glob.glob(sys.argv[2] + "/*.log"):
    try: text += open(f).read()
    except OSError: pass
rows = {}
for m in re.finditer(r"(?:ANIM_DONE|WM_ANIM) kind=([\w-]+) frames=(\d+) dur_ms=(\d+) measured_ms=(\d+)", text):
    k, fr, dur, meas = m.group(1), *map(int, m.groups()[1:])
    rows.setdefault(k, []).append((fr, dur, meas))
for k in sorted(rows): print(f"FRAMES {k}: {rows[k]}")
want = ["widgets","open","maximise","minimise","workspace","moonlight",
        "markpad","mission-deck","control-hub","banner","notice-center",
        "notice-center-out","menu","page","switch","lock","lock-shake"]
for k in want:
    assert k in rows, k
    fr, dur, meas = rows[k][-1]
    assert fr >= 4, (k, fr)
    assert dur <= meas <= dur + 600, (k, dur, meas)
print("FRAME_EVIDENCE_OK", len(want), "surfaces at scale 2.5")
PYEOF

# --- Speed: scale 1 Moonlight is the 210ms token, not 525
metrics 'animation_scale = 1.0'
markhorctl launcher spotlight >/dev/null; sleep 1
L=$(anim moonlight); echo "SPEED_NORMAL $L"
echo "$L" | grep -q "dur_ms=210" || fail "normal speed duration"
xdotool key Escape; sleep 0.5

# --- Intensity: Notice window mid-slide sits further right at 1.5
notice_x() {
    xwininfo -root -tree | grep -oE "380x[0-9]+\+(-?[0-9]+)\+" | head -1 | sed -E 's/.*\+(-?[0-9]+)\+/\1/'
}
metrics 'animation_scale = 4.0
animation_intensity = 0.1'
markhorctl notify center >/dev/null; sleep 0.45; XLO=$(notice_x); sleep 1.6
markhorctl notify center >/dev/null; sleep 1.6
metrics 'animation_scale = 4.0
animation_intensity = 1.5'
markhorctl notify center >/dev/null; sleep 0.45; XHI=$(notice_x); shot anim-notice-intensity-high.png; sleep 1.6
markhorctl notify center >/dev/null; sleep 1.6
echo "INTENSITY notice mid-slide x low=$XLO high=$XHI (final 900)"
[ -n "$XLO" ] && [ -n "$XHI" ] && [ "$XHI" -gt $((XLO + 60)) ] || fail "intensity travel"

# --- Off: instant, no new animation lines
metrics 'animations_enabled = false'
BEFORE=$(grep -hc "ANIM_DONE\|WM_ANIM" "$LOG" "$PROOF_TMP"/*.log 2>/dev/null | awk '{s+=$1} END {print s}')
markhor-notes >"$PROOF_TMP/notes2.log" 2>&1 & APP_PID=$!
sleep 1.5; markhorctl wm zoom >/dev/null; sleep 0.4
markhorctl launcher spotlight >/dev/null; sleep 0.8; shot anim-off-instant.png
xdotool key Escape; sleep 0.4
AFTER=$(grep -hc "ANIM_DONE\|WM_ANIM" "$LOG" "$PROOF_TMP"/*.log 2>/dev/null | awk '{s+=$1} END {print s}')
echo "OFF anim lines before=$BEFORE after=$AFTER"
[ "$BEFORE" = "$AFTER" ] || fail "animations off still animated"
kill_pid "$APP_PID"; APP_PID=""

# --- Reduce motion: same instant contract
metrics 'reduce_motion = true'
BEFORE=$AFTER
markhorctl launcher launchpad >/dev/null; sleep 0.9
markhorctl launcher launchpad >/dev/null; sleep 0.5
AFTER=$(grep -hc "ANIM_DONE\|WM_ANIM" "$LOG" "$PROOF_TMP"/*.log 2>/dev/null | awk '{s+=$1} END {print s}')
echo "REDUCE anim lines before=$BEFORE after=$AFTER"
[ "$BEFORE" = "$AFTER" ] || fail "reduce motion still animated"

# --- Consecutive frames: Notice slide sampled every 150ms,
# window x must move monotonically toward final, no jumps back
metrics 'animation_scale = 4.0'
markhorctl notify center >/dev/null
SEQ=""
for i in 1 2 3 4 5 6; do sleep 0.15; X=$(notice_x); SEQ="$SEQ $X"; [ $i = 2 ] && shot anim-consec-2.png; [ $i = 4 ] && shot anim-consec-4.png; done
sleep 1.2; shot anim-consec-done.png
echo "CONSECUTIVE notice x:$SEQ -> $(notice_x)"
python3 - $SEQ <<'PYEOF' || fail "consecutive monotonic"
import sys
xs = [int(v) for v in sys.argv[1:] if v]
assert len(xs) >= 5, xs
assert all(b <= a + 2 for a, b in zip(xs, xs[1:])), xs
assert xs[0] > xs[-1] + 80, xs
print("CONSECUTIVE_OK", xs)
PYEOF
markhorctl notify center >/dev/null; sleep 1.4

# --- Compositor-ON: wallpaper crossfade + menu fade path
for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
kill_pid "$SES_PID"; sleep 2
printf 'comp_mode = "on"\n' > "$CFG/wm.toml"
printf 'animation_scale = 2.5\n' > "$CFG/metrics.toml"
markhor-session >"$PROOF_TMP/session-on.log" 2>&1 & SES_PID=$!
sleep 6
cat > "$CFG/wallpapers.toml" <<'EOF'
[default]
source = "image"
file = "markhor-highlands.png"
mode = "fill"
EOF
markhorctl wm reload-wallpaper >/dev/null 2>&1 || true
sleep 1.1; shot anim-wallpaper-mid.png; sleep 1.5
shot anim-wallpaper-done.png
need wallpaper
xdotool mousemove 24 12 click 1; sleep 0.2; shot anim-menu-compon-mid.png; sleep 1
xdotool key Escape; sleep 0.4

# --- No black/white broken frames in mid-animation shots
python3 - "$OUT" <<'PYEOF' || fail "broken mid frames"
import glob, sys
from PIL import Image
for f in sorted(glob.glob(sys.argv[1] + "/anim-*-mid.png")):
    im = Image.open(f).convert("RGB")
    px = list(im.resize((320, 180)).getdata())
    black = sum(1 for p in px if max(p) < 10) / len(px)
    white = sum(1 for p in px if min(p) > 250) / len(px)
    print(f"FRAME {f.split('/')[-1]} near_black={black:.3f} near_white={white:.3f}")
    assert black < 0.25 and white < 0.85, f
print("MID_FRAMES_CLEAN")
PYEOF
echo "V014_STAGE2_PROOF_OK"
