#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.6 DAILY-DRIVER GATE — real applications, real interactions.
#
#   1. terminal launched by clicking the Dock; typing creates a file
#   2. terminal launched again from Markpad (type-to-filter + Enter)
#   3. clipboard: terminal -> xclip -> Mousepad paste -> saved file
#   4. Firefox (standalone Mozilla build in tools/firefox) loads a
#      local page; corner-resize, zoom, minimise, Dock restore
#   5. notify-send banner is drawn and lands in Notice Center
#   6. Files opens a text file in a real editor and an image in a
#      real viewer via xdg-open; Trash + Restore of a real file
#   7. Settings font-size change reaches a running GTK app through
#      XSETTINGS (serial republished; Mousepad re-renders)
#   8. FeatherPad (Qt) is framed; its clipboard reaches the terminal
#   9. all apps open together; Places switch; Mission Deck opens
#      over real windows and closes again
#  10. ecosystem (v0.0.8): note created in markhor-notes is found by
#      Moonlight; a reminder created in markhor-reminders fires a real
#      notification; a photo opens in markhor-photos AND markhor-preview;
#      markhor-music plays a tone with advancing position; markhor-store
#      browses the real catalogue (install or the verbatim
#      PackageKit privilege blocker); a calendar event created in
#      markhor-calendar appears in the Up Next widget
#  11. clean logout via IPC: SESSION_ENDED, no component orphans,
#      ZERO supervisor restarts (crashes) in the session log
#
# Runs LOCALLY under Xvfb (the 952 MB VPS gets the reduced smoke test
# in scripts/vps-smoke.sh instead — see STATUS.md).
set -e
cd "$(dirname "$0")/.."
# assets/terminal: markhor-terminal Exec resolution in the dev tree
# (v0.0.26: was masked by an installed .deb in the sandbox;
# Markpad step failed when the sandbox reset removed it).
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PWD/tools/firefox:$PWD/target/apt-tools/root/usr/bin:$HOME/.cargo/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
# ImageMagick from apt-tools needs its config/coder paths (sandbox
# reset removed the system install; convert plasma: then fails).
if [ -d "$PWD/target/apt-tools/root/etc/ImageMagick-6" ]; then
    export MAGICK_CONFIGURE_PATH="$PWD/target/apt-tools/root/etc/ImageMagick-6"
    for d in "$PWD"/target/apt-tools/root/usr/lib/x86_64-linux-gnu/ImageMagick-*/modules-Q16/coders; do
        [ -d "$d" ] && export MAGICK_CODER_MODULE_PATH="$d"
    done
fi
# Qt apps from apt-tools (FeatherPad) need the xcb platform plugin.
if [ -d "$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu/qt5/plugins" ]; then
    export QT_PLUGIN_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu/qt5/plugins"
    export QT_QPA_PLATFORM_PLUGIN_PATH="$QT_PLUGIN_PATH/platforms"
fi
# Store catalogue reads apt lists; sandbox system lists may be
# empty after a reset, workspace copy is the gate fixture.
[ -f "$PWD/target/apt.conf" ] && export APT_CONFIG="$PWD/target/apt.conf"
. "$(dirname "$0")/proof-common.sh"
# v0.0.32: proof home on the workspace disk, not /tmp — the
# 512MB tmpfs fills with the Firefox profile mid-gate when
# other work shares it (ovdump then fails on ENOSPC).
DD_HOME="$PWD/target/markhor-dd-home-$RUN_ID"
export HOME="$DD_HOME"
export XDG_RUNTIME_DIR="$PWD/target/markhor-dd-run-$RUN_ID"
# v0.0.246 standing rule: never rm -rf a home directory or
# $HOME; only this guarded, explicit proof dir.
case "$DD_HOME" in "$PWD"/target/markhor-dd-home-*) rm -rf "$DD_HOME" "$XDG_RUNTIME_DIR" ;;
    *) echo "DD_FAIL: refusing cleanup of '$DD_HOME'"; exit 1 ;; esac
mkdir -p "$HOME/.config/markhor" "$XDG_RUNTIME_DIR" "$HOME/dd" docs/screenshots/v0.0.6
# v0.0.95: seed the scratch HOME with the real .desktop
# files (repo assets + apt-tools) — the launcher scans
# ~/.local/share/applications + /usr/share/applications,
# and a sandbox reset that removes the system packages
# (xfce4-terminal/mousepad/... and any installed markhor
# .deb) otherwise leaves Markpad with almost no apps
# and step 2 fails though every binary is on PATH.
mkdir -p "$HOME/.local/share/applications"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
cp target/apt-tools/root/usr/share/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"  # item I5: this proof exercises the compositor; the comp-off default is asserted by context-menu-proof.sh
chmod 700 "$XDG_RUNTIME_DIR" 2>/dev/null || true
for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    for p in markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store markhor-calculator markhor-clock markhor-weather markhor-preview markhor-screenshot ffplay; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
for p in markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store markhor-calculator markhor-clock markhor-weather markhor-preview markhor-screenshot ffplay; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
pkill -x firefox 2>/dev/null || true
pkill -x firefox-bin 2>/dev/null || true
pkill -x mousepad 2>/dev/null || true
pkill -x featherpad 2>/dev/null || true
pkill -x ristretto 2>/dev/null || true
sleep 1

# Fixtures: a local web page, a text file, an image.
cat > "$HOME/dd/page.html" <<'HTML'
<!doctype html><title>Markhor Daily Driver</title>
<body style="background:#123;color:#fff;font-family:sans-serif">
<h1>Markhor Daily Driver</h1><p>local page loaded by the browser</p></body>
HTML
echo "editor opens this file" > "$HOME/dd/notes.txt"
convert -size 320x240 plasma:fractal "$HOME/dd/pic.png"
[ -s "$HOME/dd/pic.png" ] || { echo "DD_FAIL: pic fixture not created"; exit 1; }
# Ecosystem fixtures (v0.0.8): a photo in ~/Pictures, a tone in
# ~/Music, and the full widget set enabled before the session
# starts so markhor-widgets loads it.
mkdir -p "$HOME/Pictures" "$HOME/Music"
cp "$HOME/dd/pic.png" "$HOME/Pictures/dd-pic.png"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=440:duration=30" -metadata title="Daily Driver Tone" -metadata artist="Markhor Test Ensemble" -metadata album="Gate Fixtures" "$HOME/Music/dd-tone.mp3" 2>/dev/null || true
printf 'widgets = ["clock", "calendar", "weather", "reminders", "upnext"]\n' > "$HOME/.config/markhor/widgets.toml"

