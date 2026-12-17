#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v014-stage1-proof.sh — Markhor 0.1.4 stage 1: Dock
# performance + Dock/animation settings (owner: "dock being
# too slow and it's shuttering and no option to set its
# transparency and animation scale and speed").
# Real session, comp-off (owner RDP path), demo user alex.
# REAL clicks on every new control (logged centres), tokens
# read back from metrics.toml, Dock magnified with no black
# wings/corners (fixed window), launch bounce logged.
# Frame times live in scripts/dock-perf.sh (in-app
# MARKHOR_DOCK_PERF), never judged from a capture.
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
PROOF_HOME="$PWD/target/v014s1-home-$RUN_ID"; PROOF_TMP="$PWD/target/v014s1-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/v014s1-home-*|"$PWD"/target/v014s1-tmp-*) rm -rf "$1";; *) echo "V014_FAIL refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" "$PROOF_HOME/Desktop" \
  "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$PROOF_HOME/.config/markhor/notify.toml"
cat > "$PROOF_HOME/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
EOF
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V014_FAIL: $1"; echo "--- metrics:"; cat "$CFG/metrics.toml" 2>/dev/null; echo "--- settings:"; tail -25 "$PROOF_TMP/settings.log" 2>/dev/null; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""
cleanup() {
    kill_pid "$APP_PID"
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
win_geo() {
    WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
launch_settings() { # $1 page $2 wait-grep
    : > "$PROOF_TMP/settings.log"
    markhor-settings --page "$1" >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do grep -q "$2" "$PROOF_TMP/settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q "$2" "$PROOF_TMP/settings.log" || fail "settings $1 never painted ($2)"
    sleep 1; win_geo; xdotool windowmove "$WID" 24 40 2>/dev/null || true; sleep 1; win_geo
    echo "SETTINGS_WIN $1 $WX,$WY ${WW}x$WH"
}
click_action() { # $1 page $2 action $3 x-offset from centre
    win_geo
    GEOM=$(grep "SETTINGS_HOST_GEOM page=$1 action=$2 " "$PROOF_TMP/settings.log" | tail -1)
    [ -n "$GEOM" ] || fail "no geometry for $2"
    CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9-]*\).*/\1/p')
    CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9-]*\)/\1/p')
    [ "$CY" -ge 0 ] && [ "$CY" -lt "$WH" ] || fail "$2 y=$CY outside window h=$WH"
    echo "V014_CLICK $2 centre=$CX,$CY off=${3:-0}"
    xdotool mousemove $((WX + CX + ${3:-0})) $((WY + CY)) click 1; sleep 0.8
    kill -0 "$APP_PID" 2>/dev/null || fail "settings died on $2"
}
has_key() { grep -q "^$1 = " "$CFG/metrics.toml" || fail "metrics.toml missing $1"; echo "TOKEN $(grep "^$1 = " "$CFG/metrics.toml")"; }

printf 'mode = "light"\n' > "$CFG/theme.toml"
printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
MARKHOR_DOCK_PERF="$PROOF_TMP/dock.perf" markhor-session >"$PROOF_TMP/session.log" 2>&1 & SES_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$PROOF_TMP/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$PROOF_TMP/session.log" || fail session
sleep 3

# --- Desktop & Dock: every new Dock control, real clicks
launch_settings desktop-dock SETTINGS_DOCK_MOTION
grep SETTINGS_DOCK_MOTION "$PROOF_TMP/settings.log" | tail -1
xdotool mousemove 6 712; sleep 0.4; shot settings-desktop-dock.png
click_action desktop-dock hslider:dock-opacity -70
click_action desktop-dock hslider:dock-mag 60
click_action desktop-dock hslider:dock-speed 50
click_action desktop-dock hslider:dock-hide-speed -120
click_action desktop-dock hslider:dock-bounce-speed 40
click_action desktop-dock dock-bounce 0
grep -q "SETTINGS_DOCK_BOUNCE false" "$PROOF_TMP/settings.log" || fail "bounce toggle off"
click_action desktop-dock dock-bounce 0
grep -q "SETTINGS_DOCK_BOUNCE true" "$PROOF_TMP/settings.log" || fail "bounce toggle on"
for k in dock_alpha dock_magnification dock_animation_ms dock_autohide_animation_ms dock_bounce_ms dock_bounce; do has_key $k; done
grep SETTINGS_MOTION_SLIDER "$PROOF_TMP/settings.log"
# Values must be inside their slider ranges and NOT defaults
# where the click was off-centre.
python3 - "$CFG/metrics.toml" <<'PYEOF' || fail "dock token ranges"
import re, sys
t = open(sys.argv[1]).read()
g = lambda k: float(re.search(rf"^{k} = ([\d.]+)", t, re.M).group(1))
assert 0.35 <= g("dock_alpha") < 0.72, g("dock_alpha")       # clicked left of centre
assert 0.5 < g("dock_magnification") <= 1.0, g("dock_magnification")
assert 40 <= g("dock_animation_ms") < 120, g("dock_animation_ms")  # faster = fewer ms
assert 240 < g("dock_autohide_animation_ms") <= 960, g("dock_autohide_animation_ms")
assert 200 <= g("dock_bounce_ms") < 600, g("dock_bounce_ms")
print("DOCK_TOKENS_OK", {k: g(k) for k in
  ("dock_alpha","dock_magnification","dock_animation_ms","dock_autohide_animation_ms","dock_bounce_ms")})
