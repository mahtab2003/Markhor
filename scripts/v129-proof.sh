#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v129-proof.sh — v0.0.129 proof: Create Launcher
# dialog status line never runs under the
# Cancel/Create buttons.
#
# Audit: the status line painted unbounded via
# draw_text at (24, 302*s), left of Cancel
# (x=250) in the 470-wide dialog. The longest
# status, "Name and Command are both required"
# (34 chars), measures line_w=246 even at the
# default text size, so its ink ended at 270,
# under Cancel; at font_size 17 it ran further.
# v0.0.129 measures the line and ellipsises
# it via draw_text_box into the width before
# Cancel after the spacing_sm gap (max_w=218,
# ending at 242); a line that fits paints
# unchanged, ink at the same origin.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME, no network: open the real editor
# (markhor-launcher create), press Enter with empty
# fields (real validation status), geometry
# checked arithmetically from the
# LAUNCHER_EDITOR_STATUS log at the default text
# size and at font_size 17 (ellipsised both),
# light + dark captures
# docs/screenshots/v0.0.129/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.129
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v129-home-$RUN_ID"
export TMPDIR="$PWD/target/v129-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V129_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/editor.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${ED_PID:-}"; ED_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V129_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V129_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_status() { # $1 mode-tag, $2 fit|ellipsis
    python3 - "$TMPDIR/editor.log" "$2" <<'PYEOF' || fail "editor status geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1]):
    if l.startswith("LAUNCHER_EDITOR_STATUS "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no LAUNCHER_EDITOR_STATUS line"
m = rows[-1]
# Dialog 470 wide, status x=24, Cancel x=250,
# spacing_sm=8: box 218 wide, ending at 242.
assert m["x"] == 24 and m["w"] == 470, m
assert m["max_w"] == 218, m
assert m["x"] + m["max_w"] == 242, m
# "Name and Command are both required".
assert m["chars"] == 34, m
if sys.argv[2] == "fit":
    assert m["line_w"] <= m["max_w"], m
else:
    assert m["line_w"] > m["max_w"], m
print("GUI_LAUNCHER_EDITOR_STATUS_OK %s line_w=%d max_w=%d x=24 chars=%d"
      % (sys.argv[2], m["line_w"], m["max_w"], m["chars"]))
PYEOF
}

wait_log() { # $1 pattern, $2 fail-tag
    i=0
    while [ $i -lt 60 ]; do
        grep -q "$1" "$TMPDIR/editor.log" && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$2"
}

run_editor() { # $1 mode-tag, $2 fit|ellipsis
    : > "$TMPDIR/editor.log"
    markhor-launcher create >"$TMPDIR/editor.log" 2>&1 &
    ED_PID=$!
    wait_log "LAUNCHER_EDITOR_READY" "editor did not start ($1 $2)"
    sleep 1
    EDID=$(xdotool search --name "Create Launcher" | head -1)
    [ -n "$EDID" ] || fail "editor window not found ($1 $2)"
    xdotool windowactivate "$EDID" 2>/dev/null || true
    sleep 0.5
    # Enter with both fields empty: the real
    # validation status appears.
    xdotool key Return; sleep 1
    wait_log "^LAUNCHER_EDITOR_STATUS " "status not logged ($1 $2)"
    sleep 1
    check_status "$1" "$2"
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    # Default text size: already ellipsised.
    run_editor "$1" ellipsis
    kill_pid "$ED_PID"; ED_PID=""; sleep 0.5
    # Larger customised text size: the same status
    # must ellipsise clear of the buttons.
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    sleep 1
    run_editor "$1" ellipsis
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    kill_pid "$ED_PID"; ED_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-launcher-editor-status.png"
run_mode dark "dark-launcher-editor-status.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.129/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V129_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V129_PROOF_OK"
