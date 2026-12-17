#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate Markhor's original logo wallpapers (2560x1440 PNG).

Owner order 2026-12-17: "add a few different style wallpapers with
our logo in it".  Six styles, all our own vector art drawn here as
SVG and rendered with rsvg-convert -- no stock photos, no third-party
assets, no raster art.  The logo is the real shipped artwork: the
single even-odd path is read out of assets/logo/markhor-circle.svg
at run time (leaping markhor as a genuinely transparent cutout in a
circle), so the animal always shows the wallpaper itself through it
and the mark can never drift from the approved logo.  Only the
circle's fill colour changes per style.

  markhor-onyx.png        dark minimal, off-white mark, soft halo
  markhor-porcelain.png   light minimal, black mark, gold rule
  markhor-highlands.png   dusk ridges, the mark as a cream moon
  markhor-aurora.png      deep mesh gradient, gradient shows
                          through the animal
  markhor-topography.png  contour lines on brand teal, gold mark
  markhor-crimson.png     deep crimson, cropped watermark + mark

No text on any of them.  Marks sit a touch above centre so the Dock
does not crowd them, and every field is kept quiet enough for desktop
icons and widgets to read over it.

Usage:  tools/make_logo_wallpapers.py [--contact-sheet PATH]
Needs rsvg-convert (librsvg2-bin, already a Markhor dependency).
Pillow is used only if present, to re-save the PNGs optimised and to
build the optional contact sheet.
"""

import math
import os
import random
import re
import subprocess
import sys
import tempfile

W, H = 2560, 1440
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "wallpapers")
LOGO_SVG = os.path.join(ROOT, "assets", "logo", "markhor-circle.svg")

# Brand colours (assets/logo README): slate, gold, teal.
GOLD = "#ecc670"
TEAL = "#005855"


def logo_path_d():
    with open(LOGO_SVG, encoding="utf-8") as f:
        svg = f.read()
    m = re.search(r'<path[^>]*\bd="([^"]+)"', svg)
    if not m:
        sys.exit("no path found in " + LOGO_SVG)
    return m.group(1)


D = logo_path_d()


def logo(cx, cy, diameter, fill, opacity=1.0):
    """The shipped circle mark, centred on (cx, cy).

    The source viewBox is 1024 with the circle spanning 16..1008,
    so scale by diameter/992 and offset so the circle (not the
    viewBox) lands exactly on the requested centre and size.
    """
    s = diameter / 992.0
    x = cx - 512 * s
    y = cy - 512 * s
    op = "" if opacity == 1.0 else f' opacity="{opacity}"'
    return (f'<g transform="translate({x:.2f} {y:.2f}) scale({s:.5f})"{op}>'
            f'<path fill="{fill}" fill-rule="evenodd" d="{D}"/></g>')


def svg_doc(defs, body):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" '
            f'height="{H}" viewBox="0 0 {W} {H}">'
            f'<defs>{defs}</defs>{body}</svg>')


def radial(gid, cx, cy, r, stops):
    s = "".join(
        f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>'
        for o, c, a in stops)
    return (f'<radialGradient id="{gid}" gradientUnits="userSpaceOnUse" '
            f'cx="{cx}" cy="{cy}" r="{r}">{s}</radialGradient>')


def linear(gid, x1, y1, x2, y2, stops):
    s = "".join(
        f'<stop offset="{o}" stop-color="{c}" stop-opacity="{a}"/>'
        for o, c, a in stops)
    return (f'<linearGradient id="{gid}" gradientUnits="userSpaceOnUse" '
            f'x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">{s}</linearGradient>')


def full(fill):
    return f'<rect width="{W}" height="{H}" fill="{fill}"/>'


# ---------------------------------------------------------------- styles

def onyx():
    # Near-black slate, one quiet pool of light behind the mark.
    defs = (
        linear("bg", 0, 0, 0, H,
               [(0, "#141a24", 1), (0.55, "#0e1219", 1), (1, "#090c11", 1)])
        + radial("halo", W / 2, 690, 980,
                 [(0, "#2b3648", 0.85), (0.45, "#1a2230", 0.45),
                  (1, "#1a2230", 0)])
        + radial("vig", W / 2, H / 2, 1750,
                 [(0.55, "#000000", 0), (1, "#000000", 0.42)]))
    body = (full("url(#bg)") + full("url(#halo)")
            + logo(W / 2, 690, 450, "#f2f0ea")
            + full("url(#vig)"))
    return svg_doc(defs, body)


def porcelain():
    # Warm paper white, black mark, one short gold rule under it.
    defs = (
        linear("bg", 0, 0, W * 0.35, H,
               [(0, "#f7f4ee", 1), (0.6, "#f0ebe1", 1), (1, "#e6ded0", 1)])
        + radial("pool", W / 2, 660, 1050,
                 [(0, "#ffffff", 0.75), (0.5, "#ffffff", 0.25),
                  (1, "#ffffff", 0)]))
    rule_w, rule_y = 92, 660 + 225 + 64
    body = (full("url(#bg)") + full("url(#pool)")
            + logo(W / 2, 660, 450, "#141414")
            + f'<rect x="{W/2 - rule_w/2}" y="{rule_y}" width="{rule_w}" '
              f'height="6" rx="3" fill="#c9a24b"/>')
    return svg_doc(defs, body)


def _ridge(seed, base_y, peak_amp):
    """One original ridgeline: sharp peaks alternating with saddles,
    each slope broken by two small offsets so silhouettes read as
    rock rather than as mesas or a sine wave."""
    rng = random.Random(seed)
    pts, x, peak = [], -160.0, rng.random() < 0.5
    while x <= W + 160:
        if peak:
            pts.append((x, base_y - peak_amp * rng.uniform(0.38, 1.0)))
            x += rng.uniform(90, 210)
        else:
            pts.append((x, base_y - rng.uniform(0, 55)))
            x += rng.uniform(80, 190)
        peak = not peak
    jag = []
    for (x1, y1), (x2, y2) in zip(pts, pts[1:]):
        jag.append((x1, y1))
        for t in (0.34, 0.67):
            jag.append((x1 + (x2 - x1) * t + rng.uniform(-9, 9),
                        y1 + (y2 - y1) * t + rng.uniform(-13, 13)))
    jag.append(pts[-1])
    d = "M " + " L ".join(f"{x:.0f} {y:.0f}" for x, y in jag)
    return f'{d} L {W + 200} {H} L -200 {H} Z'

def highlands():
    # Markhor country at dusk.  The mark is the moon: a cream disc
    # with the indigo sky showing through the animal.
    rng = random.Random(1712)
    stars = []
    for _ in range(190):
        x, y = rng.uniform(0, W), rng.uniform(0, 760) ** 1.12 / 760 ** 0.12
        if math.hypot(x - 1846, y - 372) < 250:
            continue  # keep the moon's sky clean
        r = rng.choice([1.3, 1.3, 1.8, 1.8, 2.4, 3.0])
        a = rng.uniform(0.25, 0.9) * max(0.15, 1 - y / 820)
        stars.append(f'<circle cx="{x:.0f}" cy="{y:.0f}" r="{r}" '
                     f'fill="#e8ecff" opacity="{a:.2f}"/>')
    defs = (
        linear("sky", 0, 0, 0, H,
               [(0, "#0a1029", 1), (0.32, "#1b2450", 1),
                (0.52, "#3a3568", 1), (0.63, "#7c4a64", 1),
                (0.70, "#b8624f", 1), (0.755, "#e59a58", 1),
                (0.80, "#e59a58", 1), (1, "#7c4a64", 1)])
        + radial("moonglow", 1846, 372, 470,
                 [(0, "#f6e3bb", 0.42), (0.42, "#f6e3bb", 0.14),
                  (1, "#f6e3bb", 0)]))
    layers = [  # seed, saddle y, peak height, colour (far -> near)
        (11, 1090, 200, "#685476"),
        (23, 1150, 225, "#443862"),
        (37, 1220, 245, "#2a2250"),
        (51, 1300, 255, "#181336"),
        (67, 1395, 215, "#0b091d"),
    ]
    body = full("url(#sky)") + "".join(stars) + full("url(#moonglow)")
    # Sky disc under the mark, so the glow lights the moon's rim
    # without smudging a pale patch through the transparent animal.
    body += ('<circle cx="1846" cy="372" r="186" fill="url(#sky)"/>'
             + logo(1846, 372, 372, "#f4e6c4"))
    for seed, base, peak, colour in layers:
        body += f'<path d="{_ridge(seed, base, peak)}" fill="{colour}"/>'
    return svg_doc(defs, body)


def aurora():
    # Deep mesh gradient in the family of the shipped Auroras, kept
    # darker and quieter in the middle so the mark and any widgets
    # sit on it calmly; the gradient itself is the animal.
    blobs = [  # cx, cy, r, colour, strength
        (180, 60, 1250, "#1450b4", 0.92),
        (2050, 30, 1200, "#4b2a9e", 0.88),
        (2480, 980, 1050, "#8e2564", 0.72),
        (420, 1460, 1150, "#006e74", 0.85),
        (1380, 700, 900, "#2456b8", 0.78),
        (2330, 1420, 760, "#2a1c5e", 0.70),
    ]
    defs = linear("bg", 0, 0, 0, H, [(0, "#0a0f2b", 1), (1, "#141233", 1)])
    body = full("url(#bg)")
    for i, (cx, cy, r, c, a) in enumerate(blobs):
        defs += radial(f"b{i}", cx, cy, r,
                       [(0, c, a), (0.55, c, a * 0.45), (1, c, 0)])
        body += full(f"url(#b{i})")
    defs += radial("calm", W / 2, 690, 760,
                   [(0, "#0a0e24", 0.14), (1, "#0a0e24", 0)])
    body += full("url(#calm)") + logo(W / 2, 690, 430, "#ffffff", 0.96)
    return svg_doc(defs, body)


def topography():
    # Contour lines on deep brand teal, rings drifting as they grow
    # the way a real hillside does; gold mark on the summit.
    cx, cy = W / 2, 690
    defs = (
        radial("bg", cx, cy, 1850,
               [(0, "#0a4a46", 1), (0.55, "#063633", 1), (1, "#03211f", 1)])
        + radial("fade", cx, cy, 1500,
                 [(0, "#000000", 0), (0.75, "#000000", 0),
                  (1, "#021614", 0.55)]))
    lines = []
    r = 300.0
    while r < 2050:
        pts = []
        for i in range(181):
            t = i / 180 * 2 * math.pi
            wob = (0.055 * math.sin(3 * t + r * 0.0042)
                   + 0.038 * math.sin(5 * t - r * 0.0027 + 1.7)
                   + 0.018 * math.sin(9 * t + r * 0.0061))
            rr = r * (1 + wob)
            # Slight east-west stretch: a ridge, not a target.
            pts.append((cx + rr * 1.18 * math.cos(t), cy + rr * math.sin(t)))
        d = "M " + " L ".join(f"{x:.0f} {y:.0f}" for x, y in pts) + " Z"
        major = round((r - 300) / 58) % 5 == 0
        lines.append(
            f'<path d="{d}" fill="none" stroke="#8fd8c8" '
            f'stroke-width="{2.6 if major else 1.6}" '
            f'opacity="{0.34 if major else 0.19}"/>')
        r += 58
    body = (full("url(#bg)") + "".join(lines) + full("url(#fade)")
            + logo(cx, cy, 450, GOLD))
    return svg_doc(defs, body)


def crimson():
    # Deep crimson field, a huge cropped watermark of the mark
    # bleeding off the right edge, and the real mark in cream on
    # the quiet left third.
    defs = (
        radial("bg", 760, 640, 2100,
               [(0, "#6d1424", 1), (0.45, "#4a0d1a", 1),
                (0.8, "#2c0710", 1), (1, "#1d040a", 1)])
        + radial("vig", W / 2, H / 2, 1800,
                 [(0.6, "#000000", 0), (1, "#000000", 0.38)]))
    body = (full("url(#bg)")
            + logo(2180, 730, 1560, "#ffffff", 0.075)
            + logo(760, 690, 430, "#f3e2c8")
            + full("url(#vig)"))
    return svg_doc(defs, body)


STYLES = {
    "markhor-onyx.png": onyx,
    "markhor-porcelain.png": porcelain,
    "markhor-highlands.png": highlands,
    "markhor-aurora.png": aurora,
    "markhor-topography.png": topography,
    "markhor-crimson.png": crimson,
}


def main():
    os.makedirs(OUT, exist_ok=True)
    made = []
    with tempfile.TemporaryDirectory() as tmp:
        for name, fn in STYLES.items():
            src = os.path.join(tmp, name[:-4] + ".svg")
            with open(src, "w", encoding="utf-8") as f:
                f.write(fn())
            dst = os.path.join(OUT, name)
            subprocess.run(["rsvg-convert", "-w", str(W), "-h", str(H),
                            "-o", dst, src], check=True)
            try:  # same pixels, smaller .deb
                from PIL import Image
                im = Image.open(dst).convert("RGB")
                im.save(dst, optimize=True)
            except ImportError:
                pass
            made.append(dst)
            print(f"{name}  {os.path.getsize(dst) / 1024:.0f} KiB")
    if "--contact-sheet" in sys.argv:
        sheet(made, sys.argv[sys.argv.index("--contact-sheet") + 1])


def sheet(paths, dst):
    from PIL import Image, ImageDraw, ImageFont
    tw, th, pad, label = 760, 428, 28, 46
    cols, rows = 2, (len(paths) + 1) // 2
    im = Image.new("RGB", (cols * tw + (cols + 1) * pad,
                           rows * (th + label) + (rows + 1) * pad),
                   (24, 24, 28))
    d = ImageDraw.Draw(im)
    try:
        font = ImageFont.truetype(
            "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf", 26)
    except OSError:
        font = ImageFont.load_default()
    for i, p in enumerate(paths):
        x = pad + (i % cols) * (tw + pad)
        y = pad + (i // cols) * (th + label + pad)
        im.paste(Image.open(p).resize((tw, th), Image.LANCZOS), (x, y))
        name = os.path.basename(p)[:-4].replace("-", " ").title()
        d.text((x + 2, y + th + 9), name, font=font, fill=(235, 235, 238))
    os.makedirs(os.path.dirname(os.path.abspath(dst)), exist_ok=True)
    im.save(dst, optimize=True)
    print("contact sheet:", dst)


if __name__ == "__main__":
    main()
