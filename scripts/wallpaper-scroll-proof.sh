#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# wallpaper-scroll-proof.sh — Settings Wallpaper scroll
# (dev fix, 2026-12-18). Root cause measured before the
# fix: the exact-size thumbnail cache re-decoded every
# full-res gallery image on every size change, so the
# 0.1.4 animated open/maximise geometry (many client
# sizes) froze Settings on Wallpaper for 27 s in Xvfb
# with wheel/scrollbar events queued behind the
# ConfigureNotify draws; PageDown was never wired on
# any Settings page. This proves, in a real comp-OFF
# session (owner XRDP path), demo user alex:
#   - Wallpaper entry + animated maximise stay
#     responsive (wheel answered in seconds, not tens)
#   - no gallery file is decoded twice (source cache)
#   - wheel, PageDown/PageUp/Home/End and scrollbar
#     drag all scroll Wallpaper, pixels actually move
#   - Appearance still scrolls
set -e
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build -p markhor-settings 2>/dev/null
[ -x target/debug/markhor-session ] || cargo build 2>/dev/null
[ -x target/debug/examples/ovdump ] || cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT="$PWD/docs/screenshots/dev-fixes"; mkdir -p "$OUT"
SW=1280; SH=800
H="/tmp/markhor-wpscroll-home-$RUN_ID"; T="/tmp/markhor-wpscroll-tmp-$RUN_ID"
safe_rm() { case "$1" in /tmp/markhor-wpscroll-home-*|/tmp/markhor-wpscroll-tmp-*) rm -rf "$1";; *) echo "WPSCROLL_FAIL refusing $1"; exit 1;; esac; }
fail() { echo "WPSCROLL_FAIL: $1"; grep -E "SETTINGS_PAGE|CONTENT_SCROLL|SB_DRAG|WP_DECODE|SETTINGS_VIEWPORT" "$T/log" 2>/dev/null | tail -25; echo "--- keep $T"; KEEP=1; exit 1; }
safe_rm "$H"; safe_rm "$T"
mkdir -p "$H/.config/markhor" "$H/.cache/markhor" "$H/Desktop" "$H/Documents" \
  "$H/Downloads" "$H/Pictures" "$H/Music" "$H/.local/share/applications" "$T/run"
