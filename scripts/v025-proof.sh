#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v025-proof.sh — v0.0.25 proof, real XTest input, comp-on:
#  (1) Files tabs: new/switch/close, per-tab folder, persistence
#      across relaunch (files-ui.toml disk-asserted).
#  (2) Contacts groups: GUI create (Ctrl+Shift+N dialog), CLI
#      add/rename/list with honest failures, membership persisted
#      in contacts.json and shown after relaunch. (Groups GUI
#      already existed; matrix row was stale — CLI + discover-
#      ability + pruning are the new parts.)
#  (3) Font Book: GUI validate + install + remove of a real font,
#      corrupt .ttf rejected by content (never copied), system
#      font removal refused, CLI install/remove round-trip.
# Captures docs/screenshots/v0.0.25/ (light + dark).
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null || true
export PATH="$PWD/target/debug:$PWD/assets/terminal:$PATH"
OUT=docs/screenshots/v0.0.25
mkdir -p "$OUT"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "V025_FAIL: $1"; exit 1; }
W=1920; H=1080
export HOME="$PWD/target/v025-home-$RUN_ID"
export TMPDIR="$PWD/target/v025-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/.cache/markhor" "$HOME/Pictures" "$HOME/Documents" \
  "$HOME/Desktop" "$HOME/Downloads" "$HOME/Music" "$TMPDIR"
