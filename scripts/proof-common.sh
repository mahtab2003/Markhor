#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# proof-common.sh — single-flight + per-run resources for proof gates.
# Source AFTER `cd` to the repo root, BEFORE any pkill/Xvfb/HOME setup:
#   . "$(dirname "$0")/proof-common.sh"
# Provides: RUN_ID (this shell's PID, exported for the python
# heredocs), DISP and DISP2 (two free X displays, ":90" .. ":99").
#
# Single-flight: an atomic lock directory with the owner's pid.
# A second proof run fails fast with PROOF_FAIL instead of pkill-ing
# the first run's session — the watchdog's 20-minute ticks used to
# spawn overlapping runs that corrupted each other's proof sessions
# (global pkill, fixed displays, shared /tmp). A crashed run's lock
# is stolen only when its owner pid is dead, so orphans can never
# wedge the gate. (Two flock-based attempts failed first: `exec 9>`
# + `flock -n 9` leaked because every child inherited FD 9, and the
# `flock -n lock cmd` re-exec leaked because the command child
# inherited flock's lock fd — a dbus-daemon orphan held the lock
# for hours. A lockdir has no fd to inherit.)
LOCKDIR=/tmp/markhor-proof.lockdir
if mkdir "$LOCKDIR" 2>/dev/null; then
  echo $$ > "$LOCKDIR/pid"
else
  owner=$(cat "$LOCKDIR/pid" 2>/dev/null || echo "")
  if [ -n "$owner" ] && kill -0 "$owner" 2>/dev/null; then
    echo "PROOF_FAIL: another proof run holds $LOCKDIR (pid $owner)"
    exit 1
  fi
  if [ -z "$owner" ]; then
    # mkdir done but no pid yet: a live run that just started.
    # Only steal a lockdir with no pid after 60s (a crash between
    # mkdir and the pid write).
    age=$(( $(date +%s) - $(stat -c %Y "$LOCKDIR" 2>/dev/null || echo 0) ))
    if [ "$age" -lt 60 ]; then
      echo "PROOF_FAIL: another proof run holds $LOCKDIR (starting)"
      exit 1
    fi
  fi
  rm -rf "$LOCKDIR"
  mkdir "$LOCKDIR" 2>/dev/null || { echo "PROOF_FAIL: lost the race for $LOCKDIR"; exit 1; }
  echo $$ > "$LOCKDIR/pid"
fi
export RUN_ID=$$
# 0.1.2 privacy gate (owner order): every proof screenshot is
# the demo identity, never a real person. Root cause of the
# v0.0.248/249 leak was proof scripts hard-setting a real
# username; the identity is now forced here, in one place, and
# scripts/audit-privacy.sh fails any script that sets another.
export USER=alex
export HOSTNAME=markhor-demo
[ "$USER" = "alex" ] || { echo "PROOF_FAIL: USER must be alex"; exit 1; }
DISP=""
DISP2=""
for d in 90 91 92 93 94 95 96 97 98 99; do
  if [ ! -e "/tmp/.X$d-lock" ]; then
    if [ -z "$DISP" ]; then DISP=:$d; else DISP2=:$d; break; fi
  fi
done
[ -n "$DISP" ] && [ -n "$DISP2" ] || { echo "PROOF_FAIL: need two free X displays"; exit 1; }