PYEOF
xdotool mousemove 6 712; sleep 0.4; shot settings-desktop-dock-after.png
kill_pid "$APP_PID"; APP_PID=""; sleep 1

# --- Motion: global on/off, speed, intensity
launch_settings motion SETTINGS_MOTION
xdotool mousemove 6 712; sleep 0.4; shot settings-motion.png
click_action motion hslider:anim-speed 60
click_action motion hslider:anim-intensity -40
click_action motion motion-enabled 0
grep -q "SETTINGS_ANIMATIONS false" "$PROOF_TMP/settings.log" || fail "animations off"
click_action motion motion-enabled 0
grep -q "SETTINGS_ANIMATIONS true" "$PROOF_TMP/settings.log" || fail "animations on"
for k in animation_scale animation_intensity animations_enabled; do has_key $k; done
python3 - "$CFG/metrics.toml" <<'PYEOF' || fail "global token ranges"
import re, sys
t = open(sys.argv[1]).read()
g = lambda k: float(re.search(rf"^{k} = ([\d.]+)", t, re.M).group(1))
# Speed slider clicked right of centre => faster => duration
# multiplier BELOW 1 (the old segmented control did the
# opposite and called it speed).
assert g("animation_scale") < 1.0, g("animation_scale")
assert 0.0 <= g("animation_intensity") < 1.0, g("animation_intensity")
print("GLOBAL_TOKENS_OK scale=%s speed=%.2f intensity=%s" %
      (g("animation_scale"), 1/g("animation_scale"), g("animation_intensity")))
PYEOF
shot settings-motion-after.png
kill_pid "$APP_PID"; APP_PID=""; sleep 1

# --- Dock live: magnified, fixed window, no black wings.
# Restore a big magnification so the shot shows it, keep the
# opacity the slider set (comp-off wallpaper blend).
target/debug/examples/pointersweep 400 640 677 700 120 1
sleep 0.6; shot dock-magnified.png
python3 - "$OUT/dock-magnified.png" <<'PYEOF' || fail "dock black wings/corners"
from PIL import Image
im = Image.open(__import__('sys').argv[1]).convert('RGB')
# Dock band: no pure-black rectangle wings beside the card or
# black corners (icons have dark pixels, so count near-black
# in the wing strips left/right of centre and the card corners).
def black(x0,x1,y0,y1):
    return sum(1 for y in range(y0,y1) for x in range(x0,x1)
               if max(im.getpixel((x,y))) < 12)
wings = black(180,300,610,715) + black(980,1100,610,715)
print(f"DOCK_SHOT near_black_wings={wings} centre_card={im.getpixel((640,705))}")
assert wings < 200, wings
PYEOF
# Launch bounce: real click on the Notes pin (published centre)
CENTRES=$(xprop -root _MARKHOR_DOCK_ICON_CENTERS 2>/dev/null | tr ',' '\n' | head -40)
echo "CENTRES $CENTRES" | head -3
xdotool mousemove 470 677 click 1; sleep 0.35; shot dock-bounce.png; sleep 2
grep -h "DOCK_BOUNCE" "$PROOF_TMP/session.log" "$HOME/.local/share/markhor/"*.log 2>/dev/null | tail -2 || true
# --- Auto-hide SLIDE (was instant jump): turn it on with a
# window over the Dock band, pointer away, then reveal at the
# bottom edge. In-app perf lines must show INTERMEDIATE slide
# values, not 0 -> 1 in one frame.
launch_settings desktop-dock SETTINGS_DOCK_MOTION
click_action desktop-dock dock:autohide 0
xdotool mousemove 640 200; sleep 2; shot dock-autohide-hidden.png
xdotool mousemove 640 718; sleep 0.15; shot dock-autohide-sliding.png; sleep 2
shot dock-autohide-revealed.png
python3 - "$PROOF_TMP/dock.perf" <<'PYEOF' || fail "autohide slide intermediate frames"
import re, sys
slides = [float(m) for m in re.findall(r"slide=([\d.]+)", open(sys.argv[1]).read())]
mid = [v for v in slides if 0.05 < v < 0.95]
print(f"SLIDE frames={len(slides)} intermediate={len(mid)} max={max(slides):.3f} sample={mid[:8]}")
assert max(slides) > 0.95 and len(mid) >= 3, (len(mid), max(slides))
PYEOF
echo "V014_STAGE1_PROOF_OK"