cp assets/applications/*.desktop "$HOME/.local/share/applications/" 2>/dev/null || true
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
printf 'alpha report\n' > "$HOME/Documents/alpha-report.txt"
printf 'beta notes\n' > "$HOME/Documents/beta-notes.txt"
printf 'holiday\n' > "$HOME/Pictures/holiday.txt"
printf 'beach\n' > "$HOME/Pictures/beach.txt"
# Real font to install + a corrupt impostor with a .ttf name.
SYSFONT=$(fc-list | grep -i "DejaVuSansMono.ttf" | head -1 | cut -d: -f1)
[ -n "$SYSFONT" ] && [ -f "$SYSFONT" ] || fail "no system DejaVuSansMono.ttf to seed"
cp "$SYSFONT" "$HOME/TestFont.ttf"
printf 'hello, definitely not a font\n' > "$HOME/fake.ttf"
# Contacts seed via the real import CLI.
cat > "$TMPDIR/seed.vcf" <<'EOF'
BEGIN:VCARD
VERSION:3.0
FN:Ada Lovelace
TEL:+44 20 7946 0001
EMAIL:ada@example.com
END:VCARD
BEGIN:VCARD
VERSION:3.0
FN:Grace Hopper
TEL:+1 555 0102
EMAIL:grace@example.com
END:VCARD
EOF
markhor-contacts --import "$TMPDIR/seed.vcf" > "$TMPDIR/import.log" 2>&1
grep -q "CONTACTS_IMPORT_OK added=2" "$TMPDIR/import.log" || fail "contacts seed import"

export XDG_RUNTIME_DIR="$TMPDIR/run"
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS DBUS_PID
SLOG="$TMPDIR/session.log"
cleanup() {
    for p in markhor-session markhor-wm markhor-panel markhor-dock markhor-launcher markhor-notify markhor-theme \
             markhor-widgets markhor-files markhor-contacts markhor-fonts; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${DBUS_PID:-}" ] && kill $DBUS_PID 2>/dev/null || true
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
}
trap cleanup EXIT
cap() {
    _ov=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY 2>/dev/null | grep -o "0x[0-9a-f]*" | head -1)
    OV_ID="$_ov" OV_W=$W OV_H=$H OV_OUT="$TMPDIR/cap.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d = open('$TMPDIR/cap.rgb','rb').read()
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT/$1.png')
"
    rm -f "$TMPDIR/cap.rgb"
    echo "CAP_OK $1"
}
wait_log() {
    i=0; _max=$((${4:-30} * 2))
    while [ $i -lt $_max ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    echo "--- tail $1"; tail -20 "$1" 2>/dev/null || true
    fail "timeout waiting for $3 ($2)"
}

Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP
markhor-session >"$SLOG" 2>&1 &
i=0
while [ $i -lt 40 ]; do grep -q SESSION_STARTED "$SLOG" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
grep -q SESSION_STARTED "$SLOG" || { tail -20 "$SLOG"; fail "session did not start"; }

# --- (1) Files tabs ---
setsid env MARKHOR_FILES_GEOMETRY=80,60,1100,560 markhor-files "$HOME/Documents" \
    >"$TMPDIR/files.log" 2>&1 &
sleep 2.5
FWID=$(xdotool search --class Markhor-files | head -1)
[ -n "$FWID" ] || fail "files window missing"
xdotool windowactivate "$FWID" 2>/dev/null || true; sleep 0.5
wait_log "$TMPDIR/files.log" "FILES_TABS_RESTORED count=1" "one tab at launch" 10
cap light-files-one-tab
xdotool key ctrl+t; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_NEW count=2" "ctrl+t new tab" 10
# Sidebar Pictures: client (95,161) -> root (175,221).
xdotool mousemove 175 243 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_NAV path=$HOME/Pictures" "tab2 navigates to Pictures" 10
cap light-files-two-tabs
xdotool key ctrl+Tab; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_SWITCH index=0 .*Documents" "ctrl+tab back to Documents tab" 10
cap light-files-tab-switched
# Click tab 2 pill: client (536,94) -> root (616,154).
xdotool mousemove 616 154 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_SWITCH index=1 .*Pictures" "click tab 2" 10
# '+' button: client (664,94) -> root (744,154).
xdotool mousemove 744 154 click 1; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_NEW count=3" "plus button new tab" 10
cap light-files-three-tabs
xdotool key ctrl+w; sleep 0.8
wait_log "$TMPDIR/files.log" "FILES_TAB_CLOSE count=2" "ctrl+w closes tab" 10
echo "FILES_TABS_GUI_OK"
grep -q "Documents" "$HOME/.config/markhor/files-ui.toml" \
    || fail "files-ui.toml missing Documents tab: $(cat "$HOME/.config/markhor/files-ui.toml" 2>/dev/null)"
grep -q "Pictures" "$HOME/.config/markhor/files-ui.toml" \
    || fail "files-ui.toml missing Pictures tab"
echo "FILES_TABS_PERSISTED_OK"
pkill -x markhor-files 2>/dev/null || true; sleep 0.7
setsid env MARKHOR_FILES_GEOMETRY=80,60,1100,560 markhor-files \
    >"$TMPDIR/files2.log" 2>&1 &
sleep 2.5
wait_log "$TMPDIR/files2.log" "FILES_TABS_RESTORED count=2" "tabs restored on relaunch" 10
# Click tab 1 so the restored capture differs from the pre-close state.
xdotool mousemove 392 154 click 1; sleep 0.8
wait_log "$TMPDIR/files2.log" "FILES_TAB_SWITCH index=0 .*Documents" "restored tab 1 clickable" 10
xdotool mousemove 320 215 click 1; sleep 0.8
cap light-files-tabs-restored
pkill -x markhor-files 2>/dev/null || true; sleep 0.7

# --- (2) Contacts groups ---
setsid env MARKHOR_CONTACTS_GEOMETRY=80,60,980,620 markhor-contacts \
    >"$TMPDIR/contacts.log" 2>&1 &
sleep 2.5
CWID=$(xdotool search --name '^Contacts$' | head -1)
[ -n "$CWID" ] || fail "contacts window missing"
xdotool windowactivate "$CWID" 2>/dev/null || true; sleep 0.5
cap light-contacts
xdotool key ctrl+shift+n; sleep 0.8
cap light-contacts-new-group-dialog
xdotool type --delay 30 "Family"; sleep 0.4
xdotool key Return; sleep 0.8
wait_log "$TMPDIR/contacts.log" "CONTACTS_GROUP_NEW name=Family" "GUI group create" 10
cap light-contacts-group-created
pkill -x markhor-contact 2>/dev/null || true; sleep 0.7
markhor-contacts --group-add Family Ada >"$TMPDIR/g1.log" 2>&1 \
    || fail "group-add Ada: $(cat "$TMPDIR/g1.log")"
grep -q "CONTACTS_GROUP_ADD_OK" "$TMPDIR/g1.log" || fail "group-add marker"
if markhor-contacts --group-add Family Ada >"$TMPDIR/g2.log" 2>&1; then
    fail "duplicate group-add should fail"
fi
grep -q "CONTACTS_GROUP_ADD_FAIL" "$TMPDIR/g2.log" || fail "duplicate add honest fail"
markhor-contacts --group-rename Family Kin >"$TMPDIR/g3.log" 2>&1 \
    || fail "group-rename: $(cat "$TMPDIR/g3.log")"
markhor-contacts --list >"$TMPDIR/g4.log" 2>&1
grep -q "GROUP Kin members=1" "$TMPDIR/g4.log" || fail "list shows Kin members=1: $(cat "$TMPDIR/g4.log")"
python3 - "$HOME/.local/share/markhor/contacts.json" <<'PYEOF' || fail "contacts.json group state wrong"
import json, sys
store = json.load(open(sys.argv[1]))
groups = {g["name"]: g["members"] for g in store["groups"]}
assert "Kin" in groups and len(groups["Kin"]) == 1, groups
ada = [c for c in store["contacts"] if "Ada" in (c.get("first","") + c.get("last",""))]
assert ada and ada[0]["id"] in groups["Kin"], (ada, groups)
print("CONTACTS_GROUP_DISK_OK", groups)
PYEOF
echo "CONTACTS_GROUPS_CLI_OK"
setsid env MARKHOR_CONTACTS_GEOMETRY=80,60,980,620 markhor-contacts \
    >"$TMPDIR/contacts2.log" 2>&1 &
sleep 2.5
wait_log "$TMPDIR/contacts2.log" "CONTACTS_READY count=2 groups=1" "contacts relaunch with group" 10
# Click Kin group row: client (146,79) -> root (226,139).
xdotool mousemove 226 139 click 1; sleep 0.8
cap light-contacts-group-filter
pkill -x markhor-contact 2>/dev/null || true; sleep 0.7

# --- (3) Font Book validate / install / remove ---
setsid env MARKHOR_FONTS_GEOMETRY=80,60,940,600 markhor-fonts \
    >"$TMPDIR/fonts.log" 2>&1 &
sleep 3
TWID=$(xdotool search --name '^Fonts$' | head -1)
[ -n "$TWID" ] || fail "fonts window missing"
xdotool windowactivate "$TWID" 2>/dev/null || true; sleep 0.5
cap light-fonts
# Install field client (437,513) -> root (517,573).
xdotool mousemove 517 573 click 1; sleep 0.4
xdotool type --delay 5 "$HOME/TestFont.ttf"; sleep 0.5
# Validate button root (726,573).
xdotool mousemove 726 573 click 1; sleep 1
wait_log "$TMPDIR/fonts.log" "FONTS_VALIDATE_OK .*DejaVu Sans Mono" "GUI validate real font" 10
cap light-fonts-validated
# Install Font button root (828,573).
xdotool mousemove 828 573 click 1; sleep 3.5
wait_log "$TMPDIR/fonts.log" "FONTS_INSTALLED .*/.local/share/fonts/TestFont.ttf" "GUI install" 10
[ -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "installed font not on disk"
cap light-fonts-installed
markhor-fonts --list-user >"$TMPDIR/f1.log" 2>&1
grep -q "DejaVu Sans Mono" "$TMPDIR/f1.log" || fail "list-user shows installed family: $(cat "$TMPDIR/f1.log")"
echo "FONTS_GUI_INSTALL_OK"
# Remove button root (942,573) — installed family is selected.
xdotool mousemove 942 573 click 1; sleep 2.5
wait_log "$TMPDIR/fonts.log" "FONTS_REMOVED .*/.local/share/fonts/TestFont.ttf" "GUI remove" 10
[ ! -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "font still on disk after GUI remove"
cap light-fonts-removed
pkill -x markhor-fonts 2>/dev/null || true; sleep 0.7
# Corrupt font: validate + install must fail, nothing copied.
if markhor-fonts --validate "$HOME/fake.ttf" >"$TMPDIR/f2.log" 2>&1; then
    fail "validate of fake.ttf should fail"
fi
grep -q "FONTS_VALIDATE_FAIL" "$TMPDIR/f2.log" || fail "validate honest fail marker"
if markhor-fonts --install "$HOME/fake.ttf" >"$TMPDIR/f3.log" 2>&1; then
    fail "install of fake.ttf should fail"
fi
grep -q "FONTS_INSTALL_FAIL" "$TMPDIR/f3.log" || fail "install honest fail marker"
[ ! -f "$HOME/.local/share/fonts/fake.ttf" ] || fail "corrupt font was copied into user dir"
echo "FONTS_CORRUPT_REJECTED_OK"
# CLI round-trip + system-font refusal.
markhor-fonts --install "$HOME/TestFont.ttf" >"$TMPDIR/f4.log" 2>&1 \
    || fail "CLI install: $(cat "$TMPDIR/f4.log")"
[ -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "CLI installed font missing"
if markhor-fonts --remove "DejaVu Sans" >"$TMPDIR/f5.log" 2>&1; then
    fail "removing system family should fail"
fi
grep -q "FONTS_REMOVE_FAIL" "$TMPDIR/f5.log" || fail "system remove honest fail"
[ -f "$SYSFONT" ] || fail "system font file was touched"
markhor-fonts --remove "TestFont.ttf" >"$TMPDIR/f6.log" 2>&1 \
    || fail "CLI remove: $(cat "$TMPDIR/f6.log")"
[ ! -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "font still on disk after CLI remove"
echo "FONTS_CLI_ROUNDTRIP_OK"

# --- Dark captures ---
markhor-fonts --install "$HOME/TestFont.ttf" >/dev/null 2>&1 || fail "reinstall for dark shot"
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 2
setsid env MARKHOR_FILES_GEOMETRY=80,60,1100,560 markhor-files \
    >"$TMPDIR/files-dark.log" 2>&1 &
sleep 2.5
cap dark-files-tabs
pkill -x markhor-files 2>/dev/null || true; sleep 0.7
setsid env MARKHOR_CONTACTS_GEOMETRY=80,60,980,620 markhor-contacts \
    >"$TMPDIR/contacts-dark.log" 2>&1 &
sleep 2.5
xdotool mousemove 226 139 click 1; sleep 0.8
cap dark-contacts-group
pkill -x markhor-contact 2>/dev/null || true; sleep 0.7
setsid env MARKHOR_FONTS_GEOMETRY=80,60,940,600 markhor-fonts \
    >"$TMPDIR/fonts-dark.log" 2>&1 &
sleep 3
TWID=$(xdotool search --name '^Fonts$' | head -1)
[ -n "$TWID" ] && xdotool windowactivate "$TWID" 2>/dev/null || true
sleep 1.5
cap dark-fonts
pkill -x markhor-fonts 2>/dev/null || true; sleep 0.5
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

python3 - <<'PYEOF'
import hashlib, os
OUT = "docs/screenshots/v0.0.25"
names = sorted(f for f in os.listdir(OUT) if f.endswith(".png"))
assert len(names) >= 10, names
hashes = {}
for n in names:
    h = hashlib.md5(open(os.path.join(OUT, n), "rb").read()).hexdigest()
    assert h not in hashes, f"byte-identical duplicates: {n} == {hashes[h]}"
    hashes[h] = n
print(f"SHOTS_OK count={len(names)} duplicates=0")
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit failed"
echo "V025_PROOF_OK"
