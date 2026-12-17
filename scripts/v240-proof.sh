#!/bin/sh
# v240-proof.sh — fixed-offset Settings switch rows
# ignore wrap extra (STATUS v0.0.239 honest gap): the
# Accessibility / Moonlight / Menu Bar / Desktop &
# Dock pages placed switch rows at literal y offsets,
# so a label wrapping at font_size 17 narrow flowed
# into the next row's pitch. Fix: those pages lay out
# sequentially, each row advancing by its token pitch
# plus switch_row's returned wrap extra (v0.0.239
# convention), and rows below the switches shift by
# the accumulated extra. SETTINGS_FIXED_SWITCH logs
# measured pitch/extra/gap per page. States: light
# font20 (max UI text size; at font17 the longest
# fixed-page label just fits one line) Accessibility
# 800 (+ real Differentiate click) / 640 (+ scrolled),
# Moonlight / Menu Bar / Desktop & Dock 640, font17
# Accessibility 640 regression, dark default 800.
# Comp-off (owner config).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.240; mkdir -p "$OUT"
# before-*.png are the preserved pre-fix evidence.
for f in "$OUT"/*.png; do
    case "$f" in */before-*) ;; *) rm -f "$f" ;; esac
done
. scripts/proof-common.sh
export HOME="$PWD/target/v240-home-$RUN_ID"
export TMPDIR="$PWD/target/v240-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/Music" "$HOME/.local/share/applications" "$TMPDIR/run"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
CFG="$HOME/.config/markhor"; SW=1280; SH=720
fail() { echo "V240_FAIL: $1"; tail -20 "$TMPDIR/settings.log" 2>/dev/null || true; exit 1; }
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
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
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
eff_now() {
    grep SETTINGS_SIDEBAR "$TMPDIR/settings.log" 2>/dev/null | tail -1 \
        | sed -n 's/.* eff=\([0-9]*\).*/\1/p'
}

# Drag the content scrollbar thumb down ~half track.
scroll_down() {
    win_geo
    eval "$(python3 - "$TMPDIR/settings.log" <<'PYEOF'
import re, sys
last = {}
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_VIEWPORT "):
        last = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
for k in ("max", "sb_track_x", "sb_track_y", "sb_track_h", "sb_thumb_y", "sb_thumb_h"):
    print("V_%s=%d" % (k.upper(), last.get(k, 0)))
PYEOF
)"
    [ "${V_MAX:-0}" -gt 0 ] || fail "content does not overflow (max=${V_MAX:-?})"
    _tx=$((WX + V_SB_TRACK_X + 3))
    _ty=$((WY + V_SB_THUMB_Y + V_SB_THUMB_H / 2))
    xdotool mousemove "$_tx" "$_ty" mousedown 1
    xdotool mousemove "$_tx" $((_ty + V_SB_TRACK_H / ${1:-2})); sleep 0.5
    xdotool mouseup 1; sleep 1
    echo "GUI_SCROLL_OK max=$V_MAX"
}

# Light font20: Accessibility fixed-offset switch rows
# at 800/640, real Differentiate click at 800, then
# Moonlight / Menu Bar / Desktop & Dock at 640.
start_session light 20
launch accessibility
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
shot light-font20-accessibility-800.png
GEOM=$(grep "SETTINGS_HOST_GEOM page=accessibility action=a11y-differentiate" "$TMPDIR/settings.log" | tail -1)
CX=$(echo "$GEOM" | sed -n 's/.* cx=\([0-9]*\).*/\1/p')
CY=$(echo "$GEOM" | sed -n 's/.* cy=\([0-9]*\).*/\1/p')
[ -n "$CX" ] && [ -n "$CY" ] || fail "no differentiate geometry"
xdotool mousemove $((WX + CX)) $((WY + CY)) click 1; sleep 2
alive "differentiate click"
grep -q "SETTINGS_A11Y differentiate_without_colour true" "$TMPDIR/settings.log" \
    || fail "click did not toggle differentiate"
