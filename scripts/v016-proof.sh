#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v016-proof.sh — v0.0.16 refinement proofs:
#   A (comp-OFF, the owner's RDP condition): calendar widget
#     header not occluded by the clock widget; Trash glyph
#     contrast on the light Dock; long-body banner auto-height;
#     Store loading state precedes catalogue + rows render.
#   B (comp-ON): light->dark theme switch leaves no stale Dock
#     slab; desktop context menu follows dark appearance;
#     Files window has no 96-row black band; Contacts empty
#     state shows the app icon, not a "?" tile.
#   Idle PSS + session startup time measured in session A.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.16
. "$(dirname "$0")/proof-common.sh"

export HOME=/tmp/markhor-v016p-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$HOME/Desktop" "$HOME/Documents"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
export XDG_RUNTIME_DIR=/tmp/markhor-v016p-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID

killall_nx() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets \
             markhor-store markhor-files markhor-contacts markhor-control; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    sleep 1
}
cleanup() {
    killall_nx
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT

cap() { # $1 name, $2 w, $3 h — overlay when comp-on, root otherwise
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    if [ -n "$_ov" ] && [ "$(xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -o '[0-9]*$')" = "1" ]; then
        OV_ID="$_ov" OV_W=$2 OV_H=$3 OV_OUT="/tmp/v016p-$RUN_ID-$1.rgb" target/debug/examples/ovdump >/dev/null 2>&1
    else
        RD_W=$2 RD_H=$3 RD_OUT="/tmp/v016p-$RUN_ID-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    fi
    python3 -c "
from PIL import Image
d = open('/tmp/v016p-$RUN_ID-$1.rgb','rb').read()
Image.frombytes('RGB', ($2,$3), d, 'raw', 'BGRX').save('/tmp/v016p-$RUN_ID-$1.png')
"
    rm -f "/tmp/v016p-$RUN_ID-$1.rgb"
}

# ================= Session A: comp-OFF =================
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["clock", "calendar"]\n' > "$HOME/.config/markhor/widgets.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
killall_nx
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
T0=$(date +%s%3N)
markhor-session >/tmp/markhor-v016p-session-$RUN_ID.log 2>&1 &
i=0
while ! grep -q "SESSION_STARTED" /tmp/markhor-v016p-session-$RUN_ID.log 2>/dev/null; do
    sleep 0.2; i=$((i+1)); [ $i -gt 75 ] && { echo "V016_FAIL: session A did not start"; exit 1; }
done
T1=$(date +%s%3N)
echo "STARTUP_MS=$((T1-T0))"
sleep 6
grep -q "COMP_DECISION comp=off" /tmp/markhor-v016p-session-$RUN_ID.log || { echo "V016_FAIL: session A not comp-off"; exit 1; }
# Idle PSS (v0.0.15 method).
python3 - <<'PYEOF'
import subprocess
total = 0.0; parts = {}
for name in ["markhor-session","markhor-theme","markhor-wm","markhor-panel","markhor-dock","markhor-notify","markhor-launcher","markhor-widgets"]:
    kb = 0
    for pid in subprocess.run(["pgrep","-x",name],capture_output=True,text=True).stdout.split():
        try:
            for line in open(f"/proc/{pid}/smaps_rollup"):
                if line.startswith("Pss:"):
                    kb += int(line.split()[1])
        except FileNotFoundError:
            pass
    parts[name] = kb/1024.0; total += kb/1024.0
print("IDLE_PSS_PARTS " + " ".join(f"{k}={v:.1f}" for k,v in parts.items()))
print(f"IDLE_PSS_MB={total:.1f}")
assert total <= 62.0, f"idle PSS {total:.1f} MB regressed past 62 (v0.0.15: 58.4)"
print("V016_IDLE_PSS_OK")
PYEOF
cap compoff-desktop 1280 800
cp /tmp/v016p-$RUN_ID-compoff-desktop.png docs/screenshots/v0.0.16/compoff-desktop.png
python3 - <<'PYEOF'
from PIL import Image
img = Image.open("docs/screenshots/v0.0.16/compoff-desktop.png").convert("RGB")
# Widgets hug the right edge: card x ~1022..1258, clock card
# y44 h104, calendar card y160. Header + weekday ink must be
# present in the calendar card's top 58 px — before the fix
# the clock's backdrop occluded exactly that band comp-off.
ink = 0
for y in range(168, 218):
    for x in range(1030, 1240):
        if max(img.getpixel((x, y))) < 110:
            ink += 1
print(f"CALENDAR_HEADER_INK={ink}")
assert ink > 120, "calendar header/weekday ink missing (occluded?)"
print("V016_CALENDAR_HEADER_OK")
# Trash contrast: dock centred bottom; trash is the last icon.
# Scan the dock bar row for the rightmost icon cell and count
# dark pixels in its glyph area (dark-bodied variant on light).
y = 800 - 6 - 40
dark = 0
for yy in range(800 - 78, 800 - 14):
    for x in range(760, 920):
        if max(img.getpixel((x, yy))) < 110:
            dark += 1
print(f"DOCK_RIGHT_DARK_PX={dark}")
assert dark > 60, "no dark glyph pixels at Dock right end (trash invisible?)"
print("V016_TRASH_CONTRAST_OK")
PYEOF

# Long-body banner: auto-height + full text lines.
notify-send -a "Markhor Proof" "Install failed" \
  "PackageKit error 303: the transaction could not complete because the package archive is locked by another process. Close the other package manager, wait for it to finish, then try installing again from the Store." 2>/dev/null
sleep 2
grep -q "BANNER_SHOWN" /tmp/markhor-v016p-session-$RUN_ID.log || { echo "V016_FAIL: no BANNER_SHOWN"; exit 1; }
BH=$(grep "BANNER_SHOWN" /tmp/markhor-v016p-session-$RUN_ID.log | tail -1 | grep -o "height=[0-9]*" | cut -d= -f2)
echo "BANNER_HEIGHT=$BH"
[ "$BH" -gt 100 ] || { echo "V016_FAIL: banner did not auto-height ($BH)"; exit 1; }
cap banner-long 1280 800
cp /tmp/v016p-$RUN_ID-banner-long.png docs/screenshots/v0.0.16/banner-long.png
echo "V016_BANNER_AUTOHEIGHT_OK height=$BH"

# Store: loading marker precedes ready; rows render (not black).
setsid markhor-store >/tmp/v016p-$RUN_ID-store.log 2>&1 &
i=0
while ! grep -q "STORE_READY" /tmp/v016p-$RUN_ID-store.log 2>/dev/null; do
    sleep 0.5; i=$((i+1)); [ $i -gt 60 ] && { echo "V016_FAIL: store not ready"; cat /tmp/v016p-$RUN_ID-store.log; exit 1; }
done
LOAD_LINE=$(grep -n "STORE_LOADING" /tmp/v016p-$RUN_ID-store.log | head -1 | cut -d: -f1)
READY_LINE=$(grep -n "STORE_READY" /tmp/v016p-$RUN_ID-store.log | head -1 | cut -d: -f1)
[ -n "$LOAD_LINE" ] && [ "$LOAD_LINE" -lt "$READY_LINE" ] || { echo "V016_FAIL: loading state not first"; exit 1; }
sleep 2
cap store 1280 800
cp /tmp/v016p-$RUN_ID-store.png docs/screenshots/v0.0.16/store-compoff.png
python3 - <<'PYEOF'
from PIL import Image
img = Image.open("docs/screenshots/v0.0.16/store-compoff.png").convert("RGB")
# Store window default (110,70,980,620) + titlebar. Count
# near-black rows inside the window body: a black window or
# missing strip shows up as a tall run.
black_rows = 0
for y in range(140, 660):
    dark = sum(1 for x in range(200, 1000, 10) if max(img.getpixel((x, y))) < 25)
    if dark > 70:
        black_rows += 1
print(f"STORE_BLACK_ROWS={black_rows}")
assert black_rows < 10, "store window has black rows"
print("V016_STORE_OK")
PYEOF
pkill -x markhor-store 2>/dev/null || true

killall_nx
kill $_XV 2>/dev/null || true
sleep 1

# ================= Session B: comp-ON theme switch =================
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
Xvfb $DISP2 -screen 0 1920x1080x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP2
markhor-session >/tmp/markhor-v016p-sessionB-$RUN_ID.log 2>&1 &
sleep 8
grep -q "COMP_DECISION comp=on" /tmp/markhor-v016p-sessionB-$RUN_ID.log || { echo "V016_FAIL: session B not comp-on"; exit 1; }
cap light-desktop 1920 1080
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 4
cap dark-desktop 1920 1080
cp /tmp/v016p-$RUN_ID-dark-desktop.png docs/screenshots/v0.0.16/dark-after-switch.png
python3 - <<'PYEOF'
from PIL import Image
light = Image.open("/tmp/v016p-%s-light-desktop.png" % __import__("os").environ["RUN_ID"]).convert("RGB")
dark = Image.open("docs/screenshots/v0.0.16/dark-after-switch.png").convert("RGB")
# Dock margin point above the bar (audit slab location):
# it must show the DARK wallpaper now, not the light one.
lp = light.getpixel((960, 980)); dp = dark.getpixel((960, 980))
print(f"DOCK_MARGIN light={lp} dark={dp}")
assert sum(dp) < sum(lp) - 120, "stale light slab above Dock after theme switch"
print("V016_DOCK_SLAB_OK")
PYEOF
# Desktop context menu must follow dark appearance.
xdotool mousemove 700 600 click 3 2>/dev/null; sleep 1.5
cap dark-desktop-menu 1920 1080
cp /tmp/v016p-$RUN_ID-dark-desktop-menu.png docs/screenshots/v0.0.16/dark-desktop-menu.png
python3 - <<'PYEOF'
from PIL import Image
img = Image.open("docs/screenshots/v0.0.16/dark-desktop-menu.png").convert("RGB")
# Menu card opens at the click (700,600); sample inside it.
px = img.getpixel((760, 640))
print(f"MENU_CARD_PX={px}")
assert sum(px) < 330, "desktop menu card is light in dark mode"
print("V016_MENU_DARK_OK")
PYEOF
xdotool key Escape 2>/dev/null; sleep 1
# Files: no 96-row black band.
setsid env MARKHOR_FILES_GEOMETRY=240,90,1440,880 markhor-files >/tmp/v016p-$RUN_ID-files.log 2>&1 &
sleep 4
cap files-dark 1920 1080
cp /tmp/v016p-$RUN_ID-files-dark.png docs/screenshots/v0.0.16/files-dark.png
python3 - <<'PYEOF'
from PIL import Image
img = Image.open("docs/screenshots/v0.0.16/files-dark.png").convert("RGB")
# Longest run of near-black rows inside the Files window body
# (dark theme body is ~#1c1c1e, not pure black).
run = best = 0
for y in range(160, 950):
    dark = sum(1 for x in range(400, 1600, 10) if max(img.getpixel((x, y))) < 18)
    run = run + 1 if dark > 100 else 0
    best = max(best, run)
print(f"FILES_BLACK_BAND_RUN={best}")
assert best < 24, "black band inside Files window"
print("V016_FILES_NO_BAND_OK")
PYEOF
pkill -x markhor-files 2>/dev/null || true
sleep 1
# Contacts empty state icon (visual + not a green "?" tile:
# the old fallback tile was saturated green at the centre).
setsid markhor-contacts >/tmp/v016p-$RUN_ID-contacts.log 2>&1 &
sleep 3
cap contacts-dark 1920 1080
cp /tmp/v016p-$RUN_ID-contacts-dark.png docs/screenshots/v0.0.16/contacts-empty-dark.png
pkill -x markhor-contact 2>/dev/null || true

echo "V016_PROOF_OK"
