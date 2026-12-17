#!/bin/sh
# v249-proof.sh — login screen customisation (owner order
# v249-proof.sh - login restyle + further customisation +
# Dock-above-lock fix (owner 2026-12-17). Measured gaps from
# LOCK_LAYOUT + screenshot ink, Dock unmapped while locked,
# input grab typed dots, styles/narrow/large text.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.249; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v249-home-$RUN_ID"
PROOF_TMP="$PWD/target/v249-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/v249-home-*|"$PWD"/target/v249-tmp-*) rm -rf "$1" ;;
        *) echo "V249_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
export HOME="$PROOF_HOME"
export TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" "$PROOF_HOME/Desktop" \
  "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" \
  "$PROOF_HOME/.local/share/applications" "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$PROOF_HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"
SW=1280; SH=720; COMP=off
fail() {
    echo "V249_FAIL: $1"
    tail -30 "$PROOF_TMP/session.log" 2>/dev/null || true
    tail -15 "$PROOF_TMP/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; PROBE_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app; kill_pid "$PROBE_PID"
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V249_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V249_KEEP tmp=$PROOF_TMP"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode $2 comp
    COMP=$2
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$2" > "$CFG/wm.toml"
    : > "$PROOF_TMP/session.log"
    markhor-session >"$PROOF_TMP/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" || fail "session $1/$2"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    if [ "$COMP" = "on" ]; then
        sh scripts/ov-capture.sh "$OUT/$1" $SW $SH || fail "capture $1"
    else
        ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
        OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
            target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
        python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    fi
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}


lock_shot() { # $1 file
    : > "$PROOF_TMP/lock.log"
    USER=alex markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    sleep 1; shot "$1"; stop_app
}
# custom picture + wallpaper fixtures (own generated art)
python3 - "$PROOF_HOME" <<'PYEOF'
from PIL import Image, ImageDraw
import sys
home=sys.argv[1]
im=Image.new("RGB",(240,240),(20,90,140)); d=ImageDraw.Draw(im)
d.ellipse([60,40,180,160],fill=(240,200,160)); d.ellipse([30,170,210,260],fill=(30,160,90))
im.save(f"{home}/Pictures/me.png")
w=Image.new("RGB",(1280,720))
for y in range(720):
    for x in range(0,1280,8):
        w.paste((int(20+x/8), int(60+y/6), 160), (x,y,x+8,y+1))
w.save(f"{home}/Pictures/login-wall.png")
PYEOF
export USER=alex
LAYOUTS="$PROOF_TMP/layouts.txt"; : > "$LAYOUTS"
lock_shot() { # $1 file  (redefined: records layout)
    : > "$PROOF_TMP/lock.log"
    USER=alex markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q LOCK_READY "$PROOF_TMP/lock.log" || fail "lock $1"
    sleep 1; shot "$1"
    echo "$1 $(grep -m1 LOCK_LAYOUT "$PROOF_TMP/lock.log")" >> "$LAYOUTS"
    stop_app
}
start_session light off
sleep 1; shot desktop-comp-off.png
xwininfo -root -tree | grep '"markhor-dock"' > "$PROOF_TMP/dock-geom.txt" || true
cp "$PROOF_TMP/dock-geom.txt" "$PROOF_TMP/dock-geom-keep.txt"
cat > "$CFG/login.toml" <<EOF
position = "center"
style = "card"
box_opacity = 0.92
greeting = "Welcome back"
avatar_image = "$PROOF_HOME/Pictures/me.png"
avatar_shape = "squircle"
avatar_ring = "accent"
accent = "orange"
show_power = true
show_keyboard = true
show_session = true
EOF
markhor-settings --page login-screen >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_READY "$PROOF_TMP/settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 1; shot settings-login-screen.png
if true; then
  BEFORE=$(md5sum "$CFG/login.toml" | cut -d' ' -f1)
  xdotool mousemove ${V249_MODAL_X:-685} ${V249_MODAL_Y:-532} click 1; sleep 1
  xdotool key Down; sleep 1
  shot login-spacing-modal.png
  xdotool key Escape; sleep 1
  AFTER=$(md5sum "$CFG/login.toml" | cut -d' ' -f1)
  [ "$BEFORE" = "$AFTER" ] || fail "modal cancel wrote login.toml"
  grep -q 'SETTINGS_MODAL open kind=login:density' "$PROOF_TMP/settings.log" || fail "density modal never opened"
  echo "V249_MODAL_CANCEL_OK login.toml byte-exact"
  # One-click preset: Left Minimal writes a complete look,
  # keeping the greeting; then restore the centre config.
  xdotool mousemove 627 484 click 1; sleep 1
  grep -q 'SETTINGS_LOGIN preset left-minimal' "$PROOF_TMP/settings.log" || fail "preset click missed"
  grep -q 'position = "left"' "$CFG/login.toml" || fail "preset did not write position"
  grep -q 'Welcome back' "$CFG/login.toml" || fail "preset lost greeting"
  echo "V249_PRESET_OK left-minimal greeting kept"
  cat > "$CFG/login.toml" <<EOF2
