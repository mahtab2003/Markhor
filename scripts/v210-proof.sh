#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v210-proof.sh — v0.0.210 proof. Fonts
# Collections heading: the collection rows
# were fixed at y=42 under the heading at
# y=14, so at font_size 17 the All Fonts
# pill (top y=38) sliced the heading glyph
# bottoms (ink rel 21..37+ cut at 38;
# default ink 19..29, 8 px clear). Now
# fonts_collections_top (42) is bounded
# below by the heading line height
# (font_size x line_height_factor) plus
# spacing_sm and the pill offset: default
# coll_top=42/list_top=178 exact, font17
# coll_top=49 (pill top 45)/list_top=185.
#
# Deterministic gate: GUI under Xvfb 1280x720,
# seeded scratch HOME (families from
# fontconfig), light+dark, default +
# font_size 17, Fonts 920 wide + real resize
# to narrow 480, real clicks: User Fonts
# then All Fonts collection rows at the
# shifted top (pill position pixel-checked),
# a family row in the shrunk sidebar, the
# install field (typed a real font path)
# and Validate (FONTS_VALIDATE_OK).
# FONTS_EMPTY geometry (incl. coll_top /
# list_top) is machine-checked at every
# capture; the light wide shots are
# pixel-checked for heading ink clear of
# the pill. Captures
# docs/screenshots/v0.0.210/.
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
OUT=docs/screenshots/v0.0.210; mkdir -p "$OUT"; rm -f "$OUT"/*.png
. scripts/proof-common.sh
export HOME="$PWD/target/v210-home-$RUN_ID"
export TMPDIR="$PWD/target/v210-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" "$HOME/Videos" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"
FONT_PATH=$(find /usr/share/fonts -name 'DejaVuSans.ttf' 2>/dev/null | head -1)
[ -n "$FONT_PATH" ] || FONT_PATH=$(find /usr/share/fonts -name '*.ttf' 2>/dev/null | head -1)
[ -n "$FONT_PATH" ] || { echo "V210_FAIL no system ttf to validate"; exit 1; }
fail(){ echo "V210_FAIL $1"; tail -20 "$TMPDIR/fonts.log" 2>/dev/null||true; exit 1; }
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
# Logged coll_top / list_top from the last
# FONTS_EMPTY line.
tops(){ python3 - "$TMPDIR/fonts.log" <<'PYEOF'
import re,sys
rows=[]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("FONTS_EMPTY "):
        rows.append(dict((k,int(v)) for k,v in re.findall(r"(\w+)=(-?\d+)",l)))
m=rows[-1]
print(m["coll_top"], m["list_top"])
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
# Collections heading reserve: default exact
# 42/178, font17 shifted 49/185, both widths.
want=(42,178) if font=="default" else (49,185)
assert (m["coll_top"],m["list_top"])==want,m
if mode=="exact":
    assert (m["px"],m["pw"])==(278,618),m
    if font=="default":
        assert (m["field_w"],m["validate_w"],m["install_w"],m["remove_w"])==(298,84,104,108),m
    else:
        assert m["field_w"]>=200,m
else:
    assert (m["px"],m["pw"])==(148,308),m
    assert m["field_w"]>=60,m
    assert m["validate_w"]>=48 and m["install_w"]>=48 and m["remove_w"]>=48,m
    if font=="default":
        assert (m["field_w"],m["validate_w"],m["install_w"],m["remove_w"])==(69,60,76,79),m
    assert m["remove_x"]+m["remove_w"]==m["px"]+m["pw"],m
    assert m["slider_x"]+m["slider_w"]==m["px"]+m["pw"],m
print("GUI_FONTS_COLLECTIONS_OK %s mode=%s coll_top=%d list_top=%d px=%d pw=%d field_w=%d validate_w=%d install_w=%d remove_w=%d"
      %(sys.argv[2],mode,m["coll_top"],m["list_top"],m["px"],m["pw"],
        m["field_w"],m["validate_w"],m["install_w"],m["remove_w"]))
PYEOF
}
# Pixel-check the selection pill top (rel to
# window content top $WY) in a temp capture:
# $1 expected pill top rel, $2 tag.
check_pill(){ sh scripts/ov-capture.sh "$TMPDIR/pill.png" 1280 720 || fail "pill shot $2"
  python3 - "$TMPDIR/pill.png" "$WX" "$WY" "$1" "$2" <<'PYEOF' || fail "pill $2"
import sys
from PIL import Image
im=Image.open(sys.argv[1]).convert("RGB")
wx,wy,want=int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4])
rows=[y for y in range(wy,wy+220)
      if sum(1 for x in range(wx+20,wx+110)
             if im.getpixel((x,y))[2]>im.getpixel((x,y))[0]+30)>60]
assert rows,"no pill"
top=min(rows)-wy
assert abs(top-want)<=1,(top,want)
print("GUI_FONTS_PILL_OK %s pill_top=%d"%(sys.argv[5],top))
PYEOF
}
run_case(){ # mode metrics tag narrow_shot(plain|validate)
  MODE=$1; FONT=$2; TAG=$3; NARROW_SHOT=$4
  if [ "$FONT" = large ]; then printf 'font_size = 17.0\n' > "$CFG/metrics.toml"; else rm -f "$CFG/metrics.toml"; fi
  start_session "$MODE"
  : > "$TMPDIR/fonts.log"
  MARKHOR_FONTS_GEOMETRY=150,40,920,560 markhor-fonts >"$TMPDIR/fonts.log" 2>&1 & APP_PID=$!
  wait_log "$TMPDIR/fonts.log" "FONTS_READY" ready
  wait_log "$TMPDIR/fonts.log" "FONTS_EMPTY" lines; sleep 1.5; win_xy
  shot "fonts-$TAG-wide.png"
  check_geom "fonts-$TAG" exact "$FONT"
  # Real collection clicks at the (possibly
  # shifted) top: User Fonts row, then back
  # to All Fonts; pill top pixel-checked.
  set -- $(tops); COLL_TOP=$1; LIST_TOP=$2
  click_rel 60 $((COLL_TOP+30+9)) 1; win_xy
  check_pill $((COLL_TOP+26)) "$TAG-user"
  click_rel 60 $((COLL_TOP+9)) 1; win_xy
  check_pill $((COLL_TOP-4)) "$TAG-all"
  xdotool windowsize "$WID" 480 560; sleep 1.5; win_xy
  check_geom "fonts-$TAG-narrow" bounded "$FONT"
  if [ "$NARROW_SHOT" = plain ]; then shot "fonts-$TAG-narrow.png"; fi
  # Real narrow clicks: second family row in
  # the shrunk sidebar (below the shifted
  # list top), then the install field
  # (typed) + Validate.
  click_rel 60 $((LIST_TOP+30)) 1; win_xy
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
files=sorted(glob.glob("docs/screenshots/v0.0.210/*.png"))
assert len(files)==8,files
hashes={hashlib.md5(open(f,"rb").read()).hexdigest() for f in files}
assert len(hashes)==8,"duplicate screenshots"
print("V210_SHOTS_OK",len(files))
PYEOF
# Heading ink clear of the pill (light wide):
# default pill top rel 38 exact with ink
# ending above it; font17 pill top rel 45
# with a real gap below the heading ink.
python3 - <<'PYEOF' || fail "heading ink gap"
from PIL import Image
for name,want_pill in [("fonts-light-wide",38),
                       ("fonts-light-large-wide",45)]:
    im=Image.open("docs/screenshots/v0.0.210/%s.png"%name).convert("RGB")
    # Window content top is y=56 (geometry
    # 150,40 + titlebar), sidebar x 158..400.
    pill=[y for y in range(56,220)
          if sum(1 for x in range(170,330)
                 if im.getpixel((x,y))[2]>im.getpixel((x,y))[0]+30)>80]
    pill_top=min(pill)-56
    assert abs(pill_top-want_pill)<=1,(name,pill_top,want_pill)
    ink=[y for y in range(56,56+pill_top)
         if sum(1 for x in range(166,300)
                if sum(im.getpixel((x,y)))<500)>1]
    ink_bot=max(ink)-56
    gap=pill_top-1-ink_bot
    assert gap>=2,(name,ink_bot,pill_top,gap)
    print("GUI_FONTS_HEADING_GAP_OK %s ink_bot=%d pill_top=%d gap=%d"
          %(name,ink_bot,pill_top,gap))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo V210_PROOF_OK
