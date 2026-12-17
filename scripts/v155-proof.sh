#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v155-proof.sh — owner video-review items 6a/6b + Privacy:
# Login Items (autostart entry launches at session start,
# switch-off writes Hidden=true shadow, next session does
# NOT launch it, switch-on relaunches), Default Apps
# (browser cycle writes mimeapps.list http/https/html),
# Privacy per-app notification switch (notify.toml).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.155
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v155-home-$RUN_ID"
export TMPDIR="$PWD/target/v155-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.config/autostart" \
    "$HOME/.local/share/applications" "$HOME/.local/share/markhor" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
# Login item that proves launch by touching a marker.
cat > "$HOME/.config/autostart/proof-chat.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Proof Chat
Exec=touch $HOME/login-ran
EOF
# Two fake browsers for the Default Apps cycle.
for n in One Two; do
cat > "$HOME/.local/share/applications/proof-browser-$n.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Proof Browser $n
Exec=/bin/true %u
MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;
EOF
done
printf '["ProofApp"]\n' > "$HOME/.local/share/markhor/notify-apps.json"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export DISPLAY="$DISP"

fail() { echo "V155_FAIL: $1"; tail -20 "$TMPDIR/session.log" 2>/dev/null || true; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill "$p" 2>/dev/null || true; done
    sleep 1
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    rm -f "/tmp/.X${DISP#:}-lock" "/tmp/.X${DISP2#:}-lock"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb.log" 2>&1 &
PIDS="$PIDS $!"; sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
shot() { sh scripts/ov-capture.sh "$1" 1280 800 || fail "shot $1"; [ -s "$1" ] || fail "shot $1 empty"; }
start_session() {
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!; PIDS="$PIDS $SES_PID"
    _i=0
    while [ $_i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; _i=$((_i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start"
    sleep 3
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill "$c" 2>/dev/null || true; done
    kill "$SES_PID" 2>/dev/null || true
    sleep 2
}
win_xy() {
    WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
    GEO=$(xdotool getwindowgeometry "$WID" 2>/dev/null)
    WX=$(echo "$GEO" | sed -n 's/.*Position: \([0-9-]*\),.*/\1/p' | head -1)
    WY=$(echo "$GEO" | sed -n 's/.*Position: [0-9-]*,\([0-9-]*\).*/\1/p' | head -1)
    [ -n "$WX" ] && [ -n "$WY" ] || fail "settings geometry"
}
# switch click: content x=sidebar232+24, switch centre +322
click_switch() { # $1 row y (window-relative)
    win_xy
    xdotool mousemove $((WX + 256 + 322)) $((WY - 28 + $1 + 12)) click 1
    sleep 1
}

# 1. Enabled login item launches.
start_session
[ -f "$HOME/login-ran" ] || fail "enabled login item did not launch"
echo "LOGIN_ITEM_LAUNCHED_OK"

# 2. Switch it off in Settings.
markhor-settings --page login-items >"$TMPDIR/settings.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/light-login-items.png"
grep -q "SETTINGS_GLYPH_MISSING" "$TMPDIR/settings.log" && fail "glyph missing"
click_switch 64
grep -q "SETTINGS_LOGIN_ITEM proof-chat.desktop false" "$TMPDIR/settings.log" \
    || { cat "$TMPDIR/settings.log"; fail "login item toggle off"; }
grep -q "Hidden=true" "$HOME/.config/autostart/proof-chat.desktop" \
    || fail "Hidden=true shadow not written"
shot "$OUT/light-login-items-off.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1

# 3. Default Apps: cycle browser twice, mimeapps changes.
markhor-settings --page default-apps >"$TMPDIR/settings2.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/light-default-apps.png"
win_xy
xdotool mousemove $((WX + 256 + 300)) $((WY - 28 + 64 + 12)) click 1; sleep 1
grep -q "SETTINGS_DEFAPP browser" "$TMPDIR/settings2.log" \
    || { cat "$TMPDIR/settings2.log"; fail "defapp cycle 1"; }
FIRST=$(grep "x-scheme-handler/http=" "$HOME/.config/mimeapps.list" | head -1)
[ -n "$FIRST" ] || fail "mimeapps http not written"
grep -q "x-scheme-handler/https=" "$HOME/.config/mimeapps.list" || fail "mimeapps https missing"
grep -q "text/html=" "$HOME/.config/mimeapps.list" || fail "mimeapps html missing"
xdotool mousemove $((WX + 256 + 300)) $((WY - 28 + 64 + 12)) click 1; sleep 1
SECOND=$(grep "x-scheme-handler/http=" "$HOME/.config/mimeapps.list" | head -1)
[ "$FIRST" != "$SECOND" ] || fail "defapp cycle did not change default ($FIRST)"
echo "DEFAPP_CYCLE_OK $FIRST -> $SECOND"
shot "$OUT/light-default-apps-set.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1

# 4. Privacy per-app switch.
markhor-settings --page privacy >"$TMPDIR/settings3.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/light-privacy.png"
click_switch 294
grep -q "ProofApp" "$HOME/.config/markhor/notify.toml" \
    || { cat "$HOME/.config/markhor/notify.toml" 2>/dev/null; fail "privacy switch did not write notify.toml"; }
echo "PRIVACY_SWITCH_OK"
kill "$SET_PID" 2>/dev/null || true; sleep 1

# 5. Disabled login item does NOT launch next session.
stop_session
rm -f "$HOME/login-ran"
start_session
[ ! -f "$HOME/login-ran" ] || fail "disabled login item launched"
echo "LOGIN_ITEM_DISABLED_OK"

# 6. Switch back on, relaunch proves enable.
markhor-settings --page login-items >"$TMPDIR/settings4.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
click_switch 64
grep -q "SETTINGS_LOGIN_ITEM proof-chat.desktop true" "$TMPDIR/settings4.log" \
    || fail "login item toggle on"
kill "$SET_PID" 2>/dev/null || true; sleep 1
stop_session
start_session
[ -f "$HOME/login-ran" ] || fail "re-enabled login item did not launch"
echo "LOGIN_ITEM_REENABLED_OK"

# Dark shots.
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
markhor-settings --page login-items >"$TMPDIR/settings-dark.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-login-items.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1
markhor-settings --page default-apps >"$TMPDIR/settings-dark2.log" 2>&1 &
SET_PID=$!; PIDS="$PIDS $SET_PID"; sleep 3
shot "$OUT/dark-default-apps.png"
kill "$SET_PID" 2>/dev/null || true; sleep 1
stop_session

echo "V155_PROOF_OK"
