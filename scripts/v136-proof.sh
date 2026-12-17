#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v136-proof.sh — v0.0.136 proof: Reminders widget
# lines never overlap or run past the card.
#
# Audit: the header and empty-state lines were
# painted unbounded (draw_text at 20,14 and 20,40
# in the 248-wide card), the rows stepped a fixed
# 22 px and the card was 68 + n*20. At larger
# customised text sizes the row ink (23 px tall at
# font_size 17, ink 4..27 relative to the row
# origin) overlapped the next row's ink by 1 px,
# the empty-state ink (44..67 at font_size 17)
# ran past the empty card's comp-on bottom at 62
# (even at the default text size it ends at 59,
# only 3 px above the bottom), and a long header
# ran under the count badge at x=196. v0.0.136
# ellipsises the header into 168 before the count
# column, the empty-state line into 212 after the
# spacing_lg right margin and row labels into
# their old 182 box, derives the content y from
# the measured header ink bottom plus the
# spacing_sm gap and the row step from the row
# ink height plus the spacing_xs gap, and grows
# the card so the last line's ink keeps its
# spacing_md bottom margin (default ink positions
# and row card unchanged, empty card_h 71;
# font_size 17 row_step 27, 4-row card_h 160,
# empty card_h 79).
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: real session with
# only the Reminders widget — first with no
# reminders data (empty state), then with four
# seeded reminders due today (one long title); geometry checked arithmetically from
# markhor-widgets' REMINDERS_WIDGET log at the default
# text size and at font_size 17 in both states;
# light + dark captures at font_size 17 with rows
# in docs/screenshots/v0.0.136/. PID-scoped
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
OUT=docs/screenshots/v0.0.136
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v136-home-$RUN_ID"
export TMPDIR="$PWD/target/v136-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'widgets = ["reminders"]\n' > "$HOME/.config/markhor/widgets.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V136_FAIL: $1"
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
    if [ -z "${V136_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V136_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_reminders() { # $1 mode-tag, $2 default|large, $3 font_size_x10, $4 rows
    python3 - "$TMPDIR/session.log" "$2" "$3" "$4" <<'PYEOF' || fail "reminders geometry ($1 $2 rows=$4)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "REMINDERS_WIDGET " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("REMINDERS_WIDGET ", 1)[1])))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("rows") == int(sys.argv[4])]
assert rows, "no REMINDERS_WIDGET line at font_size_x10=%s rows=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]
# Every line ellipsises into its bound: header
# before the count column (20+168=188, spacing_sm
# clear of x=196), empty-state after the
# spacing_lg right margin (20+212=232, inside the
# 242 comp-on card edge), row labels in their old
# 182 box (44+182=226).
assert m["header_max_w"] == 168 and 20 + m["header_max_w"] == 188 <= 196 - 8, m
assert m["empty_max_w"] == 212 and 20 + m["empty_max_w"] == 232 <= 242, m
assert m["row_max_w"] == 182 and 44 + m["row_max_w"] == 226 <= 242, m
assert m["header_w"] <= m["header_max_w"], m
assert m["empty_w"] <= m["empty_max_w"], m
# No overlap: content ink starts at least
# spacing_sm below the header ink bottom, and
# consecutive row ink keeps the spacing_xs gap
# (row_step covers the ink height plus 4).
assert m["content_ink_top"] >= m["header_ink_bottom"] + 8, m
ink_h = m["content_ink_bottom"] - m["content_ink_top"]
assert m["row_step"] >= ink_h + 4, m
# Last line's ink keeps its spacing_md bottom
# margin where the card grew (comp-on card bottom
# is card_h - 6, so grown cards end the ink 6 px
# above it; the default 4-row card keeps the old
# taller 68 + 4*20).
assert m["last_ink_bottom"] <= m["card_h"] - 6 - 6, m
if sys.argv[4] == "0":
    assert m["row_w"] == 0, m
    assert m["last_ink_bottom"] == m["card_h"] - 12, m
else:
    # The seeded long title overflows its box and
    # ellipsises; the checkbox centres on row ink.
    assert m["row_w"] > m["row_max_w"], m
    assert m["content_ink_top"] * 10 <= m["content_y"] * 10 + m["circle_dy_x10"] <= m["content_ink_bottom"] * 10, m
if sys.argv[2] == "default":
    assert m["content_y"] == 40 and m["row_step"] == 22, m
    assert m["header_w"] == 76 and m["empty_w"] == 130, m
    if sys.argv[4] == "0":
        assert m["card_h"] == 71, m
    else:
        assert m["card_h"] == 148 and m["row_w"] == 505, m
else:
    assert m["content_y"] == 40 and m["row_step"] == 27, m
    assert m["header_w"] == 115 and m["empty_w"] == 195, m
    assert m["last_ink_bottom"] == m["card_h"] - 12, m
    if sys.argv[4] == "0":
        assert m["card_h"] == 79, m
    else:
        assert m["card_h"] == 160 and m["row_w"] == 757, m
print("GUI_REMINDERS_OK %s rows=%s header_w=%d empty_w=%d row_w=%d content_y=%d row_step=%d card_h=%d header_ink_bottom=%d content_ink=%d..%d last_ink_bottom=%d"
      % (sys.argv[2], sys.argv[4], m["header_w"], m["empty_w"], m["row_w"],
         m["content_y"], m["row_step"], m["card_h"],
         m["header_ink_bottom"], m["content_ink_top"],
         m["content_ink_bottom"], m["last_ink_bottom"]))
PYEOF
}

reminders_rows() { # $1 font_size_x10, $2 rows
    grep "REMINDERS_WIDGET " "$TMPDIR/session.log" 2>/dev/null | grep "font_size_x10=$1" | grep -c "rows=$2 " || true
}

wait_reminders() { # $1 font_size_x10, $2 rows, $3 fail-tag, $4 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(reminders_rows "$1" "$2")" -gt "$4" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$3"
}

run_state() { # $1 mode, $2 rows, $3 shot-or-empty
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1 rows=$2)"
    # Default text size: old ink positions, bounded
    # lines.
    wait_reminders 110 "$2" "reminders geometry not logged ($1 default rows=$2)" 0
    check_reminders "$1" default 110 "$2"
    # Larger customised text size: derived row
    # step, grown card.
    before=$(reminders_rows 170 "$2")
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_reminders 170 "$2" "reminders geometry not logged ($1 large rows=$2)" "$before"
    sleep 1
    check_reminders "$1" large 170 "$2"
    if [ -n "$3" ]; then
        sh scripts/ov-capture.sh "$OUT/$3" || fail "capture ($1)"
    fi
    stop_session
}

# Empty state first (no reminders.json seeded).
run_state light 0 ""
# Seed four reminders due today (one long title
# that must ellipsise; none overdue, so no
# notification banner covers the widget).
TODAY=$(date +%F)
cat > "$HOME/.local/share/markhor/reminders.json" <<EOF
{"items": [
 {"id": "v136a", "title": "Quarterly planning review with the whole product and engineering team", "due_date": "$TODAY", "due_time": "09:00", "done": false},
 {"id": "v136b", "title": "Pay the electricity bill", "due_date": "$TODAY", "due_time": "08:00", "done": false},
 {"id": "v136c", "title": "Call dentist", "due_date": "$TODAY", "due_time": "10:30", "done": false},
 {"id": "v136d", "title": "Water plants", "due_date": "$TODAY", "due_time": "11:00", "done": false}
]}
EOF
run_state light 4 "light-reminders-widget.png"
run_state dark 4 "dark-reminders-widget.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.136/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V136_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V136_PROOF_OK"
