# r100fix1 — owner-reported fixes, 2026-12-31

Mehtab installed the r100 build, reported the items below by voice, and
said "fix these first then we will continue". This is the complete list
for the interim build `dev20261231r100fix1`. No version bump, no
release, no announcement. Each item: report → root cause → fix →
evidence (test / measurement / screenshot in
`screenshots/r100fix1-20261231/`).

## 1. Chrome icons far too big
Root cause: icon drawing normalised by the any-paint trim box
(soft shadow included) to 92% of the slot. Pack art has padding, so its
solid body lands at 80%; full-bleed foreign art (Chrome product-logo
PNG via absolute `Icon=` path, PWA icons, hicolor) painted its solid
body at 92% — ~15% wider, ~32% more area than neighbours.
Deeper root cause found in proof: `trim_of` read pixels via
`data()` on the shared cached surface, which always failed (other
references exist) — trim silently fell back to the full canvas and
optical normalisation never ran at all. Fixed by copying 1:1 first.
Fix: solid-body cap — trim contain to 92%, capped so the solid
(alpha>160) body is at most 80% of slot (the pack's own painted
size), centred on the solid box. Measured after (200px slot): pack
tiles 160px = 80%, full-bleed proxy 160px = 80%, Calendar 164px,
Notes 150×160 — even. Before: pack 80%, full-bleed 92%.
Live Calendar tile 94% → 82%. Class-wide: Dock, launcher, switcher,
panel, Minder all share the renderer.
Evidence: `icon_optical_measure` example, before/after Dock crops.

## 2. Settings cluttered, grids don't adapt
Root cause: content card capped at 1180px; mode tiles fixed 3 columns
stretching to ~374px banners; wallpaper tiles to ~277px; sliders full
width.
Fix: content cap 920px centred; `grid_columns()` — columns multiply
with width around a target tile width, tile capped at target+40;
wallpaper 2–6 columns, mode tiles wrap, theme cards ≤280px, slider
track ≤360px.
Evidence: Settings pages at default/wide/narrow, light/dark.

## 3. macOS Settings comparison
`docs/MACOS-SETTINGS-REFERENCE.md`: reference values (sidebar, row
height, section gaps, content width, tile sizes) from secondary HIG
summaries — stated honestly, not measured from a real Mac — with
before/after Markhor values and the layout rules applied.

## 4. Microphone working — don't break
Sound page behaviour untouched except generic snapshot cache/prewarm.
Verified in after-proofs.

## 5. "Reading network/Bluetooth settings" very slow
Root cause: single snapshot slot (every visit re-read), monolithic
collection (all fields before any controls), sequential nmcli/
bluetoothctl probes up to 10s.
Fix: fast phase (power/controller only) paints controls immediately,
full collection streams in behind; per-page cache paints instantly on
revisit; network/Bluetooth/sound prewarmed 1.5s after start; partial
states say "Looking for…" instead of claiming none found.
Evidence: `after-slow/` — fake nmcli/bluetoothctl sleeping 4s,
Wi-Fi/Bluetooth controls + "Looking for networks…"/"Reading
devices…" visible at 1.2s (before: only "Reading…" text).

## 6. Chrome + Claude PWA grouped under one Dock icon
Root cause: deliberate 2026-12-28 browser-family grouping.
Fix: exact identity only — PWA (`crx_<appid>` / `chrome-<appid>-Default`)
and browser are separate Dock entries with separate running dots;
PWA/browser never match each other's tile (the PWA exec basename is
the browser binary, which was the trap).

## 7. Shadow still a big black box
Root cause: shipped theme presets still carried shadow radius 28 /
alpha 0.38 / offset 10, overriding the softened defaults when applied
and persisting into metrics.toml.
Fix: presets 16/0.22/5; load-time heal/clamp (radius ≤20, alpha ≤0.30,
offset −2..8) repairs already-persisted values; Settings slider ranges
aligned.
Evidence: `shadow_measure` example pixel falloff.

