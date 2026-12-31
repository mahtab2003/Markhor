#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v019-proof.sh — v0.0.19 R3/R4 deferred programme proof:
# split motion tokens + popover entrance (Moonlight/Markpad/
# Control Hub/menus/banner/Mission Deck, Reduce Motion
# instant), appkit control states (hover/pressed/disabled,
# activation on release, I-beam, caret blink), radius token
# audit counts, genie-to-Dock-icon, traffic-light hover glyphs,
# Dock label delay, Maps loading veil, Settings grouped cards.
# Real comp-on session under Xvfb; markers + pixel assertions;
# captures docs/screenshots/v0.0.19/ light + dark subset.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.19
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V019_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME=/tmp/markhor-v019p-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Desktop" "$HOME/Documents"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'minimise_effect = "genie"\n' > "$HOME/.config/markhor/dock.toml"
export XDG_RUNTIME_DIR=/tmp/markhor-v019p-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG=/tmp/markhor-v019p-session-$RUN_ID.log

cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-calculator markhor-store markhor-settings markhor-maps markhor-control; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$XDG_RUNTIME_DIR" 2>/dev/null || true
}
trap cleanup EXIT

cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="/tmp/v019p-$RUN_ID-cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('/tmp/v019p-$RUN_ID-cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "/tmp/v019p-$RUN_ID-cap.rgb"
    echo "CAP_OK $1"
}
ipc() {
    python3 - "$XDG_RUNTIME_DIR" "$1" "$2" <<'PYEOF' 2>/dev/null
import socket, struct, sys
rt, comp, payload = sys.argv[1], sys.argv[2], sys.argv[3]
s = socket.socket(socket.AF_UNIX); s.settimeout(5)
s.connect(f"{rt}/markhor/{comp}.sock")
data = payload.encode()
s.sendall(struct.pack("<I", len(data)) + data)
hdr = s.recv(4); n = struct.unpack("<I", hdr)[0]
body = b""
while len(body) < n: body += s.recv(n - len(body))
print(body.decode())
PYEOF
}
esc() { xdotool key Escape 2>/dev/null; sleep 0.8; }
entrance() { # kind dur
    grep -q "ENTRANCE kind=$1 dur_ms=$2" "$SLOG" \
        || fail "entrance marker $1 dur_ms=$2 missing"
    echo "ENTRANCE_OK kind=$1 dur_ms=$2"
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
sleep 8
grep -q "SESSION_STARTED" "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
pss() {
python3 - "$1" <<'PYEOF'
import os, sys
total = 0.0
parts = {}
for pid in os.listdir("/proc"):
    if not pid.isdigit():
        continue
    try:
        comm = open(f"/proc/{pid}/comm").read().strip()
        if comm not in ("markhor-session","markhor-wm","markhor-panel","markhor-dock",
                        "markhor-launcher","markhor-notify","markhor-theme","markhor-widgets"):
            continue
        for line in open(f"/proc/{pid}/smaps_rollup"):
            if line.startswith("Pss:"):
                kb = int(line.split()[1])
                parts[comm] = parts.get(comm, 0) + kb / 1024.0
                total += kb / 1024.0
    except (OSError, ValueError):
        pass
print("%s %.1f %s" % (sys.argv[1], total, {k: round(v,1) for k,v in sorted(parts.items())}))
PYEOF
}
xdotool mousemove 960 400; sleep 1
pss IDLE_PSS_MB
cap light-desktop

# --- Entrance motion per surface (split duration tokens) ---
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1; cap light-spotlight
entrance spotlight 180; esc
ipc launcher '{"cmd":"launchpad"}' >/dev/null; sleep 1.2; cap light-launchpad
entrance launchpad 220
ipc launcher '{"cmd":"launchpad"}' >/dev/null; sleep 0.8
setsid markhor-control gui >/tmp/v019p-$RUN_ID-control.log 2>&1 &
sleep 1.2; cap light-control-center
grep -q "ENTRANCE kind=control-center dur_ms=180" /tmp/v019p-$RUN_ID-control.log \
    || fail "control-center entrance marker missing"
echo "ENTRANCE_OK kind=control-center dur_ms=180"
esc; pkill -x markhor-control 2>/dev/null || true; sleep 0.6
xdotool mousemove 30 14 click 1; sleep 0.9; cap light-panel-menu
entrance menu 120; esc
if command -v notify-send >/dev/null; then
    notify-send -a Markhor "v0.0.19 banner" "Entrance motion proof banner" || true
else
    gdbus call --session --dest org.freedesktop.Notifications \
        --object-path /org/freedesktop/Notifications \
        --method org.freedesktop.Notifications.Notify \
        Markhor 0 "" "v0.0.19 banner" "Entrance motion proof banner" \
        "[]" "{}" 5000 >/dev/null 2>&1 || true
fi
sleep 1; cap light-banner
entrance banner 240
sleep 5

# --- Calculator: control states + release activation + glyphs ---
setsid env MARKHOR_CALCULATOR_GEOMETRY=200,120,700,560 markhor-calculator \
    >/tmp/v019p-$RUN_ID-calc.log 2>&1 &
sleep 3
CWID=$(xdotool search --name "^Calculator$" | head -1)
[ -n "$CWID" ] || fail "calculator window missing"
# Client drawing origin is the env geometry (WM frames above it;
# xdotool Y includes the frame offset — measured in run 1).
CX=200; CY=120
echo "$CX $CY" > /tmp/v019p-$RUN_ID-coords.txt
echo "CALC_GEOM x=$CX y=$CY w=$WIDTH h=$HEIGHT"
xdotool windowactivate "$CWID" 2>/dev/null || true
# Scientific button: client (248,114,92x26); MC disabled (16,114,52x26).
SX=$((CX + 294)); SY=$((CY + 127))
xdotool mousemove 960 400; sleep 0.7; cap light-calc-normal
xdotool mousemove $SX $SY; sleep 0.7; cap light-calc-hover
# Press and HOLD: pressed state, but NO activation yet.
xdotool mousedown 1; sleep 0.7; cap light-calc-pressed
if grep -q "CONTROL_ACTIVATE app=calculator" /tmp/v019p-$RUN_ID-calc.log; then
    xdotool mouseup 1; fail "calculator activated on PRESS, not release"
fi
echo "RELEASE_ACTIVATION_HELD_OK"
xdotool mouseup 1; sleep 0.9
grep -q "CONTROL_ACTIVATE app=calculator action=sci:toggle" /tmp/v019p-$RUN_ID-calc.log \
    || fail "no release activation marker"
echo "RELEASE_ACTIVATION_OK"
cap light-calc-scientific
# Traffic-light hover glyphs (frame titlebar above client).
xdotool mousemove 960 400; sleep 0.7; cap light-traffic-plain
xdotool mousemove $((CX + 18)) $((CY - 14)); sleep 0.8; cap light-traffic-glyphs
xdotool mousemove 960 400; sleep 0.5

# --- Magic Lamp targets the Dock icon ---
xprop -root _MARKHOR_DOCK_ICON_CENTERS > /tmp/v019p-$RUN_ID-centers.txt 2>/dev/null || true
grep -qi "calculator" /tmp/v019p-$RUN_ID-centers.txt \
    || fail "_MARKHOR_DOCK_ICON_CENTERS has no calculator entry"
markhorctl wm minimise >/dev/null 2>&1 || true
sleep 1.2
grep -q "GENIE_TARGET class=.* source=dock" "$SLOG" \
    || fail "genie did not target Dock icon"
grep "GENIE_TARGET" "$SLOG" | tail -1
echo "GENIE_TARGET_OK"
cap light-genie-minimised
markhorctl wm minimise >/dev/null 2>&1 || true
sleep 1.2

# --- Dock label delay (Calculator still running: its icon exists) ---
python3 - <<'PYEOF' > /tmp/v019p-$RUN_ID-dockxy.txt
import os, re
t = open(f"/tmp/v019p-{os.environ['RUN_ID']}-centers.txt").read()
m = re.search(r'markhor-calculator(?:\\t|\t)(\d+)(?:\\t|\t)(\d+)', t, re.I)
assert m, t[:400]
print(m.group(1), m.group(2))
PYEOF
read DX DY < /tmp/v019p-$RUN_ID-dockxy.txt
xdotool mousemove 960 400; sleep 0.6
T0=$(python3 -c 'import time; print(time.time())')
echo "DOCK_HOVER x=$DX y=$DY"
xdotool mousemove "$DX" "$DY"; sleep 0.15; xdotool mousemove $((DX + 2)) "$DY"
ELAPSED=""
i=0
while [ $i -lt 30 ]; do
    if grep -q "DOCK_LABEL shown" "$SLOG"; then
        ELAPSED=$(python3 -c "import time; print(int((time.time() - $T0) * 1000))")
        break
    fi
    sleep 0.1; i=$((i + 1))
done
[ -n "$ELAPSED" ] || fail "dock label never showed"
echo "DOCK_LABEL_ELAPSED_MS=$ELAPSED"
[ "$ELAPSED" -ge 350 ] || fail "dock label showed before delay ($ELAPSED ms)"
grep "DOCK_LABEL" "$SLOG" | tail -1
cap light-dock-label
xdotool mousemove 960 400; sleep 0.6
pkill -x markhor-calcula 2>/dev/null || true; sleep 0.6

# --- Mission Deck entrance ---
setsid env MARKHOR_CALCULATOR_GEOMETRY=200,120,700,560 markhor-calculator >/dev/null 2>&1 &
sleep 2.5
ipc wm '{"cmd":"mission-control"}' >/dev/null; sleep 1.2; cap light-mission-control
entrance mission-control 300
esc; sleep 0.6
pkill -x markhor-calcula 2>/dev/null || true; sleep 0.6

# --- Store: I-beam cursor + caret blink ---
setsid env MARKHOR_STORE_GEOMETRY=110,70,980,620 markhor-store \
    >/tmp/v019p-$RUN_ID-store.log 2>&1 &
sleep 4
SWID=$(xdotool search --name "^Markhor Store$" | head -1)
[ -n "$SWID" ] || fail "store window missing"
FX=$((110 + 330)); FY=$((70 + 28))
echo "110 70" > /tmp/v019p-$RUN_ID-store-coords.txt
xdotool mousemove $FX $FY; sleep 0.8
CUR=$(xprop -id "$SWID" _MARKHOR_CURSOR 2>/dev/null || true)
echo "STORE_CURSOR $CUR"
echo "$CUR" | grep -q '"text"' || fail "no I-beam (text) cursor over search field"
echo "IBEAM_OK"
xdotool click 1; sleep 0.6
xdotool type "x"; sleep 0.4
cap light-store-field-1
for i in 2 3 4 5 6; do sleep 0.45; cap light-store-field-$i; done
pkill -x markhor-store 2>/dev/null || true; sleep 0.6

# --- Maps veil + Settings grouped card + motion page ---
setsid env MARKHOR_MAPS_GEOMETRY=120,80,980,640 markhor-maps \
    >/tmp/v019p-$RUN_ID-maps.log 2>&1 &
sleep 1.0; cap light-maps
grep -q "MAPS_VEIL shown" /tmp/v019p-$RUN_ID-maps.log \
    || fail "maps veil marker missing"
echo "MAPS_VEIL_OK"
pkill -x markhor-maps 2>/dev/null || true; sleep 0.6
setsid markhor-settings --page battery >/tmp/v019p-$RUN_ID-settings.log 2>&1 &
sleep 2.5; cap light-settings-battery
pkill -x markhor-setting 2>/dev/null || true; sleep 0.7
setsid markhor-settings --page motion >/dev/null 2>&1 &
sleep 2.5; cap light-settings-motion
pkill -x markhor-setting 2>/dev/null || true; sleep 0.7

# --- Reduce Motion: entrances instant (dur_ms=0) ---
printf 'reduce_motion = true\n' > "$HOME/.config/markhor/metrics.toml"
sleep 1.5
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 0.9
LAST=$(grep "ENTRANCE kind=spotlight" "$SLOG" | tail -1)
echo "REDUCE_MOTION_LAST: $LAST"
echo "$LAST" | grep -q "dur_ms=0" || fail "reduce motion spotlight not instant"
echo "REDUCE_MOTION_OK"
esc
rm -f "$HOME/.config/markhor/metrics.toml"; sleep 1.2

# --- Dark subset ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 3
cap dark-desktop
ipc launcher '{"cmd":"spotlight"}' >/dev/null; sleep 1; cap dark-spotlight; esc
setsid markhor-control gui >/dev/null 2>&1 &
sleep 1.2; cap dark-control-center; esc
pkill -x markhor-control 2>/dev/null || true; sleep 0.6
setsid env MARKHOR_CALCULATOR_GEOMETRY=200,120,700,560 markhor-calculator >/dev/null 2>&1 &
sleep 2.5
xdotool mousemove $((200 + 294)) $((120 + 127)); sleep 0.7; cap dark-calc-hover
pkill -x markhor-calcula 2>/dev/null || true; sleep 0.6
setsid markhor-settings --page battery >/dev/null 2>&1 &
sleep 2.5; cap dark-settings-battery
pkill -x markhor-setting 2>/dev/null || true; sleep 0.6
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2

# --- Radius token audit counts ---
sh scripts/audit-hardcoded.sh > /tmp/v019p-$RUN_ID-audit.txt 2>&1 \
    || fail "hardcoded audit failed"
grep "AUDIT_RADIUS" /tmp/v019p-$RUN_ID-audit.txt
grep -q "AUDIT_HARDCODED_OK" /tmp/v019p-$RUN_ID-audit.txt || fail "audit marker missing"
python3 - <<'PYEOF'
import os, re
t = open(f"/tmp/v019p-{os.environ['RUN_ID']}-audit.txt").read()
m = re.search(r"AUDIT_RADIUS literals=(\d+) tokens=(\d+)", t)
assert m, t
lit, tok = int(m.group(1)), int(m.group(2))
print(f"RADIUS_COUNTS literals={lit} tokens={tok} (baseline 159/23)")
assert lit <= 20 and tok >= 150, "radius migration regressed"
print("RADIUS_AUDIT_OK")
PYEOF

# --- Pixel assertions ---
python3 - <<'PYEOF'
import os
from PIL import Image
OUT = "docs/screenshots/v0.0.19"
cx, cy = map(int, open(f"/tmp/v019p-{os.environ['RUN_ID']}-coords.txt").read().split())
sx, sy = map(int, open(f"/tmp/v019p-{os.environ['RUN_ID']}-store-coords.txt").read().split())

def img(name):
    return Image.open(f"{OUT}/{name}.png").convert("RGB")

def diff(a, b, box):
    ia, ib = img(a).crop(box), img(b).crop(box)
    pa, pb = list(ia.getdata()), list(ib.getdata())
    return sum(1 for x, y in zip(pa, pb)
               if abs(x[0]-y[0]) + abs(x[1]-y[1]) + abs(x[2]-y[2]) > 24)

# Scientific button box (client 248,114 92x26).
sci = (cx+250, cy+116, cx+338, cy+138)
d_hover = diff("light-calc-normal", "light-calc-hover", sci)
d_press = diff("light-calc-hover", "light-calc-pressed", sci)
print(f"CALC_STATE_PIXELS hover={d_hover} pressed={d_press}")
assert d_hover > 200, "hover state not visible"
assert d_press > 200, "pressed state not visible"
print("CONTROL_STATES_OK")

# Disabled MC (16,114 52x26): label ink faded vs enabled Scientific.
def darkest(name, box):
    return min(sum(p) for p in img(name).crop(box).getdata())
mc = darkest("light-calc-normal", (cx+18, cy+116, cx+66, cy+138))
sc = darkest("light-calc-normal", sci)
print(f"DISABLED_INK mc_darkest={mc} scientific_darkest={sc}")
assert mc > 300 and sc < 240, "disabled button not faded"
print("DISABLED_STATE_OK")

# Traffic glyphs: dark ink inside the three dots on hover.
tbox = (cx+8, cy-24, cx+78, cy-4)
def dark_ink(name):
    return sum(1 for p in img(name).crop(tbox).getdata() if sum(p) < 200)
plain, glyph = dark_ink("light-traffic-plain"), dark_ink("light-traffic-glyphs")
print(f"TRAFFIC_INK plain={plain} glyphs={glyph}")
assert glyph > plain + 8, "traffic hover glyphs not visible"
print("TRAFFIC_GLYPHS_OK")

# Caret blink: field caret column changes across 650ms-spaced caps.
cbox = (sx+228, sy+16, sx+262, sy+40)
caps = [f"light-store-field-{i}" for i in range(1, 7)]
ds = [diff(caps[i], caps[i+1], cbox) for i in range(5)]
print(f"CARET_DIFFS {ds}")
assert max(ds) > 4, "caret did not blink"
print("CARET_BLINK_OK")
PYEOF

# After-use memory (icon caches warm; idle is measured at start).
pss AFTER_USE_PSS_MB

# Keep one capture per caret phase in the screenshot set
# (the six sampling frames are blink-phase duplicates).
rm -f "$OUT"/light-store-field-2.png "$OUT"/light-store-field-4.png \
      "$OUT"/light-store-field-5.png "$OUT"/light-store-field-6.png
echo "V019_PROOF_OK"
