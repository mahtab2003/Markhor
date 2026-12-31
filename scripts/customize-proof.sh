#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.6 customisation proof: changing TOML tokens changes the LIVE
# desktop, per component, with screenshots under
# docs/screenshots/v0.0.6/:
#   panel_height token  -> the panel window really becomes 40px
#   dock icon_size      -> the Dock window really grows
#   wallpaper           -> fresh profile is Markhor Highlands, an
#                          explicitly chosen Aurora pair then really
#                          darkens the desktop in Dark (WM log lines)
#   accent token        -> the calendar widget's today-circle turns red
#   font_size token     -> Settings re-renders with different pixels
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
CUST_HOME=/tmp/markhor-cust-home
export HOME="$CUST_HOME"
export XDG_RUNTIME_DIR=/tmp/markhor-cust-run
# v0.0.246 standing rule: never rm -rf a home directory or
# $HOME; only this guarded, explicit proof dir.
case "$CUST_HOME" in /tmp/markhor-cust-home) rm -rf "$CUST_HOME" "$XDG_RUNTIME_DIR" ;;
    *) echo "CUSTOMIZE_FAIL: refusing cleanup"; exit 1 ;; esac
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" docs/screenshots/v0.0.6
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
sleep 1

DISP=:94
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-cust-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # `|| true` on every pkill: /bin/sh is dash, and under `set -e`
    # a non-matching pkill (exit 1) aborts the trap at that line,
    # leaving Xvfb + components orphaned (proven by daily-driver
    # runs 1-2).  The supervisor's death does not kill its
    # children, so list them explicitly.
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

markhor-session >/tmp/markhor-cust-session.log 2>&1 &
sleep 5
grep -q "SESSION_STARTED" /tmp/markhor-cust-session.log
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
shot() { sh scripts/ov-capture.sh "docs/screenshots/v0.0.6/$1"; }
panel_h() { xwininfo -root -tree | grep "markhor-panel" | head -1 | sed 's/.* \([0-9]*\)x\([0-9]*\)+.*/\2/'; }
dock_h() { xwininfo -root -tree | grep "markhor-dock" | head -1 | sed 's/.* \([0-9]*\)x\([0-9]*\)+.*/\2/'; }

PH0=$(panel_h); DH0=$(dock_h)
echo "baseline panel_h=$PH0 dock_h=$DH0"
[ "$PH0" = "28" ] || { echo "CUSTOMIZE_FAIL: baseline panel height $PH0 != 28"; exit 1; }
shot customize-before.png

# 1. panel_height token (user metrics override, live reload).
printf 'panel_height = 40\n' > "$HOME/.config/markhor/metrics.toml"
sleep 2
PH1=$(panel_h)
echo "panel_height 40 -> panel window height $PH1"
[ "$PH1" = "40" ] || { echo "CUSTOMIZE_FAIL: panel did not resize to token"; exit 1; }
echo "CUSTOMIZE_PANEL_OK"

# 2. Dock icon size via dock.toml (what Settings writes).
printf 'icon_size = 64\n' > "$HOME/.config/markhor/dock.toml"
sleep 2
DH1=$(dock_h)
echo "dock icon_size 64 -> dock window height $DH0 -> $DH1"
[ "$DH1" -gt "$DH0" ] || { echo "CUSTOMIZE_FAIL: dock did not grow"; exit 1; }
echo "CUSTOMIZE_DOCK_OK"

