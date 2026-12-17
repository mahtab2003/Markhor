#!/bin/sh
# v233-proof.sh — owner round 2 slice 10: replace every
# GTK thing (audit E2). Fixtures (named, disclosed):
# fake CUPS lpstat/lpoptions/lp recording argv (sandbox
# has no CUPS); MARKHOR_PORTAL_AGENTS_SESSION=1 serves the
# NM/BlueZ agents on the session bus so gdbus can drive
# them (real sessions register on the system bus; no
# NM/BlueZ here); a real GTK3 proof app compiled from
# scripts/v233-gtk-app.c against the system libgtk-3
# (sandbox has no mousepad/ristretto/firefox). Real
# paths smoked on the VPS after install. Comp-off,
# light+dark default, dark font17.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.233; mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/*.json
. scripts/proof-common.sh
export HOME="$PWD/target/v233-home-$RUN_ID"
export TMPDIR="$PWD/target/v233-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" \
  "$HOME/.local/share/applications" "$HOME/.config/autostart" \
  "$TMPDIR/run" "$TMPDIR/bin" "$TMPDIR/state" "$TMPDIR/docs"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = false\n' > "$HOME/.config/markhor/notify.toml"
printf 'comp_mode = "off"\n' > "$HOME/.config/markhor/wm.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy LANG=en_US.UTF-8
export MARKHOR_PORTAL_AGENTS_SESSION=1
CFG="$HOME/.config/markhor"
SW=1280; SH=720
MANIFEST="$OUT/manifest.json"
printf '{"checks":[\n' > "$MANIFEST"; SEP=""
add_check() { printf '%s%s\n' "$SEP" "$1" >> "$MANIFEST"; SEP=","; }

# --- fixtures: CUPS + autostart entries + docs ---
export NX233_LOG="$TMPDIR/fixture.log"; : > "$NX233_LOG"
cat > "$TMPDIR/bin/lpstat" <<'EOF'
#!/bin/sh
echo "lpstat $*" >> "$NX233_LOG"
case "$1" in
  -p) printf 'printer Office is idle.  enabled since today\nprinter PDF is idle.  enabled since today\n';;
  -d) echo "system default destination: Office";;
esac
EOF
cat > "$TMPDIR/bin/lpoptions" <<'EOF'
#!/bin/sh
echo "lpoptions $*" >> "$NX233_LOG"
printf 'ColorModel/Color Model: *RGB Gray\nDuplex/Two-Sided: *None DuplexNoTumble DuplexTumble\norientation-requested/Orientation: *3 4\nPageSize/Media Size: *A4 Letter\n'
EOF
cat > "$TMPDIR/bin/lp" <<'EOF'
#!/bin/sh
echo "lp $*" >> "$NX233_LOG"
echo "request id is Office-1 (1 file(s))"
EOF
chmod +x "$TMPDIR/bin/lpstat" "$TMPDIR/bin/lpoptions" "$TMPDIR/bin/lp"
export PATH="$TMPDIR/bin:$PATH"
printf 'hello print\n' > "$TMPDIR/docs/report.txt"
python3 -c "
from PIL import Image
Image.new('RGB',(640,400),(32,96,160)).save('$TMPDIR/docs/photo.png')
Image.new('RGB',(96,96),(64,128,255)).save('$HOME/Pictures/avatar.png')"
printf 'doc body\n' > "$TMPDIR/docs/notes.txt"
# Autostart: foreign agents + OnlyShowIn=GNOME must NOT
# run; a plain entry must.
cat > "$TMPDIR/bin/mine.sh" <<EOF
#!/bin/sh
touch "$TMPDIR/state/mine-ran"
EOF
chmod +x "$TMPDIR/bin/mine.sh"
for entry in "nm-applet|Network Applet|nm-applet|" \
             "blueman|Bluetooth Manager|blueman-applet|" \
             "gnome-keyring|Keyring|gnome-keyring-daemon|" \
             "update-notifier|Updates|update-notifier|" \
             "gnome-only|GNOME Only|$TMPDIR/bin/mine.sh|OnlyShowIn=GNOME;" \
             "mine|My Login App|$TMPDIR/bin/mine.sh|"; do
    _f=$(echo "$entry" | cut -d'|' -f1)
    _n=$(echo "$entry" | cut -d'|' -f2)
    _e=$(echo "$entry" | cut -d'|' -f3)
    _x=$(echo "$entry" | cut -d'|' -f4)
    printf '[Desktop Entry]\nType=Application\nName=%s\nExec=%s\n%s\n' \
        "$_n" "$_e" "$_x" > "$HOME/.config/autostart/$_f.desktop"
