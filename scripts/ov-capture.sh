#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# ov-capture.sh OUT.png [W H] — capture the compositor overlay
# as a PNG via GetImage (target/debug/examples/ovdump).
#
# NEVER capture the overlay with `xwd | convert`: xwd mis-parses
# the 24bpp overlay XWD (header bpp=24 vs bpl=5120) and paints
# the wallpaper and frame titlebars pure black while panel/Dock/
# client survive — a healthy desktop then fails pixel proofs
# (comp-repaint, v0.0.55 audit; daily-driver hit the same defect
# earlier). GetImage is the true overlay content.
# Assumes the example binary is built (modern proofs run
# `cargo build --examples`; the phase proofs already assume
# prebuilt target/debug binaries). DISPLAY must be set.
set -e
OUT=$1; W=${2:-1280}; H=${3:-800}
cd "$(dirname "$0")/.."
OV=$(xprop -root _MARKHOR_COMPOSITOR_OVERLAY | grep -o "0x[0-9a-f]*" | head -1)
[ -n "$OV" ] || { echo "OV_CAPTURE_FAIL: no compositor overlay"; exit 1; }
RAW=$(mktemp "${TMPDIR:-/tmp}/ov-capture.XXXXXX.rgb")
trap 'rm -f "$RAW"' EXIT
OV_ID="$OV" OV_W=$W OV_H=$H OV_OUT="$RAW" \
    target/debug/examples/ovdump >/dev/null
python3 -c "
from PIL import Image
import sys
d = open('$RAW','rb').read()
assert len(d) == $W*$H*4, len(d)
Image.frombytes('RGB', ($W,$H), d, 'raw', 'BGRX').save('$OUT')
"
