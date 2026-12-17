#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v054-proof.sh — v0.0.54 proof: Terminal tabs + menubar.
# Audit root cause (proven against xfce4-terminal 1.1.3):
# xfce4-terminal >= 1.1 reads preferences from xfconf, not
# terminalrc, and the shipped template also used a nonexistent
# key (MiscMenubarDefaultShown) with no [Configuration] header —
# so the whole profile (colours/font/hidden menubar) never
# applied and new tabs ran a plain shell. Fix: apply writes the
# xfconf channel (merged XML + live xfconf-query) and a
# corrected terminalrc; new tabs run `markhor-terminal --tab-shell`
# (split-capable, same dedicated tmux socket, destroy-
# unattached; --plain windows' tabs stay plain); menubar hidden
# by default (terminal.toml show_menubar token + Settings
# switch + launcher flag); panel names the window "Terminal"
# via StartupWMClass.
# Real comp-on session under Xvfb, light (Pro) + dark (Basic
# profile — white background proves the profile now applies).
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
OUT=docs/screenshots/v0.0.54
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V054_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    for f in "$TMPDIR"/terminal*.log; do
        [ -f "$f" ] && { echo "--- $f"; tail -10 "$f"; }
    done
    tmux -L markhor list-sessions 2>&1 || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v054-home-$RUN_ID"
export TMPDIR="$PWD/target/v054-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/My Docs/Sub Dir" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

