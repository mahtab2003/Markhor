#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v165-proof.sh — v0.0.165 proof. Reminders at
# font_size 17 ellipsised fixed labels (Scheduled /
# Completed tiles, Add List, date/time fields, Add
# Subtask; Repeat: Monthly / Priority: Medium would
# too, and the date placeholder ellipsised even at
# the default size). Now sidebar/tiles/form are
# sized from measured worst-case label ink, rows
# stack and the form grows upward in a narrow pane,
# and REMINDERS_LINES logs the label-fit slacks.
#
# Deterministic gate: GUI under Xvfb 1280x720, seeded
# scratch HOME (scheduled/overdue/today/completed/
# flagged items, subtasks, tags, monthly repeat),
# light+dark, default + font_size 17, narrow 640
# window at both sizes, edit state with worst-case
# labels (Repeat: Monthly, Every: 12, Priority:
# Medium !!, Flagged) via real clicks, Add click
# saves at 720p and in the narrow pane. Captures
# docs/screenshots/v0.0.165/. PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.165
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v165-home-$RUN_ID"
export TMPDIR="$PWD/target/v165-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V165_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/reminders.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V165_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V165_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

python3 - <<'PYEOF' || fail "seed reminders store"
import datetime, json, os
today = datetime.date.today()
def d(off): return (today + datetime.timedelta(days=off)).isoformat()
items = [
    {"id": "p165a", "title": "Proof165 scheduled task", "due_date": d(1),
     "due_time": "09:00", "done": False, "notified": True,
     "list": "Reminders", "priority": 2, "flagged": True,
     "notes": "Worst-case form labels", "tags": ["work"],
     "repeat": {"every": 12, "unit": "month"}, "expanded": True,
     "subtasks": [{"id": "s1", "title": "First subtask", "done": True},
                  {"id": "s2", "title": "Second subtask", "done": False}]},
    {"id": "p165b", "title": "Overdue proof item", "due_date": d(-1),
     "due_time": "08:30", "done": False, "notified": True,
     "list": "Reminders", "priority": 1, "flagged": False,
     "notes": "", "tags": [], "repeat": None, "expanded": True,
     "subtasks": []},
    {"id": "p165c", "title": "Due today proof item", "due_date": d(0),
     "due_time": "17:45", "done": False, "notified": True,
     "list": "Work", "priority": 0, "flagged": True,
     "notes": "", "tags": ["home"], "repeat": None, "expanded": True,
     "subtasks": []},
    {"id": "p165d", "title": "Completed proof item", "due_date": d(-2),
     "due_time": "10:00", "done": True, "notified": True,
     "list": "Work", "priority": 0, "flagged": False,
     "notes": "", "tags": [], "repeat": None, "expanded": True,
     "subtasks": []},
]
home = os.environ["HOME"]
json.dump({"lists": [{"name": "Reminders", "colour": "blue"},
                     {"name": "Work", "colour": "orange"}],
           "items": items},
          open(os.path.join(home, ".local/share/markhor/reminders.json"), "w"))
