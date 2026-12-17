#!/bin/sh
# v220-proof.sh — Gtk/DoubleClickTime + Gtk/EnableAnimations in
# XSETTINGS: Settings' double-click interval (metrics
# double_click_ms) and Reduce Motion (metrics reduce_motion)
# were honoured by the Markhor shell only; the markhor-theme daemon never
# published them, so GTK apps kept their own defaults (400 ms
# double-click, animations on). The daemon now publishes both
# from the same metrics tokens (blob builder in markhor-theme lib,
# unit-tested). This proof runs the REAL markhor-theme daemon under
# Xvfb with a temp HOME and reads _XSETTINGS_SETTINGS off the
# _XSETTINGS_S0 selection owner exactly as GTK does:
# (1) double_click_ms=600 + reduce_motion=true publish 600 / 0;
# (2) rewriting metrics.toml to 250 / false republishes live
# with a bumped serial (no daemon restart);
# (3) hand-edited double_click_ms=0 publishes the guarded 1,
# never a non-positive interval;
# (4) removing metrics.toml republishes the defaults 350 / 1.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v220-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/home/.config/markhor" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME
export HOME="$ROOT/home"
fail(){ echo "V220_FAIL: $1"; tail -20 "$ROOT/theme.log" 2>/dev/null||true; exit 1; }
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

write_metrics(){ # double_click_ms reduce_motion
  printf 'double_click_ms = %s\nreduce_motion = %s\n' "$1" "$2" \
    > "$HOME/.config/markhor/metrics.toml"
}
wait_pair(){ # want_double_click want_animations want_serial_min
  i=0
  while [ $i -lt 40 ]; do
    OUT=$(python3 "$ROOT/read_xsettings.py" 2>/dev/null || true)
    DC=$(echo "$OUT" | sed -n 's/^Gtk\/DoubleClickTime=//p')
    AN=$(echo "$OUT" | sed -n 's/^Gtk\/EnableAnimations=//p')
    SER=$(echo "$OUT" | sed -n 's/^serial=//p')
    [ "$DC" = "$1" ] && [ "$AN" = "$2" ] && [ -n "$SER" ] && [ "$SER" -ge "$3" ] && return 0
    sleep 0.5; i=$((i+1))
  done
  echo "$OUT"
  return 1
}

# Case 1: saved 600 ms + Reduce Motion on publish 600 / 0.
write_metrics 600 true
"$PWD/target/debug/markhor-theme" >"$ROOT/theme.log" 2>&1 & THEME_PID=$!; PIDS="$PIDS $THEME_PID"
wait_pair 600 0 1 || fail "case1: Gtk/DoubleClickTime=600 / Gtk/EnableAnimations=0 not published"
echo "$OUT" | grep -qx 'count=9' || fail "case1: expected 9 published settings"
SER1=$(echo "$OUT" | sed -n 's/^serial=//p')
echo "V220_CASE1_OK double_click=600 animations=0 serial=$SER1"

# Case 2: live republish on metrics.toml change, serial bumps,
# same daemon process.
sleep 1  # mtime granularity
write_metrics 250 false
wait_pair 250 1 $((SER1 + 1)) || fail "case2: live republish to 250 / 1 / serial bump failed"
kill -0 "$THEME_PID" 2>/dev/null || fail "case2: daemon died"
echo "V220_CASE2_OK double_click=250 animations=1 serial=$(echo "$OUT" | sed -n 's/^serial=//p')"

# Case 3: hand-edited 0 publishes guarded 1.
sleep 1
write_metrics 0 false
wait_pair 1 1 $((SER1 + 2)) || fail "case3: double_click_ms=0 not guarded to 1"
echo "V220_CASE3_OK double_click=1 (guarded from 0)"

# Case 4: metrics.toml removed republishes defaults 350 / 1.
sleep 1
rm "$HOME/.config/markhor/metrics.toml"
wait_pair 350 1 $((SER1 + 3)) || fail "case4: defaults 350 / 1 not republished after removal"
echo "V220_CASE4_OK double_click=350 animations=1 (defaults)"

echo "V220_PROOF_OK cases=4"
