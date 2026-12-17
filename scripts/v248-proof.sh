#!/bin/sh
# v248-proof.sh — login screen customisation (owner order
# 2026-12-17): Settings -> Login Screen with live preview,
# preview modal Apply/Cancel (cancel byte-exact), and the
# real markhor-lock in several layouts (centre card, left
# minimal, right no-box with power buttons, bottom), light
# and dark compositor-off. PID-scoped cleanup only.
# cleanup only; explicit guarded temp dirs.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.248; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v248-home-$RUN_ID"
PROOF_TMP="$PWD/target/v248-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/v248-home-*|"$PWD"/target/v248-tmp-*) rm -rf "$1" ;;
        *) echo "V248_FAIL: refusing cleanup of '$1'"; exit 1 ;;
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
    echo "V248_FAIL: $1"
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
    if [ -z "${V248_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V248_KEEP tmp=$PROOF_TMP"; fi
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
    USER=mahtab markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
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
export USER=mahtab
start_session light off
cat > "$CFG/login.toml" <<EOF
position = "center"
style = "card"
box_opacity = 0.85
box_radius = 28.0
greeting = "Welcome back"
avatar_image = "$PROOF_HOME/Pictures/me.png"
avatar_shape = "squircle"
accent = "orange"
EOF
markhor-settings --page login-screen >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_READY "$PROOF_TMP/settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 1; shot settings-login-screen.png
# Preview modal: click the position "change" button, move to
# Left, screenshot, then Esc — login.toml must stay byte-exact.
BEFORE=$(md5sum "$CFG/login.toml" | cut -d' ' -f1)
xdotool mousemove ${V248_MODAL_X:-685} ${V248_MODAL_Y:-438} click 1; sleep 1
xdotool key Down; sleep 1
shot login-position-modal.png
xdotool key Escape; sleep 1
AFTER=$(md5sum "$CFG/login.toml" | cut -d' ' -f1)
[ "$BEFORE" = "$AFTER" ] || fail "modal cancel wrote login.toml"
grep -q 'SETTINGS_MODAL open kind=login:position' "$PROOF_TMP/settings.log" || fail "login modal never opened"
echo "V248_MODAL_CANCEL_OK login.toml byte-exact"
stop_app
lock_shot lock-centre-card-light.png
cat > "$CFG/login.toml" <<EOF
position = "left"
style = "minimal"
clock_position = "above"
clock_format = "12"
show_logo = true
logo_position = "top-left"
wallpaper_image = "$PROOF_HOME/Pictures/login-wall.png"
wallpaper_blur = false
wallpaper_dim = 0.25
accent = "pink"
EOF
lock_shot lock-left-minimal.png
stop_session
start_session dark off
cat > "$CFG/login.toml" <<'EOF'
position = "right"
style = "none"
show_power = true
avatar_size = 112
greeting = "Good evening"
logo_position = "bottom"
accent = "green"
EOF
lock_shot lock-right-power-dark-comp-off.png
cat > "$CFG/login.toml" <<'EOF'
position = "bottom"
style = "card"
clock_position = "top"
show_username = false
show_avatar = false
offset_y = -30
EOF
lock_shot lock-bottom-card-dark.png
: > "$PROOF_TMP/settings.log"
markhor-settings --page login-screen >"$PROOF_TMP/settings.log" 2>&1 & APP_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_READY "$PROOF_TMP/settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 1; shot settings-login-dark.png; stop_app
stop_session
python3 - <<'PYEOF' || fail "shot pixel check"
from PIL import Image
import os
for name in sorted(os.listdir("docs/screenshots/v0.0.248")):
    if not name.endswith(".png"): continue
    im=Image.open(f"docs/screenshots/v0.0.248/{name}").convert("RGB")
    cols=len(set(im.resize((320,180)).getdata()))
    print("V248_SHOT",name,im.size,"colours",cols)
    assert im.size==(1280,720) and cols>40, name
PYEOF
echo "V248_PROOF_OK"
