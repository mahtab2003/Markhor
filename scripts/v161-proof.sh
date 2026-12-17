#!/bin/sh
# RETIRED 0.1.3 (2026-12-17): this proof's exact-geometry
# asserts describe several spacing eras ago (Weather stat
# cards 34 px, daily pitch 24, strip_y 226 -- already stale
# before 0.1.3's real-pixel-line chain: cards 58, pitch 30,
# strip_y 252). Updating dozens of frozen numbers would only
# re-freeze them. The invariants it existed for are covered
# live: weather unit tests (vertical chain, band, scrollbar),
# scripts/audit-card-padding.py (real line arithmetic),
# scripts/v206-proof.sh (narrow/bounded geometry, clicks) and
# scripts/v207-proof.sh (status band), both re-run green in
# 0.1.3. Kept below for history; not a gate.
echo "V161_RETIRED_0.1.3 superseded by unit tests + audit-card-padding + v206/v207"
exit 0
# SPDX-License-Identifier: GPL-3.0-or-later
# v161-proof.sh — v0.0.161 proof: close the
# v0.0.160 honest limits. Full-width Settings
# lines wider than the 520 content column at
# font_size 17 (Keyboard notes, About, Position,
# Markpad/Hot-Corners/Pointer notes, Theme
# Editor note) word-wrap with neighbours below
# shifting; the Photos Edit panel widens for
# measured half labels and crop buttons reflow
# fewer per row (narrow caps + stacks); vertical
# tightness at 17 (Weather hourly/Next-24 strip
# chain + Add-location block, Photos caption cell
# + sidebar footer stacking) derives from font
# tokens. Defaults unchanged.
#
# Deterministic gate: GUI under Xvfb, seeded scratch
# HOME (Photos pictures + favourites, Weather
# offline fixture code 96); geometry checked
# arithmetically from the SETTINGS_LINES /
# PHOTOS_LINES / WEATHER_LINES logs at default text
# size, font_size 17 and narrow 640; light + dark
# captures docs/screenshots/v0.0.161/. PID-scoped
# cleanup.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
# Grep gate: no plain unbounded draw_text left in
# Settings or Photos (draw_text_box does not match).
for f in crates/markhor-settings/src/main.rs crates/markhor-photos/src/main.rs; do
    if grep -n "draw_text(\|draw_text_vcenter(" "$f"; then
        echo "V161_FAIL: plain draw_text remains in $f"
        exit 1
    fi
