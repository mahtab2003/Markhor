#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""white-flash-capture.py — v0.0.151 dropout detector harness.

Drives a scripted window drag + resize + Control Hub open
with a persistent XTest pointer (60 steps/s, no subprocess per
step) while a capture thread samples the compositor overlay
(comp-on) or root window (comp-off) with XGetImage as fast as
the server answers. Each frame is reduced to:
  light_frac  fraction of sampled pixels with all channels > 240
              (the light window surface / panel / widgets)
  white_frac  fraction of pure-white (255,255,255) pixels
              (unpainted expose areas; the designed light
              surface is #fcfcfd, never pure white)
  mean        mean channel value

A DROPOUT is a frame whose light_frac collapses below 60% of
the median of its neighbours (the bg-first compositor paint
erased the window: shadow-only / bare-wallpaper intermediate)
or whose white_frac spikes more than 2 percentage points above
the neighbour median (comp-off unpainted expose). Motion
segments only; settled baselines are reported for reference.

Usage: white-flash-capture.py <comp-on|comp-off> <overlay-id-hex|root>
Prints one WF_RESULT line; exit 0 iff dropouts == 0.
"""
import ctypes
import os
import statistics
import sys
import threading
import time

import numpy as np

MODE = sys.argv[1]
TARGET = sys.argv[2]
W, H = 1280, 800

x11 = ctypes.CDLL("libX11.so.6")
xtst = ctypes.CDLL("libXtst.so.6")


class XImage(ctypes.Structure):
    _fields_ = [
        ("width", ctypes.c_int), ("height", ctypes.c_int),
        ("xoffset", ctypes.c_int), ("format", ctypes.c_int),
        ("data", ctypes.POINTER(ctypes.c_char)),
        ("byte_order", ctypes.c_int), ("bitmap_unit", ctypes.c_int),
        ("bitmap_bit_order", ctypes.c_int), ("bitmap_pad", ctypes.c_int),
        ("depth", ctypes.c_int), ("bytes_per_line", ctypes.c_int),
        ("bits_per_pixel", ctypes.c_int),
        ("red_mask", ctypes.c_ulong), ("green_mask", ctypes.c_ulong),
        ("blue_mask", ctypes.c_ulong),
        ("obdata", ctypes.c_void_p),
        ("f", ctypes.c_char * 96),
    ]


x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XGetImage.restype = ctypes.POINTER(XImage)
x11.XDestroyImage.argtypes = [ctypes.POINTER(XImage)]

disp = x11.XOpenDisplay(None)
assert disp, "cannot open display"
root = x11.XDefaultRootWindow(ctypes.c_void_p(disp))
target = root if TARGET == "root" else int(TARGET, 16)

# Separate display connection for the capture thread so XGetImage
# round-trips never queue behind pointer events (and vice versa).
cap_disp = x11.XOpenDisplay(None)
assert cap_disp, "cannot open capture display"

frames = []          # (t, segment, light, white, mean, black)
segment = ["settle"]
stop = threading.Event()


def capture_loop():
    while not stop.is_set():
        img = x11.XGetImage(
            ctypes.c_void_p(cap_disp), ctypes.c_ulong(target),
            0, 0, W, H, ctypes.c_ulong(0xFFFFFFFF), 2,  # ZPixmap
        )
        if not img:
            time.sleep(0.005)
            continue
        im = img.contents
        bpl = im.bytes_per_line
        buf = np.ctypeslib.as_array(
            ctypes.cast(im.data, ctypes.POINTER(ctypes.c_uint8)),
            shape=(H, bpl),
        )
        # Sample every 4th pixel; BGRA byte order on this server.
        px = buf[:, : W * 4].reshape(H, W, 4)[::4, ::4, :3].astype(np.int16)
        light = float(np.mean(np.all(px > 240, axis=2)))
        white = float(np.mean(np.all(px == 255, axis=2)))
        black = float(np.mean(np.all(px == 0, axis=2)))
        mean = float(px.mean())
        frames.append((time.monotonic(), segment[0], light, white, mean, black))
        x11.XDestroyImage(img)


def motion(x, y):
    xtst.XTestFakeMotionEvent(ctypes.c_void_p(disp), -1, int(x), int(y), 0)
    x11.XFlush(ctypes.c_void_p(disp))


def button(btn, down):
    xtst.XTestFakeButtonEvent(ctypes.c_void_p(disp), btn, 1 if down else 0, 0)
    x11.XFlush(ctypes.c_void_p(disp))


def drag(x1, y1, x2, y2, steps=90, step_s=1.0 / 60.0):
    motion(x1, y1)
    time.sleep(0.3)
    button(1, True)
    time.sleep(0.1)
    for i in range(1, steps + 1):
        motion(x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps)
        time.sleep(step_s)
    time.sleep(0.1)
    button(1, False)
    time.sleep(0.3)


def click(x, y):
    motion(x, y)
    time.sleep(0.25)
    button(1, True)
    time.sleep(0.08)
    button(1, False)


cap = threading.Thread(target=capture_loop, daemon=True)
cap.start()

# Settled baseline (Files window already open at 200,150 800x500;
# frame titlebar centre ~ (600, 136)).
time.sleep(1.0)
segment[0] = "drag"
drag(600, 136, 380, 260)          # titlebar drag up-left
drag(380, 260, 600, 136)          # and back
segment[0] = "resize"
# SE corner of the frame (frame 200,122 800x528 -> corner 1000,650).
drag(996, 646, 820, 520)
drag(820, 520, 996, 646, steps=30)  # fast grow: expose strips
segment[0] = "control-center"
# Panel right cluster at 1280 wide: CC toggle centre ~1077,14
# (Moonlight magnifier is at ~1103; verified by screenshot).
click(1077, 14)
time.sleep(1.2)
click(1077, 14)                   # close again
time.sleep(0.8)
segment[0] = "open"
# A fresh app window maps before its first present lands: the
# comp-off expose flash (and comp-on map/settle repaint) shows
# here if anywhere.
import subprocess
notes = subprocess.Popen(["markhor-notes"], stdout=subprocess.DEVNULL,
                         stderr=subprocess.DEVNULL)
time.sleep(2.5)
notes.terminate()
try:
    notes.wait(timeout=3)
except Exception:
    notes.kill()
time.sleep(0.8)
segment[0] = "settle"
time.sleep(1.0)
stop.set()
cap.join(timeout=2)

# ---- analysis -------------------------------------------------------------
def med(vals):
    return statistics.median(vals) if vals else 0.0

by_seg = {}
for f in frames:
    by_seg.setdefault(f[1], []).append(f)

dropouts = []
for seg in ("drag", "resize", "control-center", "open"):
    fs = by_seg.get(seg, [])
    for i, (t, _, light, white, mean, black) in enumerate(fs):
        lo = max(0, i - 6)
        hi = min(len(fs), i + 7)
        neigh = [fs[j] for j in range(lo, hi) if j != i]
        if len(neigh) < 4:
            continue
        light_med = med([n[2] for n in neigh])
        white_med = med([n[3] for n in neigh])
        black_med = med([n[5] for n in neigh])
        if light_med > 0.05 and light < 0.60 * light_med:
            dropouts.append((seg, "light-collapse", round(light, 4),
                             round(light_med, 4), round(white, 4)))
        elif white > white_med + 0.02 and white > 0.02:
            dropouts.append((seg, "white-spike", round(light, 4),
                             round(light_med, 4), round(white, 4)))
        elif MODE == "comp-off" and black > black_med + 0.02 and black > 0.02:
            # Unpainted expose on a bare server reads black or
            # white depending on the driver; either spike outside
            # the settled surface is the flash.
            dropouts.append((seg, "black-spike", round(light, 4),
                             round(light_med, 4), round(black, 4)))

settle = by_seg.get("settle", [])
print(f"WF_FRAMES total={len(frames)} " +
      " ".join(f"{k}={len(v)}" for k, v in sorted(by_seg.items())))
if settle:
    print(f"WF_SETTLE light={med([f[2] for f in settle]):.4f} "
          f"white={med([f[3] for f in settle]):.4f} "
          f"mean={med([f[4] for f in settle]):.1f}")
for seg in ("drag", "resize", "control-center", "open"):
    fs = by_seg.get(seg, [])
    if fs:
        print(f"WF_SEG {seg} light_min={min(f[2] for f in fs):.4f} "
              f"light_med={med([f[2] for f in fs]):.4f} "
              f"white_max={max(f[3] for f in fs):.4f} "
              f"white_med={med([f[3] for f in fs]):.4f} "
              f"black_max={max(f[5] for f in fs):.4f}")
for d in dropouts[:20]:
    print("WF_DROPOUT", d)
print(f"WF_RESULT mode={MODE} dropouts={len(dropouts)} frames={len(frames)}")
sys.exit(0 if not dropouts else 1)
