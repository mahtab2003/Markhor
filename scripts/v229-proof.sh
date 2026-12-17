#!/bin/sh
# v229-proof.sh — owner round 2 slice 6: wallpaper
# modes/preview + macOS open panel. Real clicks only,
# coordinates from the apps' own geometry logs
# (SETTINGS_WALLPAPER_PAGE / SETTINGS_OPEN_PANEL /
# PHOTOS_OPEN_PANEL / PHOTOS_HITS / SETTINGS_TE_GEOM),
# comp-off, dark+light default, dark font17.
# Fixtures: off-aspect portrait JPEG (400x800, four
# colour bands) so Fill/Fit/Stretch/Centre/Tile
# geometry is measurable in root pixels; a WebP in a
# subfolder (panel search recursion + in-process
# decode); a non-image file (greyed in the panel).
# Cancel byte-exact hashes around panel/page/theme
# cancels; apply persists across a relogin simulation.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.229; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json "$OUT"/manifest.json
. scripts/proof-common.sh
export HOME="$PWD/target/v229-home-$RUN_ID"
export TMPDIR="$PWD/target/v229-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures/sub" \
  "$HOME/Pictures/import-src" "$HOME/Music" \
  "$HOME/.local/share/applications" "$HOME/.local/share/markhor" \
  "$TMPDIR/run" "$TMPDIR/bin"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'layout = "us"\nvariant = ""\n' > "$HOME/.config/markhor/keyboard.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export LANG=en_US.UTF-8
CFG="$HOME/.config/markhor"
SW=1280; SH=720; COMP=off
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

python3 - <<'PYEOF'
import os
from PIL import Image
home = os.environ["HOME"]
# Portrait 400x800, four horizontal bands.
im = Image.new("RGB", (400, 800))
bands = [(220, 30, 30), (30, 200, 60), (30, 60, 220), (240, 200, 30)]
for i, c in enumerate(bands):
    im.paste(c, (0, i * 200, 400, (i + 1) * 200))
im.paste((245, 245, 245), (0, 0, 40, 800))  # tile seam stripe
im.save(home + "/Pictures/portrait.jpg", quality=95)
# WebP in a subfolder (search recursion).
im2 = Image.new("RGB", (640, 360), (20, 160, 180))
im2.save(home + "/Pictures/sub/landscape.webp", quality=90)
# Import-src: two JPEGs for Photos import.
for n, c in [("one.jpg", (200, 120, 40)), ("two.jpg", (60, 60, 200))]:
    Image.new("RGB", (320, 240), c).save(home + "/Pictures/import-src/" + n, quality=90)
open(home + "/Pictures/notes.txt", "w").write("not an image\n")
print("V229_FIXTURES portrait.jpg=400x800-bands landscape.webp notes.txt import-src=2")
PYEOF

