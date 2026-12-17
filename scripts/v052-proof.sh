#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v052-proof.sh — v0.0.52 proof: Terminal live-window split.
# The DEFAULT markhor-terminal window (no --split flag) is split
# while open via the real keybindings (Ctrl+Alt+D side by
# side, Ctrl+Alt+E stacked, Ctrl+Shift+Right alias), new panes
# run the styled shell in the current directory and execute
# commands, closing the window leaves no orphan tmux session
# or shell, --split/--split-vertical pre-split still work,
# --plain opens no tmux, and with tmux absent from PATH the
# launcher says so honestly and opens a single pane.
# (Ctrl+Shift+D/E were tested first and never reach tmux
# through xfce4-terminal/VTE, even with extended-keys; the
# shipped chords are the ones proven here.)
# Real comp-on session under Xvfb; captures
# docs/screenshots/v0.0.52/ (light + dark).
# Cleanup is PID-scoped only (no name-based pkill).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
REPO=$PWD
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.52
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V052_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    for f in "$TMPDIR"/terminal*.log; do
        [ -f "$f" ] && { echo "--- $f"; tail -10 "$f"; }
    done
    tmux -L markhor list-sessions 2>&1 || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v052-home-$RUN_ID"
export TMPDIR="$PWD/target/v052-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/My Docs" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

# --- CLI surface ---
markhor-terminal --help > "$TMPDIR/help.log" 2>&1 || fail "--help exit"
grep -q "Ctrl+Alt+D" "$TMPDIR/help.log" || fail "--help does not document split keys"
if markhor-terminal --bogus > "$TMPDIR/bogus.log" 2>&1; then
    fail "unknown option accepted"
fi
grep -q "unknown option" "$TMPDIR/bogus.log" || fail "unknown option not named"
if markhor-terminal --working-directory > "$TMPDIR/wd.log" 2>&1; then
    fail "--working-directory without value accepted"
fi
echo "TERMINAL_CLI_OK"

export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"; APP_PIDS=""; SESSIONS=""
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    for s in $SESSIONS; do tmux -L markhor kill-session -t "$s" 2>/dev/null || true; done
    for p in $APP_PIDS; do
        for c in $(pgrep -P "$p" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$p"
    done
    if [ -n "${SESSION_PID:-}" ]; then
        for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
        kill_pid "$SESSION_PID"
    fi
    kill_pid "${DBUS_PID:-}"; kill_pid "${_XV:-}"
    if [ -z "${V052_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V052_KEEP tmp=$TMPDIR home=$HOME"; rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"; echo "CAP_OK $1"
}
panes() { tmux -L markhor list-panes -t "$1" 2>/dev/null | wc -l; }
wait_panes() { # session count
    _i=0
    while [ $_i -lt 30 ]; do
        [ "$(panes "$1")" = "$2" ] && return 0
        sleep 0.5; _i=$((_i + 1))
    done
    return 1
}
term_win() { xdotool search --onlyvisible --class xfce4-terminal 2>/dev/null | tail -1; }
focus_term() {
    _w=$(term_win); [ -n "$_w" ] || fail "terminal window not found"
    eval "$(xdotool getwindowgeometry --shell "$_w")"
    xdotool mousemove $((X + WIDTH / 2)) $((Y + HEIGHT / 2)) click 1
    sleep 0.5
    echo "$_w"
}
close_term() {
    _w=$(term_win); [ -n "$_w" ] || fail "no terminal window to close"
    xdotool windowclose "$_w" || fail "windowclose failed"
    _i=0
    while [ $_i -lt 20 ]; do
        [ -z "$(term_win)" ] && return 0
        sleep 0.5; _i=$((_i + 1))
    done
    fail "terminal window did not close"
}
launch_term() { # logfile args... (cwd = My Docs: space in path)
    _log=$1; shift
    ( cd "$HOME/My Docs" && exec markhor-terminal "$@" ) >"$TMPDIR/$_log" 2>&1 &
    APP_PIDS="$APP_PIDS $!"
    sleep 3
    cat "$TMPDIR/$_log"
}
session_of() { grep -o "session=[^ ]*" "$TMPDIR/$1" | head -1 | cut -d= -f2; }

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || fail "session did not start"
sleep 3

# --- Default window: one pane, live-split capable ---
launch_term terminal.log
S=$(session_of terminal.log)
[ -n "$S" ] || fail "default launch did not report a session"
SESSIONS="$SESSIONS $S"
grep -q "mode=live-split" "$TMPDIR/terminal.log" || fail "default launch not live-split mode"
wait_panes "$S" 1 || fail "default window should start with 1 pane, got $(panes "$S")"
P0=$(tmux -L markhor list-panes -t "$S" -F '#{pane_current_path} #{pane_current_command}')
echo "PANE0 $P0"
case "$P0" in "$HOME/My Docs "*) ;; *) fail "pane cwd is not the launch dir: $P0" ;; esac
WID=$(term_win)
xdotool windowsize "$WID" 1280 760 2>/dev/null || true
xdotool windowmove "$WID" 320 140 2>/dev/null || true
sleep 1
cap light-terminal-single