# 3. Wallpaper. A fresh profile (nothing stored) starts on
#    Markhor's own Highlands, Light and Dark alike -- a single
#    wallpaper, not a pair, so Dark must NOT swap it away.
grep "WALLPAPER_OK" /tmp/markhor-cust-session.log | tail -1 | grep -q "image:markhor-highlands.png" || { echo "CUSTOMIZE_FAIL: fresh profile is not Highlands"; grep WALLPAPER /tmp/markhor-cust-session.log | tail -5; exit 1; }
markhorctl theme set-mode dark >/dev/null
sleep 3
grep "WALLPAPER_OK" /tmp/markhor-cust-session.log | tail -1 | grep -q "image:markhor-highlands.png" || { echo "CUSTOMIZE_FAIL: Dark swapped the single default away"; grep WALLPAPER /tmp/markhor-cust-session.log | tail -5; exit 1; }
shot customize-highlands-dark.png
markhorctl theme set-mode light >/dev/null
sleep 3
echo "CUSTOMIZE_DEFAULT_WALLPAPER_OK markhor-highlands.png light+dark"
#    Then an EXPLICIT choice still works live: pick the Aurora
#    pair the way Settings writes it (wallpapers.toml [default]),
#    the WM must render Aurora Light, Dark must swap the pair to
#    Aurora Dark, and the desktop must actually get darker.
printf '[default]\nsource = "image"\nfile = "aurora-light.png"\nmode = "fill"\n' > "$HOME/.config/markhor/wallpapers.toml"
sleep 3
grep "WALLPAPER_OK" /tmp/markhor-cust-session.log | tail -1 | grep -q "image:aurora-light.png" || { echo "CUSTOMIZE_FAIL: chosen Aurora Light not rendered"; grep WALLPAPER /tmp/markhor-cust-session.log | tail -5; exit 1; }
shot customize-aurora-light.png
MEAN0=$(convert docs/screenshots/v0.0.6/customize-aurora-light.png -crop 300x200+40+500 +repage -colorspace Gray -format "%[fx:mean]" info:)
markhorctl theme set-mode dark >/dev/null
sleep 3
grep "WALLPAPER_OK" /tmp/markhor-cust-session.log | tail -1 | grep -q "image:aurora-dark.png" || { echo "CUSTOMIZE_FAIL: dark wallpaper not rendered"; tail -5 /tmp/markhor-cust-session.log; exit 1; }
shot customize-dark.png
MEAN1=$(convert docs/screenshots/v0.0.6/customize-dark.png -crop 300x200+40+500 +repage -colorspace Gray -format "%[fx:mean]" info:)
echo "desktop mean brightness $MEAN0 -> $MEAN1"
awk "BEGIN{exit !($MEAN1 < $MEAN0 - 0.05)}" || { echo "CUSTOMIZE_FAIL: desktop did not darken"; exit 1; }
echo "CUSTOMIZE_WALLPAPER_OK"

# 4. Accent token: back to light, set accent red; the calendar
#    widget's today-circle must turn red.
markhorctl theme set-mode light >/dev/null
sleep 2
markhorctl theme set-accent '#ff375f' >/dev/null
sleep 2
shot customize-accent.png
# Calendar widget sits top-right (248 wide at x=sw-264, calendar below
# the clock): crop its area and count red-ish pixels.
RED=$(convert docs/screenshots/v0.0.6/customize-accent.png -crop 248x340+1016+40 +repage -fx "((r>0.7)*(g<0.45)*(b<0.55))" -format "%[fx:mean*w*h]" info:)
echo "red accent pixels in widget area: $RED"
awk "BEGIN{exit !($RED > 20)}" || { echo "CUSTOMIZE_FAIL: accent change not visible in widget"; exit 1; }
echo "CUSTOMIZE_ACCENT_OK"

# 5. Font size token: Settings re-renders measurably differently.
markhor-settings >/tmp/markhor-cust-settings.log 2>&1 &
sleep 3
shot customize-font13.png
printf 'panel_height = 40\nfont_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
sleep 2
shot customize-font17.png
H13=$(md5sum docs/screenshots/v0.0.6/customize-font13.png | cut -d' ' -f1)
H17=$(md5sum docs/screenshots/v0.0.6/customize-font17.png | cut -d' ' -f1)
[ "$H13" != "$H17" ] || { echo "CUSTOMIZE_FAIL: font_size token changed nothing on screen"; exit 1; }
grep -q "font_size = 17" "$HOME/.config/markhor/metrics.toml" || { echo "CUSTOMIZE_FAIL: metrics.toml lost"; exit 1; }
echo "CUSTOMIZE_FONT_OK"

