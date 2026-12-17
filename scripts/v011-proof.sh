#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v011-proof.sh — Markhor 0.1.1 fresh-install gate.
# EXACT failing conditions from the 0.1 real-server smoke
# (2026-12-17): a completely FRESH home (no seeded config,
# no seeded .desktop files, no wm.toml — comp_mode auto),
# RELEASE binaries, compositor OFF (Xvfb software path,
# auto decision), shipped layout via PATH. The 0.1 local
# proof seeded config + debug build and missed: black
# Dock corners comp-off and desktop widgets stacked
# below the markhor-desktop window.
# Usage: sh scripts/v011-proof.sh [bindir] [outdir]
#   bindir defaults to target/release; V011_REPRO=1 prints
#   diagnostics without failing the pixel asserts.
set -e
cd "$(dirname "$0")/.."
BIN="${1:-$PWD/target/release}"
OUT="${2:-docs/screenshots/v0.1.1}"
mkdir -p "$OUT"
export PATH="$BIN:$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
. scripts/proof-common.sh
PROOF_HOME="$PWD/target/v011-home-$RUN_ID"
PROOF_TMP="$PWD/target/v011-tmp-$RUN_ID"
safe_rm() {
    case "$1" in
        "$PWD"/target/v011-home-*|"$PWD"/target/v011-tmp-*) rm -rf "$1" ;;
        *) echo "V011_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP"
# Fresh home: only the empty dir skeleton a new account has.
mkdir -p "$PROOF_HOME" "$PROOF_TMP/run"
export HOME="$PROOF_HOME" TMPDIR="$PROOF_TMP"
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
SW=1280; SH=720
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
cleanup() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V011_KEEP:-}" ]; then safe_rm "$PROOF_HOME"; safe_rm "$PROOF_TMP";
    else echo "V011_KEEP home=$PROOF_HOME tmp=$PROOF_TMP"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 ${SW}x${SH}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
markhor-session >"$PROOF_TMP/session.log" 2>&1 &
SES_PID=$!
i=0
while [ $i -lt 60 ]; do
    grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" 2>/dev/null && break
    sleep 0.5; i=$((i + 1))
done
grep -q "SESSION_STARTED" "$PROOF_TMP/session.log" || { echo "V011_FAIL session"; tail -40 "$PROOF_TMP/session.log"; exit 1; }
sleep "${V011_SETTLE:-4}"
echo "--- session log (comp/dock/widgets) ---"
grep -E "COMP_|DOCK_|WIDGETS|DESKTOP" "$PROOF_TMP/session.log" | head -30 || true
grep -rhE "COMP_DECISION|DOCK_GEOMETRY" "$PROOF_HOME/.cache" "$PROOF_HOME/.local" 2>/dev/null | head -10 || true
echo "--- window tree (top first) ---"
xwininfo -root -tree | grep -E "markhor|Markhor" || true
DOCK_ID=$(xwininfo -root -tree | awk '/"markhor-dock"/{print $1; exit}')
echo "DOCK_ID=$DOCK_ID"
[ -n "$DOCK_ID" ] && xwininfo -id "$DOCK_ID" -shape 2>&1 | head -40 || true
import -window root "$OUT/desktop-fresh-comp-off.png"
# About page (chip line must not truncate)
markhor-settings --page about >"$PROOF_TMP/settings.log" 2>&1 &
APP_PID=$!; sleep 4
import -window root "$OUT/about-fresh.png" || true
kill_pid "$APP_PID"; sleep 1
xwininfo -root -tree > "$PROOF_TMP/tree.txt"
OUT="$OUT" TREE="$PROOF_TMP/tree.txt" python3 - <<'PYEOF'
from PIL import Image
import os, re, sys
out=os.environ["OUT"]; tree=open(os.environ["TREE"]).read()
im=Image.open(f"{out}/desktop-fresh-comp-off.png").convert("RGB")
wins=[]
for line in tree.splitlines():
    m=re.search(r'(0x[0-9a-f]+) "([^"]*)".*? (\d+)x(\d+)\+(-?\d+)\+(-?\d+)', line)
    if m: wins.append((m.group(2), int(m.group(3)), int(m.group(4)), int(m.group(5)), int(m.group(6))))
print("V011_WINS", wins)
fails=[]
dock=[w for w in wins if w[0]=="markhor-dock"]
assert dock, "no dock window"
_,w,h,x,y=dock[0]
print(f"V011_DOCK {w}x{h}+{x}+{y}")
for name,(px,py) in {"TL":(x+1,y+1),"TR":(x+w-2,y+1),"BL":(x+1,y+h-2),"BR":(x+w-2,y+h-2)}.items():
    c=im.getpixel((px,py)); print("V011_CORNER",name,(px,py),c)
    if sum(c)<60: fails.append(f"dock corner {name} black {c}")
# corner must match nearby wallpaper (just outside the window)
ref=im.getpixel((max(0,x-6),y+1)); c=im.getpixel((x+1,y+1))
print("V011_CORNER_REF wallpaper",ref,"corner",c)
if sum(abs(a-b) for a,b in zip(ref,c))>90: fails.append(f"dock TL {c} != wallpaper {ref}")
widgets=[w_ for w_ in wins if w_[0].startswith("markhor-widget")]
print("V011_WIDGET_WINS",widgets)
if not widgets: fails.append("no widget windows")
names=[w_[0] for w_ in wins]
if "markhor-desktop" in names and widgets:
    # xwininfo tree lists top-most first
    di=names.index("markhor-desktop")
    for w_ in widgets:
        if names.index(w_[0])>di: fails.append(f"{w_[0]} stacked below desktop")
for nm,w,h,x,y in widgets:
    x0,y0=max(0,x),max(0,y); x1,y1=min(im.width,x+w),min(im.height,y+h)
    crop=im.crop((x0,y0,x1,y1)); px=list(crop.getdata())
    light=sum(1 for p in px if min(p)>200)/max(1,len(px))
    dark=sum(1 for p in px if max(p)<70)/max(1,len(px))
    print(f"V011_WIDGET_PIXELS {nm} {w}x{h}+{x}+{y} light={light:.3f} dark={dark:.3f} colours={len(set(px))}")
    if light<0.25 and dark<0.25: fails.append(f"{nm} card not visible (light={light:.3f})")
if fails:
    print("V011_PIXEL_FAILS:", "; ".join(fails))
    if not os.environ.get("V011_REPRO"): sys.exit(1)
else:
    print("V011_PIXELS_OK corners=wallpaper widgets=visible")
PYEOF
echo "V011_PROOF_DONE"
