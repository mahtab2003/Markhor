#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v024-proof.sh — v0.0.24 proof, real XTest input, comp-on:
#  (1) Preview rotate right/left SAVES to the file (was view-only),
#      format preserved (JPEG stays JPEG, dims swap), Cmd+R/Cmd+L.
#  (2) Photos Edit panel: crop 1:1 + brightness + grayscale applied
#      to the real file, original backed up, Revert restores it
#      byte-for-byte.
#  (3) Weather hourly forecast: 24 entries from the place's current
#      hour (seeded offline cache, current.time 14:37), precip
#      probability, scroll + hour selection detail line.
# Captures docs/screenshots/v0.0.24/ (light + dark).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.24
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V024_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v024-home-$RUN_ID"
export TMPDIR="$PWD/target/v024-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/Pictures" "$HOME/Documents" \
  "$HOME/Desktop" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - "$HOME" <<'PYEOF'
import datetime, json, os, sys, time
from PIL import Image, ImageDraw
home = sys.argv[1]
# Preview target: 400x240 JPEG, asymmetric so rotation is visible.
img = Image.new("RGB", (400, 240), (30, 90, 180))
d = ImageDraw.Draw(img)
d.rectangle([0, 0, 200, 120], fill=(230, 120, 30))
d.rectangle([200, 120, 400, 240], fill=(40, 180, 90))
d.ellipse([150, 70, 250, 170], fill=(245, 245, 245))
img.save(os.path.join(home, "Documents/preview-rotate.jpg"), quality=92)
# Photos edit target: 480x320 colour PNG.
img = Image.new("RGB", (480, 320), (200, 60, 60))
d = ImageDraw.Draw(img)
d.rectangle([120, 0, 360, 320], fill=(60, 160, 220))
d.rectangle([0, 200, 480, 320], fill=(250, 200, 40))
d.ellipse([190, 110, 290, 210], fill=(255, 255, 255))
img.save(os.path.join(home, "Pictures/a-edit.png"))
img2 = Image.new("RGB", (360, 360), (90, 60, 160))
ImageDraw.Draw(img2).rectangle([60, 60, 300, 300], fill=(240, 160, 200))
img2.save(os.path.join(home, "Pictures/b-second.png"))
# Weather: seeded offline cache. current.time is 14:37 place-time;
# hourly must start at 14:00 regardless of the box's local hour.
today = datetime.date.today()
times, temps, feels, codes, probs, mms, winds, hums, days = [], [], [], [], [], [], [], [], []
for i in range(72):
    dt = datetime.datetime.combine(today, datetime.time()) + datetime.timedelta(hours=i)
    times.append(dt.strftime("%Y-%m-%dT%H:00"))
    temps.append(18.0 + (i % 24) * 0.5)
    feels.append(17.0 + (i % 24) * 0.5)
    codes.append([0, 1, 2, 3, 61][i % 5])
    probs.append((i * 7) % 90)
    mms.append(round((i % 5) * 0.2, 1))
    winds.append(5.0 + (i % 12))
    hums.append(40 + (i % 50))
    days.append(1 if 6 <= i % 24 < 19 else 0)
data = {
  "current": {"time": f"{today}T14:37", "temperature_2m": 25.0,
    "relative_humidity_2m": 54, "apparent_temperature": 24.0,
    "weather_code": 2, "wind_speed_10m": 11.0, "pressure_msl": 1012.0},
  "hourly": {"time": times, "temperature_2m": temps,
    "apparent_temperature": feels, "weather_code": codes,
    "precipitation_probability": probs, "precipitation": mms,
    "wind_speed_10m": winds, "relative_humidity_2m": hums, "is_day": days},
  "daily": {"time": [str(today + datetime.timedelta(days=i)) for i in range(10)],
    "weather_code": [2, 0, 1, 61, 3, 0, 2, 1, 0, 3],
    "temperature_2m_max": [30.0 - i * 0.4 for i in range(10)],
    "temperature_2m_min": [19.0 - i * 0.3 for i in range(10)],
    "sunrise": [f"{today}T06:45"] * 10, "sunset": [f"{today}T17:15"] * 10,
    "uv_index_max": [5.0] * 10},
}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("SEEDED", today)
PYEOF
EDIT_MD5=$(md5sum "$HOME/Pictures/a-edit.png" | cut -d' ' -f1)

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-preview markhor-photos markhor-weather; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"
    echo "CAP_OK $1"
}
wait_log() {
    i=0; _max=$((${4:-30} * 2))
    while [ $i -lt $_max ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    echo "--- tail $1"; tail -20 "$1" 2>/dev/null || true
    fail "timeout waiting for $3 ($2)"
}
dims() { identify -format '%wx%h %m' "$1"; }

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }

