#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v208-proof.sh — v0.0.208 proof. Fonts narrow:
# the sidebar was fixed 250, so at narrow 480
# the preview pane was pw=178 and the install
# row's path field collapsed to field_w=0
# (invisible, zero-width hit — unreachable)
# with Validate/Install Font/Remove ellipsised
# at 43/54/57 (46/61/47 at font_size 17). Now
# fonts_sidebar_min_width (120) +
# fonts_preview_min_width (308) shrink the
# sidebar 1:1 below the reserve (sw=120,
# px=148, pw=308 at 480; exact sw=250 at
# w >= 610) and fonts_install_field_min_width
# (96) keeps the field a real natural width
# in the bounded install row (field_w=69 at
# narrow default, row ends at the pane edge;
# wide 920 exact px=278 pw=618 field_w=298).
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (families from
# fontconfig), light+dark, default +
# font_size 17, Fonts 920 wide + real resize
# to narrow 480, real narrow clicks: a family
# row in the shrunk sidebar, the install
# field (typed a real font path) and Validate
# (FONTS_VALIDATE_OK). FONTS_EMPTY geometry
# is machine-checked at every capture.
# Captures docs/screenshots/v0.0.208/.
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
OUT=docs/screenshots/v0.0.208; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v208-home-$RUN_ID"
export TMPDIR="$PWD/target/v208-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
FONT_PATH=$(find /usr/share/fonts -name 'DejaVuSans.ttf' 2>/dev/null | head -1)
[ -n "$FONT_PATH" ] || FONT_PATH=$(find /usr/share/fonts -name '*.ttf' 2>/dev/null | head -1)
[ -n "$FONT_PATH" ] || { echo "V208_FAIL no system ttf to validate"; exit 1; }
fail(){ echo "V208_FAIL $1"; tail -20 "$TMPDIR/fonts.log" 2>/dev/null||true; exit 1; }
kill_pid(){ [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup(){ kill_pid "${APP_PID:-}"; if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; fi; sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"; rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null||true; }
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 & _XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session(){ printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"; : > "$TMPDIR/session.log"; markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!; i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done; grep -q SESSION_STARTED "$TMPDIR/session.log" || fail session; sleep 2; }
stop_session(){ if [ -n "${SES_PID:-}" ]; then for c in $(pgrep -P "$SES_PID" 2>/dev/null||true); do kill_pid "$c"; done; kill_pid "$SES_PID"; SES_PID=""; fi; sleep 1; }
win_xy(){ i=0; WID=""; while [ $i -lt 20 ]; do WID=$(xdotool search --class markhor-fonts | head -1); [ -n "$WID" ] && break; sleep 0.5; i=$((i+1)); done; [ -n "$WID" ] || fail "no window"; WX=$(xwininfo -id "$WID"|awk '/Absolute upper-left X/{print $4}'); WY=$(xwininfo -id "$WID"|awk '/Absolute upper-left Y/{print $4}'); WW=$(xwininfo -id "$WID"|awk '/Width:/{print $2}'); echo "WIN $WX $WY $WW"; }
shot(){ sh scripts/ov-capture.sh "$OUT/$1" 1280 720 || fail "shot $1"; }
wait_log(){ i=0; while [ $i -lt 90 ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 0.5; i=$((i+1)); done; fail "$3"; }
click_rel(){ xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
# Centre of a logged install-row element:
# $1 = field|validate|install|remove.
centre(){ python3 - "$TMPDIR/fonts.log" "$1" <<'PYEOF'
import re,sys
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("FONTS_EMPTY "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
m=rows[-1]
k=sys.argv[2]
print(m[k+"_x"]+m[k+"_w"]//2, 560-103+13)
PYEOF
}
check_geom(){ # $1 tag $2 mode exact|bounded $3 font default|large
  python3 - "$TMPDIR/fonts.log" "$1" "$2" "$3" <<'PYEOF' || fail "geom $1"
import re,sys
mode,font=sys.argv[3],sys.argv[4]
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("FONTS_EMPTY "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
assert rows,"no FONTS_EMPTY"
m=rows[-1]
if mode=="exact":
    assert (m["px"],m["pw"])==(278,618),m
    if font=="default":
        assert (m["field_w"],m["validate_w"],m["install_w"],m["remove_w"])==(298,84,104,108),m
    else:
        assert m["field_w"]>=200,m
else:
    assert (m["px"],m["pw"])==(148,308),m
    # The field is a real clickable width (was
    # 0), every button keeps a real hit width,
    # and the row ends at the pane edge.
    assert m["field_w"]>=60,m
    assert m["validate_w"]>=48 and m["install_w"]>=48 and m["remove_w"]>=48,m
    if font=="default":
        assert (m["field_w"],m["validate_w"],m["install_w"],m["remove_w"])==(69,60,76,79),m
    assert m["remove_x"]+m["remove_w"]==m["px"]+m["pw"],m
    assert m["slider_x"]+m["slider_w"]==m["px"]+m["pw"],m
print("GUI_FONTS_NARROW_OK %s mode=%s px=%d pw=%d field_w=%d validate_w=%d install_w=%d remove_w=%d slider_w=%d"
      %(sys.argv[2],mode,m["px"],m["pw"],m["field_w"],m["validate_w"],
        m["install_w"],m["remove_w"],m["slider_w"]))
PYEOF
}
run_case(){ # mode metrics tag narrow_shot(plain|validate)
  TAG=$3; NARROW_SHOT=$4
  if [ "$2" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$1"
  : > "$TMPDIR/fonts.log"
  MARKHOR_FONTS_GEOMETRY=150,40,920,560 markhor-fonts >"$TMPDIR/fonts.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/fonts.log" "FONTS_READY" ready
  wait_log "$TMPDIR/fonts.log" "FONTS_EMPTY" lines; sleep 1.5; win_xy
  shot "fonts-$TAG-wide.png"
  check_geom "fonts-$TAG" exact "$2"
  xdotool windowsize "$WID" 480 560; sleep 1.5; win_xy
  check_geom "fonts-$TAG-narrow" bounded "$2"
  if [ "$NARROW_SHOT" = plain ]; then shot "fonts-$TAG-narrow.png"; fi
  # Real narrow clicks: second family row in
  # the shrunk sidebar, then the restored
  # install field (typed) + Validate.
  click_rel 60 208 1; win_xy
  set -- $(centre field); click_rel "$1" "$2" 1; win_xy
  xdotool type --delay 2 "$FONT_PATH"; sleep 1
  set -- $(centre validate); click_rel "$1" "$2" 1.5; win_xy
  grep -q "FONTS_VALIDATE_OK" "$TMPDIR/fonts.log" || fail "validate click $TAG"
  if [ "$NARROW_SHOT" = validate ]; then shot "fonts-$TAG-narrow-validate.png"; fi
  echo "GUI_FONTS_CLICKS_OK $TAG"
  kill_pid "$APP_PID"; APP_PID=""; sleep 1; stop_session
}
# 8 screenshots: wide+narrow for light/dark x
# default/font17 (two narrow shots are taken
# after the typed-field Validate click).
run_case light default light validate
run_case light large light-large plain
run_case dark large dark-large validate
run_case dark default dark plain
python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob,hashlib
files=sorted(glob.glob("docs/screenshots/v0.0.208/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V208_SHOTS_OK",len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V208_PROOF_OK
