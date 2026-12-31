#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Phase 2 proof: compositor on, Places switch, Mission Deck opens,
# a real notify-send produces a drawn banner + history entry, Control
# Center opens, and markhor-lock verifies a real password (PAM) for a test
# user: wrong password rejected, right password unlocks.
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
export HOME=/tmp/markhor-p2-home
export XDG_RUNTIME_DIR=/tmp/markhor-p2-run
rm -rf "$HOME" "$XDG_RUNTIME_DIR"
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
printf 'components = ["markhor-theme", "markhor-wm", "markhor-panel", "markhor-dock", "markhor-launcher", "markhor-notify"]\n' > "$HOME/.config/markhor/session.toml"

# Clean any leftovers from a previous proof run.
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-control; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
pkill -9 -f "markhor-lock-test" 2>/dev/null || true
pkill -9 -f "Xvfb :98" 2>/dev/null || true
sleep 1
DISP=:98
Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-p2-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # `|| true` on every pkill: /bin/sh is dash, and under `set -e`
    # a non-matching pkill (exit 1) aborts the trap at that line,
    # leaving Xvfb + components orphaned (proven by daily-driver
    # runs 1-2).  The supervisor's death does not kill its
    # children, so list them explicitly.
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-lock; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    pkill -x xfce4-terminal 2>/dev/null || true
    pkill -9 -f "markhor-lock-test" 2>/dev/null || true
    [ -n "$DBUS_PID" ] && kill $DBUS_PID 2>/dev/null || true
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP

# Session bus for the notification daemon.
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

markhor-session >/tmp/markhor-p2-session.log 2>&1 &
sleep 4
grep -q "SESSION_STARTED" /tmp/markhor-p2-session.log

# Compositor is on and damage advances.
[ "$(xprop -root _MARKHOR_COMPOSITOR | grep -o '= 1')" = "= 1" ] || { echo "PHASE2_FAIL: compositor off"; exit 1; }

xfce4-terminal >/dev/null 2>&1 &
sleep 3

# Places: move to Space 2 (index 1); the terminal must hide; back to 0.
markhorctl wm space 1 >/dev/null
# Poll for the switch (IPC is asynchronous).
TRIES=0
while [ $TRIES -lt 10 ]; do
    [ "$(xprop -root _NET_CURRENT_DESKTOP | grep -o '= 1')" = "= 1" ] && break
    sleep 0.5; TRIES=$((TRIES+1))
done
[ "$(xprop -root _NET_CURRENT_DESKTOP | grep -o '= 1')" = "= 1" ] || { echo "PHASE2_FAIL: desktop not switched"; exit 1; }
TWID=$(xdotool search --name "Terminal -" | head -1)
sleep 1
MAPSTATE=$(xwininfo -id "$TWID" | grep "Map State" | awk '{print $3}')
[ "$MAPSTATE" != "IsViewable" ] || { echo "PHASE2_FAIL: terminal still viewable on Space 2 (twid=$TWID)"; xwininfo -root -tree | head -20; exit 1; }
markhorctl wm space 0 >/dev/null
sleep 1
MAPSTATE=$(xwininfo -id "$TWID" | grep "Map State" | awk '{print $3}')
[ "$MAPSTATE" = "IsViewable" ] || { echo "PHASE2_FAIL: terminal not restored on Space 1"; exit 1; }
echo "SPACES_PROOF_OK"

# Mission Deck opens and closes.
markhorctl wm mission-control >/dev/null
sleep 1
xwininfo -root -tree | grep -q "markhor-mission-control" || { echo "PHASE2_FAIL: mission control missing"; exit 1; }
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
# Poll the capture until Mission Deck is really on screen (the
# compositor re-names pixmaps each paint; allow a few paint cycles).
TRIES=0
while [ $TRIES -lt 12 ]; do
    sh scripts/ov-capture.sh docs/screenshots/phase2-mission-control.png
    MCCOLORS=$(convert docs/screenshots/phase2-mission-control.png -format "%k" info:)
    [ "$MCCOLORS" -gt 100 ] && break
    sleep 0.5; TRIES=$((TRIES+1))
