#!/bin/sh
# v217-proof.sh — Night Mode login re-apply: Control Hub
# persists night_mode in control.toml (legacy theme.toml read
# as migration) and warms the gamma on toggle, but nothing
# re-applied it at login, so the tile showed On over a neutral
# display after relogin. markhor-session now re-applies it after
# the display mode/scale apply and before components, only
# when on=true (off/absent never neutralises a gamma set
# outside Markhor). xrandr/setxkbmap/xset are PATH stubs
# recording argv — the host display is never touched.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v217-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/stubbin" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME LC_ALL
fail(){ echo "V217_FAIL: $1"; tail -30 "$ROOT/session.log" 2>/dev/null||true; echo "--- stub log:"; cat "$STUB_LOG" 2>/dev/null||true; exit 1; }
PIDS=""
cleanup(){ for p in $PIDS; do kill "$p" 2>/dev/null||true; done; sleep 1; for p in $PIDS; do kill -9 "$p" 2>/dev/null||true; done; rm -rf "$LOCKDIR" "$ROOT" 2>/dev/null||true; }
trap cleanup EXIT

# xrandr stub: records argv; a bare/`--query` call answers
# with a disconnected output first, then two connected ones
# (first connected must win, as in markhor-control). A --gamma
# call fails when XRANDR_GAMMA_RC is non-zero.
cat > "$ROOT/stubbin/xrandr" <<'EOF'
#!/bin/sh
if [ $# -eq 0 ]; then echo "xrandr" >> "$STUB_LOG"; else echo "xrandr $*" >> "$STUB_LOG"; fi
case " $* " in
  *" --gamma "*)
    if [ "${XRANDR_GAMMA_RC:-0}" != 0 ]; then echo "stub xrandr gamma error" >&2; exit "$XRANDR_GAMMA_RC"; fi
    exit 0 ;;
esac
if [ $# -eq 0 ] || [ "$1" = "--query" ]; then
  cat <<'OUT'
Screen 0: minimum 320 x 200, current 1920 x 1080, maximum 16384 x 16384
HDMI-1 disconnected (normal left inverted right x axis y axis)
eDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 344mm x 194mm
   1920x1080     60.00*+
DP-1 connected 1280x720+0+0 (normal left inverted right x axis y axis) 200mm x 100mm
OUT
fi
exit 0
EOF
for tool in setxkbmap xset; do
  printf '#!/bin/sh\necho "%s $*" >> "$STUB_LOG"\nexit 0\n' "$tool" > "$ROOT/stubbin/$tool"
done
# Probe component: proves the session reached component spawn.
cat > "$ROOT/stubbin/markhor-probe217" <<'EOF'
#!/bin/sh
echo started > "$PROBE_OUT"
while :; do sleep 5; done
EOF
chmod +x "$ROOT/stubbin/"*
export PATH="$ROOT/stubbin:$PWD/target/debug:$PATH"
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$ROOT/xvfb.log" 2>&1 & PIDS="$PIDS $!"; sleep 1

GAMMA_LINE="xrandr --output eDP-1 --gamma 1.0:0.85:0.68 --brightness 0.95"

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
  printf 'components = ["markhor-probe217"]\nalarm_check_secs = 0\n' \
    > "$HOME/.config/markhor/session.toml"
  export XRANDR_GAMMA_RC=0
}
CFG() { echo "$HOME/.config/markhor"; }
no_gamma(){ grep -q -- "--gamma" "$STUB_LOG" && fail "$1: gamma must not be applied"; return 0; }