# --- Step 9 (v0.0.7, addendum 2): Motion tokens change real runtime
# behaviour. Minimise measures its own duration into
# _MARKHOR_LAST_ANIM_MS: baseline (160 ms x 1.0), then animation_scale=2
# (must grow), then reduce_motion=true (must be 0 = instant).
anim_ms() { xprop -root _MARKHOR_LAST_ANIM_MS 2>/dev/null | grep -o "[0-9]*$"; }
wait_win() { # wait_win <name-regex> <tries>
    _i=0
    while [ $_i -lt "$2" ]; do
        for _cand in $(xdotool search --name "$1" 2>/dev/null); do
            if xwininfo -id "$_cand" 2>/dev/null | grep -q "IsViewable"; then echo "$_cand"; return 0; fi
        done
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
set_metric() { # set_metric key value -- edits theme.toml [metrics]
    python3 - "$HOME/.config/markhor/theme.toml" "$1" "$2" <<'PYEOF'
import re, sys
path, key, val = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path).read()
if re.search(rf"(?m)^{key} = .*$", text):
    text = re.sub(rf"(?m)^{key} = .*$", f"{key} = {val}", text)
elif "[metrics]" in text:
    text = text.replace("[metrics]", f"[metrics]\n{key} = {val}", 1)
else:
    text += f"\n[metrics]\n{key} = {val}\n"
open(path, "w").write(text)
PYEOF
}
xfce4-terminal >/tmp/markhor-cp-termA.log 2>&1 &
wait_win "Terminal" 40 >/dev/null || { echo "CUSTOMIZE_FAIL: motion terminal A"; exit 1; }
sleep 1
markhorctl wm minimise; sleep 1
BASE=$(anim_ms)
[ -n "$BASE" ] && [ "$BASE" -ge 100 ] && [ "$BASE" -le 600 ] || { echo "CUSTOMIZE_FAIL: baseline anim ${BASE}ms out of range"; exit 1; }
echo "motion baseline: ${BASE}ms"
set_metric animation_scale 2.0
sleep 3 # theme poll cycle
xfce4-terminal >/tmp/markhor-cp-termB.log 2>&1 &
wait_win "Terminal" 40 >/dev/null || { echo "CUSTOMIZE_FAIL: motion terminal B"; exit 1; }
sleep 1
markhorctl wm minimise; sleep 2
SCALED=$(anim_ms)
[ -n "$SCALED" ] && [ "$SCALED" -ge 260 ] || { echo "CUSTOMIZE_FAIL: scaled anim ${SCALED}ms did not grow (baseline $BASE)"; exit 1; }
echo "motion scale=2: ${SCALED}ms"
set_metric reduce_motion true
sleep 3
xfce4-terminal >/tmp/markhor-cp-termC.log 2>&1 &
wait_win "Terminal" 40 >/dev/null || { echo "CUSTOMIZE_FAIL: motion terminal C"; exit 1; }
sleep 1
markhorctl wm minimise; sleep 1
REDUCED=$(anim_ms)
[ "$REDUCED" = "0" ] || { echo "CUSTOMIZE_FAIL: reduce_motion anim ${REDUCED}ms, expected 0 (instant)"; exit 1; }
echo "CUSTOMIZE_MOTION_OK base=${BASE}ms scaled=${SCALED}ms reduced=0ms"

