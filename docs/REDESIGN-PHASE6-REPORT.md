# Redesign Phase 6 — Polish, performance, accessibility, i18n

2026-12-29, branch `dev`, no version bump, no release. Plan:
`docs/REDESIGN-2026-12-29.md` §3, §7 Phase 6, §8. All numbers
below are Xvfb on the build machine with debug binaries
(debuginfo off) unless stated — **not owner-hardware proof**.
His real-hardware retest remains the gate.

## Tokens aligned to §3 (theme defaults + all 4 asset themes)

| Token | Was | Now | Spec |
|---|---|---|---|
| `panel_height` (menu bar) | 28 | **25** | §3.5 |
| `traffic_margin` (group inset) | 12 | **20** | §3.4 |
| `sidebar_width` / min / max | 232 / 140 / 420 | **220 / 180 / 320** | §3.4 |
| `files_sidebar_width` (Minder) | 190 | **200** | §6.2 |
| Settings sidebar bounds in asset themes | 160 / 340 (drift) | **180 / 320** | §4.1 |
| `dock_padding` / `dock_gap` | 8 / 8 | **4 / 4** | §3.5 |
| `dock_magnification` | 0.5 | **0.6** (1.6×) | §3.5 |
| `menu_radius` | 10 | **8** | §3.4 |
| `card_radius` | 12 | **10** | §3.4 |
| `selection_radius` / `control_radius` | 7 / 7 | **6 / 6** | §3.4/§3.6 |
| `banner_radius` | 14 | **16** | §3.5 |
| `spotlight_width` | 680 | **640** | §3.5 |
| `control_panel_width` | 384 | **320** | §3.5 |
| `focus_ring_width` | 2 | **3** (+1 px edge, see a11y) | §3.4 |
| Spacing scale | …16/24 | **+ `spacing_2xl` 32 / `3xl` 40 / `4xl` 48** (20 = `content_edge_padding`) | §3.1 |

Settings' Sidebar-width slider range moved to 180–320 to match.
Per-app sidebar widths the plan does not name (Calendar 236,
Reminders 252, Contacts 292, Photos 216, Music 224, Weather
238, Podcasts/Fonts 250, Store 200, Notes 300 combined) were
left as their measured values — changing them blind would
re-break layouts Phases 4–5 verified; they are listed here as
a deliberate non-change, not spec compliance.

## Spacing audit: FAIL → PASS

Before: greeter 3 literal advances over ceiling 0, Photos 7
over ceiling 2, `grouped_card_top` dead token.
Fixes: greeter advances tokenised (56 = `spacing_4xl+sm`,
36 = `2xl+xs`, 28 = `xl+xs`, geometry unchanged); Photos
40/24/24/8/22 tokenised (22 = small-font line height +
`spacing_sm`, same 22 at default); Settings
`content_viewport` now consumes `grouped_card_top` (default
equals the old inset; large-text growth added in
`derive_text_roles`).
After: `SPACING_AUDIT_OK pitch_fns=47 advances=20 offscale=5
inits=9 geometry_fns=13 semantic_tokens=15`.
Also run: `audit-text-scale.sh` TEXT_SCALE_OK,
`icon-audit.py` missing/generic 0.

## Accessibility

- **Contrast AA measured** (WCAG ratio, unit-tested in
  `builtin_palettes_meet_wcag_aa`): text and text-secondary
  already passed on bg/surface/menu in light+dark
  (15.5/4.7 light, 15.3/6.5 dark on bg). **Accent-as-text
  failed**: light `#0071e3` 4.31:1 on window bg, dark
  `#0a84ff` 3.82:1 on card surface. Builtin accents moved:
  light `#0066cc` (5.11:1 on bg, white-on 5.57:1), dark
  `#409cff` (4.92:1 on surface, 5.89:1 on bg; filled
  surfaces still go through `filled_pair`, which deepens
  the fill for white ink). Asset light/dark themes match.
  User-picked accent swatches are unchanged — a light custom
  accent used as text can still miss AA; filled surfaces
  are protected by `filled_pair`.
- **Focus ring** now §3.4 shape: 3 px accent at 50% + 1 px
  solid edge, radius = control radius + inset
  (`appkit::stroke_focus_ring`, used by `draw_focus_ring`,
  buttons, text fields; GTK CSS focus shadow 3 px/50%).
  Ring is drawn whenever a control holds keyboard focus.
  Other crates' direct `focus_ring_width` strokes now draw
  3 px solid (more visible, not yet the two-layer ring).
- **Keyboard**: existing Tab/Shift-Tab traversal +
  Enter/Space activation (`HoverTracker::focus_key`,
  disabled regions skipped) verified by tests; no change
  needed. Arrow-key traversal between controls and a
  screen-reader label audit were **not** done — gaps.
- **Reduced motion** (§3.7): was instant-everything. Now
  opacity entrances (menus, popovers, Moonlight, Control
  Hub, page transitions via appkit `Entrance`) cross-fade
  **150 ms** with zero travel (`Metrics::crossfade_ms` /
  `entrance_ms`; travel already read `effective_intensity`
  = 0). Geometric window motion (genie/zoom/workspace)
  stays instant: X11 compositor-off has no alpha to fade a
  window with, and a 150 ms geometry slide is the travel
  Reduce Motion exists to remove. Animations-off still
  wins over the cross-fade (instant). Every toggle wired:
  Reduce Motion and Animations are the existing Settings
  controls; no new toggle was added.
