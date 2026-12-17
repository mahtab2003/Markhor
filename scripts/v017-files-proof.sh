#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v017-files-proof.sh — Markhor v0.0.17 workstream F1 (Files) proof.
# Seeds a temp HOME, drives markhor-files under Xvfb with xdotool
# (clicks + Cmd/Ctrl keyboard), and asserts ON DISK: multi-select
# copy, paste-into-folder, cut-paste move, duplicate+undo, rename+
# undo, new folder/file, extract, compress (zip contents), terminal
# here (MARKHOR_TERMINAL_CMD fake-terminal hook: the command runs via
# sh -c with cwd = the folder), copy-path clipboard, Get Info
# Open-With default persisted to mimeapps.list and honoured by Open,
# Quick Peek, drag-and-drop move, large-copy progress, trash /
# undo-trash / Put Back / empty-trash confirmation, select-all,
# search, go-to-folder, menu-bar publish, list view, dark theme.
# Screenshots land in docs/screenshots/v0.0.17/files-*.png.
set -u
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
CARGO_BUILD_JOBS=2 cargo build -p markhor-files >/tmp/v017-files-build.log 2>&1 || {
  echo "FILES_V017_PROOF_FAIL: cargo build -p markhor-files"; tail -20 /tmp/v017-files-build.log; exit 1; }

. "$(dirname "$0")/proof-common.sh"

export HOME=/tmp/markhor-v017-files-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/applications" \
  "$HOME/Desktop" "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/work/sub"
export XDG_RUNTIME_DIR=/tmp/markhor-v017-files-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"
SHOTS=docs/screenshots/v0.0.17
mkdir -p "$SHOTS"
LOG=/tmp/v017-files-$RUN_ID.log

# Seed content.
printf 'alpha\n' > "$HOME/work/a.txt"
printf 'bravo\n' > "$HOME/work/b.txt"
printf 'charlie\n' > "$HOME/work/c.txt"
printf 'note body\n' > "$HOME/work/note.md"
printf 'inner\n' > "$HOME/work/sub/inner.txt"
dd if=/dev/zero of="$HOME/work/sub/big.bin" bs=1M count=60 2>/dev/null
python3 - "$HOME" <<'PYEOF'
import struct, sys, zipfile, zlib
home = sys.argv[1]
# 64x64 PNG (solid) without PIL.
def chunk(tag, data):
    c = struct.pack(">I", len(data)) + tag + data
    return c + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
raw = b"".join(b"\x00" + bytes([0x2e, 0x7d, 0xd6]) * 64 for _ in range(64))
png = (b"\x89PNG\r\n\x1a\n"
       + chunk(b"IHDR", struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0))
       + chunk(b"IDAT", zlib.compress(raw))
       + chunk(b"IEND", b""))
open(home + "/work/pic.png", "wb").write(png)
with zipfile.ZipFile(home + "/work/archive.zip", "w") as z:
    z.writestr("hello.txt", "hello from archive\n")