# --- Step 10 (v0.0.8): icon_theme token switch re-renders the Dock
# and Markpad with the other vendored mac-style theme's glyphs.
mkdir -p docs/screenshots/v0.0.8
shot8() { OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT=/tmp/markhor-cust-ov.rgb \
    "$PWD/target/debug/examples/ovdump" >/dev/null 2>&1 || { echo "CUSTOMIZE_FAIL: ovdump $1"; exit 1; }
  python3 - "/tmp/markhor-cust-ov.rgb" "docs/screenshots/v0.0.8/$1" <<'PYEOF'
import sys
from PIL import Image
raw, out = sys.argv[1], sys.argv[2]
d = open(raw, 'rb').read(); w, h = 1280, 800
im = Image.new('RGB', (w, h)); px = im.load()
for y in range(h):
    for x in range(w):
        o = (y*w+x)*4; b, g, r = d[o], d[o+1], d[o+2]; px[x, y] = (r, g, b)
im.save(out)
PYEOF
}
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
shot8 icontheme-whitesur.png
DOCK_A=$(convert docs/screenshots/v0.0.8/icontheme-whitesur.png -crop 700x130+290+662 +repage -format "%#" info:)
python3 - "$HOME/.config/markhor/theme.toml" <<'PYEOF'
import re, sys
path = sys.argv[1]
text = open(path).read()
if re.search(r'(?m)^icon_theme = .*$', text):
    text = re.sub(r'(?m)^icon_theme = .*$', 'icon_theme = "MacTahoe"', text)
else:
    text = 'icon_theme = "MacTahoe"\n' + text
open(path, "w").write(text)
PYEOF
sleep 5 # components poll theme.toml; first MacTahoe icons rasterise on demand
shot8 icontheme-mactahoe-dock.png
DOCK_B=$(convert docs/screenshots/v0.0.8/icontheme-mactahoe-dock.png -crop 700x130+290+662 +repage -format "%#" info:)
echo "dock strip signature $DOCK_A -> $DOCK_B"
[ "$DOCK_A" != "$DOCK_B" ] || { echo "CUSTOMIZE_FAIL: icon_theme switch did not change the Dock"; exit 1; }
markhorctl launcher launchpad >/dev/null
sleep 4
shot8 icontheme-mactahoe-launchpad.png
markhorctl launcher launchpad >/dev/null
sleep 1
echo "CUSTOMIZE_ICON_THEME_OK"

# --- Step 11 (v0.0.8): scroll tokens — Markpad pagination honours
# the wheel + page dots + the direction token; the WM honours the
# double_click_ms token.
mkdir -p "$HOME/.local/share/applications"
for i in $(seq -w 1 40); do
    cat > "$HOME/.local/share/applications/nxproof-$i.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Proof App $i