done
echo "V161_NO_PLAIN_DRAW_TEXT_OK"
OUT=docs/screenshots/v0.0.161
mkdir -p "$OUT"; rm -f "$OUT"/*.png "$OUT"/exclusions.json
. "$(dirname "$0")/proof-common.sh"
export HOME="$PWD/target/v161-home-$RUN_ID"
export TMPDIR="$PWD/target/v161-tmp-$RUN_ID"
rm -rf "$HOME" "$TMPDIR"
mkdir -p "$HOME/.config/markhor" "$HOME/.cache/markhor" "$HOME/Desktop" \
  "$HOME/Documents" "$HOME/Downloads" "$HOME/Pictures" "$HOME/Music" \
  "$HOME/.local/share/markhor" "$TMPDIR"
printf 'comp_mode = "on"\n' > "$HOME/.config/markhor/wm.toml"
printf 'dnd = true\n' > "$HOME/.config/markhor/notify.toml"
export XDG_RUNTIME_DIR="$TMPDIR/run"; mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$HOME/.config/markhor"

fail() {
    echo "V161_FAIL: $1"
    tail -20 "$TMPDIR/session.log" 2>/dev/null || true
    tail -20 "$TMPDIR/settings.log" 2>/dev/null || true
    tail -20 "$TMPDIR/photos.log" 2>/dev/null || true
    tail -20 "$TMPDIR/weather.log" 2>/dev/null || true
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
    if [ -z "${V161_KEEP:-}" ]; then
        rm -rf "$LOCKDIR" "$HOME" "$TMPDIR" 2>/dev/null || true
    else
        echo "V161_KEEP tmp=$TMPDIR home=$HOME"
        rm -rf "$LOCKDIR" 2>/dev/null || true
    fi
}
trap cleanup EXIT

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS

# Seed Photos pictures + favourites, Weather place.
python3 - <<'PYEOF' || fail "seed"
import datetime, json, os, time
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
cfg = ["fahrenheit = false", "[[locations]]",
       'name = "Lahore"', "lat = 31.558", "lon = 74.351"]
open(os.path.join(home, ".config/markhor/weather.toml"), "w").write(
    "\n".join(cfg) + "\n")
today = datetime.date.today()
hours = [(today + datetime.timedelta(days=d)).isoformat() + "T%02d:00" % h
         for d in range(2) for h in range(24)]
data = {"current": {"time": str(today) + "T09:00", "temperature_2m": 31.0,
                    "relative_humidity_2m": 88, "apparent_temperature": 33.0,
                    "weather_code": 96, "wind_speed_10m": 14.0,
                    "pressure_msl": 1015.0},
        "hourly": {"time": hours,
                   "temperature_2m": [28.0 + (i % 8) for i in range(48)],
                   "apparent_temperature": [27.0 + (i % 8) for i in range(48)],
                   "weather_code": [96] * 48,
                   "precipitation_probability": [40] * 48,
                   "precipitation": [0.4] * 48,
                   "wind_speed_10m": [14.0] * 48,
                   "relative_humidity_2m": [88] * 48,
                   "is_day": [1] * 48},
        "daily": {"time": [str(today + datetime.timedelta(days=d))
                           for d in range(10)],
                  "weather_code": [96, 2, 3, 61, 1, 2, 1, 3, 2, 1],
                  "temperature_2m_max": [30.0 + d for d in range(10)],
                  "temperature_2m_min": [20.0 + d for d in range(10)],
                  "sunrise": [str(today) + "T06:30"] * 10,
                  "sunset": [str(today) + "T18:45"] * 10,
                  "uv_index_max": [5.0] * 10}}
json.dump({"fetched_at": int(time.time()), "data": data},
          open(os.path.join(home, ".cache/markhor/weather-Lahore.json"), "w"))
print("V161_SEED_OK photos=6 favourites=2 weather_code=96")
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
assert m["sidebar_w"] == 232 and m["sidebar_max"] == 200, m
assert m["title_w"] <= 200 and m["nofound_w"] <= 200, m
assert m["footer_w"] <= m["footer_max"], m  # dialog widens for it
assert m["heading_w"] <= m["content_max"], m
assert m["group_w"] <= m["content_max"], m
assert m["nothing_w"] <= m["content_max"], m
# Neighbours yield: canonical labels fit whole at
# default/large width; narrow ellipsises inside.
if tag != "narrow":
    assert m["switch_w"] <= m["switch_label_max"], m
    assert m["slider_w"] <= m["slider_label_max"], m
    assert m["shortcut_label_w"] <= m["shortcut_label_max"], m
    assert m["duration_label_w"] <= m["duration_label_max"], m
    assert m["duration_value_w"] <= m["duration_value_max"], m
assert m["switch_off"] + 44 <= m["content_max"], m
if tag == "default":
    assert m["content_max"] == 520, m
    assert (m["switch_off"], m["slider_track_off"]) == (300, 180), m
    assert (m["shortcut_cols"], m["shortcut_btn_w"], m["shortcut_pitch"]) == (1, 128, 30), m
    assert m["duration_value_off"] == 150, m
    assert (m["kb_off"], m["mouse_off"], m["lock_off"], m["saver_off"]) == (200, 240, 200, 300), m
    assert m["footer_max"] == 432, m
    assert m["rowlong_w"] <= 520 and m["note1_w"] <= 520, m
elif tag == "large":
    assert m["content_max"] == 520, m
    # Measured canonical labels shift the columns.
    assert m["switch_off"] == m["switch_w"] + 12, m
    assert m["slider_track_off"] == m["slider_w"] + 12, m
    assert m["shortcut_cols"] == 1 and m["shortcut_pitch"] == 31, m
    assert m["shortcut_btn_w"] >= 128, m
    assert m["duration_value_off"] == m["duration_label_w"] + 12, m
    assert m["kb_off"] > 200 and m["mouse_off"] > 240, m
    assert m["lock_off"] > 200 and m["saver_off"] >= 300, m
else:
    assert m["content_max"] == 360, m
    assert m["switch_off"] + 44 <= 360, m
    assert m["shortcut_btn_off"] + m["shortcut_btn_w"] <= 360, m
# v0.0.161 wrap: named full-width lines wrap
# into content_max at 17/narrow, one line default.
wrap_keys = ("note1_lines", "note2_lines", "about_lines",
             "position_lines", "launchpad_lines", "tenote_lines")
if tag == "default":
    for k in wrap_keys:
        assert m[k] == 1, (k, m)
    assert m["wrap_line_h"] == 15, m
else:
    for k in wrap_keys:
        assert m[k] >= 2, (k, m)
    assert m["wrap_line_h"] == 23, m
    assert m["note1_w"] > m["content_max"], m
print("GUI_SETTINGS_WRAP_OK %s note=%d/%d about=%d position=%d launchpad=%d hot=%d pointer=%d tenote=%d line_h=%d"
      % (tag, m["note1_lines"], m["note2_lines"], m["about_lines"],
         m["position_lines"], m["launchpad_lines"], m["hotcorners_lines"],
         m["pointer_lines"], m["tenote_lines"], m["wrap_line_h"]))
print("GUI_SETTINGS_LINES_OK %s w=%d content_max=%d switch_off=%d/%d slider_track=%d/%d shortcut_cols=%d btn=%d label=%d/%d duration_off=%d kb=%d mouse=%d lock=%d saver=%d"
      % (tag, m["w"], m["content_max"], m["switch_off"], m["switch_w"],
         m["slider_track_off"], m["slider_w"], m["shortcut_cols"],
         m["shortcut_btn_w"], m["shortcut_label_w"], m["shortcut_label_max"],
         m["duration_value_off"], m["kb_off"], m["mouse_off"],
         m["lock_off"], m["saver_off"]))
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
assert m["sw"] == 216 and m["head_max"] == 184 and m["row_max"] == 192, m
for k in ("library_w", "albums_w", "folders_w"):
    assert m[k] <= m["head_max"], (k, m)
assert m["all_w"] <= m["row_max"] and m["fav_w"] <= m["row_max"], m
assert m["star_w"] <= m["star_max"], m
assert m["info_w"] <= m["info_max"] and m["edit_w"] <= m["edit_label_max"], m
assert m["brightness_w"] <= m["edit_label_max"], m
assert m["ts_w"] <= m["hist_ts_max"], m
assert m["photos_w"] <= m["back_w"] - 28 - 12, m
assert m["zoom_w"] <= m["zoom_max"], m
assert m["status_x"] >= 244 + m["zoom_w"], m
if tag == "default":
    assert (m["back_w"], m["title_x"], m["status_x"]) == (90, 120, 340), m
    assert m["count_w"] <= m["count_max"], m
elif tag == "large":
    assert m["back_w"] > 90 and m["title_x"] > 120, m
    assert m["status_x"] > 340, m
    assert m["count_w"] <= m["count_max"], m
    assert m["title_max"] >= 40, m
else:
    # Narrow: count clamps right of the min title
    # box and ellipsises before the toolbar.
    assert m["title_max"] == 40, m
    assert m["count_max"] < m["count_w"], m
    assert m["count_x"] + m["count_max"] == m["w"] - 14 - 256 - 14, m
# v0.0.161 Edit panel + footer/caption.
assert m["edit_pw"] == m["edit_panel_w"] - 32, m
assert m["crop_cell_w"] >= m["crop_need"] or m["crop_cols"] == 1, m
assert m["value_w"] >= m["orig_small_w"], m
if tag == "default":
    assert (m["edit_panel_w"], m["edit_pw"], m["edit_half"]) == (260, 228, 110), m
    assert (m["rotate_cols"], m["crop_cols"], m["crop_cell_w"]) == (2, 3, 70), m
    assert (m["caption_cell_h"], m["footer_cols"], m["footer_h"],
            m["footer_status_off"]) == (148, 2, 96, 44), m
elif tag == "large":
    assert m["edit_panel_w"] > 260 and m["edit_half"] >= m["rotate_need"], m
    assert m["rotate_cols"] == 2 and m["crop_cols"] == 2, m
    assert m["caption_cell_h"] > 148 and m["footer_cols"] == 1, m
    assert m["footer_h"] > 96 and m["footer_status_off"] > 44, m
else:
    # Narrow caps inside the window beside Info,
    # Rotate stacks, crop stays 2 per row whole.
    assert m["edit_panel_w"] <= 640 - 240 - 130, m
    assert m["rotate_cols"] == 1 and m["crop_cols"] == 2, m
    assert m["edit_pw"] >= m["rotate_w"], m
print("GUI_PHOTOS_EDIT_OK %s panel=%d pw=%d half=%d rotate=%d/%d cols=%d crop=%d/%d cols=%d cell=%d value=%d/%d caption_h=%d footer_cols=%d footer_h=%d status_off=%d"
      % (tag, m["edit_panel_w"], m["edit_pw"], m["edit_half"],
         m["rotate_w"], m["rotate_need"], m["rotate_cols"],
         m["crop_w"], m["crop_need"], m["crop_cols"], m["crop_cell_w"],
         m["orig_small_w"], m["value_w"], m["caption_cell_h"],
         m["footer_cols"], m["footer_h"], m["footer_status_off"]))
print("GUI_PHOTOS_LINES_OK %s w=%d head=%d row=%d fav=%d back_w=%d photos=%d title_x=%d count=%d/%d zoom=%d/%d status_x=%d"
      % (tag, m["w"], m["head_max"], m["row_max"], m["fav_w"], m["back_w"],
         m["photos_w"], m["title_x"], m["count_w"], m["count_max"],
         m["zoom_w"], m["zoom_max"], m["status_x"]))
PYEOF
}

check_weather() { # $1 tag $2 font_x10 $3 w
    python3 - "$TMPDIR/weather.log" "$1" "$2" "$3" <<'PYEOF' || fail "weather lines ($1)"
import re, sys
rows = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("WEATHER_LINES "):
        rows.append(dict((k, int(v)) for k, v in re.findall(r"(\w+)=(-?\d+)", l)))
rows = [r for r in rows if r.get("font_size_x10") == int(sys.argv[3])
        and r.get("w") == int(sys.argv[4])]
assert rows, "no WEATHER_LINES font=%s w=%s" % (sys.argv[3], sys.argv[4])
m = rows[-1]; tag = sys.argv[2]
# Header buttons sized to canonical labels + insets
# (narrow ellipsises inside the main pane instead).
if tag != "narrow":
    assert m["forecast_w"] + 20 <= m["forecast_btn_w"], m
    assert m["radar_w"] + 20 <= m["radar_btn_w"], m
    assert m["loading_w"] + 20 <= m["refresh_btn_w"], m
else:
    assert m["forecast_x"] >= m["px"], m
assert m["wed_w"] <= m["daily_day_max"], m
assert m["daily_temps_w"] <= m["daily_temps_max"], m
assert m["daily_temps_off"] + m["daily_temps_max"] == m["pw"], m
if tag == "default":
    assert (m["forecast_btn_w"], m["radar_btn_w"], m["refresh_btn_w"]) == (84, 80, 96), m
    assert m["forecast_x"] == 900 - 372, m
    assert (m["daily_day_max"], m["daily_icon_off"], m["daily_label_off"]) == (110, 118, 150), m
    assert m["daily_pitch"] == 24, m
elif tag == "large":
    assert m["forecast_btn_w"] > 84 and m["refresh_btn_w"] > 96, m
    assert m["daily_day_max"] == m["wed_w"], m
    assert m["hero_label_w"] <= m["daily_label_max"], m
    assert m["daily_pitch"] == 27, m
else:
    assert m["daily_label_max"] < m["hero_label_w"], m
# v0.0.161 vertical chain.
assert m["strip_y"] > m["next_y"] and m["detail_y"] == m["strip_y"] + m["strip_h"] + 6, m
assert m["precip_off"] < m["strip_h"], m
assert m["addloc_search_off"] == m["addloc_off"] + 36, m
if tag == "default":
    assert (m["hourly_y"], m["next_y"], m["strip_y"], m["strip_h"]) == (186, 204, 226, 88), m
    assert (m["detail_y"], m["daily_heading_y"], m["daily_top"]) == (320, 346, 372), m
    assert (m["addloc_off"], m["addloc_block_h"]) == (22, 108), m
else:
    assert m["next_y"] - m["hourly_y"] >= 28, m
    assert m["strip_y"] - m["next_y"] >= 25 and m["strip_h"] > 88, m
    assert m["daily_top"] > 372 and m["addloc_off"] > 22, m
    assert m["addloc_block_h"] > 108, m
print("GUI_WEATHER_VERT_OK %s hourly=%d next=%d strip=%d+%d precip_off=%d detail=%d daily_heading=%d daily_top=%d addloc_off=%d block=%d"
      % (tag, m["hourly_y"], m["next_y"], m["strip_y"], m["strip_h"],
         m["precip_off"], m["detail_y"], m["daily_heading_y"],
         m["daily_top"], m["addloc_off"], m["addloc_block_h"]))
print("GUI_WEATHER_LINES_OK %s w=%d forecast_btn=%d/%d radar_btn=%d refresh_btn=%d/%d day=%d/%d label_off=%d label_max=%d temps=%d/%d pitch=%d"
      % (tag, m["w"], m["forecast_w"], m["forecast_btn_w"], m["radar_btn_w"],
         m["loading_w"], m["refresh_btn_w"], m["wed_w"], m["daily_day_max"],
         m["daily_label_off"], m["daily_label_max"], m["daily_temps_w"],
         m["daily_temps_max"], m["daily_pitch"]))
PYEOF
}

run_settings() { # $1 page $2 shot $3 tag $4 font_x10 $5 w $6 resize-or-- $7 scroll-or--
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
    if [ "${7:-}" = "scroll" ]; then
        # Wheel the content pane to the wrapped
        # Keyboard notes below the fold; content_h
        # must include them (scroll math follows).
        win_xy markhor-settings "System Settings"
        xdotool mousemove $(($WX + 500)) $(($WY + 300))
        _i=0; while [ $_i -lt 6 ]; do xdotool click 5; sleep 0.2; _i=$((_i + 1)); done
        sleep 1
        grep -q "SETTINGS_CONTENT_SCROLL offset=[1-9]" "$TMPDIR/settings.log" \
          || fail "keyboard content scroll did not engage"
        grep "SETTINGS_CONTENT_SCROLL" "$TMPDIR/settings.log" | tail -1
    fi
    shot "$2"
    stop_app
}
run_photos() { # $1 shot $2 tag $3 font_x10 $4 w $5 resize-or-- $6 viewer-or--
    : > "$TMPDIR/photos.log"
    MARKHOR_PHOTOS_GEOMETRY=110,70,980,620 markhor-photos >"$TMPDIR/photos.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/photos.log" "PHOTOS_READY" "photos did not start"
    sleep 1
    win_xy markhor-photos "^Photos$"
    if [ "$6" = "viewer" ]; then
        # First grid cell -> viewer, then Info + Edit.
        click_rel 306 126 2
        win_xy markhor-photos "^Photos$"
        click_rel 860 30 1
        click_rel 772 30 1
    fi
    if [ "$5" != "-" ]; then
        xdotool windowsize "$WID" "$5" 620; sleep 2
    fi
    check_photos "$2" "$3" "$4"
    shot "$1"
    stop_app
}
run_weather() { # $1 shot $2 tag $3 font_x10 $4 w $5 resize-or--
    : > "$TMPDIR/weather.log"
    MARKHOR_WEATHER_OFFLINE=1 MARKHOR_WEATHER_GEOMETRY=140,80,900,600 \
      markhor-weather >"$TMPDIR/weather.log" 2>&1 &
    APP_PID=$!
    wait_log "$TMPDIR/weather.log" "WEATHER_READY" "weather did not start"
    grep -q "WEATHER_OFFLINE data=true" "$TMPDIR/weather.log" \
      || fail "seeded weather cache not loaded"
    sleep 1
    if [ "$5" != "-" ]; then
        win_xy markhor-weather "^Weather$"
        xdotool windowsize "$WID" "$5" 600; sleep 2
    fi
    check_weather "$2" "$3" "$4"
    shot "$1"
    stop_app
}

# Light, default text size.
rm -f "$CFG/metrics.toml"
start_session light
run_settings keyboard light-settings-keyboard.png default 110 800 -
run_photos light-photos-grid.png default 110 980 - -
run_weather light-weather.png default 110 900 -

# Light, font_size 17.
printf 'font_size = 17.0\n' > "$CFG/metrics.toml"
run_settings keyboard light-settings-keyboard-large.png large 170 800 - scroll
run_settings about light-settings-about-large.png large 170 800 -
run_settings desktop-dock light-settings-dock-large.png large 170 800 -
run_settings scrolling light-settings-scrolling-large.png large 170 800 -
run_photos light-photos-viewer-large.png large 170 980 - viewer
run_weather light-weather-large.png large 170 900 -

# Narrow 640 at font_size 17.
run_photos light-photos-narrow.png narrow 170 640 640 -
run_photos light-photos-viewer-narrow.png narrow 170 640 640 viewer
stop_session

# Dark, font_size 17.
start_session dark
run_settings keyboard dark-settings-keyboard-large.png large 170 800 - scroll
run_photos dark-photos-viewer-large.png large 170 980 - viewer
run_weather dark-weather-large.png large 170 900 -
stop_session

python3 - <<'PYEOF' || fail "screenshots missing/identical"
import glob, hashlib
files = sorted(glob.glob("docs/screenshots/v0.0.161/*.png"))
assert len(files) == 14, files
hashes = {hashlib.md5(open(f, "rb").read()).hexdigest() for f in files}
assert len(hashes) == 14, "duplicate screenshots"
print("V161_SHOTS_OK", len(files))
PYEOF
python3 scripts/audit-broken-spaces.py "$OUT" || fail "broken spaces audit"
echo "V161_PROOF_OK"