# 1. night_mode=true in control.toml: exact xrandr argv, and
#    after the display mode apply (display.toml set here so
#    the ordering is observable in the stub log).
new_home on
printf 'night_mode = true\n' > "$(CFG)/control.toml"
printf 'mode = "1280x720"\n' > "$(CFG)/display.toml"
run_case on
grep -qx "$GAMMA_LINE" "$STUB_LOG" || fail "on: exact gamma argv missing"
grep -qx "xrandr" "$STUB_LOG" || fail "on: plain xrandr query (markhor-control shape) missing"
grep -q "NIGHT_MODE_APPLIED output=eDP-1 gamma=1.0:0.85:0.68 brightness=0.95 source=control.toml" "$ROOT/session.log" || fail "on: applied log"
mode_ln=$(grep -n -- "--mode 1280x720" "$STUB_LOG" | head -1 | cut -d: -f1)
gamma_ln=$(grep -n -- "--gamma" "$STUB_LOG" | head -1 | cut -d: -f1)
[ -n "$mode_ln" ] && [ -n "$gamma_ln" ] && [ "$mode_ln" -lt "$gamma_ln" ] || fail "on: gamma must land after display mode apply (mode=$mode_ln gamma=$gamma_ln)"
echo "V217_ON_OK exact argv, first connected output, after display apply"

# 2. night_mode=false: no gamma call, no neutralising write.
new_home off
printf 'night_mode = false\n' > "$(CFG)/control.toml"
run_case off
no_gamma off
grep -q "^xrandr" "$STUB_LOG" && fail "off: xrandr must not run at all"
grep -q "NIGHT_MODE_SKIP night_mode=false in control.toml" "$ROOT/session.log" || fail "off: skip log"
echo "V217_OFF_OK no xrandr call, gamma left as-is"

# 3. Absent everywhere: no gamma call, session starts.
new_home absent
run_case absent
no_gamma absent
grep -q "^xrandr" "$STUB_LOG" && fail "absent: xrandr must not run at all"
grep -q "NIGHT_MODE_SKIP no saved night_mode" "$ROOT/session.log" || fail "absent: skip log"
echo "V217_ABSENT_OK no xrandr call, session started"

# 4. Legacy theme.toml-only true: applied (migration read).
new_home legacy
printf 'night_mode = true\n' > "$(CFG)/theme.toml"
run_case legacy
grep -qx "$GAMMA_LINE" "$STUB_LOG" || fail "legacy: exact gamma argv missing"
grep -q "NIGHT_MODE_APPLIED .* source=theme.toml" "$ROOT/session.log" || fail "legacy: applied log"
echo "V217_LEGACY_OK theme.toml-only true applied"

# 5. control false + theme true: control wins, not applied.
new_home precedence
printf 'night_mode = false\n' > "$(CFG)/control.toml"
printf 'night_mode = true\n' > "$(CFG)/theme.toml"
run_case precedence
no_gamma precedence
grep -q "NIGHT_MODE_SKIP night_mode=false in control.toml" "$ROOT/session.log" || fail "precedence: skip log"
echo "V217_PRECEDENCE_OK control.toml false wins over theme.toml true"

# 6. Corrupt config: no gamma call, no crash.
new_home corrupt
printf 'night_mode = [unclosed\n' > "$(CFG)/control.toml"
printf 'night_mode == =\n' > "$(CFG)/theme.toml"
run_case corrupt
no_gamma corrupt
grep -q "NIGHT_MODE_SKIP" "$ROOT/session.log" || fail "corrupt: skip log"
echo "V217_CORRUPT_OK skipped, session started"

# 7. xrandr gamma failure: honest log with status + stderr,
#    no fake success, session still starts.
new_home xfail
printf 'night_mode = true\n' > "$(CFG)/control.toml"
export XRANDR_GAMMA_RC=1
run_case xfail
grep -qx "$GAMMA_LINE" "$STUB_LOG" || fail "xfail: gamma not attempted"
grep -q "NIGHT_MODE_FAIL xrandr --output eDP-1 --gamma 1.0:0.85:0.68 --brightness 0.95 status=exit status: 1 stub xrandr gamma error" "$ROOT/session.log" || fail "xfail: fail log with status+stderr"
grep -q "NIGHT_MODE_APPLIED" "$ROOT/session.log" && fail "xfail: fake success logged"
echo "V217_XFAIL_OK failure logged with status+stderr, session started"

echo "V217_PROOF_OK cases=7"