# --- (1) Preview rotate saves, format preserved ---
[ "$(dims "$HOME/Documents/preview-rotate.jpg")" = "400x240 JPEG" ] || fail "seed jpeg wrong: $(dims "$HOME/Documents/preview-rotate.jpg")"
setsid env MARKHOR_PREVIEW_GEOMETRY=80,60,1000,680 markhor-preview "$HOME/Documents/preview-rotate.jpg" \
    >"$TMPDIR/preview.log" 2>&1 &
sleep 2.5
PWID=$(xdotool search --name '^preview-rotate' | head -1)
[ -n "$PWID" ] || fail "preview window missing"
xdotool windowactivate "$PWID" 2>/dev/null || true; sleep 0.5
cap light-preview-before-rotate
# Toolbar row2 tx=w-470=530; rotate glyph at tx+296 w36 centre client
# (844,60) -> root (924,120). Rotate-left at tx+256 centre (804,60).
xdotool mousemove 924 120 click 1; sleep 1
wait_log "$TMPDIR/preview.log" "PREVIEW_ROTATE_SAVED deg=90" "preview rotate right saved" 10
[ "$(dims "$HOME/Documents/preview-rotate.jpg")" = "240x400 JPEG" ] \
    || fail "after rotate-right file is $(dims "$HOME/Documents/preview-rotate.jpg"), want 240x400 JPEG"
echo "PREVIEW_ROTATE_RIGHT_SAVED_OK"
cap light-preview-rotated-right
xdotool mousemove 884 120 click 1; sleep 1
wait_log "$TMPDIR/preview.log" "PREVIEW_ROTATE_SAVED deg=-90" "preview rotate left saved" 10
[ "$(dims "$HOME/Documents/preview-rotate.jpg")" = "400x240 JPEG" ] \
    || fail "after rotate-left file is $(dims "$HOME/Documents/preview-rotate.jpg"), want 400x240 JPEG"
echo "PREVIEW_ROTATE_LEFT_SAVED_OK"
# Cmd+R / Cmd+L (Cmd = Super+Ctrl in Markhor).
xdotool windowactivate "$PWID" 2>/dev/null || true; sleep 0.4
xdotool key super+ctrl+r; sleep 1
[ "$(dims "$HOME/Documents/preview-rotate.jpg")" = "240x400 JPEG" ] \
    || fail "Cmd+R did not rotate+save: $(dims "$HOME/Documents/preview-rotate.jpg")"
xdotool key super+ctrl+l; sleep 1
[ "$(dims "$HOME/Documents/preview-rotate.jpg")" = "400x240 JPEG" ] \
    || fail "Cmd+L did not rotate back+save: $(dims "$HOME/Documents/preview-rotate.jpg")"
echo "PREVIEW_ROTATE_SHORTCUTS_OK"
cap light-preview-rotated-back
pkill -x markhor-preview 2>/dev/null || true; sleep 0.7
# CLI honest failure on unsupported format.
printf 'not an image\n' > "$TMPDIR/note.txt"
markhor-preview --rotate "$TMPDIR/note.txt" > "$TMPDIR/cli.log" 2>&1 || true
grep -q "PREVIEW_ROTATE_FAIL" "$TMPDIR/cli.log" || fail "CLI rotate of .txt did not fail honestly"
echo "PREVIEW_ROTATE_CLI_HONEST_OK"

# --- (2) Photos edit panel: crop + brightness + grayscale, revert ---
setsid env MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos \
    >"$TMPDIR/photos.log" 2>&1 &
sleep 2.5
HWID=$(xdotool search --name '^Photos$' | head -1)
[ -n "$HWID" ] || fail "photos window missing"
xdotool windowactivate "$HWID" 2>/dev/null || true; sleep 0.5
cap light-photos-grid
# First grid cell centre client (306,126) -> root (386,186).
xdotool mousemove 386 186 click 1; sleep 1
cap light-photos-viewer
# Edit button centre client (594,27) -> root (674,87).
xdotool mousemove 852 90 click 1; sleep 1
cap light-photos-edit-panel
# Square 1:1 centre client (928,181) -> root (1008,241) (v0.0.26 panel).
xdotool mousemove 1008 241 click 1; sleep 0.6
# Brightness + twice (+20): centre client (946,267) -> root (1026,327) (v0.0.26 slider row).
xdotool mousemove 1026 327 click 1; sleep 0.4
xdotool mousemove 1026 327 click 1; sleep 0.6
# Grayscale centre client (850,355) -> root (930,415) (v0.0.26 panel).
xdotool mousemove 930 415 click 1; sleep 0.8
cap light-photos-edit-pending
# Apply centre client (850,389) -> root (930,449) (v0.0.26 panel).
xdotool mousemove 930 449 click 1; sleep 1.2
wait_log "$TMPDIR/photos.log" "PHOTOS_EDIT_APPLIED .*crop=1:1 brightness=20 contrast=0 gray=true" "photos edit applied" 10
python3 - "$HOME/Pictures/a-edit.png" <<'PYEOF' || fail "edited photo state wrong"
import sys
from PIL import Image
im = Image.open(sys.argv[1])
assert im.size == (320, 320), im.size
rgb = im.convert("RGB")
px = [rgb.getpixel((x, y)) for x in (10, 160, 310) for y in (10, 160, 310)]
for r, g, b in px:
    assert abs(r - g) <= 2 and abs(g - b) <= 2, ("not grayscale", px)
