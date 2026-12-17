#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v203-proof.sh — v0.0.203 proof. markhor-files
# toolbar bounded pass: at narrow 480 the
# view switcher painted under the sidebar
# (view_x0=108) and over back/forward/
# breadcrumb (crumb width 0), row-2 Add Tag
# ran 86 px past the edge and Move to Trash
# was not painted. Now back/forward plus the
# files_toolbar_crumb_min_width (64)
# breadcrumb reserve, the view buttons shrink
# proportionally right of the crumbs
# (19/19/18/18 at 480) and row 2 shrinks into
# w-tx-spacing_lg (52/51/64/55, Move to Trash
# always painted); exact at 980 (view_x0 608
# default / 571 large).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (long folder
# + file names), light+dark, default +
# font_size 17, Files 980 wide + real resize
# to narrow 480, real narrow clicks on Icons,
# Add Tag, Move to Trash and Back.
# FILES_TEXT geometry is machine-checked at
# every capture. Captures
# docs/screenshots/v0.0.203/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build -p markhor-x11 --example ovdump 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.203; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v203-home-$RUN_ID"
export TMPDIR="$PWD/target/v203-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
LONGDIR="$HOME/Documents/Quarterly Planning And Regional Operations Archive 2026"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V203_FAIL $1"; tail -20 "$TMPDIR/files.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-files | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }

check_geom(){ # $1 tag $2 mode exact|exact-large|bounded|bounded-large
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
row2=[m["new_folder_btn_w"],m["favourite_btn_w"],m["tag_btn_w"],m["move_btn_w"]]
if mode=="exact":
    assert (m["w"],m["view_x0"],m["crumb_avail_w"],vw,m["view_end"],row2,m["row2_end"],m["search_w"])==(980,608,318,[80,80,80,80],964,[104,104,128,110],688,150),m
elif mode=="exact-large":
    assert (m["w"],m["view_x0"],m["crumb_avail_w"],m["view_end"],row2,m["row2_end"],m["search_w"])==(980,571,281,964,[125,127,128,151],773,150),m
    assert vw[2]==106 and vw[3]==91,m
elif mode=="bounded":
    assert (m["w"],m["view_x0"],m["crumb_avail_w"],vw,m["view_end"],row2,m["row2_end"],m["search_w"])==(480,354,64,[19,19,18,18],464,[52,51,64,55],464,0),m
else:
    assert (m["w"],m["view_x0"],m["crumb_avail_w"],m["view_end"],row2,m["row2_end"],m["search_w"])==(480,354,64,464,[52,53,53,64],464,0),m
    assert sum(vw)==74,m
# No overlap: crumbs reserve honoured, view row and
# row 2 inside w-16, every control present.
assert m["crumb_min_w"]==64 and m["crumb_avail_w"]>=64,m
assert m["view_x0"]>=282+64,m
assert m["view_end"]<=m["w"]-16 and m["row2_end"]<=m["w"]-16,m
assert all(v>0 for v in vw+row2),m
print("GUI_FILES_TOOLBAR_OK %s mode=%s w=%d view_x0=%d crumb=%d view_ws=%s row2=%s row2_end=%d"%(sys.argv[2],mode,m["w"],m["view_x0"],m["crumb_avail_w"],vw,row2,m["row2_end"]))
PYEOF
}
seed(){ rm -rf "$HOME/.local/share/Trash" "$HOME/.local/share/markhor/files.json"; mkdir -p "$LONGDIR"
  for f in "annual-budget-reconciliation-final-version.xlsx" "customer-onboarding-checklist-and-handover-notes.txt" "photograph-of-the-new-office-opening-ceremony.png" "regional-operations-review-presentation-deck.pptx"; do printf 'seed\n' > "$LONGDIR/$f"; done
  printf 'view = "list"\n' > "$CFG/files-ui.toml"; }
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  seed
  start_session "$1"
  : > "$TMPDIR/files.log"
  MARKHOR_FILES_GEOMETRY=150,40,980,540 markhor-files "$HOME/Documents" >"$TMPDIR/files.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/files.log" "FILES_READY" ready; sleep 1; win_xy
  # Real double-click into the long folder (pushes
  # back history), then select the first file.
  xdotool mousemove $(($WX + 320)) $(($WY + 165)) click --repeat 2 --delay 120 1; sleep 1.5; win_xy
  grep -q "Quarterly Planning" "$TMPDIR/files.log" || fail "enter folder $3"
  click_rel 320 165 1; win_xy
  grep -q "FILES_SELECT" "$TMPDIR/files.log" || fail "select $3"
  case "$4" in a|b|d) shot "files-$3.png";; esac
  if [ "$2" = large ]; then check_geom "files-$3" exact-large; else check_geom "files-$3" exact; fi
  xdotool windowsize "$WID" 480 540; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "files-$3-narrow" bounded-large; else check_geom "files-$3-narrow" bounded; fi
  case "$4" in b|c) shot "files-$3-narrow.png";; esac
  # Real click on narrow Icons (354..373).
  click_rel 362 22 1; win_xy
  grep -q "FILES_VIEW mode=icon" "$TMPDIR/files.log" || fail "icons click $3"
  case "$4" in a) shot "files-$3-narrow-icons.png";; esac
  # Real click on narrow Add Tag.
  if [ "$2" = large ]; then click_rel 361 61 1; else click_rel 365 61 1; fi
  win_xy
  grep -q "FILES_TAG path=" "$TMPDIR/files.log" || fail "add tag click $3"
  case "$4" in c) shot "files-$3-narrow-tag.png";; esac
  # Real click on narrow Move to Trash (was
  # unpainted/unreachable before v0.0.203).
  if [ "$2" = large ]; then click_rel 432 61 1; else click_rel 436 61 1; fi
  win_xy
  grep -q "FILES_TRASHED" "$TMPDIR/files.log" || fail "move to trash click $3"
  # Real click on narrow Back returns to Documents.
  click_rel 221 22 1; win_xy
  grep -q "FILES_BACK" "$TMPDIR/files.log" || fail "back click $3"
  case "$4" in d) shot "files-$3-narrow-back.png";; esac
  echo "GUI_FILES_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.203/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V203_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V203_PROOF_OK
