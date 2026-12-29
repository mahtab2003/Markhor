# Redesign Phase 2 — Settings rebuild evidence

Demo identity only (Alex / markhor-demo), Xvfb 1280x800, debug
binary, no window manager (traffic lights are WM-drawn and do
not appear here). Owner real-hardware retest is the gate;
these are evidence, not acceptance.

Shots: `wifi-light`, `general-light`, `appearance-light`,
`desktop-dock-light`, `privacy-light`, `appearance-dark`,
`general-dark`, `wifi-dark`, `appearance-scrolled`.

## Measured on appearance-light.png (window at 120,68)

- Window 920x640 (plan §4.1 default).
- Sidebar divider at x=340 → sidebar 220 wide (§4.1; resizable
  180-320 via divider drag, stored width clamped to that range).
- Toolbar separator at y=120 → toolbar 52 high (§3.4), search
  field 240 wide right-aligned, back/forward chevrons, section
  title 15 semibold.
- Content card top y=130 (toolbar + 8), card x=355, content
  column capped at 640 and centred in the pane (§4.1).
- Sidebar row pitch 36, bubble 32, selected radius 6, icon
  tile 24 default (Appearance sidebar-icon-size token 20/24/28).
- Section title 28 bold (§3.2 large title).
- Grouped card radius 10 (`radius_lg`).
- Contrast samples: primary text #1d1d1f on card #fcfcfd =
  16.4:1; white on selected accent #0071e3 = 4.7:1 (AA);
  dark primary #f5f5f7 on card #2c2c2e = 12.8:1.

## Scroll timing (Xvfb, debug build, not owner hardware)

Appearance page, 160 wheel ticks over content:
- debug build: `p95_us=25208 max_us=643858`
- release build (the packaged binary):
  `SETTINGS_FRAME_P95 frames=120 p95_us=8396 max_us=276888`
(max is the first frame: font/icon cache warm-up.) Release
p95 8.4 ms is inside the §7 <= 16.7 ms budget **in Xvfb on
this build machine**; owner-hardware numbers are still owed.
No synchronous backend calls were added to the draw/scroll
path: host pages paint from the async HostSnap cache, config
reads are TTL-cached, search is in-memory over the registry
(100 searches < 50 ms, unit-tested).
