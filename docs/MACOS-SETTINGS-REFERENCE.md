# macOS Settings — layout reference (r100fix1, 2026-12-31)

Side-by-side reference values used for the r100fix1 Settings
layout pass (owner: previews/content cluttered, grids stretched
instead of regrouping). Values are macOS points ≈ px at 1x,
from public Human Interface Guidelines summaries and macOS app
design references (secondary sources, consulted 2026-12-31:
Apple HIG layout guidance summaries, apupsis macos-app-design,
transmissionapps HIG notes, terriann present HIG reference,
elevatormusic apple-hig layout). Structure and spacing only —
PearOS-close names, no Apple art, icons, or fonts.

## Reference vs Markhor

| Element | macOS reference | Markhor before r100fix1 | Markhor after |
|---|---|---|---|
| Sidebar width | 200–240 pt default, 150 min | 220–232 token | unchanged (in range) |
| Sidebar icon tile | ~28–32 pt coloured tile, glyph inside | `sidebar_icon_size` 20/24/28 | unchanged (user token) |
| Sidebar row height | 24/28/32 pt by size setting | `sidebar_row_height` 32 | unchanged |
| Section header | 11 pt semibold, secondary colour, uppercase-ish | small semibold secondary | unchanged |
| Body text | 13 pt | `font_size` 13–17 token | unchanged (user token) |
| Toolbar height | ~52 pt | `TOOLBAR_H` | unchanged |
| Content margins | ~20 pt to grouped card | spacing_lg pane margin + card inset | unchanged |
| Content max width | pane content commonly 480–620 pt; past ~700 reads as a document window | card cap 1180, rows/grids stretched | **card cap 920** (inner 888), centred |
| Grouped sections | Form sections, 16–20 pt between groups, 8 pt related gap | grouped cards + `section_gap` | unchanged, now at sane width |
| Spacing scale | 4/8/12/16/20/24/32 | spacing_xs/sm/md/lg/xl tokens | unchanged |
| Appearance mode tiles | 3 across, fixed-size previews, wrap on narrow | fixed 3 cols, tile stretched to ~374 wide at maximised | target 204, cap 244, wraps 2+1 narrow, grid centred |
| Wallpaper thumbnails | columns multiply with width, ~150 pt tiles | clamp 2–4 cols, tile stretched to ~277 | target 150, cap 190, 2–6 cols by width |
| Theme/preset cards | fixed comfortable card, more columns when wide | 3 cols stretched to ~370 | card capped 280 |
| Slider track | short track (~150–200 pt), value beside it | track stretched full content width (~700+) | track capped 360, readout follows |
| Switch rows | label left, switch at grouped-card right edge | same | unchanged |
| Row height (form) | ~28–36 pt control rows | `form_row_height`/`settings_control_height` tokens | unchanged |

## Rules taken from the comparison

1. **Columns multiply, tiles don't stretch.** Every preview
   grid uses `grid_columns(cw, gap, target, min, max)`: column
   count from width around a target tile width, tile capped at
   target+40. A 3-col area that should be 2 or 4 now is.
2. **Content has a readable max width.** The grouped card caps
   at 920 and centres; extra window width becomes margin, not
   stretched controls.
3. **Controls cluster, rows span.** Sliders keep a mac-like
   track with the readout beside it; switch/chevron rows still
   span the card (that part already matched).
4. **Grouping stays token-driven.** Section headers, grouped
   cards and `section_gap`/`spacing_*` tokens — no literal
   spacing in new layout code.

## Honest limits

- Reference values are from secondary HIG summaries, not
  measured on a Mac; treat ±10% as noise. The layout decisions
  (cap, targets) are Markhor's, informed by the ranges.
- Markhor text size is a user token (up to 17+); at large text
  the same grids wrap earlier, which is the intended behaviour.

## R110 re-check (2027-01-01)

Panel 25, titlebar 28, traffic 12/8/20, Dock icon 48, menu
item 26 — all inside macOS reference ranges, unchanged.
App sidebars audited: most 200–252, Notes 300 and Contacts
292 were outliers past the 200–260 macOS sidebar range;
defaults aligned to 264/260 (still user tokens, editor range
unchanged). Body font default 11 is a user token (macOS 13);
not changed — owner text-size choice, reflow risk.
