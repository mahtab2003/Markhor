#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# n1-session-auth-proof.sh — item N1(c) proof. Run ON the VPS as ubuntu.
#
# A throwaway unprivileged user (markhor-test, a sudo member so its
# own password satisfies PackageKit's auth_admin — the owner's
# markhor account is NOT sudo, so in his real session he types an
# admin password; that is polkit policy, not a bug) runs a real
# Markhor session under Xvfb with ONLY the session's own polkit
# agent (mate-polkit, started by markhor-session). Through the markhor-store
# GUI it installs cowsay (typing the test password into the agent
# dialog via xdotool), the proof asserts dpkg state, removes it
# the same way, and deletes the user. The password is random per
# run and is never printed or stored.
#
# The session runs inside an SSH login (ssh markhor-test@localhost)
# so it is a real logind session: a bare `sudo -u` invocation has
# NO logind session, and polkit then rejects the agent's
# registration ("User of caller and user of subject differs") —
# proven by the first N1 run, which got error 48 with the agent
# running but unregistered. The owner's RDP sessions are logind
# sessions (xrdp-sesman goes through PAM), so the SSH login is
# the faithful shape of his real session.
#
# Cleanup is PID/process-group scoped (item N0): the test session
# runs in its own setsid group, recorded in a pidfile; if the
# pidfile is missing the trap refuses any name-based kill.
set -e
export PATH="/usr/bin:/bin:/usr/local/bin:$PATH"
TESTUSER=markhor-test
# N1_TESTPASS overrides the random password (debugging aid: a
# fixed simple password rules out generation/typing issues).
TESTPASS=${N1_TESTPASS:-$(head -c 12 /dev/urandom | base64 | tr -d '/+=' | head -c 16)}
RUNDIR=/tmp/markhor-n1-run
# The pidfile lives outside $RUNDIR: that dir is owned by the test
# user (mode 700) and this script runs as ubuntu, so it could not
# write the file there (found by the first N1 run).
PGID_FILE=/tmp/markhor-n1-test.pgid
XVFB_PID=""
DBUS_PID=""
SESSION_PID=""
SSH_PID=""
cleanup() {
    PGID=""
    [ -f "$PGID_FILE" ] && PGID=$(cat "$PGID_FILE" 2>/dev/null)
    if [ -z "$PGID" ]; then
        echo "N1_REFUSE_CLEANUP: test-session pid file missing — refusing any name-based kill"
    else
        # sudo: the test session runs as the test user, and this
        # script runs as ubuntu — an unprivileged kill is refused
        # ("Operation not permitted", proven by the first N1 run's
        # leftover session). The kill is still PID/group-scoped.
        sudo /bin/kill -s TERM -- -"$PGID" 2>/dev/null || true
        sleep 2
        sudo /bin/kill -s KILL -- -"$PGID" 2>/dev/null || true
        rm -f "$PGID_FILE"
    fi
    [ -n "$XVFB_PID" ] && kill $XVFB_PID 2>/dev/null || true
    [ -n "$DBUS_PID" ] && sudo kill $DBUS_PID 2>/dev/null || true
    [ -n "$SSH_PID" ] && kill $SSH_PID 2>/dev/null || true
    sudo pkill -u $TESTUSER 2>/dev/null || true
    sleep 1
    sudo userdel -r $TESTUSER 2>/dev/null || sudo userdel $TESTUSER 2>/dev/null || true
    sudo rm -rf $RUNDIR
    # The session/store logs are deliberately KEPT (owned by the
    # deleted user's uid) so the proof's verbatim evidence can be
    # collected afterwards; the runner removes them explicitly.
    # (sudo for the dbus env file: it is owned by the test user.)
    sudo rm -f /tmp/n1-dbus.env 2>/dev/null || true
    rm -f /tmp/n1-key /tmp/n1-key.pub
    true
}
trap cleanup EXIT