Exec=/bin/true
Icon=utilities-terminal
Terminal=false
EOF
done
set_metric() { python3 - "$1" "$2" <<'PYEOF'
import re, sys
key, val = sys.argv[1], sys.argv[2]
path = __import__("os").path.expanduser("~/.config/markhor/metrics.toml")
try:
    text = open(path).read()
except FileNotFoundError:
    text = ""
line = f'{key} = {val}'
if re.search(rf'(?m)^{key} = .*$', text):
    text = re.sub(rf'(?m)^{key} = .*$', line, text)
else:
    text = line + "\n" + text
open(path, "w").write(text)
PYEOF
}
grid_sig() { convert "docs/screenshots/v0.0.8/$1" -crop 880x560+200+110 +repage -format "%#" info:; }
markhorctl launcher launchpad >/dev/null
sleep 3
shot8 lp-page1.png
SIG_A=$(grid_sig lp-page1.png)
xdotool mousemove 644 774 click 1
sleep 1
shot8 lp-page2.png
SIG_B=$(grid_sig lp-page2.png)
echo "launchpad page signatures: p1=$SIG_A p2=$SIG_B"
[ "$SIG_A" != "$SIG_B" ] || { echo "CUSTOMIZE_FAIL: page dot click did not change the Markpad page"; exit 1; }
# v0.0.56: the dot click must have paged, not dismissed Markpad
# to the desktop (the stale-scan failure mode: 1 page, no dots,
# click on empty veil hides it and the signature still changes).
[ -n "$(xdotool search --onlyvisible --name markhor-launcher 2>/dev/null)" ] || { echo "CUSTOMIZE_FAIL: Markpad not open after page dot click"; exit 1; }
# Natural (default): wheel down steps BACK a page. The page
# change is a slide animation; wait for it to settle before
# capturing (a mid-slide frame has its own signature — seen on
# the loaded gate box, where 1 s was not enough).
xdotool mousemove 640 400 click 5
sleep 3
shot8 lp-natural.png
SIG_C=$(grid_sig lp-natural.png)
[ "$SIG_C" = "$SIG_A" ] || { echo "CUSTOMIZE_FAIL: natural wheel-down did not return to page 1 ($SIG_C != $SIG_A)"; exit 1; }
# Traditional: wheel down steps FORWARD a page.
set_metric scroll_direction '"traditional"'
sleep 2
xdotool mousemove 640 400 click 5
sleep 3
shot8 lp-traditional.png
SIG_D=$(grid_sig lp-traditional.png)
[ "$SIG_D" = "$SIG_B" ] || { echo "CUSTOMIZE_FAIL: traditional wheel-down did not advance to page 2 ($SIG_D != $SIG_B)"; exit 1; }
set_metric scroll_direction '"natural"'
markhorctl launcher launchpad >/dev/null
sleep 1
rm -f "$HOME"/.local/share/applications/nxproof-*.desktop
echo "CUSTOMIZE_PAGINATION_OK"

# WM double-click interval token: 300 ms-apart clicks must NOT
# maximise at a 100 ms setting and MUST maximise at 800 ms.
set_metric double_click_ms 100
sleep 2
BEFORE=$(xdotool search --name "Terminal -" | sort | tr '\n' ' ')
setsid xfce4-terminal >/dev/null 2>&1 &
sleep 3
TWID=""
for cand in $(xdotool search --name "Terminal -"); do
    case " $BEFORE " in *" $cand "*) ;; *) TWID=$cand ;; esac