## 8. Indicator windows (ibus, KDE Connect) as task windows
Root cause: no system tray host at all; WM framed indicator-identity
NORMAL windows as task windows and close sent WM_DELETE, which they
ignore.
Fix: WM classifies indicator identities (ibus/fcitx/indicator/
ayatana/kdeconnect/blueman/…; settings/manager windows excluded) as
background: hidden on login, no Dock tile, close hides, activation
restores. Panel now hosts StatusNotifierItem
(`org.kde.StatusNotifierWatcher`): indicators register, render in the
menu bar, click = Activate, right-click = ContextMenu.
Gap: XEmbed tray icons are hidden by the WM, not hosted.

## 9. Media open modal: no external storage, no paths
Fix: sidebar sections Favourites (Home/Desktop/Documents/Downloads/
Pictures/Music/Videos) and Locations (Computer `/` + mounted/external
storage from /proc/mounts, system mounts filtered); two-line rows with
real paths; preview shows full path; Ctrl+L go-to-folder; breadcrumbs
remain clickable.

## 10. Video Player hangs opening a media folder
Root cause: synchronous rescan stat'ing every entry, synchronous image
thumbnail decode on the UI thread.
Fix: worker-thread scan streaming entries in chunks, symlink-safe
metadata, async thumbnail decode (pixels cross threads, surface rebuilt
on UI), panel tick redraws while scanning. Player keeps playing after
opening a many-file folder (proof with generated media).

## 11. Codecs slow; aspect ratio cannot change
Fix: mpv `--hwdec=auto-safe`, decoder threads, cache/demuxer sizing,
framedrop; ffplay threads+framedrop. Aspect control in transport bar
and menu: Original / Fit / Fill / Stretch / 16:9 / 4:3 / 21:9, applied
live (mpv IPC; ffplay filter/restart-in-place), persisted.
Gap: mpv absent in the VM — mpv path unit-proven, ffplay path
live-proven; hardware decode on Mehtab's machine is his retest.

## 12. Fullscreen overrides the top panel
Fix: fullscreen = monitor minus panel edges (struts), Dock still
overlays by design; `_NET_WM_STATE_FULLSCREEN` still set; shell
windows raise above clients; geometry repairs live on panel-edge
change. Log `FULLSCREEN_BELOW_PANEL`.

## 13. Contacts: no spacing, no field types
Fix: grouped editor (Name/Phone/Email/Details headers, spacing tokens,
content 444→596px with pinned footer + scroll), typed placeholders,
save validation for phone/email/birthday with named errors, birthday
date-picker modal.

## 14. Panel dropdown spacing; enabled/disabled look the same
Root causes: (a) `GlyphCache::draw` ignored colour alpha — dim/off
status glyphs painted at full strength, identical to enabled;
(b) sound slider row: label + track attached (38px row).
Fix: glyph alpha honoured class-wide; slider row 48px with spacing
tokens; disabled menu text measured 2.0–2.45:1 vs enabled 14–16:1,
no hover pill, never activates.

## 15. Minder document icon stretched
Art is correct (portrait page 54×91 in a 96 canvas); trim
normalisation made its height 92% of slot vs folder 76%, reading as
stretched. The item-1 solid cap brings it to 80%. Non-uniform scaling
audit: Music/Podcasts artwork forced into square tiles — fixed to
cover-crop. All icon paths contain-fit, uniform scale.

## 16. Dropdowns/pickers instead of plain fields everywhere
Shared appkit date/time picker (month grid, steppers, Clear, keyboard).
Wired: Contacts birthday, Calendar date/end/until + start/end times,
Reminders due date/time, Clock alarm time. Typed entry still works.
Mail port presets (993/143, 465/587/25). Audit:
`docs/FIELD-AUDIT-R100FIX1.md`.

## 17. Mail interface; more macOS applications
Mail: three-pane (mailbox sidebar with counts | message list with
unread dots, dates, snippets | reading pane with From/To/Date header),
grouped toolbar (Get Mail | Compose | Reply/Forward/Delete with real
disabled states | Account), Reply/Forward with quoting, Delete moves
local mail to Trash (permanent from Trash; IMAP delete honestly
unsupported), Drafts/Sent/Trash mailboxes from real files.
New own apps (complete, not stubs):
- **TextEdit** — plain-text editor: open/save/save-as via panel, find,
  wrap, text size, line numbers, counts, dirty state; text/plain etc.
  associations.
