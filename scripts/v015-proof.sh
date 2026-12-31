#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v015-proof.sh — v0.0.15 residual proofs in ONE forced comp-OFF
# session (the owner's RDP condition):
#   R1  extreme corner-triangle resize grab: drag from the SE
#       corner point that lies OUTSIDE the frame's rounded
#       bounding shape; geometry must measurably grow and the
#       WM must log GRIP_RESIZE_START. Screenshot before/after.
#   R2  idle PSS (smaps_rollup sum over the 8 resident
#       components, the STATUS.md method) printed + asserted
#       under the v0.0.14 recorded 74.8 MB by a real margin.
#   R3  Markpad icon distinctness: per-cell icon hashes over
#       the 7x5 grid; first-party icons must resolve (dev
#       hicolor root) and remapped third-party fixtures must
#       not collapse onto duplicated generic glyphs.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.15

. "$(dirname "$0")/proof-common.sh"

export HOME=/tmp/markhor-v015-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/Desktop"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
# R3 fixtures: third-party apps whose dotted Icon= ids the
# extended remap covers, plus category-only unknowns.
for spec in \
  "LibreOffice:libreoffice-startcenter:Office;" \
  "Vim:gvim:Utility;TextEditor;" \
  "ImageMagick:display-im6.q16:Graphics;" \
  "Openbox Config:obconf:Settings;" \
  "GIMP:org.gimp.GIMP:Graphics;" \
  "Firefox:org.mozilla.firefox:Network;WebBrowser;" \
  "htop:htop:System;Monitor;" \
  "Mystery Editor:no-such-icon-xyz:Utility;TextEditor;" \
  "Mystery Browser:no-such-icon-abc:Network;WebBrowser;" \
  "Mystery Player:no-such-icon-def:AudioVideo;Player;" ; do
  name=$(echo "$spec" | cut -d: -f1); icon=$(echo "$spec" | cut -d: -f2); cats=$(echo "$spec" | cut -d: -f3)
  file=$(echo "$name" | tr ' ' '-' | tr 'A-Z' 'a-z')
  cat > "$HOME/.local/share/applications/$file.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$name
Exec=/bin/true
Icon=$icon
Categories=$cats
EOF
done

for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    [ -n "$DBUS_PID" ] && kill $DBUS_PID 2>/dev/null || true
    kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
export XDG_RUNTIME_DIR=/tmp/markhor-v015-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
markhor-session >/tmp/markhor-v015-session-$RUN_ID.log 2>&1 &
sleep 7
grep -q "COMP_DECISION comp=off" /tmp/markhor-v015-session-$RUN_ID.log || { echo "V015_FAIL: session is not comp-off"; grep COMP /tmp/markhor-v015-session-$RUN_ID.log; exit 1; }
echo "COMP_OFF_SESSION_OK"