done
[ -n "$TWID" ] || { echo "CUSTOMIZE_FAIL: no NEW terminal window for the double-click proof"; exit 1; }
xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 1
eval "$(xdotool getwindowgeometry --shell "$TWID")"
W0=$WIDTH
# Frame lookup via the root tree (same method as drag-proof.sh:
# markhor-wm does not publish _NET_FRAME_EXTENTS).
_t=$TWID
case "$_t" in *[!0-9]*|'') ;; *) _t=$(printf '0x%x' "$_t");; esac
FRAME=$(xwininfo -root -tree | awk -v target="$_t" '
    { match($0, /^ */); ind = RLENGTH; id = $1;
      if (id == target) { print parent; exit }
      if (ind <= 5) { parent = id } }')
[ -n "$FRAME" ] || { echo "CUSTOMIZE_FAIL: no frame window for the terminal"; exit 1; }
FX=$(xwininfo -id "$FRAME" | awk '/Absolute upper-left X/ {print $4}')
FY=$(xwininfo -id "$FRAME" | awk '/Absolute upper-left Y/ {print $4}')
FW=$(xwininfo -id "$FRAME" | awk '/^  Width/ {print $2}')
TX=$((FX + FW / 2)); TY=$((FY + 14))
xdotool mousemove $TX $TY click 1
sleep 0.3
xdotool mousemove $TX $TY click 1
sleep 1
eval "$(xdotool getwindowgeometry --shell "$TWID")"
echo "double-click @100ms token: width $W0 -> $WIDTH (must be unchanged)"
[ "$WIDTH" = "$W0" ] || { echo "CUSTOMIZE_FAIL: window maximised despite double_click_ms=100"; exit 1; }
set_metric double_click_ms 800
sleep 2
xdotool mousemove $TX $TY click 1
sleep 0.3
xdotool mousemove $TX $TY click 1
sleep 1
eval "$(xdotool getwindowgeometry --shell "$TWID")"
echo "double-click @800ms token: width $W0 -> $WIDTH (must grow)"
[ "$WIDTH" -gt "$W0" ] || { echo "CUSTOMIZE_FAIL: window did not maximise with double_click_ms=800"; exit 1; }
set_metric double_click_ms 350
xdotool windowclose "$TWID" 2>/dev/null || true
sleep 1
echo "CUSTOMIZE_DBLCLICK_OK"

# --- Step 12 (v0.0.9, items B + F): shadow tokens are live, a hot
# corner fires Mission Deck, and the Dock grows a recents entry
# after an app is launched and closed.
shot9() { OV_ID="$OV" OV_W=1280 OV_H=800 OV_OUT=/tmp/markhor-cust9.rgb "$PWD/target/debug/examples/ovdump" >/dev/null 2>&1; }
strip_md5() { python3 - <<'PYEOF'
import hashlib
from PIL import Image
d = open('/tmp/markhor-cust9.rgb', 'rb').read()
img = Image.frombytes('RGB', (1280, 800), d, 'raw', 'BGRX').crop((300, 690, 980, 800))
print(hashlib.md5(img.tobytes()).hexdigest())
PYEOF
}
dock_w() { xwininfo -root -tree | grep "markhor-dock" | head -1 | sed 's/.* \([0-9]*\)x\([0-9]*\)+.*/\1/'; }
shot9; STRIP_A=$(strip_md5)
set_metric shadow_alpha 0.0
sleep 2
shot9; STRIP_B=$(strip_md5)
echo "dock strip signature shadow_alpha 0.38 -> 0.0: $STRIP_A -> $STRIP_B"
[ "$STRIP_A" != "$STRIP_B" ] || { echo "CUSTOMIZE_FAIL: shadow_alpha token did not change the Dock's shadow"; exit 1; }
set_metric shadow_alpha 0.38
sleep 1
echo "CUSTOMIZE_SHADOW_OK"

printf 'top_left = "mission-control"\n' > "$HOME/.config/markhor/corners.toml"
xdotool mousemove 640 400
sleep 1
xdotool mousemove 2 2
sleep 2
grep -q "HOT_CORNER 0 mission-control" /tmp/markhor-cust-session.log || { echo "CUSTOMIZE_FAIL: hot corner did not fire Mission Deck"; exit 1; }
xwininfo -root -tree | grep -q "markhor-mission-control" || { echo "CUSTOMIZE_FAIL: Mission Deck window did not open from the hot corner"; exit 1; }
markhorctl wm mission-control >/dev/null
sleep 1
printf 'top_left = "none"\n' > "$HOME/.config/markhor/corners.toml"
echo "CUSTOMIZE_HOTCORNER_OK"

cat > "$HOME/.local/share/applications/nxproof-rec.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Recents Proof App
Exec=markhor-calculator
Icon=utilities-terminal
Terminal=false
Categories=Utility;
EOF
DW0=$(dock_w)
markhorctl launcher launchpad >/dev/null
sleep 3
xdotool type "Recents Proof"
sleep 1
xdotool key Return
sleep 3
grep -q "nxproof-rec" "$HOME/.local/share/markhor/recent-apps.json" || { echo "CUSTOMIZE_FAIL: launch was not recorded in recent-apps.json"; exit 1; }
xdotool search --name "^Calculator$" windowclose 2>/dev/null || true
sleep 2
DW1=$(dock_w)
echo "dock width before/after recents: $DW0 -> $DW1"
[ "$DW1" -gt "$DW0" ] || { echo "CUSTOMIZE_FAIL: Dock did not grow a recents entry"; exit 1; }
rm -f "$HOME/.local/share/applications/nxproof-rec.desktop"
echo "CUSTOMIZE_RECENTS_OK"
echo "CUSTOMIZE_PROOF_OK"