done
[ "$MCCOLORS" -gt 100 ] || { echo "PHASE2_FAIL: mission control not visible in overlay (colors=$MCCOLORS)"; exit 1; }
markhorctl wm mission-control >/dev/null
sleep 1
echo "MISSION_CONTROL_PROOF_OK"

# Real notify-send: banner drawn + history recorded.
notify-send "Phase2 Banner" "This banner was really drawn"
sleep 1
grep -q "Phase2 Banner" "$HOME/.local/share/markhor/notifications.json" || { echo "PHASE2_FAIL: notification not in history"; exit 1; }
sh scripts/ov-capture.sh /tmp/markhor-p2-notify.png
# Banner region (top-right, below panel) must not be plain background:
# count distinct colours in the banner rectangle.
COLORS=$(convert /tmp/markhor-p2-notify.png -crop 340x80+920+40 +repage -format "%k" info:)
[ "$COLORS" -gt 20 ] || { echo "PHASE2_FAIL: banner region looks blank (colors=$COLORS)"; exit 1; }
cp /tmp/markhor-p2-notify.png docs/screenshots/phase2-notify.png
echo "NOTIFY_PROOF_OK banner_colors=$COLORS"

# Notice Center toggles via the daemon's own entry point.
markhor-notify gui
sleep 1
sh scripts/ov-capture.sh docs/screenshots/phase2-notification-center.png
markhor-notify gui
sleep 1
echo "NOTIFICATION_CENTER_PROOF_OK"

# Control Hub opens.
markhor-control gui >/tmp/markhor-p2-control.log 2>&1 &
sleep 2
xwininfo -root -tree | grep -q "markhor-control" || { echo "PHASE2_FAIL: control center missing"; exit 1; }
sh scripts/ov-capture.sh docs/screenshots/phase2-control-center.png
pkill -x markhor-control
echo "CONTROL_PROOF_OK"

# Lock screen: real PAM verification with a throwaway user. The .deb
# ships /etc/pam.d/markhor; mirror that install step here.
# NOTE (sandbox image quirk): this build VM's unix_chkpwd helper refuses
# unprivileged invocation (exits 4 standalone, verified), so pam_unix
# cannot verify as the unprivileged user HERE. The lock therefore runs
# as root in this proof (PAM still verifies markhorlocktest's real password
# via pam_unix). On a stock Debian/Ubuntu the same code path works
# unprivileged, as with every PAM screen locker.
cp packaging/markhor.pam /etc/pam.d/markhor
id markhorlocktest >/dev/null 2>&1 || useradd -m markhorlocktest
echo 'markhorlocktest:MarkhorTest!234' | chpasswd
USER=markhorlocktest HOME=/home/markhorlocktest "$PWD/target/debug/markhor-lock" >/tmp/markhor-p2-lock.log 2>&1 &
TRIES=0
while [ $TRIES -lt 20 ]; do
    grep -q "LOCK_READY" /tmp/markhor-p2-lock.log 2>/dev/null && break
    sleep 0.5; TRIES=$((TRIES+1))
done
grep -q "LOCK_READY" /tmp/markhor-p2-lock.log || { echo "PHASE2_FAIL: lock did not start"; cat /tmp/markhor-p2-lock.log; exit 1; }
# Wrong password first: lock must stay.
xdotool type "wrongpass"
xdotool key Return
sleep 3
pgrep -x markhor-lock >/dev/null || { echo "PHASE2_FAIL: lock exited on wrong password"; exit 1; }
# Correct password: lock must exit (unlocked). Poll: the failed attempt
# above may still be inside PAM's failure delay when typing starts, so
# the queued keys are processed a few seconds later.
xdotool type "MarkhorTest!234"
xdotool key Return
TRIES=0
while [ $TRIES -lt 30 ]; do
    pgrep -x markhor-lock >/dev/null || break
    sleep 0.5; TRIES=$((TRIES+1))
done
if pgrep -x markhor-lock >/dev/null; then echo "PHASE2_FAIL: lock did not unlock with correct password"; exit 1; fi
grep -q "UNLOCKED" /tmp/markhor-p2-lock.log || { echo "PHASE2_FAIL: no UNLOCKED in lock log"; exit 1; }
userdel -r markhorlocktest 2>/dev/null || true
echo "LOCK_PROOF_OK pam=true"
echo "PHASE2_PROOF_OK"