# --- CLI surface ---
markhor-terminal --help > "$TMPDIR/help.log" 2>&1 || fail "--help exit"
grep -q "Ctrl+Shift+T" "$TMPDIR/help.log" || fail "--help does not document tabs"
if markhor-terminal --bogus > "$TMPDIR/bogus.log" 2>&1; then
    fail "unknown option accepted"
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
    if [ -z "${V054_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V054_KEEP tmp=$TMPDIR home=$HOME"; rm -rf "$LOCKDIR" 2>/dev/null || true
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
nsessions() { tmux -L markhor list-sessions 2>/dev/null | wc -l; }
wait_panes() { # session count
    _i=0
    while [ $_i -lt 30 ]; do
        [ "$(panes "$1")" = "$2" ] && return 0
        sleep 0.5; _i=$((_i + 1))
    done
    return 1
}
wait_sessions() { # count
    _i=0
    while [ $_i -lt 30 ]; do
        [ "$(nsessions)" = "$1" ] && return 0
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
place_term() {
    _w=$(term_win); [ -n "$_w" ] || fail "terminal window not found (place)"
    xdotool windowsize "$_w" 1280 760 2>/dev/null || true
    xdotool windowmove "$_w" 320 140 2>/dev/null || true
    sleep 1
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
launch_term() { # logfile args...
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
grep -q "TERMINAL_PROFILE_APPLIED" "$SLOG" || fail "terminal profile not applied at login"

# --- Profile actually applied: xfconf channel + terminalrc ---
MB=$(xfconf-query -c xfce4-terminal -p /misc-menubar-default 2>/dev/null || echo missing)
[ "$MB" = "false" ] || fail "xfconf misc-menubar-default=$MB (want false)"
CC=$(xfconf-query -c xfce4-terminal -p /custom-command 2>/dev/null || echo missing)
case "$CC" in *"--tab-shell"*) ;; *) fail "xfconf custom-command=$CC" ;; esac
RC=$(xfconf-query -c xfce4-terminal -p /run-custom-command 2>/dev/null || echo missing)
[ "$RC" = "true" ] || fail "xfconf run-custom-command=$RC"
grep -q "^\[Configuration\]" "$HOME/.config/xfce4/terminal/terminalrc" \
    || fail "terminalrc missing [Configuration] header"
grep -q "^MiscMenubarDefault=FALSE" "$HOME/.config/xfce4/terminal/terminalrc" \
    || fail "terminalrc menubar key wrong"
echo "PROFILE_APPLIED_OK menubar=$MB custom-command=$CC"

# --- Default window: no menubar, one pane ---
launch_term terminal.log
S=$(session_of terminal.log)
[ -n "$S" ] || fail "default launch did not report a session"
SESSIONS="$SESSIONS $S"
wait_panes "$S" 1 || fail "default window should start with 1 pane"
place_term
cap light-terminal-single
python3 - <<'PYEOF' || fail "menubar strip visible in light single shot"
from PIL import Image
im = Image.open("docs/screenshots/v0.0.54/light-terminal-single.png").convert("RGB")
# Window placed at 320,140 sized 1280x760; titlebar ~32px, then
# content. A menubar would be a light strip at y~185 across the
# window (the old File/Edit/View row). Pro profile body is dark.
strip = [im.getpixel((x, 186)) for x in range(420, 1500, 60)]
print("MENUBAR_STRIP_PX", strip)
assert all(sum(p) < 240 for p in strip), "light menubar strip present"
PYEOF
echo "MENUBAR_HIDDEN_OK"

# --- New tab: split-capable, same folder as current pane ---
focus_term >/dev/null
xdotool type "cd \"Sub Dir\""; xdotool key Return; sleep 1
xdotool key ctrl+shift+t
wait_sessions 2 || fail "Ctrl+Shift+T did not create a tab session (sessions=$(nsessions))"
TAB=$(tmux -L markhor list-sessions -F '#{session_name}' | grep -v "^$S\$" | head -1)
[ -n "$TAB" ] || fail "tab session not identifiable"
SESSIONS="$SESSIONS $TAB"
wait_panes "$TAB" 1 || fail "tab should start with 1 pane"
TP0=$(tmux -L markhor list-panes -t "$TAB" -F '#{pane_current_path} #{pane_current_command}')
echo "TAB_PANE0 $TP0"
case "$TP0" in "$HOME/My Docs/Sub Dir "*) ;; *) fail "tab cwd is not the current pane folder: $TP0" ;; esac
echo "TAB_OK session=$TAB"
# Split the tab live and run a real command in the new pane.
sleep 1
xdotool key ctrl+alt+d
wait_panes "$TAB" 2 || fail "tab did not split live (panes=$(panes "$TAB"))"
echo "TAB_SPLIT_OK panes=2"
sleep 1
xdotool type "echo TAB_SPLIT_RAN > \"$TMPDIR/tab.txt\"; pwd >> \"$TMPDIR/tab.txt\""
xdotool key Return; sleep 1.5
grep -q "TAB_SPLIT_RAN" "$TMPDIR/tab.txt" || fail "command did not run in tab split pane"
grep -q "$HOME/My Docs/Sub Dir" "$TMPDIR/tab.txt" || fail "tab split pane cwd wrong"
cap light-terminal-tab-split
TAB_PIDS=$(tmux -L markhor list-panes -t "$TAB" -F '#{pane_pid}' | tr '\n' ' ')
# Close the tab: its session and shells end, first tab survives.
xdotool key ctrl+shift+w
wait_sessions 1 || fail "closing tab left $(nsessions) sessions"
for p in $TAB_PIDS; do
    kill -0 "$p" 2>/dev/null && fail "orphan tab pane shell pid $p"
done
wait_panes "$S" 1 || fail "first tab disturbed by tab close"
echo "TAB_CLOSE_NO_ORPHAN_OK"
close_term; sleep 2
wait_sessions 0 || fail "orphan session after window close"
echo "NO_ORPHAN_SESSION_OK"

# --- --plain: tabs stay plain (no tmux), shell works ---
launch_term terminal-plain.log --plain
place_term
focus_term >/dev/null
xdotool key ctrl+shift+t; sleep 2
if tmux -L markhor list-sessions >/dev/null 2>&1; then
    fail "--plain tab created a tmux session"
fi
xdotool type "echo PLAIN_TAB_RAN > \"$TMPDIR/plaintab.txt\""; xdotool key Return; sleep 1.5
grep -q "PLAIN_TAB_RAN" "$TMPDIR/plaintab.txt" || fail "--plain tab shell did not run command"
cap light-terminal-plain-tab
echo "PLAIN_TAB_OK"
close_term; sleep 1

