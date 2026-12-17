#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Text-scale coverage audit (v0.0.14, item P2): every UI text size
# in the shell must be expressed through the theme text tokens
# (m.font_size and its derived roles panel_font_size /
# menu_font_size / small_font_size, or arithmetic on them), so the
# Settings Text size control reaches EVERY surface. A numeric
# literal in a font-size argument position fails this audit unless
# it is allowlisted below with its reason.
#
# Allowlist (file -> reason):
#   markhor-files     — symbol glyphs (⏏ ‹ ★) drawn inside fixed-size
#                  chips/rows; they are icons, not text, and their
#                  boxes do not scale with the text token.
#   markhor-screenshot — the annotator's pen-text size is DOCUMENT
#                  content (text burned into the user's image),
#                  not UI chrome.
#   markhor-stickies  — the × close glyph sits in a fixed 18px box.
set -e
cd "$(dirname "$0")/.."
FAIL=0
HITS=$(grep -rnE '(font_family|family|fam), [0-9]+\.[0-9]+,' crates/*/src/*.rs || true)
if [ -n "$HITS" ]; then
    echo "$HITS" | while IFS= read -r line; do
        file=$(echo "$line" | cut -d: -f1)
        case "$file" in
            crates/markhor-files/src/main.rs|crates/markhor-screenshot/src/main.rs|crates/markhor-stickies/src/main.rs)
                echo "TEXT_SCALE_ALLOWLISTED: $line"
                ;;
            *)
                echo "TEXT_SCALE_FAIL: literal font size outside the token scale: $line"
                ;;
        esac
    done > /tmp/markhor-text-scale-audit.txt
    cat /tmp/markhor-text-scale-audit.txt
    if grep -q "TEXT_SCALE_FAIL" /tmp/markhor-text-scale-audit.txt; then
        FAIL=1
    fi
fi
if [ "$FAIL" = 1 ]; then
    exit 1
fi
echo "TEXT_SCALE_OK"