position = "center"
style = "card"
box_opacity = 0.92
greeting = "Welcome back"
avatar_image = "$PROOF_HOME/Pictures/me.png"
avatar_shape = "squircle"
avatar_ring = "accent"
accent = "orange"
show_power = true
show_keyboard = true
show_session = true
EOF2
fi
stop_app
xwininfo -root -tree > "$PROOF_TMP/tree-before.txt"
grep -q '"markhor-dock"' "$PROOF_TMP/tree-before.txt" || fail "dock not in tree before lock"
: > "$PROOF_TMP/lock.log"
USER=alex markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 2
xwininfo -root -tree > "$PROOF_TMP/tree-locked.txt"
DOCK_ID=$(grep '"markhor-dock"' "$PROOF_TMP/tree-locked.txt" | awk '{print $1}')
xwininfo -id "$DOCK_ID" | grep -q "Map State: IsUnMapped" || { xwininfo -id "$DOCK_ID"; fail "dock still viewable while locked"; }
# Lock is the topmost root child too.
grep -m1 -E '^     0x' "$PROOF_TMP/tree-locked.txt" | grep -q '"markhor-lock"' || fail "lock not topmost"
grep -q '"markhor-lock"' "$PROOF_TMP/tree-locked.txt" || fail "lock not in tree"
echo "V249_DOCK_UNMAPPED_WHILE_LOCKED"
shot lock-centre-card-light.png
echo "lock-centre-card-light.png $(grep -m1 LOCK_LAYOUT "$PROOF_TMP/lock.log")" >> "$LAYOUTS"
# Typing is proved, never published: the capture stays in tmp.
xdotool key a b c d e f; sleep 1; shot lock-typed.png
mv "$OUT/lock-typed.png" "$PROOF_TMP/lock-typed.png"
stop_app; sleep 2
xwininfo -root -tree > "$PROOF_TMP/tree-after.txt"
DOCK_ID=$(grep '"markhor-dock"' "$PROOF_TMP/tree-after.txt" | awk '{print $1}')
xwininfo -id "$DOCK_ID" | grep -q "Map State: IsViewable" || fail "dock did not return after lock"
echo "V249_DOCK_RETURNED"
cat > "$CFG/login.toml" <<EOF
position = "left"
style = "minimal"
clock_position = "above"
clock_format = "12"
clock_seconds = true
date_format = "short"
clock_font = "serif"
clock_weight = "semibold"
density = "compact"
input_style = "rounded"
logo_position = "top-left"
logo_variant = "accent"
wallpaper_image = "$PROOF_HOME/Pictures/login-wall.png"
wallpaper_blur = false
wallpaper_dim = 0.25
accent = "pink"
EOF
lock_shot lock-left-minimal-compact.png
stop_session
start_session dark off
cat > "$CFG/login.toml" <<'EOF'
position = "right"
style = "none"
show_power = true
show_keyboard = true
avatar_size = 104
avatar_ring = "white"
greeting = "Good evening"
clock_size = "large"
date_format = "numeric"
logo_position = "bottom"
accent = "green"
density = "spacious"
EOF
lock_shot lock-right-power-dark-comp-off.png
cat > "$CFG/login.toml" <<'EOF'
style = "none"
background = "gradient"
input_style = "underline"
clock_weight = "normal"
clock_size = "large"
clock_font = "mono"
show_logo = false
density = "spacious"
accent = "blue"
greeting = "Welcome"
EOF
lock_shot lock-gradient-underline-dark.png
cat > "$CFG/login.toml" <<'EOF'
position = "bottom"
style = "card"
background = "solid"
show_power = true
EOF
lock_shot lock-bottom-solid-dark.png
stop_session
printf 'mode = "light"\n' > "$CFG/theme.toml"
Xvfb $DISP2 -screen 0 640x720x24 >/dev/null 2>&1 & XV2=$!; sleep 1
SW=640; SH=720; DISPLAY=$DISP2; export DISPLAY
cat > "$CFG/login.toml" <<'EOF'
style = "card"
greeting = "Welcome back"
show_power = true
show_keyboard = true
EOF
lock_shot lock-narrow-640.png
printf 'font_size = 20.0\n' > "$CFG/metrics.toml"
lock_shot lock-narrow-large-text.png
rm -f "$CFG/metrics.toml"
kill_pid "$XV2"
cat "$LAYOUTS"
V249_TYPED="$PROOF_TMP/lock-typed.png" V249_DOCK_GEOM="$PROOF_TMP/dock-geom-keep.txt" python3 - "$LAYOUTS" <<'PYIN' || fail "measured spacing / shot check"
from PIL import Image
import os, re, sys
layouts={}
for line in open(sys.argv[1]):
    m=re.match(r"(\S+) LOCK_LAYOUT box=(\d+),(\d+),(\d+),(\d+) avatar_y=(\d+) greeting_y=(\d+) user_y=(\d+) pill=(\d+),(\d+),(\d+) clock_bottom=(\d+) message_y=(\d+) logo=(\d+),(\d+) power_y=(\d+) pad=(\d+) avatar_gap=(\d+) text_gap=(\d+) field_gap=(\d+) block_gap=(\d+)",line)
    assert m, line
    v=[int(x) for x in m.groups()[1:]]; layouts[m.group(1)]=v
    bx,by,bw,bh,av,gr,us,py,pw,ph,cb,msg,lx,ly,powy,pad,ag,tg,fg,bg=v
    assert av-by==pad and by+bh-(py+ph)==pad, (m.group(1),"pad",av-by,by+bh-(py+ph),pad)
    assert (bw-pw)/2>=32, (m.group(1),"field inset",(bw-pw)/2)
    assert cb<=by, (m.group(1),"clock overlaps",cb,by)
    print(f"V249_GAPS {m.group(1)} pad={pad} avatar_gap={ag} text_gap={tg} field_gap={fg} clock_to_box={by-cb} field_inset={(bw-pw)//2} pill={pw}x{ph} box={bw}x{bh}")
