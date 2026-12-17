#!/bin/sh
# v218-proof.sh — Gtk/CursorThemeSize in XSETTINGS: Settings'
# cursor size (theme.toml cursor_size) was honoured by Markhor's
# own windows and the markhor-theme daemon published
# Gtk/CursorThemeName, but never the size, so GTK apps kept
# their default cursor size. The daemon now publishes
# Gtk/CursorThemeSize from the same token (blob builder moved
# to markhor-theme lib, unit-tested). This proof runs the REAL
# markhor-theme daemon under Xvfb with a temp HOME and reads
# _XSETTINGS_SETTINGS off the _XSETTINGS_S0 selection owner
# exactly as GTK does: (1) cursor_size=40 published with the
# theme name; (2) rewriting theme.toml to 24 republishes live
# with a bumped serial (no daemon restart); (3) hand-edited
# cursor_size=0 publishes the guarded 1, never a non-positive
# size GTK would treat as unset. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
. scripts/proof-common.sh
ROOT="$PWD/target/v218-proof-$RUN_ID"
rm -rf "$ROOT"; mkdir -p "$ROOT/home/.config/markhor" "$ROOT/run"
export XDG_RUNTIME_DIR="$ROOT/run"; chmod 700 "$XDG_RUNTIME_DIR"
unset XDG_CONFIG_HOME
export HOME="$ROOT/home"
fail(){ echo "V218_FAIL: $1"; tail -20 "$ROOT/theme.log" 2>/dev/null||true; exit 1; }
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

write_theme(){ # cursor_size
  printf 'mode = "dark"\ncursor_theme = "WhiteSur"\ncursor_size = %s\n' "$1" \
    > "$HOME/.config/markhor/theme.toml"
}
wait_size(){ # want_size want_serial_min
  i=0
  while [ $i -lt 40 ]; do
    OUT=$(python3 "$ROOT/read_xsettings.py" 2>/dev/null || true)
    SIZE=$(echo "$OUT" | sed -n 's/^Gtk\/CursorThemeSize=//p')
    SER=$(echo "$OUT" | sed -n 's/^serial=//p')
    [ "$SIZE" = "$1" ] && [ -n "$SER" ] && [ "$SER" -ge "$2" ] && return 0
    sleep 0.5; i=$((i+1))
  done
  echo "$OUT"
  return 1
}

# Case 1: saved size 40 is published, with the theme name.
write_theme 40
"$PWD/target/debug/markhor-theme" >"$ROOT/theme.log" 2>&1 & THEME_PID=$!; PIDS="$PIDS $THEME_PID"
wait_size 40 1 || fail "case1: Gtk/CursorThemeSize=40 not published"
echo "$OUT" | grep -qx 'Gtk/CursorThemeName=WhiteSur' || fail "case1: cursor theme name missing"
SER1=$(echo "$OUT" | sed -n 's/^serial=//p')
echo "V218_CASE1_OK size=40 serial=$SER1"

# Case 2: live republish on theme.toml change, serial bumps,
# same daemon process.
sleep 1  # mtime granularity
write_theme 24
wait_size 24 $((SER1 + 1)) || fail "case2: live republish to 24 / serial bump failed"
kill -0 "$THEME_PID" 2>/dev/null || fail "case2: daemon died"
echo "V218_CASE2_OK size=24 serial=$(echo "$OUT" | sed -n 's/^serial=//p')"

# Case 3: hand-edited 0 publishes guarded 1.
sleep 1
write_theme 0
wait_size 1 $((SER1 + 2)) || fail "case3: cursor_size=0 not guarded to 1"
echo "V218_CASE3_OK size=1 (guarded from 0)"

echo "V218_PROOF_OK cases=3"