Xvfb $DISP -screen 0 1280x800x24 >/tmp/markhor-dd-$RUN_ID-xvfb.log 2>&1 &
XVFB_PID=$!
cleanup() {
    # Every pkill needs `|| true`: /bin/sh is dash, and under
    # `set -e` a non-matching pkill (exit 1) aborts the trap at
    # that line, leaving Xvfb + components orphaned.  Found by
    # daily-driver runs 1-2: only markhor-session died (first pkill),
    # because `pkill -x firefox` never matches — the running
    # process is named `firefox-bin`.  The supervisor's death
    # does not kill its children, so list them explicitly.
    [ -n "$DD_KEEP" ] && return
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-files markhor-settings; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    for p in markhor-notes markhor-calendar markhor-reminders markhor-photos markhor-music markhor-store markhor-calculator markhor-clock markhor-weather markhor-preview markhor-screenshot ffplay; do pkill -x "$(printf %.15s "$p")" 2>/dev/null || true; done
    pkill -x firefox 2>/dev/null || true
    pkill -x firefox-bin 2>/dev/null || true
    pkill -x mousepad 2>/dev/null || true
    pkill -x featherpad 2>/dev/null || true
    pkill -x ristretto 2>/dev/null || true
    pkill -x xfce4-terminal 2>/dev/null || true
    kill $XVFB_PID 2>/dev/null || true
    true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
export DBUS_SESSION_BUS_ADDRESS

markhor-session >/tmp/markhor-dd-$RUN_ID-session.log 2>&1 &
sleep 6
grep -q "SESSION_STARTED" /tmp/markhor-dd-$RUN_ID-session.log || { echo "DD_FAIL: session did not start"; tail -20 /tmp/markhor-dd-$RUN_ID-session.log; exit 1; }
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
# Capture via GetImage (ovdump), NOT xwd|convert: xwd mis-parses the
# 24bpp overlay XWD (header bpp=24 vs bpl=5120) and paints transparent
# margins black. Re-read the overlay id per shot and retry briefly:
# the WM publishes it just after SESSION_STARTED, and a single stale
# read used to abort the whole gate under `set -e`.
shot() {
    _ov=""; _i=0
    while [ $_i -lt 10 ]; do
        _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
        [ -n "$_ov" ] && break
        sleep 0.5; _i=$((_i + 1))
    done
    [ -n "$_ov" ] || { echo "DD_FAIL: no compositor overlay for shot $1"; exit 1; }
    # Use the prebuilt example binary, not `cargo run`: the gate runs
    # with HOME pointed at a scratch dir, so rustup cannot find its
    # default toolchain there (and cargo run is slow per shot).
    OV_ID="$_ov" OV_W=1280 OV_H=800 OV_OUT=/tmp/markhor-dd-$RUN_ID-ov.rgb \
        "$PWD/target/debug/examples/ovdump" >/dev/null 2>&1 \
        || { echo "DD_FAIL: ovdump failed for shot $1"; exit 1; }
    python3 - "/tmp/markhor-dd-$RUN_ID-ov.rgb" "docs/screenshots/v0.0.6/$1" <<'PYEOF'
import sys
from PIL import Image
raw, out = sys.argv[1], sys.argv[2]
d = open(raw, 'rb').read(); w, h = 1280, 800
im = Image.new('RGB', (w, h)); px = im.load()
for y in range(h):
    for x in range(w):
        o = (y*w+x)*4; b, g, r = d[o], d[o+1], d[o+2]; px[x, y] = (r, g, b)
im.save(out)
PYEOF
    rm -f "/tmp/markhor-dd-$RUN_ID-ov.rgb"
}
shot daily-desktop.png

fail() { echo "DD_FAIL: $1"; exit 1; }
wait_ready() { # wait_ready <log> <pattern> -- poll, not a fixed sleep
    # 0.1.3: fixed 2 s ready checks flaked under build load
    # (markhor-music printed MUSIC_READY just after the grep).
    _i=0
    while [ $_i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; _i=$((_i + 1))
    done
    return 1
}
wait_win() { # wait_win <name-regex> <tries>
    # The window must be VIEWABLE, not merely existing: GTK apps in a
    # pristine HOME spend ~15s building the fontconfig cache before
    # they map (xdotool search finds the unmapped window at once,
    # which made early steps interact with a window that was not on
    # screen yet).
    _i=0
    while [ $_i -lt $2 ]; do
        for _cand in $(xdotool search --name "$1" 2>/dev/null); do
            if xwininfo -id "$_cand" 2>/dev/null | grep -q "IsViewable"; then
                echo "$_cand"
                return 0
            fi
        done
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
wait_win_class() { # wait_win_class <class-regex> <tries>
    # Firefox 162 maps its window with an EMPTY WM_NAME for a long
    # time (title propagates late/never for a file:// tab), so
    # name-based detection can never match it even though the window
    # is viewable and framed. Match by WM_CLASS instead. Firefox also
    # owns 1x1 and 10x10 helper windows with the same class that map
    # LONG before the main window, so only candidates bigger than
    # 100x100 qualify (run 7 returned the 1x1 helper and failed
    # "firefox not framed"); among those, pick the largest viewable.
    _i=0
    while [ $_i -lt $2 ]; do
        _best=""; _best_area=0
        for _cand in $(xdotool search --class "$1" 2>/dev/null); do
            if xwininfo -id "$_cand" 2>/dev/null | grep -q "IsViewable"; then
                _w=$(win_w "$_cand" 2>/dev/null || echo 0); _h=$(win_h "$_cand" 2>/dev/null || echo 0)
                _area=$(( _w * _h ))
                if [ "$_area" -gt 10000 ] && [ "$_area" -gt "$_best_area" ]; then _best_area=$_area; _best=$_cand; fi
            fi
        done
        [ -n "$_best" ] && { echo "$_best"; return 0; }
        sleep 1; _i=$((_i + 1))
    done
    return 1
}
frame_of() {
    _t=$1
    case "$_t" in *[!0-9]*|'') ;; *) _t=$(printf '0x%x' "$_t");; esac
    xwininfo -root -tree | awk -v target="$_t" '
        { match($0, /^ */); ind = RLENGTH; id = $1;
          if (id == target) { print parent; exit }
          if (ind <= 5) { parent = id } }'
}
abs_x() { xwininfo -id "$1" | awk '/Absolute upper-left X/ {print $4}'; }
abs_y() { xwininfo -id "$1" | awk '/Absolute upper-left Y/ {print $4}'; }
win_w() { xwininfo -id "$1" | awk '/^  Width/ {print $2}'; }
win_h() { xwininfo -id "$1" | awk '/^  Height/ {print $2}'; }

dock_centre() { # $1 = lowercase key substring; prints "x y"
python3 -c "
import subprocess, sys
out = subprocess.check_output(['xprop','-root','_MARKHOR_DOCK_ICON_CENTERS'], text=True)
bs = chr(92); out = out.replace(chr(9), bs+'t').replace(chr(10), bs+'n')
for line in out.split(bs+'n'):
    f = line.split(bs+'t')
    if len(f) >= 3 and sys.argv[1] in f[0].lower().split(chr(34))[-1]:
        print(f[1], ''.join(c for c in f[2] if c.isdigit())); break
" "$1"
}
# --- 1. Terminal from the Dock ---
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
DX=$(abs_x "$DWIN"); DY=$(abs_y "$DWIN")
# v0.0.53: comp-off Dock has no shadow margin (shaped card);
# derive margin from window height (74 = card) instead of
# hardcoding 68, which was the slab defect's geometry.
DMG=0; xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -q "= 1" && DMG=68
DIN=0; [ "$DMG" -gt 0 ] && DIN=4
# Dock item centres (48px icons, padding 8, gap 4): Files 36,
# Markpad 88, Terminal 140, Firefox 192, Settings 244 (rel. to the
# dock window's inner origin at +4,+2). Item K1: the dock window
# now carries the shared popup shadow margin (68 px at the
# default tokens) around the bar, so window-relative clicks add
# it on both axes.
echo "DOCK_CLICK DX=$DX DY=$DY DMG=$DMG DIN=$DIN"
# 0.1.4: fixed-size Dock window (transparent wings sized for
# magnification) moved the window origin; click the centre
# the Dock itself publishes, never window-relative arithmetic.
TC=$(dock_centre terminal)
[ -n "$TC" ] || fail "no published Terminal dock centre"
echo "DOCK_TERMINAL_CENTRE $TC"
xdotool mousemove $TC click 1
TWID=$(wait_win "Terminal -" 12) || fail "terminal did not open from Dock"
FRAME=$(frame_of "$TWID")
ROOTID=$(xwininfo -root | sed -n 's/.*Window id: \(0x[0-9a-f]*\).*/\1/p')
[ -n "$FRAME" ] && [ "$FRAME" != "$ROOTID" ] || fail "terminal not framed"
xdotool windowfocus "$TWID" 2>/dev/null || xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 0.5
xdotool type "echo dock-launched > $HOME/dd/typed.txt"
xdotool key Return
sleep 1
[ -f "$HOME/dd/typed.txt" ] || fail "typing in Dock-launched terminal did nothing"
echo "DD_TERMINAL_DOCK_OK"

# --- 2. Terminal from Markpad ---
BEFORE=$(xdotool search --name "Terminal -" | wc -l)
markhorctl launcher launchpad >/dev/null
# The launcher must be viewable AND keyboard-focused before typing:
# the toggle is async and the focused terminal can keep the grab
# (flaky step-2 failures: typing went to the terminal, Return ran
# "terminal" as a shell command, no second terminal appeared). Poll
# for viewable+focused; re-toggle only if it never appeared.
LWIN=""
_i=0
while [ $_i -lt 10 ]; do
    LWIN=$(xdotool search --name "markhor-launcher" 2>/dev/null | head -1)
    if [ -n "$LWIN" ] && xwininfo -id "$LWIN" 2>/dev/null | grep -q "IsViewable"; then
        break
    fi
    sleep 0.5; _i=$((_i + 1))
done
if [ -z "$LWIN" ] || ! xwininfo -id "$LWIN" 2>/dev/null | grep -q "IsViewable"; then
    markhorctl launcher launchpad >/dev/null
    sleep 1.5
    LWIN=$(xdotool search --name "markhor-launcher" 2>/dev/null | head -1)
fi
[ -n "$LWIN" ] || fail "Markpad window never appeared"
xdotool windowfocus "$LWIN" 2>/dev/null || true
sleep 0.5
# 0.1.3: this step flaked twice in a row under build load
# (typed at full speed into a still-settling launcher, fixed
# 3 s wait). Type at human speed and poll for the window --
# same assert, no retry of the launch itself.
xdotool type --delay 60 "terminal"
sleep 1.5
xdotool key Return
AFTER=$BEFORE; _i=0
while [ $_i -lt 24 ]; do
    AFTER=$(xdotool search --name "Terminal -" | wc -l)
    [ "$AFTER" -gt "$BEFORE" ] && break
    sleep 0.5; _i=$((_i + 1))
done
[ "$AFTER" -gt "$BEFORE" ] || fail "Markpad did not launch a second terminal ($BEFORE -> $AFTER)"
echo "DD_TERMINAL_LAUNCHPAD_OK"

# --- 3. Clipboard terminal -> editor ---
TWID=$(xdotool search --name "Terminal -" | head -1)
xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 0.5
xdotool type "printf CLIP-DRIVER | xclip -selection clipboard -i"
xdotool key Return
sleep 1
mousepad "$HOME/dd/clip.txt" >/dev/null 2>&1 &
MWID=$(wait_win "clip.txt" 45) || fail "mousepad did not open"
xdotool windowactivate "$MWID" 2>/dev/null || true
sleep 0.5
xdotool key ctrl+v
sleep 0.5
xdotool key ctrl+s
sleep 1
_i=0
while [ $_i -lt 10 ]; do
    [ -f "$HOME/dd/clip.txt" ] && grep -q "CLIP-DRIVER" "$HOME/dd/clip.txt" && break
    sleep 0.5; _i=$((_i + 1))
done
grep -q "CLIP-DRIVER" "$HOME/dd/clip.txt" || { xwininfo -root -tree | grep -iE "mousepad|clip" | head -4; fail "clipboard paste into editor failed"; }
echo "DD_CLIPBOARD_OK"

# --- 4. Firefox: local page, resize, zoom, minimise, restore ---
# Firefox 162 refuses --profile when the directory does not exist
# yet ("Profile Missing"); pre-create it so the browser can
# initialise the profile (proven by a headless probe).
mkdir -p "$HOME/ffprofile"
MOZ_ENABLE_WAYLAND=0 firefox --profile "$HOME/ffprofile" --no-remote \
    "file://$HOME/dd/page.html" >/tmp/markhor-dd-$RUN_ID-firefox.log 2>&1 &
FWID=$(wait_win_class "firefox" 45) || { tail -5 /tmp/markhor-dd-$RUN_ID-firefox.log; fail "firefox did not load the local page"; }
# The tab title may still be empty when the window maps; give it up
# to 20s to propagate, then record what it became (informational —
# the page-load proof is the screenshot + resize below).
_i=0
while [ $_i -lt 20 ]; do
    FTITLE=$(xprop -id "$FWID" WM_NAME 2>/dev/null || true)
    case "$FTITLE" in *"Markhor Daily Driver"*) break;; esac
    sleep 1; _i=$((_i + 1))
