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

Usage: audit-broken-spaces.py <dir> [exclusions.json]
exclusions.json: {"file.png": [[x, y, w, h], ...], ...}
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


def main():
    d = sys.argv[1]
    exclusions = {}
    if len(sys.argv) > 2:
        with open(sys.argv[2]) as f:
            exclusions = json.load(f)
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
