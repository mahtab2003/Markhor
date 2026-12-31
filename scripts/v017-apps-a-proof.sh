#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v017-apps-a-proof.sh — v0.0.17 F2-A apps proof: Notes,
# Calendar, Reminders, Contacts, Sticky Notes.
#
# Hermetic: temp HOME, Xvfb, seeded stores in the real on-disk
# formats. Each app is driven through its GUI with xdotool
# (clicks, typing, Cmd/Ctrl shortcuts) and the headline state is
# asserted ON DISK afterwards:
#   notes     note in a folder, pinned via Ctrl+Shift+P, exported
#             .md file exists with checklist content
#   calendar  seeded weekly event + reminder persisted, next
#             occurrences computed by the CLI hook, GUI-created
#             event persisted, ICS export carries RRULE/VALARM
#   reminders GUI-created list item with due+priority+flag,
#             then completed via its checkbox, all persisted
#   contacts  GUI-created group, exported .vcf contents (FN,
#             CATEGORIES), vCard import creates group membership
#   stickies  colour + float-on-top (Ctrl+Shift+F) + typed text
#             persisted across a restart
# Screenshots (light + dark) land in docs/screenshots/v0.0.17/.
# Prints APPS_A_V017_PROOF_OK only if every assertion passes.
set -u
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
. "$(dirname "$0")/proof-common.sh"

fail() { echo "APPS_A_V017_PROOF_FAIL: $1"; exit 1; }

CARGO_BUILD_JOBS=2 cargo build -p markhor-notes -p markhor-calendar -p markhor-reminders \
  -p markhor-contacts -p markhor-stickies >/tmp/v017-apps-a-build-$RUN_ID.log 2>&1 \
  || { tail -20 /tmp/v017-apps-a-build-$RUN_ID.log; fail "cargo build"; }
echo "BUILD_OK"

export HOME=/tmp/markhor-v017-apps-a-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/.local/share/markhor/notes/Work" \
  "$HOME/Documents" "$HOME/.local/share/markhor"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"
export XDG_RUNTIME_DIR=/tmp/markhor-v017-apps-a-run-$RUN_ID
mkdir -p "$XDG_RUNTIME_DIR"

TODAY=$(date +%F)
TOMORROW=$(date -d tomorrow +%F)
YESTERDAY=$(date -d yesterday +%F)
NEXTWEEK=$(date -d "+7 days" +%F)