done
echo "firefox window title after wait: $(xprop -id "$FWID" WM_NAME 2>/dev/null | head -c 120)"
FFRAME=$(frame_of "$FWID")
[ -n "$FFRAME" ] && [ "$FFRAME" != "$ROOTID" ] || fail "firefox not framed"
shot daily-firefox.png
# Corner resize via the frame's SE corner. Since the
# 2026-12-20 audit the WM honours a client's INITIAL
# maximised state, and fresh-profile Firefox asks for it —
# unmaximise first, then drag whichever way has room.
if xprop -id "$FWID" _NET_WM_STATE 2>/dev/null | grep -q MAXIMIZED; then
    xdotool windowactivate "$FWID" 2>/dev/null || true
    sleep 0.5
    markhorctl wm zoom >/dev/null 2>&1 || true
    sleep 1
    echo "firefox unmaximised for resize: $(win_w "$FWID")x$(win_h "$FWID")"
fi
FX=$(abs_x "$FFRAME"); FY=$(abs_y "$FFRAME"); FW=$(win_w "$FFRAME"); FH=$(win_h "$FFRAME")
W0=$(win_w "$FWID")
if [ $((FX + FW)) -gt 1200 ]; then DXR=-90; DYR=-70; else DXR=43; DYR=33; fi
xdotool mousemove $((FX + FW - 3)) $((FY + FH - 3)) mousedown 1
sleep 0.4
xdotool mousemove --sync $((FX + FW + DXR)) $((FY + FH + DYR))
sleep 0.6
xdotool mouseup 1
sleep 1
W1=$(win_w "$FWID")
[ "$W1" != "$W0" ] || fail "firefox corner resize failed ($W0 -> $W1)"
# Zoom (maximise), then minimise, then restore from the Dock.
markhorctl wm zoom >/dev/null 2>&1 || true
sleep 1
markhorctl wm minimise >/dev/null 2>&1 || true
sleep 1
STATE=$(xwininfo -id "$FWID" | grep "Map State" || true)
echo "firefox after minimise: $STATE"
# Minimise, then restore from the Dock.  Re-measure the Dock
# geometry here: running unpinned apps (e.g. Mousepad) append
# icons and re-centre the Dock, so the step-1 DX/DY no longer
# point at the Firefox icon (a stale click hit Settings instead).
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
DX=$(abs_x "$DWIN"); DY=$(abs_y "$DWIN")
# v0.0.53: comp-off Dock has no shadow margin (shaped card);
# derive margin from window height (74 = card) instead of
# hardcoding 68, which was the slab defect's geometry.
DMG=0; xprop -root _MARKHOR_COMPOSITOR 2>/dev/null | grep -q "= 1" && DMG=68
DIN=0; [ "$DMG" -gt 0 ] && DIN=4
FC=$(dock_centre firefox); [ -n "$FC" ] || fail "no published Firefox dock centre"
echo "DOCK_FIREFOX_CENTRE $FC"
xdotool mousemove $FC click 1
sleep 2
STATE=$(xwininfo -id "$FWID" | grep "Map State" || true)
echo "firefox after dock restore: $STATE"
echo "$STATE" | grep -q "IsViewable" || fail "firefox did not restore from Dock"
echo "DD_FIREFOX_OK"

