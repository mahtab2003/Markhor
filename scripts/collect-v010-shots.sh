#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# collect-v010-shots.sh — screenshots for v0.0.10 (item H) into
# docs/screenshots/v0.0.10/. Standalone app shots follow the
# v0.0.9 recipe (Xvfb :91, crop to the app window); session shots
# (styled terminal, stickies on the desktop, Dock magnification,
# genie minimise) run a full session on :92 with the compositor
# overlay capture.
set -e
cd "$(dirname "$0")/.."
export HOME=/tmp/nxapp10-home
rm -rf "$HOME"
mkdir -p docs/screenshots/v0.0.10 "$HOME/.config/markhor" \
    "$HOME/.local/share/markhor" "$HOME/Videos" "$HOME/Documents"
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"

# Seed: two contacts (CLI), one podcast feed (local fixture), a
# test video, one sticky note.
cat > /tmp/v010-contacts.vcf <<'VCF'
BEGIN:VCARD
VERSION:3.0
FN:Ayesha Khan
TEL;TYPE=CELL:+92 300 1234567
EMAIL:ayesha@example.com
ORG:Example Studio
END:VCARD
BEGIN:VCARD
VERSION:3.0
FN:Bilal Ahmed
TEL:+92 21 34567890
EMAIL:bilal@example.com
END:VCARD
VCF
target/debug/markhor-contacts --import /tmp/v010-contacts.vcf
FIX=/tmp/markhor-podfix10
mkdir -p "$FIX"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=330:duration=20" "$FIX/ep1.mp3"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=550:duration=25" "$FIX/ep2.mp3"
cat > "$FIX/feed.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Fixture Cast</title>
<item><title>Episode One — Beginnings</title><pubDate>Mon, 08 Dec 2026 10:00:00 GMT</pubDate><itunes:duration>20</itunes:duration><enclosure url="http://127.0.0.1:8798/ep1.mp3" type="audio/mpeg" length="1000"/></item>
<item><title>Episode Two — Middles</title><pubDate>Tue, 09 Dec 2026 10:00:00 GMT</pubDate><itunes:duration>25</itunes:duration><enclosure url="http://127.0.0.1:8798/ep2.mp3" type="audio/mpeg" length="1000"/></item>
</channel>
</rss>
EOF
(cd "$FIX" && python3 -m http.server 8798 >/dev/null 2>&1 &)
sleep 1
target/debug/markhor-podcasts --add-feed http://127.0.0.1:8798/feed.xml
ffmpeg -y -loglevel error -f lavfi -i "testsrc=duration=30:size=640x360:rate=15" -f lavfi -i "sine=frequency=440:duration=30" -shortest "$HOME/Videos/clip.mp4"
cat > "$HOME/.local/share/markhor/stickies.json" <<'JSON'
{"notes":[{"id":"seed1","text":"Release checklist:\n- screenshots\n- VPS smoke\n- tag v0.0.10","colour":"yellow","x":880,"y":120,"w":250,"h":180}]}
JSON