cp assets/applications/*.desktop "$H/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "off"\n' > "$H/.config/markhor/wm.toml"
export HOME="$H" XDG_RUNTIME_DIR="$T/run" T_PID="$T/app.pid" SDL_AUDIODRIVER=dummy
chmod 700 "$T/run"
APP=""; SES=""
cleanup() {
    [ -f "$T/app.pid" ] && kill "$(cat "$T/app.pid")" 2>/dev/null || true
    [ -n "$APP" ] && kill "$APP" 2>/dev/null || true
    if [ -n "$SES" ]; then for c in $(pgrep -P "$SES" 2>/dev/null || true); do kill "$c" 2>/dev/null || true; done; kill "$SES" 2>/dev/null || true; fi
    sleep 1; kill "${_XV:-}" 2>/dev/null || true; kill "${DBUS_PID:-}" 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${KEEP:-}" ]; then safe_rm "$H"; safe_rm "$T"; else echo "WPSCROLL_KEEP $T"; fi
    true
}
trap cleanup EXIT
Xvfb $DISP -screen 0 ${SW}x${SH}x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
markhor-session >"$T/session.log" 2>&1 & SES=$!
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$T/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$T/session.log" || fail session
sleep 4
python3 -u -c "
import os,subprocess,time
p=subprocess.Popen(['$PWD/target/debug/markhor-settings','--page','appearance'],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
open(os.environ['T_PID'],'w').write(str(p.pid)); t0=time.time()
for l in p.stdout: print(f'{time.time()-t0:8.3f} '+l,end='',flush=True)
" >"$T/log" & APP=$!
sleep 4
WID=$(xdotool search --name "System Settings" | head -1); [ -n "$WID" ] || fail "no settings window"
win() { WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}'); WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}'); }
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$T/root.rgb" target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "from PIL import Image; d=open('$T/root.rgb','rb').read(); Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    echo "SHOT $1"
}
# wait_for <pattern> <seconds> <label>: pattern must appear
# in lines added after the current log length.
MARK=0
mark() { MARK=$(wc -l < "$T/log"); }
wait_for() {
    n=0; lim=$(( $2 * 4 ))
    while [ $n -lt $lim ]; do
        if tail -n +$((MARK+1)) "$T/log" | grep -q "$1"; then return 0; fi
        sleep 0.25; n=$((n+1))
    done
    fail "timeout waiting for $3 ($1)"
}
last_scroll() { grep "SETTINGS_CONTENT_SCROLL" "$T/log" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'; }
now() { python3 -c 'import time; print(f"{time.time():.2f}")'; }
win; echo "SETTINGS_WIN $WX,$WY"

# --- enter Wallpaper (sidebar, the user path)
mark; T0=$(now)
xdotool mousemove $((WX+110)) $((WY+187)) click 1
wait_for "SETTINGS_WALLPAPER_PAGE" 10 "wallpaper first paint"
sleep 1.5; shot wallpaper-scroll-top.png
echo "WPSCROLL_ENTRY_OK elapsed=$(python3 -c "print(f'{$(now)-$T0:.1f}')")s"

# --- animated maximise: the 27 s freeze. Wheel 1 s in
# must be answered within 6 s.
mark; T0=$(now)
markhorctl wm zoom >/dev/null 2>&1 || true
sleep 1
xdotool mousemove 700 400 click 5
wait_for "SETTINGS_CONTENT_SCROLL" 6 "wheel after animated maximise"
echo "WPSCROLL_MAXIMISE_OK wheel_answered_after=$(python3 -c "print(f'{$(now)-$T0:.1f}')")s offset=$(last_scroll)"
sleep 1; win; echo "MAXIMISED_WIN $WX,$WY"

# --- Home, then wheel x3
xdotool key Home; sleep 1
[ "$(last_scroll)" = "0" ] || fail "Home did not go to top: $(last_scroll)"
shot wallpaper-scroll-maximised-top.png
mark
for i in 1 2 3; do xdotool mousemove 700 400 click 5; sleep 0.4; done
wait_for "SETTINGS_CONTENT_SCROLL" 5 "wheel"
sleep 1; OFF1=$(last_scroll)
[ "$OFF1" -gt 0 ] || fail "wheel offset $OFF1"
shot wallpaper-scroll-wheel.png
echo "WPSCROLL_WHEEL_OK offset=$OFF1"

# --- PageDown / PageUp
mark; xdotool key Next
wait_for "via=key" 5 "PageDown"
sleep 0.8; OFF2=$(last_scroll)
[ "$OFF2" -gt "$OFF1" ] || fail "PageDown $OFF1 -> $OFF2"
shot wallpaper-scroll-pagedown.png
echo "WPSCROLL_PAGEDOWN_OK $OFF1 -> $OFF2"
mark; xdotool key Prior
wait_for "via=key" 5 "PageUp"
sleep 0.8; OFF3=$(last_scroll)
[ "$OFF3" -lt "$OFF2" ] || fail "PageUp $OFF2 -> $OFF3"
echo "WPSCROLL_PAGEUP_OK $OFF2 -> $OFF3"

# --- scrollbar drag (geometry from the paint log)
eval $(grep SETTINGS_VIEWPORT "$T/log" | tail -1 | sed -n 's/.*sb_track_x=\([0-9]*\) sb_track_y=\([0-9]*\) sb_track_h=\([0-9]*\) sb_thumb_y=\([0-9]*\) sb_thumb_h=\([0-9]*\).*/TX=\1 TY=\2 TH=\3 HY=\4 HH=\5/p')
echo "SB track_x=$TX thumb_y=$HY thumb_h=$HH"
[ "$TX" -gt 0 ] || fail "no content scrollbar"
win; mark
xdotool mousemove $((WX+TX+3)) $((WY+HY+20)) mousedown 1; sleep 0.4
for i in 1 2 3 4 5 6; do xdotool mousemove $((WX+TX+3)) $((WY+HY+20+i*25)); sleep 0.15; done
xdotool mouseup 1
wait_for "SETTINGS_CONTENT_SB_DRAG_END" 6 "scrollbar drag"
sleep 0.8
OFF4=$(grep "SETTINGS_CONTENT_SB_DRAG_END" "$T/log" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p')
[ "$OFF4" -gt "$OFF3" ] || fail "drag $OFF3 -> $OFF4"
shot wallpaper-scroll-scrollbar.png
echo "WPSCROLL_SCROLLBAR_OK $OFF3 -> $OFF4"

# --- End reaches the gallery bottom
mark; xdotool key End
wait_for "via=key" 5 "End"
sleep 1
MAX=$(grep "SETTINGS_CONTENT_SCROLL" "$T/log" | tail -1 | sed -n 's/.*max=\([0-9]*\).*/\1/p')
[ "$(last_scroll)" = "$MAX" ] && [ "$MAX" -gt 0 ] || fail "End offset=$(last_scroll) max=$MAX"
shot wallpaper-scroll-bottom.png
echo "WPSCROLL_END_OK offset=$MAX"

# --- no file decoded twice, however many sizes we visited
DUPS=$(grep "SETTINGS_WP_DECODE" "$T/log" | sed -n 's/.*path=\([^ ]*\).*/\1/p' | sort | uniq -d)
[ -z "$DUPS" ] || fail "decoded twice: $DUPS"
echo "WPSCROLL_DECODE_ONCE_OK files=$(grep -c SETTINGS_WP_DECODE "$T/log")"

# --- pixels actually moved (top vs wheel vs bottom)
python3 - "$OUT" <<'PYEOF' || fail "pixels did not move"
import sys
from PIL import Image, ImageChops
out = sys.argv[1]
def card(name):
    return Image.open(f"{out}/{name}").convert("RGB").crop((380, 80, 1150, 700))
top, wheel, bottom = card("wallpaper-scroll-maximised-top.png"), card("wallpaper-scroll-wheel.png"), card("wallpaper-scroll-bottom.png")
for a, b, label in [(top, wheel, "top/wheel"), (wheel, bottom, "wheel/bottom")]:
    d = ImageChops.difference(a, b)
    changed = sum(1 for px in d.getdata() if max(px) > 12)
    print(f"WPSCROLL_PIXELS {label} changed={changed}")
    assert changed > 20000, label
PYEOF

# --- other pages still scroll (Appearance)
win; mark
xdotool mousemove $((WX+110)) $((WY+123)) click 1
wait_for "SETTINGS_PAGE appearance" 6 "appearance page"
sleep 1.5; mark
xdotool mousemove 700 400 click 5
wait_for "SETTINGS_CONTENT_SCROLL" 5 "appearance wheel"
sleep 0.8
echo "WPSCROLL_APPEARANCE_OK offset=$(last_scroll) (0 is fine if it fits maximised)"
shot wallpaper-scroll-appearance.png
echo "WPSCROLL_PROOF_OK"
