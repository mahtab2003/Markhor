#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# calendar-icon-proof.sh — live Calendar icon (owner 2026-12-18:
# the Dock showed WhiteSur's baked "26" on the 18th).
#   1. IconCache strips at 96/60/48/34 px, today and a forced
#      date (MARKHOR_CALENDAR_ICON_DATE, the documented proof
#      hook in markhor-render — the system clock never moves).
#   2. A real comp-OFF session (demo identity via proof-common):
#      Dock, Markpad and Moonlight search today, then the same
#      session restarted on the forced date. The Dock band must
#      measurably change and nothing else in it may: the changed
#      pixels must sit inside one icon slot.
# The panel clock keeps real time in the forced shots — that is
# the hook doing exactly its job, not a mismatch to chase.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
# Only what the session launches: a whole-workspace debug build
# is tens of GB of binaries and has hit the workspace quota.
[ -n "${CALICON_SKIP_BUILD:-}" ] || {
  cargo build -p markhor-session -p markhor-theme -p markhor-wm -p markhor-panel \
    -p markhor-dock -p markhor-notify -p markhor-portal -p markhor-launcher \
    -p markhor-widgets -p markhorctl 2>/dev/null
  cargo build -p markhor-render --example calendar_icon_strip 2>/dev/null
  cargo build -p markhor-x11 --example ovdump 2>/dev/null
}
export PATH="$PWD/target/debug:$PATH"
OUT="${CALICON_OUT:-docs/screenshots/dev-fixes}"; mkdir -p "$OUT"
FORCED="2027-03-31"   # Wednesday the 31st: widest weekday, two digits
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/calicon-home-$RUN_ID"; PROOF_TMP="$PWD/target/calicon-tmp-$RUN_ID"
safe_rm() { case "$1" in "$PWD"/target/calicon-home-*|"$PWD"/target/calicon-tmp-*) rm -rf "$1";; *) echo "CALICON_FAIL refusing $1"; exit 1;; esac; }
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/Desktop" "$PROOF_HOME/Documents" \
  "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
cat > "$PROOF_HOME/.config/markhor/dock.toml" <<'EOF'
pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]
magnification = true
show_recents = false
EOF
printf 'mode = "light"\n' > "$PROOF_HOME/.config/markhor/theme.toml"
printf 'comp_mode = "off"\n' > "$PROOF_HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
SW=1280; SH=720; SES_PID=""
fail() { echo "CALICON_FAIL: $1"; CALICON_KEEP=1; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
  if [ -n "$SES_PID" ]; then
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 2
  fi
}
cleanup() { stop_session; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" 2>/dev/null || true
  if [ -z "${CALICON_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"; else echo "CALICON_KEEP $PROOF_TMP $PROOF_HOME"; fi; }
trap cleanup EXIT

# --- 1. strips (no X needed; real IconCache, real neighbours) ---
TODAY=$(date +%F)
target/debug/examples/calendar_icon_strip "$OUT/calendar-icon-strip-today.png"
MARKHOR_CALENDAR_ICON_DATE=$FORCED target/debug/examples/calendar_icon_strip "$OUT/calendar-icon-strip-$FORCED.png"
echo "CALICON_TODAY $TODAY FORCED $FORCED"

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
ipc() {
    python3 - "$XDG_RUNTIME_DIR" "$1" "$2" <<'PYEOF'
import socket, struct, sys
rt, comp, payload = sys.argv[1], sys.argv[2], sys.argv[3]
s = socket.socket(socket.AF_UNIX)
s.connect(f"{rt}/markhor/{comp}.sock")
data = payload.encode()
s.sendall(struct.pack("<I", len(data)) + data)
hdr = s.recv(4)
n = struct.unpack("<I", hdr)[0]
body = b""
while len(body) < n:
    body += s.recv(n - len(body))
print(body.decode())
PYEOF
}
start_session() { # logname
  markhor-session >"$PROOF_TMP/$1.log" 2>&1 & SES_PID=$!
  sleep 7
  xdotool mousemove 640 300; sleep 0.8
}

# --- 2. today: Dock, Markpad, Moonlight search ---
unset MARKHOR_CALENDAR_ICON_DATE
start_session session-today
shot dock-calendar-today.png
# Cold home: first Markpad open rasterises every app icon.
ipc launcher '{"cmd":"launchpad"}' >/dev/null; sleep 9
shot markpad-calendar-today.png
xdotool key Escape; sleep 1
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1.5
xdotool type --delay 60 Calendar; sleep 1.5
shot search-calendar-today.png
xdotool key Escape; sleep 0.6
stop_session

# --- 3. forced date, same session shape ---
export MARKHOR_CALENDAR_ICON_DATE=$FORCED
start_session session-forced
shot "dock-calendar-$FORCED.png"
stop_session
unset MARKHOR_CALENDAR_ICON_DATE

# --- 4. the Dock changed, inside one icon slot only ---
python3 - "$OUT" "$FORCED" <<'PYEOF' || fail "dock band diff"
import sys
from PIL import Image
out, forced = sys.argv[1], sys.argv[2]
a = Image.open(f"{out}/dock-calendar-today.png").convert("RGB")
b = Image.open(f"{out}/dock-calendar-{forced}.png").convert("RGB")
# Dock band only (the panel clock legitimately keeps real time).
box = (120, 590, 1160, 720)
ca, cb = a.crop(box), b.crop(box)
for name, im in (("today", ca), (forced, cb)):
    im.resize((im.width * 2, im.height * 2), Image.LANCZOS).save(
        f"{out}/dock-calendar-{name}-crop2x.png")
pa, pb = ca.load(), cb.load()
changed = [(x, y) for y in range(ca.height) for x in range(ca.width)
           if max(abs(pa[x, y][i] - pb[x, y][i]) for i in range(3)) > 24]
assert changed, "Dock identical across dates: icon is not live"
xs = [c[0] for c in changed]; ys = [c[1] for c in changed]
w, h = max(xs) - min(xs) + 1, max(ys) - min(ys) + 1
print(f"CALICON_DOCK_DIFF changed_px={len(changed)} bbox={w}x{h} at x={min(xs)+box[0]} y={min(ys)+box[1]}")
# One icon slot (~48 px + shadow), not a repaint of the bar.
assert w <= 72 and h <= 72, f"changed area {w}x{h} is not one icon"
assert len(changed) > 150, f"only {len(changed)} px changed"
# Red weekday ink inside the changed slot, both dates.
for name, im in (("today", ca), (forced, cb)):
    slot = im.crop((min(xs), min(ys), max(xs) + 1, max(ys) + 1))
    red = sum(1 for r, g, bl in slot.getdata() if r > 160 and r - g > 70 and r - bl > 70)
    print(f"CALICON_RED {name} red_px={red}")
    assert red > 10, f"no red weekday in {name}"
print("CALICON_DOCK_LIVE_OK")
# Markpad / search shots must be real surfaces, never a blank veil.
for name in ("markpad-calendar-today.png", "search-calendar-today.png"):
    im = Image.open(f"{out}/{name}").convert("RGB")
    colours = len(set(im.resize((320, 180)).getdata()))
    print(f"CALICON_SURFACE {name} colours={colours}")
    assert colours > 300, f"{name} looks blank ({colours} colours)"
print("CALICON_SURFACES_OK")
PYEOF
echo "CALENDAR_ICON_PROOF_OK today=$TODAY forced=$FORCED out=$OUT"
