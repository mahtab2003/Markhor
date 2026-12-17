#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v204-proof.sh — v0.0.204 proof. markhor-notes
# format toolbar at narrow 480: the fixed
# 300 px sidebar left ew=124 and the 8
# format buttons shrank to 3-13 px (every
# label "...", B/I hits 3-4 px). Now the
# notes_editor_min_width (304) reserve
# shrinks the sidebar 1:1 below 660 to the
# notes_sidebar_min_width floor (120 at
# 480), so ew=304 and the buttons keep
# real hit widths (15,15,43,47,35,31,25,37
# default); exact at 980 (sw=300, ew=624,
# total 610).
#
# Deterministic gate: GUI under Xvfb
# 1280x720, seeded scratch HOME (long note
# title), light+dark, default +
# font_size 17, Notes 980 wide + real
# resize to narrow 480, real narrow clicks
# on B, Pin and Export (centres computed
# from the logged bounded widths).
# NOTES_TOOLBAR geometry is machine-checked
# at every capture. Captures
# docs/screenshots/v0.0.204/. PID-scoped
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
OUT=docs/screenshots/v0.0.204; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v204-home-$RUN_ID"
export TMPDIR="$PWD/target/v204-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor/notes" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
fail(){ echo "V204_FAIL $1"; tail -20 "$TMPDIR/notes.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-notes | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Centre x of toolbar button $1 from the last
# logged NOTES_TOOLBAR bounded widths.
centre(){ python3 - "$TMPDIR/notes.log" "$1" <<'PYEOF'
import re,sys
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("NOTES_TOOLBAR "):
        d=dict(re.findall(r"(\w+)=([-\w,]+)",l)); rows.append(d)
m=rows[-1]; widths=[int(x) for x in m["widths"].split(",")]
bx=int(m["sw"])+28
for i in range(int(sys.argv[2])):
    bx+=widths[i]+8
print(bx+widths[int(sys.argv[2])]//2)
PYEOF
}

check_geom(){ # $1 tag $2 mode exact|exact-large|bounded|bounded-large
  python3 - "$TMPDIR/notes.log" "$1" "$2" <<'PYEOF' || fail "geom $1"
import re,sys
mode=sys.argv[3]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("NOTES_TOOLBAR "):
        d=dict(re.findall(r"(\w+)=([-\w,]+)",l)); rows.append(d)
assert rows,"no NOTES_TOOLBAR"
m=rows[-1]
sw,ew,total=int(m["sw"]),int(m["ew"]),int(m["total"])
widths=[int(x) for x in m["widths"].split(",")]
w=sw+56+ew
if mode=="exact":
    assert (w,sw,ew,total,widths)==(980,300,624,610,[34,34,94,104,78,70,58,82]),m
elif mode=="exact-large":
    assert (w,sw,ew,total)==(980,300,624,624),m
    assert min(widths)>=20,m
elif mode=="bounded":
    assert (w,sw,ew,total,widths)==(480,120,304,304,[15,15,43,47,35,31,25,37]),m
else:
    assert (w,sw,ew,total)==(480,120,304,304),m
    assert min(widths)>=8,m
# No overlap, nothing past the right inset,
# every button present with a real hit width.
assert len(widths)==8 and all(v>0 for v in widths),m
assert sum(widths)+8*7==total and total<=ew,m
bx=sw+28
for wd in widths:
    assert bx+wd<=w-28,m
    bx+=wd+8
print("GUI_NOTES_TOOLBAR_OK %s mode=%s w=%d sw=%d ew=%d total=%d widths=%s"%(sys.argv[2],mode,w,sw,ew,total,widths))
PYEOF
}
seed(){ rm -rf "$HOME/.local/share/markhor/notes" "$HOME/Documents"/*.md
  mkdir -p "$HOME/.local/share/markhor/notes"
  printf '# Quarterly Planning And Regional Operations Review 2026\n\nA long line of note text that must wrap inside the narrow editor pane while the format toolbar keeps real hit widths.\n\n- [ ] First checklist item for the review\n' > "$HOME/.local/share/markhor/notes/quarterly-planning-review.md"
  printf '# Shopping List For The Weekend Market Run\n\nEggs, milk, bread and coffee for Saturday morning.\n' > "$HOME/.local/share/markhor/notes/shopping-list.md"; }
run_case(){ # mode metrics tag shotset
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  seed
  start_session "$1"
  : > "$TMPDIR/notes.log"
  MARKHOR_NOTES_GEOMETRY=150,40,980,540 markhor-notes >"$TMPDIR/notes.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/notes.log" "NOTES_READY notes=2" ready; sleep 1; win_xy
  case "$4" in a|b|d) shot "notes-$3.png";; esac
  if [ "$2" = large ]; then check_geom "notes-$3" exact-large; else check_geom "notes-$3" exact; fi
  xdotool windowsize "$WID" 480 540; sleep 1.5; win_xy
  if [ "$2" = large ]; then check_geom "notes-$3-narrow" bounded-large; else check_geom "notes-$3-narrow" bounded; fi
  case "$4" in b|c) shot "notes-$3-narrow.png";; esac
  # Real narrow click on B (was a 3-4 px hit).
  click_rel "$(centre 0)" 27 1; win_xy
  case "$4" in a) shot "notes-$3-narrow-bold.png";; esac
  # Real narrow click on Pin.
  click_rel "$(centre 6)" 27 1; win_xy
  grep -q "NOTES_PIN .* pinned=true" "$TMPDIR/notes.log" || fail "pin click $3"
  case "$4" in d) shot "notes-$3-narrow-pin.png";; esac
  # Real narrow click on Export (rightmost
  # button, ends at w-28); export also saves,
  # so the bold markers must be on disk.
  click_rel "$(centre 7)" 27 1; win_xy
  grep -q "NOTES_EXPORT rel=" "$TMPDIR/notes.log" || fail "export click $3"
  grep -q '\*\*' "$HOME"/Documents/*.md || fail "bold click $3"
  case "$4" in c) shot "notes-$3-narrow-export.png";; esac
  echo "GUI_NOTES_CLICKS_OK $3"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
run_case light default light a
run_case light large light-large b
run_case dark large dark-large c
run_case dark default dark d
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.204/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V204_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V204_PROOF_OK
