#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# menus-new-proof.sh — item I coverage proof for the nine apps
# that gained a shared markhor-appkit context menu in v0.0.11
# (Calculator, Clock, Calendar, Preview, Maps, Fonts, Player,
# Voice Notes, Weather). Each app runs standalone on :97 with a
# fixed geometry; the script right-clicks the content row, checks
# the menu opened (MENU log line), screenshots it into
# docs/screenshots/v0.0.11/menu-<app>.png, clicks one real action
# and checks its log line. Every action does something real:
# Copy writes the X clipboard, Add Pin persists a pin, Refresh
# re-fetches.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p docs/screenshots/v0.0.11

export HOME=/tmp/markhor-menus-home
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/memos" "$HOME/.local/share/markhor" "$HOME/menu-proof"
TODAY=$(date +%F)
# Calendar: one event today, 14:00-15:00.
printf '{"events":[{"id":"evt-menu","title":"Menu Proof","date":"%s","start":"14:00","end":"15:00","notes":""}]}' "$TODAY" > "$HOME/.local/share/markhor/calendar.json"
# Voice Notes: one real 0.5 s WAV.
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=0.5" -ar 8000 "$HOME/.local/share/markhor/memos/memo-test.wav"
# Preview: one image, alone in its directory (no prev/next).
python3 -c "from PIL import Image; Image.new('RGB', (400, 300), (70, 130, 200)).save('$HOME/menu-proof/shot.png')"
# Player: a 30 s video (still playing when the menu opens, so the
# menu shape is deterministic: Pause / Stop / Copy File Path).
ffmpeg -y -loglevel error -f lavfi -i "testsrc=duration=30:size=320x240:rate=10" -pix_fmt yuv420p "$HOME/menu-proof/clip.mp4"

for p in markhor-calculator markhor-clock markhor-calendar markhor-preview markhor-maps markhor-fonts markhor-player markhor-voicememos markhor-weather; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb :97 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=:97
export XDG_RUNTIME_DIR=/tmp/markhor-menus-run
mkdir -p "$XDG_RUNTIME_DIR"

