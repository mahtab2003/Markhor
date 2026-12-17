#!/bin/sh
# v219-proof.sh — pointer acceleration profile persistence:
# Settings -> Mouse applied the libinput accel profile live
# via xinput but persisted nothing, so a relogin/replug reset
# the device to the libinput adaptive default and the Flat
# choice was silently lost. Settings now persists
# accel_profile in mouse.toml on a successful apply and
# markhor-session re-applies it at login, before components.
# xinput/xrandr/setxkbmap/xset are PATH stubs recording argv
# — the host pointer devices are never touched.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v219-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/stubbin" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME LC_ALL
fail(){ echo "V219_FAIL: $1"; tail -30 "$ROOT/session.log" 2>/dev/null||true; echo "--- stub log:"; cat "$STUB_LOG" 2>/dev/null||true; exit 1; }
PIDS=""
cleanup(){ for p in $PIDS; do kill "$p" 2>/dev/null||true; done; sleep 1; for p in $PIDS; do kill -9 "$p" 2>/dev/null||true; done; rm -rf "$LOCKDIR" "$ROOT" 2>/dev/null||true; }
trap cleanup EXIT

# xinput stub: records argv; `list` answers with a master
# pointer + two slave pointers + a keyboard (real shape);
# `set-prop` fails on the master id=2 (no libinput property,
# as on real hardware) and on every device when
# XINPUT_SETPROP_RC is non-zero. XINPUT_NO_POINTERS=1 makes
# `list` report keyboards only.
cat > "$ROOT/stubbin/xinput" <<'EOF'
#!/bin/sh
echo "xinput $*" >> "$STUB_LOG"
if [ "$1" = "list" ]; then
  if [ "${XINPUT_NO_POINTERS:-0}" = 1 ]; then
    printf '%s\n' "⎣ Virtual core keyboard  id=3  [master keyboard]"
  else
    printf '%s\n' \
      "⎡ Virtual core pointer  id=2  [master pointer]" \
      "⎜   ↳ Logitech Mouse  id=10  [slave  pointer  (2)]" \
      "⎜   ↳ Touchpad  id=12  [slave  pointer  (2)]" \
      "⎣ Virtual core keyboard  id=3  [master keyboard]"
  fi
  exit 0
fi
if [ "$1" = "set-prop" ]; then
  if [ "${XINPUT_SETPROP_RC:-0}" != 0 ]; then
    echo "stub xinput set-prop error" >&2; exit "$XINPUT_SETPROP_RC"
  fi
  if [ "$2" = 2 ]; then
    echo "property 'libinput Accel Profile Enabled' doesn't exist" >&2
    exit 1
  fi
  exit 0
fi
exit 0
EOF
for tool in xrandr setxkbmap xset; do
  printf '#!/bin/sh\necho "%s $*" >> "$STUB_LOG"\nexit 0\n' "$tool" > "$ROOT/stubbin/$tool"
done
# Probe component: proves the session reached component spawn.
cat > "$ROOT/stubbin/markhor-probe219" <<'EOF'
#!/bin/sh
echo started > "$PROBE_OUT"
while :; do sleep 5; done
EOF
chmod +x "$ROOT/stubbin/"*
export PATH="$ROOT/stubbin:$PWD/target/debug:$PATH"
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$ROOT/xvfb.log" 2>&1 & PIDS="$PIDS $!"; sleep 1

run_case(){ # name; config files already written under $HOME
  export STUB_LOG="$ROOT/stub.log" PROBE_OUT="$ROOT/probe.out"
  : > "$STUB_LOG"; rm -f "$PROBE_OUT"; : > "$ROOT/session.log"
  markhor-session >"$ROOT/session.log" 2>&1 & SES_PID=$!
  i=0; while [ $i -lt 40 ]; do
    grep -q SESSION_STARTED "$ROOT/session.log" 2>/dev/null && [ -s "$PROBE_OUT" ] && break
    sleep 0.5; i=$((i+1))
  done
  grep -q SESSION_STARTED "$ROOT/session.log" || fail "$1: no SESSION_STARTED"
  [ -s "$PROBE_OUT" ] || fail "$1: probe component never ran"
  for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill "$c" 2>/dev/null||true; done
  kill "$SES_PID" 2>/dev/null||true; sleep 1; kill -9 "$SES_PID" 2>/dev/null||true
}
new_home(){
  export HOME="$ROOT/home-$1"; rm -rf "$HOME"
  mkdir -p "$HOME/.config/markhor"
  printf 'components = ["markhor-probe219"]\nalarm_check_secs = 0\n' \
    > "$HOME/.config/markhor/session.toml"
  export XINPUT_SETPROP_RC=0 XINPUT_NO_POINTERS=0
}
CFG() { echo "$HOME/.config/markhor"; }
no_xinput(){ grep -q "^xinput" "$STUB_LOG" && fail "$1: xinput must not run"; return 0; }

