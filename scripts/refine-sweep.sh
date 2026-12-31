#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# refine-sweep.sh <outdir> [WxH] [extra-env-file]
# Whole-system screenshot sweep for refinement rounds R81+:
# live session (comp on) in Xvfb, demo Alex, every own app
# light theme at default size + desktop + Control Center.
# Faster than capture-all-apps.sh (0.9s/app, light only);
# contact sheet written beside the shots for inspection.
# Env knobs: SWEEP_THEME=dark, SWEEP_COMP=off,
# SWEEP_MAXIMISE=1 (wmctrl-style maximise via xdotool if present,
# else _NET_WM_STATE via python-xlib-less fallback: skipped),
# SWEEP_APPS="a b c" subset override.
set -e
cd "$(dirname "$0")/.."
OUT="${1:?usage: refine-sweep.sh <outdir> [WxH]}"
SIZE="${2:-1280x800}"
W="${SIZE%x*}"; H="${SIZE#*x}"
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
if [ -z "$SWEEP_NOBUILD" ]; then cargo build 2>/dev/null; cargo build --examples 2>/dev/null; fi
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
mkdir -p "$OUT"
. scripts/proof-common.sh
export HOME="$PWD/target/sweep-home-$RUN_ID"
export TMPDIR="$PWD/target/sweep-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run" \
    "$HOME/Documents" "$HOME/Pictures" "$HOME/Music"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "%s"\n' "${SWEEP_COMP:-on}" > "$HOME/.config/markhor/wm.toml"
printf 'mode = "%s"\n' "${SWEEP_THEME:-light}" > "$HOME/.config/markhor/theme.toml"
if [ -n "$SWEEP_FONT" ]; then printf 'font_size = %s\n' "$SWEEP_FONT" > "$HOME/.config/markhor/metrics.toml"; fi
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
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
Xvfb "$DISPLAY" -screen 0 "${W}x${H}x24" >"$TMPDIR/xvfb.log" 2>&1 &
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
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || { echo "SWEEP_FAIL session"; cat "$TMPDIR/session.log"; exit 1; }
sleep 2
shot() {
    if [ "${SWEEP_COMP:-on}" = "off" ]; then
        # comp-off: root capture via ovdump root mode if available,
        # else xwd-free python XGetImage through ovdump env.
        RD_W="$W" RD_H="$H" RD_OUT="$TMPDIR/root.rgb" target/debug/examples/rootdump >/dev/null 2>&1 \
            && python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read()
Image.frombytes('RGB',($W,$H),d,'raw','BGRX').save('$1')" \
            || echo "SWEEP_WARN shot $1"
    else
        sh scripts/ov-capture.sh "$1" "$W" "$H" || echo "SWEEP_WARN shot $1"
    fi
}
APPS="${SWEEP_APPS:-markhor-files markhor-settings markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store markhor-calculator markhor-clock markhor-weather markhor-contacts markhor-maps markhor-podcasts markhor-voicememos markhor-fonts markhor-player markhor-preview markhor-terminal markhor-mail markhor-stickies}"
shot "$OUT/desktop.png"
for app in $APPS; do
    if ! command -v "$app" >/dev/null 2>&1; then echo "SWEEP_SKIP missing $app"; continue; fi
    case "$app" in
        markhor-settings) "$app" --page appearance >"$TMPDIR/$app.log" 2>&1 & ;;
        markhor-files) "$app" "$HOME" >"$TMPDIR/$app.log" 2>&1 & ;;
        markhor-stickies) "$app" --new >"$TMPDIR/$app.log" 2>&1 & ;;
        *) "$app" >"$TMPDIR/$app.log" 2>&1 & ;;
    esac
    APP_PID=$!
    sleep "${SWEEP_WAIT:-1.6}"
    if [ -n "$SWEEP_MAXIMISE" ] && command -v xdotool >/dev/null 2>&1; then
        xdotool search --pid "$APP_PID" windowactivate key F11 2>/dev/null || true
        sleep 0.6
    fi
    shot "$OUT/$app.png"
    kill "$APP_PID" 2>/dev/null || true
    sleep 0.4
    kill -9 "$APP_PID" 2>/dev/null || true
    # Terminal/mail children (shells) must not linger.
    pkill -P "$APP_PID" 2>/dev/null || true
    echo "captured $app"
done
markhor-control gui >"$TMPDIR/cc.log" 2>&1 &
CC_PID=$!; sleep 1.4
shot "$OUT/markhor-control.png"
kill "$CC_PID" 2>/dev/null || true
python3 - "$OUT" <<'PYEOF'
import glob, os, sys
from PIL import Image, ImageDraw
out = sys.argv[1]
files = sorted(glob.glob(os.path.join(out, "*.png")))
files = [f for f in files if not f.endswith("contact.png")]
cols, tw = 5, 384
rows = max(1, (len(files) + cols - 1) // cols)
th = int(tw * 800 / 1280) + 18
sheet = Image.new("RGB", (cols * tw, rows * th), (30, 30, 30))
d = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    im = Image.open(f).convert("RGB")
    im.thumbnail((tw, th - 18))
    x, y = (i % cols) * tw, (i // cols) * th
    sheet.paste(im, (x, y + 18))
    d.text((x + 4, y + 3), os.path.basename(f), fill=(255, 255, 0))
sheet.save(os.path.join(out, "contact.png"))
print(f"CONTACT {out}/contact.png shots={len(files)}")
PYEOF
echo "SWEEP_OK $OUT"
