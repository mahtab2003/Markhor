#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# collect-v008-shots.sh — per-app screenshots for v0.0.8 into
# docs/screenshots/v0.0.8/. Each app runs standalone under Xvfb
# with a seeded scratch HOME and an explicit geometry; the saved
# PNG is cropped to the app window so the broken-spaces audit
# measures the app surface, not the black Xvfb root around it.
set -e
cd "$(dirname "$0")/.."
export HOME=/tmp/nxapp-home
mkdir -p docs/screenshots/v0.0.8 "$HOME/Pictures" "$HOME/Music" \
    "$HOME/.config/markhor" "$HOME/.local/share/markhor"
# Seed data (idempotent): photos, tones, one note, today's
# reminder + calendar event, full widget set.
[ -f "$HOME/Pictures/p1.png" ] || python3 -c "
from PIL import Image
g = Image.linear_gradient('L').resize((640, 420)).convert('RGB')
g.save('$HOME/Pictures/p1.png'); g.save('$HOME/Pictures/p2.jpg')"
[ -f "$HOME/Music/tone1.mp3" ] || ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=30" "$HOME/Music/tone1.mp3"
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
    python3 - "/tmp/shot-$1.rgb" "docs/screenshots/v0.0.8/$1.png" "$2" <<'PYEOF'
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
run_app widgets 4 "1004,32,272,740" target/debug/markhor-widgets
# Files in all three views (view persisted in files-ui.toml).
for view in icon column gallery; do
    printf 'sidebar_width = 190\nview = "%s"\n' "$view" > "$HOME/.config/markhor/files-ui.toml"
    run_app "files-$view" 3 "$G,980,620" env MARKHOR_FILES_GEOMETRY=140,90,980,620 target/debug/markhor-files "$HOME/Pictures"
done
echo "COLLECT_DONE"