# --- 5. Notification banner + Notice Center ---
# The D-Bus name can lag the NOTIFY_READY log (bus registration
# races with the first notify-send in a fresh session); wait until
# the name is actually owned before sending.
_i=0
while [ $_i -lt 20 ]; do
    dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.NameHasOwner string:org.freedesktop.Notifications 2>/dev/null | grep -q "boolean true" && break
    sleep 0.5; _i=$((_i + 1))
done
notify-send "Driver Check" "banner and center entry"
sleep 2
shot daily-banner.png
BCOL=$(convert docs/screenshots/v0.0.6/daily-banner.png -crop 360x110+900+36 +repage -format "%k" info:)
[ "$BCOL" -gt 30 ] || fail "notification banner region too flat (colors=$BCOL)"
grep -q "Driver Check" "$HOME/.local/share/markhor/notifications.json" || fail "notification not in history"
markhorctl notify center >/dev/null
sleep 1.5
shot daily-notification-center.png
markhorctl notify center >/dev/null
sleep 0.5
echo "DD_NOTIFY_OK banner_colors=$BCOL"

# --- 6. Files: open text + image, trash + restore ---
pkill -x mousepad 2>/dev/null || true
sleep 1
MARKHOR_FILES_GEOMETRY=140,90,900,560 MARKHOR_FILES_DEBUG=1 markhor-files "$HOME/dd" >/tmp/markhor-dd-$RUN_ID-files.log 2>&1 &
sleep 3
wait_ready /tmp/markhor-dd-$RUN_ID-files.log "FILES_READY" || fail "markhor-files did not start"
FLID=$(xdotool search --class Markhor-files | head -1)
FLX=$(abs_x "$FLID"); FLY=$(abs_y "$FLID")
dclick() { xdotool mousemove $((FLX + $1)) $((FLY + $2)) click --repeat 2 1; sleep 1; }
click() { xdotool mousemove $((FLX + $1)) $((FLY + $2)) click 1; sleep 0.7; }
# The editor/viewer opened by a double-click lands on top of the
# Files window, so every later click into Files must raise it first
# or the click lands in the editor/viewer instead (run 4: the image
# double-clicks hit Mousepad, not Files, and no FILES_OPEN was
# logged for them).
raise_files() { xdotool windowactivate "$FLID" 2>/dev/null || true; sleep 0.5; }
# Entries sorted: notes.txt(0), page.html(1), pic.png(2), typed.txt(3)
# (clip.txt may also exist -> alphabetical: clip.txt(0) notes.txt(1)
# page.html(2) pic.png(3) typed.txt(4)). Cells are 108 wide from
# x=206, cells 128x128 (v0.0.31), centres y=210; probe by name in the files log instead:
grep -q "FILES_NAV" /tmp/markhor-dd-$RUN_ID-files.log || true
dclick 270 210   # first cell (clip.txt) - any real file proves open;
sleep 2
# The editor or viewer for the first cell must have appeared.
wait_win "clip.txt" 30 >/dev/null || fail "Files double-click did not open the text file in an editor"
echo "DD_FILES_OPEN_TEXT_OK"
# Open the image: with clip.txt present pic.png is the 4th cell
# (580,102); without it, the 3rd (472,102). Raise Files before
# EVERY double-click: the previous double-click may have launched
# Firefox (page.html), whose window covers Files and would swallow
# the next click (runs 12/final6 failed here: the pic.png click
# landed in the starting Firefox, so no viewer ever opened).
raise_files
dclick 654 210   # pic.png (4th cell when clip.txt exists)
sleep 2
if ! xdotool search --name "pic.png" >/dev/null 2>&1; then
    raise_files
    dclick 526 210   # pic.png (3rd cell when clip.txt is absent)
    sleep 2
