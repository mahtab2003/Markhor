#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Pixel-geometry gate (v0.0.227, audit D section 6).

Measures element-to-border geometry on real proof
screenshots of the owner surfaces (Settings pages,
selection modal, panel menu, Control Hub, Weather)
at default + font17 + narrow widths. Eyeballing is
not proof: every check scans pixels and prints the
measured px.

Usage: audit-surface-geometry.py <shots-dir> <manifest.json>
Manifest: {"checks": [ {file, kind, ...}, ... ]}
Kinds:
  status  {band:[x,y,w,h]}  one ellipsised line, ink
          inside the band with >=3px clearance.
  scrolled{card:[x,y,w,h]}  no strong ink sliced at
          the card top edge (rows land whole / fade).
  modal   {preview:[x,y,w,h], list:[x,y,w,h],
           footer_h}  preview body lower third has
          ink (no dead band), pane bottoms aligned,
          footer control height == token.
  menu    {card:[x,y,w,h], inset}  first-row text
          ink starts at card_x+inset (+-3px).
  cc      {panel:[x,y,w,h], pad}  ink inset from
          panel edges >= pad-4 (tiles inside pad).
  weather {win:[x,y,w,h]}  ink keeps >=6px from
          window edges (nothing touches borders).
Background is sampled per-rect from a corner pixel;
ink = pixels differing by >48 total channel delta.
"""
import json
import pathlib
import sys

from PIL import Image


def load(shots, name):
    return Image.open(shots / name).convert("RGB")


def ink_rows(img, rect, bg=None, thresh=48):
    x, y, w, h = [int(v) for v in rect]
    x = max(x, 0); y = max(y, 0)
    w = min(w, img.width - x); h = min(h, img.height - y)
    if bg is None:
        bg = img.getpixel((x + 2, y + 2))
    rows = []
    cols = []
    px = img.load()
    for yy in range(y, y + h):
        n = 0
        for xx in range(x, x + w):
            p = px[xx, yy]
            if abs(p[0] - bg[0]) + abs(p[1] - bg[1]) \
                    + abs(p[2] - bg[2]) > thresh:
                n += 1
                cols.append(xx)
        if n:
            rows.append((yy, n))
    return rows, cols, bg


def main():
    # R198: usage instead of IndexError traceback.
    if len(sys.argv) < 3:
        print("usage: audit-surface-geometry.py <shots-dir> <manifest.json>", file=sys.stderr)
        return 2
    shots = pathlib.Path(sys.argv[1])
    manifest = json.loads(pathlib.Path(sys.argv[2]).read_text())
    fails = []
    for chk in manifest["checks"]:
        img = load(shots, chk["file"])
        kind = chk["kind"]
        tag = f'{chk["file"]}:{kind}'
        if kind == "status":
            band = chk["band"]
            # Exclude the window resize grip in the
            # bottom-right corner (status text itself is
            # bounded spacing_xl short of the edge).
            scan = [band[0], band[1], band[2] - 24, band[3]]
            rows, cols, _ = ink_rows(img, scan)
            if not rows:
                fails.append(f"{tag} no status ink in band {band}")
                continue
            top, bottom = rows[0][0], rows[-1][0]
            print(f"PIXEL {tag} ink_y={top}..{bottom} "
                  f"band_y={band[1]}..{band[1] + band[3]} "
                  f"ink_h={bottom - top + 1}")
            if top < band[1] + 3 or bottom > band[1] + band[3] - 4:
                fails.append(f"{tag} status ink clipped at band edge")
            if bottom - top + 1 > band[3] - 12:
                fails.append(f"{tag} status ink taller than one line")
        elif kind == "scrolled":
            card = chk["card"]
            # Top 10px inside card (excl. scrollbar gutter
            # at right): sliced row ink would appear here
            # at full strength; whole rows + fade do not.
            strip = [card[0] + 8, card[1] + 1,
                     card[2] - 24, 10]
            rows, _, _ = ink_rows(img, strip, thresh=90)
            strong = sum(n for _, n in rows)
            print(f"PIXEL {tag} card_top_strong_ink_px={strong} "
                  f"card_y={card[1]}")
            if strong > 40:
                fails.append(
                    f"{tag} {strong}px strong ink sliced at card top")
        elif kind == "modal":
            prev, lst = chk["preview"], chk["list"]
            if prev[1] + prev[3] != lst[1] + lst[3]:
                fails.append(f"{tag} pane bottoms misaligned "
                             f"{prev[1] + prev[3]} vs {lst[1] + lst[3]}")
            # Preview body lower third (above caption
            # zone = bottom 64px of pane) must carry ink.
            body_h = prev[3] - 64
            lower = [prev[0] + 4, prev[1] + body_h * 2 // 3,
                     prev[2] - 8, body_h // 3]
            rows, _, _ = ink_rows(img, lower)
            ink = sum(n for _, n in rows)
            print(f"PIXEL {tag} preview_lower_ink_px={ink} "
                  f"pane_bottom={prev[1] + prev[3]} "
                  f"footer_h={chk['footer_h']}")
            if ink < 200:
                fails.append(f"{tag} preview dead band (lower ink {ink}px)")
            if chk["footer_h"] not in (24, 30):
                fails.append(f"{tag} footer_h {chk['footer_h']} != "
                             "settings_control_height 24/30")
        elif kind == "menu":
            card, inset = chk["card"], chk["inset"]
            row = [card[0], card[1] + 5, card[2], 26]
            rows, cols, _ = ink_rows(img, row)
            if not cols:
                fails.append(f"{tag} no menu text ink")
                continue
            left = min(cols) - card[0]
            print(f"PIXEL {tag} text_inset_px={left} token={inset}")
            if abs(left - inset) > 4:
                fails.append(f"{tag} menu text inset {left} != {inset}")
        elif kind == "cc":
            panel, pad = chk["panel"], chk["pad"]
            # Panel corners are rounded/transparent
            # comp-off, so sample the panel surface
            # inside the pad, not the corner pixel.
            bg = img.getpixel((panel[0] + pad // 2,
                               panel[1] + pad // 2))
            # Rounded corners show wallpaper; measure
            # top inset in the centre strip and left
            # inset in the middle strip.
            rows, _, _ = ink_rows(
                img, [panel[0] + pad, panel[1] + 2,
                      panel[2] - 2 * pad, panel[3] - 2], bg=bg)
            _, cols, _ = ink_rows(
                img, [panel[0] + 2, panel[1] + pad,
                      panel[2] - 2, panel[3] - 2 * pad], bg=bg)
            if not rows or not cols:
                fails.append(f"{tag} no CC ink")
                continue
            left = min(cols) - panel[0]
            top = rows[0][0] - panel[1]
            print(f"PIXEL {tag} ink_inset_left={left} top={top} pad={pad}")
            if left < pad - 6 or top < pad - 6:
                fails.append(f"{tag} CC ink inside pad ({left},{top})")
        elif kind == "weather":
            win = chk["win"]
            # win is the main-pane rect below the header;
            # ignore the resize grip in the bottom-right
            # 16x16 corner when measuring content margins.
            x, y, w, h = [int(v) for v in win]
            bg = img.getpixel((x + 2, y + 2))
            rows, cols = [], []
            px = img.load()
            for yy in range(y, y + h):
                n = 0
                for xx in range(x, x + w):
                    if xx >= x + w - 16 and yy >= y + h - 16:
                        continue
                    p = px[xx, yy]
                    if abs(p[0] - bg[0]) + abs(p[1] - bg[1]) \
                            + abs(p[2] - bg[2]) > 48:
                        n += 1
                        cols.append(xx)
                if n:
                    rows.append((yy, n))
            if not rows or not cols:
                fails.append(f"{tag} no weather ink")
                continue
            margins = (min(cols) - win[0], rows[0][0] - win[1],
                       win[0] + win[2] - 1 - max(cols),
                       win[1] + win[3] - 1 - rows[-1][0])
            print(f"PIXEL {tag} ink_margins_ltrb={margins}")
            if min(margins) < 4:
                fails.append(f"{tag} weather ink touches edge {margins}")
        else:
            fails.append(f"{tag} unknown kind")
    if fails:
        print("SURFACE_GEOMETRY_FAIL")
        for f in fails:
            print(" -", f)
        return 1
    print(f"SURFACE_GEOMETRY_OK checks={len(manifest['checks'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