- Greeter primary/selected-chip ink: raw accent +
  `readable_on` gave black-on-blue with the new dark
  accent; now `accent_pair()` (white ink, deepened fill).

## i18n / RTL foundation (honest limits)

New `markhor-core::i18n`: locale detection
(`MARKHOR_LOCALE` > `LANGUAGE` > `LC_ALL` > `LC_MESSAGES` >
`LANG`, POSIX + BCP-47 forms, C/POSIX = default), RTL
language set (ur/ar/fa/ps/he/…), `mirror_x`/`mirror_rect`/
`leading_x` helpers, first-strong-char `text_direction`,
and `font_fallback_chain` — **Nastaleeq first for Urdu**
(`Inter, Noto Nastaliq Urdu, Noto Naskh Arabic, Noto Sans
Arabic`), Naskh first for other Arabic-script languages.
`markhor-render::make_layout` appends the chain for RTL
locales (locale read once per process; LTR path allocates
nothing), so Urdu/Arabic text renders in the right face
wherever the system font is installed.

**Not done, stated plainly:** no translated UI strings ship;
no app mirrors its layout through the helpers yet (Settings/
Minder/Markpad mirroring is the queued final stage, not this
one); the Nastaleeq font is not bundled — the chain names
system fonts and Pango falls through if absent. Nastaleeq
rendering was not screenshot-verified (no Urdu locale/font
check on this box).

## Hang-resilience audit (scope crates)

- `markhor-render`: both `rsvg-convert` calls waited
  unbounded (`.status()`) on the paint path — now
  `markhor_core::run_command_timeout` (3 s bound, process
  group killed). A wedged converter degrades to a missing
  icon, not a hung app.
- `markhor-core`: subprocess probes already bounded
  (`run_command_timeout`, 3 s default / 10 s hw), spawns
  never wait. `markhor-appkit::hw_async`: 5 s query/apply
  timeouts with backoff. `markhor-theme`: file reads only.
- Outside scope: 73 `.output()`/`.status()` sites remain
  across 20 app crates. Many are on worker threads or carry
  their own bound (curl `--max-time`), but they were not
  individually audited this phase — that sweep is owed.

## Performance (Xvfb 1280×800, debug build, demo home)

Cold launch = spawn → app `*_READY` line, 3 runs light
(median), 1 run dark. Idle = CPU% over 5 s + RSS, first
light run. Script: `scripts/phase6-capture.py`; raw data
`docs/screenshots/redesign-phase6/timings.json`.

| App | Cold ready (median) | Idle CPU | RSS |
|---|---|---|---|
| Settings (Appearance) | **918 ms** (1106/918/865) | 0.2% | 57 MB |
| Minder (Files, home) | **42 ms** | 0.4% | 41 MB |
| Player (no file) | **285 ms** | 0.4% | 43 MB |
| Store | 3208 ms to catalogue (window + loading state first, `STORE_LOADING`; catalogue parse is async) | 0.2% | 78 MB |
| Greeter `--demo` | 11 ms | 0.0% | 24 MB |
| Lock | 589 ms | 0.2% | 37 MB |

§8 budget is cold launch < 1 s **on owner hardware class**;
Settings at 918 ms median in a debug Xvfb build is inside
that number here but proves nothing about his machine —
release-build and real-hardware timings are still owed.
Store catalogue-ready at ~3.2 s is the visible gap; the
window itself is interactive with a loading state before
that. Login-to-desktop and quiet-box idle for the full
session were not measured this phase.

## Screenshots

`docs/screenshots/redesign-phase6/` — light+dark for
Settings, Minder, Player, Store, Greeter (demo), Lock.
Demo identity only (Alex), no window manager (traffic
lights are WM-drawn and absent). Checked by eye: Settings
Appearance and Store dark render cleanly; greeter card
geometry unchanged after tokenising.

## Tests

Workspace test was not feasible: `/dev/shm` is 800 MB and a
single app's dependency tree fills it (link failures are
space, not code). Tested sequentially, all passing:
theme 42, core 72, appkit 64, render 41, settings 43,
files 33, dock 17, panel 7, launcher 6, control 11, wm 32,
photos 32, greeter 6, notify 8, reminders 25, store 10,
player 28, lock 0, session 16. New tests: phase-6 token
spec, builtin-palette AA, reduced-motion crossfade,
i18n (5). Geometry tests updated where tokens moved
(control hub 320, dock band reserve, reminders 720p).
Crates not re-tested this phase: the remaining app crates
whose tokens did not change.

## Gaps carried forward

1. Owner real-hardware retest (the gate) — panel 25 and
   traffic inset 20 change shell feel; felt speed unproven.
2. Release-build + hardware perf; full-session idle/login.
3. Store catalogue ~3.2 s to ready (async, loading shown).
4. RTL layout mirroring + translated strings + Nastaleeq
   screenshot proof (final stage).
5. Screen-reader labels, arrow-key traversal.
6. Unbounded-subprocess sweep in the 20 app crates.
7. Per-app sidebar widths not named in the plan (above).
8. Full one-by-one audit rerun before any release talk.
