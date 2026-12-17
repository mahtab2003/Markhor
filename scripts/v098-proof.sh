#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v098-proof.sh — v0.0.98 proof: Moonlight contacts
# search scans every contact, case-insensitively.
#
# Audit: markhor-search iterated contacts.json
# .take(50) BEFORE the name filter, so any contact
# past the 50th was never found, and matched the raw
# query against the lowercased name, so a capitalised
# query missed too. It also read only the legacy
# name/phone mirrors, missing a record stored
# first/last + phones[] only (the store's real
# schema), and Enter on a contact result hid
# Moonlight without launching anything (the bare
# "markhor-contacts" action was never spawned). v0.0.98
# scans every contact in store order, matches the
# lowercased query against legacy name and joined
# first+last, subtitles from phone or phones[0],
# and activation launches the action command.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 61 contacts — 60 fillers, target LAST
# (position 61, past the old cap) stored first/last
# + phones[] only with a unique name. Light run
# types the capitalised query "Zqxwtarget", dark
# run the all-caps "ZQXWTARGET"; the single result
# must be the target (Enter activates exactly it,
# SPOTLIGHT_ACTIVATE log, and the Contacts window
# actually opens). Captures
# docs/screenshots/v0.0.98/ (light + dark).
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.98
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v098-home-$RUN_ID"
export TMPDIR="$PWD/target/v098-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$TMPDIR" \
  "$HOME/.local/share/applications" "$HOME/.local/share/markhor"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
# Seed 61 contacts: 60 fillers, target last (position
# 61) first/last + phones[] only. Nothing else in the
# proof HOME or the system apps matches "zqxwtarget".
python3 - <<'PYEOF' || { echo "V098_FAIL: seeding"; exit 1; }
import json, os
home = os.environ["HOME"]
contacts = [{"id": "f%02d" % i, "first": "Filler",
             "last": "Person %02d" % i,
             "name": "Filler Person %02d" % i,
             "phones": ["000"], "phone": "000"}
            for i in range(1, 61)]
contacts.append({"id": "target", "first": "Zqxwtarget",
                 "last": "Person", "phones": ["555-0198"]})
assert len(contacts) == 61
open(os.path.join(home, ".local/share/markhor/contacts.json"),
     "w").write(json.dumps({"contacts": contacts}))
print("V098_SEED_OK contacts=61 target_position=61")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V098_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V098_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V098_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

run_mode() { # $1 mode, $2 query as typed, $3 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    markhorctl launcher spotlight >/dev/null 2>&1 || true
    sleep 1.2
    grep -q "SPOTLIGHT_SHOWN" "$TMPDIR/session.log" || fail "spotlight did not open ($1)"
    xdotool type --delay 60 "$2"; sleep 1
    sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1)"
    # Enter activates the (single) result: it must be
    # the target contact at position 61, and the
    # Contacts window must actually open.
    xdotool key Return; sleep 2
    grep -q "^SPOTLIGHT_ACTIVATE idx=0 kind=app title=Zqxwtarget Person$" \
      "$TMPDIR/session.log" \
      || fail "Enter did not activate the target contact ($1, query=$2)"
    CWID=$(xdotool search --name "^Contacts$" | head -1)
    [ -n "$CWID" ] || fail "Contacts window did not open ($1)"
    echo "GUI_SPOTLIGHT_CONTACTS_OK $1 query=$2 target_position=61 contacts-opened"
    stop_session
}

run_mode light "Zqxwtarget" "light-spotlight-contact.png"
run_mode dark "ZQXWTARGET" "dark-spotlight-contact.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.98/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V098_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V098_PROOF_OK"