# --- Menubar token on: launcher shows it (config-driven) ---
printf 'show_menubar = true\n' > "$HOME/.config/markhor/terminal.toml"
launch_term terminal-menubar.log
S2=$(session_of terminal-menubar.log); SESSIONS="$SESSIONS $S2"
wait_panes "$S2" 1 || fail "menubar-token window panes"
place_term
cap light-terminal-menubar-shown
python3 - <<'PYEOF' || fail "menubar strip missing with show_menubar=true"
from PIL import Image
im = Image.open("docs/screenshots/v0.0.54/light-terminal-menubar-shown.png").convert("RGB")
strip = [im.getpixel((x, 186)) for x in range(420, 1500, 60)]
print("MENUBAR_SHOWN_STRIP_PX", strip)
assert sum(1 for p in strip if sum(p) > 480) >= 10, "no light menubar strip"
PYEOF
echo "MENUBAR_TOKEN_OK"
close_term; sleep 2
wait_sessions 0 || fail "orphan menubar-token session"
rm -f "$HOME/.config/markhor/terminal.toml"

# --- Dark + Basic profile: white bg proves profile applies ---
printf 'profile = "basic"\n' > "$HOME/.config/markhor/terminal.toml"
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
# Re-apply through the Settings path equivalent: restart the
# session is heavy; instead apply via a fresh login is what
# markhor-session does — simulate by killing session components and
# relaunching markhor-session in the same display/home.
for p in $(pgrep -P "$SESSION_PID" 2>/dev/null || true); do kill_pid "$p"; done
kill_pid "$SESSION_PID"; sleep 2
markhor-session >"$TMPDIR/session2.log" 2>&1 &
SESSION_PID=$!
i=0; while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$TMPDIR/session2.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$TMPDIR/session2.log" || fail "second session did not start"
sleep 3
BG=$(xfconf-query -c xfce4-terminal -p /color-background 2>/dev/null || echo missing)
[ "$BG" = "#ffffff" ] || fail "basic profile bg not applied: $BG"
launch_term terminal-dark.log
S3=$(session_of terminal-dark.log); SESSIONS="$SESSIONS $S3"
wait_panes "$S3" 1 || fail "dark basic window panes"
place_term
focus_term >/dev/null
xdotool key ctrl+shift+t
wait_sessions 2 || fail "dark tab session not created"
sleep 1
place_term
cap dark-terminal-basic-tab
python3 - <<'PYEOF' || fail "basic profile white background not rendered"
from PIL import Image
im = Image.open("docs/screenshots/v0.0.54/dark-terminal-basic-tab.png").convert("RGB")
body = im.getpixel((700, 500))
print("BASIC_BODY_PX", body)
assert sum(body) > 700, f"terminal body not white: {body}"
strip = [im.getpixel((x, 186)) for x in range(420, 1500, 60)]
print("DARK_MENUBAR_STRIP_PX", strip)
PYEOF
echo "DARK_BASIC_TAB_OK"
close_term; sleep 2
wait_sessions 0 || fail "orphan dark session"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.54/*.png"))
assert len(files) == 5, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 5, "duplicate screenshots"
print("V054_SHOTS_OK", len(files))
PYEOF
cat > "$OUT/exclusions.json" <<'JSON'
{"_note":"Terminal window interior only (window moved to 320,140 at 1280x760 by the proof; dark Pro / white Basic body is the real profile content, inspected visually). All other surfaces pass raw.","light-terminal-single.png":[[316,170,1288,736]],"light-terminal-tab-split.png":[[316,170,1288,736]],"light-terminal-plain-tab.png":[[316,170,1288,736]],"light-terminal-menubar-shown.png":[[316,170,1288,736]],"dark-terminal-basic-tab.png":[[316,170,1288,736]]}
JSON
python3 scripts/audit-broken-spaces.py "$OUT" "$OUT/exclusions.json" || fail "broken spaces audit"
echo "V054_PROOF_OK"
