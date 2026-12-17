#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v130-proof.sh — v0.0.130 proof: Settings
# About-app dialog name + version lines never run
# past the dialog edge.
#
# Audit: both lines painted unbounded via draw_text
# at x=116 in the 480-wide dialog, while the comment
# between them was already boxed to w-140=340. The
# name comes from the .desktop entry (a user entry
# can be arbitrarily long) and the version line is
# the owning package + dpkg version verbatim.
# v0.0.130 measures both lines and ellipsises them
# via draw_text_box into the width left after the
# spacing_xl right margin (max_w=340, ending at
# 456); a line that fits paints unchanged, ink at
# the same origins.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: a user .desktop override
# for libreoffice-startcenter with a long Name (the
# version line still resolves through dpkg from the
# real system entry), real About dialog
# (markhor-settings --about-app), geometry checked
# arithmetically from the ABOUT_APP_LINES log at
# the default text size and at font_size 17
# (name + version ellipsised at both), light
# + dark captures docs/screenshots/v0.0.130/.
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
OUT=docs/screenshots/v0.0.130
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v130-home-$RUN_ID"
export TMPDIR="$PWD/target/v130-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
cat > "$HOME/.local/share/applications/libreoffice-startcenter.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=LibreOffice XSLT Based Filters Manager
Comment=The LibreOffice office suite start centre
Exec=libreoffice %U
Icon=libreoffice-startcenter
Categories=Office;
EOF
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V130_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/about.log" 2>/dev/null || true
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
    if [ -z "${V130_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V130_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_lines() { # $1 mode-tag, $2 default|large
    python3 - "$TMPDIR/about.log" "$2" <<'PYEOF' || fail "about lines geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("ABOUT_APP_LINES "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no ABOUT_APP_LINES line"
m = rows[-1]
# Dialog 480 wide, lines x=116, spacing_xl=24:
# box 340 wide, ending at 456.
assert m["x"] == 116 and m["w"] == 480, m
assert m["max_w"] == 340, m
assert m["x"] + m["max_w"] == 456, m
# Seeded long name; real dpkg package+version line.
assert m["name_chars"] == 38, m
assert m["version_chars"] >= 40, m
# Both lines ellipsise at both sizes (measured
# name_w=465 version_w=388 at the default size,
# 621/591 at font_size 17, against max_w=340).
assert m["name_w"] > m["max_w"], m
assert m["version_w"] > m["max_w"], m
print("GUI_ABOUT_APP_LINES_OK %s name_w=%d version_w=%d max_w=%d x=116 name_chars=%d version_chars=%d"
      % (sys.argv[2], m["name_w"], m["version_w"], m["max_w"],
         m["name_chars"], m["version_chars"]))
PYEOF
}

wait_log() { # $1 pattern, $2 fail-tag
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$1" "$TMPDIR/about.log" && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_about() { # $1 mode-tag, $2 default|large
    : > "$TMPDIR/about.log"
    markhor-settings --about-app libreoffice-startcenter >"$TMPDIR/about.log" 2>&1 &
    AB_PID=$!
    wait_log "ABOUT_APP_READY" "about dialog did not start ($1 $2)"
    wait_log "^ABOUT_APP_LINES " "lines not logged ($1 $2)"
    sleep 1
    check_lines "$1" "$2"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: name already ellipsised.
    run_about "$1" default
    kill_pid "$AB_PID"; AB_PID=""; sleep 0.5
    # Larger customised text size: name + version
    # must both ellipsise inside the dialog.
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    sleep 1
    run_about "$1" large
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$AB_PID"; AB_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-about-app-lines.png"
run_mode dark "dark-about-app-lines.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.130/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V130_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V130_PROOF_OK"
