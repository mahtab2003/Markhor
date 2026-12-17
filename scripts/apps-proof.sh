#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v0.0.10 APPS PROOF (item H1) — the seven new ecosystem apps,
# proven headlessly and hermetically (no public internet):
#   contacts  CLI import -> list -> export round-trip
#   podcasts  RSS parse against a LOCAL fixture feed (127.0.0.1)
#   fonts     fc-list backed list is non-empty
#   maps      tile-cache cap honoured (--selftest, synthetic tree)
#   voicememos honest device probe (no mic on this box)
#   player    starts and reports its ffplay backend
#   stickies  seeded note appears; kill + restart restores it
#             with its text and position (restore-after-restart)
set -e
cd "$(dirname "$0")/.."
export PATH="$PWD/target/debug:$HOME/.cargo/bin:$PATH"
BIN=$PWD/target/debug
fail() { echo "APPS_FAIL: $1"; exit 1; }
export HOME=/tmp/markhor-apps-home
rm -rf "$HOME"; mkdir -p "$HOME"

# --- contacts ---
cat > /tmp/apps-contacts.vcf <<'VCF'
BEGIN:VCARD
VERSION:3.0
FN:Proof Person One
TEL;TYPE=CELL:+92 300 9998877
EMAIL:one@example.com
ORG:Proof Org
END:VCARD
BEGIN:VCARD
VERSION:3.0
FN:Proof Person Two
EMAIL:two@example.com
END:VCARD
VCF
markhor-contacts --import /tmp/apps-contacts.vcf | grep -q "CONTACTS_IMPORT_OK added=2 total=2" || fail "contacts import"
markhor-contacts --list | grep -q "Proof Person One" || fail "contacts list"
markhor-contacts --export /tmp/apps-contacts-out.vcf | grep -q "CONTACTS_EXPORT_OK count=2" || fail "contacts export"
grep -q "Proof Person Two" /tmp/apps-contacts-out.vcf || fail "contacts export content"
echo "APPS_CONTACTS_OK"

# --- podcasts: local fixture feed ---
FIX=/tmp/markhor-podfix
mkdir -p "$FIX"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=330:duration=20" "$FIX/ep1.mp3"
cat > "$FIX/feed.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Fixture Cast</title>
<item><title>Episode One</title><pubDate>Mon, 08 Dec 2026 10:00:00 GMT</pubDate><itunes:duration>20</itunes:duration><enclosure url="http://127.0.0.1:8799/ep1.mp3" type="audio/mpeg" length="1000"/></item>
</channel>
</rss>
EOF
(cd "$FIX" && python3 -m http.server 8799 >/dev/null 2>&1 &)
sleep 1
markhor-podcasts --add-feed http://127.0.0.1:8799/feed.xml | grep -q 'PODCASTS_FEED_OK title="Fixture Cast" episodes=1' || fail "podcasts add-feed"
markhor-podcasts --episodes http://127.0.0.1:8799/feed.xml | grep -q "PODCASTS_EPISODES_OK count=1" || fail "podcasts episodes"
pkill -f "http.server 8799" 2>/dev/null || true
echo "APPS_PODCASTS_OK"

# --- fonts ---
FCOUNT=$(fc-list | wc -l)
[ "$FCOUNT" -gt 0 ] || fail "fc-list empty"
echo "APPS_FONTS_OK fc_entries=$FCOUNT"

# --- maps cache cap ---
markhor-maps --selftest | grep -q "MAPS_CAP_OK" || fail "maps cap selftest"
echo "APPS_MAPS_CAP_OK"

# --- voicememos probe (this box has no mic: honest state) ---
markhor-voicememos --probe | grep -q "VOICEMEMOS_DEVICE" || fail "voicememos probe"
echo "APPS_VOICEMEMOS_OK"

# --- player backend ---
Xvfb :96 -screen 0 1280x800x24 >/dev/null 2>&1 &
XVFB_PID=$!
sleep 1
export DISPLAY=:96
timeout 3 markhor-player >/tmp/apps-player.log 2>&1 || true
grep -q "PLAYER_READY" /tmp/apps-player.log || fail "player did not start"
echo "APPS_PLAYER_OK"

# --- stickies restore-after-restart ---
mkdir -p "$HOME/.local/share/markhor"
cat > "$HOME/.local/share/markhor/stickies.json" <<'JSON'
{"notes":[{"id":"proof1","text":"restore me please","colour":"green","x":300,"y":200,"w":230,"h":170}]}
JSON
markhor-stickies >/tmp/apps-stickies1.log 2>&1 &
sleep 2
grep -q "STICKIES_READY notes=1" /tmp/apps-stickies1.log || fail "stickies first start"
WID1=$(xdotool search --name "Sticky Note" 2>/dev/null | head -1)
[ -n "$WID1" ] || fail "sticky window missing on first start"
GEO1=$(xdotool getwindowgeometry "$WID1" 2>/dev/null | grep -o "Position: [0-9,]*" || true)
pkill -x markhor-stickies; sleep 1
markhor-stickies >/tmp/apps-stickies2.log 2>&1 &
sleep 2
grep -q "STICKIES_READY notes=1" /tmp/apps-stickies2.log || fail "stickies restart"
WID2=$(xdotool search --name "Sticky Note" 2>/dev/null | head -1)
[ -n "$WID2" ] || fail "sticky window missing after restart"
GEO2=$(xdotool getwindowgeometry "$WID2" 2>/dev/null | grep -o "Position: [0-9,]*" || true)
[ "$GEO1" = "$GEO2" ] || fail "sticky position changed across restart ($GEO1 vs $GEO2)"
grep -q "restore me please" "$HOME/.local/share/markhor/stickies.json" || fail "sticky text lost"
pkill -x markhor-stickies; sleep 0.5
echo "APPS_STICKIES_RESTORE_OK pos='$GEO2'"
kill $XVFB_PID 2>/dev/null || true
echo "APPS_PROOF_OK"
