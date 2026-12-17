#!/bin/sh
# v241-proof.sh — remaining fixed-offset Settings
# switch sites ignore wrap extra (STATUS v0.0.240
# honest gap): Notifications DND/apps, Scrolling
# smooth, Lock Screen / Screen Saver
# require-password placed rows below at fixed offsets,
# so a label wrapping at narrow width / large text
# painted over the next row. Fix: those pages reflow
# sequentially — switch_row's returned wrap extra
# (v0.0.239 convention) shifts every row below, same
# pattern as v0.0.240. SETTINGS_FIXED_SWITCH logs
# measured pitch/extra/gap per page. States: light
# font20 (max UI text size) Lock Screen 800 (+ real
# Require-password click) / 640 / 480, Screen Saver /
# Notifications (seeded long app name) / Scrolling
# 480, font17 Lock Screen 480 regression, dark
# default Lock Screen 800. Comp-off (owner config).
# PREFIX=before- captures preserved pre-fix evidence
# (skips the fixed-switch log assertions).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.241; mkdir -p "$OUT"
PREFIX="${PREFIX:-}"
# before-*.png are the preserved pre-fix evidence.
if [ -z "$PREFIX" ]; then
    for f in "$OUT"/*.png; do
        case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
    done
fi
. scripts/proof-common.sh
export HOME="$PWD/target/v241-home-$RUN_ID"
export TMPDIR="$PWD/target/v241-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" \
  "$HOME/.local/share/markhor" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf '["Calendar Reminders and Alarms", "Mail"]\n' \
  > "$HOME/.local/share/markhor/notify-apps.json"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V241_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""
cleanup() {
    kill_pid "$APP_PID"
    if [ -n "$SES_PID" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$PREFIX$1')" || fail "capture $1"
}
win_geo() {
    WID=$(xdotool search --name "System Settings" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window System Settings not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
}
start_session() { # $1 mode $2 font(optional)
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\n' "$1" > "$CFG/theme.toml"
    if [ -n "${2:-}" ]; then printf 'font_size = %s\n' "$2" > "$CFG/metrics.toml";
    else rm -f "$CFG/metrics.toml"; fi
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 & SES_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SESSION_STARTED "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SESSION_STARTED "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    kill_pid "$APP_PID"; APP_PID=""
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
launch() { # $1 page
    : > "$TMPDIR/settings.log"
    markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do
        grep -q SETTINGS_VIEWPORT "$TMPDIR/settings.log" 2>/dev/null && break
        sleep 0.5; i=$((i+1)); done
    grep -q SETTINGS_VIEWPORT "$TMPDIR/settings.log" || fail "settings $1 start"
    sleep 2; win_geo
}
alive() { kill -0 "$APP_PID" 2>/dev/null || fail "settings died ($1)"; \
    grep -q panicked "$TMPDIR/settings.log" && fail "settings panicked ($1)"; true; }
resize_to() { # $1 width $2 label
    xdotool windowsize "$WID" "$1" 620; sleep 2; alive "$2"; win_geo
    [ "$WW" = "$1" ] || fail "$2 window width $WW != $1"
}

# Light font20: Lock Screen at 800/640/480, real
# Require-password click at 800 (default on -> off,
# persisted in lock.toml).
start_session light 20
launch lockscreen
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
shot light-font20-lockscreen-800.png
GEOM=$(grep "SETTINGS_HOST_GEOM page=lockscreen action=lockreqpw" "$TMPDIR/settings.log" | tail -1)
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
[ -n "$CX" ] && [ -n "$CY" ] || fail "no lockreqpw geometry"
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
alive "lockreqpw click"
grep -q "require_password = false" "$CFG/lock.toml" \
    || fail "click did not persist: $(cat "$CFG/lock.toml" 2>/dev/null)"
echo "GUI_LOCKREQ_PERSIST_OK"
resize_to 640 "font20 lock 640"
shot light-font20-lockscreen-640.png
resize_to 480 "font20 lock 480"
shot light-font20-lockscreen-480.png
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -4 || true
cp "$TMPDIR/settings.log" "$TMPDIR/lock.log"
kill_pid "$APP_PID"; APP_PID=""; sleep 1
for page in screen-saver notifications scrolling; do
    launch "$page"
    resize_to 480 "font20 $page 480"
    shot "light-font20-$page-480.png"
    grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
    cp "$TMPDIR/settings.log" "$TMPDIR/$page.log"
    kill_pid "$APP_PID"; APP_PID=""; sleep 1
done
stop_session
# Light font17 regression at 480.
start_session light 17
launch lockscreen
resize_to 480 "font17 lock 480"
shot light-font17-lockscreen-480.png
cp "$TMPDIR/settings.log" "$TMPDIR/lock17.log"
stop_session
# Dark default-font regression at normal width.
start_session dark
launch lockscreen
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
shot dark-default-lockscreen-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
if [ -z "$PREFIX" ]; then
python3 - "$TMPDIR/lock.log" "$TMPDIR/screen-saver.log" \
  "$TMPDIR/notifications.log" "$TMPDIR/scrolling.log" \
  "$TMPDIR/lock17.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "fixed switch geometry"
import re, sys
def rows(path):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith("SETTINGS_FIXED_SWITCH "):
            d = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
            d["page"] = re.search(r"page=([\w-]+)", l).group(1)
            out.append(d)
    return out
names = ["lockscreen", "screen-saver", "notifications",
         "scrolling", "lock17", "dark"]
logs = [rows(p) for p in sys.argv[1:]]
for name, r in zip(names, logs):
    assert r, "no SETTINGS_FIXED_SWITCH log (%s)" % name
    for d in r:
        # Extra is whole wrapped lines; the gap from a
        # wrapped block to the next row's first line
        # equals the single-line gap (pitch - lh).
        assert d["lh"] > 0 and d["extra"] % d["lh"] == 0, d
        assert d["gap"] == d["pitch"] - d["lh"], d
        assert d["gap"] >= 20, d
lock = logs[0]
at = lambda w: [d for d in lock if d["w"] == w][-1]
r800, r640, r480 = at(800), at(640), at(480)
assert r800["extra"] == 0, r800
assert r480["extra"] > 0, r480
for r, page in zip(logs[1:4], names[1:4]):
    d = [x for x in r if x["w"] == 480][-1]
    assert d["page"] == page, d
    print("GUI_FIXED_SWITCH %s" % d)
# Screen Saver + Notifications wrap at font20/480;
# Scrolling label fits one line there (extra 0).
assert [x for x in logs[1] if x["w"] == 480][-1]["extra"] > 0
assert [x for x in logs[2] if x["w"] == 480][-1]["extra"] > 0
assert [x for x in logs[3] if x["w"] == 480][-1]["extra"] == 0
rd = [d for d in logs[5] if d["w"] == 800][-1]
assert rd["extra"] == 0, rd
print("GUI_FIXED_SWITCH_OK lock800=%s lock640=%s lock480=%s dark=%s"
      % (r800, r640, r480, rd))
PYEOF
fi
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V241_PROOF_OK prefix=${PREFIX:-none} shots=8"
