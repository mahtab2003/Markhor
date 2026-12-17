#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v150-proof.sh — display-loss / session-end orphan proof
# (owner incident 2026-12-14: markhor-calendar orphaned by an RDP
# session teardown spun at 99.3% CPU for 2 days, load ~1.0 on
# the 2-core VPS, RDP stuttering).
#
# Root cause: markhor-appkit::poll_event swallowed X connection
# errors as "nothing right now" with no sleep, so every
# appkit app busy-spun forever once its display died. The
# shell surfaces already break on Err; user apps are not
# supervisor children, so nothing reaped them.
#
# Part A (display loss): launch markhor-calendar/markhor-notes/markhor-clock
# (appkit) + markhor-files (direct loop) on a private Xvfb, kill
# the X server, assert every app exits within 5 s.
# Part B (logout with X alive): full markhor-session on Xvfb,
# launch the same apps as session apps, `markhorctl session
# logout`, assert the session ends and ZERO markhor-* processes
# with this DISPLAY remain (the supervisor sweep), while the
# X server is still up — proving the sweep, not display loss.
# PID-scoped cleanup only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/orphan-home-$RUN_ID"
export TMPDIR="$PWD/target/orphan-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() { echo "ORPHAN_PROOF_FAIL: $1"; exit 1; }
PIDS=""
cleanup() {
    for p in $PIDS; do kill -9 "$p" 2>/dev/null || true; done
    # Xvfb killed with -9 leaves its display lock behind;
    # stale locks exhaust the :90-:99 pool for later proofs.
    rm -f "/tmp/.X${DISP#:}-lock" "/tmp/.X${DISP2#:}-lock"
    rm -rf /tmp/markhor-proof.lockdir
    true
}
trap cleanup EXIT

alive() { kill -0 "$1" 2>/dev/null; }
wait_exit() { # pid seconds
    _i=0; _max=$(($2 * 10))
    while alive "$1" && [ $_i -lt $_max ]; do sleep 0.1; _i=$((_i + 1)); done
    ! alive "$1"
}

# ---- Part A: display loss -----------------------------------
export DISPLAY=$DISP
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb-a.log" 2>&1 &
XVFB_A=$!; PIDS="$PIDS $XVFB_A"
sleep 1
APP_PIDS=""
for app in markhor-calendar markhor-notes markhor-clock markhor-files; do
    "$app" >"$TMPDIR/$app-a.log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"
    PIDS="$PIDS $!"
done
sleep 3
for p in $APP_PIDS; do alive "$p" || fail "app pid $p exited before display loss"; done
echo "ORPHAN_A_RUNNING apps=4 display=$DISPLAY"
kill -9 "$XVFB_A"; wait "$XVFB_A" 2>/dev/null || true
for p in $APP_PIDS; do
    wait_exit "$p" 5 || fail "app pid $p still running 5s after display loss (orphan spin)"
done
echo "ORPHAN_A_OK all 4 apps exited within 5s of display loss"

# ---- Part B: logout sweep, X stays alive --------------------
export DISPLAY=$DISP2
Xvfb "$DISPLAY" -screen 0 1280x800x24 >"$TMPDIR/xvfb-b.log" 2>&1 &
XVFB_B=$!; PIDS="$PIDS $XVFB_B"
sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
PIDS="$PIDS $DBUS_PID"
markhor-session >"$TMPDIR/session.log" 2>&1 &
SESSION_PID=$!; PIDS="$PIDS $SESSION_PID"
_i=0
while [ $_i -lt 60 ]; do
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q "SESSION_STARTED" "$TMPDIR/session.log" || { tail -20 "$TMPDIR/session.log"; fail "session did not start"; }
APP_PIDS=""
for app in markhor-calendar markhor-notes markhor-clock markhor-files; do
    "$app" >"$TMPDIR/$app-b.log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"
    PIDS="$PIDS $!"
done
sleep 3
for p in $APP_PIDS; do alive "$p" || fail "session app pid $p exited before logout"; done
echo "ORPHAN_B_RUNNING session=$SESSION_PID apps=4 display=$DISPLAY"
markhorctl session logout >/dev/null 2>&1 || fail "markhorctl session logout failed"
wait_exit "$SESSION_PID" 10 || fail "session supervisor still running 10s after logout"
grep -q "SESSION_ENDED" "$TMPDIR/session.log" || fail "SESSION_ENDED not logged"
# X server must still be alive: the sweep, not display loss,
# is what removed the apps.
alive "$XVFB_B" || fail "X server died during logout (sweep unproven)"
for p in $APP_PIDS; do
    wait_exit "$p" 5 || fail "session app pid $p survived logout (orphan)"
done
# Zero markhor-* processes carrying this DISPLAY anywhere in /proc.
python3 - "$DISPLAY" <<'PYEOF' || fail "markhor-* processes with this DISPLAY remain after logout"
import os, sys
disp = sys.argv[1]
left = []
for pid in os.listdir('/proc'):
    if not pid.isdigit() or int(pid) == os.getpid():
        continue
    try:
        exe = os.path.basename(os.readlink(f'/proc/{pid}/exe'))
        if not exe.startswith('markhor-'):
            continue
        env = open(f'/proc/{pid}/environ', 'rb').read().split(b'\0')
        if f'DISPLAY={disp}'.encode() in env:
            left.append((pid, exe))
    except Exception:
        pass
print(f"ORPHAN_B_REMAINING {left}")
sys.exit(1 if left else 0)
PYEOF
echo "ORPHAN_B_OK logout left zero markhor-* processes, X still alive"
echo "ORPHAN_PROOF_OK"
echo "V150_PROOF_OK"
