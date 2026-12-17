#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the bundled icon/cursor assets from the WhiteSur sources.
#
# Inputs (clones, not committed):
#   WS_ICONS   WhiteSur-icon-theme checkout   (default /tmp/ws-icons)
#   WS_CURSORS WhiteSur-cursors checkout      (default /tmp/ws-cursors)
# Output: assets/icons/WhiteSur/*.png (96px renders) and
#         assets/cursors/WhiteSur/{index.theme,cursors/*}
# Licences and source commits: see THIRD_PARTY.md.
set -e
cd "$(dirname "$0")/.."
WS_ICONS=${WS_ICONS:-/tmp/ws-icons}
WS_CURSORS=${WS_CURSORS:-/tmp/ws-cursors}
OUT=assets/icons/WhiteSur
mkdir -p "$OUT" assets/cursors/WhiteSur

render() { # render <svg> <out-name>
    rsvg-convert -w 96 -h 96 "$1" -o "$OUT/$2.png"
    echo "icon $2 <- $1"
}

A=$WS_ICONS/src/apps/scalable
P=$WS_ICONS/src/places/scalable
render "$A/firefox.svg" firefox
render "$A/terminal.svg" terminal
render "$A/terminal.svg" utilities-terminal
render "$A/terminal.svg" xfce4-terminal
render "$A/file-manager.svg" system-file-manager
render "$A/file-manager.svg" markhor-files
render "$A/preferences-system.svg" preferences-system
render "$A/preferences-system.svg" markhor-settings
render "$A/preferences-system.svg" gnome-control-center
render "$A/accessories-text-editor.svg" accessories-text-editor
render "$A/accessories-text-editor.svg" text-editor
render "$A/accessories-text-editor.svg" org.xfce.mousepad
render "$A/accessories-text-editor.svg" featherpad
render "$A/eog.svg" eog
render "$A/eog.svg" image-viewer
render "$A/eog.svg" org.xfce.ristretto
render "$P/folder.svg" folder
render "$P/user-trash.svg" user-trash
render "$P/user-trash.svg" trash
render "$P/user-trash-full.svg" user-trash-full
render "$P/user-home.svg" user-home
render "$P/folder-documents.svg" folder-documents
render "$P/folder-download.svg" folder-download
render "$P/folder-music.svg" folder-music
render "$P/folder-images.svg" folder-pictures
render "$A/text-editor.svg" text
render "$A/eog.svg" image

# Markhor-original icons (drawn for this project, GPL-3.0): a
# Markpad-style grid and a generic document, in WhiteSur style.
cat > /tmp/markhor-launchpad.svg <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#f2f2f4"/>
      <stop offset="1" stop-color="#c9c9ce"/>
    </linearGradient>
  </defs>
  <rect x="4" y="4" width="88" height="88" rx="20" fill="url(#g)"/>
  <g fill="#5a5a60">
    <rect x="18" y="18" width="16" height="16" rx="4"/>
    <rect x="40" y="18" width="16" height="16" rx="4"/>
    <rect x="62" y="18" width="16" height="16" rx="4"/>
    <rect x="18" y="40" width="16" height="16" rx="4"/>
    <rect x="40" y="40" width="16" height="16" rx="4"/>
    <rect x="62" y="40" width="16" height="16" rx="4"/>
    <rect x="18" y="62" width="16" height="16" rx="4"/>
    <rect x="40" y="62" width="16" height="16" rx="4"/>
    <rect x="62" y="62" width="16" height="16" rx="4"/>
  </g>
</svg>
SVG
rsvg-convert -w 96 -h 96 /tmp/markhor-launchpad.svg -o "$OUT/launchpad.png"
echo "icon launchpad <- Markhor original"
cat > /tmp/markhor-document.svg <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffffff"/>
      <stop offset="1" stop-color="#dcdce0"/>
    </linearGradient>
  </defs>
  <path d="M26 6 h30 l16 16 v68 a6 6 0 0 1 -6 6 h-40 a6 6 0 0 1 -6 -6 v-78 a6 6 0 0 1 6 -6 z" fill="url(#g)" stroke="#b9b9be"/>
  <path d="M56 6 l16 16 h-10 a6 6 0 0 1 -6 -6 z" fill="#c9c9ce"/>
  <g stroke="#9a9aa0" stroke-width="4" stroke-linecap="round">
    <line x1="32" y1="44" x2="64" y2="44"/>
    <line x1="32" y1="58" x2="64" y2="58"/>
    <line x1="32" y1="72" x2="54" y2="72"/>
  </g>
</svg>
SVG
rsvg-convert -w 96 -h 96 /tmp/markhor-document.svg -o "$OUT/file.png"
echo "icon file <- Markhor original"

# Cursors: install the WhiteSur-cursors dist as a theme directory.
rm -rf assets/cursors/WhiteSur/cursors
cp -r "$WS_CURSORS/dist/cursors" assets/cursors/WhiteSur/cursors
cp "$WS_CURSORS/dist/index.theme" assets/cursors/WhiteSur/index.theme
echo "cursors copied: $(ls assets/cursors/WhiteSur/cursors | wc -l) files"
ls "$OUT" | wc -l