# Split the LIVE window side by side with the real chord.
focus_term >/dev/null
xdotool key ctrl+alt+d
wait_panes "$S" 2 || fail "Ctrl+Alt+D did not split the live window (panes=$(panes "$S"))"
echo "LIVE_SPLIT_SIDE_OK panes=2"
tmux -L markhor list-panes -t "$S" -F '#{pane_index} #{pane_width}x#{pane_height} #{pane_current_path} #{pane_current_command}'
# The new pane is active: run a real command in it.
sleep 1
xdotool type "echo SPLIT_PANE_RAN > \"$TMPDIR/pane2.txt\"; pwd >> \"$TMPDIR/pane2.txt\""
xdotool key Return; sleep 1.5
grep -q "SPLIT_PANE_RAN" "$TMPDIR/pane2.txt" || fail "command did not run in split pane"
grep -q "$HOME/My Docs" "$TMPDIR/pane2.txt" || fail "split pane cwd wrong"
cap light-terminal-split-side

# Split stacked with the second chord.
xdotool key ctrl+alt+e
wait_panes "$S" 3 || fail "Ctrl+Alt+E did not split stacked (panes=$(panes "$S"))"
echo "LIVE_SPLIT_STACKED_OK panes=3"
sleep 1
cap light-terminal-split-stacked
PANE_PIDS=$(tmux -L markhor list-panes -t "$S" -F '#{pane_pid}' | tr '\n' ' ')
echo "PANE_PIDS $PANE_PIDS"

# Close the window: session and shells must be gone (no orphans).
close_term
sleep 2
if tmux -L markhor has-session -t "$S" 2>/dev/null; then
    fail "orphan tmux session $S survived window close"
fi
for p in $PANE_PIDS; do
    if kill -0 "$p" 2>/dev/null; then fail "orphan pane shell pid $p survived window close"; fi
done
echo "NO_ORPHAN_SESSION_OK session=$S"

# --- Pre-split regression: --split and --split-vertical ---
launch_term terminal-split.log --split
S2=$(session_of terminal-split.log); SESSIONS="$SESSIONS $S2"
wait_panes "$S2" 2 || fail "--split did not open 2 panes"
echo "PRESPLIT_OK session=$S2 panes=2"
close_term; sleep 1.5
tmux -L markhor has-session -t "$S2" 2>/dev/null && fail "orphan --split session"
launch_term terminal-splitv.log --split-vertical
S3=$(session_of terminal-splitv.log); SESSIONS="$SESSIONS $S3"
wait_panes "$S3" 2 || fail "--split-vertical did not open 2 panes"
echo "PRESPLIT_VERTICAL_OK session=$S3 panes=2"
close_term; sleep 1.5
tmux -L markhor has-session -t "$S3" 2>/dev/null && fail "orphan --split-vertical session"

# --- --plain: no tmux at all, shell still works ---
launch_term terminal-plain.log --plain
if tmux -L markhor list-sessions >/dev/null 2>&1; then
    fail "--plain created a tmux session"
fi
focus_term >/dev/null
xdotool type "echo PLAIN_RAN > \"$TMPDIR/plain.txt\""; xdotool key Return; sleep 1.5
grep -q "PLAIN_RAN" "$TMPDIR/plain.txt" || fail "--plain shell did not run command"
echo "PLAIN_OK"
close_term; sleep 1

# --- tmux absent: honest stderr + single pane that works ---
RESTRICTED="$TMPDIR/restricted-bin"; mkdir -p "$RESTRICTED"
for b in xfce4-terminal zsh bash dirname sed; do
    _p=$(command -v "$b" 2>/dev/null || true)
    [ -n "$_p" ] && ln -s "$_p" "$RESTRICTED/$b"
done
( cd "$HOME/My Docs" && PATH="$RESTRICTED" exec "$REPO/assets/terminal/markhor-terminal" ) \
    >"$TMPDIR/terminal-notmux.log" 2>&1 &
APP_PIDS="$APP_PIDS $!"
sleep 3; cat "$TMPDIR/terminal-notmux.log"
grep -q "live split panes need tmux (not installed)" "$TMPDIR/terminal-notmux.log" \
    || fail "tmux-absent fallback not stated honestly"
if tmux -L markhor list-sessions >/dev/null 2>&1; then
    fail "tmux-absent fallback created a session"
fi
focus_term >/dev/null
xdotool type "echo NOTMUX_RAN > \"$TMPDIR/notmux.txt\""; xdotool key Return; sleep 1.5
grep -q "NOTMUX_RAN" "$TMPDIR/notmux.txt" || fail "tmux-absent single pane did not run command"
echo "NO_TMUX_FALLBACK_OK"
close_term; sleep 1

# --- Dark: default window + Ctrl+Shift+Right alias split ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 3
launch_term terminal-dark.log
S4=$(session_of terminal-dark.log); SESSIONS="$SESSIONS $S4"
wait_panes "$S4" 1 || fail "dark default window panes"
WID=$(term_win)
xdotool windowsize "$WID" 1280 760 2>/dev/null || true
xdotool windowmove "$WID" 320 140 2>/dev/null || true
sleep 1
focus_term >/dev/null
xdotool key ctrl+shift+Right
wait_panes "$S4" 2 || fail "Ctrl+Shift+Right alias did not split (panes=$(panes "$S4"))"
echo "LIVE_SPLIT_ALIAS_OK panes=2"
sleep 1
cap dark-terminal-split
close_term; sleep 1.5
tmux -L markhor has-session -t "$S4" 2>/dev/null && fail "orphan dark session"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 1

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.52/*.png"))
assert len(files) == 4, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 4, "duplicate screenshots"
print("V052_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" "$OUT/exclusions.json" || fail "broken spaces audit"
echo "V052_PROOF_OK"