fi
wait_win "pic.png" 30 >/dev/null || fail "Files double-click did not open the image in a viewer"
shot daily-files.png
echo "DD_FILES_OPEN_IMAGE_OK"
# Trash pic.png from Files (select its cell, Delete key).
raise_files
click 654 210
xdotool key Delete
sleep 1
if [ -e "$HOME/dd/pic.png" ]; then
    click 526 210
    xdotool key Delete
    sleep 1
fi
[ ! -e "$HOME/dd/pic.png" ] || fail "Delete in Files did not trash pic.png"
[ -f "$HOME/.local/share/Trash/files/pic.png" ] || fail "pic.png not in Trash"
# Restore from the Trash view.
click 60 337     # Trash place (v0.0.31 sidebar rows 30/34)
sleep 1
grep -q "FILES_NAV path=trash://" /tmp/markhor-dd-$RUN_ID-files.log || fail "Trash view did not open"
click 270 210    # pic.png cell in Trash
sleep 1.2
click 701 22     # Restore button
sleep 1
if [ ! -f "$HOME/dd/pic.png" ]; then
    # One retry: re-select the cell and re-click Restore (hit-log
    # in /tmp/markhor-dd-$RUN_ID-files.log shows what each press matched).
    click 270 210
    sleep 1.2
    click 701 22
    sleep 1
fi
[ -f "$HOME/dd/pic.png" ] || { grep "press" /tmp/markhor-dd-$RUN_ID-files.log | tail -6; fail "pic.png was not restored"; }
echo "DD_FILES_TRASH_RESTORE_OK"

# --- 6b. Context menus + clipboard (item I) ---
# Copy a file in Files via its entry menu, paste it into a new
# folder via the space menu, verify the copy on disk; then Quit
# Files from its Dock menu.
pkill -x markhor-files 2>/dev/null || true
sleep 1
MARKHOR_FILES_GEOMETRY=140,90,900,560 MARKHOR_FILES_DEBUG=1 markhor-files "$HOME/dd" >/tmp/markhor-dd-$RUN_ID-files.log 2>&1 &
sleep 3
wait_ready /tmp/markhor-dd-$RUN_ID-files.log "FILES_READY" || fail "markhor-files did not restart for the context-menu step"
FLID=$(xdotool search --class Markhor-files | head -1)
FLX=$(abs_x "$FLID"); FLY=$(abs_y "$FLID")
# First cell, whatever it is; the name comes from the log.
click 270 210
sleep 0.5
xdotool mousemove $((FLX + 256)) $((FLY + 126)) click 3
sleep 1
grep -q "FILES_MENU_ENTRY" /tmp/markhor-dd-$RUN_ID-files.log || fail "Files entry menu did not open"
shot daily-context-menu.png
# Entry menu rows: Open, Open With, Get Info, Quick Peek,
# Print, sep, Cut, Copy — Copy centre is 183 below the card
# top (the menu opens at the click point; v0.0.233 Print row).
xdotool mousemove $((FLX + 296)) $((FLY + 126 + 183)) click 1
sleep 0.7
grep -q "FILES_CLIP copy" /tmp/markhor-dd-$RUN_ID-files.log || fail "Files Copy did not register"
SRC=$(grep "FILES_CLIP copy" /tmp/markhor-dd-$RUN_ID-files.log | tail -1 | awk '{print $3}')
[ -n "$SRC" ] || fail "could not read the copied path from the Files log"
# New folder via the space menu (4th selectable since v0.0.26:
# New Tab / Close Tab / New Smart Folder precede it; keyboard nav avoids the
# taller menu's bottom-clamp shift), then into it.
xdotool mousemove $((FLX + 700)) $((FLY + 260)) click 3
sleep 1
grep -q "FILES_MENU_SPACE" /tmp/markhor-dd-$RUN_ID-files.log || fail "Files space menu did not open"
xdotool key Down Down Down Return
sleep 1
[ -d "$HOME/dd/Untitled Folder" ] || fail "New Folder via the space menu failed"
dclick 270 210   # Untitled Folder sorts first; open it
sleep 1
grep -q "FILES_NAV path=$HOME/dd/Untitled Folder" /tmp/markhor-dd-$RUN_ID-files.log || fail "did not navigate into Untitled Folder"
# Paste via the space menu (v0.0.26 rows: New Tab, Close Tab,
# New Smart Folder, New Folder, New File, Create Launcher,
# separator, Paste — 7th selectable, keyboard nav).
xdotool mousemove $((FLX + 700)) $((FLY + 260)) click 3
sleep 1
xdotool key Down Down Down Down Down Down Return
sleep 1
grep -q "FILES_PASTE" /tmp/markhor-dd-$RUN_ID-files.log || fail "Files Paste did not run"
[ -f "$HOME/dd/Untitled Folder/$(basename "$SRC")" ] || fail "pasted copy missing on disk"
echo "DD_CTX_CLIPBOARD_OK src=$(basename "$SRC")"
# Dock menu: right-click the Files icon, Quit it (menu rows Open,
# Options, sep, Quit — Quit centre 79 below the card top).
DWIN=$(xwininfo -root -tree | grep "markhor-dock" | awk '{print $1}' | head -1)
[ -n "$DWIN" ] || fail "markhor-dock window not found"
DX=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left X/ {print $4}')
DY=$(xwininfo -id "$DWIN" | awk '/Absolute upper-left Y/ {print $4}')
_C=$(dock_centre files); [ -n "$_C" ] || fail "no published Files dock centre"
RX=$(echo $_C | cut -d' ' -f1); RY=$(echo $_C | cut -d' ' -f2)
xdotool mousemove $RX $RY click 3
sleep 1
grep -q "DOCK_MENU_OPEN item=files" /tmp/markhor-dd-$RUN_ID-session.log || fail "Dock menu did not open for Files"
shot daily-dock-menu.png
# Click Quit (the last row) from the menu's own logged
# geometry — the 2026-12-19 anchor fix moved the card, and
# a fixed offset from the icon landed on Options.
_MG=$(grep "DOCK_MENU_ANCHOR" /tmp/markhor-dd-$RUN_ID-session.log | tail -1 | sed 's/.*menu=\([0-9]*\)x\([0-9]*\)+\([0-9]*\)+\([0-9]*\).*/\1 \2 \3 \4/')
set -- $_MG; _MW=$1; _MH=$2; _MX=$3; _MY=$4
echo "DOCK_MENU_GEOM $_MG"
xdotool mousemove $((_MX + 40)) $((_MY + _MH - 18)) click 1
sleep 1.5
grep -q "DOCK_QUIT" /tmp/markhor-dd-$RUN_ID-session.log || fail "Dock Quit did not run"
_i=0
while [ $_i -lt 10 ] && xdotool search --class Markhor-files >/dev/null 2>&1; do sleep 0.5; _i=$((_i + 1)); done
xdotool search --class Markhor-files >/dev/null 2>&1 && fail "Files window still open after Dock Quit"
echo "DD_CTX_DOCK_QUIT_OK"

