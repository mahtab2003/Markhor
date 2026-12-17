#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Reduced smoke test for the owner's Ubuntu VPS (952 MB RAM — the
# owner runs his LIVE RDP Markhor session on this box; this script
# must never touch it). Run ON the VPS as the ubuntu user after
# installing the .deb: starts a minimal Markhor session
# (theme/wm/panel/dock only) under Xvfb, proves the compositor +
# wallpaper + panel + dock render, saves a screenshot, then stops
# everything it started.
#
# N0 (v0.0.12): the cleanup trap is PID/process-group scoped
# ONLY. The old trap used `pkill -x markhor-session` and friends — on
# this box those names are the owner's LIVE session components
# too, and run with elevated rights the pkill would have killed
# them. The test session runs in its own process group (setsid)
# and the trap kills exactly that group, recorded in a pidfile.
# If the pidfile is missing, cleanup REFUSES to kill anything
# by name — it says so and leaves the session for a human to
# clean up by PID. No pkill appears anywhere in this script.
#
# Prerequisites (checked, never installed by this script): Xvfb,
# xprop/xwininfo (x11-utils), xwd (x11-apps).  The capture is saved
# as XWD and converted/measured on the build machine, so the VPS
# does not need imagemagick.
set -e
export PATH="/usr/bin:/bin:/usr/local/bin:$PATH"
export HOME=${HOME:-/home/ubuntu}
export XDG_RUNTIME_DIR=/tmp/markhor-vps-run
SMOKE_HOME=/tmp/markhor-vps-home
PGID_FILE="$XDG_RUNTIME_DIR/markhor-test.pgid"
rm -rf "$SMOKE_HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$SMOKE_HOME/.config/markhor" "$XDG_RUNTIME_DIR"
export HOME=$SMOKE_HOME
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock"]\n' > "$HOME/.config/markhor/session.toml"
# Item I5: Xvfb is software rendering, so the WM's COMP_DECISION
# now defaults the compositor OFF here (proven on the sandbox by
# context-menu-proof.sh). This smoke's job is the compositor
# path, so pin it on — same as the sandbox compositor proofs.
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"

for c in Xvfb xprop xwininfo xwd markhor-session setsid; do
    command -v $c >/dev/null || { echo "VPS_SMOKE_MISSING_PREREQ $c"; exit 3; }
done

DISP=:91
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-vps-xvfb.log 2>&1 &
XVFB_PID=$!
SESSION_PID=""
TEST_PGID=""
cleanup() {
    # N0: kill ONLY the test session's process group, whose id
    # is recorded in $PGID_FILE. If the file is missing (the
    # session never started, or the file was lost) REFUSE the
    # session cleanup outright — never fall back to a
    # name-based pkill. Xvfb's PID is tracked by this script
    # instance, so stopping it by exact PID is still safe.
    PGID=""
    [ -f "$PGID_FILE" ] && PGID=$(cat "$PGID_FILE" 2>/dev/null)
    if [ -z "$PGID" ]; then
        echo "VPS_SMOKE_REFUSE_CLEANUP: test-session pid file $PGID_FILE missing — refusing cleanup (no name-based kill attempted; clean up by PID by hand if a test session is still running)"
        kill $XVFB_PID 2>/dev/null || true
        return
    fi
    # Guard against pid reuse: the recorded group leader must
    # still be our markhor-session process.
    if [ -n "$SESSION_PID" ] && [ "$PGID" = "$SESSION_PID" ]; then
        LEADER_COMM=$(ps -o comm= -p "$SESSION_PID" 2>/dev/null || echo "")
        if [ "$LEADER_COMM" != "markhor-session" ]; then
            echo "VPS_SMOKE_REFUSE_CLEANUP: pgid leader $SESSION_PID is now '$LEADER_COMM', not markhor-session — refusing group kill (possible pid reuse)"
            kill $XVFB_PID 2>/dev/null || true
            return
        fi
    fi
    # NOTE: the `--` is load-bearing. procps `kill` parses a bare
    # `-<digits>` argument as a SIGNAL specification, not a pid,
    # so `kill -TERM -237238` fails ("invalid signal") and the
    # group survives — proven on the VPS by the first N0 run,
    # whose trap silently left the whole test session alive.
    # `kill -s TERM -- -<pgid>` is the form that kills the group.
    /bin/kill -s TERM -- -"$PGID" 2>/dev/null || true
    sleep 2
    /bin/kill -s KILL -- -"$PGID" 2>/dev/null || true
    kill $XVFB_PID 2>/dev/null || true
    rm -f "$PGID_FILE"
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP

# The test session gets its own process group (setsid) so the
# trap can kill it — and only it — as one group. util-linux
# setsid execs directly when it is not a process group leader
# (a background job in a script), so $! IS markhor-session and the
# group id equals its pid; verify that, and fail safe (before
# any test window opens) if the platform behaves otherwise.
setsid markhor-session >/tmp/markhor-vps-session.log 2>&1 &
SESSION_PID=$!
sleep 1
OBSERVED_PGID=$(ps -o pgid= -p "$SESSION_PID" 2>/dev/null | tr -d ' ')
if [ -z "$OBSERVED_PGID" ] || [ "$OBSERVED_PGID" != "$SESSION_PID" ]; then
    echo "VPS_SMOKE_FAIL: setsid did not make markhor-session a group leader (pid=$SESSION_PID pgid=$OBSERVED_PGID) — refusing to run without PID-scoped cleanup"
    exit 1
fi
TEST_PGID=$OBSERVED_PGID
printf '%s\n' "$TEST_PGID" > "$PGID_FILE"
echo "VPS_SMOKE_TEST_SESSION pid=$SESSION_PID pgid=$TEST_PGID"
sleep 4
grep -q "SESSION_STARTED" /tmp/markhor-vps-session.log || { echo "VPS_SMOKE_FAIL: session"; tail -10 /tmp/markhor-vps-session.log; exit 1; }
# Poll: on a loaded box (owner session live) the WM can take
# longer than the fixed sleep to publish _MARKHOR_COMPOSITOR, even
# though its log already says COMPOSITOR_ON (v0.0.52 round).
_i=0
while [ $_i -lt 30 ]; do
    [ "$(xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -o '= 1')" = "= 1" ] && break
    sleep 0.5; _i=$((_i + 1))
done
[ "$(xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -o '= 1')" = "= 1" ] || { echo "VPS_SMOKE_FAIL: compositor off"; exit 1; }
grep -q "WALLPAPER_OK" /tmp/markhor-vps-session.log || { echo "VPS_SMOKE_FAIL: no wallpaper"; exit 1; }
xwininfo -root -tree | grep -q "markhor-panel" || { echo "VPS_SMOKE_FAIL: no panel"; exit 1; }
xwininfo -root -tree | grep -q "markhor-dock" || { echo "VPS_SMOKE_FAIL: no dock"; exit 1; }
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
xwd -silent -id "$OV" > /tmp/markhor-vps-smoke.xwd
SZ=$(wc -c < /tmp/markhor-vps-smoke.xwd)
# N0: RSS is summed over the test session's process group
# only — `ps -C <name>` would also count the owner's LIVE
# session components (same names, different user).
RSS=$(ps -o rss= -g "$TEST_PGID" 2>/dev/null | awk '{s+=$1} END {print int(s/1024)}')
echo "xwd_bytes=$SZ session_rss_mb=${RSS:-unknown}"
[ "$SZ" -gt 100000 ] || { echo "VPS_SMOKE_FAIL: capture too small"; exit 1; }
echo "VPS_SMOKE_OK"