# 1. accel_profile=flat: exact set-prop argv on every pointer
#    (master tried and fails, both slaves applied).
new_home flat
printf 'accel_profile = "flat"\n' > "$(CFG)/mouse.toml"
run_case flat
grep -qx "xinput list" "$STUB_LOG" || fail "flat: xinput list missing"
grep -qx "xinput set-prop 10 libinput Accel Profile Enabled 0 1" "$STUB_LOG" \
  || fail "flat: exact set-prop argv for id=10 missing"
grep -qx "xinput set-prop 12 libinput Accel Profile Enabled 0 1" "$STUB_LOG" \
  || fail "flat: exact set-prop argv for id=12 missing"
grep -q "ACCEL_PROFILE_APPLIED profile=flat devices=2" "$ROOT/session.log" \
  || fail "flat: applied log"
echo "V219_FLAT_OK exact argv on both slaves, master failure tolerated"

# 2. accel_profile=adaptive: the 1 0 value pair.
new_home adaptive
printf 'accel_profile = "adaptive"\n' > "$(CFG)/mouse.toml"
run_case adaptive
grep -qx "xinput set-prop 10 libinput Accel Profile Enabled 1 0" "$STUB_LOG" \
  || fail "adaptive: exact set-prop argv missing"
grep -q "ACCEL_PROFILE_APPLIED profile=adaptive devices=2" "$ROOT/session.log" \
  || fail "adaptive: applied log"
echo "V219_ADAPTIVE_OK 1 0 pair applied"

# 3. Absent: xinput never runs, devices left as the system set them.
new_home absent
run_case absent
no_xinput absent
grep -q "ACCEL_PROFILE_SKIP no saved accel_profile" "$ROOT/session.log" \
  || fail "absent: skip log"
echo "V219_ABSENT_OK no xinput call, session started"

# 4. Invalid saved value: rejected, never passed to xinput.
new_home invalid
printf 'accel_profile = "custom"\n' > "$(CFG)/mouse.toml"
run_case invalid
no_xinput invalid
grep -q 'ACCEL_PROFILE_SKIP invalid accel_profile "custom"' "$ROOT/session.log" \
  || fail "invalid: skip log"
echo "V219_INVALID_OK rejected and logged, xinput not run"

# 5. Corrupt mouse.toml: skip, no crash.
new_home corrupt
printf 'accel_profile = [unclosed\n' > "$(CFG)/mouse.toml"
run_case corrupt
no_xinput corrupt
grep -q "ACCEL_PROFILE_SKIP" "$ROOT/session.log" || fail "corrupt: skip log"
echo "V219_CORRUPT_OK skipped, session started"

# 6. Every set-prop fails: honest FAIL with status + stderr,
#    no fake APPLIED, session still starts.
new_home xfail
printf 'accel_profile = "flat"\n' > "$(CFG)/mouse.toml"
export XINPUT_SETPROP_RC=1
run_case xfail
grep -qx "xinput set-prop 12 libinput Accel Profile Enabled 0 1" "$STUB_LOG" \
  || fail "xfail: set-prop not attempted"
grep -q "ACCEL_PROFILE_FAIL profile=flat xinput set-prop 12 libinput Accel Profile Enabled 0 1 status=exit status: 1 stub xinput set-prop error" "$ROOT/session.log" \
  || fail "xfail: fail log with status+stderr"
grep -q "ACCEL_PROFILE_APPLIED" "$ROOT/session.log" && fail "xfail: fake success logged"
echo "V219_XFAIL_OK failure logged with status+stderr, session started"

# 7. Saved profile but no pointer devices: skip, session starts.
new_home nodev
printf 'accel_profile = "flat"\n' > "$(CFG)/mouse.toml"
export XINPUT_NO_POINTERS=1
run_case nodev
grep -q "ACCEL_PROFILE_SKIP xinput reports no pointer devices" "$ROOT/session.log" \
  || fail "nodev: skip log"
grep -q "set-prop" "$STUB_LOG" && fail "nodev: set-prop must not run"
echo "V219_NODEV_OK no pointers, skipped, session started"

echo "V219_PROOF_OK cases=7"
