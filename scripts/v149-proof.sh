#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v149-proof.sh — v0.0.149 proof: Files text
# bounded everywhere (no unbounded draw_text left
# in markhor-files).
#
# Audit: 40 unbounded draw_text/draw_text_vcenter
# sites remained. Sidebar places/Trash/tags ran
# past a narrow sidebar at font_size 17; list
# Size/Kind/Date values and the Date Modified
# header ran into the next column / past the right
# edge in a narrow window; a long final breadcrumb
# ran under the view switcher; search/rename/
# prompt text (and carets) ran past their fields;
# the status line stayed whole when its space fell
# to 40 px or less; Get Info keys, dialog titles/
# hints/labels, progress and Quick Peek lines were
# unbounded in their cards. Now all ellipsise into
# derived bounds (files_text_geometry for sidebar
# + list columns), carets clamp inside fields,
# canonical labels fit whole at default geometry
# and font_size 17, degenerate narrow caps inside.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (list view, a long-extension file,
# a long-named folder), real session + real
# markhor-files. Geometry checked arithmetically from
# the FILES_TEXT log at default size, font_size 17
# (Documents sidebar place clicked for real;
# light + dark captures), and a narrow 640-wide /
# 140 px sidebar restart where bounds cap inside.
# PID-scoped cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
OUT=docs/screenshots/v0.0.149
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v149-home-$RUN_ID"
export TMPDIR="$PWD/target/v149-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/Desktop" "$HOME/Documents" \
  "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/work" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'proof\n' > "$HOME/work/quarterly-report.verylongextensionname"
printf 'proof\n' > "$HOME/work/notes.txt"
mkdir -p "$HOME/work/A Very Long Folder Name For Breadcrumb Proof"
echo "V149_SEED_OK files=2 folders=1"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy

fail() {
    echo "V149_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -30 "$TMPDIR/files.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    kill_pid "${FIL_PID:-}"; FIL_PID=""
    sleep 1
}
cleanup() {
    stop_session
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V149_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V149_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

check_text() { # $1 mode-tag, $2 default|large|narrow, $3 font_x10, $4 w, $5 sw
    python3 - "$TMPDIR/files.log" "$2" "$3" "$4" "$5" <<'PYEOF' || fail "files text geometry ($1 $2)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("FILES_TEXT "):
        rows.append(dict((k, int(v)) for k, v in
                         re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows
        if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])
        and r.get("sw") == int(sys.argv[5])]
assert rows, "no FILES_TEXT line font=%s w=%s sw=%s" % tuple(sys.argv[3:6])
m = rows[-1]
# Bounds cap inside the sidebar / window.
assert 16 + m["sidebar_section_max_w"] <= m["sw"] - 16, m
assert 44 + m["sidebar_row_max_w"] <= m["sw"] - 12, m
assert m["size_max_w"] == 92 and m["kind_max_w"] == 92, m
gx0 = m["sw"] + 16
content = m["w"] - gx0 - 16
name_w = max(content - max(372, 208 + m["date_value_w"] + 8), 160)
assert gx0 + name_w + 208 + m["date_max_w"] <= m["w"] - 16, m
# Toolbar buttons sized to canonical labels.
assert m["move_trash_w"] + 20 <= m["move_btn_w"], m
assert m["this_folder_w"] + 20 <= m["chip_btn_w"], m
assert m["columns_w"] + 20 <= m["columns_btn_w"], m
assert m["gallery_w"] + 20 <= m["gallery_btn_w"], m
assert m["new_folder_w"] + 20 <= m["new_folder_btn_w"], m
assert m["favourited_w"] + 20 <= m["favourite_btn_w"], m
if sys.argv[2] != "narrow":
    # Canonical labels fit whole.
    assert m["smart_folders_w"] <= m["sidebar_section_max_w"], m
    assert m["documents_w"] <= m["sidebar_row_max_w"], m
    assert m["date_header_w"] <= m["date_max_w"], m
    assert m["date_value_w"] <= m["date_max_w"], m
    if sys.argv[2] == "large":
        assert m["move_btn_w"] > 110 and m["chip_btn_w"] > 92, m
        assert m["columns_btn_w"] > 80, m
        assert m["date_max_w"] == 179, m
        assert m["no_smart_w"] <= 170, m
if sys.argv[2] == "default":
    assert (m["sidebar_section_max_w"], m["sidebar_row_max_w"],
            m["date_max_w"]) == (142, 134, 164), m
    assert (m["move_btn_w"], m["chip_btn_w"],
            m["columns_btn_w"]) == (110, 94, 80), m
elif sys.argv[2] == "narrow":
    assert (m["sidebar_section_max_w"], m["sidebar_row_max_w"],
            m["date_max_w"]) == (92, 84, 100), m
print("GUI_FILES_TEXT_OK %s section=%d/%d row=%d/%d date=%d/%d value=%d move_trash=%d/%d columns=%d/%d chip=%d/%d permissions=%d smart_hint=%d"
      % (sys.argv[2], m["smart_folders_w"], m["sidebar_section_max_w"],
         m["documents_w"], m["sidebar_row_max_w"],
         m["date_header_w"], m["date_max_w"], m["date_value_w"],
         m["move_trash_w"], m["move_btn_w"],
         m["columns_w"], m["columns_btn_w"],
         m["this_folder_w"], m["chip_btn_w"],
         m["permissions_w"], m["smart_hint_w"]))
PYEOF
}