PYEOF
# Fake editor app for Open With / default-app proof.
cat > "$HOME/fake-editor.sh" <<EOF
#!/bin/sh
echo "\$@" >> "$HOME/opened.log"
EOF
chmod +x "$HOME/fake-editor.sh"
cat > "$HOME/.local/share/applications/aaa-fake-editor.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Aaa Fake Editor
Exec=$HOME/fake-editor.sh %f
Icon=text-editor
Terminal=false
Categories=TextEditor;
MimeType=text/plain;
EOF

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
cleanup() {
  pkill -x markhor-files 2>/dev/null || true
  kill $_XV 2>/dev/null || true
  rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
# Fake-terminal hook: records the cwd it was launched with.
MARKHOR_TERMINAL_CMD='pwd > "$HOME/terminal-cwd.txt"' \
MARKHOR_FILES_GEOMETRY=60,40,1100,700 \
  ./target/debug/markhor-files "$HOME/work" >"$LOG" 2>&1 &
sleep 2

fail() { echo "FILES_V017_PROOF_FAIL: $1"; tail -30 "$LOG"; exit 1; }
wait_log() {
  _i=0
  while [ $_i -lt 50 ]; do
    grep -q "$1" "$LOG" 2>/dev/null && return 0
    sleep 0.2; _i=$((_i + 1))
  done
  fail "log missing: $1"
}
wait_file() {
  _i=0
  while [ $_i -lt 75 ]; do
    [ -e "$1" ] && return 0
    sleep 0.2; _i=$((_i + 1))
  done
  fail "file missing: $1"
}
assert_file() { [ -e "$1" ] || fail "expected file: $1"; }
assert_gone() { [ ! -e "$1" ] || fail "expected gone: $1"; }
shot() { import -window root "$SHOTS/files-$1.png" 2>/dev/null || fail "screenshot $1"; sleep 0.3; }
# Icon-grid entry centre (window 60,40 1100x700, sidebar 190,
# cell 116x112, grid origin rel 206,88, 7 columns).
click_entry() {
  _i=$1
  xdotool mousemove $((60 + 206 + (_i % 6) * 128 + 64)) $((40 + 146 + (_i / 6) * 128 + 64)) click 1
  sleep 0.4
}
ctrl_click_entry() {
  _i=$1
  xdotool keydown ctrl mousemove $((60 + 206 + (_i % 6) * 128 + 64)) $((40 + 146 + (_i / 6) * 128 + 64)) click 1
  sleep 0.25
  xdotool keyup ctrl
  sleep 0.5
}
right_click_entry() {
  _i=$1
  xdotool mousemove $((60 + 206 + (_i % 6) * 128 + 64)) $((40 + 146 + (_i / 6) * 128 + 64)) click 3
  sleep 0.6
}
key() { xdotool key "$@"; sleep 0.45; }
menu_down() { _n=$1; while [ $_n -gt 0 ]; do xdotool key Down; sleep 0.18; _n=$((_n - 1)); done; }

wait_log "FILES_READY"
grep -q "FILES_MENUBAR menus=File,Edit,View,Go,Help" "$LOG" || fail "menubar publish"
xprop -name markhor-files _MARKHOR_APP_MENU 2>/dev/null | grep -q "Open Terminal Here" || fail "menubar property content"
shot light

# 1. Multi-select (Ctrl-click x3) copy, paste into selected folder.
#    Order: sub a archive b c note pic
click_entry 1
ctrl_click_entry 3
ctrl_click_entry 4
grep -q "FILES_SELECT count=3" "$LOG" || fail "multi-select count"
key ctrl+c
click_entry 0
key ctrl+v
wait_file "$HOME/work/sub/a.txt"
assert_file "$HOME/work/sub/b.txt"
assert_file "$HOME/work/sub/c.txt"

# 2. Cut-paste move: note.md into sub, then Back.
click_entry 5
key ctrl+x
xdotool mousemove $((60 + 206 + 64)) $((40 + 146 + 64)) click --repeat 2 --delay 120 1; sleep 0.7
wait_log "FILES_NAV path=$HOME/work/sub"
key ctrl+v
wait_file "$HOME/work/sub/note.md"
assert_gone "$HOME/work/note.md"
key ctrl+bracketleft
wait_log "FILES_BACK"

# 3. Duplicate + undo. Order: sub a archive b c pic
click_entry 1
key ctrl+d
wait_file "$HOME/work/a copy.txt"
key ctrl+z
sleep 0.5
assert_gone "$HOME/work/a copy.txt"

# 4. Rename (Enter) + undo.
click_entry 3
key Return
xdotool type "bee"; sleep 0.3
key Return
wait_file "$HOME/work/bee.txt"
assert_gone "$HOME/work/b.txt"
key ctrl+z
wait_file "$HOME/work/b.txt"
assert_gone "$HOME/work/bee.txt"

# 5. New folder (Cmd+Shift+N) with inline rename.
key ctrl+shift+n
xdotool type "made"; sleep 0.3
key Return
wait_file "$HOME/work/made"
# Order: made sub a archive b c pic

# 6. Extract archive.zip via context menu (Open/OpenWith/Extract).
right_click_entry 3
shot context-menu
menu_down 2
key Return
wait_file "$HOME/work/archive/hello.txt"
grep -q "hello from archive" "$HOME/work/archive/hello.txt" || fail "extract contents"
# Order: archive made sub a archive.zip b c pic

# 7. New file via space context menu > New File > Empty File.
xdotool mousemove 760 440 click 3; sleep 0.6
menu_down 4
key Right
sleep 0.4
key Return
sleep 0.6
xdotool type "fresh"; sleep 0.3
key Return
wait_file "$HOME/work/fresh"
# Order: archive made sub a archive.zip b c fresh pic

# 8. Compress multi-select a+b via context menu.
click_entry 3
ctrl_click_entry 5
key ctrl+c
right_click_entry 3
menu_down 10
key Return
wait_file "$HOME/work/Archive.zip"
unzip -l "$HOME/work/Archive.zip" | grep -q "a.txt" || fail "zip contains a.txt"
unzip -l "$HOME/work/Archive.zip" | grep -q "b.txt" || fail "zip contains b.txt"
# Order: archive made sub a Archive.zip archive.zip b c fresh pic

# 9. Open Terminal Here via space menu (fake terminal hook).
xdotool mousemove 760 440 click 3; sleep 0.6
menu_down 8
key Return
wait_file "$HOME/terminal-cwd.txt"
[ "$(cat "$HOME/terminal-cwd.txt")" = "$HOME/work" ] || fail "terminal cwd: $(cat "$HOME/terminal-cwd.txt")"

# 10. Copy Path (Cmd+Option+C) -> real X clipboard.
key Escape
click_entry 3
key ctrl+alt+c
sleep 0.5
CLIP=$(xclip -o -selection clipboard 2>/dev/null)
[ "$CLIP" = "$HOME/work/a.txt" ] || fail "copy path clipboard: $CLIP"

# 11. Get Info: screenshot, choose default app, persisted + honoured.
key ctrl+i
sleep 0.8
shot get-info
xdotool mousemove 440 542 click 1; sleep 0.6
wait_file "$HOME/.config/mimeapps.list"
grep -q "text/plain=aaa-fake-editor.desktop" "$HOME/.config/mimeapps.list" || fail "mimeapps default persisted"
xdotool mousemove 460 727 click 1; sleep 0.5
click_entry 3
key ctrl+o
wait_file "$HOME/opened.log"
grep -q "$HOME/work/a.txt" "$HOME/opened.log" || fail "open honours default app"

# 12. Quick Peek (Space), arrow browse, Esc.
key space
sleep 0.6
shot quicklook
key Right
key Escape

# 13. Drag-and-drop move: duplicate pic, drag the copy onto made/.
click_entry 9
key ctrl+d
wait_file "$HOME/work/pic copy.png"
# Order: archive made sub a Archive.zip archive.zip b c fresh pic-copy pic
# pic copy = index 9 (col 2 row 1), made = index 1 (col 1 row 0)
xdotool mousemove $((60 + 206 + 3 * 128 + 64)) $((40 + 146 + 128 + 64)) mousedown 1
sleep 0.3
xdotool mousemove $((60 + 206 + 3 * 128)) $((40 + 146 + 128))
sleep 0.3
xdotool mousemove $((60 + 206 + 128 + 64)) $((40 + 146 + 64))
sleep 0.4
shot drag
xdotool mouseup 1
sleep 0.6
wait_file "$HOME/work/made/pic copy.png"
assert_gone "$HOME/work/pic copy.png"

# 14. Large copy progress: sub/big.bin (60 MB) -> work.
key ctrl+shift+g
sleep 0.5
key ctrl+a
xdotool type "~/work/sub"; sleep 0.3
key Return
wait_log "FILES_GOTO path=$HOME/work/sub"
# sub order: a b big.bin c inner note
click_entry 2
key ctrl+c
key ctrl+shift+g
sleep 0.5
key ctrl+a
xdotool type "~/work"; sleep 0.3
key Return
sleep 0.6
key ctrl+v
wait_log "FILES_PROGRESS_START"
wait_file "$HOME/work/big.bin"
wait_log "FILES_PROGRESS_DONE"
[ "$(stat -c %s "$HOME/work/big.bin")" = "62914560" ] || fail "big.bin size"

# 15. Trash, undo-trash, Put Back, empty-trash confirmation.
# Order: archive made sub a Archive.zip archive.zip b big.bin c fresh pic
click_entry 8
key Delete
wait_file "$HOME/.local/share/Trash/files/c.txt"
assert_gone "$HOME/work/c.txt"
key ctrl+z
wait_file "$HOME/work/c.txt"
click_entry 8
key Delete
wait_file "$HOME/.local/share/Trash/files/c.txt"
xdotool mousemove 160 372 click 1; sleep 0.7
wait_log "FILES_NAV path=trash://"
click_entry 0
right_click_entry 0
key Return
wait_file "$HOME/work/c.txt"
key ctrl+shift+g
sleep 0.5
key ctrl+a
xdotool type "~/work"; sleep 0.3
key Return
sleep 0.6
click_entry 8
key Delete
wait_file "$HOME/.local/share/Trash/files/c.txt"
key ctrl+shift+Delete
sleep 0.7
shot empty-trash-confirm
grep -q "FILES_CONFIRM action=empty-trash-confirmed" "$LOG" || fail "empty trash confirm shown"
xdotool mousemove 760 419 click 1; sleep 0.7
assert_gone "$HOME/.local/share/Trash/files/c.txt"
assert_gone "$HOME/work/c.txt"
wait_log "FILES_TRASH_EMPTIED"

# 16. Select all, list view, search + Esc clear.
key ctrl+a
grep -q "FILES_SELECT_ALL" "$LOG" || fail "select all"
key ctrl+2
sleep 0.6
shot list
key ctrl+1
key ctrl+f
xdotool type "archive"; sleep 0.8
grep -q "FILES_SEARCH_RECURSIVE" "$LOG" || fail "search ran"
key Escape
sleep 0.4

# 17. Connect to Server dialog (invalid scheme -> honest error, Esc).
key ctrl+k
sleep 0.5
key ctrl+a
xdotool type "http://example.invalid"; sleep 0.3
key Return
sleep 0.6
grep -q "FILES_PROMPT kind=connect" "$LOG" || fail "connect dialog"
key Escape
sleep 0.4

# 18. Dark theme screenshot (live theme reload).
printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"
sleep 1.5
shot dark
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
sleep 1

echo "FILES_V017_PROOF_OK"
