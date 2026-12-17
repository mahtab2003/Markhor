#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v117-proof.sh — v0.0.117 proof: Podcasts library
# status line never runs past the window edge.
#
# Audit: draw_body painted the library status line
# unbounded via draw_text at (sw + 28, h - 84); the
# fetch-error line carries the feed URL ("fetch
# failed for <url>"), so a long URL ran past the
# edge. v0.0.117 measures the line and ellipsises it
# via draw_text_box into the width left after the
# spacing_lg right margin (max_w=626 at the default
# 920-wide window, x=278, ending 16 before the
# edge); a short status paints unchanged, ink at
# the same top-left origin.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with one subscription whose feed URL is a
# nonexistent file:// path (curl fails locally, no
# network): a 106-char URL (123-char status line,
# ellipsised) and a short URL (35-char line,
# unchanged), light + dark; geometry checked
# arithmetically from the PODCASTS_LIB_STATUS log,
# captures docs/screenshots/v0.0.117/. PID-scoped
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
OUT=docs/screenshots/v0.0.117
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v117-home-$RUN_ID"
export TMPDIR="$PWD/target/v117-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V117_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/podcasts.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${POD_PID:-}"; POD_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V117_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V117_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

seed_store() { # $1 url-kind (long|short)
    python3 - "$1" <<'PYEOF' || fail "seed store ($1)"
import json, os, sys
if sys.argv[1] == "long":
    url = ("file:///tmp/extraordinarily-long-podcast-feed-"
           "directory-name-that-keeps-going-and-going-and-going/feed.xml")
    assert len(url) == 106, len(url)
else:
    url = "file:///tmp/no.xml"
path = os.path.join(os.environ["HOME"],
                    ".local/share/markhor/podcasts.json")
os.makedirs(os.path.dirname(path), exist_ok=True)
with open(path, "w") as f:
    json.dump({"feeds": [{"title": "Fixture Cast", "url": url}],
               "progress": {}, "speed": 1.0, "volume": 80,
               "downloads": {}, "played": []}, f)
print("V117_SEED_OK kind=%s url_chars=%d" % (sys.argv[1], len(url)))
PYEOF
}

check_status() { # $1 mode-tag, $2 term-kind
    python3 - "$TMPDIR/podcasts.log" "$2" <<'PYEOF' || fail "status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("PODCASTS_LIB_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no PODCASTS_LIB_STATUS line"
m = rows[-1]
assert m["x"] == 278 and m["w"] == 920, m
# Box ends a spacing_lg (16) margin before the edge.
assert m["x"] + m["max_w"] <= m["w"] - 16 + 1, m
if sys.argv[2] == "long":
    # Fetch-error line with the 106-char URL,
    # ellipsised into the box.
    assert m["chars"] == 123, m
    assert m["line_w"] > m["max_w"], m
else:
    # Short fetch-error line fits, unchanged.
    assert m["chars"] == 35, m
    assert m["line_w"] <= m["max_w"], m
print("GUI_PODCASTS_LIB_STATUS_OK kind=%s line_w=%d max_w=%d x=278 w=920"
      % (sys.argv[2], m["line_w"], m["max_w"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 term-kind
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    seed_store "$3"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/podcasts.log"
    MARKHOR_PODCASTS_GEOMETRY=110,60,920,600 markhor-podcasts >"$TMPDIR/podcasts.log" 2>&1 &
    POD_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "PODCASTS_READY" "$TMPDIR/podcasts.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "PODCASTS_READY feeds=1" "$TMPDIR/podcasts.log" \
      || fail "podcasts did not start with fixture ($1)"
    PWID=$(xdotool search --class Markhor-podcasts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --class markhor-podcasts | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name Podcasts | head -1)
    [ -n "$PWID" ] || fail "podcasts window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "PODCASTS_WINDOW x=$WX y=$WY kind=$3"
    i=0
    while [ $i -lt 30 ]; do
        grep -q "PODCASTS_LIB_STATUS" "$TMPDIR/podcasts.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "PODCASTS_LIB_STATUS" "$TMPDIR/podcasts.log" \
      || fail "status line did not paint ($1 $3)"
    sleep 1
    check_status "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$POD_PID"; POD_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-podcasts-lib-status.png" long
run_mode light "-" short
run_mode dark "dark-podcasts-lib-status.png" long
run_mode dark "-" short

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.117/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V117_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V117_PROOF_OK"