fail() {
    echo "V229_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -20 "$TMPDIR/photos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V229_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V229_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode (theme only; wallpapers.toml persists)
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\nwallpaper = "aurora-%s.png"\n' \
      "$1" "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
win_geo() { # $1 window name
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
wait_log() { # $1 file $2 pattern $3 what
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
# Print "x y" for a logged coordinate: $1 log $2 line
# prefix $3 regex with two capture groups (x,y), last
# matching line wins.
log_xy() {
    python3 - "$1" "$2" "$3" <<'PYEOF'
import re, sys
found = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith(sys.argv[2]):
        m = re.search(sys.argv[3], l)
        if m:
            found = (int(m.group(1)), int(m.group(2)))
if not found:
    sys.exit(1)
print(found[0], found[1])
PYEOF
}
# Click a logged window-relative coordinate.
click_log() { # $1 log $2 prefix $3 regex $4 window name
    win_geo "$4"
    set -- $(log_xy "$1" "$2" "$3") || fail "coords $3"
    xdotool windowactivate "$WID" 2>/dev/null || true
    xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1
    sleep 1
}

scroll_content() { # $1 notches $2 button(4 up/5 down)
    win_geo "System Settings"
    xdotool windowactivate "$WID" 2>/dev/null || true
    _si=0
    while [ $_si -lt "$1" ]; do
        xdotool mousemove $((WX + 520)) $((WY + 300)) click "$2"
        sleep 0.4; _si=$((_si + 1))
    done
    sleep 1
}
# Scroll until a logged y is inside the window, click it,
# scroll back to top.
click_scrolled() { # $1 log $2 prefix $3 regex
    _log="$1"; _pre="$2"; _re="$3"
    _ci=0
    while [ $_ci -lt 12 ]; do
        _xy=$(log_xy "$_log" "$_pre" "$_re") || fail "coords $_re"
        [ -n "$_xy" ] || fail "coords $_re empty"
        set -- $_xy
        win_geo "System Settings"
        if [ "$2" -gt 40 ] && [ "$2" -lt $((WH - 50)) ]; then
            xdotool windowactivate "$WID" 2>/dev/null || true
            xdotool mousemove $((WX + $1)) $((WY + $2)) click 1
            sleep 1
            scroll_content 6 4
            return 0
        fi
        if [ "$2" -ge $((WH - 50)) ]; then scroll_content 1 5; else scroll_content 1 4; fi
        _ci=$((_ci + 1))
    done
    fail "click_scrolled $_re"
}
cfg_hash() {
    (cat "$CFG/theme.toml" "$CFG/wallpapers.toml" 2>/dev/null; \
     ls -la "$CFG/wallpapers" 2>/dev/null; \
     md5sum "$CFG/wallpapers"/* 2>/dev/null) | md5sum | cut -d' ' -f1
}
launch_settings() { # $1 page
    : > "$TMPDIR/settings.log"
    markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/settings.log" "SETTINGS_VIEWPORT" "settings $1"
    sleep 2
    win_geo "System Settings"
    echo "settings $1 geo $WX,$WY ${WW}x$WH"
}
status_check() { # $1 file
    _file="$1"
    win_geo "System Settings"
    set -- $(python3 -c "
import re
last=''
for l in open('$TMPDIR/settings.log'):
    if l.startswith('SETTINGS_VIEWPORT '): last=l
print(re.search(r'status_band=(\d+)', last).group(1),
      re.search(r'card_x=(\d+)', last).group(1))")
    SB=$1; CX=$2
    add_check "{\"file\":\"$_file\",\"kind\":\"status\",\"band\":[$((WX + CX - 8)),$((WY + WH - SB)),$((WW - CX + 8)),$SB]}"
}

# ===== dark default comp-off =====
start_session dark
launch_settings wallpaper
wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wallpaper page"
grep "SETTINGS_WALLPAPER_PAGE" "$TMPDIR/settings.log" | tail -1
shot dark-wallpaper.png

# --- panel cancel byte-exact (navigate + search) ---
H0=$(cfg_hash)
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'add_xy=(\d+),(\d+)' "System Settings"
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "panel open"
shot dark-open-panel.png
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'Downloads@(\d+),(\d+)' "System Settings"
grep "SETTINGS_OPEN_PANEL" "$TMPDIR/settings.log" | tail -1 | grep -q "dir=.*/Downloads" || fail "panel Downloads place"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'Pictures@(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'search_xy=(\d+),(\d+)' "System Settings"
xdotool type "landscape"; sleep 1
grep "SETTINGS_OPEN_PANEL" "$TMPDIR/settings.log" | tail -1 | grep -q 'sel="landscape.webp"' \
  || fail "panel recursive search finds sub/landscape.webp"
shot dark-open-panel-search.png
xdotool key Escape; sleep 1
grep -q "SETTINGS_PANEL_CANCEL purpose=0" "$TMPDIR/settings.log" || fail "panel cancel log"
[ "$(cfg_hash)" = "$H0" ] || fail "panel cancel not byte-exact"
echo "V229_PANEL_CANCEL_BYTE_EXACT ok"

# --- panel choose portrait (preview only, no write) ---
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'add_xy=(\d+),(\d+)' "System Settings"
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "panel reopen"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'search_xy=(\d+),(\d+)' "System Settings"
xdotool type "portrait"; sleep 1
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'list_xy=(\d+),(\d+)' "System Settings"
shot dark-open-panel-list.png
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'grid_xy=(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)' "System Settings"
wait_log "$TMPDIR/settings.log" "SETTINGS_PANEL_CHOOSE purpose=wallpaper" "panel choose"
[ "$(cfg_hash)" = "$H0" ] || fail "panel choose wrote before Set"
echo "V229_PANEL_CHOOSE_PREVIEW_ONLY ok"

# --- page cancel byte-exact after mode change ---
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'fit@(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'cancel_xy=(\d+),(\d+)' "System Settings"
grep -q "SETTINGS_WALLPAPER_CANCEL" "$TMPDIR/settings.log" || fail "page cancel log"
[ "$(cfg_hash)" = "$H0" ] || fail "page cancel not byte-exact"
echo "V229_PAGE_CANCEL_BYTE_EXACT ok"
stop_app

# --- each fill mode: preview click, Set, root pixels ---
for MODE in fill fit stretch center tile; do
    launch_settings wallpaper
    wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wp $MODE"
    # Select portrait tile if present (registered after
    # first Set), else Add Photo -> search -> Choose.
    if grep "SETTINGS_WALLPAPER_PAGE" "$TMPDIR/settings.log" | tail -1 | grep -q ":portrait@"; then
        click_scrolled "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" '[0-9]+:portrait@(\d+),(\d+)' 
    else
        click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'add_xy=(\d+),(\d+)' "System Settings"
        wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "panel $MODE"
        click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'search_xy=(\d+),(\d+)' "System Settings"
        xdotool type "portrait"; sleep 1
        click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)' "System Settings"
        wait_log "$TMPDIR/settings.log" "SETTINGS_PANEL_CHOOSE" "choose $MODE"
    fi
    click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "$MODE@"'(\d+),(\d+)' "System Settings"
    grep "SETTINGS_WALLPAPER_PAGE" "$TMPDIR/settings.log" | tail -1 | grep -q "mode=$MODE" \
      || fail "preview mode $MODE"
    if [ "$MODE" = "fit" ]; then
        # Pin a background swatch (Ocean #0a4d8c is not
        # in the first 8; use a logged swatch).
        click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'wp:bg:#[0-9a-f]+@(\d+),(\d+)' "System Settings"
    fi
    shot "dark-wallpaper-preview-$MODE.png"
    status_check "dark-wallpaper-preview-$MODE.png"
    # Record preview rect + window geo for pixel compare.
    win_geo "System Settings"
    python3 - "$TMPDIR/settings.log" "$WX" "$WY" > "$TMPDIR/preview-$MODE.txt" <<'PYEOF'
import re, sys
last = ""
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_WALLPAPER_PAGE"):
        last = l
m = re.search(r"preview=(\d+),(\d+),(\d+),(\d+)", last)
x, y, w, h = (int(v) for v in m.groups())
print(x + int(sys.argv[2]), y + int(sys.argv[3]), w, h)
PYEOF
    click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'set_xy=(\d+),(\d+)' "System Settings"
    wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_SET" "set $MODE"
    grep "SETTINGS_WALLPAPER_SET" "$TMPDIR/settings.log" | tail -1
    sleep 1
    stop_app
    sleep 1
    shot "dark-root-$MODE.png"
    python3 - "$OUT" "$MODE" "$TMPDIR/preview-$MODE.txt" <<'PYEOF' || fail "pixels $MODE"
import sys
from PIL import Image
out, mode = sys.argv[1], sys.argv[2]
root = Image.open(f"{out}/dark-root-{mode}.png").convert("RGB")
prev = Image.open(f"{out}/dark-wallpaper-preview-{mode}.png").convert("RGB")
px, py, pw, ph = (int(v) for v in open(sys.argv[3]).read().split())
def near(c, want, tol=28):
    return all(abs(a - b) <= tol for a, b in zip(c, want))
RED, GREEN, BLUE, YELLOW = (220,30,30), (30,200,60), (30,60,220), (240,200,30)
checks = {
    # Fill crops portrait: centre bands only.
    "fill": [((200, 60), GREEN), ((200, 600), BLUE), ((200, 300), GREEN)],
    # Fit: pillarbox bars (pinned bg) + full image.
    "fit": [((640, 60), RED), ((640, 600), YELLOW), ((640, 450), BLUE)],
    "stretch": [((200, 60), RED), ((200, 690), YELLOW), ((200, 450), BLUE)],
    # Centre 1:1: 400 wide centred, bars at sides.
    "center": [((640, 60), RED), ((640, 600), YELLOW)],
    # Tile from top-left at natural size.
    "tile": [((20, 60), (245,245,245)), ((420, 60), (245,245,245)), ((820, 60), (245,245,245)), ((200, 60), RED), ((200, 430), BLUE)],
}[mode]
for (x, y), want in checks:
    got = root.getpixel((x, y))
    assert near(got, want), f"{mode} root ({x},{y})={got} want~{want}"
if mode in ("fit", "center"):
    bar = root.getpixel((60, 360))
    img = root.getpixel((640, 360))
    assert not near(bar, img, 10), f"{mode} bar {bar} == image {img}"
    print(f"V229_PIXELS {mode} bar={bar}")
# Preview-vs-root: same fractional points (avoiding
# menu-bar/Dock mock bands).
for fx, fy in [(0.15, 0.3), (0.25, 0.55), (0.2, 0.45), (0.5, 0.45)]:
    rp = root.getpixel((int(1280 * fx), int(720 * fy)))
    pp = prev.getpixel((px + int(pw * fx), py + int(ph * fy)))
    assert near(rp, pp, 32), f"{mode} preview/root mismatch {fx},{fy}: {pp} vs {rp}"
print(f"V229_PIXELS {mode} ok preview={pw}x{ph}")
PYEOF
done
grep -q '\[default\]' "$CFG/wallpapers.toml" || fail "v2 default"
grep -q 'mode = "tile"' "$CFG/wallpapers.toml" || fail "v2 tile mode"
grep -q 'file = "portrait.jpg"' "$CFG/wallpapers.toml" || fail "v2 portrait file"
grep -q '\[\[recents\]\]' "$CFG/wallpapers.toml" || fail "v2 recents"
cmp "$HOME/Pictures/portrait.jpg" "$CFG/wallpapers/portrait.jpg" || fail "registered byte-exact"
echo "V229_APPLY_PERSISTS_CONFIG ok"
cat "$CFG/wallpapers.toml"

# --- This Place override + Space switch ---
launch_settings wallpaper
wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wp scope"
click_scrolled "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" '[0-9]+:Aurora_Dark@(\d+),(\d+)' 
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'wp:scope:this@(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'set_xy=(\d+),(\d+)' "System Settings"
sleep 1
grep -q '\[space.0\]' "$CFG/wallpapers.toml" || fail "space override written"
stop_app; sleep 1
shot dark-root-space1-aurora.png
markhorctl wm space 1 >/dev/null; sleep 2
shot dark-root-space2-default.png
grep "WALLPAPER_OK" "$TMPDIR/session.log" | tail -1 | grep -q "portrait" \
  || fail "space2 shows default portrait"
markhorctl wm space 0 >/dev/null; sleep 2
echo "V229_THIS_SPACE ok"

# --- All Places Fit portrait, relogin simulation ---
echo V229_STAGE relogin-setup
launch_settings wallpaper
wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wp relogin setup"
click_scrolled "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" '[0-9]+:portrait@(\d+),(\d+)' 
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'fit@(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'wp:scope:all@(\d+),(\d+)' "System Settings"
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'set_xy=(\d+),(\d+)' "System Settings"
sleep 1
stop_app
stop_session
start_session dark
sleep 1
shot dark-root-relogin-fit.png
python3 - "$OUT" <<'PYEOF' || fail "relogin pixels"
import sys
from PIL import Image
root = Image.open(sys.argv[1] + "/dark-root-relogin-fit.png").convert("RGB")
def near(c, want, tol=28):
    return all(abs(a - b) <= tol for a, b in zip(c, want))
assert near(root.getpixel((640, 60)), (220, 30, 30)), root.getpixel((640, 60))
assert not near(root.getpixel((60, 360)), root.getpixel((640, 360)), 10)
print("V229_RELOGIN ok")
PYEOF

# --- light/dark: custom survives, Aurora pair swaps ---
markhorctl theme set-mode light >/dev/null 2>&1 || true
sleep 2
shot light-root-custom-survives.png
grep "WALLPAPER_OK" "$TMPDIR/session.log" | tail -1 | grep -q "portrait" \
  || fail "custom wallpaper clobbered by light switch"
echo "V229_CUSTOM_SURVIVES_MODE ok"
launch_settings wallpaper
wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wp aurora"
shot light-wallpaper.png
click_scrolled "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" '[0-9]+:Aurora_Light@(\d+),(\d+)' 
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'set_xy=(\d+),(\d+)' "System Settings"
sleep 1; stop_app
markhorctl theme set-mode dark >/dev/null 2>&1 || true
sleep 2
grep "WALLPAPER_OK" "$TMPDIR/session.log" | tail -1 | grep -q "aurora-dark" \
  || fail "aurora pair did not swap to dark"
shot dark-root-aurora-pair.png
echo "V229_AURORA_PAIR ok"

# --- Theme Editor export/import panel ---
echo V229_STAGE theme-panel
launch_settings theme-editor
wait_log "$TMPDIR/settings.log" "SETTINGS_TE_GEOM" "te geom"
H1=$(cfg_hash)
click_scrolled "$TMPDIR/settings.log" "SETTINGS_TE_GEOM" 'export_xy=(\d+),(\d+)' 
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "export panel"
shot dark-theme-export-panel.png
xdotool key Escape; sleep 1
grep -q "SETTINGS_PANEL_CANCEL purpose=1" "$TMPDIR/settings.log" || fail "export cancel"
[ "$(cfg_hash)" = "$H1" ] || fail "export cancel not byte-exact"
[ ! -e "$HOME/Documents/my-theme.toml" ] || fail "export cancel wrote file"
click_scrolled "$TMPDIR/settings.log" "SETTINGS_TE_GEOM" 'export_xy=(\d+),(\d+)' 
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "export panel 2"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)' "System Settings"
sleep 1
[ -s "$HOME/Documents/my-theme.toml" ] || fail "export file missing"
grep -q "SETTINGS_TE_EXPORT" "$TMPDIR/settings.log" || fail "export log"
H2=$(cfg_hash)
click_scrolled "$TMPDIR/settings.log" "SETTINGS_TE_GEOM" 'import_xy=(\d+),(\d+)' 
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "import panel"
xdotool key Escape; sleep 1
grep -q "SETTINGS_PANEL_CANCEL purpose=2" "$TMPDIR/settings.log" || fail "import cancel"
[ "$(cfg_hash)" = "$H2" ] || fail "import cancel not byte-exact"
click_scrolled "$TMPDIR/settings.log" "SETTINGS_TE_GEOM" 'import_xy=(\d+),(\d+)' 
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "import panel 2"
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'search_xy=(\d+),(\d+)' "System Settings"
xdotool type "my-theme"; sleep 1
click_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)' "System Settings"
sleep 1
grep -q "SETTINGS_TE_IMPORT" "$TMPDIR/settings.log" || fail "import choose"
echo "V229_THEME_PANEL ok"
stop_app

# --- Photos: import panel + Set as Wallpaper (JPEG) ---
echo V229_STAGE photos
: > "$TMPDIR/photos.log"
markhor-photos >"$TMPDIR/photos.log" 2>&1 &
APP_PID=$!
wait_log "$TMPDIR/photos.log" "PHOTOS_HITS" "photos hits"
sleep 2
win_geo "Photos"
shot dark-photos.png
H3=$(cfg_hash)
click_log "$TMPDIR/photos.log" "PHOTOS_HITS" 'import@(\d+),(\d+)' "Photos"
wait_log "$TMPDIR/photos.log" "PHOTOS_OPEN_PANEL" "photos panel"
shot dark-photos-import-panel.png
xdotool key Escape; sleep 1
grep -q "PHOTOS_PANEL_CANCEL" "$TMPDIR/photos.log" || fail "photos panel cancel"
[ "$(cfg_hash)" = "$H3" ] || fail "photos cancel not byte-exact"
click_log "$TMPDIR/photos.log" "PHOTOS_HITS" 'import@(\d+),(\d+)' "Photos"
wait_log "$TMPDIR/photos.log" "PHOTOS_OPEN_PANEL" "photos panel 2"
click_log "$TMPDIR/photos.log" "PHOTOS_OPEN_PANEL" 'search_xy=(\d+),(\d+)' "Photos"
xdotool type "import-src"; sleep 1
click_log "$TMPDIR/photos.log" "PHOTOS_OPEN_PANEL" 'choose_xy=(\d+),(\d+)' "Photos"
sleep 1
grep -q "PHOTOS_IMPORTED count=2" "$TMPDIR/photos.log" || fail "photos import count"
echo "V229_PHOTOS_IMPORT ok"
# Set as Wallpaper on the first photo (context menu,
# keyboard: End -> Up -> Up = Set as Wallpaper).
win_geo "Photos"
set -- $(log_xy "$TMPDIR/photos.log" "PHOTOS_HITS" 'photo:0@(\d+),(\d+)')
xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 3
sleep 1
wait_log "$TMPDIR/photos.log" "PHOTOS_MENU" "photos menu"
shot dark-photos-menu.png
xdotool key End; sleep 0.5
xdotool key Up; sleep 0.5
xdotool key Up; sleep 0.5
grep "MENU_KEY" "$TMPDIR/photos.log" | tail -1
xdotool key Return; sleep 1
grep -q "PHOTOS_WALLPAPER .*scope=all" "$TMPDIR/photos.log" || fail "photos set wallpaper"
grep -q '\[default\]' "$CFG/wallpapers.toml" || fail "photos wallpaper default"
stop_app; sleep 1
shot dark-root-photos-wallpaper.png
echo "V229_PHOTOS_WALLPAPER ok"
stop_session

# ===== dark font17 comp-off =====
echo V229_STAGE font17
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
launch_settings wallpaper
wait_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" "wp font17"
shot dark-font17-wallpaper.png
click_log "$TMPDIR/settings.log" "SETTINGS_WALLPAPER_PAGE" 'add_xy=(\d+),(\d+)' "System Settings"
wait_log "$TMPDIR/settings.log" "SETTINGS_OPEN_PANEL" "panel font17"
shot dark-font17-open-panel.png
xdotool key Escape; sleep 1
stop_app
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V229_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
