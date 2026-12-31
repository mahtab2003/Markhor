#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v020-proof.sh — v0.0.20 deferred programme proof:
#  (1) Tab/Shift+Tab traversal + Enter activation + focus ring
#      (Settings, Notes; audit census covers all 18 wired apps)
#  (2) divider/drag/busy/text cursors sampled via _MARKHOR_CURSOR
#      (Settings divider+search, Files divider, Maps drag area,
#      Store busy while the catalogue loads)
#  (3) sidebar-width tokens: audit census (literals=0) + live
#      reload widening the Notes sidebar via metrics.toml
#  (4) Settings grouped cards light+dark screenshots
# Real comp-on session under Xvfb; markers + pixel assertions;
# captures docs/screenshots/v0.0.20/.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.20
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V020_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME=/tmp/markhor-v020p-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Desktop" "$HOME/Documents"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR=/tmp/markhor-v020p-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG=/tmp/markhor-v020p-session-$RUN_ID.log

cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-notes markhor-settings markhor-files markhor-maps markhor-store; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$XDG_RUNTIME_DIR" 2>/dev/null || true
}
trap cleanup EXIT

cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="/tmp/v020p-$RUN_ID-cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('/tmp/v020p-$RUN_ID-cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "/tmp/v020p-$RUN_ID-cap.rgb"
    echo "CAP_OK $1"
}
cursor_is() { # wid name label
    _cur=$(xprop -id "$1" _MARKHOR_CURSOR 2>/dev/null || true)
    echo "CURSOR $3: $_cur"
    echo "$_cur" | grep -q "\"$2\"" || fail "cursor $3 != $2"
    echo "CURSOR_OK $3=$2"
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
# Settled idle: heap-trim passes run at 4 s/9 s per component.
sleep 13
grep -q "SESSION_STARTED" "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }
python3 - <<'PYEOF'
import os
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
print("IDLE_PSS_MB %.1f %s" % (total, {k: round(v,1) for k,v in sorted(parts.items())}))
PYEOF
xdotool mousemove 960 400; sleep 1
cap light-desktop

# --- Settings: grouped card (light) + Tab + divider/text cursors ---
setsid markhor-settings --page appearance >/tmp/v020p-$RUN_ID-settings.log 2>&1 &
sleep 2.5
SWID=$(xdotool search --name "^System Settings$" | head -1)
[ -n "$SWID" ] || fail "settings window missing"
cap light-settings-grouped
xdotool windowactivate "$SWID" 2>/dev/null || true
sleep 0.5
# Client at (120,90); sidebar 232 -> divider root x=352.
xdotool mousemove 352 500; sleep 0.6
cursor_is "$SWID" ew-resize settings-divider
xdotool mousemove 220 146; sleep 0.6
cursor_is "$SWID" text settings-search
xdotool mousemove 700 500; sleep 0.6
cursor_is "$SWID" left_ptr settings-content
# Tab x3: field:search -> page:general -> page:appearance (ring).
xdotool key Tab; sleep 0.4
xdotool key Tab; sleep 0.4
xdotool key Tab; sleep 0.6
grep "FOCUS app=settings" /tmp/v020p-$RUN_ID-settings.log | tail -3
[ "$(grep -c 'FOCUS app=settings' /tmp/v020p-$RUN_ID-settings.log)" -ge 3 ] \
    || fail "settings Tab markers missing"
cap light-settings-focus-ring
# Shift+Tab goes back one.
xdotool key shift+Tab; sleep 0.5
LAST=$(grep "FOCUS app=settings" /tmp/v020p-$RUN_ID-settings.log | tail -1)
echo "SETTINGS_SHIFT_TAB_LAST: $LAST"
echo "$LAST" | grep -q "page:general" || fail "shift+Tab did not go back"
echo "TAB_TRAVERSAL_OK app=settings"
# Divider drag widens the sidebar (drag operation keeps ew-resize).
# Drag attempt with retry: a fake-input press occasionally
# misses under Xvfb load (observed ~1 in 3 with the xproof shim);
# the assertion is the end state, not first-try delivery.
DRAG_OK=0
attempt=0
while [ $attempt -lt 3 ]; do
    xdotool mousemove 352 500; sleep 0.6
    xdotool mousedown 1; sleep 0.6
    xdotool mousemove 372 500; sleep 0.5
    xdotool mousemove 392 500; sleep 0.6
    if xprop -id "$SWID" _MARKHOR_CURSOR 2>/dev/null | grep -q '"ew-resize"'; then
        DRAG_OK=1; break
    fi
    xdotool mouseup 1; sleep 0.5
    attempt=$((attempt + 1))
done
[ "$DRAG_OK" -eq 1 ] || fail "settings divider drag cursor never ew-resize"
cursor_is "$SWID" ew-resize settings-divider-drag
xdotool mouseup 1; sleep 0.6
cap light-settings-divider-dragged
i=0
while [ $i -lt 10 ] && ! grep -q "sidebar_width" "$HOME/.config/markhor/settings-ui.toml" 2>/dev/null; do
    sleep 0.5; i=$((i + 1))
done
grep -q "sidebar_width" "$HOME/.config/markhor/settings-ui.toml" \
    || fail "divider drag did not persist sidebar width"
echo "DIVIDER_DRAG_OK app=settings"
pkill -x markhor-setting 2>/dev/null || true; sleep 0.7
rm -f "$HOME/.config/markhor/settings-ui.toml"

# --- Notes: Tab to button, ring, Enter activates, sidebar token ---
setsid env MARKHOR_NOTES_GEOMETRY=160,100,1000,640 markhor-notes \
    >/tmp/v020p-$RUN_ID-notes.log 2>&1 &
sleep 2.5
NWID=$(xdotool search --name "^Notes$" | head -1)
[ -n "$NWID" ] || fail "notes window missing"
cap light-notes-sidebar-300
xdotool windowactivate "$NWID" 2>/dev/null || true
sleep 0.5
xdotool key Tab; sleep 0.4
xdotool key Tab; sleep 0.6
grep "FOCUS app=notes" /tmp/v020p-$RUN_ID-notes.log | tail -2
grep -q "FOCUS app=notes action=field:search" /tmp/v020p-$RUN_ID-notes.log \
    || fail "notes first Tab != field:search"
grep -q "FOCUS app=notes action=folder:new" /tmp/v020p-$RUN_ID-notes.log \
    || fail "notes second Tab != folder:new"
cap light-notes-focus-ring
# Enter activates the focused button (New Folder dialog), Esc closes.
xdotool key Return; sleep 0.8
grep -q "CONTROL_ACTIVATE app=notes action=folder:new" /tmp/v020p-$RUN_ID-notes.log \
    || fail "notes Enter did not activate focused button"
echo "TAB_ACTIVATE_OK app=notes"
cap light-notes-folder-dialog
xdotool key Escape; sleep 0.6
# Shift+Tab back to the search field.
xdotool key shift+Tab; sleep 0.5
LAST=$(grep "FOCUS app=notes" /tmp/v020p-$RUN_ID-notes.log | tail -1)
echo "NOTES_SHIFT_TAB_LAST: $LAST"
echo "$LAST" | grep -q "field:search" || fail "notes shift+Tab did not return to search"
echo "TAB_TRAVERSAL_OK app=notes"
# Sidebar token live reload: 300 -> 420 via metrics.toml.
printf 'notes_sidebar_width = 420\n' > "$HOME/.config/markhor/metrics.toml"
sleep 2
cap light-notes-sidebar-420
rm -f "$HOME/.config/markhor/metrics.toml"
sleep 1.5
pkill -x markhor-notes 2>/dev/null || true; sleep 0.7

# --- Files divider cursor ---
setsid env MARKHOR_FILES_GEOMETRY=140,80,980,620 markhor-files "$HOME" \
    >/tmp/v020p-$RUN_ID-files.log 2>&1 &
sleep 2.5
FWID=$(xdotool search --class Markhor-files | head -1)
[ -n "$FWID" ] || fail "files window missing"
# Sidebar token default 190 -> divider root x=140+190=330.
xdotool mousemove 330 400; sleep 0.6
cursor_is "$FWID" ew-resize files-divider
cap light-files
# Files Tab over sidebar/toolbar controls.
xdotool windowactivate "$FWID" 2>/dev/null || true
sleep 0.4
xdotool key Tab; sleep 0.4
xdotool key Tab; sleep 0.5
grep "FOCUS app=files" /tmp/v020p-$RUN_ID-files.log | tail -2
[ "$(grep -c 'FOCUS app=files' /tmp/v020p-$RUN_ID-files.log)" -ge 2 ] \
    || fail "files Tab markers missing"
echo "TAB_TRAVERSAL_OK app=files"
cap light-files-focus-ring
pkill -x markhor-files 2>/dev/null || true; sleep 0.7

# --- Maps drag-area cursor (move) ---
setsid env MARKHOR_MAPS_GEOMETRY=120,80,980,640 markhor-maps \
    >/tmp/v020p-$RUN_ID-maps.log 2>&1 &
sleep 2
MWID=$(xdotool search --name "^Maps$" | head -1)
[ -n "$MWID" ] || fail "maps window missing"
# Busy (wait) while tiles are in flight is correct; poll until
# the fetch settles and the drag-area move cursor shows.
i=0
while [ $i -lt 60 ]; do
    xdotool mousemove 700 500; sleep 0.5
    if xprop -id "$MWID" _MARKHOR_CURSOR 2>/dev/null | grep -q '"move"'; then
        break
    fi
    xdotool mousemove 702 500; sleep 0.2
    i=$((i + 1))
done
cursor_is "$MWID" move maps-drag-area
cap light-maps
pkill -x markhor-maps 2>/dev/null || true; sleep 0.7

# --- Store busy cursor while catalogue loads ---
setsid env MARKHOR_STORE_GEOMETRY=110,70,980,620 markhor-store \
    >/tmp/v020p-$RUN_ID-store.log 2>&1 &
sleep 0.3
STWID=$(xdotool search --name "^Markhor Store$" | head -1)
BUSY_OK=0
i=0
while [ $i -lt 40 ]; do
    if [ -n "$STWID" ]; then
        # Wiggle: a warp to the same coords emits no MotionNotify.
        xdotool mousemove $((700 + i % 3)) 400; sleep 0.25
        if xprop -id "$STWID" _MARKHOR_CURSOR 2>/dev/null | grep -q '"wait"'; then
            BUSY_OK=1; break
        fi
    else
        STWID=$(xdotool search --name "^Markhor Store$" | head -1)
        sleep 0.25
    fi
    i=$((i + 1))
done
[ "$BUSY_OK" -eq 1 ] || fail "store busy (wait) cursor never sampled during load"
echo "CURSOR_OK store-busy=wait"
sleep 3
cap light-store
pkill -x markhor-store 2>/dev/null || true; sleep 0.7

# --- Settings grouped card (dark) + motion page ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2.5
setsid markhor-settings --page appearance >/dev/null 2>&1 &
sleep 2.5
cap dark-settings-grouped
pkill -x markhor-setting 2>/dev/null || true; sleep 0.7
setsid markhor-settings --page motion >/dev/null 2>&1 &
sleep 2.5
cap dark-settings-motion-grouped
pkill -x markhor-setting 2>/dev/null || true; sleep 0.7
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 1.5
setsid markhor-settings --page battery >/dev/null 2>&1 &
sleep 2.5
cap light-settings-battery-grouped
pkill -x markhor-setting 2>/dev/null || true; sleep 0.6

# --- Audit census + pixel assertions ---
sh scripts/audit-hardcoded.sh > /tmp/v020p-$RUN_ID-audit.txt 2>&1 \
    || fail "hardcoded audit failed"
grep -E "AUDIT_SIDEBAR|AUDIT_FOCUS|AUDIT_HARDCODED_OK" /tmp/v020p-$RUN_ID-audit.txt
python3 - <<'PYEOF'
from PIL import Image
OUT = "docs/screenshots/v0.0.20"

def img(name):
    return Image.open(f"{OUT}/{name}.png").convert("RGB")

def diff(a, b, box, thr=24):
    ia, ib = img(a).crop(box), img(b).crop(box)
    pa, pb = list(ia.getdata()), list(ib.getdata())
    return sum(1 for x, y in zip(pa, pb)
               if abs(x[0]-y[0]) + abs(x[1]-y[1]) + abs(x[2]-y[2]) > thr)

# Notes sidebar 300->420: band x 480..560 (client 320..400) flips
# from editor background to sidebar surface.
d = diff("light-notes-sidebar-300", "light-notes-sidebar-420", (480, 200, 560, 600), thr=8)
print(f"SIDEBAR_TOKEN_PIXELS diff={d}")
assert d > 2000, "notes sidebar did not widen on token live reload"
print("SIDEBAR_TOKEN_LIVE_OK")

# Settings focus ring: accent ink around the Appearance sidebar
# row vs the no-focus grouped capture (row ~client y 110..136,
# root 120+8..120+224, 90+107..90+139).
box = (124, 193, 348, 233)
d = diff("light-settings-grouped", "light-settings-focus-ring", box)
print(f"FOCUS_RING_PIXELS diff={d}")
assert d > 100, "settings focus ring not visible"
print("FOCUS_RING_OK")

# Grouped card: content card surface differs from page background
# at the card interior corner (client 256+8, 56 -> root 384,146)
# vs just above the card (root 384,132).
for name in ("light-settings-grouped", "dark-settings-grouped"):
    im = img(name)
    inside = im.getpixel((700, 650))
    above = im.getpixel((700, 120))
    print(f"GROUPED_CARD {name} inside={inside} above={above}")
    assert inside != above, f"{name}: grouped card surface == page background"
print("GROUPED_CARD_OK")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V020_PROOF_OK"
