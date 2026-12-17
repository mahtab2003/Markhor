#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v131-proof.sh — v0.0.131 proof: WM frame title
# never inks under the traffic-light cluster.
#
# Audit: the frame title node was centred and
# clamped only to the frame width, with no inset
# for the traffic-light cluster, so a long window
# title ellipsised across the full titlebar and its
# ink ran under the traffic lights (visible in the
# v0.0.130 About screenshots (font_size 17): the
# 44-char title measures text_w=505 in the 480-wide
# frame, so it inked from x=0; the lights end at
# traffic_margin + 3*traffic_diameter +
# 2*traffic_gap = 64; at the default text size it
# measures 332, still wider than the 328 between
# the insets). v0.0.131 clamps the node
# between symmetric cluster insets (cluster_w =
# lights + spacing_md gap = 76), so the title
# ellipsises into the 328 between the insets and
# stays centred; a title that fits inks unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: a user .desktop override
# for libreoffice-startcenter with a long Name, so
# the real About dialog (markhor-settings --about-app,
# 480 wide) carries the 44-char frame title "About
# LibreOffice XSLT Based Filters Manager";
# geometry checked arithmetically from the WM's
# FRAME_TITLE log at the default text size and at
# font_size 17 (ellipsised both), plus a short-name
# run proving a fitting title keeps its old node;
# light + dark captures docs/screenshots/v0.0.131/.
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
OUT=docs/screenshots/v0.0.131
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v131-home-$RUN_ID"
export TMPDIR="$PWD/target/v131-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
seed_name() { # $1 Name
    cat > "$HOME/.local/share/applications/libreoffice-startcenter.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$1
Comment=The LibreOffice office suite start centre
Exec=libreoffice %U
Icon=libreoffice-startcenter
Categories=Office;
EOF
}
seed_name "LibreOffice XSLT Based Filters Manager"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V131_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/about.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${AB_PID:-}"; AB_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V131_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V131_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_title() { # $1 mode-tag, $2 default|large|short, $3 title_chars
    python3 - "$TMPDIR/session.log" "$2" "$3" <<'PYEOF' || fail "frame title geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if "FRAME_TITLE " in l:
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l.split("FRAME_TITLE ", 1)[1])))
chars = int(sys.argv[3])
rows = [r for r in rows if r.get("w") == 480 and r.get("title_chars") == chars]
assert rows, "no FRAME_TITLE line for the About frame"
m = rows[-1]
# 480-wide frame, cluster_w=76 (margin 12 + 3*12 +
# 2*8 + spacing_md 12); lights end at 64.
assert m["cluster_w"] == 76, m
if sys.argv[2] == "short":
    # Fitting title: old node, text + 2*spacing_md,
    # centred in the frame.
    assert m["text_w"] < 328, m
    assert m["title_w"] == m["text_w"] + 24, m
    assert m["title_x"] == (480 - m["title_w"]) // 2, m
else:
    # Over-long title ellipsises between the insets:
    # node [76, 404], clear of the lights (end 64).
    assert m["text_w"] > 328, m
    assert m["title_x"] == 76 and m["title_w"] == 328, m
    assert m["title_x"] + m["title_w"] == 404, m
print("GUI_FRAME_TITLE_OK %s text_w=%d title_x=%d title_w=%d cluster_w=76 title_chars=%d"
      % (sys.argv[2], m["text_w"], m["title_x"], m["title_w"], chars))
PYEOF
}

title_rows() { # $1 title_chars
    grep "FRAME_TITLE " "$TMPDIR/session.log" 2>/dev/null | grep -c "w=480 title_chars=$1" || true
}

wait_title() { # $1 title_chars, $2 fail-tag, $3 rows-before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(title_rows "$1")" -gt "$3" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_about() { # $1 mode-tag, $2 default|large|short, $3 title_chars
    before=$(title_rows "$3")
    : > "$TMPDIR/about.log"
    markhor-settings --about-app libreoffice-startcenter >"$TMPDIR/about.log" 2>&1 &
    AB_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "ABOUT_APP_READY" "$TMPDIR/about.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "ABOUT_APP_READY" "$TMPDIR/about.log" || fail "about dialog did not start ($1 $2)"
    wait_title "$3" "frame title not logged ($1 $2)" "$before"
    sleep 1
    check_title "$1" "$2" "$3"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    seed_name "LibreOffice XSLT Based Filters Manager"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: 44-char title already
    # ellipsises between the cluster insets.
    run_about "$1" default 44
    kill_pid "$AB_PID"; AB_PID=""; sleep 0.5
    # Larger customised text size: same bound.
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    sleep 1
    run_about "$1" large 44
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$AB_PID"; AB_PID=""; sleep 0.5
    # Short name: fitting title keeps its old node.
    rm -f "$HOME/.config/markhor/metrics.toml"
    seed_name "LibreOffice"
    sleep 1
    run_about "$1" short 17
    kill_pid "$AB_PID"; AB_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-frame-title-inset.png"
run_mode dark "dark-frame-title-inset.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.131/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V131_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V131_PROOF_OK"
