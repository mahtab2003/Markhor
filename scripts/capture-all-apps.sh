#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# capture-all-apps.sh <outdir> — every app light+dark at
# default size in a live comp-on session (spacing round
# before/after sets). PID-scoped cleanup only.
set -e
cd "$(dirname "$0")/.."
OUT="${1:?usage: capture-all-apps.sh <outdir>}"
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export QT_PLUGIN_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu/qt5/plugins"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/capture-home-$RUN_ID"
export TMPDIR="$PWD/target/capture-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run" \
    "$HOME/Documents" "$HOME/Pictures" "$HOME/Music"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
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
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || { echo "CAPTURE_FAIL session"; exit 1; }
sleep 2
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || echo "CAPTURE_WARN shot $1"; }
APPS="markhor-files markhor-settings markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store markhor-calculator markhor-clock markhor-weather markhor-contacts markhor-maps markhor-podcasts markhor-voicememos markhor-fonts markhor-player markhor-preview markhor-screenshot markhor-stickies"
for mode in light dark; do
    printf 'mode = "%s"\n' "$mode" > "$HOME/.config/markhor/theme.toml"
    sleep 2
    shot "$OUT/$mode-desktop.png"
    for app in $APPS; do
        if [ "$app" = "markhor-settings" ]; then
            $app --page appearance >"$TMPDIR/$app.log" 2>&1 &
        elif [ "$app" = "markhor-files" ]; then
            $app "$HOME" >"$TMPDIR/$app.log" 2>&1 &
        else
            $app >"$TMPDIR/$app.log" 2>&1 &
        fi
        APP_PID=$!
        sleep 2.5
        shot "$OUT/$mode-$app.png"
        kill "$APP_PID" 2>/dev/null || true
        sleep 0.7
        kill -9 "$APP_PID" 2>/dev/null || true
        echo "captured $mode $app"
    done
    markhor-control gui >"$TMPDIR/cc.log" 2>&1 &
    CC_PID=$!; sleep 2.5
    shot "$OUT/$mode-markhor-control.png"
    kill "$CC_PID" 2>/dev/null || true; sleep 0.7
done
echo "CAPTURE_ALL_OK $OUT"
