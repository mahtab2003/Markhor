#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v162-proof.sh — v0.0.162 proof: close the three
# v0.0.161 honest limits. (1) Settings at
# font_size 17: the Auto-hide delay value box
# widens for the measured widest value and the
# Scrolling segmented buttons size/shift/wrap
# from measured labels instead of ellipsising.
# (2) About-app dialog grows for the full
# .desktop comment (no 3-line cap), bounded by
# the screen with a wheel-scrolled comment
# viewport when it cannot grow enough.
# (3) Photos Edit panel switches to a compact
# pitch when controls + History hint would not
# fit (narrow + font_size 17 + Info and Edit
# both open), so the hint is visible and no
# control is clipped. Defaults unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded
# scratch HOME (Photos pictures + favourites,
# proof .desktop entries with short/long/huge
# comments); geometry checked arithmetically
# from the SETTINGS_LINES / PHOTOS_LINES /
# ABOUT_APP_LINES logs at default text size,
# font_size 17 and narrow 640; light + dark
# captures docs/screenshots/v0.0.162/.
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
OUT=docs/screenshots/v0.0.162
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v162-home-$RUN_ID"
export TMPDIR="$PWD/target/v162-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$HOME/.local/share/applications" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V162_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -20 "$TMPDIR/photos.log" 2>/dev/null || true
    tail -20 "$TMPDIR/about.log" 2>/dev/null || true
    exit 1
}
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""
stop_app() { kill_pid "$APP_PID"; APP_PID=""; sleep 1; }
cleanup() {
    stop_app
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1
    kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    if [ -z "${V162_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V162_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Seed Photos pictures + favourites and proof
# .desktop entries (short / long / huge comments).
python3 - <<'PYEOF' || fail "seed"
import json, os
from PIL import Image, ImageDraw
home = os.environ["HOME"]
pics = []
for i, col in enumerate([(200, 90, 60), (60, 140, 200), (90, 190, 110),
                         (220, 180, 70), (150, 90, 200), (80, 200, 190)]):
    im = Image.new("RGB", (320, 240), col)
    d = ImageDraw.Draw(im)
    d.ellipse([60, 40, 260, 200], fill=(170, 205, 235))
    p = os.path.join(home, "Pictures", "photo-%d.png" % i)
    im.save(p); pics.append(p)
json.dump({"albums": [{"name": "Holidays", "photos": pics[:2]}],
           "favourites": pics[:2]},
          open(os.path.join(home, ".local/share/markhor/photos.json"), "w"))
apps = os.path.join(home, ".local/share/applications")
def desktop(fname, name, comment):
    with open(os.path.join(apps, fname), "w") as f:
        f.write("[Desktop Entry]\nType=Application\nName=%s\n"
                "Comment=%s\nExec=true\nIcon=utilities-terminal\n"
                "Categories=Utility;\n" % (name, comment))
desktop("proof-short.desktop", "Proof Short", "A short comment.")
long_comment = (
    "Proof Long Comment keeps a deliberately long description so the "
    "About dialog must grow instead of truncating it after three "
    "lines. Every word of this comment has to stay readable: the "
    "dialog height follows the measured wrapped height, the version "
    "and footer lines move below the comment, and the Close button "
    "stays clear of the text at the default text size and at "
    "font_size 17 alike, in light and dark themes.")
desktop("proof-long.desktop", "Proof Long Comment", long_comment)
huge = " ".join(
    "Sentence %d of the huge proof comment keeps scrolling instead "
    "of being silently truncated by the dialog." % i
    for i in range(1, 41))
desktop("proof-huge.desktop", "Proof Huge Comment", huge)
print("V162_SEED_OK photos=6 long_comment_chars=%d huge_comment_chars=%d"
      % (len(long_comment), len(huge)))
PYEOF

start_session() { # $1 mode
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    : > "$TMPDIR/session.log"
    markhor-session >"$TMPDIR/session.log" 2>&1 &
    SES_PID=$!
    i=0
    while [ $i -lt 60 ]; do
        grep -q "SESSION_STARTED" "$TMPDIR/session.log" 2>/dev/null && break
        sleep 0.5; i=$((i + 1))
    done
    grep -q "SESSION_STARTED" "$TMPDIR/session.log" || fail "session did not start ($1)"
    sleep 2
}
stop_session() {
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"; SES_PID=""
    fi
    sleep 1
}
win_xy() { # $1 class $2 name-regex; sets WID WX WY
    WID=$(xdotool search --class "$1" | head -1)
    [ -n "$WID" ] || WID=$(xdotool search --name "$2" | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
}
click_rel() { xdotool mousemove $(($WX + $1)) $(($WY + $2)) click 1; sleep "${3:-1}"; }
shot() { sh scripts/ov-capture.sh "$OUT/$1" || fail "capture $1"; [ -s "$OUT/$1" ] || fail "capture $1 empty"; }

wait_log() { # $1 file $2 pattern $3 tag
    i=0
    while [ $i -lt 40 ]; do
        grep -q "$2" "$1" 2>/dev/null && return 0
        sleep 0.5; i=$((i + 1))
    done
    fail "$3"
}

check_settings() { # $1 tag default|large|narrow $2 font_x10 $3 w
    python3 - "$TMPDIR/settings.log" "$1" "$2" "$3" <<'PYEOF' || fail "settings lines ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("SETTINGS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no SETTINGS_LINES font=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]; tag = sys.argv[2]
# Neighbour invariants from v0.0.160/161 still hold.
assert m["switch_off"] + 44 <= m["content_max"], m
if tag == "default":
    assert m["content_max"] == 520, m
    assert (m["switch_off"], m["slider_track_off"]) == (300, 180), m
    assert m["note1_lines"] == 1 and m["wrap_line_h"] == 15, m
elif tag == "large":
    assert m["content_max"] == 520, m
    assert m["switch_w"] <= m["switch_label_max"], m
    assert m["note1_lines"] >= 2 and m["wrap_line_h"] == 23, m
else:
    assert m["content_max"] == 360, m
# v0.0.162 item 1: Auto-hide value fits whole,
# stepper inside the content column.
assert m["autohide_value_w"] <= m["autohide_value_max"], m
assert m["autohide_end"] <= m["content_max"], m
assert m["autohide_plus_off"] > m["autohide_value_off"], m
# Segmented labels fit whole (min slack over
# ink+insets needs), rows inside the column.
assert m["seg_min_slack"] >= 0, m
assert m["seg_end_max"] <= m["content_max"], m
assert m["seg_trad_btn"] >= m["seg_trad_w"], m
assert m["seg_when_btn"] >= m["seg_when_w"], m
assert m["seg_jumppos_btn"] >= m["seg_jumppos_w"], m
if tag == "default":
    # Exact old Auto-hide geometry; segmented rows
    # one row each, Scroll-bars end pulled inside
    # 520 (was 536).
    assert (m["autohide_start"], m["autohide_value_off"],
            m["autohide_value_max"], m["autohide_plus_off"]) == (300, 338, 60, 406), m
    assert m["seg_rows"] == 3 and m["seg_bars_end"] <= 520, m
    assert (m["seg_dir_start"], m["seg_bars_start"],
            m["seg_click_start"]) == (200, 200, 200), m
elif tag == "large":
    assert m["autohide_value_max"] > 60, m
    assert m["autohide_plus_off"] > 406, m
    # Direction fits beside its label; Scroll bars
    # and Click stack (label row + buttons below).
    assert m["seg_rows"] == 5, m
    assert m["seg_dir_start"] == 200, m
    assert m["seg_bars_start"] == 0 and m["seg_click_start"] == 0, m
    assert m["seg_trad_btn"] > 110 and m["seg_when_btn"] > 130, m
else:
    # Narrow stacks/wraps instead of truncating.
    assert m["seg_rows"] > 5, m
print("GUI_SETTINGS_SEG_OK %s autohide=%d/%d plus=%d end=%d seg_end=%d rows=%d slack=%d trad=%d/%d when=%d/%d jumppos=%d/%d starts=%d/%d/%d"
      % (tag, m["autohide_value_w"], m["autohide_value_max"],
         m["autohide_plus_off"], m["autohide_end"], m["seg_end_max"],
         m["seg_rows"], m["seg_min_slack"], m["seg_trad_w"],
         m["seg_trad_btn"], m["seg_when_w"], m["seg_when_btn"],
         m["seg_jumppos_w"], m["seg_jumppos_btn"], m["seg_dir_start"],
         m["seg_bars_start"], m["seg_click_start"]))
PYEOF
}

check_photos() { # $1 tag $2 font_x10 $3 w
    python3 - "$TMPDIR/photos.log" "$1" "$2" "$3" <<'PYEOF' || fail "photos lines ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("PHOTOS_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no PHOTOS_LINES font=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]; tag = sys.argv[2]
# v0.0.161 panel geometry invariants still hold.
assert m["edit_pw"] == m["edit_panel_w"] - 32, m
assert m["crop_cell_w"] >= m["crop_need"] or m["crop_cols"] == 1, m
# v0.0.162 item 3: hint fits above panel bottom.
assert m["edit_hint_fits"] == 1, m
assert m["edit_content_end"] <= m["edit_bottom_off"], m
assert m["edit_hint_lines"] >= 2, m
if tag == "default":
    assert (m["edit_panel_w"], m["edit_pw"], m["edit_half"]) == (260, 228, 110), m
    assert (m["rotate_cols"], m["crop_cols"]) == (2, 3), m
    assert m["edit_compact"] == 0, m
    assert (m["edit_start_off"], m["edit_label_pitch"]) == (42, 18), m
elif tag == "large":
    assert m["edit_panel_w"] > 260 and m["rotate_cols"] == 2, m
    assert m["edit_compact"] == 1, m
else:
    assert m["edit_panel_w"] <= 640 - 240 - 130, m
    assert m["rotate_cols"] == 1 and m["crop_cols"] == 2, m
    assert m["edit_compact"] == 2, m
print("GUI_PHOTOS_HINT_OK %s compact=%d pitch=%d start=%d content_end=%d bottom=%d hint=%dpx/%dlines panel=%d rotate_cols=%d"
      % (tag, m["edit_compact"], m["edit_label_pitch"], m["edit_start_off"],
         m["edit_content_end"], m["edit_bottom_off"], m["edit_hint_h"],
         m["edit_hint_lines"], m["edit_panel_w"], m["rotate_cols"]))
PYEOF
}

check_about() { # $1 tag short|long|huge
    python3 - "$TMPDIR/about.log" "$1" <<'PYEOF' || fail "about lines ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("ABOUT_APP_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
assert rows, "no ABOUT_APP_LINES"
m = rows[-1]; tag = sys.argv[2]
assert m["footer_w"] <= m["footer_max"], m
assert m["w"] <= m["screen_w"] - 32, m
assert m["h"] <= m["screen_h"] - 32, m
assert m["licence_y"] + 120 <= m["h"] + 120, m
if tag == "short":
    # Exact old dialog geometry.
    assert (m["h"], m["version_y"], m["footer_y"], m["licence_y"]) == (320, 132, 176, 200), m
    assert m["comment_scroll_max"] == 0, m
elif tag == "long":
    # Full comment, no cap, no scroll: dialog grew
    # and version sits below the whole comment.
    assert m["comment_lines"] > 3, m
    assert m["comment_scroll_max"] == 0, m
    assert m["comment_view_h"] == m["comment_h"], m
    assert m["version_y"] >= 68 + m["comment_h"], m
    assert m["h"] == m["licence_y"] + 120 and m["h"] > 320, m
else:
    # Huge: capped at screen height, comment
    # scrolls (viewport + max = full height).
    assert m["h"] == m["h_cap"], m
    # Titlebar (28) + dialog bottom stays on screen
    # and clear of the Dock strip.
    assert m["win_y"] + 28 + m["h"] <= m["screen_h"] - 60, m
    assert m["comment_scroll_max"] > 0, m
    assert m["comment_view_h"] + m["comment_scroll_max"] == m["comment_h"], m
    assert m["version_y"] > 68 + m["comment_view_h"], m
print("GUI_ABOUT_OK %s w=%d h=%d comment=%dchars/%dlines/%dpx view=%d scroll_max=%d version_y=%d licence_y=%d"
      % (tag, m["w"], m["h"], m["comment_chars"], m["comment_lines"],
         m["comment_h"], m["comment_view_h"], m["comment_scroll_max"],
         m["version_y"], m["licence_y"]))
PYEOF
}

run_settings() { # $1 page $2 shot $3 tag $4 font_x10 $5 w $6 resize-or--
    : > "$TMPDIR/settings.log"
    markhor-settings --page "$1" >"$TMPDIR/settings.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/settings.log" "SETTINGS_READY" "settings did not start ($1)"
    sleep 1
    if [ "$6" != "-" ]; then
        win_xy markhor-settings "System Settings"
        xdotool windowsize "$WID" "$6" 620; sleep 2
    fi
    check_settings "$3" "$4" "$5"
    shot "$2"
    stop_app
}
run_photos() { # $1 shot $2 tag $3 font_x10 $4 w $5 resize-or--
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,70,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/photos.log" "PHOTOS_READY" "photos did not start"
    sleep 1
    win_xy markhor-photos "^Photos$"
    # First grid cell -> viewer, then Info + Edit.
    click_rel 306 126 2
    win_xy markhor-photos "^Photos$"
    click_rel 860 30 1
    click_rel 772 30 1
    if [ "$5" != "-" ]; then
        xdotool windowsize "$WID" "$5" 620; sleep 2
    fi
    check_photos "$2" "$3" "$4"
    shot "$1"
    stop_app
}
run_about() { # $1 id $2 shot $3 tag $4 wheel-or--
    : > "$TMPDIR/about.log"
    markhor-settings --about-app "$1" >"$TMPDIR/about.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/about.log" "ABOUT_APP_READY" "about did not start ($1)"
    sleep 1
    check_about "$3"
    if [ "$4" = "wheel" ]; then
        win_xy markhor-settings "^About "
        xdotool mousemove $(($WX + 240)) $(($WY + 300))
        _i=0; while [ $_i -lt 8 ]; do xdotool click 5; sleep 0.2; _i=$((_i + 1)); done
        sleep 1
        grep -q "ABOUT_APP_SCROLL offset=[1-9]" "$TMPDIR/about.log" \
          || fail "about comment wheel scroll did not engage"
        grep "ABOUT_APP_SCROLL" "$TMPDIR/about.log" | tail -1
    fi
    shot "$2"
    stop_app
}

# Light, default text size.
rm -f "$CFG/metrics.toml"
start_session light
run_settings scrolling light-settings-scrolling.png default 110 800 -
run_settings desktop-dock light-settings-dock.png default 110 800 -
run_photos light-photos-viewer.png default 110 980 -
run_about proof-short light-about-short.png short -
run_about proof-long light-about-long.png long -

# Light, font_size 17.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
run_settings scrolling light-settings-scrolling-large.png large 170 800 -
run_settings desktop-dock light-settings-dock-large.png large 170 800 -
run_photos light-photos-viewer-large.png large 170 980 -
run_about proof-long light-about-long-large.png long -

# Narrow 640 at font_size 17 + huge comment.
run_settings scrolling light-settings-scrolling-narrow.png narrow 170 640 640
run_photos light-photos-viewer-narrow.png narrow 170 640 640
run_about proof-huge light-about-huge-scroll.png huge wheel
stop_session

# Dark, font_size 17.
start_session dark
run_settings scrolling dark-settings-scrolling-large.png large 170 800 -
run_photos dark-photos-viewer-large.png large 170 980 -
run_about proof-long dark-about-long-large.png long -
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.162/*.png"))
assert len(files) == 15, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 15, "duplicate screenshots"
print("V162_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V162_PROOF_OK"