capture() {
    DISPLAY=:91 RD_OUT="/tmp/shot10-$1.rgb" target/debug/examples/rootdump >/dev/null 2>&1
    python3 - "/tmp/shot10-$1.rgb" "docs/screenshots/v0.0.10/$1.png" "$2" <<'PYEOF'
import sys
from PIL import Image
raw, out, crop = sys.argv[1], sys.argv[2], sys.argv[3]
d = open(raw, 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX')
x, y, w, h = (int(v) for v in crop.split(','))
img.crop((x, y, x + w, y + h)).save(out)
PYEOF
}

run_app() {
    _out=$1; _wait=$2; _crop=$3; shift 3
    Xvfb :91 -screen 0 1280x800x24 >/dev/null 2>&1 &
    _xv=$!
    sleep 1
    DISPLAY=:91 "$@" >"/tmp/shot10-$_out.log" 2>&1 &
    _app=$!
    sleep "$_wait"
    capture "$_out" "$_crop"
    kill $_app 2>/dev/null || true
    kill $_xv 2>/dev/null || true
    sleep 0.3
    echo "shot $_out: $(head -1 /tmp/shot10-$_out.log)"
}

G="140,90"
run_app app-contacts 3 "$G,880,580" env MARKHOR_CONTACTS_GEOMETRY=140,90,880,580 target/debug/markhor-contacts
run_app app-fonts 3 "$G,880,580" env MARKHOR_FONTS_GEOMETRY=140,90,880,580 target/debug/markhor-fonts
run_app app-voicememos 3 "$G,800,540" env MARKHOR_VOICEMEMOS_GEOMETRY=140,90,800,540 target/debug/markhor-voicememos
run_app app-podcasts 4 "$G,880,580" env MARKHOR_PODCASTS_GEOMETRY=140,90,880,580 target/debug/markhor-podcasts
run_app app-player 3 "$G,720,420" env MARKHOR_PLAYER_GEOMETRY=140,90,720,420 target/debug/markhor-player
run_app app-maps 8 "$G,900,600" env MARKHOR_MAPS_GEOMETRY=140,90,900,600 target/debug/markhor-maps

# Mirror an installed system for the session shots.
mkdir -p "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true

# --- Session shots on :92 ---
printf 'magnification = true\nminimise_effect = "genie"\n' > "$HOME/.config/markhor/dock.toml"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1
Xvfb :92 -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=:92
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
export XDG_RUNTIME_DIR=/tmp/markhor-collect10-run
mkdir -p "$XDG_RUNTIME_DIR"
markhor-session >/tmp/markhor-collect10-session.log 2>&1 &
sleep 6
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
sshot() {
    OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT="/tmp/collect10-$1.rgb" target/debug/examples/ovdump >/dev/null 2>&1
    python3 - "/tmp/collect10-$1.rgb" "docs/screenshots/v0.0.10/$1.png" <<'PYEOF'
import sys
from PIL import Image
d = open(sys.argv[1], 'rb').read()
Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').save(sys.argv[2])
PYEOF
    echo "sshot $1"
}
# Desktop with the seeded sticky visible.
sshot app-stickies
# Styled terminal from the Dock (markhor-terminal, Pro profile —
# resolved via PATH: assets/terminal in the dev tree, /usr/bin
# once installed).
setsid markhor-terminal >/dev/null 2>&1 &
sleep 3
TWID=$(xdotool search --class xfce4-terminal 2>/dev/null | head -1)
if [ -n "$TWID" ]; then
    xdotool windowactivate "$TWID" 2>/dev/null || true
    sleep 0.5
    xdotool type "ls ~/Videos && echo Markhor terminal"
    xdotool key Return
    sleep 1.5
fi
sshot terminal-pro
pkill -x xfce4-terminal 2>/dev/null || true
sleep 1
# Dock magnification: the dock window widens as its icons grow
# (measured live: 340 -> 387 px wide on hover). Parse xwininfo's
# tree line for the "markhor-dock" window: WxH+X+Y.
dock_geo() { xwininfo -root -tree | grep '"markhor-dock"' | grep -o "[0-9]*x[0-9]*+[0-9]*+[0-9]*" | head -1; }
REST=$(dock_geo)
RW=$(echo "$REST" | cut -dx -f1)
RP=$(echo "$REST" | sed 's/^[0-9]*x[0-9]*+//')
RX=$(echo "$RP" | cut -d+ -f1); RY=$(echo "$RP" | cut -d+ -f2)
RH=$(echo "$REST" | cut -dx -f2 | cut -d+ -f1)
xdotool mousemove $((RX + RW / 2)) $((RY + RH / 2))
sleep 1.5
HOV=$(dock_geo)
HW=$(echo "$HOV" | cut -dx -f1)
sshot dock-magnification
echo "MAGNIFICATION_MEASURE rest_w=$RW hover_w=$HW"
[ "$HW" -gt "$RW" ] && echo "MAGNIFICATION_OK" || echo "MAGNIFICATION_FAIL"
xdotool mousemove 14 400
sleep 1
# Magic Lamp shots come from the dedicated script (own session on
# :93, markhorctl-triggered, burst-picked mid frame).
rm -f "$HOME/.config/markhor/metrics.toml"
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies markhor-calculator xfce4-terminal; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
kill $_XV 2>/dev/null || true
sh scripts/genie-shot.sh
echo "COLLECT10_DONE"
