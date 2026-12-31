#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# default-wallpaper-proof.sh — a profile with NOTHING stored
# (no theme.toml, no wallpapers.toml) starts on Markhor's own
# Highlands wallpaper, Light and Dark alike, and the lock
# screen follows it. Owner order 2026-12-18: "desktop shall
# use one of our own wallpapers as default in release and on
# os". Stored-choice precedence is unit-tested in
# markhor-theme (stored_wallpaper_choices_beat_the_new_default);
# this proves the real session pixels + WM log.
# Demo identity only (proof-common forces alex/markhor-demo).
# No typed-password shots. Guarded explicit temp dirs only.
set -e
cd "$(dirname "$0")/.."
. scripts/proof-common.sh
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT="$PWD/docs/screenshots/dev-default-wallpaper"
mkdir -p "$OUT"
SW=1280; SH=800
PROOF_HOME="/tmp/markhor-defwp-home-$RUN_ID"
PROOF_TMP="/tmp/markhor-defwp-tmp-$RUN_ID"
safe_rm() {
    case "$1" in
        /tmp/markhor-defwp-home-*|/tmp/markhor-defwp-tmp-*) rm -rf "$1" ;;
        *) echo "DEFWP_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
fail() { echo "DEFWP_FAIL: $1"; tail -8 "$PROOF_TMP/session.log" 2>/dev/null || true; exit 1; }
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
# Fresh: config dir exists (the session expects it) but no
# theme.toml / wallpapers.toml / wm.toml is seeded.
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.local/share/applications" \
  "$PROOF_HOME/Desktop" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
export HOME="$PROOF_HOME"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"
cleanup() {
    for p in markhor-lock markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    [ -n "${_XV:-}" ] && kill "$_XV" 2>/dev/null || true
    [ -n "${DBUS_PID:-}" ] && kill "$DBUS_PID" 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${DEFWP_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"; fi
    true
}
trap cleanup EXIT
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb $DISP -screen 0 ${SW}x${SH}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
markhor-session >"$PROOF_TMP/session.log" 2>&1 &
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$PROOF_TMP/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$PROOF_TMP/session.log" || fail "session did not start"
sleep 4
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    echo "SHOT $1"
}
last_wp() { grep "WALLPAPER_OK" "$PROOF_TMP/session.log" | tail -1; }
# Pixels, not just the log: a clear desktop region must match
# Highlands laid out Fill at this size, and be far from the
# old Aurora Light default in the same region.
pixels() { # $1 png
    python3 - "$OUT/$1" <<'PYEOF' || fail "pixels $1 are not Highlands"
import sys
from PIL import Image
W, H = 1280, 800
def fill(path):
    im = Image.open(path).convert("RGB")
    s = max(W / im.width, H / im.height)
    im = im.resize((round(im.width * s), round(im.height * s)))
    x, y = (im.width - W) // 2, (im.height - H) // 2
    return im.crop((x, y, x + W, y + H))
shot = Image.open(sys.argv[1]).convert("RGB")
box = (60, 600, 340, 730)   # clear of menu bar, widgets, Dock
def mean(im):
    px = list(im.crop(box).getdata())
    return tuple(sum(c[i] for c in px) / len(px) for i in range(3))
def dist(a, b): return sum(abs(x - y) for x, y in zip(a, b))
got = mean(shot)
high = mean(fill("assets/wallpapers/markhor-highlands.png"))
aur = mean(fill("assets/wallpapers/aurora-light.png"))
print(f"DEFWP_PIXELS got={tuple(round(c) for c in got)} highlands={tuple(round(c) for c in high)} aurora-light={tuple(round(c) for c in aur)}")
assert dist(got, high) < 24, f"region is not Highlands (dist {dist(got, high):.0f})"
assert dist(got, aur) > 80, "region still looks like Aurora Light"
PYEOF
}

# --- fresh Light (the fresh-profile mode) ---
[ ! -e "$PROOF_HOME/.config/markhor/wallpapers.toml" ] || fail "wallpapers.toml was seeded"
last_wp | grep -q "image:markhor-highlands.png" || fail "fresh Light wallpaper: $(last_wp)"
shot desktop-fresh-light.png
pixels desktop-fresh-light.png
echo "DEFWP_FRESH_LIGHT_OK $(last_wp)"

# --- Dark: single wallpaper, no pair swap ---
markhorctl theme set-mode dark >/dev/null
sleep 4
last_wp | grep -q "image:markhor-highlands.png" || fail "Dark swapped the default away: $(last_wp)"
shot desktop-fresh-dark.png
pixels desktop-fresh-dark.png
echo "DEFWP_FRESH_DARK_OK $(last_wp)"

# --- back to Light, lock screen follows the same spec ---
markhorctl theme set-mode light >/dev/null
sleep 3
: > "$PROOF_TMP/lock.log"
markhor-lock >"$PROOF_TMP/lock.log" 2>&1 &
LOCK_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q "LOCK_READY user=alex" "$PROOF_TMP/lock.log" || { cat "$PROOF_TMP/lock.log"; fail "lock not ready as demo user"; }
sleep 2
shot lock-fresh-light.png
# The lock backdrop is the wallpaper frost-blurred, so check
# the dusk family, not exact pixels: dark indigo, never the
# pale Aurora blue.
python3 - "$OUT/lock-fresh-light.png" <<'PYEOF' || fail "lock backdrop is not the dusk wallpaper"
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
px = list(im.crop((60, 600, 340, 730)).getdata())
m = tuple(sum(c[i] for c in px) / len(px) for i in range(3))
print(f"DEFWP_LOCK_PIXELS mean={tuple(round(c) for c in m)}")
assert max(m) < 120 and m[2] >= m[0], f"lock backdrop not dusk indigo: {m}"
PYEOF
kill "$LOCK_PID" 2>/dev/null || true
echo "DEFWP_LOCK_OK"
# --- an explicit choice still wins live, pair and all ---
printf '[default]\nsource = "image"\nfile = "aurora-light.png"\nmode = "fill"\n' > "$PROOF_HOME/.config/markhor/wallpapers.toml"
sleep 4
last_wp | grep -q "image:aurora-light.png" || fail "chosen Aurora Light not rendered: $(last_wp)"
markhorctl theme set-mode dark >/dev/null
sleep 4
last_wp | grep -q "image:aurora-dark.png" || fail "Aurora pair did not swap in Dark: $(last_wp)"
echo "DEFWP_EXPLICIT_CHOICE_OK $(last_wp)"
echo "DEFAULT_WALLPAPER_PROOF_OK"