for name in sorted(os.listdir("docs/screenshots/v0.0.249")):
    if not name.endswith(".png"): continue
    im=Image.open(f"docs/screenshots/v0.0.249/{name}").convert("RGB")
    cols=len(set(im.resize((320,180)).getdata()))
    print("V249_SHOT",name,im.size,"colours",cols)
    assert cols>30, name
im=Image.open("docs/screenshots/v0.0.249/lock-centre-card-light.png").convert("RGB")
bx,by,bw,bh,av,gr,us,py,pw,ph,cb,msg,lx,ly,powy,pad,ag,tg,fg,bg=layouts["lock-centre-card-light.png"]
def dark_rows(x0,x1,y0,y1):
    return [y for y in range(y0,y1) if sum(1 for x in range(x0,x1) if sum(im.getpixel((x,y)))<260)>3]
g=dark_rows(bx+60,bx+bw-60,gr,us); u=dark_rows(bx+60,bx+bw-60,us,py)
assert g and u, ("ink rows",g[:3],u[:3])
print(f"V249_INK greeting={g[0]}..{g[-1]} user={u[0]}..{u[-1]} ink_gap_greeting_user={u[0]-g[-1]-1} ink_gap_user_field={py-u[-1]-1} avatar_to_greeting_ink={g[0]-(av+84)}")
assert u[0]-g[-1]>=4 and py-u[-1]>=10
b=Image.open(os.environ["V249_TYPED"]).convert("RGB")
cx=bx+bw//2
diff=sum(1 for y in range(py,py+ph) for x in range(cx-pw//2,cx+pw//2) if im.getpixel((x,y))!=b.getpixel((x,y)))
print("V249_TYPED_DIFF_PX",diff); assert diff>200
# server findings: comp-off Dock corners must not be black, widgets visible
import re as _re
geom=open(os.environ["V249_DOCK_GEOM"]).read()
m=_re.search(r"(\d+)x(\d+)\+(\d+)\+(\d+)",geom); assert m,geom
dw,dh,dx,dy=[int(x) for x in m.groups()]
d=Image.open("docs/screenshots/v0.0.249/desktop-comp-off.png").convert("RGB")
corners=[d.getpixel((dx+1,dy+1)),d.getpixel((dx+dw-2,dy+1)),d.getpixel((dx+1,dy+dh-2)),d.getpixel((dx+dw-2,dy+dh-2))]
print("V249_DOCK_CORNERS",dx,dy,dw,dh,corners)
assert all(sum(c)>60 for c in corners), "black dock corners comp-off"
light=sum(1 for y in range(36,130) for x in range(1016,1264) if sum(d.getpixel((x,y)))>660)
print("V249_WIDGET_LIGHT_PX",light); assert light>3000, "clock widget not visible"
PYIN
echo "V249_PROOF_OK"
