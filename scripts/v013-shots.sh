#!/bin/sh
# v013-shots.sh — Markhor 0.1.3 captures (widget toggles, Notice
# card sizing, Weather spacing, six logo wallpapers + gallery
# provenance). Derived from website-shots-v012.sh.
# Real session in Xvfb, comp-off (owner RDP path), 1280x720,
# demo identity only (proof-common forces alex/markhor-demo),
# seeded demo data (notes/calendar/reminders/notifications/files,
# real Open-Meteo weather). No typed-password shots.
# ONLY="a.png b.png" limits to named shots. OUT dir = $1.
# PID-scoped cleanup only; explicit guarded temp dirs.
set -e
cd "$(dirname "$0")/.."
OUT="${1:-$PWD/docs/screenshots/v0.1.3}"
case "$OUT" in /*) ;; *) OUT="$PWD/$OUT" ;; esac
mkdir -p "$OUT"
# Demo home must READ as /home/alex (Minder status bar and
# Moonlight file results show real paths; a proof-temp path
# is both a privacy leak and nonsense on a website). Bubblewrap
# binds our guarded temp dir over /home/alex in a namespace;
# the host dir stays empty, cleanup removes only the temp path.
if [ -z "${V013_IN_NS:-}" ] && command -v bwrap >/dev/null 2>&1; then
    V013_REAL_HOME="$PWD/target/v013shots-home-$$"; mkdir -p "$V013_REAL_HOME"
    export V013_IN_NS=1 V013_REAL_HOME
    # Empty system applications dir in-namespace = a clean demo
    # install (no build-VM Openbox/Htop in Markpad). NOTE: an XDG
    # Hidden=true user override does NOT shadow a system app in
    # markhor-core scan() today - found by this capture run.
    exec bwrap --bind / / --dev /dev --bind "$V013_REAL_HOME" /home/alex \
        --tmpfs /usr/share/applications sh "$0" "$@"
fi
export PATH="$HOME/.cargo/bin:$PWD/target/apt-tools/root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$PWD/target/apt-tools/root/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CARGO_BUILD_JOBS=2 LIBRARY_PATH="$PWD/tools/lib"
export TMPDIR="$PWD/target/tmp-build"; mkdir -p "$TMPDIR"
cargo build 2>/dev/null
cargo build --examples 2>/dev/null
export PATH="$PWD/target/debug:$PATH"
. scripts/proof-common.sh
if [ -n "${V013_IN_NS:-}" ]; then PROOF_HOME=/home/alex; else PROOF_HOME="$PWD/target/v013shots-home-$RUN_ID"; V013_REAL_HOME="$PROOF_HOME"; fi
PROOF_TMP="$PWD/target/v013shots-tmp-$RUN_ID"
safe_rm() {
    case "$1" in
        "$PWD"/target/v013shots-home-*|"$PWD"/target/v013shots-tmp-*) rm -rf "$1" ;;
        *) echo "V013_FAIL: refusing cleanup of '$1'"; exit 1 ;;
    esac
}
export HOME="$PROOF_HOME"
export TMPDIR="$PROOF_TMP"
safe_rm "$PROOF_TMP"
mkdir -p "$PROOF_HOME/.config/markhor" "$PROOF_HOME/.cache/markhor" \
  "$PROOF_HOME/Desktop" "$PROOF_HOME/Documents" "$PROOF_HOME/Downloads" \
  "$PROOF_HOME/Pictures" "$PROOF_HOME/Music" "$PROOF_HOME/.local/share/applications" \
  "$PROOF_HOME/.local/share/markhor/notes/Work" "$PROOF_HOME/.local/share/markhor/notes/Personal" \
  "$PROOF_TMP/run"
cp assets/applications/*.desktop "$PROOF_HOME/.local/share/applications/" 2>/dev/null || true
printf 'dnd = true\n' > "$PROOF_HOME/.config/markhor/notify.toml"
printf 'pinned = ["files", "launchpad", "markhor-notes", "markhor-calendar", "markhor-weather", "markhor-photos", "markhor-music", "markhor-store", "terminal", "settings"]\n' \
  > "$PROOF_HOME/.config/markhor/dock.toml"
cat > "$PROOF_HOME/.config/markhor/weather.toml" <<'EOF'
fahrenheit = false
[[locations]]
name = "Hunza"
lat = 36.3167
lon = 74.65
[[locations]]
name = "Islamabad"
lat = 33.7294
lon = 73.0931
[[locations]]
name = "London"
lat = 51.5074
lon = -0.1278
EOF
export XDG_RUNTIME_DIR="$PROOF_TMP/run"; chmod 700 "$XDG_RUNTIME_DIR"
export SDL_AUDIODRIVER=dummy
CFG="$PROOF_HOME/.config/markhor"
SW=1280; SH=720; COMP=off

# ---- demo data (alex; dates relative to today) ----
DEMO_HOME="$PROOF_HOME" python3 - <<'PYEOF'
import json, os, time
from datetime import date, timedelta, datetime
H = os.environ["DEMO_HOME"]; today = date.today()
def w(p, s):
    os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "w").write(s)
# Files for Minder / Moonlight
for d in ("Documents/Projects", "Documents/Travel", "Documents/Receipts", "Documents/Design"):
    os.makedirs(f"{H}/{d}", exist_ok=True)
w(f"{H}/Documents/Project Proposal.md", "# Project Proposal\n\nA calm, fast desktop for everyday work.\n")
w(f"{H}/Documents/Budget 2026.csv", "month,income,spending\nJanuary,4200,3100\nFebruary,4200,2980\n")
w(f"{H}/Documents/Meeting Notes.txt", "Weekly sync - decisions and owners.\n")
w(f"{H}/Documents/Resume.pdf", "%PDF-1.4 demo\n")
w(f"{H}/Documents/Travel/Hunza Itinerary.md", "# Hunza Itinerary\n\n- Karimabad\n- Altit Fort\n- Attabad Lake\n")
w(f"{H}/Documents/Projects/Roadmap.md", "# Roadmap\n")
w(f"{H}/Documents/Projects/Release Checklist.md", "# Release Checklist\n")
w(f"{H}/Documents/Design/Colour Palette.txt", "aurora blue, dusk violet, warm sand\n")
w(f"{H}/Desktop/Welcome.txt", "Welcome to Markhor.\n")
w(f"{H}/Downloads/Reading List.txt", "Books for winter.\n")
# Notes (hero note newest)
notes = {
 "Personal/Reading List.md": "# Reading List\n\n- The Making of Prince of Persia\n- A Pattern Language\n- The Design of Everyday Things\n",
 "Work/Weekly Sync.md": "# Weekly Sync\n\n**Decisions**\n\n- Ship the small fix first\n- Review the new icons on Friday\n- Keep the dock floating over windows\n",
 "Work/Ideas.md": "# Ideas\n\nA desktop that stays out of the way.\n\n- Calm motion\n- One search for everything\n- Themes anyone can edit\n",
 "Groceries.md": "# Groceries\n\n- [x] Coffee\n- [ ] Eggs\n- [ ] Spinach\n- [ ] Yoghurt\n",
 "Personal/Trip to Hunza.md": "# Trip to Hunza\n\nFour slow days in the mountains - no laptop, just a camera and good boots.\n\n## Plan\n\n- [x] Book the guesthouse in Karimabad\n- [x] Sunrise at Eagle's Nest\n- [ ] Walk to Altit Fort\n- [ ] Boat ride on Attabad Lake\n- [ ] Apricot cake at the cafe by the fort\n\n## Pack\n\n- Warm layers and a windproof shell\n- Camera, spare battery, notebook\n- **Leave room** for dried apricots on the way back\n",
}
base = time.time() - 86400 * 6
for i, (p, s) in enumerate(notes.items()):
    f = f"{H}/.local/share/markhor/notes/{p}"; w(f, s)
    t = base + i * 86400; os.utime(f, (t, t))
hero = f"{H}/.local/share/markhor/notes/Personal/Trip to Hunza.md"
os.utime(hero, (time.time(), time.time()))
# Calendar
ev = []
def e(off, title, s, en, cal="home", loc=""):
    ev.append({"id": f"e{len(ev)}", "title": title, "date": (today+timedelta(off)).isoformat(),
               "start": s, "end": en, "notes": "", "location": loc, "calendar": cal,
               "recur": "none", "reminder_min": -1, "notified_for": "", "all_day": False})
e(-3,"Design review","10:00","11:00","work","Studio")
e(-1,"Dentist","09:30","10:15")
e(0,"Team standup","09:00","09:30","work")
e(0,"Lunch with Sara","13:00","14:00","home","Cafe Aroma")
e(0,"Release review","16:00","17:00","work")
e(1,"Focus block","10:00","12:00","work")
e(1,"Gym","18:00","19:00")
e(2,"Client call","11:00","12:00","work")
e(3,"Book club","19:00","20:30","home","Library")
e(5,"Flight to Gilgit","07:45","09:00","home","Airport")
e(6,"Hunza trip","09:00","18:00","home","Karimabad")
e(8,"Portfolio review","14:00","15:00","work")
e(10,"Family dinner","19:30","21:30")
e(-6,"Workshop","10:00","13:00","work")
e(13,"Dentist follow-up","09:30","10:00")
w(f"{H}/.local/share/markhor/calendar.json", json.dumps({
  "calendars":[{"id":"home","name":"Home","colour":"blue","visible":True},
               {"id":"work","name":"Work","colour":"orange","visible":True}],
  "events":ev}, indent=1))
_n=datetime.now()
def fut(h):
    t=min(_n+timedelta(hours=h), _n.replace(hour=23,minute=30)); return t.strftime("%H:%M")
w(f"{H}/.local/share/markhor/reminders.json", json.dumps({"items":[
  {"id":"r1","title":"Send the proposal","due_date":today.isoformat(),"due_time":fut(2),"done":False,"list":"Work"},
  {"id":"r2","title":"Book airport taxi","due_date":today.isoformat(),"due_time":fut(4),"done":False,"list":"Personal"},
  {"id":"r3","title":"Water the plants","due_date":today.isoformat(),"due_time":fut(6),"done":False,"list":"Home"},
  {"id":"r4","title":"Renew library books","due_date":(today+timedelta(2)).isoformat(),"due_time":"10:00","done":False,"list":"Personal"},
]}, indent=1))
now = datetime.now()
def hm(mins): return (now - timedelta(minutes=mins)).strftime("%H:%M")
w(f"{H}/.local/share/markhor/notifications.json", json.dumps([
 {"id":1,"app":"Calendar","summary":"Release review at 16:00","body":"Studio, with the design team.","icon":"markhor-calendar","time":hm(140)},
 {"id":2,"app":"Markhor Store","summary":"Updates available","body":"3 packages can be updated.","icon":"markhor-store","time":hm(95)},
 {"id":3,"app":"Reminders","summary":"Send the proposal","body":"Due later today.","icon":"markhor-reminders","time":hm(52)},
 {"id":4,"app":"Weather","summary":"Clear skies in Hunza","body":"Sunny all afternoon, cold after sunset.","icon":"markhor-weather","time":hm(18)},
 {"id":5,"app":"Calendar","summary":"Design review moved","body":"The review now starts at 16:00 in the studio. Bring the wallpaper prints.","icon":"markhor-calendar","time":hm(9)},
], indent=1))
print("DEMO_DATA_OK")
PYEOF
cp assets/wallpapers/aurora-light.png "$PROOF_HOME/Pictures/Aurora Light.png" 2>/dev/null || true
cp assets/wallpapers/aurora-dark.png "$PROOF_HOME/Pictures/Aurora Dark.png" 2>/dev/null || true
# Real weather cache (same Open-Meteo query the app makes) so the
# widget has live data before the app itself fetches.
for spec in "Hunza 36.3167 74.65" "Islamabad 33.7294 73.0931" "London 51.5074 -0.1278"; do
    set -- $spec
    curl -fsS --max-time 15 "https://api.open-meteo.com/v1/forecast?latitude=$2&longitude=$3&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,pressure_msl&hourly=temperature_2m,apparent_temperature,weather_code,precipitation_probability,precipitation,wind_speed_10m,relative_humidity_2m,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max&forecast_days=10&timezone=auto" \
      -o "$PROOF_TMP/wx-$1.json" 2>/dev/null && python3 -c "
import json,time,sys
d=json.load(open('$PROOF_TMP/wx-$1.json'))
json.dump({'fetched_at':int(time.time()),'data':d}, open('$PROOF_HOME/.cache/markhor/weather-$1.json','w'))
print('WX_CACHE $1')" || echo "WX_WARN $1 fetch failed"
done

fail() { echo "V013_FAIL: $1"; tail -30 "$PROOF_TMP/session.log" 2>/dev/null || true; exit 1; }
kill_pid() { [ -n "${1:-}" ] && kill "$1" 2>/dev/null || true; }
APP_PID=""; EXTRA_PIDS=""
stop_app() {
    if [ -n "$APP_PID" ]; then
        for c in $(pgrep -P "$APP_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$APP_PID"
    fi
    APP_PID=""; sleep 1
}
stop_extras() { for p in $EXTRA_PIDS; do kill_pid "$p"; done; EXTRA_PIDS=""; sleep 1; }
cleanup() {
    stop_app; stop_extras
    if [ -n "${SES_PID:-}" ]; then
        for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
        kill_pid "$SES_PID"
    fi
    sleep 1; kill_pid "${_XV:-}"; kill_pid "${DBUS_PID:-}"
    rm -rf "$LOCKDIR" 2>/dev/null || true
    if [ -z "${V013_KEEP:-}" ]; then safe_rm "$V013_REAL_HOME"; safe_rm "$PROOF_TMP";
    else echo "V013_KEEP home=$PROOF_HOME tmp=$PROOF_TMP"; fi
}
trap cleanup EXIT
Xvfb $DISP -screen 0 1280x720x24 >/dev/null 2>&1 &
_XV=$!; sleep 1; export DISPLAY=$DISP
eval "$(dbus-daemon --session --fork --print-address=1 --print-pid=1 | awk 'NR==1{print "DBUS_SESSION_BUS_ADDRESS="$1} NR==2{print "DBUS_PID="$1}')"
export DBUS_SESSION_BUS_ADDRESS
start_session() { # $1 mode $2 comp (default off)
    COMP="${2:-off}"
    printf 'mode = "%s"\n' "$1" > "$CFG/theme.toml"
    printf 'comp_mode = "%s"\n' "$COMP" > "$CFG/wm.toml"
    : > "$PROOF_TMP/session.log"
    markhor-session >"$PROOF_TMP/session.log" 2>&1 &
    SES_PID=$!
    i=0; while [ $i -lt 60 ]; do grep -q SESSION_STARTED "$PROOF_TMP/session.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q SESSION_STARTED "$PROOF_TMP/session.log" || fail "session $1"
    sleep 3
}
stop_session() {
    for c in $(pgrep -P "$SES_PID" 2>/dev/null || true); do kill_pid "$c"; done
    kill_pid "$SES_PID"; SES_PID=""; sleep 1
}
want() { [ -z "${ONLY:-}" ] && return 0; case " $ONLY " in *" $1 "*) return 0;; *) return 1;; esac; }
shot() {
    xdotool mousemove 6 712 2>/dev/null || true; sleep 0.4
    if [ "$COMP" = "on" ]; then
        sh scripts/ov-capture.sh "$OUT/$1" $SW $SH || fail "capture $1"
        [ -s "$OUT/$1" ] || fail "capture $1 empty"
        echo "SHOT $1"; return 0
    fi
    ROOT_ID=$(xwininfo -root | awk '/Window id:/ {print $4}')
    OV_ID="$ROOT_ID" OV_W=$SW OV_H=$SH OV_OUT="$PROOF_TMP/root.rgb" \
        target/debug/examples/ovdump >/dev/null 2>&1 || fail "capture $1"
    python3 -c "
from PIL import Image
d=open('$PROOF_TMP/root.rgb','rb').read(); assert len(d)==$SW*$SH*4, len(d)
Image.frombytes('RGB',($SW,$SH),d,'raw','BGRX').save('$OUT/$1')" || fail "capture $1"
    [ -s "$OUT/$1" ] || fail "capture $1 empty"
    echo "SHOT $1"
}
app_shot() { # $1 file $2 settle-secs, rest = command
    _f=$1; _s=$2; shift 2
    want "$_f" || return 0
    "$@" >"$PROOF_TMP/app-$_f.log" 2>&1 & APP_PID=$!
    sleep "$_s"; shot "$_f"; stop_app
}
lock_shot() {
    : > "$PROOF_TMP/lock.log"
    markhor-lock >"$PROOF_TMP/lock.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 40 ]; do grep -q LOCK_READY "$PROOF_TMP/lock.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q "LOCK_READY user=alex" "$PROOF_TMP/lock.log" || fail "lock $1 not demo user"
    sleep 1; shot "$1"; stop_app; sleep 1
}


# ================= 0.1.3 =================
win_geo() { # $1 name
    WID=$(xdotool search --name "$1" 2>/dev/null | head -1)
    [ -n "$WID" ] || fail "window $1 not found"
    WX=$(xwininfo -id "$WID" | awk '/Absolute upper-left X/ {print $4}')
    WY=$(xwininfo -id "$WID" | awk '/Absolute upper-left Y/ {print $4}')
    WW=$(xwininfo -id "$WID" | awk '/Width:/ {print $2}')
    WH=$(xwininfo -id "$WID" | awk '/Height:/ {print $2}')
    echo "WIN $1 $WX,$WY ${WW}x$WH"
}
wheel() { # $1 clicks down in content pane
    xdotool mousemove $((WX + WW * 2 / 3)) $((WY + WH / 2))
    i=0; while [ $i -lt "$1" ]; do xdotool click 5; sleep 0.2; i=$((i+1)); done
    sleep 1
}
start_session light
# Weather (fresh spacing) + Notice Center (cards sized by body)
app_shot weather-app.png 7 markhor-weather
if want notice-center.png; then
    markhorctl notify center >/dev/null 2>&1 || true; sleep 1.8
    shot notice-center.png
    markhorctl notify center >/dev/null 2>&1 || true; sleep 0.8
fi
# Settings -> Desktop & Dock -> Desktop Widgets (below the fold:
# wheel to the end, same as widgets-toggle-proof.sh)
if want settings-widgets.png; then
    markhor-settings --page desktop-dock >"$PROOF_TMP/widgets-settings.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_WIDGETS_GEOM "$PROOF_TMP/widgets-settings.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q SETTINGS_WIDGETS_GEOM "$PROOF_TMP/widgets-settings.log" || fail "widgets section never painted"
    sleep 1; win_geo "System Settings"; wheel 14
    grep SETTINGS_WIDGETS_GEOM "$PROOF_TMP/widgets-settings.log" | tail -1
    shot settings-widgets.png; stop_app
fi
# Wallpaper gallery: provenance is machine-checked from the page
# log (Built-in = Aurora pair + six logo wallpapers, none under
# Your Pictures on a fresh home), then scrolled into frame.
if want wallpaper-gallery.png || want desktop-new-wallpaper.png; then
    markhor-settings --page wallpaper >"$PROOF_TMP/wp.log" 2>&1 & APP_PID=$!
    i=0; while [ $i -lt 60 ]; do grep -q SETTINGS_WALLPAPER_PAGE "$PROOF_TMP/wp.log" 2>/dev/null && break; sleep 0.5; i=$((i+1)); done
    grep -q SETTINGS_WALLPAPER_PAGE "$PROOF_TMP/wp.log" || fail "wallpaper page never painted"
    sleep 1.5
    python3 - "$PROOF_TMP/wp.log" <<'PYEOF' || fail "wallpaper provenance"
import re, sys
lines=[l for l in open(sys.argv[1],errors="replace") if l.startswith("SETTINGS_WALLPAPER_PAGE ")]
assert lines
m=re.search(r"sections=\[(.*)\]\s*$", lines[-1]); assert m, lines[-1]
tiles=[]
for t in m.group(1).split(";"):
    i,sec,label=t.split(":",2); tiles.append((int(i),sec,label))
builtin=[l for _,s,l in tiles if s=="Built-in"]
yours=[l for _,s,l in tiles if s=="Your_Pictures"]
print("WP_TILES builtin=%s yours=%s recents=%s" % (builtin,yours,[l for _,s,l in tiles if s=="Recents"]))
assert builtin[:2]==["Aurora_Light","Aurora_Dark"], builtin
assert len(builtin)==8, builtin
for n in ("Markhor_Aurora","Markhor_Crimson","Markhor_Highlands","Markhor_Onyx","Markhor_Porcelain","Markhor_Topography"):
    assert n in builtin, (n,builtin)
assert yours==[], yours
print("WP_PROVENANCE_OK builtin=8 yours=0")
PYEOF
    if want wallpaper-gallery.png; then
        win_geo "System Settings"; wheel "${WP_WHEEL:-5}"
        shot wallpaper-gallery.png
    fi
    stop_app
fi
# Desktop wearing a new wallpaper. Written through the real store
# file the Settings Set button writes (wallpapers.toml v2), then a
# fresh session so the WM picks it up exactly as at login.
stop_session
if want desktop-new-wallpaper.png; then
    cat > "$CFG/wallpapers.toml" <<'EOF'
[default]
source = "image"
file = "markhor-highlands.png"
mode = "fill"
EOF
    printf 'enabled = true\nwidgets = ["clock", "calendar"]\n' > "$CFG/widgets.toml"
    start_session light
    sleep 2; shot desktop-new-wallpaper.png
    stop_session
fi
sh scripts/audit-privacy.sh
echo "V013_SHOTS_OK $OUT"
ls -l "$OUT"