cap() {
    DISPLAY=:97 RD_OUT="/tmp/menus-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 -c "
from PIL import Image
d = open('/tmp/menus-$1.rgb', 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save('docs/screenshots/v0.0.11/menu-$1.png')
"
}
# Menu row geometry: the menu opens with its card top-left at the
# click point; row i centre = click + (40, 18 + 26*i), except a
# separator row costs 9 px instead of 26.

# ---------- Calculator: type 2+2 on the pad, copy the result ----------
setsid env MARKHOR_CALCULATOR_GEOMETRY=160,90,620,520 target/debug/markhor-calculator >/tmp/menus-calc.log 2>&1 &
sleep 2
grep -q "CALCULATOR_READY" /tmp/menus-calc.log || { echo "MENUS_FAIL: calculator not ready"; cat /tmp/menus-calc.log; exit 1; }
xdotool mousemove 271 450 click 1; sleep 0.3   # "2"
xdotool mousemove 401 450 click 1; sleep 0.3   # "+"
xdotool mousemove 271 450 click 1; sleep 0.3   # "2"
xdotool mousemove 433 503 click 1; sleep 0.5   # "=" (centre of the wide key)
# Right-click the display (window-rel 100,60 -> root 260,150).
xdotool mousemove 260 150 click 3
sleep 1
grep -q "CALCULATOR_MENU kind=display" /tmp/menus-calc.log || { echo "MENUS_FAIL: calculator menu did not open"; cat /tmp/menus-calc.log; exit 1; }
cap calculator
xdotool mousemove 300 168 click 1   # Copy Result (row 0)
sleep 0.7
grep -q "CALCULATOR_COPY kind=result value=4" /tmp/menus-calc.log || { echo "MENUS_FAIL: calculator copy"; cat /tmp/menus-calc.log; exit 1; }
echo "MENUS_CALCULATOR_OK"
pkill -x markhor-calcula 2>/dev/null || true
sleep 0.5

# ---------- Clock: city row -> Copy Time ----------
setsid env MARKHOR_CLOCK_GEOMETRY=160,90,720,560 target/debug/markhor-clock >/tmp/menus-clock.log 2>&1 &
sleep 2
grep -q "CLOCK_READY" /tmp/menus-clock.log || { echo "MENUS_FAIL: clock not ready"; cat /tmp/menus-clock.log; exit 1; }
xdotool mousemove 260 362 click 3   # city row 0 (window-rel 100,272)
sleep 1
grep -q "CLOCK_MENU kind=city idx=0" /tmp/menus-clock.log || { echo "MENUS_FAIL: clock menu did not open"; cat /tmp/menus-clock.log; exit 1; }
cap clock
xdotool mousemove 300 380 click 1   # Copy Time (row 0)
sleep 0.7
grep -q "CLOCK_COPY kind=time" /tmp/menus-clock.log || { echo "MENUS_FAIL: clock copy"; cat /tmp/menus-clock.log; exit 1; }
echo "MENUS_CLOCK_OK"
pkill -x markhor-clock 2>/dev/null || true
sleep 0.5

# ---------- Calendar: event row -> Copy Title ----------
setsid env MARKHOR_CALENDAR_GEOMETRY=120,80,900,580 target/debug/markhor-calendar >/tmp/menus-cal.log 2>&1 &
sleep 2
grep -q "CALENDAR_READY" /tmp/menus-cal.log || { echo "MENUS_FAIL: calendar not ready"; cat /tmp/menus-cal.log; exit 1; }
xdotool mousemove 620 160 click 3   # event row (window-rel 500,80)
sleep 1
grep -q "CALENDAR_MENU kind=event" /tmp/menus-cal.log || { echo "MENUS_FAIL: calendar menu did not open"; cat /tmp/menus-cal.log; exit 1; }
cap calendar
xdotool mousemove 660 204 click 1   # Copy Title (row 1)
sleep 0.7
grep -q "CALENDAR_COPY kind=title" /tmp/menus-cal.log || { echo "MENUS_FAIL: calendar copy"; cat /tmp/menus-cal.log; exit 1; }
echo "MENUS_CALENDAR_OK"
pkill -x markhor-calenda 2>/dev/null || true
sleep 0.5

# ---------- Preview: canvas -> Copy File Path ----------
setsid env MARKHOR_PREVIEW_GEOMETRY=180,100,860,600 target/debug/markhor-preview "$HOME/menu-proof/shot.png" >/tmp/menus-preview.log 2>&1 &
sleep 2
grep -q "PREVIEW_READY" /tmp/menus-preview.log || { echo "MENUS_FAIL: preview not ready"; cat /tmp/menus-preview.log; exit 1; }
xdotool mousemove 580 400 click 3   # canvas (window-rel 400,300)
sleep 1
grep -q "PREVIEW_MENU" /tmp/menus-preview.log || { echo "MENUS_FAIL: preview menu did not open"; cat /tmp/menus-preview.log; exit 1; }
cap preview
xdotool mousemove 620 418 click 1   # Copy File Path (row 0)
sleep 0.7
grep -q "PREVIEW_COPY kind=path" /tmp/menus-preview.log || { echo "MENUS_FAIL: preview copy"; cat /tmp/menus-preview.log; exit 1; }
echo "MENUS_PREVIEW_OK"
pkill -x markhor-preview 2>/dev/null || true
sleep 0.5

# ---------- Maps: map area -> Add Pin Here (persists) ----------
setsid env MARKHOR_MAPS_GEOMETRY=120,80,980,640 target/debug/markhor-maps >/tmp/menus-maps.log 2>&1 &
sleep 2
grep -q "MAPS_READY" /tmp/menus-maps.log || { echo "MENUS_FAIL: maps not ready"; cat /tmp/menus-maps.log; exit 1; }
xdotool mousemove 620 380 click 3   # map area (window-rel 500,300)
sleep 1
grep -q "MAPS_MENU" /tmp/menus-maps.log || { echo "MENUS_FAIL: maps menu did not open"; cat /tmp/menus-maps.log; exit 1; }
cap maps
xdotool mousemove 660 398 click 1   # Add Pin Here (row 0)
sleep 0.7
grep -q "MAPS_PIN_ADD" /tmp/menus-maps.log || { echo "MENUS_FAIL: maps pin"; cat /tmp/menus-maps.log; exit 1; }
python3 -c "import json; d=json.load(open('$HOME/.local/share/markhor/maps.json')); assert len(d['pins'])==1, d" || { echo "MENUS_FAIL: pin not persisted"; cat "$HOME/.local/share/markhor/maps.json"; exit 1; }
echo "MENUS_MAPS_OK"
pkill -x markhor-maps 2>/dev/null || true
sleep 0.5

# ---------- Fonts: family row -> Copy Family Name ----------
setsid env MARKHOR_FONTS_GEOMETRY=150,100,900,580 target/debug/markhor-fonts >/tmp/menus-fonts.log 2>&1 &
sleep 2
grep -q "FONTS_READY" /tmp/menus-fonts.log || { echo "MENUS_FAIL: fonts not ready"; cat /tmp/menus-fonts.log; exit 1; }
xdotool mousemove 250 157 click 3   # family row 0 (window-rel 100,57)
sleep 1
grep -q "FONTS_MENU idx=0" /tmp/menus-fonts.log || { echo "MENUS_FAIL: fonts menu did not open"; cat /tmp/menus-fonts.log; exit 1; }
cap fonts
xdotool mousemove 290 175 click 1   # Copy Family Name (row 0)
sleep 0.7
grep -q "FONTS_COPY kind=family" /tmp/menus-fonts.log || { echo "MENUS_FAIL: fonts copy"; cat /tmp/menus-fonts.log; exit 1; }
echo "MENUS_FONTS_OK"
pkill -x markhor-fonts 2>/dev/null || true
sleep 0.5

# ---------- Player: empty area -> Copy File Path (row 3) ----------
# The ffplay window opens centred and would cover the transport
# area, so click the empty bottom of the control window instead.
setsid env MARKHOR_PLAYER_GEOMETRY=160,100,720,420 target/debug/markhor-player "$HOME/menu-proof/clip.mp4" >/tmp/menus-player.log 2>&1 &
sleep 3
grep -q "PLAYER_READY" /tmp/menus-player.log || { echo "MENUS_FAIL: player not ready"; cat /tmp/menus-player.log; exit 1; }
xdotool mousemove 260 480 click 3   # empty area (window-rel 100,380)
sleep 1
grep -q "PLAYER_MENU" /tmp/menus-player.log || { echo "MENUS_FAIL: player menu did not open"; cat /tmp/menus-player.log; exit 1; }
cap player
# Menu while playing: Pause / Stop / sep / Copy File Path -> row 3.
xdotool mousemove 300 559 click 1
sleep 0.7
grep -q "PLAYER_COPY kind=path" /tmp/menus-player.log || { echo "MENUS_FAIL: player copy"; cat /tmp/menus-player.log; exit 1; }
echo "MENUS_PLAYER_OK"
pkill -x markhor-player 2>/dev/null || true
pkill -x ffplay 2>/dev/null || true
sleep 0.5

# ---------- Voice Notes: memo row -> Copy File Path (row 1) ----------
setsid env MARKHOR_VOICEMEMOS_GEOMETRY=170,110,760,540 target/debug/markhor-voicememos >/tmp/menus-memos.log 2>&1 &
sleep 2
grep -q "VOICEMEMOS_READY" /tmp/menus-memos.log || { echo "MENUS_FAIL: voicememos not ready"; cat /tmp/menus-memos.log; exit 1; }
xdotool mousemove 270 282 click 3   # memo row 0 (window-rel 100,172)
sleep 1
grep -q "VOICEMEMOS_MENU idx=0" /tmp/menus-memos.log || { echo "MENUS_FAIL: voicememos menu did not open"; cat /tmp/menus-memos.log; exit 1; }
cap voicememos
xdotool mousemove 310 326 click 1   # Copy File Path (row 1)
sleep 0.7
grep -q "VOICEMEMOS_COPY kind=path" /tmp/menus-memos.log || { echo "MENUS_FAIL: voicememos copy"; cat /tmp/menus-memos.log; exit 1; }
echo "MENUS_VOICEMEMOS_OK"
pkill -x markhor-voiceme 2>/dev/null || true
sleep 0.5

# ---------- Weather: place row -> Refresh ----------
setsid env MARKHOR_WEATHER_GEOMETRY=140,80,900,600 target/debug/markhor-weather >/tmp/menus-weather.log 2>&1 &
sleep 3
grep -q "WEATHER_READY" /tmp/menus-weather.log || { echo "MENUS_FAIL: weather not ready"; cat /tmp/menus-weather.log; exit 1; }
xdotool mousemove 240 139 click 3   # place row 0 (window-rel 100,59)
sleep 1
grep -q "WEATHER_MENU idx=0" /tmp/menus-weather.log || { echo "MENUS_FAIL: weather menu did not open"; cat /tmp/menus-weather.log; exit 1; }
cap weather
xdotool mousemove 280 157 click 1   # Refresh (row 0)
sleep 0.7
grep -q "WEATHER_MENU_ACTION action=ctx:refresh" /tmp/menus-weather.log || { echo "MENUS_FAIL: weather refresh"; cat /tmp/menus-weather.log; exit 1; }
echo "MENUS_WEATHER_OK"
pkill -x markhor-weather 2>/dev/null || true
sleep 0.5

kill $_XV 2>/dev/null || true
echo "MENUS_NEW_PROOF_OK"