for c in Xvfb xprop xwininfo xdotool markhor-session markhor-store sudo; do
    command -v $c >/dev/null || { echo "N1_MISSING_PREREQ $c"; exit 3; }
done
dpkg -l cowsay 2>/dev/null | grep -q "^ii" && { echo "N1_FAIL: cowsay already installed — refusing to run against a dirty state"; exit 1; }

# Stale leftovers from an aborted run: kill that run's test-user
# processes first (user-scoped — only the throwaway user's own
# processes; it cannot touch the owner's markhor sessions), then
# delete the user before recreating it.
sudo pkill -u $TESTUSER 2>/dev/null || true
sleep 1
sudo userdel -r $TESTUSER 2>/dev/null || true
sudo useradd -m -s /bin/bash $TESTUSER
sudo usermod -aG sudo $TESTUSER
printf '%s:%s\n' "$TESTUSER" "$TESTPASS" | sudo chpasswd
echo "N1_TEST_USER created (sudo member, random password, deleted on exit)"

# SSH key for the logind-session login (no password in the script).
KEYFILE=/tmp/n1-key
# sudo: stale files from a previous run are owned by the deleted
# test user's uid, and plain rm cannot remove them from sticky /tmp.
sudo rm -f "$KEYFILE" "$KEYFILE.pub" /tmp/n1-dbus.env /tmp/n1-session.log /tmp/n1-store.log
ssh-keygen -t ed25519 -f "$KEYFILE" -N '' -q
sudo mkdir -p /home/$TESTUSER/.ssh
sudo cp "$KEYFILE.pub" /home/$TESTUSER/.ssh/authorized_keys
sudo chown -R $TESTUSER:$TESTUSER /home/$TESTUSER/.ssh
sudo chmod 700 /home/$TESTUSER/.ssh
sudo chmod 600 /home/$TESTUSER/.ssh/authorized_keys

Xvfb :92 -screen 0 1280x800x24 >/tmp/n1-xvfb.log 2>&1 &
XVFB_PID=$!
sleep 1
sudo rm -rf $RUNDIR
sudo mkdir -p $RUNDIR
sudo chown $TESTUSER:$TESTUSER $RUNDIR
sudo chmod 700 $RUNDIR
# The session (bus + markhor-session + markhor-store) runs inside the SSH
# login so it owns a real logind session. The login writes the
# bus address to /tmp/n1-dbus.env for the outer script.
# markhor-store MUST run in this same login: polkit matches the agent
# to the caller's session, and a store launched via `sudo -u`
# from outside has NO logind session, so polkit finds no agent
# for it and fails with error 48 even though the agent is
# registered (proven by the previous N1 run: dialog search only
# found the agent's own unmapped 10x10 window).
ssh -i "$KEYFILE" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR $TESTUSER@localhost "XDG_RUNTIME_DIR=$RUNDIR DISPLAY=:92 HOME=/home/$TESTUSER sh -c 'OUT=\$(dbus-daemon --session --fork --print-address=1 --print-pid=1); printf \"%s\n%s\n\" \"\$(printf \"%s\" \"\$OUT\" | sed -n 1p)\" \"\$(printf \"%s\" \"\$OUT\" | sed -n 2p)\" > /tmp/n1-dbus.env; export DBUS_SESSION_BUS_ADDRESS=\"\$(sed -n 1p /tmp/n1-dbus.env)\"; setsid markhor-session > /tmp/n1-session.log 2>&1 & sleep 8; markhor-store > /tmp/n1-store.log 2>&1 & wait'" &
SSH_PID=$!
# The SSH login keeps the logind session alive while markhor-session runs.
for i in $(seq 1 20); do
    [ -f /tmp/n1-dbus.env ] && break
    sleep 1
