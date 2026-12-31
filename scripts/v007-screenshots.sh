#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.7 screenshot set: the polish proofs. Captures the composited
# screen through the ovdump example (GetImage on the overlay window —
# xwd mis-parses the overlay header and invents black borders).
# Also records content-window bounds into exclusions.json for the
# broken-spaces audit (terminal interiors / browser pages / Mission
# Control thumbnails are legitimate pure regions).
set -e
cd "$(dirname "$0")/.."
ROOT=$(pwd)
BIN="$ROOT/target/debug"
OUT="docs/screenshots/v0.0.7"
mkdir -p "$OUT"
export HOME=/tmp/markhor-v7-home
rm -rf "$HOME"; mkdir -p "$HOME/.config/markhor" "$HOME/Pictures" "$HOME/ffprofile"
# Theme::load merges the file over the builtin theme, so the
# fixture only needs the wallpaper path (all v0.0.7 tokens default).
printf 'wallpaper = "%s/Pictures/wallpaper.png"\n' "$HOME" > "$HOME/.config/markhor/theme.toml"
cat > "$HOME/page.html" <<'HTML'
<!doctype html><title>Markhor local page</title>
<body style="font-family:sans-serif;background:#fdfdf8;color:#222">
<h1>Markhor v0.0.7 local test page</h1><p>Loaded from disk, no network.</p></body>
HTML
if [ ! -f "$HOME/Pictures/wallpaper.png" ]; then
    python3 -c "