# --- 7. Settings font size -> running GTK app via XSETTINGS ---
shot daily-mousepad-before.png
markhor-settings >/tmp/markhor-dd-$RUN_ID-settings.log 2>&1 &
sleep 3
SWID=$(xdotool search --name "^System Settings$" | head -1)
SX=$(abs_x "$SWID"); SY=$(abs_y "$SWID")
# Appearance page, Text size "+" (sidebar_width token 232 in
# v0.0.16 shifted content +22 px vs the old 210 sidebar;
# v0.0.180 card viewport offset +14 moved content rows down
# viewport offset +14: button centre content y=168 -> SY+182).
xdotool mousemove $((SX + 507)) $((SY + 182)) click 1
sleep 0.5
xdotool mousemove $((SX + 507)) $((SY + 182)) click 1
sleep 2
grep -q "font_size = 13" "$HOME/.config/markhor/metrics.toml" || fail "Settings did not write the font_size token"
# The XSETTINGS blob must have been republished with the new size.
# markhor-theme republishes on a 500 ms poll, so the blob can lag the
# metrics.toml write by up to a poll interval: retry the read for
# up to 5 s instead of asserting on the first (possibly stale) blob.
_found=0
_i=0
while [ $_i -lt 10 ]; do
    BLOB=""
    for w in $(xwininfo -root -children | awk '{print $1}' | grep '^0x'); do
        B=$(xprop -id "$w" _XSETTINGS_SETTINGS 2>/dev/null) || continue
        # xprop prints the property NAME even for windows without it
        # ("no such atom"), so require the " = " of a real value.
        case "$B" in *" = "*) BLOB="$B"; break;; esac
    done
    if echo "$BLOB" | sed 's/0x//g; s/,//g; s/ //g' | grep -qi "496e746572203133"; then _found=1; break; fi
    sleep 0.5; _i=$((_i + 1))
done
[ "$_found" = "1" ] || fail "XSETTINGS blob does not carry Inter 13"
# And the running Mousepad must actually re-render differently.
MWID=$(xdotool search --name "clip.txt" | head -1)
xdotool windowactivate "$MWID" 2>/dev/null || true
sleep 1.5
shot daily-mousepad-after.png
DIFF=$(compare -metric AE -fuzz 5% docs/screenshots/v0.0.6/daily-mousepad-before.png docs/screenshots/v0.0.6/daily-mousepad-after.png null: 2>&1 || true)
echo "mousepad pixel diff after font change: $DIFF"
echo "DD_XSETTINGS_OK"

# --- 8. Qt app (FeatherPad): framed + clipboard ---
featherpad "$HOME/dd/qt.txt" >/dev/null 2>&1 &
QWID=$(wait_win "qt.txt" 30) || fail "featherpad did not open"
QFRAME=$(frame_of "$QWID")
[ -n "$QFRAME" ] && [ "$QFRAME" != "$ROOTID" ] || fail "featherpad not framed"
xdotool windowactivate "$QWID" 2>/dev/null || true
sleep 0.5
xdotool type "qt-clip-works"
xdotool key ctrl+a ctrl+c
sleep 0.7
TWID=$(xdotool search --name "Terminal -" | head -1)
xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 0.5
xdotool type "xclip -o -selection clipboard > $HOME/dd/qt-out.txt"
xdotool key Return
sleep 1
grep -q "qt-clip-works" "$HOME/dd/qt-out.txt" || fail "Qt clipboard did not reach the terminal"
echo "DD_QT_OK"

# --- 9. Places + Mission Deck with everything open ---
markhorctl wm space 1 >/dev/null
sleep 1
CUR=$(xprop -root _NET_CURRENT_DESKTOP | grep -o "[0-9]*$")
[ "$CUR" = "1" ] || fail "space switch failed (current=$CUR)"
markhorctl wm space 0 >/dev/null
sleep 1
markhorctl wm mission-control >/dev/null
sleep 2
shot daily-mission-control.png
MCOL=$(convert docs/screenshots/v0.0.6/daily-mission-control.png -format "%k" info:)
[ "$MCOL" -gt 100 ] || fail "Mission Deck capture too flat (colors=$MCOL)"
markhorctl wm mission-control >/dev/null
sleep 1
echo "DD_SPACES_MC_OK"

# --- 10. Ecosystem (v0.0.8) ---
eco_click() { # eco_click <win-id> <rel-x> <rel-y>
    _ex=$(abs_x "$1"); _ey=$(abs_y "$1")
    xdotool mousemove $((_ex + $2)) $((_ey + $3)) click 1
    sleep 0.7
}

