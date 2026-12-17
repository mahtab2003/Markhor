#!/bin/sh
# v230-proof.sh — owner round 2 slice 7: macOS-style
# polkit authentication agent. The sandbox has no polkit,
# helper, or system bus, so the sheet is driven through
# the agent's --simulate harness (fabricated
# BeginAuthentication payload) against a fake
# polkit-agent-helper-1 implementing the documented line
# protocol (cookie, PAM_PROMPT_ECHO_OFF, SUCCESS/
# FAILURE). Real registration + real helper are proven
# on the test VPS after install. Comp-off, dark+light
# default, dark font17, identity picker, wrong-password
# shake + retry, attempts cap, cancel (Esc + button),
# echo-on second prompt, Caps Lock hint, Reduce Motion
# no-shake, and the session's honest fallback log when
# registration cannot succeed (sandbox).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.230; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json "$OUT"/manifest.json
. scripts/proof-common.sh
export HOME="$PWD/target/v230-home-$RUN_ID"
export TMPDIR="$PWD/target/v230-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
printf 'layout = "us"\nvariant = ""\n' > "$HOME/.config/markhor/keyboard.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
export LANG=en_US.UTF-8
CFG="$HOME/.config/markhor"
SW=1280; SH=720
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

# Fake helper: records ONLY username+cookie (never the
# password), accepts anything except the literal "wrong".
cat > "$TMPDIR/fake-helper.sh" <<'EOF'
#!/bin/sh
read cookie
echo "user=$1 cookie=$cookie" >> "$FAKE_HELPER_LOG"
echo "PAM_PROMPT_ECHO_OFF Password: "
read pw
if [ "$pw" = "wrong" ]; then echo "FAILURE"; else echo "SUCCESS"; fi
EOF
# Fake helper with info + echo-on second prompt (OTP).
cat > "$TMPDIR/fake-helper-otp.sh" <<'EOF'
#!/bin/sh
read cookie
echo "user=$1 cookie=$cookie" >> "$FAKE_HELPER_LOG"
echo "PAM_PROMPT_ECHO_OFF Password: "
read pw
echo "PAM_TEXT_INFO Enter the code from your token"
echo "PAM_PROMPT_ECHO_ON One-time code: "
read code
echo "SUCCESS"
EOF
chmod +x "$TMPDIR/fake-helper.sh" "$TMPDIR/fake-helper-otp.sh"
export FAKE_HELPER_LOG="$TMPDIR/helper.log"
: > "$FAKE_HELPER_LOG"

