#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v209-proof.sh — v0.0.209 proof. Contacts
# narrow: the sidebar was fixed 292, so at
# narrow 480 the editor pane was ew=132: the
# label column collapsed to col=0 (all
# fourteen field labels invisible), the
# heading ellipsised at max_w=64 ("Ad...") and
# the footer buttons shrank to 17/21/38/32
# dots (16/22/38/32 at font_size 17). Now
# contacts_sidebar_min_width (120) +
# contacts_editor_min_width (304) shrink the
# sidebar 1:1 below the editor reserve
# (sw=120, ex=148, ew=304 at 480; exact
# sw=292 at w >= 652, wide 980 exact
# ex=320, ew=632), restoring the label
# column (col=110 default / 125 font17),
# heading max_w=236 and real footer widths.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (Ada/Grace), light+dark,
# default + font_size 17, Contacts 980 wide +
# real resize to narrow 480, real narrow
# clicks: Grace's row in the shrunk sidebar,
# the first editor field (typed) and Save
# (CONTACTS_SAVE). CONTACTS_EMPTY / HEADING /
# LABEL_COL / FOOTER geometry is
# machine-checked at every capture.
# Captures docs/screenshots/v0.0.209/.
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
OUT=docs/screenshots/v0.0.209; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v209-home-$RUN_ID"
export TMPDIR="$PWD/target/v209-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
seed(){
python3 - <<'PYEOF'
import json,os
contacts=[{"id":"c-ada","first":"Ada","last":"Lovelace","phones":["555-0102"],"emails":["ada@example.com"],"address":"12 Analytical Way","birthday":"1815-12-10","org":"Analytical Engines","notes":"First programmer"},
{"id":"c-grace","first":"Grace","last":"Hopper","phones":["555-0103"],"emails":[],"address":"","birthday":"","org":"","notes":""}]
json.dump({"groups":[],"sort":"first","contacts":contacts},open(os.path.join(os.environ["HOME"],".local/share/markhor/contacts.json"),"w"))
PYEOF
}
fail(){ echo "V209_FAIL $1"; tail -20 "$TMPDIR/contacts.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-contacts | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
check_geom(){ # $1 tag $2 mode exact|bounded $3 font default|large
  python3 - "$TMPDIR/contacts.log" "$1" "$2" "$3" <<'PYEOF' || fail "geom $1"
import re,sys
mode,font=sys.argv[3],sys.argv[4]
def last(prefix):
    rows=[]
    for l in open(sys.argv[1],errors="replace"):
        if l.startswith(prefix+" "):
            rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
    assert rows,"no "+prefix
    return rows[-1]
e=last("CONTACTS_EMPTY"); hd=last("CONTACTS_HEADING")
lc=last("CONTACTS_LABEL_COL"); ft=last("CONTACTS_FOOTER")
col=110 if font=="default" else 125
if mode=="exact":
    assert (e["ex"],e["ew"])==(320,632),e
    assert hd["max_w"]==564,hd
    assert (lc["col"],lc["field_w"])==(col,632-col),lc
    assert ft["total"]==ft["natural"],ft
else:
    assert (e["ex"],e["ew"])==(148,304),e
    assert hd["max_w"]==236,hd
    # Labels visible again (was col=0), field
    # keeps a real width, footer buttons are
    # real hit widths ending at the pane edge.
    assert (lc["col"],lc["field_w"])==(col,304-col),lc
    assert lc["label_max"]>=98,lc
    assert min(ft["w0"],ft["w1"],ft["w2"],ft["w3"])>=40,ft
    assert ft["right"]==452,ft
print("GUI_CONTACTS_NARROW_OK %s mode=%s ex=%d ew=%d heading_max=%d col=%d label_max=%d field_w=%d footer=%d/%d/%d/%d"
      %(sys.argv[2],mode,e["ex"],e["ew"],hd["max_w"],lc["col"],
        lc["label_max"],lc["field_w"],ft["w0"],ft["w1"],ft["w2"],ft["w3"]))
PYEOF
}
run_case(){ # mode metrics tag narrow_shot(plain|save)
  TAG=$3; NARROW_SHOT=$4
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  seed
  start_session "$1"
  : > "$TMPDIR/contacts.log"
  MARKHOR_CONTACTS_GEOMETRY=150,40,980,620 markhor-contacts >"$TMPDIR/contacts.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/contacts.log" "CONTACTS_READY" ready
  wait_log "$TMPDIR/contacts.log" "CONTACTS_LABEL_COL" lines; sleep 1.5; win_xy
  shot "contacts-$TAG-wide.png"
  check_geom "contacts-$TAG" exact "$2"
  xdotool windowsize "$WID" 480 620; sleep 1.5; win_xy
  check_geom "contacts-$TAG-narrow" bounded "$2"
  if [ "$NARROW_SHOT" = plain ]; then shot "contacts-$TAG-narrow.png"; fi
  # Real narrow clicks: Grace's row in the
  # shrunk sidebar, the first editor field
  # (typed) and Save.
  click_rel 60 177 1; win_xy
  if [ "$2" = large ]; then FX=340; else FX=330; fi
  click_rel "$FX" 89 1; win_xy
  xdotool type --delay 5 "X"; sleep 1
  click_rel 172 577 1.5; win_xy
  grep -q "CONTACTS_SAVE" "$TMPDIR/contacts.log" || fail "save click $TAG"
  if [ "$NARROW_SHOT" = save ]; then shot "contacts-$TAG-narrow-save.png"; fi
  echo "GUI_CONTACTS_CLICKS_OK $TAG"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
# 8 screenshots: wide+narrow for light/dark x
# default/font17 (two narrow shots are taken
# after the typed-field Save click).
run_case light default light save
run_case light large light-large plain
run_case dark large dark-large save
run_case dark default dark plain
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.209/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V209_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V209_PROOF_OK