rows_of() { # $1 font_x10, $2 w, $3 sw
    grep "^FILES_TEXT font_size_x10=$1 w=$2 sw=$3 " "$TMPDIR/files.log" 2>/dev/null \
        | grep -c . || true
}
wait_rows() { # $1 font, $2 w, $3 sw, $4 tag, $5 before
    i=0
    while [ $i -lt 60 ]; do
        [ "$(rows_of "$1" "$2" "$3")" -gt "$5" ] && return 0
        sleep 1; i=$((i + 1))
    done
    fail "$4"
}

launch_files() { # $1 geometry, $2 sidebar_width
    printf 'view = "list"\nsidebar_width = %s\n' "$2" \
      > "$HOME/.config/markhor/files-ui.toml"
    : > "$TMPDIR/files.log"
    MARKHOR_FILES_GEOMETRY=$1 markhor-files "$HOME/work" >"$TMPDIR/files.log" 2>&1 &
    FIL_PID=$!
    i=0
    while [ $i -lt 30 ]; do
        grep -q "FILES_READY" "$TMPDIR/files.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "FILES_READY" "$TMPDIR/files.log" || fail "files did not start"
    FWID=$(xdotool search --class markhor-files | head -1)
    [ -n "$FWID" ] || FWID=$(xdotool search --name "^work\$" | head -1)
    [ -n "$FWID" ] || fail "files window not found"
    FX=$(xwininfo -id "$FWID" | awk '/Absolute upper-left X/ {print $4}')
    FY=$(xwininfo -id "$FWID" | awk '/Absolute upper-left Y/ {print $4}')
    echo "FILES_WINDOW x=$FX y=$FY geom=$1"
    sleep 1
}

run_mode() { # $1 mode, $2 shot
    printf 'mode = "%s"\n' "$1" > "$HOME/.config/markhor/theme.toml"
    rm -f "$HOME/.config/markhor/metrics.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    sleep 5
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    launch_files 110,70,980,680 190
    check_text "$1" default 110 980 190
    # Larger text: canonical labels still whole.
    before=$(rows_of 170 980 190)
    printf 'font_size = 17.0\n' > "$HOME/.config/markhor/metrics.toml"
    wait_rows 170 980 190 "files text geometry not logged ($1 large)" "$before"
    sleep 1
    check_text "$1" large 170 980 190
    # Select a row so the sized action buttons
    # (Favourite/Add Tag/Move to Trash) show.
    xdotool mousemove $((FX + 400)) $((FY + 191)) click 1; sleep 1
    sh scripts/ov-capture.sh "$OUT/$2" || fail "capture ($1)"
    # Select the first row, Get Info: the value
    # column must sit right of the widest key.
    xdotool mousemove $((FX + 400)) $((FY + 157)) click 1; sleep 1
    xdotool key ctrl+i; sleep 1.5
    grep -q "FILES_INFO_KEYS .*font_size_x10=170" "$TMPDIR/files.log" \
      || fail "info keys not logged ($1)"
    python3 - "$TMPDIR/files.log" <<'PYEOF' || fail "info key geometry ($1)"
import re, sys
rows = [dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
        for l in open(sys.argv[1], errors="replace")
        if l.startswith("FILES_INFO_KEYS ")]
m = [r for r in rows if r["font_size_x10"] == 170][-1]
assert 20 + m["key_w"] + 8 <= m["value_x"], m
assert m["value_x"] > 128, m
print("GUI_FILES_INFO_KEYS_OK key_w=%d value_x=%d" % (m["key_w"], m["value_x"]))
PYEOF
    IWID=$(xdotool search --class markhor-files-info | head -1)
    [ -n "$IWID" ] || fail "info window not found ($1)"
    IX=$(xwininfo -id "$IWID" | awk '/Absolute upper-left X/ {print $4}')
    IY=$(xwininfo -id "$IWID" | awk '/Absolute upper-left Y/ {print $4}')
    xdotool mousemove $((IX + 220)) $((IY + 587)) click 1; sleep 1
    # Smart Folders + opens the dialog widened to
    # its hint; Esc closes it.
    xdotool mousemove $((FX + 167)) $((FY + 239)) click 1; sleep 1.5
    grep -q "FILES_DIALOG .*font_size_x10=170" "$TMPDIR/files.log" \
      || fail "dialog not logged ($1)"
    python3 - "$TMPDIR/files.log" <<'PYEOF' || fail "dialog geometry ($1)"
import re, sys
rows = [dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l))
        for l in open(sys.argv[1], errors="replace")
        if l.startswith("FILES_DIALOG ")]
m = [r for r in rows if r["font_size_x10"] == 170][-1]
assert m["hint_w"] + 56 <= m["bw"], m
assert m["bw"] > 440, m
print("GUI_FILES_DIALOG_OK bw=%d hint_w=%d" % (m["bw"], m["hint_w"]))
PYEOF
    xdotool key Escape; sleep 1
    # Click the Documents place (sidebar row 3:
    # y=32+2*34, centre +15) for real.
    xdotool mousemove $((FX + 95)) $((FY + 115)) click 1
    i=0
    while [ $i -lt 30 ]; do
        grep -q "FILES_NAV path=$HOME/Documents" "$TMPDIR/files.log" && break
        sleep 1; i=$((i + 1))
    done
    grep -q "FILES_NAV path=$HOME/Documents" "$TMPDIR/files.log" \
      || fail "documents click missed ($1 large)"
    echo "GUI_FILES_PLACE_OK ($1)"
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    # Narrow window + narrow sidebar: bounds cap.
    launch_files 110,70,640,680 140
    check_text "$1" narrow 170 640 140
    kill_pid "$FIL_PID"; FIL_PID=""; sleep 0.5
    stop_session
}

run_mode light "light-files-text.png"
run_mode dark "dark-files-text.png"

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.149/*.png"))
assert len(files) == 2, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 2, "duplicate screenshots"
print("V149_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V149_PROOF_OK"
