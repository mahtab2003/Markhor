#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Broken-spaces audit (v0.0.7, owner addendum 2): no screenshot in
the release set may contain a large contiguous pure-black (0,0,0) or
pure-white (255,255,255) region that is not a known content window —
such a region means an unpainted surface, a missing background or a
fallback hole. Designed empty states are painted surfaces (never
pure), so they pass; real content windows with legitimately pure
areas (terminal interiors, text editors) are excluded by bounds
recorded at capture time.

Usage: audit-broken-spaces.py <dir> [exclusions.json] [expectations.json]
exclusions.json: {"file.png": [[x, y, w, h], ...], ...}
expectations.json (2026-12-20 S17-014): {"file.png":
[{"rect":[x,y,w,h],"label":"banner","min_colors":24}, ...]}
— a region that MUST contain painted content. The
invisible comp-off notification banner passed every
pure-black/white check because nothing asserted the
banner rect held a card; harnesses now record the rect
they opened and this gate proves ink is there.
Also caught: large flat mid-grey slabs (the portal sheet
scrim host, S12-007). Files named *high-contrast* skip
the pure checks only (HC is designed pure black/white).
Exit 1 (and list suspects) when any suspect region exceeds the
threshold (default 1.5% of the image, at 4x downscale).
"""
import json
import os
import sys
from collections import deque

from PIL import Image

THRESHOLD = 0.015  # fraction of image area
SCALE = 4


def suspect_regions(img, pure):
    """Connected regions of `pure` pixels in the downscaled image.
    Returns a list of pixel counts (downscaled units)."""
    small = img.resize((img.width // SCALE, img.height // SCALE), Image.BILINEAR)
    px = small.load()
    w, h = small.size
    seen = [[False] * w for _ in range(h)]
    regions = []
    for y in range(h):
        for x in range(w):
            if seen[y][x] or px[x, y] != pure:
                continue
            # Flood fill this region.
            count = 0
            q = deque([(x, y)])
            seen[y][x] = True
            while q:
                cx, cy = q.popleft()
                count += 1
                for nx, ny in ((cx + 1, cy), (cx - 1, cy), (cx, cy + 1), (cx, cy - 1)):
                    if 0 <= nx < w and 0 <= ny < h and not seen[ny][nx] and px[nx, ny] == pure:
                        seen[ny][nx] = True
                        q.append((nx, ny))
            regions.append(count)
    return regions


def grey_slab_fraction(img):
    """Largest connected flat mid-grey region (scrim slabs).
    Designed light surfaces are ~245, dark ~30-44; a scrim
    over light lands 70-200 and desaturated."""
    small = img.resize((img.width // SCALE, img.height // SCALE), Image.BILINEAR)
    px = small.load(); w, h = small.size
    def grey(c):
        return 70 <= c[0] <= 200 and max(c) - min(c) <= 12
    seen = [[False] * w for _ in range(h)]; best = 0
    for y in range(h):
        for x in range(w):
            if seen[y][x] or not grey(px[x, y]):
                continue
            base = px[x, y]; count = 0; q = deque([(x, y)]); seen[y][x] = True
            while q:
                cx, cy = q.popleft(); count += 1
                for nx, ny in ((cx+1,cy),(cx-1,cy),(cx,cy+1),(cx,cy-1)):
                    if 0 <= nx < w and 0 <= ny < h and not seen[ny][nx] \
                            and grey(px[nx, ny]) \
                            and max(abs(px[nx, ny][i] - base[i]) for i in range(3)) <= 10:
                        seen[ny][nx] = True; q.append((nx, ny))
            best = max(best, count)
    return best / max(1, w * h)


def main():
    # R198: usage instead of IndexError traceback.
    if len(sys.argv) < 2:
        print("usage: audit-broken-spaces.py <shots-dir>", file=sys.stderr)
        return 2
    d = sys.argv[1]
    exclusions = {}
    if len(sys.argv) > 2 and sys.argv[2] != "-":
        with open(sys.argv[2]) as f:
            exclusions = json.load(f)
    expectations = {}
    if len(sys.argv) > 3:
        with open(sys.argv[3]) as f:
            expectations = json.load(f)
    fail = False
    files = sorted(f for f in os.listdir(d) if f.endswith(".png"))
    if not files:
        print("BROKEN_SPACES_FAIL: no screenshots in", d)
        return 1
    for name in files:
        path = os.path.join(d, name)
        img = Image.open(path).convert("RGB")
        # Mask excluded rectangles by painting them mid-grey.
        if exclusions.get(name):
            from PIL import ImageDraw

            draw = ImageDraw.Draw(img)
            for (x, y, w, h) in exclusions[name]:
                draw.rectangle([x, y, x + w, y + h], fill=(128, 128, 128))
        total = (img.width // SCALE) * (img.height // SCALE)
        slab = grey_slab_fraction(img)
        if slab > 0.08:
            print(f"BROKEN_SPACES_FAIL: {name}: flat grey slab "
                  f"{slab * 100:.1f}% of image (threshold 8%)")
            fail = True
        for exp in expectations.get(name, []):
            x, y, w, h = exp["rect"]
            region = img.crop((x, y, x + w, y + h))
            colors = len(set(region.getdata()))
            need = exp.get("min_colors", 24)
            if colors < need:
                print(f"BROKEN_SPACES_FAIL: {name}: expected "
                      f"{exp.get('label','content')} at {exp['rect']} "
                      f"has {colors} colours (< {need}) — invisible surface")
                fail = True
            else:
                print(f"BROKEN_SPACES_EXPECTED_OK: {name} "
                      f"{exp.get('label','content')} colors={colors}")
            # Strongest form: the rect must DIFFER from a
            # baseline shot taken before the surface opened
            # (a card over a widget card defeats colour
            # counts alone — measured on the audit banner).
            if exp.get("diff_from"):
                base = Image.open(os.path.join(d, exp["diff_from"])).convert("RGB")
                breg = base.crop((x, y, x + w, y + h))
                a, bb = list(region.getdata()), list(breg.getdata())
                diff = sum(1 for u, v in zip(a, bb)
                           if max(abs(u[i]-v[i]) for i in range(3)) > 16)
                frac = diff / max(1, len(a))
                need_d = exp.get("min_diff", 0.25)
                if frac < need_d:
                    print(f"BROKEN_SPACES_FAIL: {name}: expected "
                          f"{exp.get('label','content')} changed only "
                          f"{frac*100:.1f}% of {exp['rect']} vs "
                          f"{exp['diff_from']} (< {need_d*100:.0f}%)")
                    fail = True
                else:
                    print(f"BROKEN_SPACES_DIFF_OK: {name} "
                          f"{exp.get('label','content')} diff={frac:.3f}")
        if "high-contrast" in name:
            print(f"BROKEN_SPACES_CHECKED: {name} (HC pure exempt)")
            continue
        for pure, label in (((0, 0, 0), "black"), ((255, 255, 255), "white")):
            for count in suspect_regions(img, pure):
                frac = count / total
                if frac > THRESHOLD:
                    print(f"BROKEN_SPACES_FAIL: {name}: pure-{label} region "
                          f"{frac * 100:.1f}% of image (threshold {THRESHOLD * 100:.1f}%)")
                    fail = True
        print(f"BROKEN_SPACES_CHECKED: {name}")
    if fail:
        return 1
    print(f"BROKEN_SPACES_OK files={len(files)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