grep -q "differentiate_without_colour = true" "$CFG/metrics.toml" \
    || fail "click did not persist: $(cat "$CFG/metrics.toml" 2>/dev/null)"
xdotool windowsize "$WID" 640 620; sleep 2; alive "font20 640"; win_geo
[ "$WW" = "640" ] || fail "window width $WW != 640"
shot light-font20-accessibility-640.png
scroll_down; alive "font20 640 a11y scrolled"
shot light-font20-accessibility-640-scrolled.png
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -4 || true
cp "$TMPDIR/settings.log" "$TMPDIR/a11y.log"
kill_pid "$APP_PID"; APP_PID=""; sleep 1
for page in spotlight panel-items desktop-dock; do
    launch "$page"
    xdotool windowsize "$WID" 640 620; sleep 2; alive "font20 $page 640"; win_geo
    [ "$WW" = "640" ] || fail "$page window width $WW != 640"
    shot "light-font20-$page-640.png"
    grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
    cp "$TMPDIR/settings.log" "$TMPDIR/$page.log"
    kill_pid "$APP_PID"; APP_PID=""; sleep 1
done
stop_session
# Light font17 regression at 640 (no wrap expected).
start_session light 17
launch accessibility
xdotool windowsize "$WID" 640 620; sleep 2; alive "font17 a11y 640"; win_geo
shot light-font17-accessibility-640.png
cp "$TMPDIR/settings.log" "$TMPDIR/a11y17.log"
stop_session
# Dark default-font regression at normal width.
start_session dark
launch accessibility
grep SETTINGS_FIXED_SWITCH "$TMPDIR/settings.log" | tail -2 || true
shot dark-default-accessibility-800.png
cp "$TMPDIR/settings.log" "$TMPDIR/dark.log"
stop_session
python3 - "$TMPDIR/a11y.log" "$TMPDIR/spotlight.log" "$TMPDIR/panel-items.log" "$TMPDIR/desktop-dock.log" "$TMPDIR/a11y17.log" "$TMPDIR/dark.log" <<'PYEOF' || fail "fixed switch geometry"
import re, sys
def rows(path):
    out = []
    for l in open(path, errors="replace"):
        if l.startswith("SETTINGS_FIXED_SWITCH "):
            d = dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
            d["page"] = re.search(r"page=([\w-]+)", l).group(1)
            out.append(d)
    return out
logs = [rows(p) for p in sys.argv[1:]]
for name, r in zip(["a11y", "spotlight", "panel", "dock", "a11y17", "dark"], logs):
    assert r, "no SETTINGS_FIXED_SWITCH log (%s)" % name
    for d in r:
        # Extra is whole wrapped lines; the gap from a
        # wrapped block to the next row's first line
        # equals the single-line gap (pitch - lh).
        assert d["lh"] > 0 and d["extra"] % d["lh"] == 0, d
        assert d["gap"] == d["pitch"] - d["lh"], d
        assert d["gap"] >= 20, d
a = logs[0]
at = lambda w: [d for d in a if d["w"] == w][-1]
r800, r640 = at(800), at(640)
assert r800["extra"] == 0, r800
assert r640["extra"] > 0, r640
for r, page in zip(logs[1:4], ["spotlight", "panel-items", "desktop-dock"]):
    d = [x for x in r if x["w"] == 640][-1]
    assert d["page"] == page, d
    print("GUI_FIXED_SWITCH %s" % d)
r17 = [d for d in logs[4] if d["w"] == 640][-1]
assert r17["extra"] == 0, r17
rd = [d for d in logs[5] if d["w"] == 800][-1]
assert rd["extra"] == 0, rd
print("GUI_FIXED_SWITCH_OK a11y800=%s a11y640=%s a11y17_640=%s dark=%s" % (r800, r640, r17, rd))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces"
echo "V240_PROOF_OK shots=8"
