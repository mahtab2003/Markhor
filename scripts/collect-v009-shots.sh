#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# collect-v009-shots.sh — per-app screenshots for v0.0.9 into
# docs/screenshots/v0.0.9/. Each app runs standalone under Xvfb
# with a seeded scratch HOME and an explicit geometry; the saved
# PNG is cropped to the app window so the broken-spaces audit
# measures the app surface, not the black Xvfb root around it.
set -e
cd "$(dirname "$0")/.."
export HOME=/tmp/nxapp-home
mkdir -p docs/screenshots/v0.0.9 "$HOME/Pictures" "$HOME/Music" \
    "$HOME/.config/markhor" "$HOME/.local/share/markhor"
# Seed data (idempotent): photos, tones, one note, today's
# reminder + calendar event, full widget set.
[ -f "$HOME/Pictures/p1.png" ] || python3 -c "
from PIL import Image
g = Image.linear_gradient('L').resize((640, 420)).convert('RGB')
g.save('$HOME/Pictures/p1.png'); g.save('$HOME/Pictures/p2.jpg')"
rm -f "$HOME/Music/tone1.mp3"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=30" -metadata title="Daily Driver Tone" -metadata artist="Markhor Test Ensemble" -metadata album="Gate Fixtures" "$HOME/Music/tone1.mp3"
# Two configured weather locations + seeded last-good caches (item 4).
cat > "$HOME/.config/markhor/weather.toml" <<'WVEOF'
locations = [ { name = "Lahore", lat = 31.55, lon = 74.34 }, { name = "Karachi", lat = 24.86, lon = 67.0 } ]
WVEOF
mkdir -p "$HOME/.cache/markhor"
NOW=$(date +%s)
printf '{"fetched_at": %s, "data": {"current": {"temperature_2m": 21.5, "weather_code": 3}}}' "$NOW" > "$HOME/.cache/markhor/weather-Lahore.json"
printf '{"fetched_at": %s, "data": {"current": {"temperature_2m": 29.0, "weather_code": 0}}}' "$NOW" > "$HOME/.cache/markhor/weather-Karachi.json"
printf 'widgets = ["clock", "calendar", "weather", "reminders", "upnext"]\n' > "$HOME/.config/markhor/widgets.toml"
TODAY=$(date +%F)
cat > "$HOME/.local/share/markhor/reminders.json" <<EOF
{"items": [
  {"id": "r1", "title": "Water the plants", "due_date": "$TODAY", "due_time": "18:00", "done": false, "notified": false, "list": "Reminders"},
  {"id": "r2", "title": "Finished thing", "due_date": "$TODAY", "due_time": "08:00", "done": true, "notified": true, "list": "Reminders"}
]}
EOF
cat > "$HOME/.local/share/markhor/calendar.json" <<EOF
{"events": [
  {"id": "e1", "title": "Design review", "date": "$TODAY", "start": "23:15", "end": "23:45", "notes": ""},
  {"id": "e2", "title": "Dentist", "date": "$TODAY", "start": "09:30", "end": "10:00", "notes": ""}
]}
EOF
mkdir -p "$HOME/.local/share/markhor/notes"
printf '# Shopping List\n\nMilk, eggs, flour\n' > "$HOME/.local/share/markhor/notes/Shopping List.md"

