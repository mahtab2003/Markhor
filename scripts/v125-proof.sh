#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v125-proof.sh — v0.0.125 proof: Preview
# search-hits line never runs under the
# Annotate tool row.
#
# Audit: draw_body painted the toolbar row-2
# "Found on page(s) ..." line (the full hit
# list, unbounded length) via unbounded
# draw_text at (330, 54), while the Annotate
# tool row is right-aligned ending at w - 10;
# a long hit list ran under the tool buttons
# and past the window edge. v0.0.125 lays the
# tool row out first, measures the line and
# ellipsises it via draw_text_box into the
# width left before the tool row after the
# spacing_sm gap; a line that fits paints
# unchanged, ink at the same origin. The
# status line already carries the full list
# boxed at the window foot. Also fixed here,
# found by this proof's fixture: pdftoppm
# zero-pads page suffixes ("-01.png") for
# 10+-page PDFs, so pdf_pages probing only
# "-1.png" rendered zero pages for them; the
# 12-page fixture opening with items=12 is
# the regression proof.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, a generated 12-page PDF with
# the search term on every page (no network):
# a real GUI search at the default 860 wide
# ellipsises clear of the tool row, at 1240
# wide the same line fits unchanged, light +
# dark captures docs/screenshots/v0.0.125/;
# geometry checked arithmetically from the
# PREVIEW_SEARCH_HITS log. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.125
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v125-home-$RUN_ID"
export TMPDIR="$PWD/target/v125-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V125_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/preview.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${PV_PID:-}"; PV_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V125_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V125_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Fixture: 12-page PDF, "needle" on every page,
# real extractable text (pdftotext) and real
# page renders (pdftoppm).
python3 - <<'PYEOF' || fail "seed pdf"
import os
home = os.environ["HOME"]
pages = 12
objs = []
# 1 catalog, 2 pages, 3 font, then page/content pairs.
kids = " ".join("%d 0 R" % (4 + 2 * i) for i in range(pages))
objs.append(b"<< /Type /Catalog /Pages 2 0 R >>")
objs.append(("<< /Type /Pages /Kids [%s] /Count %d >>" % (kids, pages)).encode())
objs.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
for i in range(1, pages + 1):
    objs.append(("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
                 "/Contents %d 0 R /Resources << /Font << /F1 3 0 R >> >> >>"
                 % (5 + 2 * (i - 1))).encode())
    # Non-pure page background: a pure-white page is
    # legit content, but it would trip the broken-
    # spaces audit, which exists to catch unpainted
    # surfaces.
    stream = ("0.93 0.95 0.98 rg 0 0 612 792 re f 0 0 0 rg "
              "BT /F1 28 Tf 72 700 Td (Page %d) Tj ET "
              "BT /F1 16 Tf 72 640 Td (the needle is on this page) Tj ET" % i).encode()
    objs.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream))
out = bytearray(b"%PDF-1.4\n")
offsets = []
for n, body in enumerate(objs, 1):
    offsets.append(len(out))
    out += ("%d 0 obj\n" % n).encode() + body + b"\nendobj\n"
xref = len(out)
out += ("xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)).encode()
for off in offsets:
    out += ("%010d 00000 n \n" % off).encode()
out += ("trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n"
        % (len(objs) + 1, xref)).encode()
path = os.path.join(home, "Documents", "needle.pdf")
open(path, "wb").write(bytes(out))
print("V125_SEED_OK pages=%d bytes=%d" % (pages, len(out)))
PYEOF
PDF="$HOME/Documents/needle.pdf"
markhor-preview --search "$PDF" needle > "$TMPDIR/cli-search.log" 2>&1 \
  || fail "cli search"
cat "$TMPDIR/cli-search.log"
grep -q "PREVIEW_SEARCH_OK hits=\[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12\]" \
  "$TMPDIR/cli-search.log" || fail "cli search hits"

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_line() { # $1 mode-tag, $2 width (860|1240)
    python3 - "$TMPDIR/preview.log" "$2" <<'PYEOF' || fail "search hits geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("PREVIEW_SEARCH_HITS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no PREVIEW_SEARCH_HITS line"
m = rows[-1]
w = int(sys.argv[2])
assert m["x"] == 330 and m["w"] == w, m
# Box ends spacing_sm=8 before the tool row.
assert m["max_w"] == m["tools_x"] - 8 - 330, m
assert m["x"] + m["max_w"] == m["tools_x"] - 8, m
# "Found on page(s) 1, 2, ..., 12" is 54 chars.
assert m["chars"] == 54, m
if w == 860:
    assert m["line_w"] > m["max_w"], m
else:
    assert m["line_w"] <= m["max_w"], m
print("GUI_PREVIEW_SEARCH_HITS_OK w=%d line_w=%d max_w=%d x=330 tools_x=%d chars=%d"
      % (w, m["line_w"], m["max_w"], m["tools_x"], m["chars"]))
PYEOF
}

run_mode() { # $1 mode, $2 shot (or -), $3 width (860|1240), $4 win-x
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    : > "$TMPDIR/preview.log"
    MARKHOR_PREVIEW_GEOMETRY=$4,80,$3,600 \
      markhor-preview "$PDF" >"$TMPDIR/preview.log" 2>&1 &
    PV_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "PREVIEW_READY" "$TMPDIR/preview.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "PREVIEW_READY .*kind=pdf items=12" "$TMPDIR/preview.log" \
      || fail "preview did not open PDF ($1)"
    sleep 1
    # Click the search field (window + 126,59), type, Enter.
    xdotool mousemove $(($4 + 126)) 139 click 1; sleep 0.5
    xdotool type --delay 30 needle; sleep 0.5
    xdotool key Return; sleep 1
    grep -q "PREVIEW_SEARCH query=needle hits=\[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12\]" \
      "$TMPDIR/preview.log" || fail "gui search hits ($1 $3)"
    i=0
    while [ $i -lt 30 ]; do
        grep -q "PREVIEW_SEARCH_HITS " "$TMPDIR/preview.log" && break
        sleep 1; i=$((i + 1))
    done
    sleep 1
    check_line "$1" "$3"
    if [ "$2" != "-" ]; then
        sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    fi
    kill_pid "$PV_PID"; PV_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-preview-search-hits.png" 860 140
run_mode light "-" 1240 20
run_mode dark "dark-preview-search-hits.png" 860 140
run_mode dark "-" 1240 20

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.125/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V125_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V125_PROOF_OK"