done
[ -f /tmp/n1-dbus.env ] || { echo "N1_FAIL: logind session did not start the bus"; exit 1; }
DBUS_ADDR=$(sed -n 1p /tmp/n1-dbus.env)
DBUS_PID=$(sed -n 2p /tmp/n1-dbus.env)
echo "N1_DBUS addr=$DBUS_ADDR pid=$DBUS_PID ssh=$SSH_PID"
sleep 2
SESSION_PID=$(pgrep -u $TESTUSER -x markhor-session | head -1)
[ -n "$SESSION_PID" ] || { echo "N1_FAIL: markhor-session did not start as $TESTUSER"; tail -10 /tmp/n1-session.log; exit 1; }
OBSERVED_PGID=$(ps -o pgid= -p "$SESSION_PID" | tr -d ' ')
[ "$OBSERVED_PGID" = "$SESSION_PID" ] || { echo "N1_FAIL: session is not a group leader (pid=$SESSION_PID pgid=$OBSERVED_PGID)"; exit 1; }
printf '%s\n' "$OBSERVED_PGID" > "$PGID_FILE"
echo "N1_TEST_SESSION pid=$SESSION_PID pgid=$OBSERVED_PGID logind_session_via_ssh=$SSH_PID"
sleep 5
grep -q "SESSION_STARTED" /tmp/n1-session.log || { echo "N1_FAIL: session did not start"; tail -10 /tmp/n1-session.log; exit 1; }
grep -q "POLKIT_AGENT " /tmp/n1-session.log || { echo "N1_FAIL: session did not start any polkit agent"; grep POLKIT /tmp/n1-session.log; exit 1; }
echo "N1_AGENT_OK session started its own polkit agent: $(grep -m1 'POLKIT_AGENT ' /tmp/n1-session.log | sed 's/^POLKIT_AGENT //')"

# --- Install cowsay through the store GUI ---
# markhor-store was started inside the SSH login (same logind
# session as the agent); wait for its window here.
sleep 4
SWIN=""
for i in $(seq 1 15); do
    SWIN=$(DISPLAY=:92 xdotool search --name "Markhor Store" 2>/dev/null | head -1)
    [ -n "$SWIN" ] && break
    sleep 1
done
[ -n "$SWIN" ] || { echo "N1_FAIL: no store window"; tail -5 /tmp/n1-store.log; exit 1; }
AX=$(DISPLAY=:92 xwininfo -id "$SWIN" | awk '/Absolute upper-left X/ {print $4}')
AY=$(DISPLAY=:92 xwininfo -id "$SWIN" | awk '/Absolute upper-left Y/ {print $4}')
echo "N1_STORE_WIN $SWIN at $AX,$AY"
DISPLAY=:92 xdotool mousemove $((AX + 525)) $((AY + 28)) click 1
sleep 0.5
DISPLAY=:92 xdotool type --delay 40 "cowsay"
sleep 3
# First row's Install button: window-relative (864+48, 66+14).
# The agent can still be registering when the store's first
# transaction starts (lxpolkit probes the icon theme at startup,
# slow on a loaded box); if polkit finds no agent yet, the
# transaction fails with error 48 and no dialog appears. Retry
# the Install click once after a pause — by then the agent is
# registered and the dialog appears (proven by the flaky runs).
_attempt=1
DWIN=""
while [ $_attempt -le 2 ]; do
    DISPLAY=:92 xdotool mousemove $((AX + 912)) $((AY + 80)) click 1
    echo "N1_INSTALL_CLICKED attempt=$_attempt waiting for the agent dialog"
    for i in $(seq 1 25); do
        # --onlyvisible: the agent owns a hidden 10x10 window whose
        # name contains "authentication" — an unmapped match is not
        # a dialog (proven by the previous N1 run, which typed the
        # password into it and got error 48).
        DWIN=$(DISPLAY=:92 xdotool search --onlyvisible --name "Authentication" 2>/dev/null | head -1)
        [ -n "$DWIN" ] && break
        sleep 1
    done
    [ -n "$DWIN" ] && break
    echo "N1_INSTALL_RETRY no dialog on attempt $_attempt; store says: $(grep -m1 STORE_PK_FAILED /tmp/n1-store.log 2>/dev/null || echo none)"
    _attempt=$((_attempt + 1))
    sleep 10