- **Activity** — Activity Monitor equivalent: real /proc CPU/memory/
  user/state, sort, search, Quit Process (SIGTERM, confirmed).
Both wired: desktop entries, icons, package list, launcher/Dock via
the normal app scan.
Still missing vs macOS bundled (honest): Messages, FaceTime, Books,
Dictionary, Chess, Freeform, Photo Booth, Find My, News, Stocks,
Shortcuts, Time Machine UI, Disk Utility. Several need services or
data Markhor does not have; not stubbed.

## 18. Panel items sometimes don't open
Root causes: (a) with a menu open but the pointer grab lost, bar
clicks on menus/Control Center/Spotlight/clock only closed the menu
and ate the click; (b) Spotlight/Notice Center IPC failure was
swallowed — if the daemon was down, the item did nothing.
Fix: bar clicks always reach their target (same title toggles, other
title switches, CC/Spotlight/clock open); IPC failure launches the
owner (`markhor-launcher spotlight`, `markhor-notify center` — both
new start-open modes); every open logs `PANEL_ACTION open-target …`.

## 19. Popups not translucent
Root cause: menus hardcoded 0.92–0.97 alpha, sheets/dialogs opaque,
despite the translucency token (0.72).
Fix: one `popup_card_alpha()` — comp-on translucent (clamped
0.80–0.90 for contrast: dark card over white keeps white ink >7:1,
light over black keeps dark ink >9:1), comp-off/Reduce Transparency
solid, same layout. Applied: panel dropdowns, context menus, dialogs,
sheets (incl. Log Out), picker, Spotlight fallback, Dock tooltip,
notification banners. Control Hub/Notice Center already frosted with
backdrop blur where available.

## 20. Animations not as intended; Chrome not in Dock; long list
Animations: durations already mac-like (menu 160ms, window 240ms,
minimise 340ms, Dock settle 120ms, ease-out cubic / ease-in-out);
reduced profile shortened them to 65% via `remote_motion_scale`
despite the stated intent — default and presets now 1.0, frame cap
still controls cost. Frame counts/durations logged (`WM_ANIM`,
`ENTRANCE`, `ANIM_DONE`) and measured in proofs.
Chrome Dock: default pin was Firefox-only and vanished without
Firefox; pin resolution was exact-desktop-id only, silently dropping
pins saved as "chrome"/"Google Chrome". Fix: default "browser" pin
resolves Chrome → Chromium → Brave → Firefox; pin matching by
normalised id/name/exec/StartupWMClass; unresolved pins log
`DOCK_PIN_UNRESOLVED`. Running Chrome/PWA tiles separate (item 6).

## Whole-system audit findings applied along the way
- Glyph alpha ignored everywhere (item 14) — class fix in renderer.
- Music/Podcasts artwork non-uniform scale (item 15).
- Theme presets carrying stale shadow + motion values (items 7, 20).
- Picker month/year stepping needed scene invalidation — fingerprint
  added and wired in every host.
- Open-panel selection/scan and thumbnail decode on UI thread (item 10).
- Icon trim never ran (`data()` on shared surface always failed) (item 1).
- Player open panel painted in-window but the embedded ffplay window
  covered it — embed now hides while the panel is up (proof find).
- ffplay embedded window does not follow stage resize (SDL limit):
  fullscreen video stays at its decode size top-left; aspect modes
  restart with filters. mpv path resizes properly.

## Honest gaps
- Chrome and mpv absent in the VM: Chrome icon/PWA/Dock behaviour
  proxy-proven with foreign-app desktops and fake windows; Mehtab's
  hardware retest is the gate.
- XEmbed tray not hosted (SNI hosted; XEmbed windows hidden).
- Indicator screenshot from Mehtab still pending.
- macOS reference values from secondary summaries, not a real Mac.
- No release until Mehtab passes a build on his hardware.