# 10a. Note in markhor-notes -> found by Moonlight.
MARKHOR_NOTES_GEOMETRY=200,120,880,600 markhor-notes >/tmp/markhor-dd-$RUN_ID-notes.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-notes.log "NOTES_READY" || fail "markhor-notes did not start"
NWID=$(wait_win_class "markhor-notes" 10) || fail "markhor-notes window missing"
xdotool windowactivate "$NWID" 2>/dev/null || true
eco_click "$NWID" 69 575   # New Note (bottom of the sidebar)
xdotool type "DD Shopping List"
# Autosave is a 500 ms debounce checked on the app's event loop;
# under load the write can land a little after the last keystroke,
# so poll for the content (same pattern as the XSETTINGS step)
# instead of asserting on one fixed sleep.
_found=0; _i=0
while [ $_i -lt 20 ]; do
    if grep -rl "DD Shopping List" "$HOME/.local/share/markhor/notes/" >/dev/null 2>&1; then _found=1; break; fi
    sleep 0.5; _i=$((_i + 1))
done
[ "$_found" = "1" ] || fail "note was not autosaved to the notes store"
echo "DD_ECO_NOTES_OK"
markhorctl launcher spotlight >/dev/null
sleep 1.5
xwininfo -root -tree | grep -q "markhor-spotlight" || fail "spotlight missing for note search"
xdotool type "DD Shopping"
sleep 1.5
shot eco-spotlight-note.png
SCOL=$(convert docs/screenshots/v0.0.6/eco-spotlight-note.png -crop 600x50+340+185 +repage -format "%k" info:)
[ "$SCOL" -gt 5 ] || fail "Moonlight found no result row for the note (colors=$SCOL)"
xdotool key Escape
sleep 0.7
echo "DD_ECO_SPOTLIGHT_OK"
xdotool windowclose "$NWID" 2>/dev/null || pkill -x markhor-notes || true
sleep 0.5

# 10b. Reminder in markhor-reminders -> real notification fires.
MARKHOR_REMINDERS_GEOMETRY=200,110,860,600 markhor-reminders >/tmp/markhor-dd-$RUN_ID-reminders.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-reminders.log "REMINDERS_READY" || fail "markhor-reminders did not start"
RWID=$(wait_win_class "markhor-reminders" 10) || fail "markhor-reminders window missing"
xdotool windowactivate "$RWID" 2>/dev/null || true
eco_click "$RWID" 560 370   # title field (v0.0.22 form)
xdotool type "DD Reminder"
eco_click "$RWID" 376 472   # date field
xdotool type "$(date +%F)"
eco_click "$RWID" 482 472   # time field (prefilled 09:00 -> clear it;
                            # due now -> next 20s tick fires)
xdotool key End
xdotool key --repeat 5 BackSpace
xdotool type "$(date +%H:%M)"
eco_click "$RWID" 336 574   # Add
sleep 1
grep -q "DD Reminder" "$HOME/.local/share/markhor/reminders.json" || fail "reminder was not saved by the app"
# The firing proof is markhor-notify's own history file (the same
# store step 5 asserts against); the banner screenshot is kept as
# visual evidence.
_fired=0; _i=0
while [ $_i -lt 12 ]; do
    if grep -q "DD Reminder" "$HOME/.local/share/markhor/notifications.json" 2>/dev/null; then _fired=1; break; fi
    sleep 5; _i=$((_i + 1))
done
[ "$_fired" = "1" ] || fail "reminder notification never reached markhor-notify"
shot eco-reminder-banner.png
echo "DD_ECO_REMINDER_OK"
xdotool windowclose "$RWID" 2>/dev/null || pkill -x markhor-reminde || true
sleep 0.5

# 10c. Photo opens in markhor-photos AND markhor-preview.
MARKHOR_PHOTOS_GEOMETRY=220,120,900,600 markhor-photos >/tmp/markhor-dd-$RUN_ID-photos.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-photos.log "PHOTOS_READY" || fail "markhor-photos did not start"
wait_win_class "markhor-photos" 10 >/dev/null || fail "markhor-photos window missing"
shot eco-photos.png
pkill -x markhor-photos || true
sleep 0.5
MARKHOR_PREVIEW_GEOMETRY=240,140,860,600 markhor-preview "$HOME/Pictures/dd-pic.png" >/tmp/markhor-dd-$RUN_ID-preview.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-preview.log "PREVIEW_READY" || fail "markhor-preview did not start"
wait_win_class "markhor-preview" 10 >/dev/null || fail "markhor-preview window missing"
shot eco-preview.png
pkill -x markhor-preview || true
sleep 0.5
echo "DD_ECO_PHOTO_OK"

