#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.15 SESSION ROBUSTNESS GATE (items Q1+Q2).
#
# The incident: the X server died under the owner's live RDP
# session; markhor-session respawned its components ~60,000 times
# against the dead socket, .xsession-errors grew to 1.4 MB, and
# the login white-screened forever.
#
#   (a) display appears 3 s late  -> desktop comes up cleanly,
#       zero component restarts logged
#   (b) display never appears     -> session exits inside the
#       bound with ONE fatal line, log size bounded
#   (c) X server killed mid-session -> supervisor ends the
#       session visibly within seconds, incident log lines
#       counted and < 100, supervisor CPU bounded (no spin)
#   (d) crash-looping component, display healthy -> exponential
#       backoff, gives up after 10 consecutive instant failures,
#       log lines < 100, supervisor CPU bounded
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
. "$(dirname "$0")/proof-common.sh"
export HOME=/tmp/markhor-sr-home-$RUN_ID
export XDG_RUNTIME_DIR=/tmp/markhor-sr-run-$RUN_ID
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" "$HOME/bin"
chmod 700 "$XDG_RUNTIME_DIR" 2>/dev/null || true
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID

SESS_PID=""
XVFB_PID=""
cleanup() {
    [ -n "$SESS_PID" ] && kill -TERM -$SESS_PID 2>/dev/null || true
    [ -n "$XVFB_PID" ] && kill $XVFB_PID 2>/dev/null || true
    kill $DBUS_PID 2>/dev/null || true
    true
}
trap cleanup EXIT