print("V165_SEED_OK items=4 lists=2")
PYEOF

Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() {
    WID=$(xdotool search --class markhor-reminders | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --name "^Reminders$" | head -1)
    [ -n "$WID" ] || fail "reminders window not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
shot() { sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }
wait_log() {
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}
# Dock top at default tokens on 720: 720-(48+16+10)-6.
DOCK_TOP=640

check_lines() { # $1 tag $2 font_x10 $3 win_w $4 form_min $5 form_max
    python3 - "$TMPDIR/reminders.log" "$1" "$2" "$3" "$4" "$5" "$WX" "$WY" "$WW" "$WH" <<'PYEOF' || fail "label-fit geometry ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("REMINDERS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no REMINDERS_LINES font=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]; tag = sys.argv[2]
wx, wy, ww, wh = (int(sys.argv[i]) for i in range(7, 11))
assert (m["w"], m["h"]) == (ww, wh), (m, ww, wh)
# No fixed label ellipsises: every measured slack >= 0.
assert m["min_slack"] >= 0, m
assert m["tile_slack"] >= 0, m
assert int(sys.argv[5]) <= m["form_h"] <= int(sys.argv[6]), m
# Date field wider than the old 120 at every size so
# YYYY-MM-DD fits whole; Add clear of the Dock band.
assert m["date_w"] > 120, m
dock_top = 640
assert wy + wh <= dock_top - 12, (wy, wh)
assert wy + m["add_bottom"] <= dock_top - 12, m
assert m["bottom_gap"] == 14, m
if m["font_size_x10"] == 170 and ww == 900:
    # Large text: sidebar widened, tile inset yielded,
    # worst-case buttons/fields widened, form unstacked.
    assert m["sw"] > 252 and m["tile_inset"] == 8, m
    assert m["add_list_w"] > 82 and m["repeat_w"] > 150, m
    assert m["prio_w"] > 170 and m["subtask_btn_w"] > 110, m
    assert m["time_w"] > 76 and m["form_h"] == 268, m
if ww == 640:
    # Narrow: rows stacked, form grew upward.
    assert m["form_h"] > 268, m
print("GUI_REMINDERS_LABELS_OK %s win=%d,%d %dx%d sw=%d tile=%d/%d "
      "form_h=%d pw=%d min_slack=%d tile_slack=%d add_bottom_abs=%d"
      % (tag, wx, wy, ww, wh, m["sw"], m["tile_w"], m["tile_inset"],
         m["form_h"], m["pw"], m["min_slack"], m["tile_slack"],
         wy + m["add_bottom"]))
PYEOF
}
log_vars() { # export geometry vars from the last REMINDERS_LINES
    eval "$(python3 - "$TMPDIR/reminders.log" <<'PYEOF'
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("REMINDERS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
m = rows[-1]
for k in ("px", "pw", "form_h", "tile_w", "add_x", "add_y", "add_w",
          "repeat_x", "repeat_y", "prio_y", "flag_x", "flag_y"):
    print("L_%s=%d" % (k.upper(), m[k]))
PYEOF
)"
}
start_reminders() { # $1 geometry-or--
    : > "$TMPDIR/reminders.log"
    if [ "$1" = "-" ]; then
        markhor-reminders >"$TMPDIR/reminders.log" 2>&1 &
    else
        MARKHOR_REMINDERS_GEOMETRY="$1" markhor-reminders >"$TMPDIR/reminders.log" 2>&1 &
    fi
    APP_PID=$!
    wait_log "$TMPDIR/reminders.log" "REMINDERS_READY" "reminders did not start"
    sleep 1
    win_xy
    log_vars
}
add_via_click() { # $1 title
    xdotool windowactivate --sync "$WID" 2>/dev/null || true
    click_rel $((L_PX + 60)) $((WH - L_FORM_H + 38)) 1
    xdotool type "$1"; sleep 1
    _ay=$((WY + L_ADD_Y + 13))
    [ "$_ay" -lt "$DOCK_TOP" ] || fail "Add click point $_ay under Dock top $DOCK_TOP"
    click_rel $((L_ADD_X + L_ADD_W / 2)) $((L_ADD_Y + 13)) 1
    grep -q "$1" "$HOME/.local/share/markhor/reminders.json" \
        || fail "Add click did not save $1"
    echo "GUI_REMINDERS_ADD_CLICK_OK title=$1 click_y_abs=$_ay dock_top=$DOCK_TOP saved=1"
    log_vars
}

# Light, default text size, 720p + Add click.
rm -f "$CFG/metrics.toml"
start_session light
start_reminders -
check_lines light 110 900 268 268
shot light-reminders.png
add_via_click "Proof165 added task"
check_lines light-added 110 900 268 268
shot light-reminders-added.png
stop_app

# Light, font_size 17 + edit state worst-case labels.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_reminders -
check_lines large 170 900 268 268
shot light-reminders-large.png
# Scheduled tile (second tile), then its first row
# loads the monthly/every-12/medium/flagged item.
click_rel $((14 + L_TILE_W + 10 + L_TILE_W / 2)) 88 1
click_rel $((L_PX + 120)) 68 1
log_vars
check_lines large-edit 170 900 268 268
shot light-reminders-large-edit.png
# Update click: status lands beside Delete/New.
click_rel $((L_ADD_X + L_ADD_W / 2)) $((L_ADD_Y + 13)) 1
log_vars
check_lines large-updated 170 900 268 268
stop_app

# Light, font_size 17, narrow 640 window + Add click.
start_reminders 110,56,640,572
check_lines narrow-large 170 640 400 500
shot light-reminders-narrow-large.png
add_via_click "Proof165 narrow task"
check_lines narrow-large-added 170 640 400 500
stop_app

# Light, default text size, narrow 640 window.
rm -f "$CFG/metrics.toml"
start_reminders 110,56,640,572
check_lines narrow 110 640 300 400
shot light-reminders-narrow.png
stop_app
stop_session

# Dark, default + font_size 17.
start_session dark
start_reminders -
check_lines dark 110 900 268 268
shot dark-reminders.png
stop_app
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_reminders -
check_lines dark-large 170 900 268 268
shot dark-reminders-large.png
stop_app
rm -f "$CFG/metrics.toml"
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.165/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V165_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V165_PROOF_OK"
