#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v222-proof.sh — toolbar_padding / toolbar_gap were
# documented in docs/CUSTOMISATION.md and shipped in
# every theme but consumed by no crate: editing them
# changed nothing. They now drive the Files toolbar
# (defaults aligned to the measured spacing_lg 16 /
# spacing_md 12 geometry, so default rendering is
# exact) and are Theme Editor sliders in Settings.
# This proof runs the REAL markhor-files under Xvfb with
# a temp HOME:
# (1) default tokens: FILES_TEXT toolbar_pad=16
#     toolbar_gap=12, view_x0=608 view_end=964
#     row2_end=688 at 980 wide (v0.0.203 exact);
# (2) rewriting metrics.toml live to padding 28 /
#     gap 20 moves the same running window to
#     view_x0=572 view_end=952 row2_end=724;
# (3) narrow 480 with the custom tokens still
#     bounds inside w-28 with the breadcrumb
#     reserve honoured.
# Screenshots docs/screenshots/v0.0.222/.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build -p markhor-x11 --example ovdump 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.222; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v222-home-$RUN_ID"
export TMPDIR="$PWD/target/v222-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
LONGDIR="$HOME/Documents/Quarterly Planning And Regional Operations Archive 2026"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'view = "list"\n' > "$HOME/.config/markhor/files-ui.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V222_FAIL $1"; tail -20 "$TMPDIR/files.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
mkdir -p "$LONGDIR"
for f in "annual-budget-reconciliation-final-version.xlsx" "customer-onboarding-checklist-and-handover-notes.txt" "photograph-of-the-new-office-opening-ceremony.png" "regional-operations-review-presentation-deck.pptx"; do printf 'seed\n' > "$LONGDIR/$f"; done
markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!
i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session
sleep 2
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-files | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
check_geom(){ # $1 tag $2 mode default|custom|custom-narrow
  python3 - "$TMPDIR/files.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("FILES_TEXT "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no FILES_TEXT"
m=rows[-1]
vw=[m["view_w%d"%i] for i in range(4)]
if mode=="default":
    assert (m["toolbar_pad"],m["toolbar_gap"],m["w"],m["view_x0"],m["view_end"],m["row2_end"],vw)==(16,12,980,608,964,688,[80,80,80,80]),m
elif mode=="custom":
    assert (m["toolbar_pad"],m["toolbar_gap"],m["w"],m["view_x0"],m["view_end"],m["row2_end"],vw)==(28,20,980,572,952,724,[80,80,80,80]),m
else:
    assert (m["toolbar_pad"],m["toolbar_gap"],m["w"],m["view_end"],m["row2_end"])==(28,20,480,452,452),m
    assert m["crumb_avail_w"]>=64 and all(v>0 for v in vw),m
print("GUI_FILES_TOOLBAR_TOKENS_OK %s mode=%s pad=%d gap=%d w=%d view_x0=%d view_end=%d row2_end=%d"%(sys.argv[2],mode,m["toolbar_pad"],m["toolbar_gap"],m["w"],m["view_x0"],m["view_end"],m["row2_end"]))
PYEOF
}
: > "$TMPDIR/files.log"
MARKHOR_FILES_GEOMETRY=150,40,980,540 markhor-files "$HOME/Documents" >"$TMPDIR/files.log" 2>&1 & APP_PID=$!
wait_log "$TMPDIR/files.log" "FILES_READY" ready; sleep 1; win_xy
xdotool mousemove $(($WX + 320)) $(($WY + 165)) click --repeat 2 --delay 120 1; sleep 1.5; win_xy
grep -q "Quarterly Planning" "$TMPDIR/files.log" || fail "enter folder"
xdotool mousemove $(($WX + 320)) $(($WY + 165)) click 1; sleep 1; win_xy
grep -q "FILES_SELECT" "$TMPDIR/files.log" || fail "select"
check_geom default default
shot "files-toolbar-default.png"
echo "V222_CASE1_OK default pad=16 gap=12 exact"

# Live rewrite: same running window must move.
sleep 1
printf 'toolbar_padding = 28\ntoolbar_gap = 20\n' > "$CFG/metrics.toml"
wait_log "$TMPDIR/files.log" "toolbar_pad=28" "live reload"
sleep 1; win_xy
kill -0 "$APP_PID" 2>/dev/null || fail "files died on live rewrite"
check_geom custom custom
shot "files-toolbar-custom.png"
echo "V222_CASE2_OK live pad=28 gap=20"

xdotool windowsize "$WID" 480 540; sleep 1.5; win_xy
check_geom custom-narrow custom-narrow
shot "files-toolbar-custom-narrow.png"
echo "V222_CASE3_OK narrow bounded inside w-28"

kill_pid "$APP_PID"; APP_PID=""; sleep 1
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import hashlib,glob
files=sorted(glob.glob("docs/screenshots/v0.0.222/*.png"))
assert len(files)==3,files
hashes=[hashlib.md5(open(f,"rb").read()).hexdigest() for f in files]
assert len(set(hashes))==3,hashes
print("V222_SHOTS_OK",files)
PYEOF
echo "V222_PROOF_OK cases=3"