print("PHOTOS_EDIT_FILE_OK", im.size, px[:3])
PYEOF
ls "$HOME/.local/share/markhor/photos-originals/" >/dev/null 2>&1 \
    || fail "original backup dir missing"
[ "$(find "$HOME/.local/share/markhor/photos-originals/" -maxdepth 1 -type f | wc -l)" = "1" ] \
    || fail "expected exactly one original backup"
echo "PHOTOS_EDIT_BACKUP_OK"
cap light-photos-edit-applied
# Revert centre client (909,421) -> root (989,481) (v0.0.26 panel).
xdotool mousemove 989 481 click 1; sleep 1.2
wait_log "$TMPDIR/photos.log" "PHOTOS_REVERTED" "photos revert" 10
[ "$(md5sum "$HOME/Pictures/a-edit.png" | cut -d' ' -f1)" = "$EDIT_MD5" ] \
    || fail "reverted photo is not byte-identical to the original"
echo "PHOTOS_REVERT_OK"
cap light-photos-reverted
pkill -x markhor-photos 2>/dev/null || true; sleep 0.7

# --- (3) Weather hourly from seeded offline cache ---
setsid env MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=80,60,900,600 markhor-weather \
    >"$TMPDIR/weather.log" 2>&1 &
sleep 2.5
WWID=$(xdotool search --name '^Weather$' | head -1)
[ -n "$WWID" ] || fail "weather window missing"
xdotool windowactivate "$WWID" 2>/dev/null || true; sleep 0.5
wait_log "$TMPDIR/weather.log" "WEATHER_HOURLY count=24 first=.*T14:00" "hourly starts at place current hour" 10
echo "WEATHER_HOURLY_24_OK"
cap light-weather-hourly
# Select 3rd visible hour cell: centre client (318+112,270)=(430,270)
# -> root (510,330).
xdotool mousemove 510 330 click 1; sleep 0.8
wait_log "$TMPDIR/weather.log" "WEATHER_HOURLY_SELECT index=2" "hourly select" 10
cap light-weather-hourly-selected
# Next page: centre client (866,270) -> root (946,330).
xdotool mousemove 946 330 click 1; sleep 0.8
wait_log "$TMPDIR/weather.log" "WEATHER_HOURLY_OFFSET offset=6" "hourly scroll" 10
echo "WEATHER_HOURLY_SCROLL_SELECT_OK"
cap light-weather-hourly-scrolled
pkill -x markhor-weather 2>/dev/null || true; sleep 0.7

# --- Dark captures ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid env MARKHOR_PREVIEW_GEOMETRY=80,60,1000,680 markhor-preview "$HOME/Documents/preview-rotate.jpg" \
    >"$TMPDIR/preview-dark.log" 2>&1 &
setsid env MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=1100,60,900,600 markhor-weather \
    >"$TMPDIR/weather-dark.log" 2>&1 &
sleep 2.5
cap dark-preview-weather-hourly
pkill -x markhor-preview 2>/dev/null || true
pkill -x markhor-weather 2>/dev/null || true
sleep 0.7
setsid env MARKHOR_PHOTOS_GEOMETRY=80,60,980,620 markhor-photos \
    >"$TMPDIR/photos-dark.log" 2>&1 &
sleep 2.5
xdotool mousemove 386 186 click 1; sleep 0.8
xdotool mousemove 852 90 click 1; sleep 1
cap dark-photos-edit-panel
pkill -x markhor-photos 2>/dev/null || true; sleep 0.5
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.24"
names = sorted(f for f in os.listdir(OUT) if f.endswith(".png"))
assert len(names) >= 10, names
hashes = {}
for n in names:
    h = hashlib.md5(open(os.path.join(OUT, n), "rb").read()).hexdigest()
    assert h not in hashes, f"byte-identical duplicates: {n} == {hashes[h]}"
    hashes[h] = n
print(f"SHOTS_OK count={len(names)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V024_PROOF_OK"