from PIL import Image
im = Image.new('RGB', (64, 64))
px = im.load()
for y in range(64):
    for x in range(64):
        px[x, y] = (120 + x, 90 + y // 2, 190 - x // 2)
im = im.resize((1920, 1080), Image.BILINEAR)
im.save('$HOME/Pictures/wallpaper.png')"
fi

DISPLAY=:91; export DISPLAY
Xvfb :91 -screen 0 1920x1080x24 >/tmp/markhor-v7-xvfb.log 2>&1 &
XPID=$!
sleep 2
cleanup() { kill $XPID 2>/dev/null; for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-widgets markhor-settings markhor-control markhor-files markhor-lock markhor-theme; do pkill -x "$(printf %.15s "$p")" 2>/dev/null; done; pkill -x xfce4-terminal 2>/dev/null; pkill -x mousepad 2>/dev/null; pkill -f "tools/firefox" 2>/dev/null; true; }
trap cleanup EXIT
dbus-daemon --session --fork --print-address=1 > "$HOME/dbus.addr" 2>/dev/null || true
DBUS_SESSION_BUS_ADDRESS=$(cat "$HOME/dbus.addr"); export DBUS_SESSION_BUS_ADDRESS
PATH="$ROOT/tools/firefox:$BIN:$PATH"; export PATH

shot() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
    [ -n "$_ov" ] || { echo "V007_FAIL: no compositor overlay for shot $1"; exit 1; }
    OV_ID="$_ov" OV_W="$2" OV_H="$3" OV_OUT=/tmp/markhor-v7-ov.rgb \
        "$BIN/examples/ovdump" >/dev/null 2>&1 \
        || { echo "V007_FAIL: ovdump failed for shot $1"; exit 1; }
    python3 - "/tmp/markhor-v7-ov.rgb" "$OUT/$1" "$2" "$3" <<'PYEOF'
import sys
from PIL import Image
raw, out = sys.argv[1], sys.argv[2]
w, h = int(sys.argv[3]), int(sys.argv[4])
d = open(raw, 'rb').read()
im = Image.new('RGB', (w, h)); px = im.load()
for y in range(h):
    for x in range(w):
        o = (y*w+x)*4; b, g, r = d[o], d[o+1], d[o+2]; px[x, y] = (r, g, b)
im.save(out)
PYEOF
    echo "SHOT: $OUT/$1"
}
wait_name() {
    _i=0
    while [ $_i -lt "$2" ]; do
        for _cand in $(xdotool search --name "$1" 2>/dev/null); do
            if xwininfo -id "$_cand" 2>/dev/null | grep -q "IsViewable"; then echo "$_cand"; return 0; fi
        done
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
wait_class() {
    _i=0
    while [ $_i -lt "$2" ]; do
        for _cand in $(xdotool search --class "$1" 2>/dev/null); do
            if xwininfo -id "$_cand" 2>/dev/null | grep -q "IsViewable"; then echo "$_cand"; return 0; fi
        done
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
geom_of() { # geom_of <wid> -> "x y w h" (padded to the frame)
    xwininfo -id "$1" 2>/dev/null | awk '
        /Absolute upper-left X:/ {x=$4} /Absolute upper-left Y:/ {y=$4}
        /Width:/ {w=$2} /Height:/ {h=$2}
        END {print (x-14), (y-40), (w+28), (h+52)}'
}
EXCL=/tmp/markhor-v7-excl.txt; : > "$EXCL"
exclude() { # exclude <file> <wid>
    g=$(geom_of "$2"); [ -n "$g" ] && echo "$1 $g" >> "$EXCL"
}

start_session() {
    # markhor-session supervises and spawns every component incl. markhor-wm.
    "$BIN/markhor-session" >"/tmp/markhor-v7-session-${1:-x}.log" 2>&1 &
    sleep 5
}
stop_session() {
    # Kill components BY NAME (v006's proven pattern): markhor-session
    # spawns them with bare argv[0], so a path pattern misses them
    # and the old WM keeps the root redirect into the next session
    # (proven: session-2 MC saw wins=1 — the stacked-WM bug).
    sleep 1
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-widgets markhor-settings markhor-control markhor-files markhor-lock markhor-search markhor-theme; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    pkill -x xfce4-terminal 2>/dev/null || true
    pkill -x mousepad 2>/dev/null || true
    pkill -f "tools/firefox" 2>/dev/null || true
    pkill -x firefox 2>/dev/null || true
    sleep 1
}

# ---- Session 1 (1920x1080): desktop, panel names, frosted surfaces
start_session s1
xfce4-terminal >/tmp/markhor-v7-term.log 2>&1 &
TWID=$(wait_name "Terminal" 40) || { echo "V007_FAIL: terminal never mapped"; exit 1; }
sleep 1
shot desktop-1920x1080.png 1920 1080
exclude desktop-1920x1080.png "$TWID"
exclude spotlight.png "$TWID"
exclude launchpad.png "$TWID"
exclude control-center.png "$TWID"
exclude notification-center.png "$TWID"
exclude firefox-1920x1080.png "$TWID"
markhorctl launcher launchpad; sleep 2
shot launchpad.png 1920 1080
markhorctl launcher launchpad; sleep 1
markhorctl launcher spotlight; sleep 1
xdotool type "2+3*4"; sleep 1
shot spotlight.png 1920 1080
xdotool key Escape; sleep 1
markhor-control gui >/tmp/markhor-v7-cc.log 2>&1 & sleep 2
shot control-center.png 1920 1080
pkill -x markhor-control 2>/dev/null || true; sleep 1
notify-send "Build finished" "Markhor v0.0.7 frost check" ; sleep 2
markhorctl notify center; sleep 2
shot notification-center.png 1920 1080
markhorctl notify center; sleep 1
# Firefox: panel must show the resolved name "Firefox".
MOZ_ENABLE_WAYLAND=0 firefox --profile "$HOME/ffprofile" --no-remote "file://$HOME/page.html" >/tmp/markhor-v7-ff.log 2>&1 &
FWID=$(wait_class "firefox" 60) || { echo "V007_FAIL: firefox never mapped"; exit 1; }
sleep 3
shot firefox-1920x1080.png 1920 1080
exclude firefox-1920x1080.png "$FWID"
stop_session

# Panel crops (item 1 close-ups) from the two full frames.
python3 - <<'PY'
from PIL import Image
for src, dst in [("docs/screenshots/v0.0.7/desktop-1920x1080.png", "docs/screenshots/v0.0.7/panel-terminal.png"),
                 ("docs/screenshots/v0.0.7/firefox-1920x1080.png", "docs/screenshots/v0.0.7/panel-firefox.png")]:
    Image.open(src).crop((0, 0, 700, 30)).save(dst)
print("CROPS_OK")
PY

# ---- Session 2: Mission Deck with three real apps ---------------
start_session s2mc
xfce4-terminal >/tmp/markhor-v7-term2.log 2>&1 &
wait_name "Terminal" 40 >/dev/null || { echo "V007_FAIL: mc terminal"; exit 1; }
mousepad >/tmp/markhor-v7-mp.log 2>&1 &
wait_name "Mousepad|Untitled" 40 >/dev/null || true
"$BIN/markhor-settings" >/tmp/markhor-v7-set2.log 2>&1 &
wait_name "markhor-settings|Settings" 40 >/dev/null || true
sleep 2
markhorctl wm mission-control; sleep 3
shot mission-control.png 1920 1080
# The tile grid holds live thumbnails (incl. the terminal's): content.
echo "mission-control.png 200 120 1520 700" >> "$EXCL"
markhorctl wm mission-control; sleep 1
stop_session

# ---- Session 3: Settings Appearance (full names) -------------------
start_session s3set
"$BIN/markhor-settings" >/tmp/markhor-v7-set.log 2>&1 &
wait_name "markhor-settings|Settings" 40 >/dev/null || true
sleep 2
shot settings-appearance.png 1920 1080
# Motion page too (addendum 2 controls): click the second sidebar
# row (Motion & Animation). Window opens at (60,60); rows start at
# content y=76 with 34px pitch below the 28px titlebar.
SWID=$(xdotool search --name "markhor-settings|Settings" | head -1)
xdotool windowactivate "$SWID" 2>/dev/null || true
sleep 1
xdotool mousemove 170 177 click 1
sleep 1
shot settings-motion.png 1920 1080
stop_session

# ---- Session 4: lock screen over a live session --------------------
start_session s4lock
"$BIN/markhor-lock" >/tmp/markhor-v7-lock.log 2>&1 &
wait_name "markhor-lock" 20 >/dev/null || { echo "V007_FAIL: lock never mapped"; tail -3 /tmp/markhor-v7-lock.log; exit 1; }
sleep 2
shot lock-screen.png 1920 1080
pkill -x markhor-lock 2>/dev/null || true
sleep 1
stop_session

# ---- Smaller desktops (own Xvfb sizes) ------------------------------
kill $XPID 2>/dev/null || true
sleep 1
for SIZE in "92 1280 800" "93 1024 640"; do
    set -- $SIZE
    DISPLAY=:$1; export DISPLAY
    Xvfb :$1 -screen 0 $2x$3x24 >/tmp/markhor-v7-xvfb-$1.log 2>&1 &
    XPID=$!
    sleep 2
    start_session small$1
    xfce4-terminal >/tmp/markhor-v7-term-$1.log 2>&1 &
    TWID=$(wait_name "Terminal" 40) || { echo "V007_FAIL: small terminal"; exit 1; }
    sleep 1
    shot "desktop-$2x$3.png" $2 $3
    exclude "desktop-$2x$3.png" "$TWID"
    stop_session
    kill $XPID 2>/dev/null || true
    sleep 1
done
DISPLAY=:91; export DISPLAY

# Exclusions JSON for the broken-spaces audit.
python3 - "$EXCL" "$OUT/exclusions.json" <<'PY'
import json, sys
excl = {}
for line in open(sys.argv[1]):
    parts = line.split()
    if len(parts) == 5:
        excl.setdefault(parts[0], []).append([int(v) for v in parts[1:]])
json.dump(excl, open(sys.argv[2], "w"), indent=1)
print("EXCLUSIONS_OK", sum(len(v) for v in excl.values()))
PY
echo "V007_SCREENSHOTS_OK"
