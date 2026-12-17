#!/bin/sh
# v216-proof.sh — session-side keyboard/language apply at login
# (v0.0.214 honest limit): persisted keyboard.toml layout/variant
# -> markhor-session runs setxkbmap with those args before components;
# persisted language.toml locale -> spawned child sees LANG (and
# derived LANGUAGE); missing/corrupt/invalid config -> inherited
# defaults, no setxkbmap call, no crash; setxkbmap failure logged
# honestly, session still starts. setxkbmap/xset/xrandr are PATH
# stubs recording argv — the host layout is never touched.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v216-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/stubbin" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME LC_ALL
fail(){ echo "V216_FAIL: $1"; tail -30 "$ROOT/session.log" 2>/dev/null||true; exit 1; }
PIDS=""
cleanup(){ for p in $PIDS; do kill "$p" 2>/dev/null||true; done; sleep 1; for p in $PIDS; do kill -9 "$p" 2>/dev/null||true; done; rm -rf "$LOCKDIR" "$ROOT" 2>/dev/null||true; }
trap cleanup EXIT

# Stubs: record argv, never touch the real X server layout.
cat > "$ROOT/stubbin/setxkbmap" <<'EOF'
#!/bin/sh
echo "setxkbmap $*" >> "$STUB_LOG"
if [ "${SETXKBMAP_RC:-0}" != 0 ]; then echo "stub setxkbmap error" >&2; exit "$SETXKBMAP_RC"; fi
exit 0
EOF
for tool in xset xrandr; do
  printf '#!/bin/sh\necho "%s $*" >> "$STUB_LOG"\nexit 0\n' "$tool" > "$ROOT/stubbin/$tool"
done
# Probe component: dumps the env it was spawned with, then idles.
cat > "$ROOT/stubbin/markhor-probe216" <<'EOF'
#!/bin/sh
{ echo "LANG=${LANG-unset}"; echo "LANGUAGE=${LANGUAGE-unset}"; } > "$PROBE_OUT"
while :; do sleep 5; done
EOF
chmod +x "$ROOT/stubbin/"*
export PATH="$ROOT/stubbin:$PWD/target/debug:$PATH"
export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$ROOT/xvfb.log" 2>&1 & PIDS="$PIDS $!"; sleep 1

run_case(){ # name; config files already written under $HOME
  export STUB_LOG="$ROOT/stub.log" PROBE_OUT="$ROOT/probe.env"
  : > "$STUB_LOG"; rm -f "$PROBE_OUT"; : > "$ROOT/session.log"
  LANG=en_US.UTF-8 LANGUAGE=en markhor-session >"$ROOT/session.log" 2>&1 & SES_PID=$!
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
  printf 'components = ["markhor-probe216"]\nalarm_check_secs = 0\n' \
    > "$HOME/.config/markhor/session.toml"
}
CFG() { echo "$HOME/.config/markhor"; }

# 1. Saved layout+variant and locale are applied at login.
new_home saved
printf 'layout = "de"\nvariant = "nodeadkeys"\n' > "$(CFG)/keyboard.toml"
printf 'locale = "ur_PK.utf8"\nlang = "ur_PK.utf8"\n' > "$(CFG)/language.toml"
SETXKBMAP_RC=0 run_case saved
grep -qx "setxkbmap de nodeadkeys" "$STUB_LOG" || fail "saved: setxkbmap args: $(cat "$STUB_LOG")"
grep -qx "LANG=ur_PK.utf8" "$PROBE_OUT" || fail "saved: child LANG: $(cat "$PROBE_OUT")"
grep -qx "LANGUAGE=ur_PK:ur" "$PROBE_OUT" || fail "saved: child LANGUAGE: $(cat "$PROBE_OUT")"
grep -q "KEYBOARD_LAYOUT_APPLIED setxkbmap de nodeadkeys" "$ROOT/session.log" || fail "saved: applied log"
grep -q "LANGUAGE_APPLIED LANG=ur_PK.utf8 LANGUAGE=ur_PK:ur" "$ROOT/session.log" || fail "saved: language log"
echo "V216_SAVED_OK setxkbmap='de nodeadkeys' child_LANG=ur_PK.utf8 child_LANGUAGE=ur_PK:ur"

# 2. Missing config: inherited defaults, no setxkbmap call.
new_home missing
SETXKBMAP_RC=0 run_case missing
grep -q "^setxkbmap" "$STUB_LOG" && fail "missing: setxkbmap must not run"
grep -qx "LANG=en_US.UTF-8" "$PROBE_OUT" || fail "missing: child LANG changed"
grep -qx "LANGUAGE=en" "$PROBE_OUT" || fail "missing: child LANGUAGE changed"
grep -q "KEYBOARD_LAYOUT_SKIP" "$ROOT/session.log" || fail "missing: skip log"
grep -q "LANGUAGE_APPLY_SKIP" "$ROOT/session.log" || fail "missing: language skip log"
echo "V216_MISSING_OK inherited LANG kept, setxkbmap not run"

# 3. Corrupt TOML: defaults, no crash, no setxkbmap call.
new_home corrupt
printf 'layout = [unclosed\n' > "$(CFG)/keyboard.toml"
printf 'locale == =\n' > "$(CFG)/language.toml"
SETXKBMAP_RC=0 run_case corrupt
grep -q "^setxkbmap" "$STUB_LOG" && fail "corrupt: setxkbmap must not run"
grep -qx "LANG=en_US.UTF-8" "$PROBE_OUT" || fail "corrupt: child LANG changed"
echo "V216_CORRUPT_OK defaults kept, session started"

# 4. Invalid saved values: rejected + logged, never applied.
new_home invalid
printf 'layout = "-option"\nvariant = ""\n' > "$(CFG)/keyboard.toml"
printf 'locale = "en US; rm"\n' > "$(CFG)/language.toml"
SETXKBMAP_RC=0 run_case invalid
grep -q "^setxkbmap" "$STUB_LOG" && fail "invalid: setxkbmap must not run"
grep -qx "LANG=en_US.UTF-8" "$PROBE_OUT" || fail "invalid: child LANG changed"
grep -q "KEYBOARD_LAYOUT_FAIL" "$ROOT/session.log" || fail "invalid: keyboard fail log"
grep -q "LANGUAGE_APPLY_FAIL" "$ROOT/session.log" || fail "invalid: language fail log"
echo "V216_INVALID_OK rejected and logged, defaults kept"

# 5. setxkbmap failure: honest log, no fake success, session up.
new_home kbfail
printf 'layout = "de"\nvariant = ""\n' > "$(CFG)/keyboard.toml"
SETXKBMAP_RC=1 run_case kbfail
grep -qx "setxkbmap de" "$STUB_LOG" || fail "kbfail: setxkbmap not attempted"
grep -q "KEYBOARD_LAYOUT_FAIL setxkbmap de" "$ROOT/session.log" || fail "kbfail: fail log"
grep -q "stub setxkbmap error" "$ROOT/session.log" || fail "kbfail: backend error not logged"
grep -q "KEYBOARD_LAYOUT_APPLIED" "$ROOT/session.log" && fail "kbfail: fake success logged"
echo "V216_KBFAIL_OK failure logged with backend error, session started"

echo "V216_PROOF_OK cases=5"
