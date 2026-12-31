#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# v017-apps-b-proof.sh — v0.0.17 workstream F2-B apps proof:
# Music, Photos, Podcasts, Voice Notes, Player, Preview,
# Screenshot, Fonts. Seeds a temp HOME with generated media
# (ffmpeg sine tracks, PNGs, a text PDF, a local file:// RSS
# fixture, a TTF copy), asserts headline features on disk/state
# through each app's headless hooks (same code paths as the UI),
# then launches every app on Xvfb in light and dark, verifies
# the published menu bar (File/Edit/View/Help) via
# _MARKHOR_APP_MENU, and captures docs/screenshots/v0.0.17/.
set -e
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PWD/target/debug:$PATH"
mkdir -p docs/screenshots/v0.0.17
# Lock first (proof-common single-flight), then build only this
# workstream's packages.
. "$(dirname "$0")/proof-common.sh"
CARGO_BUILD_JOBS=2 cargo build -p markhor-music -p markhor-photos -p markhor-podcasts \
    -p markhor-voicememos -p markhor-player -p markhor-preview -p markhor-screenshot -p markhor-fonts 2>/dev/null

fail() { echo "APPS_B_FAIL: $1"; exit 1; }

export HOME=/tmp/markhor-v017b-home-$RUN_ID
rm -rf "$HOME"
mkdir -p "$HOME/.config/markhor" "$HOME/Music/sub" "$HOME/Pictures" \
    "$HOME/import-src" "$HOME/podcast-media" "$HOME/Downloads" \
    "$HOME/.local/share/markhor/memos" "$HOME/Documents"
printf 'mode = "light"\n' > "$HOME/.config/markhor/theme.toml"

cleanup() {
    for p in markhor-music markhor-photos markhor-podcasts markhor-voicememos markhor-player \
             markhor-preview markhor-screenshot markhor-fonts ffplay; do
        pkill -x "$(printf %.15s "$p")" 2>/dev/null || true
    done
    [ -n "${_XV:-}" ] && kill $_XV 2>/dev/null || true
    rm -rf "$LOCKDIR" 2>/dev/null || true
}
trap cleanup EXIT

# ---------- seed media ----------
mk_track() { # $1 file $2 freq $3 title $4 artist $5 album
    ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=$2:duration=2" \
        -metadata title="$3" -metadata artist="$4" -metadata album="$5" "$1"
}
mk_track "$HOME/Music/alpha.mp3" 440 "Alpha Song" "Artist One" "Album Red"
mk_track "$HOME/Music/beta.mp3" 550 "Beta Song" "Artist One" "Album Red"
mk_track "$HOME/Music/sub/gamma.mp3" 660 "Gamma Tune" "Artist Two" "Album Blue"
mk_track "$HOME/Music/delta.mp3" 770 "Delta Song" "Artist Two" "Album Blue"

convert -size 320x240 gradient:red-blue "$HOME/Pictures/landscape.png"
convert -size 240x320 gradient:green-yellow "$HOME/Pictures/portrait.png"
convert -size 300x180 gradient:purple-orange "$HOME/import-src/extra.png"

ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=330:duration=3" "$HOME/podcast-media/ep1.mp3"
ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=390:duration=3" "$HOME/podcast-media/ep2.mp3"
cat > "$HOME/podcast-media/feed.xml" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Proof Cast</title><link>file://$HOME/podcast-media/</link>
<item><title>First Episode</title><pubDate>Mon, 01 Dec 2026 10:00:00 GMT</pubDate>
<itunes:duration>0:03</itunes:duration>
<enclosure url="file://$HOME/podcast-media/ep1.mp3" type="audio/mpeg"/></item>
<item><title>Second Episode</title><pubDate>Tue, 02 Dec 2026 10:00:00 GMT</pubDate>
<itunes:duration>0:03</itunes:duration>
<enclosure url="file://$HOME/podcast-media/ep2.mp3" type="audio/mpeg"/></item>
</channel></rss>
EOF
FEED="file://$HOME/podcast-media/feed.xml"
EP1="file://$HOME/podcast-media/ep1.mp3"
EP2="file://$HOME/podcast-media/ep2.mp3"