# --- seed stores (real formats, incl. v0.0.17 extensions) ---
cat > "$HOME/.local/share/markhor/notes/Work/quarterly.md" <<'EOF'
Quarterly Plan
## Goals
Ship the **bold** release with *care*.
- [ ] Draft the announcement
- [x] Book the venue
- Review the budget
EOF
cat > "$HOME/.local/share/markhor/notes/shopping.md" <<'EOF'
Shopping
Milk, eggs, coffee beans.
EOF
cat > "$HOME/.local/share/markhor/notes/.markhor-meta.json" <<'EOF'
{"pinned": [], "created": {}, "sort": "edited"}
EOF
python3 - "$HOME" "$TODAY" "$YESTERDAY" <<'PYEOF'
import json, sys
home, today, yesterday = sys.argv[1], sys.argv[2], sys.argv[3]
cal = {
  "calendars": [
    {"id": "home", "name": "Home", "colour": "blue", "visible": True},
    {"id": "work", "name": "Work", "colour": "orange", "visible": True},
  ],
  "events": [
    {"id": "evt-standup", "title": "Proof Standup", "date": yesterday,
     "start": "09:30", "end": "09:45", "notes": "Daily sync",
     "location": "Room 1", "calendar": "work", "recur": "weekly",
     "recur_until": None, "reminder_min": 15, "notified_for": ""},
    {"id": "evt-dentist", "title": "Dentist", "date": today,
     "start": "14:00", "end": "15:00", "notes": "", "location": "Clinic",
     "calendar": "home", "recur": "none", "recur_until": None,
     "reminder_min": 60, "notified_for": ""},
  ],
}
json.dump(cal, open(home + "/.local/share/markhor/calendar.json", "w"), indent=1)
rem = {
  "lists": [{"name": "Home", "colour": "green"}, {"name": "Work", "colour": "orange"}],
  "items": [
    {"id": "rem-1", "title": "Overdue report", "due_date": yesterday,
     "due_time": "17:00", "done": False, "notified": True, "list": "Work",
     "priority": 2, "flagged": True, "notes": "Send to the team"},
    {"id": "rem-2", "title": "Buy milk", "due_date": today,
     "due_time": "18:00", "done": False, "notified": False, "list": "Home",
     "priority": 0, "flagged": False, "notes": ""},
    {"id": "rem-3", "title": "Old task", "due_date": yesterday,
     "due_time": "09:00", "done": True, "notified": True, "list": "Home",
     "priority": 1, "flagged": False, "notes": ""},
  ],
}
json.dump(rem, open(home + "/.local/share/markhor/reminders.json", "w"), indent=1)
con = {
  "groups": [{"name": "Family", "members": ["c1"]}],
  "sort": "first",
  "contacts": [
    {"id": "c1", "first": "Ada", "last": "Lovelace", "name": "Ada Lovelace",
     "phones": ["+44 20 111", "+44 20 222"], "emails": ["ada@example.com"],
     "phone": "+44 20 111", "email": "ada@example.com",
     "address": "12 Analytical Way, London", "birthday": "1815-12-10",
     "org": "Engines Ltd", "notes": "First programmer"},
    {"id": "c2", "first": "Alan", "last": "Turing", "name": "Alan Turing",
     "phones": ["+44 20 333"], "emails": ["alan@example.com"],
     "phone": "+44 20 333", "email": "alan@example.com",
     "address": "Bletchley Park", "birthday": "1912-06-23",
     "org": "Computing Lab", "notes": ""},
  ],
}
json.dump(con, open(home + "/.local/share/markhor/contacts.json", "w"), indent=1)
sti = {"notes": [
  {"id": "proof1", "text": "Float me\nand keep my colour", "colour": "pink",
   "x": 120, "y": 120, "w": 250, "h": 180, "font_size": 15,
   "font_family": "", "float": False, "translucent": False,
   "collapsed": False, "saved_h": 180},
  {"id": "proof2", "text": "Groceries\n- coffee\n- oats", "colour": "green",
   "x": 460, "y": 200, "w": 230, "h": 170, "font_size": 0,
   "font_family": "serif", "float": False, "translucent": True,
   "collapsed": False, "saved_h": 170},
  {"id": "proof3", "text": "Collapsed idea", "colour": "blue",
   "x": 780, "y": 140, "w": 230, "h": 170, "font_size": 0,
   "font_family": "", "float": False, "translucent": False,
   "collapsed": True, "saved_h": 170},
]}
json.dump(sti, open(home + "/.local/share/markhor/stickies.json", "w"), indent=1)
PYEOF

