# Performance budget

Reference target (from the original brief): 2 GB RAM / dual-core / HDD
class machine.

- Whole session idle RSS: ≤ 350 MB (Standard), ≤ 220 MB (Minimal set)
- Idle CPU: < 1% across components
- Login to usable desktop: ≤ 10 s
- This rebuild is developed on a shared sandbox (4 cores, ~8 GB RAM) and
  smoke-tested on a 952 MB VPS, so staying inside the budget is a hard
  constraint, not an aspiration. Measured figures are recorded in
  STATUS.md per release.

## Dock frame times (v0.1.4, measured in-app)

Method: `MARKHOR_DOCK_PERF=<file>` logs every Dock draw (monotonic
time, draw duration, nodes painted, presented px, event counters,
slide); `scripts/dock-perf.sh LABEL off|on debug|release` drives an
evenly paced 120 Hz pointer sweep (2 s/pass, magnification on, 10
pins, Xvfb 1280x720). Never judge smoothness from a capture: a
24 fps recording of a 60 fps interface manufactures steppy motion.

Before (owner: "too slow and shuttering"): one event per loop pass
with full housekeeping per event, no motion coalescing, 25 ms idle
sleep, shape-change Expose storm answered with full-bar presents,
window move+resize per magnification frame, instant integer sizes.
Debug comp-off: pointer lag grew to 0.7-0.9 s, 7.9 exposes/motion,
40.9 MB/s PutImage. Comp-on/release: frame intervals quantised to
the 25 ms sleep (burst, 26-27 ms gap, burst), 43-45 MB/s.

After: events drained + motion coalesced, housekeeping <=40 ms,
Expose = region damage, fixed-size window (card re-centres inside,
Shape follows), float sizes easing to pointer targets, frames paced
at `frame_fps`, pre-scaled icon variants. 59.7-60.2 fps active in
all of debug/release x comp-off/on, median interval 16.6-16.7 ms,
pointer lag ~0, comp-off PutImage 10.4-10.7 MB/s, settled = no
frames (idle 2-4 jiffies/3 s). Icon sources were already cached
(128 px); SVG was never the cause.

## R9 measured pass (2026-12-30, debug, Xvfb 1600x900)

Same-harness before/after, comp off/on, demo profile,
5,000-file folder, 300-track library, 300-clip playlist.
Idle session ~184 MB RSS, 220-230 ms CPU/10 s, no RSS
growth across the run. Settings launch 724/1,146 ms ->
649/457 ms (modal-list prewarm deferred past first paint).
Music large-library scroll 0 frames (synchronous ffprobe
per track on the UI thread) -> 142-154 frames (background
tag worker). Settings scroll: page painter no longer runs
per notch (full-height clipped raster moved under scroll;
presents 720 -> 44 per 40 notches); debug scroll CPU
~unchanged, composite/present bound. Player folder arg
queues 300 and scrolls. Unbounded Preview/Maps/Weather/
icon caches capped. Debug/shared-host figures only; not
release or hardware claims. Detail in STATUS.md R9.
