#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v096-proof.sh — v0.0.96 proof: markhor-store --search CLI
# uncapped, name-or-description (GUI match rule).
#
# Audit: the CLI filtered name-only and .take(10), then
# reported the capped count as matches= — every hit past
# the 10th was unreachable from the CLI and the count
# lied, while the GUI search is uncapped name-or-desc.
# v0.0.96 factors search_catalogue() (name OR short
# description, case-insensitive, catalogue order, no
# cap) and the CLI prints every hit.
#
# Deterministic gate: (1) CLI against the REAL apt
# catalogue for "firefox": an independent python parse
# of apt-cache dumpavail computes the expected hit list;
# the CLI output must contain every expected package in
# order (first, 11th, last), exactly as many package
# lines as expected, matches= equal to that count, and
# the count must exceed the old cap of 10. A nonsense
# query returns matches=0. (2) GUI under Xvfb light +
# dark: type "firefox" in the Store search field; the
# GUI count must equal the CLI matches= (same rule),
# screenshots docs/screenshots/v0.0.96/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.96
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v096-home-$RUN_ID"
export TMPDIR="$PWD/target/v096-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V096_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/store.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${ST_PID:-}"; ST_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V096_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V096_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# --- (1) CLI vs independent catalogue parse. ---
markhor-store --search firefox > "$TMPDIR/cli-firefox.txt" \
  || fail "markhor-store --search firefox exited nonzero"
markhor-store --search zzzqq-no-such-package > "$TMPDIR/cli-none.txt" \
  || fail "markhor-store --search nonsense exited nonzero"
grep -q "^STORE_SEARCH_OK matches=0$" "$TMPDIR/cli-none.txt" \
  || fail "nonsense query not matches=0"
python3 - "$TMPDIR/cli-firefox.txt" <<'PYEOF' || fail "CLI output != independent catalogue parse"
import subprocess, sys
out = subprocess.check_output(["apt-cache", "dumpavail"],
                              text=True, errors="replace")
pkgs, cur = [], {}
for line in out.splitlines():
    if not line:
        if cur.get("Package"):
            pkgs.append(cur)
        cur = {}
        continue
    if line.startswith(" "):
        continue
    if ":" in line:
        k, v = line.split(":", 1)
        cur[k] = v.strip()
if cur.get("Package"):
    pkgs.append(cur)
# load_catalogue dedupes by name (first wins) and sorts
# by name; mirror that before filtering.
seen, deduped = set(), []
for p in pkgs:
    if p["Package"] not in seen:
        seen.add(p["Package"])
        deduped.append(p)
deduped.sort(key=lambda p: p["Package"])
expected = [p["Package"] for p in deduped
            if "firefox" in p["Package"].lower()
            or "firefox" in p.get("Description", "").lower()]
assert len(expected) > 10, f"proof query must exceed old cap: {len(expected)}"
lines = open(sys.argv[1]).read().splitlines()
assert lines[-1] == f"STORE_SEARCH_OK matches={len(expected)}", lines[-1]
got = [l.split(" ")[0] for l in lines[:-1]]
assert got == expected, (len(got), len(expected),
                         got[:3], expected[:3], got[-1:], expected[-1:])
print(f"CLI_STORE_SEARCH_OK matches={len(expected)} "
      f"first={expected[0]} eleventh={expected[10]} last={expected[-1]}")
PYEOF
CLI_MATCHES=$(sed -n 's/^STORE_SEARCH_OK matches=\([0-9]*\)$/\1/p' "$TMPDIR/cli-firefox.txt")
[ -n "$CLI_MATCHES" ] && [ "$CLI_MATCHES" -gt 10 ] \
  || fail "CLI matches not past old cap ($CLI_MATCHES)"

# --- (2) GUI light + dark: same count, screenshots. ---
Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

run_mode() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # apt-cache dumpavail can transiently return nothing
    # under load (observed: STORE_READY packages=0 on the
    # dark run); relaunch up to 3 times for a real load.
    attempt=0
    while :; do
        attempt=$((attempt + 1))
        : > "$TMPDIR/store.log"
        MARKHOR_STORE_GEOMETRY=110,70,980,620 markhor-store >"$TMPDIR/store.log" 2>&1 &
        ST_PID=$!
        i=0
        while [ $i -lt 60 ]; do
            grep -q "STORE_READY" "$TMPDIR/store.log" && break
            sleep 1; i=$((i + 1))
        done
        grep -q "STORE_READY" "$TMPDIR/store.log" \
          || fail "store catalogue did not load ($1)"
        grep -q "STORE_READY packages=0 " "$TMPDIR/store.log" || break
        [ "$attempt" -lt 3 ] || fail "store catalogue empty after 3 launches ($1)"
        echo "STORE_EMPTY_CATALOGUE retry=$attempt mode=$1"
        kill_pid "$ST_PID"; ST_PID=""; sleep 2
    done
    SWID=$(xdotool search --class markhor-store | head -1)
    [ -n "$SWID" ] || SWID=$(xdotool search --name "Markhor Store" | head -1)
    [ -n "$SWID" ] || fail "store window not found ($1)"
    WX=$(xwininfo -id "$SWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$SWID" | awk '/Absolute upper-left Y/ {print $4}')
    sleep 1
    # Search field: toolbar y=14 h=28, starts right of the
    # category sidebar; (340,28) is inside it at 980 wide.
    xdotool mousemove $((WX + 340)) $((WY + 28)) click 1; sleep 1
    xdotool type --delay 40 "firefox"; sleep 1
    grep -q "^STORE_SEARCH query=firefox count=$CLI_MATCHES$" "$TMPDIR/store.log" \
      || fail "GUI count != CLI matches=$CLI_MATCHES ($1): $(grep '^STORE_SEARCH ' "$TMPDIR/store.log" | tail -1)"
    echo "GUI_STORE_SEARCH_OK mode=$1 count=$CLI_MATCHES"
    sh scripts/ov-capture.sh "$OUT/$1-store-search-firefox.png" \
      || fail "capture store search ($1)"
    kill_pid "$ST_PID"; ST_PID=""; sleep 0.5
    stop_session
}
run_mode light
run_mode dark

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.96/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V096_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V096_PROOF_OK"