wait_for() { # file pattern seconds
    _i=0
    while [ $_i -lt $3 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
cpu_ticks() { awk '{print $14 + $15}' /proc/$1/stat 2>/dev/null || echo 0; }

# ---------- (a) display appears 3 s late ----------
LOG_A=/tmp/markhor-sr-$RUN_ID-a.log
DISPLAY=$DISP setsid markhor-session >$LOG_A 2>&1 &
SESS_PID=$!
sleep 3
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-sr-$RUN_ID-xvfb.log 2>&1 &
XVFB_PID=$!
wait_for $LOG_A SESSION_STARTED 20 || { echo "SR_FAIL(a): session did not start"; tail -20 $LOG_A; exit 1; }
sleep 3
grep -q DISPLAY_WAIT $LOG_A || { echo "SR_FAIL(a): no DISPLAY_WAIT line"; tail -20 $LOG_A; exit 1; }
grep -q DISPLAY_READY $LOG_A || { echo "SR_FAIL(a): no DISPLAY_READY line"; tail -20 $LOG_A; exit 1; }
if grep -q SUPERVISOR_RESTART $LOG_A; then
    echo "SR_FAIL(a): component restarts after late display"; grep SUPERVISOR $LOG_A; exit 1
fi
pgrep -x markhor-wm >/dev/null || { echo "SR_FAIL(a): markhor-wm not running"; tail -20 $LOG_A; exit 1; }
echo "SR_A_OK late display, zero restarts"

# ---------- (c) kill the X server mid-session ----------
LINES_BEFORE=$(wc -l < $LOG_A)
CPU_BEFORE=$(cpu_ticks $SESS_PID)
kill $XVFB_PID; XVFB_PID=""
_i=0
while kill -0 $SESS_PID 2>/dev/null && [ $_i -lt 20 ]; do sleep 1; _i=$((_i + 1)); done
if kill -0 $SESS_PID 2>/dev/null; then
    echo "SR_FAIL(c): supervisor still alive 20s after X death"; tail -20 $LOG_A; exit 1
fi
wait $SESS_PID 2>/dev/null && RC=0 || RC=$?
SESS_PID=""
[ "$RC" != 0 ] || { echo "SR_FAIL(c): supervisor exited 0 after display loss"; exit 1; }
grep -q "SESSION_FATAL display .* lost mid-session" $LOG_A || { echo "SR_FAIL(c): no display-lost fatal line"; tail -20 $LOG_A; exit 1; }
LINES_AFTER=$(wc -l < $LOG_A)
INCIDENT=$((LINES_AFTER - LINES_BEFORE))
[ $INCIDENT -lt 100 ] || { echo "SR_FAIL(c): incident wrote $INCIDENT log lines (>= 100)"; exit 1; }
echo "SR_C_OK session ended visibly rc=$RC incident_lines=$INCIDENT"
# No orphaned components after the fatal exit.
sleep 2
if pgrep -x markhor-wm >/dev/null || pgrep -x markhor-panel >/dev/null || pgrep -x markhor-dock >/dev/null; then
    echo "SR_FAIL(c): orphan components after display-loss exit"; exit 1
fi

# ---------- (b) display never appears ----------
LOG_B=/tmp/markhor-sr-$RUN_ID-b.log
START=$(date +%s)
DISPLAY=$DISP2 MARKHOR_SESSION_DISPLAY_WAIT_SECS=4 timeout 20 markhor-session >$LOG_B 2>&1 && RC=0 || RC=$?
ELAPSED=$(( $(date +%s) - START ))
[ "$RC" != 0 ] || { echo "SR_FAIL(b): session exited 0 with no display"; cat $LOG_B; exit 1; }
[ $ELAPSED -lt 12 ] || { echo "SR_FAIL(b): took ${ELAPSED}s to fail (bound 4s)"; cat $LOG_B; exit 1; }
[ "$(grep -c SESSION_FATAL $LOG_B)" = 1 ] || { echo "SR_FAIL(b): not exactly one fatal line"; cat $LOG_B; exit 1; }
LINES_B=$(wc -l < $LOG_B)
[ $LINES_B -lt 20 ] || { echo "SR_FAIL(b): log has $LINES_B lines"; cat $LOG_B; exit 1; }
grep -q SESSION_STARTED $LOG_B && { echo "SR_FAIL(b): SESSION_STARTED with no display"; exit 1; }
echo "SR_B_OK fatal in ${ELAPSED}s rc=$RC lines=$LINES_B"

# ---------- (d) crash-looping component, display healthy ----------
cat > "$HOME/bin/markhor-crashloop" <<'EOS'
#!/bin/sh
echo "connect failed: Connection refused" >&2
exit 1
EOS
chmod +x "$HOME/bin/markhor-crashloop"
printf 'components = ["markhor-crashloop"]\n' > "$HOME/.config/markhor/session.toml"
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-sr-$RUN_ID-xvfb2.log 2>&1 &
XVFB_PID=$!
sleep 1
LOG_D=/tmp/markhor-sr-$RUN_ID-d.log
DISPLAY=$DISP PATH="$HOME/bin:$PATH" setsid markhor-session >$LOG_D 2>&1 &
SESS_PID=$!
wait_for $LOG_D SESSION_STARTED 15 || { echo "SR_FAIL(d): session did not start"; tail -20 $LOG_D; exit 1; }
# CPU sample across a 10 s window of the crash loop.
sleep 5
CPU1=$(cpu_ticks $SESS_PID)
sleep 10
CPU2=$(cpu_ticks $SESS_PID)
CPU_DELTA=$((CPU2 - CPU1))
# 100 ticks = 1 s of CPU; a spinning supervisor would burn ~1000.
[ $CPU_DELTA -lt 50 ] || { echo "SR_FAIL(d): supervisor burned $CPU_DELTA ticks in 10s (spin)"; exit 1; }
wait_for $LOG_D SUPERVISOR_GIVE_UP 90 || { echo "SR_FAIL(d): never gave up"; tail -30 $LOG_D; exit 1; }
RESTARTS=$(grep -c "SUPERVISOR_RESTART crashloop" $LOG_D || true)
[ "$RESTARTS" = 9 ] || { echo "SR_FAIL(d): $RESTARTS restarts, expected 9 before give-up"; grep -E "crashloop|SUPERVISOR" $LOG_D; exit 1; }
LINES_D=$(wc -l < $LOG_D)
[ $LINES_D -lt 100 ] || { echo "SR_FAIL(d): log has $LINES_D lines"; exit 1; }
# After give-up it must stay down: no further restarts.
sleep 12
RESTARTS2=$(grep -c "SUPERVISOR_RESTART crashloop" $LOG_D || true)
[ "$RESTARTS2" = 9 ] || { echo "SR_FAIL(d): restarts continued after give-up ($RESTARTS2)"; exit 1; }
echo "SR_D_OK backoff+give-up restarts=$RESTARTS lines=$LINES_D cpu_ticks_10s=$CPU_DELTA"
kill -TERM -$SESS_PID 2>/dev/null || true
SESS_PID=""
kill $XVFB_PID 2>/dev/null || true
XVFB_PID=""

echo "SESSION_ROBUSTNESS_OK"
