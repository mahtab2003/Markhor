#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v051-proof.sh — v0.0.51 proof: Contacts photos. CLI
# --set-photo/--remove-photo (ambiguity + invalid image fail
# nonzero, store untouched), photo file persisted beside
# contacts.json, vCard PHOTO export (folded) -> fresh-store
# import round-trip byte-identical, GUI Add Photo dialog
# (JPEG), circular avatars in list + detail header, initials
# fallback (no photo / missing file / corrupt file), GUI
# Remove Photo prunes the file, context menu photo items.
# Real interactions under Xvfb, segment + log + persisted
# assertions, light+dark captures docs/screenshots/v0.0.51/.
# PID-scoped cleanup only.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.51
mkdir -p "$OUT"; rm -f "$OUT"/*.png
. "$(dirname "$0")/proof-common.sh"
fail() {
    echo "V051_FAIL: $1"
    tail -8 "$TMPDIR/con.log" 2>/dev/null || true
    exit 1
}
W=1920; H=1080
export HOME="$PWD/target/v051-home-$RUN_ID"
export TMPDIR="$PWD/target/v051-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/contact-photos" \
  "$HOME/Pictures" "$TMPDIR"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
python3 - "$HOME" <<'PYEOF'
import json, os, sys
from PIL import Image, ImageDraw
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
# Real generated photo fixtures: a portrait-ish PNG and JPEG.
img = Image.new("RGB", (240, 240), (38, 92, 160))
d = ImageDraw.Draw(img)
for y in range(240):
    d.line([(0, y), (240, y)], fill=(38 + y // 3, 92, 190 - y // 4))
d.ellipse([70, 45, 170, 145], fill=(242, 198, 160))
d.ellipse([45, 150, 195, 270], fill=(196, 48, 72))
d.ellipse([98, 88, 112, 102], fill=(30, 30, 30))
d.ellipse([128, 88, 142, 102], fill=(30, 30, 30))
img.save(os.path.join(home, "Pictures/ada.png"))
img2 = Image.new("RGB", (240, 240), (20, 130, 90))
d2 = ImageDraw.Draw(img2)
for y in range(240):
    d2.line([(0, y), (240, y)], fill=(20, 100 + y // 3, 90))
d2.ellipse([70, 45, 170, 145], fill=(250, 220, 180))
d2.ellipse([45, 150, 195, 270], fill=(240, 170, 30))
img2.save(os.path.join(home, "Pictures/grace.jpg"), quality=90)
open(os.path.join(home, "Pictures/not-a-photo.png"), "w").write("hello")
# Old-shape store (no photo field) + legacy fields on Grace;
# Ada Wong references a corrupt photo file (initials fallback).
open(os.path.join(data, "contact-photos/corrupt.png"), "wb").write(b"\x89PNG junk")
con = {"sort": "first", "groups": [], "contacts": [
    {"id": "c1", "first": "Ada", "last": "Lovelace",
     "phones": ["+44 20 111"], "emails": ["ada@example.com"],
     "address": "12 Analytical Way", "birthday": "1815-12-10",
     "org": "Engines Ltd", "notes": "First programmer"},
    {"id": "c2", "first": "Ada", "last": "Wong",
     "phones": ["+1 555 222"], "emails": ["wong@example.com"],
     "address": "", "birthday": "", "org": "", "notes": "",
     "photo": "corrupt.png"},
    {"id": "c3", "name": "Grace Hopper", "phone": "+1 555 010",
     "email": "grace@example.com", "address": "", "birthday": "",
     "org": "Navy", "notes": ""}]}
json.dump(con, open(os.path.join(data, "contacts.json"), "w"))
print("V051_SEED_OK")
PYEOF

# --- CLI: ambiguity + invalid image fail, store untouched. ---
STORE="$HOME/.local/share/markhor/contacts.json"
SUM0=$(md5sum "$STORE" | cut -d' ' -f1)
if markhor-contacts --set-photo Ada "$HOME/Pictures/ada.png" >"$TMPDIR/cli.log" 2>&1; then
    fail "ambiguous --set-photo succeeded"
fi
grep -q "CONTACTS_SET_PHOTO_FAIL ambiguous" "$TMPDIR/cli.log" || fail "ambiguity marker"
if markhor-contacts --set-photo Lovelace "$HOME/Pictures/not-a-photo.png" >"$TMPDIR/cli.log" 2>&1; then
    fail "invalid --set-photo succeeded"
fi
grep -q "CONTACTS_SET_PHOTO_FAIL photo must be a PNG or JPEG" "$TMPDIR/cli.log" \
  || fail "invalid-image marker"
[ "$(md5sum "$STORE" | cut -d' ' -f1)" = "$SUM0" ] || fail "failed CLI mutated the store"
# Corrupt referenced photo loads as no photo.
markhor-contacts --list >"$TMPDIR/cli.log" 2>&1
grep -q "Ada Wong | +1 555 222 | wong@example.com | photo=no" "$TMPDIR/cli.log" \
  || fail "corrupt photo did not fall back"
# Set Ada's photo (PNG) for real.
markhor-contacts --set-photo Lovelace "$HOME/Pictures/ada.png" >"$TMPDIR/cli.log" 2>&1 \
  || fail "set-photo PNG failed"
grep -q "CONTACTS_SET_PHOTO_OK name=Ada Lovelace type=PNG" "$TMPDIR/cli.log" \
  || fail "set-photo marker"
python3 - "$HOME" <<'PYEOF' || fail "photo not persisted correctly"
import glob, json, os, sys
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
store = json.load(open(os.path.join(data, "contacts.json")))
ada = [c for c in store["contacts"] if c["id"] == "c1"][0]
assert ada["photo"].startswith("c1-") and ada["photo"].endswith(".png"), ada
assert ada["name"] == "Ada Lovelace" and ada["phone"] == "+44 20 111", ada
saved = open(os.path.join(data, "contact-photos", ada["photo"]), "rb").read()
assert saved == open(os.path.join(home, "Pictures/ada.png"), "rb").read()
files = sorted(os.path.basename(f) for f in glob.glob(data + "/contact-photos/*"))
assert files == [ada["photo"]], files  # corrupt.png pruned on save
print("CONTACTS_PHOTO_PERSIST_OK", ada["photo"])
PYEOF
# vCard export -> fresh store import -> photo bytes identical.
markhor-contacts --export "$TMPDIR/all.vcf" >"$TMPDIR/cli.log" 2>&1
grep -q "CONTACTS_EXPORT_OK count=3" "$TMPDIR/cli.log" || fail "export"
python3 - "$TMPDIR/all.vcf" <<'PYEOF' || fail "vCard PHOTO export wrong"
import sys
lines = open(sys.argv[1], "rb").read().split(b"\r\n")
assert all(len(l) <= 75 for l in lines), [len(l) for l in lines if len(l) > 75]
assert any(l.startswith(b"PHOTO;ENCODING=b;TYPE=PNG:") for l in lines)
assert any(l.startswith(b" ") for l in lines), "no folded continuation"
print("VCARD_PHOTO_EXPORT_OK")
PYEOF
HOME2="$PWD/target/v051-home2-$RUN_ID"
mkdir -p "$HOME2/.local/share/markhor"
HOME="$HOME2" markhor-contacts --import "$TMPDIR/all.vcf" >"$TMPDIR/cli.log" 2>&1
grep -q "CONTACTS_IMPORT_OK added=3 total=3" "$TMPDIR/cli.log" || fail "re-import"
HOME="$HOME2" markhor-contacts --export "$TMPDIR/all2.vcf" >"$TMPDIR/cli.log" 2>&1
python3 - "$TMPDIR/all.vcf" "$TMPDIR/all2.vcf" "$HOME/Pictures/ada.png" <<'PYEOF' || fail "vCard photo round-trip bytes differ"
import base64, sys
def photo_bytes(path):
    lines, cur = [], None
    for raw in open(path, "rb").read().decode().split("\r\n"):
        if raw.startswith(" ") and cur is not None:
            cur += raw[1:]
        else:
            if cur is not None:
                lines.append(cur)
            cur = raw
    lines.append(cur)
    for l in lines:
        if l.startswith("PHOTO"):
            return base64.b64decode(l.split(":", 1)[1])
    return None
orig = open(sys.argv[3], "rb").read()
assert photo_bytes(sys.argv[1]) == orig, "export != fixture"
assert photo_bytes(sys.argv[2]) == orig, "round-trip != fixture"
print("VCARD_PHOTO_ROUNDTRIP_OK")
PYEOF
rm -rf "$HOME2"

export MARKHOR_SCENE_STATS="$TMPDIR/scene.log"
: > "$MARKHOR_SCENE_STATS"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
cleanup() {
    kill_pid "${APP_PID:-}"
    kill_pid "${_XV:-}"
    if [ -z "${V051_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V051_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT
cap() { scrot -a "$2" -o "$OUT/$1.png" || fail "capture $1"; echo "CAP_OK $1"; }
mark() { wc -l < "$MARKHOR_SCENE_STATS" 2>/dev/null || echo 0; }
seg_check() {
    python3 - "$MARKHOR_SCENE_STATS" "$1" "$2" "$3" "$4" "$5" "$6" <<'PYEOF' || fail "scene segment $2"
import sys
path, start, label, pid = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
lo, hi, expr = int(sys.argv[5]), int(sys.argv[6]), sys.argv[7]
frames = []
for i, line in enumerate(open(path)):
    if i < start:
        continue
    p = line.split()
    if len(p) != 6 or (pid != "0" and p[1] != pid):
        continue
    painted, total = p[5].split("/")
    if lo <= int(total) <= hi:
        frames.append((int(p[3]), int(p[4]), int(painted), int(total)))
print(f"SEG {label} frames={len(frames)} presented={sum(f[1] for f in frames)} "
      f"painted={sum(f[2] for f in frames)} detail={frames}")
assert frames, f"{label}: no scene frames pid={pid} total in [{lo},{hi}]"
assert eval(expr), f"{label}: {expr} over {frames}"
print(f"SEG_OK {label}")
PYEOF
}
focus_win() {
    _wid=$(xdotool search --onlyvisible --name "$1" | head -1)
    [ -n "$_wid" ] || fail "window $1 not found"
    xdotool windowfocus --sync "$_wid" 2>/dev/null || true
    sleep 0.3
}
stop_app() {
    for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$APP_PID"; sleep 0.5; APP_PID=""
}
Xvfb $DISP -screen 0 ${W}x${H}x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
xdotool mousemove 10 10

# --- GUI light: Ada photo in list + detail, initials others.
# Window 110,60 980x620. List rows rel y 110/162/214 (h46);
# editor buttons rel y 536..562.
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q "CONTACTS_READY count=3" "$TMPDIR/con.log" || fail "contacts did not start"
focus_win "Contacts"
cap light-contacts-photo 110,60,980,620
# Select Grace (third row), Add Photo -> path dialog (JPEG).
xdotool mousemove 250 297 click 1; sleep 0.7
xdotool mousemove 708 609 click 1; sleep 0.7
M=$(mark)
xdotool key ctrl+a; xdotool type --delay 15 "$HOME/Pictures/grace.jpg"; sleep 0.7
seg_check "$M" con-photo-dialog-type "$APP_PID" 5 5 \
  "any(f[2] >= 1 for f in frames) and all(f[2] <= 2 for f in frames)"
cap light-contacts-photo-dialog 110,60,980,620
# Dialog OK rel (568..660, 274..300) -> abs (724, 347).
xdotool mousemove 724 347 click 1; sleep 1
grep -q "CONTACTS_PHOTO_SET id=c3 type=JPEG" "$TMPDIR/con.log" \
  || fail "GUI set-photo (JPEG) not logged"
cap light-contacts-photo-set 110,60,980,620
python3 - "$HOME" <<'PYEOF' || fail "GUI photo not persisted"
import glob, json, os, sys
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
store = json.load(open(os.path.join(data, "contacts.json")))
grace = [c for c in store["contacts"] if c["id"] == "c3"][0]
assert grace["photo"].startswith("c3-") and grace["photo"].endswith(".jpg"), grace
saved = open(os.path.join(data, "contact-photos", grace["photo"]), "rb").read()
assert saved == open(os.path.join(home, "Pictures/grace.jpg"), "rb").read()
assert len(glob.glob(data + "/contact-photos/*")) == 2
print("CONTACTS_GUI_PHOTO_OK", grace["photo"])
PYEOF
# Context menu on Ada's row shows Change/Remove Photo.
xdotool mousemove 250 193 click 3; sleep 1
grep -q "CONTACTS_MENU id=c1" "$TMPDIR/con.log" || fail "context menu not opened"
cap light-contacts-context-menu 110,60,980,620
xdotool key Escape; sleep 0.5
# Remove Grace's photo via the editor button.
xdotool mousemove 250 297 click 1; sleep 0.7
xdotool mousemove 910 609 click 1; sleep 1
grep -q "CONTACTS_PHOTO_REMOVE id=c3" "$TMPDIR/con.log" \
  || fail "GUI remove-photo not logged"
cap light-contacts-photo-removed 110,60,980,620
python3 - "$HOME" <<'PYEOF' || fail "remove did not prune"
import glob, json, os, sys
home = sys.argv[1]
data = os.path.join(home, ".local/share/markhor")
store = json.load(open(os.path.join(data, "contacts.json")))
grace = [c for c in store["contacts"] if c["id"] == "c3"][0]
assert "photo" not in grace, grace
files = [os.path.basename(f) for f in glob.glob(data + "/contact-photos/*")]
assert len(files) == 1 and files[0].startswith("c1-"), files
print("CONTACTS_PHOTO_PRUNE_OK", files)
PYEOF
# New contact header (initials disc, no photo buttons).
xdotool mousemove 140 640 click 1; sleep 0.7
cap light-contacts-new 110,60,980,620
stop_app
# CLI remove-photo failure on a photoless contact + success path.
if markhor-contacts --remove-photo Grace >"$TMPDIR/cli.log" 2>&1; then
    fail "remove-photo on photoless contact succeeded"
fi
grep -q "CONTACTS_REMOVE_PHOTO_FAIL Grace Hopper has no photo" "$TMPDIR/cli.log" \
  || fail "remove-photo failure marker"

# --- Dark captures. ---
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
MARKHOR_CONTACTS_GEOMETRY="110,60,980,620" markhor-contacts >"$TMPDIR/con.log" 2>&1 &
APP_PID=$!; sleep 2
grep -q "CONTACTS_READY count=3" "$TMPDIR/con.log" || fail "dark contacts did not start"
cap dark-contacts-photo 110,60,980,620
xdotool mousemove 250 297 click 1; sleep 0.7
cap dark-contacts-initials 110,60,980,620
stop_app

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.51/*.png"))
assert len(files) == 8, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 8, "duplicate screenshots"
print("V051_SHOTS_OK", len(files))
PYEOF
echo "V051_PROOF_OK"