done
[ -n "$DWIN" ] || { echo "N1_FAIL: no polkit auth dialog appeared"; grep -i "STORE_PK\|Failed" /tmp/n1-session.log /tmp/n1-store.log | tail -5; exit 1; }

# dialog_click <win> <identity|password|ok>: click a control of
# the lxpolkit auth dialog, positioned from the dialog's own
# measured size (two layouts, both measured from real captures).
dialog_click() {
    _w=$1; _role=$2
    _dx=$(DISPLAY=:92 xwininfo -id "$_w" | awk '/Absolute upper-left X/ {print $4}')
    _dy=$(DISPLAY=:92 xwininfo -id "$_w" | awk '/Absolute upper-left Y/ {print $4}')
    _dh=$(DISPLAY=:92 xwininfo -id "$_w" | awk '/^  Height/ {print $2}')
    if [ "$_dh" -ge 245 ]; then
        # Install dialog, 585x254.
        case "$_role" in
            identity) _x=350; _y=120;;
            password) _x=350; _y=165;;
            ok)       _x=540; _y=240;;
        esac
    else
        # Remove dialog, 457x236.
        case "$_role" in
            identity) _x=255; _y=80;;
            password) _x=255; _y=138;;
            ok)       _x=388; _y=198;;
        esac
    fi
    DISPLAY=:92 xdotool mousemove $((_dx + _x)) $((_dy + _y)) click 1
}

echo "N1_AUTH_DIALOG_OK win=$DWIN"
DISPLAY=:92 xwininfo -id "$DWIN" 2>/dev/null | grep -E "Absolute|Width|Height|Map State" | tr '\n' ' '; echo
DISPLAY=:92 xprop -id "$DWIN" WM_CLASS WM_NAME 2>/dev/null | head -2
# windowfocus (direct XSetInputFocus) rather than windowactivate:
# the dialog must own keyboard focus or the typed password goes
# to whatever window is focused (the previous run's empty field).
DISPLAY=:92 xdotool windowfocus "$DWIN"
sleep 2
echo "N1_DIALOG_FOCUS $(DISPLAY=:92 xdotool getwindowfocus 2>/dev/null) (want $DWIN)"
# Capture the dialog for inspection (rootdump, not xwd: xwd
# mis-parses the overlay and paints transparent margins black).
# /tmp/n1-rootdump is copied to the VPS with this script.
DISPLAY=:92 RD_OUT=/tmp/n1-auth-dialog.rgb /tmp/n1-rootdump >/dev/null 2>&1 || true
# The Identity dropdown defaults to the FIRST admin (ubuntu),
# not the test user — typing the test password for ubuntu fails
# PAM ("Authentication failure", proven by the previous N1 run).
# Open the dropdown and pick markhor-test (one Down from ubuntu).
DX=$(DISPLAY=:92 xwininfo -id "$DWIN" | awk '/Absolute upper-left X/ {print $4}')
DY=$(DISPLAY=:92 xwininfo -id "$DWIN" | awk '/Absolute upper-left Y/ {print $4}')
dialog_click "$DWIN" identity
sleep 1.5
DISPLAY=:92 xdotool key Down
sleep 1
DISPLAY=:92 xdotool key Return
sleep 1
DISPLAY=:92 RD_OUT=/tmp/n1-auth-identity.rgb /tmp/n1-rootdump >/dev/null 2>&1 || true
# Focus the password field with Tab: after the dropdown
# selection focus sits on the combo, and a mouse click on the
# entry did NOT move it there (the previous run's typed
# screenshot showed an empty field — the click was eaten
# somewhere between the WM replay and the GTK entry).
DISPLAY=:92 xdotool key Tab
sleep 0.5
DISPLAY=:92 xdotool type --delay 60 "$TESTPASS"
sleep 0.5
# Screenshot after typing (dots in the field?) before submitting.
DISPLAY=:92 RD_OUT=/tmp/n1-auth-typed.rgb /tmp/n1-rootdump >/dev/null 2>&1 || true
# Click OK rather than Return: the entry's Enter does not
# reliably trigger this dialog's default response.
dialog_click "$DWIN" ok
echo "N1_PASSWORD_TYPED waiting for dpkg state"
OK=0
for i in $(seq 1 40); do
    if dpkg -l cowsay 2>/dev/null | grep -q "^ii"; then OK=1; break; fi
    sleep 2
