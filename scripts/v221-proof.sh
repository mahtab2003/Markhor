#!/bin/sh
# v221-proof.sh — Gtk/OverlayScrolling +
# Gtk/PrimaryButtonWarpsSlider in XSETTINGS: Settings'
# Scroll bars (metrics scrollbar_visibility) and Click in
# scroll bar (metrics scrollbar_click) were honoured by the
# Markhor shell only; the markhor-theme daemon never published them,
# so GTK apps kept their own overlay-scrollbar and
# trough-click defaults. The daemon now publishes both from
# the same metrics tokens (blob builder in markhor-theme lib,
# unit-tested). This proof runs the REAL markhor-theme daemon
# under Xvfb with a temp HOME and reads
# _XSETTINGS_SETTINGS off the _XSETTINGS_S0 selection owner
# exactly as GTK does:
# (1) always + page publish overlay=0 / warp=0, count=11;
# (2) rewriting metrics.toml to when-scrolling + position
# republishes live 1 / 1 with a bumped serial (no restart);
# (3) hand-edited bogus values publish the shell fallbacks
# 0 / 0;
# (4) removing metrics.toml republishes the defaults
# automatic + page = 1 / 0.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v221-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/home/.config/markhor" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME
export HOME="$ROOT/home"
fail(){ echo "V221_FAIL: $1"; tail -20 "$ROOT/theme.log" 2>/dev/null||true; exit 1; }
PIDS=""
cleanup(){ for p in $PIDS; do kill "$p" 2>/dev/null||true; done; sleep 1; for p in $PIDS; do kill -9 "$p" 2>/dev/null||true; done; rm -rf "$LOCKDIR" "$ROOT" 2>/dev/null||true; }
trap cleanup EXIT

export DISPLAY="$DISP"
Xvfb "$DISPLAY" -screen 0 1280x720x24 >"$ROOT/xvfb.log" 2>&1 & PIDS="$PIDS $!"; sleep 1

# Reader: selection owner -> _XSETTINGS_SETTINGS -> parsed
# name=value lines + serial, via libX11 (no xprop dependency).
cat > "$ROOT/read_xsettings.py" <<'PY'
import ctypes, struct, sys
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
dpy = X.XOpenDisplay(None)
assert dpy, "no display"
def atom(name):
    return X.XInternAtom(ctypes.c_void_p(dpy), name.encode(), 0)
owner = X.XGetSelectionOwner(ctypes.c_void_p(dpy), atom("_XSETTINGS_S0"))
assert owner, "no _XSETTINGS_S0 owner"
actual, fmt = ctypes.c_ulong(), ctypes.c_int()
nitems, after = ctypes.c_ulong(), ctypes.c_ulong()
prop = ctypes.POINTER(ctypes.c_ubyte)()
rc = X.XGetWindowProperty(ctypes.c_void_p(dpy), ctypes.c_ulong(owner),
    atom("_XSETTINGS_SETTINGS"), 0, 1 << 20, 0, 0,
    ctypes.byref(actual), ctypes.byref(fmt), ctypes.byref(nitems),
    ctypes.byref(after), ctypes.byref(prop))
assert rc == 0 and nitems.value > 12, f"property rc={rc} n={nitems.value}"
blob = bytes(bytearray(prop[:nitems.value]))
assert blob[0] == 0, "not LSB"
serial, count = struct.unpack_from("<II", blob, 4)
print(f"serial={serial}")
print(f"count={count}")
i = 12
pad = lambda n: (4 - n % 4) % 4
for _ in range(count):
    kind = blob[i]
    nlen = struct.unpack_from("<H", blob, i + 2)[0]
    name = blob[i + 4:i + 4 + nlen].decode()
    i += 4 + nlen + pad(nlen) + 4
    if kind == 1:
        vlen = struct.unpack_from("<I", blob, i)[0]
        val = blob[i + 4:i + 4 + vlen].decode()
        i += 4 + vlen + pad(vlen)
    else:
        val = str(struct.unpack_from("<i", blob, i)[0])
        i += 4
    print(f"{name}={val}")
assert i == len(blob), "trailing bytes"
PY

write_metrics(){ # scrollbar_visibility scrollbar_click
  printf 'scrollbar_visibility = "%s"\nscrollbar_click = "%s"\n' "$1" "$2" \
    > "$HOME/.config/markhor/metrics.toml"
}
wait_pair(){ # want_overlay want_warp want_serial_min
  i=0
  while [ $i -lt 40 ]; do
    OUT=$(python3 "$ROOT/read_xsettings.py" 2>/dev/null || true)
    DC=$(echo "$OUT" | sed -n 's/^Gtk\/OverlayScrolling=//p')
    AN=$(echo "$OUT" | sed -n 's/^Gtk\/PrimaryButtonWarpsSlider=//p')
    SER=$(echo "$OUT" | sed -n 's/^serial=//p')
    [ "$DC" = "$1" ] && [ "$AN" = "$2" ] && [ -n "$SER" ] && [ "$SER" -ge "$3" ] && return 0
    sleep 0.5; i=$((i+1))
  done
  echo "$OUT"
  return 1
}

# Case 1: saved always + page publish overlay=0 / warp=0.
write_metrics always page
"$PWD/target/debug/markhor-theme" >"$ROOT/theme.log" 2>&1 & THEME_PID=$!; PIDS="$PIDS $THEME_PID"
wait_pair 0 0 1 || fail "case1: Gtk/OverlayScrolling=0 / Gtk/PrimaryButtonWarpsSlider=0 not published"
echo "$OUT" | grep -qx 'count=11' || fail "case1: expected 11 published settings"
SER1=$(echo "$OUT" | sed -n 's/^serial=//p')
echo "V221_CASE1_OK overlay=0 warp=0 serial=$SER1"

# Case 2: live republish on metrics.toml change, serial bumps,
# same daemon process.
sleep 1  # mtime granularity
write_metrics when-scrolling position
wait_pair 1 1 $((SER1 + 1)) || fail "case2: live republish to 1 / 1 / serial bump failed"
kill -0 "$THEME_PID" 2>/dev/null || fail "case2: daemon died"
echo "V221_CASE2_OK overlay=1 warp=1 serial=$(echo "$OUT" | sed -n 's/^serial=//p')"

# Case 3: hand-edited bogus values publish shell fallbacks 0 / 0.
sleep 1
write_metrics bogus bogus
wait_pair 0 0 $((SER1 + 2)) || fail "case3: bogus values not fallen back to 0 / 0"
echo "V221_CASE3_OK overlay=0 warp=0 (bogus fallback)"

# Case 4: metrics.toml removed republishes defaults
# automatic + page = 1 / 0.
sleep 1
rm "$HOME/.config/markhor/metrics.toml"
wait_pair 1 0 $((SER1 + 3)) || fail "case4: defaults 1 / 0 not republished after removal"
echo "V221_CASE4_OK overlay=1 warp=0 (defaults)"

echo "V221_PROOF_OK cases=4"