Xvfb $DISP -screen 0 1280x800x24 >/dev/null 2>&1 &
_XV=$!
cleanup() {
    for p in markhor-notes markhor-calendar markhor-reminders markhor-contacts markhor-stickies; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT
sleep 1
export DISPLAY=$DISP
xsetroot -solid gray50 2>/dev/null || true

SHOTS=docs/screenshots/v0.0.17
mkdir -p "$SHOTS"
shot() {
    import -window root "$SHOTS/$1.png" 2>/dev/null || fail "screenshot $1"
    _sz=$(stat -c %s "$SHOTS/$1.png")
    [ "$_sz" -gt 8000 ] || fail "screenshot $1 suspiciously small ($_sz bytes)"
    echo "SHOT_OK $1 $_sz"
}
click() { xdotool mousemove "$1" "$2" click 1; sleep "${3:-0.7}"; }
dark() { printf 'mode = "dark"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2; }
light() { printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"; sleep 2; }
stop_app() { pkill -x "$(printf %.15s "$1")" 2>/dev/null || true; sleep 0.8; }

# ================= Notes =================
MARKHOR_NOTES_GEOMETRY=60,50,980,600 markhor-notes >/tmp/v017-notes-$RUN_ID.log 2>&1 &
sleep 2
grep -q "NOTES_READY notes=2 folders=1" /tmp/v017-notes-$RUN_ID.log || fail "notes ready"
click 150 170 0.8          # Work folder row
click 150 285 0.8          # the Quarterly Plan note
click 700 300 0.5          # editor body
xdotool key ctrl+shift+p; sleep 0.8   # pin
xdotool key ctrl+e; sleep 0.8         # export .md
shot notes-light
dark; shot notes-dark; light
stop_app markhor-notes
python3 - "$HOME" <<'PYEOF' || fail "notes on-disk assertions"
import json, os, sys
home = sys.argv[1]
meta = json.load(open(home + "/.local/share/markhor/notes/.markhor-meta.json"))
assert "Work/quarterly.md" in meta["pinned"], meta
assert os.path.exists(home + "/.local/share/markhor/notes/Work/quarterly.md")
exported = home + "/Documents/quarterly-plan.md"
assert os.path.exists(exported), os.listdir(home + "/Documents")
body = open(exported).read()
assert "- [ ] Draft the announcement" in body, body
print("NOTES_DISK_OK pinned+folder+export")
PYEOF
markhor-notes --list | grep -q "Work/quarterly.md | Quarterly Plan | pinned=true" \
  || fail "notes --list pinned"
markhor-notes --export "$HOME/Documents/quarterly.txt" quarterly | grep -q NOTES_EXPORT_OK \
  || fail "notes txt export hook"
grep -q "☐ Draft" "$HOME/Documents/quarterly.txt" || fail "notes txt checklist strip"
echo "NOTES_OK"

# ================= Calendar =================
MARKHOR_CALENDAR_GEOMETRY=40,40,1120,660 markhor-calendar >/tmp/v017-calendar-$RUN_ID.log 2>&1 &
sleep 2
grep -q "CALENDAR_READY events=2 calendars=2" /tmp/v017-calendar-$RUN_ID.log || fail "calendar ready"
shot calendar-light
click 140 657 1            # New Event button (sidebar)
xdotool type "Proof Lunch"; sleep 0.5
xdotool key Return; sleep 1
dark; shot calendar-dark; light
stop_app markhor-calendar
python3 - "$HOME" <<'PYEOF' || fail "calendar on-disk assertions"
import json, sys
cal = json.load(open(sys.argv[1] + "/.local/share/markhor/calendar.json"))
ev = {e["title"]: e for e in cal["events"]}
assert "Proof Lunch" in ev, list(ev)
s = ev["Proof Standup"]
assert s["recur"] == "weekly" and s["reminder_min"] == 15 and s["location"] == "Room 1", s
assert {c["name"] for c in cal["calendars"]} == {"Home", "Work"}
print("CALENDAR_DISK_OK gui-event+recur+reminder+calendars")
PYEOF
# Weekly from yesterday: occurrences are +6d and +13d from today.
OCC=$(markhor-calendar --occurrences standup "$TODAY" 2)
echo "$OCC"
echo "$OCC" | grep -q "dates=$(date -d '+6 days' +%F),$(date -d '+13 days' +%F)" \
  || fail "calendar occurrence computation"
markhor-calendar --export "$HOME/Documents/cal.ics" | grep -q CALENDAR_EXPORT_OK || fail "ics export"
grep -q "RRULE:FREQ=WEEKLY" "$HOME/Documents/cal.ics" || fail "ics RRULE"
grep -q "TRIGGER:-PT15M" "$HOME/Documents/cal.ics" || fail "ics VALARM"
grep -q "LOCATION:Room 1" "$HOME/Documents/cal.ics" || fail "ics LOCATION"
echo "CALENDAR_OK"

# ================= Reminders =================
MARKHOR_REMINDERS_GEOMETRY=90,60,900,620 markhor-reminders >/tmp/v017-reminders-$RUN_ID.log 2>&1 &
sleep 2
grep -q "REMINDERS_READY items=3 lists=2" /tmp/v017-reminders-$RUN_ID.log || fail "reminders ready"
click 140 426 0.8          # Work list row
click 666 450 0.5          # title field (v0.0.22 editor)
xdotool type "Proof task"; sleep 0.4
click 466 552 0.5          # due date field
xdotool type "$TOMORROW"; sleep 0.4
click 451 586 0.4; click 451 586 0.4; click 451 586 0.4   # priority -> High
click 599 586 1            # Flag toggle
click 426 654 2            # Add
shot reminders-light
dark; shot reminders-dark; light
# Complete it via its checkbox (sorted first: priority high).
click 377 129 1
stop_app markhor-reminders
python3 - "$HOME" "$TOMORROW" <<'PYEOF' || fail "reminders on-disk assertions"
import json, sys
rem = json.load(open(sys.argv[1] + "/.local/share/markhor/reminders.json"))
items = {r["title"]: r for r in rem["items"]}
p = items.get("Proof task")
assert p, list(items)
assert p["list"] == "Work" and p["priority"] == 3 and p["flagged"] is True, p
assert p["due_date"] == sys.argv[2], p
assert p["done"] is True, p
assert {l["name"] for l in rem["lists"]} == {"Home", "Work"}
print("REMINDERS_DISK_OK list+due+priority+flag+completed")
PYEOF
markhor-reminders --list | grep -q "Proof task" || fail "reminders --list"
echo "REMINDERS_OK"

# ================= Contacts =================
MARKHOR_CONTACTS_GEOMETRY=110,60,980,620 markhor-contacts >/tmp/v017-contacts-$RUN_ID.log 2>&1 &
sleep 2
grep -q "CONTACTS_READY count=2 groups=1" /tmp/v017-contacts-$RUN_ID.log || fail "contacts ready"
click 343 79 1             # New Group button
xdotool mousemove 600 302; xdotool type "Proof Group"; sleep 0.4
xdotool key Return; sleep 1
click 200 109 0.8          # All Contacts
click 200 253 0.8          # first contact (Ada)
shot contacts-light
click 731 511 1            # Export vCard
dark; shot contacts-dark; light
stop_app markhor-contacts
python3 - "$HOME" <<'PYEOF' || fail "contacts on-disk assertions"
import json, os, sys
home = sys.argv[1]
store = json.load(open(home + "/.local/share/markhor/contacts.json"))
groups = {g["name"]: g for g in store["groups"]}
assert "Proof Group" in groups, list(groups)
assert groups["Family"]["members"] == ["c1"], groups
vcf = home + "/Documents/ada-lovelace.vcf"
assert os.path.exists(vcf), os.listdir(home + "/Documents")
body = open(vcf).read()
for needle in ["FN:Ada Lovelace", "N:Lovelace;Ada", "TEL:+44 20 222",
               "BDAY:1815-12-10", "CATEGORIES:Family", "ORG:Engines Ltd"]:
    assert needle in body, (needle, body)
print("CONTACTS_DISK_OK group+vcf-contents")
PYEOF
cat > "$HOME/Documents/import.vcf" <<'EOF'
BEGIN:VCARD
VERSION:3.0
FN:Grace Hopper
TEL:+1 555 0100
EMAIL:grace@example.com
CATEGORIES:Proof Group
END:VCARD
EOF
markhor-contacts --import "$HOME/Documents/import.vcf" | grep -q "CONTACTS_IMPORT_OK added=1" \
  || fail "contacts vcard import"
markhor-contacts --list | grep -q "GROUP Proof Group members=1" || fail "import group membership"
markhor-contacts --export-one grace "$HOME/Documents/grace.vcf" | grep -q CONTACTS_EXPORT_ONE_OK \
  || fail "contacts export-one"
grep -q "CATEGORIES:Proof Group" "$HOME/Documents/grace.vcf" || fail "export-one categories"
echo "CONTACTS_OK"

# ================= Sticky Notes =================
markhor-stickies >/tmp/v017-stickies-$RUN_ID.log 2>&1 &
sleep 2
grep -q "STICKIES_READY notes=3" /tmp/v017-stickies-$RUN_ID.log || fail "stickies ready"
click 245 210 0.8          # first sticky body
xdotool key End; xdotool type " proof"; sleep 0.6
xdotool key ctrl+shift+f; sleep 0.8   # float on top
shot stickies-light
dark; shot stickies-dark; light
stop_app markhor-stickies
python3 - "$HOME" <<'PYEOF' || fail "stickies on-disk assertions"
import json, sys
notes = {n["id"]: n for n in json.load(open(sys.argv[1] + "/.local/share/markhor/stickies.json"))["notes"]}
p = notes["proof1"]
assert p["colour"] == "pink" and p["float"] is True, p
assert "proof" in p["text"], p
assert notes["proof2"]["translucent"] is True
assert notes["proof3"]["collapsed"] is True
print("STICKIES_DISK_OK colour+float+text+translucent+collapsed")
PYEOF
# Restart restores them.
markhor-stickies >/tmp/v017-stickies2-$RUN_ID.log 2>&1 &
sleep 2
grep -q "STICKIES_READY notes=3" /tmp/v017-stickies2-$RUN_ID.log || fail "stickies restart"
WID=$(xdotool search --name "Sticky Note" | head -1)
[ -n "$WID" ] || fail "sticky window after restart"
stop_app markhor-stickies
markhor-stickies --list | grep "proof1 | colour=pink float=true" >/dev/null || fail "stickies --list"
echo "STICKIES_OK"

echo "APPS_A_V017_PROOF_OK"