done
echo "V233_FIXTURES fake CUPS, session-bus agents, GTK3 proof app, autostart entries"

fail() {
    echo "V233_FAIL: $1"
    tail -30 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/app.log" 2>/dev/null || true
    tail -20 "$NX233_LOG" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; SES_PID=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
cleanup() {
    stop_app
    if [ -n "$SES_PID" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V233_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V233_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

start_session() {
    printf 'mode = "%s"\nicon_theme = "WhiteSur"\nwallpaper = "aurora-%s.png"\n' \
      "$1" "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "off"\n' > "$CFG/wm.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session $1"
    sleep 2
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
shot() {
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$TMPDIR/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$TMPDIR/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
}
wait_log() {
    i=0
    while [ $i -lt 80 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "wait $3 ($2)"
}
accent_px() { # count near-accent pixels in a shot
    python3 - "$OUT/$1" "$2" <<'PYEOF'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
target = tuple(int(sys.argv[2][i:i+2], 16) for i in (1, 3, 5))
n = 0
for px in im.getdata():
    if all(abs(px[i] - target[i]) < 28 for i in range(3)):
        n += 1
print(n)
PYEOF
}

# Compile the real GTK3 proof app against system libgtk-3.
gcc -O1 -o "$TMPDIR/gtk-proof" scripts/v233-gtk-app.c \
    /usr/lib/x86_64-linux-gnu/libgtk-3.so.0 \
    /usr/lib/x86_64-linux-gnu/libgdk-3.so.0 \
    /usr/lib/x86_64-linux-gnu/libgobject-2.0.so.0 \
    /usr/lib/x86_64-linux-gnu/libglib-2.0.so.0 \
    || fail "gtk proof app compile"

# ===== light session: hygiene + theme + portal =====
start_session light
# GTK before: same desktop, stock Adwaita forced.
GTK_THEME=Adwaita "$TMPDIR/gtk-proof" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2
shot gtk-before-adwaita.png
stop_app
BEFORE_ACCENT=$(accent_px gtk-before-adwaita.png "#0071e3")
echo "V233_GTK before accent_px=$BEFORE_ACCENT"
grep -q "SESSION_ENV XDG_CURRENT_DESKTOP=Markhor" "$TMPDIR/session.log" \
  || fail "session env"
for f in nm-applet blueman gnome-keyring update-notifier gnome-only; do
    grep -q "autostart-hidden $f.desktop" "$TMPDIR/session.log" \
      || fail "autostart hidden $f"
done
[ -f "$TMPDIR/state/mine-ran" ] || fail "plain autostart entry did not run"
echo "V233_AUTOSTART ok (foreign hidden, plain ran)"
grep -q "GTK_THEME_OK name=Markhor mode=light" "$TMPDIR/session.log" \
  || fail "gtk theme generated"
for f in gtk-3.0/gtk.css gtk-3.0/gtk-dark.css gtk-4.0/gtk.css gtk-4.0/gtk-dark.css; do
    [ -s "$HOME/.local/share/themes/Markhor/$f" ] || fail "theme file $f"
done
grep -q "accent_bg_color #0071e3" "$HOME/.config/gtk-4.0/gtk.css" \
  || fail "libadwaita marked block"
grep -q "PORTAL_READY" "$TMPDIR/session.log" || fail "portal ready"
echo "V233_THEME_FILES ok"

# GTK after, light: XSETTINGS publishes Markhor (no env).
"$TMPDIR/gtk-proof" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2
shot gtk-after-light.png
stop_app
AFTER_ACCENT=$(accent_px gtk-after-light.png "#0071e3")
echo "V233_GTK after-light accent_px=$AFTER_ACCENT"
[ "$AFTER_ACCENT" -gt 400 ] || fail "gtk light not themed (accent px)"
[ "$AFTER_ACCENT" -gt "$BEFORE_ACCENT" ] || fail "gtk after not more themed than before"

# Portal Settings appearance via gdbus.
gdbus call --session --dest org.freedesktop.impl.portal.desktop.markhor \
  --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.impl.portal.Settings.Read \
  org.freedesktop.appearance color-scheme > "$TMPDIR/settings-read.out" \
  || fail "portal settings read"
grep -q "uint32 2" "$TMPDIR/settings-read.out" \
  || fail "portal color-scheme light: $(cat "$TMPDIR/settings-read.out")"
echo "V233_PORTAL_SETTINGS ok $(cat "$TMPDIR/settings-read.out")"

# Portal FileChooser OpenFile: panel shot, choose notes.txt.
( gdbus call --session --dest org.freedesktop.impl.portal.desktop.markhor \
  --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.impl.portal.FileChooser.OpenFile \
  /org/freedesktop/portal/desktop/request/test1 "" "" "Open a document" \
  "{'current_folder': <[$(python3 -c "import sys; print(', '.join('byte 0x%02x' % b for b in sys.argv[1].encode()))" "$TMPDIR/docs")]>}" \
  > "$TMPDIR/openfile.out" 2>&1 ) &
sleep 2
shot portal-open-panel.png
xdotool key Down; sleep 0.5; xdotool key Return; sleep 1
# If selection needed a second Enter (folder nav), send it.
if [ ! -s "$TMPDIR/openfile.out" ]; then
    xdotool key Return; sleep 1
fi
wait_log "$TMPDIR/openfile.out" "uint32 0" "openfile response"
grep -q "notes.txt\|photo.png\|report.txt" "$TMPDIR/openfile.out" \
  || fail "openfile uri: $(cat "$TMPDIR/openfile.out")"
echo "V233_PORTAL_OPENFILE ok $(cat "$TMPDIR/openfile.out")"

# NM SecretAgent simulated: password sheet, type, Join.
( gdbus call --session --dest org.freedesktop.impl.portal.desktop.markhor \
  --object-path /org/freedesktop/NetworkManager/SecretAgent \
  --method org.freedesktop.NetworkManager.SecretAgent.GetSecrets \
  "{'connection': {'id': <'HomeWiFi'>}}" \
  /org/freedesktop/NetworkManager/Settings/1 \
  802-11-wireless-security "[]" 1 \
  > "$TMPDIR/nm.out" 2>&1 ) &
sleep 2
shot nm-password-sheet.png
xdotool mousemove 600 390 click 1; sleep 0.5
xdotool type "fixture-wifi-secret"; sleep 0.5
shot nm-password-sheet-typed.png
xdotool key Return; sleep 1
wait_log "$TMPDIR/nm.out" "psk" "nm secret result"
grep -q "fixture-wifi-secret" "$TMPDIR/nm.out" || fail "nm secret value"
if grep -q "fixture-wifi-secret" "$TMPDIR/session.log"; then
    fail "wifi secret leaked into session log"
fi
echo "V233_NM_AGENT ok (secret returned, not logged)"

# BlueZ pairing simulated: confirmation sheet, Pair.
( gdbus call --session --dest org.freedesktop.impl.portal.desktop.markhor \
  --object-path /org/markhor/bluez/agent \
  --method org.bluez.Agent1.RequestConfirmation \
  /org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF 123456 \
  > "$TMPDIR/bt.out" 2>&1; echo "exit=$?" >> "$TMPDIR/bt.out" ) &
sleep 2
shot bluez-pair-sheet.png
xdotool mousemove 690 430 click 1; sleep 0.5
xdotool key Return; sleep 1
wait_log "$TMPDIR/bt.out" "exit=0" "bluez confirm"
echo "V233_BLUEZ_AGENT ok"

# Print sheet via markhor-portal: copies+, Gray, Print (Enter).
markhor-portal --print-sheet "$TMPDIR/docs/photo.png" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2
shot print-sheet-light.png
grep -q "PRINT_SHEET.*printers=2" "$TMPDIR/app.log" || fail "print sheet printers"
# Click copies + and Gray by measured card geometry:
# card w=540 centred in 900x620 window at 240,120.
python3 - <<'PYEOF'
# geometry only; clicks issued by xdotool below
print("print clicks")
PYEOF
xdotool mousemove 643 262 click 1; sleep 0.7   # copies +
xdotool mousemove 650 364 click 1; sleep 0.7   # Gray
shot print-sheet-light-chosen.png
xdotool key Return; sleep 1
grep -q "SHEET_RESULT Sent to Office" "$TMPDIR/app.log" \
  || fail "print sheet result: $(cat "$TMPDIR/app.log")"
grep -q "lp -d Office -n 2" "$NX233_LOG" || fail "lp argv copies: $(cat "$NX233_LOG")"
grep -q "ColorModel=Gray" "$NX233_LOG" || fail "lp argv colour: $(cat "$NX233_LOG")"
echo "V233_PRINT_SHEET ok $(grep '^lp ' "$NX233_LOG" | tail -1)"
stop_app

# Alert + colour sheets.
markhor-portal --alert "Delete this file?" "This cannot be undone." \
  "Cancel|!Delete" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot alert-sheet-light.png
xdotool key Escape; sleep 1
grep -q "SHEET_RESULT cancelled" "$TMPDIR/app.log" || fail "alert cancel"
stop_app
markhor-portal --colour "Accent colour" "#0071e3" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot colour-panel-light.png
xdotool key Return; sleep 1
grep -q "SHEET_RESULT #0071e3" "$TMPDIR/app.log" || fail "colour choose"
stop_app
echo "V233_SHEETS ok"

# Settings Appearance (toggle) + Login Items (hidden reasons).
markhor-settings --page appearance >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot light-settings-appearance.png; stop_app
markhor-settings --page login-items >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot light-settings-login-items.png; stop_app

# Escape hatch: gtk_follow_theme off -> Adwaita + block removed.
printf 'gtk_follow_theme = false\n' > "$CFG/metrics.toml"
sleep 2
grep -q "GTK_THEME_OFF published=Adwaita" "$TMPDIR/session.log" \
  || fail "escape hatch off"
if grep -q "markhor-gtk-theme:begin" "$HOME/.config/gtk-4.0/gtk.css"; then
    fail "marked block not removed on escape"
fi
rm -f "$CFG/metrics.toml"; sleep 2
grep -q "accent_bg_color" "$HOME/.config/gtk-4.0/gtk.css" \
  || fail "marked block not restored"
echo "V233_ESCAPE_HATCH ok"
stop_session

# ===== dark + font17 =====
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
start_session dark
grep -q "GTK_THEME_OK name=Markhor mode=dark" "$TMPDIR/session.log" \
  || fail "gtk theme dark"
"$TMPDIR/gtk-proof" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2
shot gtk-after-dark-font17.png
stop_app
DARK_ACCENT=$(accent_px gtk-after-dark-font17.png "#0a84ff")
echo "V233_GTK after-dark-font17 accent_px=$DARK_ACCENT"
[ "$DARK_ACCENT" -gt 400 ] || fail "gtk dark not themed"
markhor-settings --page appearance >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot dark-font17-settings-appearance.png; stop_app
markhor-preview "$TMPDIR/docs/photo.png" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2
xdotool key ctrl+super+p; sleep 2
shot dark-font17-preview-print-sheet.png
grep -q "PREVIEW_PRINT_SHEET" "$TMPDIR/app.log" \
  || fail "preview print sheet: $(cat "$TMPDIR/app.log")"
xdotool key Escape; sleep 1
grep -q "PREVIEW_PRINT_CANCELLED" "$TMPDIR/app.log" \
  || fail "preview print cancel"
stop_app
stop_session
rm -f "$CFG/metrics.toml"

# Dark default (no font17) GTK + appearance.
start_session dark
"$TMPDIR/gtk-proof" >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot gtk-after-dark.png; stop_app
markhor-settings --page appearance >"$TMPDIR/app.log" 2>&1 &
APP_PID=$!; sleep 2; shot dark-settings-appearance.png; stop_app
stop_session

scripts/audit-gtk-surfaces.sh || fail "gtk surfaces audit"
printf '\n]}\n' >> "$MANIFEST"
# Before shot is a legit Adwaita content window (pure
# white interior) — excluded by bounds, per audit doc.
printf '{"gtk-before-adwaita.png": [[40, 30, 560, 500]]}\n' \
    > "$OUT/exclusions.json"
python3 scripts/audit-broken-spaces.py "$OUT" "$OUT/exclusions.json" \
    || fail "broken spaces audit"
echo "V233_PROOF_OK shots=$(ls "$OUT"/*.png | wc -l)"