done
[ "$OK" = "1" ] || { echo "N1_FAIL: cowsay not installed after auth"; grep -i "STORE_PK\|Failed" /tmp/n1-session.log /tmp/n1-store.log | tail -8; exit 1; }
dpkg -l cowsay | grep "^ii"
echo "N1_INSTALL_OK cowsay installed through the session's own agent"

# --- Remove it the same way ---
# The store needs a moment to refresh the row from Install to
# Remove after the transaction; clicking too early hits a stale
# Install button and no dialog appears (proven by the first
# remove attempt). Wait up to 30 s for the refresh (diagnostic:
# if the row still shows Install after 30 s, the store's
# transaction thread never saw PackageKit's Finished signal).
for i in $(seq 1 6); do
    DISPLAY=:92 xdotool mousemove $((AX + 100)) $((AY + 100)) 2>/dev/null || true
    sleep 5
done
DISPLAY=:92 xdotool windowfocus "$SWIN"
sleep 0.5
DISPLAY=:92 RD_OUT=/tmp/n1-before-remove.rgb /tmp/n1-rootdump >/dev/null 2>&1 || true
DISPLAY=:92 xdotool mousemove $((AX + 912)) $((AY + 80)) click 1
echo "N1_REMOVE_CLICKED waiting for the agent dialog"
DWIN=""
for i in $(seq 1 25); do
    DWIN=$(DISPLAY=:92 xdotool search --onlyvisible --name "Authentication" 2>/dev/null | head -1)
    [ -n "$DWIN" ] && break
    sleep 1
done
[ -n "$DWIN" ] || { echo "N1_FAIL: no auth dialog for remove"; exit 1; }
DISPLAY=:92 xdotool windowfocus "$DWIN"
sleep 2
echo "N1_DIALOG_FOCUS_REMOVE $(DISPLAY=:92 xdotool getwindowfocus 2>/dev/null) (want $DWIN)"
DISPLAY=:92 xwininfo -id "$DWIN" 2>/dev/null | grep -E "Absolute|Width|Height" | tr '\n' ' '; echo
DISPLAY=:92 RD_OUT=/tmp/n1-remove-dialog.rgb /tmp/n1-rootdump >/dev/null 2>&1 || true
# Same Identity default as the install dialog: pick markhor-test.
DX=$(DISPLAY=:92 xwininfo -id "$DWIN" | awk '/Absolute upper-left X/ {print $4}')
DY=$(DISPLAY=:92 xwininfo -id "$DWIN" | awk '/Absolute upper-left Y/ {print $4}')
dialog_click "$DWIN" identity
sleep 1.5
DISPLAY=:92 xdotool key Down
sleep 1
DISPLAY=:92 xdotool key Return
sleep 1
DISPLAY=:92 xdotool key Tab
sleep 0.5
DISPLAY=:92 xdotool type --delay 60 "$TESTPASS"
sleep 0.5
dialog_click "$DWIN" ok
OK=0
for i in $(seq 1 40); do
    if ! dpkg -l cowsay 2>/dev/null | grep -q "^ii"; then OK=1; break; fi
    sleep 2
done
[ "$OK" = "1" ] || { echo "N1_FAIL: cowsay still installed after remove"; exit 1; }
echo "N1_REMOVE_OK cowsay removed through the session's own agent"
echo "N1_PROOF_OK"