fail() {
    echo "V230_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/agent.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
AGENT_PID=""
stop_agent() {
    if [ -n "$AGENT_PID" ]; then kill_pid "$AGENT_PID"; AGENT_PID=""; sleep 1; fi
}
cleanup() {
    stop_agent
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V230_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V230_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\nwallpaper = "aurora-%s.png"\n' \
      "$1" "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
win_geo() {
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
wait_log() {
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
geom_xy() { # $1 regex with two groups, from agent log
    python3 - "$TMPDIR/agent.log" "$1" <<'PYEOF'
import re, sys
found = None
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("AUTH_SHEET_GEOM"):
        m = re.search(sys.argv[2], l)
        if m:
            found = (int(m.group(1)), int(m.group(2)))
if not found:
    sys.exit(1)
print(found[0], found[1])
PYEOF
}
click_geom() { # $1 regex
    win_geo "Authentication Required"
    set -- $(geom_xy "$1") || fail "coords $1"
    xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1
    sleep 1
}
start_sim() { # extra args passed to --simulate
    : > "$TMPDIR/agent.log"
    MARKHOR_POLKIT_HELPER="$TMPDIR/fake-helper.sh" \
        markhor-polkit-agent --simulate "$@" >"$TMPDIR/agent.log" 2>&1 &
    AGENT_PID=$!
    wait_log "$TMPDIR/agent.log" "AUTH_SHEET " "sheet open"
    sleep 1
    win_geo "Authentication Required"
    echo "sheet geo $WX,$WY ${WW}x$WH"
}
wait_agent_exit() { # $1 expected exit code $2 what
    i=0
    while [ $i -lt 40 ]; do
        if ! kill -0 "$AGENT_PID" 2>/dev/null; then break; fi
        sleep 0.5; i=$((i + 1))
    done
    if kill -0 "$AGENT_PID" 2>/dev/null; then fail "agent did not exit: $2"; fi
    set +e
    wait "$AGENT_PID"; RC=$?
    set -e
    AGENT_PID=""
    [ "$RC" = "$1" ] || fail "agent exit $RC != $1 ($2)"
    echo "V230_AGENT_EXIT ok rc=$RC $2"
}

# ===== dark default comp-off =====
start_session dark
# Sandbox has no polkit/system bus: registration must fail
# honestly and the session must say so (fallback none here,
# lxpolkit on a real install).
grep -q "POLKIT_AGENT_FAIL markhor-polkit-agent" "$TMPDIR/session.log" \
  || fail "session did not log registration failure"
grep -q "POLKIT_AGENT none" "$TMPDIR/session.log" \
  || fail "session did not log fallback outcome"
echo "V230_SESSION_FALLBACK_LOG ok"
grep "POLKIT_AGENT" "$TMPDIR/session.log" | head -3

# --- sheet, masked entry, wrong -> shake+retry, correct ---
start_sim --simulate-identities "ubuntu:Ubuntu"
grep -q "grab_keyboard=true" "$TMPDIR/agent.log" || fail "keyboard grab"
shot dark-sheet.png
xdotool type "wrong"; sleep 1
shot dark-sheet-masked.png
# Sample window x through the failure shake.
xdotool key Return
SHAKE_MAX=0; BASE_X=""
i=0
while [ $i -lt 30 ]; do
    X=$(xdotool search --name "Authentication Required" getwindowgeometry %@ 2>/dev/null \
        | awk -F'[ ,]+' '/Position:/ {print $3}')
    if [ -n "$X" ]; then
        [ -z "$BASE_X" ] && BASE_X=$X
        D=$((X - BASE_X)); [ $D -lt 0 ] && D=$((-D))
        [ $D -gt $SHAKE_MAX ] && SHAKE_MAX=$D
    fi
    sleep 0.02; i=$((i + 1))
done
echo "V230_SHAKE max_deviation=${SHAKE_MAX}px"
[ "$SHAKE_MAX" -gt 2 ] || fail "sheet did not shake on failure"
sleep 1
shot dark-sheet-wrong.png
grep -q "AUTH_RESULT" "$TMPDIR/agent.log" && fail "challenge resolved after 1 wrong attempt"
xdotool type "fixture-pass"; sleep 0.5
xdotool key Return; sleep 1
wait_agent_exit 0 "success after retry"
grep -q "SIMULATE_RESULT success" "$TMPDIR/agent.log" || fail "simulate success"
grep -q "AUTH_RESULT .*result=success attempts=1" "$TMPDIR/agent.log" \
  || fail "auth result log"
# Helper saw username+cookie twice (retry respawn), and the
# password appears in NO log.
[ "$(grep -c 'user=ubuntu cookie=simulate-cookie' "$FAKE_HELPER_LOG")" = "2" ] \
  || fail "helper respawn/cookie relay"
if grep -q "fixture-pass" "$TMPDIR/agent.log" "$FAKE_HELPER_LOG" "$TMPDIR/session.log"; then
    fail "password leaked into a log"
fi
echo "V230_RETRY_SUCCESS ok password-not-logged"

# --- attempts cap: wrong x3 -> failed ---
start_sim --simulate-identities "ubuntu:Ubuntu"
for n in 1 2 3; do
    xdotool type "wrong"; sleep 0.5
    xdotool key Return; sleep 1
done
wait_agent_exit 4 "attempts cap"
grep -q "SIMULATE_RESULT failed" "$TMPDIR/agent.log" || fail "simulate failed"
grep -q "result=failed attempts=3" "$TMPDIR/agent.log" || fail "attempts=3 log"
echo "V230_ATTEMPTS_CAP ok"

# --- echo-on second prompt + info line ---
: > "$TMPDIR/agent.log"
MARKHOR_POLKIT_HELPER="$TMPDIR/fake-helper-otp.sh" \
    markhor-polkit-agent --simulate --simulate-identities "ubuntu:Ubuntu" \
    >"$TMPDIR/agent.log" 2>&1 &
AGENT_PID=$!
wait_log "$TMPDIR/agent.log" "AUTH_SHEET " "otp sheet"
sleep 1
xdotool type "fixture-pass"; sleep 0.5
xdotool key Return; sleep 1
shot dark-sheet-otp.png
xdotool type "123456"; sleep 0.5
shot dark-sheet-otp-typed.png
xdotool key Return; sleep 1
wait_agent_exit 0 "otp success"
echo "V230_ECHO_ON ok"

# --- Caps Lock hint ---
start_sim --simulate-identities "ubuntu:Ubuntu"
xdotool key Caps_Lock; sleep 0.5
xdotool type "a"; sleep 1
shot dark-sheet-capslock.png
xdotool key Caps_Lock; sleep 0.5
xdotool key Escape; sleep 1
wait_agent_exit 3 "esc cancel after caps"
grep -q "SIMULATE_RESULT cancelled" "$TMPDIR/agent.log" || fail "esc cancel result"
echo "V230_ESC_CANCEL ok"

# --- Reduce Motion: no shake ---
printf 'reduce_motion = true\n' > "$CFG/metrics.toml"
start_sim --simulate-identities "ubuntu:Ubuntu"
xdotool type "wrong"; sleep 0.5
win_geo "Authentication Required"; BASE_X=$WX
xdotool key Return
SHAKE_MAX=0
i=0
while [ $i -lt 25 ]; do
    X=$(xdotool search --name "Authentication Required" getwindowgeometry %@ 2>/dev/null \
        | awk -F'[ ,]+' '/Position:/ {print $3}')
    if [ -n "$X" ]; then
        D=$((X - BASE_X)); [ $D -lt 0 ] && D=$((-D))
        [ $D -gt $SHAKE_MAX ] && SHAKE_MAX=$D
    fi
    sleep 0.02; i=$((i + 1))
done
echo "V230_REDUCE_MOTION max_deviation=${SHAKE_MAX}px"
[ "$SHAKE_MAX" = "0" ] || fail "sheet shook under Reduce Motion"
shot dark-sheet-reduce-motion-wrong.png
xdotool key Escape; sleep 1
wait_agent_exit 3 "reduce motion cancel"
rm -f "$CFG/metrics.toml"
stop_session

# ===== light default comp-off: cancel button =====
start_session light
start_sim --simulate-identities "mahtab:Mahtab Hassan"
shot light-sheet.png
click_geom 'cancel_xy=(\d+),(\d+)'
wait_agent_exit 3 "cancel button"
grep -q "result=cancelled" "$TMPDIR/agent.log" || fail "cancel button result"
echo "V230_CANCEL_BUTTON ok"
stop_session

# ===== dark font17 comp-off: identity picker =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
start_sim --simulate-identities "ubuntu:Ubuntu,mahtab:Mahtab Hassan,markhor:markhor"
shot dark-font17-picker.png
# Click the second identity row (geometry from the log).
win_geo "Authentication Required"
IY=$(python3 -c "
import re
last=''
for l in open('$TMPDIR/agent.log'):
    if l.startswith('AUTH_SHEET_GEOM'): last=l
print(re.search(r'identity_y=(\d+)', last).group(1))")
RH=$(python3 -c "
import re
last=''
for l in open('$TMPDIR/agent.log'):
    if l.startswith('AUTH_SHEET_GEOM'): last=l
print(re.search(r'row_h=(\d+)', last).group(1))")
xdotool mousemove $(($WX + $WW / 2)) $(($WY + IY + RH + RH / 2)) click 1
sleep 1
shot dark-font17-picker-selected.png
xdotool type "fixture-pass"; sleep 0.5
click_geom 'auth_xy=(\d+),(\d+)'
wait_agent_exit 0 "picker authenticate click"
grep -q "user=mahtab cookie=simulate-cookie" "$FAKE_HELPER_LOG" \
  || fail "helper did not receive selected identity"
echo "V230_IDENTITY_PICKER ok"
stop_session
rm -f "$CFG/metrics.toml"

printf '\n]}\n' >> "$MANIFEST"
cat "$MANIFEST"
python3 scripts/audit-surface-geometry.py "$OUT" "$MANIFEST" \
    || fail "surface geometry audit"
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V230_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
