#!/bin/sh
# v012-proof.sh - 0.1.2 minimal login redesign (owner: minimal
# design sucks; demo identity alex only). True preset clicks in
# Settings, real lock captures light/dark comp-off, measured gaps,
# ink-edge alignment, classic/centre-card unbroken, narrow large text.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.1.2; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v012-home-$RUN_ID"
PROOF_TMP="$PWD/target/v012-tmp-$RUN_ID"
safe_rm() { # only our own guarded proof dirs, never home/root
    case "$1" in
        "$PWD"/target/v012-home-*|"$PWD"/target/v012-tmp-*) rm -rf "$1" ;;
        *) echo "V012_FAIL: refusing cleanup of '$1'"; exit 1 ;;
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
    echo "V012_FAIL: $1"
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
    if [ -z "${V012_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V012_KEEP tmp=$PROOF_TMP"; fi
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

LAYOUTS="$PROOF_TMP/layouts.txt"; : > "$LAYOUTS"
[ "$USER" = "alex" ] || fail "USER is not alex"
lock_shot() {
    : > "$PROOF_TMP/lock.log"
    markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q "LOCK_READY user=alex" "$PROOF_TMP/lock.log" || fail "lock $1 not demo user"
    sleep 1; shot "$1"
    echo "$1 $(grep -m1 LOCK_LAYOUT "$PROOF_TMP/lock.log")" >> "$LAYOUTS"
    stop_app; sleep 1
}
start_session light off
markhor-settings --page login-screen >"$PROOF_TMP/settings.log" 2>&1 & SET_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_READY "$PROOF_TMP/settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
sleep 1
preset() { # $1 name $2 x $3 y
    xdotool mousemove $2 $3 click 1; sleep 1
    grep -q "SETTINGS_LOGIN preset $1" "$PROOF_TMP/settings.log" || fail "preset $1 click missed"
    echo "V012_PRESET_OK $1"
}
shot settings-before.png; mv "$OUT/settings-before.png" "$PROOF_TMP/settings-before.png"
preset minimal 739 484
shot settings-login-minimal.png
lock_shot lock-minimal-light.png
cp "$CFG/login.toml" "$PROOF_TMP/minimal.toml"
preset left-minimal 627 484
lock_shot lock-left-minimal-light.png
cp "$CFG/login.toml" "$PROOF_TMP/left.toml"
preset classic 627 436
lock_shot lock-classic-light.png
preset centre-card 739 436
lock_shot lock-centre-card-light.png
kill_pid "$SET_PID"; sleep 1
stop_session
start_session dark off
cp "$PROOF_TMP/minimal.toml" "$CFG/login.toml"
lock_shot lock-minimal-dark-comp-off.png
cp "$PROOF_TMP/left.toml" "$CFG/login.toml"
lock_shot lock-left-minimal-dark-comp-off.png
stop_session
# Narrow + large text, true minimal config
printf 'mode = "light"\n' > "$CFG/theme.toml"
cp "$PROOF_TMP/minimal.toml" "$CFG/login.toml"
Xvfb $DISP2 -screen 0 640x720x24 >/dev/null 2>&1 & XV2=$!; sleep 1
SW=640; SH=720; DISPLAY=$DISP2; export DISPLAY
printf 'font_size = 20.0\n' > "$CFG/metrics.toml"
lock_shot lock-minimal-narrow-large-text.png
rm -f "$CFG/metrics.toml"
kill_pid "$XV2"
cat "$LAYOUTS"
V012_BEFORE="$PROOF_TMP/settings-before.png" python3 - "$LAYOUTS" <<'PYIN' || fail "measured spacing / shot check"
from PIL import Image
import os, re, sys
layouts={}
for line in open(sys.argv[1]):
    m=re.match(r"(\S+) LOCK_LAYOUT box=(\d+),(\d+),(\d+),(\d+) avatar_y=(\d+) greeting_y=(\d+) user_y=(\d+) pill=(\d+),(\d+),(\d+) clock_bottom=(\d+) message_y=(\d+) logo=(\d+),(\d+) power_y=(\d+) pad=(\d+) avatar_gap=(\d+) text_gap=(\d+) field_gap=(\d+) block_gap=(\d+) content_x=(\d+) align=(\S+)",line)
    assert m, line
    layouts[m.group(1)]=([int(x) for x in m.groups()[1:-1]], m.group(23))
    (bx,by,bw,bh,av,gr,us,py,pw,ph,cb,msg,lx,ly,powy,pad,ag,tg,fg,bg,cx),al=layouts[m.group(1)]
    assert cb<=by, (m.group(1),"clock overlaps",cb,by)
    print(f"V012_GAPS {m.group(1)} align={al} content_x={cx} pad={pad} avatar_gap={ag} field_gap={fg} clock_to_column={by-cb} field={pw}x{ph} box={bw}x{bh} logo={lx},{ly} power_y={powy}")
for n in ("lock-minimal-light.png","lock-left-minimal-light.png"):
    v,al=layouts[n]; assert v[15]==0, (n,"minimal pad")
v,al=layouts["lock-left-minimal-light.png"]
assert al=="left" and v[20]==98 and v[12]==98, ("left edge",v,al)
for name in sorted(os.listdir("docs/screenshots/v0.1.2")):
    if not name.endswith(".png"): continue
    im=Image.open(f"docs/screenshots/v0.1.2/{name}").convert("RGB")
    cols=len(set(im.resize((320,180)).getdata()))
    print("V012_SHOT",name,im.size,"colours",cols); assert cols>30,name
# Ink check: left column clock/date/name start at the same edge.
# White-ish ink on the scrim, scanned in the column band.
im=Image.open("docs/screenshots/v0.1.2/lock-left-minimal-light.png").convert("RGB")
(bx,by,bw,bh,av,gr,us,py,pw,ph,cb,msg,lx,ly,powy,pad,ag,tg,fg,bg,cx),al=layouts["lock-left-minimal-light.png"]
def ink_left(y0,y1):
    xs=[x for y in range(y0,y1) for x in range(60,500) if sum(im.getpixel((x,y)))>600]
    return min(xs) if xs else None
clock_l=ink_left(cb-125,cb); name_l=ink_left(us,py)
print(f"V012_INK_LEFT clock={clock_l} name={name_l} content_x={cx} avatar_y={av} field_y={py}")
assert clock_l is not None and abs(clock_l-cx)<=14, clock_l
assert name_l is not None and abs(name_l-cx)<=8, name_l
a=Image.open(os.environ["V012_BEFORE"]).convert("RGB")
b=Image.open("docs/screenshots/v0.1.2/settings-login-minimal.png").convert("RGB")
diff=sum(1 for y in range(170,420) for x in range(380,810) if a.getpixel((x,y))!=b.getpixel((x,y)))
print("V012_PREVIEW_REPAINT_DIFF_PX",diff); assert diff>5000, "preset click did not repaint preview"
PYIN
sh scripts/audit-privacy.sh
echo "V012_PROOF_OK"