cap() {
    DISPLAY=$DISPLAY RD_OUT="/tmp/v015-$RUN_ID-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/v015-$RUN_ID-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('/tmp/v015-$RUN_ID-$1.png')
"
    rm -f "/tmp/v015-$RUN_ID-$1.rgb"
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

# ---------- R2: idle PSS ----------
cap idle-desktop
cp /tmp/v015-$RUN_ID-idle-desktop.png docs/screenshots/v0.0.15/idle-desktop.png
python3 - <<'PYEOF'
import subprocess, sys
total = 0.0
parts = {}
for name in ["markhor-session","markhor-theme","markhor-wm","markhor-panel","markhor-dock","markhor-notify","markhor-launcher","markhor-widgets"]:
    pids = subprocess.run(["pgrep","-x",name],capture_output=True,text=True).stdout.split()
    kb = 0
    for pid in pids:
        try:
            for line in open(f"/proc/{pid}/smaps_rollup"):
                if line.startswith("Pss:"):
                    kb += int(line.split()[1])
        except FileNotFoundError:
            pass
    parts[name] = kb/1024.0
    total += kb/1024.0
print("IDLE_PSS_PARTS " + " ".join(f"{k}={v:.1f}" for k,v in parts.items()))
print(f"IDLE_PSS_MB={total:.1f}")
# v0.0.14 recorded 74.8 MB by this method; require a real cut.
assert total < 62.0, f"idle PSS {total:.1f} MB not at the 60 MB target (v0.0.14: 74.8)"
print("R2_IDLE_PSS_OK")
PYEOF

# ---------- R1: extreme SE corner-triangle drag ----------
setsid target/debug/markhor-calculator >/dev/null 2>&1 &
sleep 3
CWID=$(timeout 5 xdotool search --name "^Calculator$" 2>/dev/null | head -1)
[ -n "$CWID" ] || { echo "V015_FAIL: no calculator window"; exit 1; }
timeout 5 xdotool windowactivate "$CWID" 2>/dev/null || true
sleep 1
geom() {
    # xwininfo absolute coords: xdotool getwindowgeometry adds
    # the _NET_FRAME_EXTENTS titlebar to the client position,
    # which put the grip point 28 px below the real corner.
    timeout 5 xwininfo -id "$CWID" 2>/dev/null | awk '
        /Absolute upper-left X:/ { x = $4 }
        /Absolute upper-left Y:/ { y = $4 }
        /Width:/ { w = $2 }
        /Height:/ { h = $2 }
        END { print x, y, w, h }'
}
set -- $(geom); CX=$1; CY=$2; CW=$3; CH=$4
echo "CALC_BEFORE x=$CX y=$CY w=$CW h=$CH"
cap grip-before
cp /tmp/v015-$RUN_ID-grip-before.png docs/screenshots/v0.0.15/grip-se-before.png
# Extreme corner point: 2 px inside the frame's SE corner —
# outside the rounded bounding shape (inset there is ~8 px).
GX=$((CX + CW - 2)); GY=$((CY + CH - 2))
echo "GRIP_POINT $GX,$GY"
timeout 5 xdotool mousemove $GX $GY mousedown 1
sleep 0.5
i=1
while [ $i -le 6 ]; do
  timeout 5 xdotool mousemove --sync $((GX + i * 10)) $((GY + i * 7))
  sleep 0.3
  i=$((i + 1))
done
timeout 5 xdotool mouseup 1
sleep 1.5
set -- $(geom); NX=$1; NY=$2; NW=$3; NH=$4
echo "CALC_AFTER x=$NX y=$NY w=$NW h=$NH"
grep -q "GRIP_RESIZE_START" /tmp/markhor-v015-session-$RUN_ID.log || { echo "V015_FAIL: no GRIP_RESIZE_START in WM log"; exit 1; }
python3 -c "
cw,ch,nw,nh=$CW,$CH,$NW,$NH
assert nw >= cw + 40, f'width {cw}->{nw}'
assert nh >= ch + 25, f'height {ch}->{nh}'
print(f'R1_GRIP_RESIZE_OK {cw}x{ch} -> {nw}x{nh}')
"
cap grip-after
cp /tmp/v015-$RUN_ID-grip-after.png docs/screenshots/v0.0.15/grip-se-after.png
# Corner triangles must not be black in the after shot.
python3 - "$NX" "$NY" "$NW" "$NH" <<'PYEOF'
import sys
from PIL import Image
img = Image.open("docs/screenshots/v0.0.15/grip-se-after.png").convert("RGB")
cx, cy, cw, ch = (int(v) for v in sys.argv[1:5])
fx, fy, fw, fh = cx, cy - 28, cw, ch + 28
for name, px in [("TL",(fx+1,fy+1)),("TR",(fx+fw-2,fy+1)),("BL",(fx+1,fy+fh-2)),("BR",(fx+fw-2,fy+fh-2))]:
    p = img.getpixel(px)
    print(f"GRIP CORNER {name} {p}")
    assert max(p) > 40, f"{name} corner near-black {p}"
print("R1_CORNERS_NOT_BLACK_OK")
PYEOF

# ---------- R3: Markpad distinctness ----------
ipc launcher '{"cmd":"launchpad"}' >/dev/null
sleep 2.5
cap launchpad
cp /tmp/v015-$RUN_ID-launchpad.png docs/screenshots/v0.0.15/launchpad-remap.png
python3 - <<'PYEOF'
import hashlib
from PIL import Image
img = Image.open("docs/screenshots/v0.0.15/launchpad-remap.png").convert("RGB")
# Launcher grid: 7 cols, cell 128x118, gy=120, icon 72 at cx+28,cy
gx = (1280 - 7*128)//2
hashes = []
for row in range(5):
    for col in range(7):
        cx = gx + col*128; cy = 120 + row*118
        crop = img.crop((cx+28, cy, cx+28+72, cy+72)).resize((24,24))
        hashes.append(hashlib.md5(crop.tobytes()).hexdigest())
distinct = len(set(hashes))
print(f"LAUNCHPAD_CELLS=35 DISTINCT={distinct}")
# v0.0.14 shot: first-party category collapse gave ~15 distinct.
assert distinct >= 28, f"only {distinct} distinct icon cells"
print("R3_LAUNCHPAD_DISTINCT_OK")
PYEOF
timeout 5 xdotool key Escape 2>/dev/null || true
sleep 1
echo "V015_PROOF_OK"