capture() { # capture <out-name> <crop x,y,w,h>
    DISPLAY=:91 RD_OUT="/tmp/shot-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 - "/tmp/shot-$1.rgb" "docs/screenshots/v0.0.9/$1.png" "$2" <<'PYEOF'
import sys
from PIL import Image
raw, out, crop = sys.argv[1], sys.argv[2], sys.argv[3]
d = open(raw, 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
x, y, w, h = (int(v) for v in crop.split(','))
img.crop((x, y, x + w, y + h)).save(out)
PYEOF
}

run_app() { # run_app <out-name> <wait> <crop> <command...>
    _out=$1; _wait=$2; _crop=$3; shift 3
    Xvfb :91 -screen 0 1280x800x24 >/dev/null 2>&1 &
    _xv=$!
    sleep 1
    DISPLAY=:91 "$@" >"/tmp/shot-$_out.log" 2>&1 &
    _app=$!
    sleep "$_wait"
    capture "$_out" "$_crop"
    kill $_app 2>/dev/null || true
    kill $_xv 2>/dev/null || true
    sleep 0.3
    echo "shot $_out: $(head -1 /tmp/shot-$_out.log)"
}

G="140,90"
run_app notes 3 "$G,880,560" env MARKHOR_NOTES_GEOMETRY=140,90,880,560 target/debug/markhor-notes
run_app calendar 3 "$G,900,580" env MARKHOR_CALENDAR_GEOMETRY=140,90,900,580 target/debug/markhor-calendar
run_app reminders 3 "$G,860,600" env MARKHOR_REMINDERS_GEOMETRY=140,90,860,600 target/debug/markhor-reminders
run_app photos 4 "$G,980,620" env MARKHOR_PHOTOS_GEOMETRY=140,90,980,620 target/debug/markhor-photos
run_app music 3 "$G,900,580" env MARKHOR_MUSIC_GEOMETRY=140,90,900,580 target/debug/markhor-music
run_app store 6 "$G,980,620" env MARKHOR_STORE_GEOMETRY=140,90,980,620 target/debug/markhor-store
run_app calculator 3 "$G,620,520" env MARKHOR_CALCULATOR_GEOMETRY=140,90,620,520 target/debug/markhor-calculator
run_app clock 3 "$G,720,560" env MARKHOR_CLOCK_GEOMETRY=140,90,720,560 target/debug/markhor-clock
run_app weather 8 "$G,900,600" env MARKHOR_WEATHER_GEOMETRY=140,90,900,600 target/debug/markhor-weather
run_app preview 3 "$G,860,600" env MARKHOR_PREVIEW_GEOMETRY=140,90,860,600 target/debug/markhor-preview "$HOME/Pictures/p1.png"
run_app screenshot 3 "200,160,520,340" target/debug/markhor-screenshot
run_app widgets 4 "1004,32,272,760" target/debug/markhor-widgets
# Files in all three views (view persisted in files-ui.toml).
for view in icon column gallery; do
    printf 'sidebar_width = 190\nview = "%s"\n' "$view" > "$HOME/.config/markhor/files-ui.toml"
    run_app "files-$view" 3 "$G,980,620" env MARKHOR_FILES_GEOMETRY=140,90,980,620 target/debug/markhor-files "$HOME/Pictures"
done
# --- Session shots (v0.0.9): Settings pages, Markpad long names
# + category glyphs, shadow zooms. Full session on :92 with the
# compositor overlay capture (same recipe as the proofs).
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/nxlong1.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Super Long Racing Game Championship Deluxe Edition
Exec=/bin/true
Icon=definitely-not-a-real-icon-name
Terminal=false
Categories=Game;
EOF
cat > "$HOME/.local/share/applications/nxlong2.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Openbox Configuration Manager And Theme Studio
Exec=/bin/true
Icon=also-not-a-real-icon
Terminal=false
Categories=Settings;
EOF
cat > "$HOME/.local/share/applications/nxlong3.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Advanced Scientific Data Visualisation Workbench
Exec=/bin/true
Icon=no-such-icon-anywhere
Terminal=false
Categories=Science;
EOF
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb :92 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=:92
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
export PATH="$PWD/target/debug:$PATH"
export XDG_RUNTIME_DIR=/tmp/markhor-collect-run
mkdir -p "$XDG_RUNTIME_DIR"
markhor-session >/tmp/markhor-collect-session.log 2>&1 &
sleep 6
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
sshot() {
    OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT="/tmp/collect-$1.rgb" target/debug/examples/ovdump >/dev/null 2>&1
    python3 - "/tmp/collect-$1.rgb" "docs/screenshots/v0.0.9/$1.png" <<'PYEOF'
import sys
from PIL import Image
d = open(sys.argv[1], 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save(sys.argv[2])
PYEOF
    echo "sshot $1"
}
for page in appearance displays desktop-dock notifications spotlight lockscreen; do
    setsid target/debug/markhor-settings --page "$page" >/dev/null 2>&1 &
    sleep 3
    sshot "settings-$page"
    pkill -x markhor-setting 2>/dev/null || true
    sleep 1
done
markhorctl launcher launchpad >/dev/null
sleep 4
sshot launchpad-names
markhorctl launcher launchpad >/dev/null
sleep 1
setsid target/debug/markhor-calculator >/dev/null 2>&1 &
sleep 3
sshot shadow-full
xdotool mousemove 14 14 click 1
sleep 2
sshot shadow-menu-full
python3 - <<'PYEOF'
from PIL import Image
full = Image.open('docs/screenshots/v0.0.9/shadow-full.png')
full.crop((150, 90, 430, 300)).resize((560, 420), Image.LANCZOS).save('docs/screenshots/v0.0.9/shadow-window.png')
full.crop((430, 690, 850, 800)).resize((840, 220), Image.LANCZOS).save('docs/screenshots/v0.0.9/shadow-dock.png')
menu = Image.open('docs/screenshots/v0.0.9/shadow-menu-full.png')
menu.crop((0, 24, 300, 300)).resize((600, 552), Image.LANCZOS).save('docs/screenshots/v0.0.9/shadow-menu.png')
PYEOF
echo "shadow zooms done"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings markhor-calculator; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
kill $_XV 2>/dev/null || true
rm -f "$HOME/.local/share/applications/nxlong1.desktop" "$HOME/.local/share/applications/nxlong2.desktop" "$HOME/.local/share/applications/nxlong3.desktop"
echo "COLLECT_DONE"