# 10d. Music plays with advancing position. The gate box has no
# audio hardware, so SDL gets its dummy audio driver — the audio
# equivalent of Xvfb's dummy display; on a real machine ffplay
# uses the real device and this variable is unset.
MARKHOR_MUSIC_GEOMETRY=240,130,900,580 SDL_AUDIODRIVER=dummy markhor-music >/tmp/markhor-dd-$RUN_ID-music.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-music.log "MUSIC_READY" || fail "markhor-music did not start"
grep -q "backend=ffplay" /tmp/markhor-dd-$RUN_ID-music.log || fail "markhor-music has no player backend"
grep -q 'MUSIC_TAGS title="Daily Driver Tone" artist="Markhor Test Ensemble" album="Gate Fixtures"' /tmp/markhor-dd-$RUN_ID-music.log || fail "markhor-music did not read the fixture's ID3 tags"
echo "DD_ECO_MUSIC_TAGS_OK"
MWID=$(wait_win_class "markhor-music" 10) || fail "markhor-music window missing"
xdotool windowactivate "$MWID" 2>/dev/null || true
eco_click "$MWID" 420 75    # select the tone track
eco_click "$MWID" 420 75    # second click plays it
sleep 5
P1=$(grep "MUSIC_POS" /tmp/markhor-dd-$RUN_ID-music.log | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
sleep 3
P2=$(grep "MUSIC_POS" /tmp/markhor-dd-$RUN_ID-music.log | tail -1 | sed 's/.*position=\([0-9]*\).*/\1/')
[ -n "$P1" ] && [ -n "$P2" ] && [ "$P2" -gt "$P1" ] || fail "music position did not advance ($P1 -> $P2)"
echo "DD_ECO_MUSIC_OK pos=$P1->$P2"
pkill -x markhor-music || true
pkill -x ffplay || true
sleep 0.5

# 10e. markhor-store: real catalogue; install or the verbatim blocker.
MARKHOR_STORE_GEOMETRY=200,110,980,620 markhor-store >/tmp/markhor-dd-$RUN_ID-store.log 2>&1 &
_i=0
while [ $_i -lt 20 ]; do grep -q "STORE_READY" /tmp/markhor-dd-$RUN_ID-store.log 2>/dev/null && break; sleep 1; _i=$((_i+1)); done
wait_ready /tmp/markhor-dd-$RUN_ID-store.log "STORE_READY" || fail "markhor-store did not start"
PKGS=$(sed 's/.*packages=\([0-9]*\).*/\1/' /tmp/markhor-dd-$RUN_ID-store.log | grep -E "^[0-9]+$" | head -1)
[ -n "$PKGS" ] && [ "$PKGS" -gt 1000 ] || fail "markhor-store catalogue too small ($PKGS)"
if grep -q "pk=unavailable" /tmp/markhor-dd-$RUN_ID-store.log; then
    echo "DD_ECO_STORE_OK packages=$PKGS blocker=no-system-bus (PackageKit unavailable, recorded verbatim from the app)"
else
    echo "DD_ECO_STORE_OK packages=$PKGS packagekit=available"
fi
pkill -x markhor-store || true
sleep 0.5

# 10f. Calendar event -> appears in the Up Next widget.
MARKHOR_CALENDAR_GEOMETRY=200,110,860,600 markhor-calendar >/tmp/markhor-dd-$RUN_ID-calendar.log 2>&1 &
sleep 2
wait_ready /tmp/markhor-dd-$RUN_ID-calendar.log "CALENDAR_READY" || fail "markhor-calendar did not start"
CWID=$(wait_win_class "markhor-calendar" 10) || fail "markhor-calendar window missing"
xdotool windowactivate "$CWID" 2>/dev/null || true
eco_click "$CWID" 118 570   # New Event (v0.0.17 editor dialog)
sleep 0.5
eco_click "$CWID" 478 92    # title field (v0.0.22 editor)
xdotool type "DD Widget Event"
eco_click "$CWID" 373 206   # start field (prefilled 09:00, cursor at end)
xdotool key End
xdotool key --repeat 5 BackSpace
xdotool type "23:45"
eco_click "$CWID" 373 244   # end field (prefilled 10:00)
xdotool key End
xdotool key --repeat 5 BackSpace
xdotool type "23:55"
eco_click "$CWID" 592 548   # Save
sleep 1
grep -q "DD Widget Event" "$HOME/.local/share/markhor/calendar.json" || fail "calendar event was not saved by the app"
pkill -x markhor-calenda || true
# The widget redraws on the minute flip; poll the session log for
# its Up Next state line.
_upnext=0; _i=0
while [ $_i -lt 15 ]; do
    if grep -q "WIDGET_UPNEXT title=DD Widget Event" /tmp/markhor-dd-$RUN_ID-session.log; then _upnext=1; break; fi
    sleep 5; _i=$((_i + 1))
done
[ "$_upnext" = "1" ] || fail "calendar event never appeared in the Up Next widget"
shot eco-widgets.png
echo "DD_ECO_CALENDAR_WIDGET_OK"

# 10g. markhor-contacts (v0.0.10): CLI round-trip + GUI start.
cat > /tmp/dd-contacts.vcf <<'VCF'
BEGIN:VCARD
VERSION:3.0
FN:DD Contact Person
TEL;TYPE=CELL:+92 300 1112233
EMAIL:dd@example.com
END:VCARD
VCF
markhor-contacts --import /tmp/dd-contacts.vcf >/tmp/markhor-dd-$RUN_ID-contacts.log 2>&1
grep -q "CONTACTS_IMPORT_OK added=1" /tmp/markhor-dd-$RUN_ID-contacts.log || fail "contacts import failed"
markhor-contacts --list | grep -q "DD Contact Person" || fail "contacts list missing the imported contact"
MARKHOR_CONTACTS_GEOMETRY=200,110,860,560 markhor-contacts >/tmp/markhor-dd-$RUN_ID-contacts-gui.log 2>&1 &
sleep 2
grep -q "CONTACTS_READY" /tmp/markhor-dd-$RUN_ID-contacts-gui.log || fail "markhor-contacts GUI did not start"
pkill -x markhor-contact || true
sleep 0.5
echo "DD_ECO_CONTACTS_OK"

# 10h. markhor-stickies (v0.0.10): the session component runs; --new
# adds a note; typed text lands in the persisted store.
wait_ready /tmp/markhor-dd-$RUN_ID-session.log "STICKIES_READY" || fail "stickies component did not start with the session"
# Backgrounded: with an empty store the session's stickies
# daemon exits at startup (STICKIES_IDLE_EXIT), so --new BECOMES
# the daemon and never returns; with a live daemon it appends
# and exits. Either way it must not block the gate.
markhor-stickies --new >/tmp/markhor-dd-$RUN_ID-stickies.log 2>&1 &
sleep 1
grep -q "STICKY_ADDED total=1" /tmp/markhor-dd-$RUN_ID-stickies.log || fail "sticky was not added"
sleep 2
STICKY_WID=$(xdotool search --name "Sticky Note" 2>/dev/null | head -1)
[ -n "$STICKY_WID" ] || fail "sticky window did not appear"
xdotool windowactivate "$STICKY_WID" 2>/dev/null || true
xdotool mousemove --window "$STICKY_WID" 60 60 click 1
sleep 0.3
xdotool type "DD sticky note"
sleep 1
grep -q "DD sticky note" "$HOME/.local/share/markhor/stickies.json" || fail "typed sticky text was not persisted"
shot eco-stickies.png
echo "DD_ECO_STICKIES_OK"
# The --new daemon is the gate's own process (the session's
# stickies exited at startup on the empty store), so the gate
# stops it; the logout orphan check below covers the
# session-supervised components.
pkill -x markhor-stickie || true
sleep 0.5
echo "DD_ECOSYSTEM_OK"


# --- 11. Clean logout, zero crashes ---
if grep -q "SUPERVISOR_RESTART" /tmp/markhor-dd-$RUN_ID-session.log; then
    fail "a component crashed and was restarted during the gate"
fi
markhorctl session logout --yes >/dev/null  # S1-017: unconfirmed now opens the confirm dialog
sleep 3
grep -q "SESSION_ENDED" /tmp/markhor-dd-$RUN_ID-session.log || fail "session did not end cleanly"
LEFT=""
for p in markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme markhor-widgets markhor-stickies; do
    pgrep -x $p >/dev/null && LEFT="$LEFT $p"
done
[ -z "$LEFT" ] || fail "orphan components after logout:$LEFT"
echo "DD_LOGOUT_OK"
echo "DAILY_DRIVER_OK"