ffmpeg -y -loglevel error -f lavfi -i "sine=frequency=500:duration=2" \
    "$HOME/.local/share/markhor/memos/seed-memo.wav"

ffmpeg -y -loglevel error -f lavfi -i testsrc=size=320x240:rate=10:duration=2 \
    -f lavfi -i "sine=frequency=440:duration=2" -shortest "$HOME/clip.mp4"
ffmpeg -y -loglevel error -f lavfi -i testsrc=size=320x240:rate=10:duration=2 \
    -f lavfi -i "sine=frequency=550:duration=2" -shortest "$HOME/clip2.mp4"
cat > "$HOME/clip.srt" <<'EOF'
1
00:00:00,000 --> 00:00:01,500
Hello subtitles
EOF
ffmpeg -y -loglevel error -i "$HOME/clip.mp4" -i "$HOME/clip.srt" \
    -c copy -c:s srt "$HOME/clip-subs.mkv"

cp /usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf "$HOME/TestFont.ttf"

# Two-page text PDF (real Tj text so pdftotext search works).
python3 - "$HOME/doc.pdf" <<'PYEOF'
import sys
def page(text):
    return ("BT /F1 24 Tf 72 720 Td (%s) Tj ET" % text).encode()
objs = []
objs.append(b"<< /Type /Catalog /Pages 2 0 R >>")
objs.append(b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
for i, text in enumerate(["Hello Markhor Preview", "Second page zebra"]):
    content = page(text)
    objs.append(("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] "
                 "/Contents %d 0 R /Resources << /Font << /F1 7 0 R >> >> >>" % (5 + i)).encode())
    objs.append(content)
# objs order: 1 catalog,2 pages,3 page1,4 content1,5 page2,6 content2 -> fix refs
objs = [objs[0], objs[1],
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> >> >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>",
        objs[3], objs[5],
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
out = bytearray(b"%PDF-1.4\n")
offsets = []
for i, body in enumerate(objs, 1):
    offsets.append(len(out))
    if i in (5, 6):
        out += b"%d 0 obj\n<< /Length %d >>\nstream\n%s\nendstream\nendobj\n" % (i, len(body), body)
    else:
        out += b"%d 0 obj\n%s\nendobj\n" % (i, body)
xref = len(out)
out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1)
for off in offsets:
    out += b"%010d 00000 n \n" % off
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
open(sys.argv[1], "wb").write(bytes(out))
print("PDF_SEEDED")
PYEOF

# ---------- Music ----------
markhor-music --create-playlist "Favourites Mix" | grep -q MUSIC_PLAYLIST_OK || fail "music create playlist"
markhor-music --add-to-playlist "Favourites Mix" "$HOME/Music/alpha.mp3" | grep -q MUSIC_ADD_TO_PLAYLIST_OK || fail "music add alpha"
markhor-music --add-to-playlist "Favourites Mix" "$HOME/Music/beta.mp3" | grep -q "tracks=2" || fail "music add beta"
markhor-music --rename-playlist "Favourites Mix" "Road Trip" | grep -q MUSIC_PLAYLIST_RENAMED || fail "music rename playlist"
markhor-music --queue "$HOME/Music/beta.mp3" "$HOME/Music/sub/gamma.mp3" >/dev/null
markhor-music --play-next "$HOME/Music/alpha.mp3" >/dev/null
markhor-music --set-shuffle on >/dev/null
markhor-music --set-repeat all >/dev/null
markhor-music --search "Alpha" | grep -q "MUSIC_SEARCH_OK hits=1" || fail "music search"
markhor-music --groups albums | grep -q "MUSIC_GROUP Album Red 2" || fail "music album groups"
markhor-music --groups artists | grep -q "MUSIC_GROUP Artist Two 2" || fail "music artist groups"
python3 - <<'PYEOF'
import json, os
st = json.load(open(os.path.expanduser("~/.local/share/markhor/music.json")))
home = os.path.expanduser("~")
assert st["playlists"][0]["name"] == "Road Trip", st
assert len(st["playlists"][0]["tracks"]) == 2
assert st["queue"] == [f"{home}/Music/alpha.mp3", f"{home}/Music/beta.mp3", f"{home}/Music/sub/gamma.mp3"], st["queue"]
assert st["shuffle"] is True and st["repeat"] == 1
print("MUSIC_STATE_OK")
PYEOF
markhor-music --remove-from-library "$HOME/Music/delta.mp3" >/dev/null
markhor-music --search "Delta" | grep -q "hits=0" || fail "music delete-from-library still searchable"
[ -f "$HOME/Music/delta.mp3" ] || fail "music delete-from-library removed the file"
echo "MUSIC_PROOF_OK"

# ---------- Photos ----------
markhor-photos --create-album "Trips" | grep -q PHOTOS_ALBUM_OK || fail "photos create album"
markhor-photos --add-to-album "Trips" "$HOME/Pictures/landscape.png" | grep -q "photos=1" || fail "photos add to album"
markhor-photos --favourite "$HOME/Pictures/portrait.png" | grep -q PHOTOS_FAVOURITE_OK || fail "photos favourite"
markhor-photos --import "$HOME/import-src" | grep -q "PHOTOS_IMPORT_OK count=1" || fail "photos import"
[ -f "$HOME/Pictures/extra.png" ] || fail "photos imported file missing"
markhor-photos --rotate "$HOME/Pictures/extra.png" | grep -q PHOTOS_ROTATE_OK || fail "photos rotate"
DIMS=$(identify -format "%wx%h" "$HOME/Pictures/extra.png")
[ "$DIMS" = "180x300" ] || fail "photos rotate dims $DIMS != 180x300"
markhor-photos --info "$HOME/Pictures/landscape.png" | grep -q "width=320 height=240" || fail "photos info"
markhor-photos --search landscape | grep -q "PHOTOS_SEARCH_OK hits=1" || fail "photos search"
python3 - <<'PYEOF'
import json, os
st = json.load(open(os.path.expanduser("~/.local/share/markhor/photos.json")))
assert st["albums"][0]["name"] == "Trips" and len(st["albums"][0]["photos"]) == 1, st
assert len(st["favourites"]) == 1
print("PHOTOS_STATE_OK")
PYEOF
echo "PHOTOS_PROOF_OK"

# ---------- Podcasts (local file:// feed, no network) ----------
markhor-podcasts --add-feed "$FEED" | grep -q 'PODCASTS_FEED_OK title="Proof Cast" episodes=2' || fail "podcasts subscribe"
markhor-podcasts --episodes "$FEED" | grep -q "PODCASTS_EPISODES_OK count=2" || fail "podcasts episodes"
markhor-podcasts --download-episode "$FEED" 0 | grep -q PODCASTS_DOWNLOAD_OK || fail "podcasts download ep1"
markhor-podcasts --download-episode "$FEED" 1 | grep -q PODCASTS_DOWNLOAD_OK || fail "podcasts download ep2"
ls "$HOME/.local/share/markhor/podcast-downloads/" | grep -q "First Episode" || fail "podcasts download file missing"
markhor-podcasts --mark-played "$EP1" | grep -q PODCASTS_PLAYED_OK || fail "podcasts mark played"
markhor-podcasts --set-speed 1.5 | grep -q "PODCASTS_SPEED speed=1.5" || fail "podcasts speed"
markhor-podcasts --search "$FEED" First | grep -q "PODCASTS_SEARCH_OK hits=1" || fail "podcasts search"
markhor-podcasts --refresh "$FEED" | grep -q "PODCASTS_REFRESH_OK" || fail "podcasts refresh"
markhor-podcasts --delete-download "$EP2" | grep -q PODCASTS_DOWNLOAD_DELETED || fail "podcasts delete download"
if ls "$HOME/.local/share/markhor/podcast-downloads/" | grep -q "Second Episode"; then
    fail "podcasts deleted download still on disk"
fi
python3 - <<'PYEOF'
import json, os
st = json.load(open(os.path.expanduser("~/.local/share/markhor/podcasts.json")))
assert st["feeds"][0]["title"] == "Proof Cast", st
assert st["speed"] == 1.5
assert len(st["played"]) == 1 and len(st["downloads"]) == 1
print("PODCASTS_STATE_OK")
PYEOF
echo "PODCASTS_PROOF_OK"

# ---------- Voice Notes ----------
PROBE=$(markhor-voicememos --probe)
echo "$PROBE"
echo "$PROBE" | grep -qE "VOICEMEMOS_DEVICE|VOICEMEMOS_NO_MIC" || fail "voicememos probe marker"
markhor-voicememos --rename seed-memo renamed-memo | grep -q VOICEMEMOS_RENAME_OK || fail "voicememos rename"
[ -f "$HOME/.local/share/markhor/memos/renamed-memo.wav" ] || fail "voicememos renamed file missing"
markhor-voicememos --export renamed-memo "$HOME/Downloads" | grep -q VOICEMEMOS_EXPORT_OK || fail "voicememos export"
[ -f "$HOME/Downloads/renamed-memo.wav" ] || fail "voicememos export file missing"
markhor-voicememos --waveform "$HOME/.local/share/markhor/memos/renamed-memo.wav" | grep -qE "VOICEMEMOS_WAVEFORM bars=[1-9]" || fail "voicememos waveform"
markhor-voicememos --list | grep -q "VOICEMEMOS_LIST_OK count=1" || fail "voicememos list"
echo "VOICEMEMOS_PROOF_OK"

# ---------- Player ----------
markhor-player --backend | grep -qE "PLAYER_BACKEND (mpv|ffplay)" || fail "player backend detect"
markhor-player --add-playlist "$HOME/clip.mp4" "$HOME/clip2.mp4" | grep -q PLAYER_PLAYLIST_OK || fail "player playlist"
markhor-player --set-speed 1.5 | grep -q "PLAYER_SPEED speed=1.5" || fail "player speed"
markhor-player --set-volume 60 | grep -q "PLAYER_VOLUME volume=60" || fail "player volume"
markhor-player --subtitles "$HOME/clip-subs.mkv" | grep -qE "PLAYER_SUBTITLES_OK tracks=[1-9]" || fail "player subtitle tracks"
python3 - <<'PYEOF'
import json, os
st = json.load(open(os.path.expanduser("~/.local/share/markhor/player.json")))
assert len(st["playlist"]) == 2 and st["speed"] == 1.5 and st["volume"] == 60, st
print("PLAYER_STATE_OK")
PYEOF
echo "PLAYER_PROOF_OK"

# ---------- Preview ----------
markhor-preview --pages "$HOME/doc.pdf" | grep -q "PREVIEW_PAGES_OK pages=2" || fail "preview pdf pages"
markhor-preview --search "$HOME/doc.pdf" zebra | grep -q "PREVIEW_SEARCH_OK hits=\[2\]" || fail "preview pdf search"
markhor-preview --annotate-box "$HOME/doc.pdf" 40 40 220 70 | grep -q PREVIEW_ANNOTATE_OK || fail "preview annotate"
[ -f "$HOME/doc-annotated.png" ] || fail "preview annotated output missing"
markhor-preview --export-pdf "$HOME/Pictures/landscape.png" | grep -q PREVIEW_EXPORT_OK || fail "preview export pdf"
[ -f "$HOME/Documents/landscape.pdf" ] || fail "preview exported pdf missing"
echo "PREVIEW_PROOF_OK"

# ---------- Screenshot options (capture itself needs X, below) ----------
markhor-screenshot --set-delay 5 | grep -q "SCREENSHOT_DELAY_SET secs=5" || fail "screenshot set delay"
markhor-screenshot --options | grep -q "delay=5" || fail "screenshot delay persisted"
markhor-screenshot --set-delay 0 >/dev/null
markhor-screenshot --set-copy on | grep -q "SCREENSHOT_COPY_SET on=true" || fail "screenshot set copy"
markhor-screenshot --options | grep -q "copy=true" || fail "screenshot copy persisted"
markhor-screenshot --set-copy off >/dev/null
echo "SCREENSHOT_OPTIONS_OK"

# ---------- Fonts ----------
markhor-fonts --install "$HOME/TestFont.ttf" | grep -q FONTS_INSTALL_OK || fail "fonts install"
[ -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "fonts installed file missing"
markhor-fonts --list-user | grep -q "DejaVu Sans Mono" || fail "fonts user collection"
markhor-fonts --search DejaVu > /tmp/v017b-fonts-search.txt; grep -qE "FONTS_SEARCH_OK hits=[1-9]" /tmp/v017b-fonts-search.txt || fail "fonts search"
markhor-fonts --info "DejaVu Sans Mono" | grep -q "FONTS_INFO family=DejaVu Sans Mono" || fail "fonts info"
echo "FONTS_PROOF_OK"

# ---------- GUI: light + dark, menu bar, captures ----------
Xvfb $DISP -screen 0 1440x900x24 >/dev/null 2>&1 &
_XV=$!
sleep 1
export DISPLAY=$DISP

shot_app() { # $1 app $2 title $3 mode $4.. args
    _app=$1; _title=$2; _mode=$3; shift 3
    setsid "$_app" "$@" >"/tmp/v017b-$RUN_ID-$_app-$_mode.log" 2>&1 &
    sleep ${SHOT_SLEEP:-2.5}
    _wid=$(xdotool search --name "$_title" 2>/dev/null | head -1)
    [ -n "$_wid" ] || { cat "/tmp/v017b-$RUN_ID-$_app-$_mode.log"; fail "$_app window not found ($_mode)"; }
    _menu=$(xprop -id "$_wid" _MARKHOR_APP_MENU 2>/dev/null || true)
    for _m in File Edit View Help; do
        echo "$_menu" | grep -q "title[^a-z]*$_m" || fail "$_app menu bar missing $_m ($_mode)"
    done
    import -window "$_wid" "docs/screenshots/v0.0.17/${_app#markhor-}-$_mode.png" \
        || fail "$_app screenshot ($_mode)"
    echo "SHOT_OK $_app $_mode"
    pkill -x "$(printf %.15s "$_app")" 2>/dev/null || true
    sleep 0.5
}

for mode in light dark; do
    printf 'mode = "%s"\n' "$mode" > "$HOME/.config/markhor/theme.toml"
    sleep 0.3
    shot_app markhor-music "Music" $mode
    shot_app markhor-photos "Photos" $mode
    shot_app markhor-podcasts "Podcasts" $mode
    shot_app markhor-voicememos "Voice Notes" $mode
    MARKHOR_PLAYER_NO_AUTOPLAY=1 shot_app markhor-player "Player" $mode "$HOME/clip.mp4"
    pkill -x ffplay 2>/dev/null || true
    shot_app markhor-preview "doc.pdf" $mode "$HOME/doc.pdf"
    shot_app markhor-screenshot "Screenshot" $mode
    shot_app markhor-fonts "Fonts" $mode
done

# Player recents recorded by the GUI open above.
markhor-player --recents | grep -q "clip.mp4" || fail "player recents after GUI open"

# Screenshot region capture with exact dimensions.
markhor-screenshot --region-rect 100,100,300,200 | grep -q "SCREENSHOT_SAVED" || fail "screenshot region capture"
SHOT=$(ls -t "$HOME/Pictures/Screenshots/"*.png | head -1)
[ -n "$SHOT" ] || fail "screenshot region file missing"
DIMS=$(identify -format "%wx%h" "$SHOT")
[ "$DIMS" = "300x200" ] || fail "screenshot region dims $DIMS != 300x200"
echo "SCREENSHOT_REGION_OK $SHOT $DIMS"

# Fonts remove (after captures so User Fonts shows in shots).
markhor-fonts --remove "DejaVu Sans Mono" | grep -qE "FONTS_REMOVE_OK .* removed=[1-9]" || fail "fonts remove"
[ ! -f "$HOME/.local/share/fonts/TestFont.ttf" ] || fail "fonts removed file still present"
echo "FONTS_REMOVE_OK"

for app in music photos podcasts voicememos player preview screenshot fonts; do
    for mode in light dark; do
        [ -s "docs/screenshots/v0.0.17/$app-$mode.png" ] || fail "missing screenshot $app-$mode"
    done
done

echo "APPS_B_V017_PROOF_OK"
