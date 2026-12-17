#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v109-proof.sh — v0.0.109 proof: markhor-photos grid
# header title / "N items" label never overlap.
#
# Audit: draw_grid painted the title unbounded via
# heading() and the "N items" label at a fixed
# gx + 170, so a long album name ran straight
# through the label (observed in the v0.0.107 shots)
# and on into the search field. v0.0.109 measures
# both strings: the label keeps its gx + 170 home
# while the title fits before it, shifts right past
# a longer title by the spacing gap, and the title
# ellipsises into the width left after reserving
# the measured label plus gaps before the search
# field.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME with a very long album name (ellipsised), a
# medium-long one (label shifts, no ellipsis) and
# the default All Photos view (label at gx + 170,
# layout identical to before). PHOTOS_HEADER log
# lines carry the measured geometry and are checked
# arithmetically; light + dark captures of the
# very-long album header in
# docs/screenshots/v0.0.109/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.109
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v109-home-$RUN_ID"
export TMPDIR="$PWD/target/v109-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
fail() {
    echo "V109_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/photos.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${PHO_PID:-}"; PHO_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V109_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V109_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Header geometry at 980x620: gx=232 (sidebar 216 +
# 16), search field x=624, gap=spacing_md=12, old
# fixed label x=402. Album rows start y=146, pitch
# 38: row 0 centre 162, row 1 centre 200.
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_header() { # $1 mode-tag $2 expect: ellipsised|shifted|fixed
    python3 - "$TMPDIR/photos.log" "$2" <<'PYEOF' || fail "header geometry ($1 $2)"
import re, sys
lines = [l for l in open(sys.argv[1]) if l.startswith("PHOTOS_HEADER ")]
assert lines, "no PHOTOS_HEADER line"
m = dict(re.findall(r"(\w+)=(-?\d+)", lines[-1]))
tw, tmax = int(m["title_w"]), int(m["title_max"])
ix, iw, sx = int(m["items_x"]), int(m["items_w"]), int(m["search_x"])
gx, gap = 232, 12
shown = min(tw, tmax)
assert ix >= gx + shown + gap - 1, (ix, gx, shown)
assert ix + iw <= sx - gap + 1, (ix, iw, sx)
expect = sys.argv[2]
if expect == "ellipsised":
    assert tw > tmax, (tw, tmax)
    assert ix > gx + 170, ix
elif expect == "shifted":
    assert tw <= tmax, (tw, tmax)
    assert ix > gx + 170, ix
else:
    assert ix == gx + 170, ix
print("GUI_HEADER_OK %s title_w=%d title_max=%d items_x=%d items_w=%d search_x=%d"
      % (expect, tw, tmax, ix, iw, sx))
PYEOF
}

start_photos() { # $1 mode
    python3 - "$HOME" <<'PYEOF2'
import json, os, sys
home = sys.argv[1]
albums = [
    {"name": "Zqxw a very long album name that keeps going well past the header", "photos": []},
    {"name": "Zqxw medium long album", "photos": []},
]
with open(os.path.join(home, ".local/share/markhor/photos.json"), "w") as f:
    json.dump({"albums": albums, "favourites": []}, f)
print("V109_SEED_OK albums=2")
PYEOF2
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,70,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    PHO_PID=$!
    sleep 3
    grep -q "PHOTOS_READY photos=0" "$TMPDIR/photos.log" \
      || fail "photos did not start ($1): $(tail -3 "$TMPDIR/photos.log")"
    PWID=$(xdotool search --class markhor-photos | head -1)
    [ -n "$PWID" ] || PWID=$(xdotool search --name "^Photos$" | head -1)
    [ -n "$PWID" ] || fail "photos window not found ($1)"
    WX=$(xwininfo -id "$PWID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$PWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "HEADER_WINDOW x=$WX y=$WY gx=232 search_x=624 fixed_items_x=402"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    start_photos "$1"
    # All Photos: short title, label at its old home.
    check_header "$1" fixed
    # Very long album: title ellipsised, label clear
    # of both the title and the search field.
    click_rel 100 162 1
    grep -q "^PHOTOS_ALBUM_VIEW index=0 " "$TMPDIR/photos.log" \
      || fail "long album did not select ($1)"
    check_header "$1" ellipsised
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Medium-long album: label shifts past the whole
    # title, nothing ellipsised.
    click_rel 100 200 1
    grep -q "^PHOTOS_ALBUM_VIEW index=1 " "$TMPDIR/photos.log" \
      || fail "medium album did not select ($1)"
    check_header "$1" shifted
    # Back to All Photos: fixed layout restored.
    click_rel 100 60 1
    check_header "$1" fixed
    kill_pid "$PHO_PID"; PHO_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-photos-header.png"
run_mode dark "dark-photos-header.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.109/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V109_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V109_PROOF_OK"
