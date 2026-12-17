#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v099-proof.sh — v0.0.99 proof: markhor-notify seen-apps
# store retains every app past 50.
#
# Audit: record_seen_app sorted notify-apps.json then
# truncate(50), so the alphabetically-last app was
# dropped on every write — a 51st notifying app never
# reached Settings → Notifications and its per-app
# switch was unreachable (the Settings list scrolls
# since v0.0.94; its reader has no cap; per-app
# switches persist as disabled_apps in notify.toml).
# The notification history cap is separate and
# intentional (oldest-first FIFO at 50). v0.0.99
# retains every seen app, sorted and deduped.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with 60 seen apps NotifyApp01..60, then a REAL
# notify-send -a "Zqxwtarget Notify" (61st app, sorts
# last — exactly the one the old code dropped) driven
# end-to-end through markhor-notify on the session bus;
# the store must then hold 61 apps with the target
# last. Settings → Notifications (800x620, 9-row
# viewport, max offset 52) is wheeled to the end, the
# target's switch is painted (light + dark captures
# docs/screenshots/v0.0.99/) and toggles off/on
# persisting in notify.toml. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.99
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v099-home-$RUN_ID"
export TMPDIR="$PWD/target/v099-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
home = sys.argv[1]
apps = ["NotifyApp%02d" % (i + 1) for i in range(60)]
json.dump(apps, open(os.path.join(
    home, ".local/share/markhor/notify-apps.json"), "w"))
print("V099_SEED_OK apps=60")
PYEOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V099_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/settings.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${SET_PID:-}"; SET_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V099_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V099_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_store() { # $1 label
    python3 - "$HOME" <<'PYEOF' || fail "seen-apps store ($1)"
import json, os, sys
apps = json.load(open(os.path.join(
    sys.argv[1], ".local/share/markhor/notify-apps.json")))
assert len(apps) == 61, len(apps)
assert apps == sorted(apps), "not sorted"
assert apps[-1] == "Zqxwtarget Notify", apps[-1]
print("V099_STORE_OK apps=61 last=Zqxwtarget Notify")
PYEOF
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
last_offset() {
    grep "$2" "$1" | tail -1 | sed -n 's/.*offset=\([0-9]*\).*/\1/p'
}

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
}
start_settings() {
    : > "$TMPDIR/settings.log"
    markhor-settings --page notifications >"$TMPDIR/settings.log" 2>&1 &
    SET_PID=$!
    sleep 3
    grep -q "SETTINGS_READY" "$TMPDIR/settings.log" \
      || fail "settings did not start"
    PWID=$(xdotool search --class Settings | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "System Settings" | head -1)
    [ -n "$PWID" ] || fail "settings window not found"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "SETTINGS_WINDOW x=$WX y=$WY apps=61 max=52"
    sleep 1
}
# Client coords as v0.0.94 (800x620, content x=256):
# per-app switches x=556..600, first row y=116 pitch 44,
# last row at the end offset y=468, switch centre
# (578,480). Wheel over the list scrolls 3 rows/notch
# (click 4 towards the end), clamped at max=52.
run_mode() { # $1 mode, $2 shot
    start_session "$1"
    if [ "$1" = light ]; then
        # Real 61st notification end-to-end: wait for the
        # bus name, then notify-send as the target app.
        _i=0
        while [ $_i -lt 20 ]; do
            dbus-send --session --print-reply \
              --dest=org.freedesktop.DBus /org/freedesktop/DBus \
              org.freedesktop.DBus.NameHasOwner \
              string:org.freedesktop.Notifications 2>/dev/null \
              | grep -q "boolean true" && break
            sleep 0.5; _i=$((_i + 1))
        done
        notify-send -a "Zqxwtarget Notify" -t 1500 \
          "V099 proof" "61st seen app" || fail "notify-send"
        sleep 2
        echo "GUI_NOTIFY_61ST_OK real notify-send app=Zqxwtarget Notify"
    fi
    check_store "$1"
    start_settings
    xdotool mousemove $(($WX + 400)) $(($WY + 300))
    xdotool click --repeat 20 --delay 60 4; sleep 0.8
    WOFF=$(last_offset "$TMPDIR/settings.log" "^SETTINGS_NOTIF_SCROLL offset=")
    [ "$WOFF" = "52" ] || fail "wheel to end offset ($WOFF of 52, $1)"
    grep "^SETTINGS_NOTIF_SCROLL " "$TMPDIR/settings.log" | tail -1 \
      | grep -q "offset=52 max=52" || fail "scroll max ($1)"
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    echo "GUI_SETTINGS_NOTIF_END_OK $1 offset=52 max=52 last=Zqxwtarget Notify"
    # The 61st app's switch toggles and persists.
    click_rel 578 480 1
    grep -q "^SETTINGS_NOTIF_APP app=Zqxwtarget Notify on=false" \
      "$TMPDIR/settings.log" || fail "61st switch toggle off ($1)"
    grep -q "Zqxwtarget Notify" "$HOME/.config/markhor/notify.toml" \
      || fail "disabled_apps persisted ($1)"
    click_rel 578 480 1
    grep -q "^SETTINGS_NOTIF_APP app=Zqxwtarget Notify on=true" \
      "$TMPDIR/settings.log" || fail "61st switch toggle back on ($1)"
    if grep -q "Zqxwtarget Notify" "$HOME/.config/markhor/notify.toml"; then
        fail "disabled_apps cleared ($1)"
    fi
    echo "GUI_SETTINGS_NOTIF_SWITCH_OK $1 61st-app toggles+persist"
    kill_pid "$SET_PID"; SET_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-settings-notif-61st.png"
run_mode dark "dark-settings-notif-61st.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.99/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V099_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V099_PROOF_OK"
