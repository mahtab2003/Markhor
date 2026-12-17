#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate Markhor's original Aurora mesh wallpapers.

Only the Python standard library is used.  A low-resolution colour field
is evaluated from several radial gradients and then bilinearly upsampled;
that produces a smooth mesh without bundling any third-party artwork.
"""

import math
import os
import struct
import zlib

WIDTH = 1920
HEIGHT = 1080
FIELD_W = 480
FIELD_H = 270

PALETTES = {
    "aurora-light.png": {
        "top": (172, 211, 246),
        "bottom": (250, 214, 226),
        "blobs": [
            (0.12, 0.10, 0.46, (88, 178, 255), 0.72),
            (0.78, 0.08, 0.52, (154, 116, 255), 0.62),
            (0.92, 0.72, 0.48, (255, 118, 168), 0.58),
            (0.28, 0.88, 0.55, (74, 222, 190), 0.52),
            (0.58, 0.52, 0.36, (255, 205, 112), 0.34),
        ],
    },
    "aurora-dark.png": {
        "top": (5, 10, 28),
        "bottom": (20, 18, 48),
        "blobs": [
            (0.10, 0.08, 0.50, (20, 92, 190), 0.82),
            (0.74, 0.10, 0.52, (88, 54, 190), 0.78),
            (0.94, 0.70, 0.46, (178, 42, 118), 0.62),
            (0.24, 0.92, 0.54, (0, 142, 150), 0.66),
            (0.56, 0.48, 0.34, (42, 92, 210), 0.46),
        ],
    },
}


def clamp(v):
    return max(0, min(255, int(round(v))))


def field(palette):
    rows = []
    top = palette["top"]
    bottom = palette["bottom"]
    blobs = palette["blobs"]
    for y in range(FIELD_H):
        v = y / (FIELD_H - 1)
        row = []
        for x in range(FIELD_W):
            u = x / (FIELD_W - 1)
            rgb = [top[c] * (1.0 - v) + bottom[c] * v for c in range(3)]
            for bx, by, radius, colour, strength in blobs:
                dx = (u - bx) * 1.25
                dy = v - by
                weight = math.exp(-(dx * dx + dy * dy) / (2.0 * radius * radius)) * strength
                for c in range(3):
                    rgb[c] = rgb[c] * (1.0 - weight) + colour[c] * weight
            row.append(tuple(rgb))
        rows.append(row)
    return rows


def png_bytes(palette):
    small = field(palette)
    raw = bytearray()
    for y in range(HEIGHT):
        raw.append(0)
        fy = y * (FIELD_H - 1) / (HEIGHT - 1)
        y0 = int(fy)
        y1 = min(FIELD_H - 1, y0 + 1)
        ty = fy - y0
        for x in range(WIDTH):
            fx = x * (FIELD_W - 1) / (WIDTH - 1)
            x0 = int(fx)
            x1 = min(FIELD_W - 1, x0 + 1)
            tx = fx - x0
            # Deterministic one-bit dither breaks up gradient banding.
            dither = ((x * 37 + y * 91) % 3) - 1
            for c in range(3):
                lo = small[y0][x0][c] * (1.0 - tx) + small[y0][x1][c] * tx
                hi = small[y1][x0][c] * (1.0 - tx) + small[y1][x1][c] * tx
                raw.append(clamp(lo * (1.0 - ty) + hi * ty + dither))

    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=6))
        + chunk(b"IEND", b"")
    )


def main():
    out_dir = os.path.join(os.path.dirname(__file__), "..", "assets", "wallpapers")
    os.makedirs(out_dir, exist_ok=True)
    for filename, palette in PALETTES.items():
        path = os.path.join(out_dir, filename)
        with open(path, "wb") as fh:
            fh.write(png_bytes(palette))
        print(f"{path}: {os.path.getsize(path)} bytes")


if __name__ == "__main__":
    main()
