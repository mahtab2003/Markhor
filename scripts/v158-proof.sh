#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v158-proof.sh — Theme Editor + customisation guide (owner
# chose "Both" 2026-12-14). Real GUI clicks in a live session:
# accent swatch -> theme.toml + pink pixels; invalid hex
# rejected, file unchanged; dock_icon_size slider drag ->
# metrics.toml; Sahara preset apply -> colours change;
# export/import round-trip byte-stable; Revert restores the
# exact pre-edit files. Guide token check + preset desktop
# screenshots for docs/CUSTOMISATION.md.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.158
GUIDE_SHOTS=docs/screenshots/customisation
mkdir -p "$OUT" "$GUIDE_SHOTS"; rm -f "$OUT"/*.png
python3 scripts/gen-customisation-guide.py --check || { echo "V158_FAIL guide check"; exit 1; }
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v158-home-$RUN_ID"
export TMPDIR="$PWD/target/v158-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail() { echo "V158_FAIL: $1"; tail -30 "$TMPDIR/settings.log" 2>/dev/null || true; tail -10 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb.log" 2>&1 &
PIDS="$PIDS $!"; sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
markhor-session >"$TMPDIR/session.log" 2>&1 &
SES_PID=$!; PIDS="$PIDS $SES_PID"
_i=0
while [ $_i -lt 60 ]; do
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start"
sleep 2
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || fail "shot $1"; [ -s "$1" ] || fail "shot $1 empty"; }
scroll() { # $1 button 4|5, $2 count — one event at a time
    _n=0
    while [ $_n -lt "$2" ]; do
        xdotool mousemove $((WX + 500)) $((WY + 300)) click "$1"
        sleep 0.8; _n=$((_n + 1))
    done
    sleep 1
}
# Count pixels near a hex colour in a PNG.
pxcount() { # $1 png, $2 hex rrggbb
    python3 - "$1" "$2" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
h = sys.argv[2]
t = tuple(int(h[i:i+2], 16) for i in (0, 2, 4))
n = 0
for r, g, b in im.getdata():
    if abs(r-t[0]) < 12 and abs(g-t[1]) < 12 and abs(b-t[2]) < 12:
        n += 1
print(n)
PY
}

markhor-settings --page theme-editor >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
grep -q "SETTINGS_GLYPH_MISSING" "$TMPDIR/settings.log" && fail "glyph missing"
WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
GEO=$(xdotool getwindowgeometry "$WID" 2>/dev/null)
WX=$(echo "$GEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
WY=$(echo "$GEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
[ -n "$WX" ] && [ -n "$WY" ] || fail "settings geometry"
echo "settings at $WX,$WY"
# Content origin: cx=256 (sidebar 232+24), content y screen = WY-28+y.
click_content() { # $1 content x rel cx, $2 content y, $3 scroll
    xdotool mousemove $((WX + 256 + $1)) $((WY - 28 + $2 - $3)) click 1
    sleep 1
}
shot "$OUT/light-theme-editor.png"
PINK_BEFORE=$(pxcount "$OUT/light-theme-editor.png" ff6482)
echo "pink pixels before=$PINK_BEFORE"

# Scroll to colour editor (editing row y=610): 5 wheel = 300px.
scroll 5 5
shot "$OUT/light-theme-editor-colours.png"
# Palette: first row y=646, swatches x=180+30k; #ff6482 is index 7.
click_content $((180 + 7 * 30 + 12)) 658 300
grep -q 'SETTINGS_TE_COLOR accent #ff6482' "$TMPDIR/settings.log" || fail "accent swatch"
grep -q 'accent = "#ff6482"' "$CFG/theme.toml" || fail "theme.toml accent"
shot "$OUT/light-theme-editor-accent-pink.png"
PINK_AFTER=$(pxcount "$OUT/light-theme-editor-accent-pink.png" ff6482)
echo "pink pixels after=$PINK_AFTER"
[ "$PINK_AFTER" -gt $((PINK_BEFORE + 200)) ] || fail "accent not visible in pixels"

# Invalid hex: click hex field (x180 w120 y610), select-all-ish
# (Home, shift-End via key), type zz, Apply hex (x312 w90).
click_content 240 622 300
xdotool key --delay 200 End; xdotool type --delay 200 "zz"
sleep 1
shot "$OUT/light-theme-editor-hex-typed.png"
MD5_BEFORE=$(md5sum "$CFG/theme.toml" | cut -d' ' -f1)
click_content 357 622 300
grep -q 'SETTINGS_TE_HEX_INVALID' "$TMPDIR/settings.log" || fail "invalid hex not rejected"
MD5_AFTER=$(md5sum "$CFG/theme.toml" | cut -d' ' -f1)
[ "$MD5_BEFORE" = "$MD5_AFTER" ] || fail "invalid hex corrupted theme.toml"
echo "invalid hex rejected, theme.toml unchanged"

# Geometry: scroll further (total 900) to dock_icon_size slider.
# Layout: geometry heading y=854, groups/rows 34px; dock_icon_size
# is TE_METRICS index 21 with 5 group headers before it:
# y = 854+32 + (spacing 28+5*34) + (radii 28+6*34) + (rows 28+5*34)
#     + (type 28+3*34) + (panel/dock 28) + 2*34 = 854+32+198+232+198+130+28+68
scroll 5 20
shot "$OUT/light-theme-editor-geometry.png"
SLIDER_Y=1822
# Track x=180 w=250 (cw520-180-90); click at 80% -> ~82px icons.
click_content $((180 + 200)) $((SLIDER_Y + 12)) 1500
grep -q 'SETTINGS_TE_METRIC dock_icon_size' "$TMPDIR/settings.log" || fail "metric slider"
grep -q 'dock_icon_size' "$CFG/metrics.toml" || fail "metrics.toml dock_icon_size"
echo "metrics: $(grep dock_icon_size "$CFG/metrics.toml")"
sleep 2
shot "$OUT/light-theme-editor-big-dock.png"

# Back to top (15 wheel up), apply Sahara preset (3rd button).
scroll 4 25
# Preset buttons y=114; order alphabetical by file: markhor-dark,
# markhor-light, midnight-teal, sahara (user dir empty). Sahara is
# 4th; click via searching status after each candidate is fragile,
# so click 4th at x beyond 3 buttons (~110px each + 12 gap).
click_content 400 126 0
sleep 2
grep -q 'SETTINGS_TE_PRESET Sahara' "$TMPDIR/settings.log" || { cat "$TMPDIR/settings.log"; fail "sahara preset"; }
grep -q 'accent = "#c96f1e"' "$CFG/theme.toml" || fail "sahara accent in theme.toml"
shot "$OUT/light-theme-editor-sahara.png"
WARM=$(pxcount "$OUT/light-theme-editor-sahara.png" f7f0e3)
echo "sahara background pixels=$WARM"
[ "$WARM" -gt 5000 ] || fail "sahara not visible"

# Export to ~/export1.toml (path field y=234 x180 w190).
click_content 275 246 0
sleep 1
click_content 427 246 0
grep -q 'SETTINGS_TE_EXPORT' "$TMPDIR/settings.log" || fail "export"
[ -s "$HOME/my-theme.toml" ] || fail "export file missing"
# Apply Markhor Light (2nd preset button), then import export1.
click_content 170 126 0
sleep 2
grep -q 'SETTINGS_TE_PRESET Markhor Light' "$TMPDIR/settings.log" || fail "macos light preset"
click_content 427 282 0
grep -q 'SETTINGS_TE_IMPORT Sahara' "$TMPDIR/settings.log" || fail "import"
# Export again to export2 and compare bytes.
click_content 275 246 0
xdotool key --delay 200 End; xdotool type --delay 200 "2"
sleep 1
click_content 427 246 0
sleep 1
cmp "$HOME/my-theme.toml" "$HOME/my-theme.toml2" || fail "export/import not byte-stable"
echo "export/import round-trip byte-stable ($(wc -c < "$HOME/my-theme.toml") bytes)"

# Revert: back to pre-edit files (theme.toml was mode=light only,
# metrics.toml absent).
click_content 55 170 0
grep -q 'SETTINGS_TE_REVERT' "$TMPDIR/settings.log" || fail "revert"
[ ! -e "$CFG/metrics.toml" ] || fail "revert left metrics.toml"
grep -q 'ff6482\|c96f1e' "$CFG/theme.toml" && fail "revert left edited colours"
echo "revert restored pre-edit files: $(cat "$CFG/theme.toml")"

# Guide preset desktop screenshots: apply each via files, shoot.
kill "$SET_PID" 2>/dev/null || true; sleep 1
for p in sahara midnight-teal markhor-dark; do
    python3 - "$p" <<'PY'
import pathlib, sys
src = pathlib.Path("assets/themes") / (sys.argv[1] + ".toml")
text = src.read_text()
head, _, metrics = text.partition("\n[metrics]")
cfg = pathlib.Path.home() / ".config/markhor"
# strip comment lines for theme.toml
theme = "\n".join(l for l in head.splitlines() if not l.startswith("#")) + "\n"
(cfg / "theme.toml").write_text(theme)
(cfg / "metrics.toml").write_text(metrics)
PY
    sleep 2
    shot "$GUIDE_SHOTS/preset-$p.png"
    echo "guide shot preset-$p"
done
# Dark editor shot.
markhor-settings --page theme-editor >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-theme-editor.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1

for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill "$c" 2>/dev/null || true; done
kill "$SES_PID" 2>/dev/null || true
sleep 1
echo "V158_PROOF_OK"
