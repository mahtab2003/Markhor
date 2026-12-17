#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v135-proof.sh — v0.0.135 proof: Up Next widget
# lines never run past the card.
#
# Audit: the card was a fixed 84 px with the
# header and the when line painted unbounded
# (draw_text at 20,14 and 20,60 in the 248-wide
# card; only the title ellipsised, into 208 at
# 20,36), and the empty-state line unbounded at
# 20,38. At larger customised text sizes the
# when ink ran past the comp-on card bottom (at
# font_size 17 the title ink spans y 40..63 and
# the when ink 64..82, past the card bottom at
# 78, with the header ink ending at 34 just above
# the title ink; even at the default text size
# the when ink ends at 75, only 3 px above the
# card bottom), and a long date/time string ran
# past
# the card edge. v0.0.135 ellipsises header,
# title, when and empty-state lines into max_w
# (never wider than the old 208 title box, never
# closer than the spacing_lg right margin to the
# card edge), derives the title y from the
# measured header ink bottom plus the spacing_sm
# gap and the when y from the title ink bottom
# plus the gap, and grows the card so the when
# ink keeps its spacing_md bottom margin
# (default ink positions unchanged, card_h 87;
# font_size 17 title_y 38, when_y 69, card_h
# 103).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Up Next widget and a seeded
# calendar.json holding one long-titled event on
# a far date (the longest when form the widget
# generates, "2027-12-31 09:00"); geometry
# checked arithmetically from markhor-widgets'
# UPNEXT_WIDGET log at the default text size and
# at font_size 17; light + dark captures at
# font_size 17 in docs/screenshots/v0.0.135/.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.135
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v135-home-$RUN_ID"
export TMPDIR="$PWD/target/v135-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["upnext"]\n' > "$HOME/.config/markhor/widgets.toml"
# Long event title + far date (longest when form).
cat > "$HOME/.local/share/markhor/calendar.json" <<'EOF'
{"events": [{"id": "v135", "title": "Quarterly planning review with the whole product and engineering team", "date": "2027-12-31", "start": "09:00", "end": "10:00"}]}
EOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V135_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V135_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V135_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_upnext() { # $1 mode-tag, $2 default|large, $3 font_size_x10
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "upnext geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "UPNEXT_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("UPNEXT_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])]
assert rows, "no UPNEXT_WIDGET line at font_size_x10=" + sys.argv[3]
m = rows[-1]
# Every line ellipsises into max_w: never wider
# than the old 208 title box from x=20 (ending at
# 228, inside the 242 comp-on card edge); the
# long title overflows it and ellipsises, the
# longest when form fits it.
assert m["max_w"] == 208 and 20 + m["max_w"] == 228 <= 242, m
assert m["title_w"] > m["max_w"], m
assert m["when_w"] <= m["max_w"], m
# No overlap: title ink starts spacing_sm below
# the header ink bottom, when ink spacing_sm
# below the title ink bottom.
assert m["title_ink_top"] >= m["header_ink_bottom"] + 8, m
assert m["when_ink_top"] >= m["title_ink_bottom"] + 8, m
# When ink keeps its spacing_md bottom margin
# (comp-on card bottom is card_h - 6, so the ink
# ends 6 px above it; was 3 px above / past the
# old card bottom at 78).
assert m["when_ink_bottom"] == m["card_h"] - 12, m
assert m["when_ink_bottom"] <= m["card_h"] - 6 - 6, m
if sys.argv[2] == "default":
    assert m["title_y"] == 36 and m["when_y"] == 60, m
    assert m["card_h"] == 87, m
    assert m["title_w"] == 510 and m["when_w"] == 123, m
else:
    assert m["title_y"] == 38 and m["when_y"] == 69, m
    assert m["card_h"] == 103, m
    assert m["title_w"] == 785 and m["when_w"] == 190, m
print("GUI_UPNEXT_OK %s title_w=%d when_w=%d max_w=%d title_y=%d when_y=%d card_h=%d header_ink_bottom=%d title_ink=%d..%d when_ink=%d..%d"
      % (sys.argv[2], m["title_w"], m["when_w"], m["max_w"],
         m["title_y"], m["when_y"], m["card_h"],
         m["header_ink_bottom"], m["title_ink_top"],
         m["title_ink_bottom"], m["when_ink_top"],
         m["when_ink_bottom"]))
PYEOF
}

upnext_rows() { # $1 font_size_x10
    grep "UPNEXT_WIDGET " "$TMPDIR/session.log" 2>/dev/null | grep -c "font_size_x10=$1" || true
}

wait_upnext() { # $1 font_size_x10, $2 fail-tag, $3 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(upnext_rows "$1")" -gt "$3" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: old ink positions, bounded
    # lines, grown card.
    wait_upnext 110 "upnext geometry not logged ($1 default)" 0
    check_upnext "$1" default 110
    # Larger customised text size: derived title /
    # when y, grown card.
    before=$(upnext_rows 170)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_upnext 170 "upnext geometry not logged ($1 large)" "$before"
    sleep 1
    check_upnext "$1" large 170
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    stop_session
}

run_mode light "light-upnext-widget.png"
run_mode dark "dark-upnext-widget.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.135/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V135_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V135_PROOF_OK"
