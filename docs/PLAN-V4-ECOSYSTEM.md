# SPDX-License-Identifier: GPL-3.0-or-later
# Plan v4 — Markhor v0.0.8: full mac-like ecosystem

Owner order (2026-12-09): "make it fully versatile and
customizable like it should be, use open icons and open source
mac style svg icons wherever possible, don't just stop it on
minimal desktop, make it full with complete mac like eco system
in next phase" + addendum 2 (dedicated controls settings, macOS
re-study → docs/MACOS-STUDY-V2.md, no broken spaces).

Status: **IMPLEMENTED — shipped as v0.0.8** (v0.0.7 shipped
first per the same order). Nothing in this plan is claimed done
until its gates pass.

## 1. App map (macOS counterpart → Markhor app → real backend → persistence → proof)

| macOS | Markhor app | Real backend / data source | Persistence | Proof |
|---|---|---|---|---|
| Notes | markhor-notes | Local files (one .md per note) in ~/.local/share/markhor/notes + folders as dirs | Autosave on edit (debounced write) | DD step: create note → Spotlight finds it; screenshot |
| Calendar | markhor-calendar | Local JSON event store; .ics import/export (hand parser, RFC 5545 subset) | ~/.local/share/markhor/calendar.json | CRUD in UI; screenshot month view |
| Reminders | markhor-reminders | Local JSON lists; due items fire through markhor-notify (org.freedesktop.Notifications) | ~/.local/share/markhor/reminders.json | DD step: reminder → banner fires |
| Photos | markhor-photos | ~/Pictures + configurable folders; thumbnails via markhor-render downscale cache | Folder list in app TOML; thumb cache in ~/.cache/markhor/thumbs | Open real photo; grid + viewer + slideshow screenshots |
| Music | markhor-music | Local library scan (mp3/ogg/flac/wav via file walk); playback via the system audio stack (GStreamer `playbin` if present, else honest "no player backend" state) | Playlists in ~/.local/share/markhor/music.json | DD step: play a generated tone file, assert audible pipeline state (player position advances) |
| App Store | markhor-store | Real apt catalogue (system's own lists via `apt-cache` + AppStream where present); install/remove via PackageKit/polkit (the Debian Store finding applies: previews are read-only queries; interactive hint before mutating transactions) | None (system state) | DD step: install a tiny package OR record the privilege blocker verbatim |
| Calculator | markhor-calculator | Own expression engine (reuse markhor-launcher's calc parser, extracted to markhor-core) | None | Unit tests + screenshot |
| Clock | markhor-clock | System clock + timezone data (libc tz); alarms/timers fire via markhor-notify | Cities/alarms in app TOML/JSON | Alarm fires in proof (short fuse) |
| Weather | markhor-weather | Open-Meteo geocoding + forecast APIs (no key); honest offline state when the network fails | Locations in app TOML; last-good cache | Screenshot with live data OR offline state, labelled |
| Preview | markhor-preview | Images via cairo/PIL-free decode (markhor-render loaders); PDF via poppler-glib if present, else honest unsupported state | None | DD step: open photo from Files in markhor-preview; page/zoom/rotate screenshot |
| Screenshot | markhor-screenshot | The compositor overlay GetImage path (same as ovdump); region select on a frozen snapshot; annotate (pen/rect/text) on a cairo canvas | Save folder token (default ~/Pictures/Screenshots) | Floating-thumbnail screenshot; annotated save verified on disk |
| Finder | markhor-files (extend) | Real filesystem | Tags/favourites in ~/.local/share/markhor/files.json | Column + gallery view screenshots; tag persists across restart (customize-proof) |
| Widgets | markhor-widgets (extend) | Same stores as markhor-reminders / markhor-calendar / markhor-weather / clock | Widget set in widgets.toml | Widget-set change persists across session restart (customize-proof) |

Every app: .desktop file in the package, launches from
Dock/Launchpad/Spotlight, honours theme tokens + dark/light,
layout knobs as tokens (sidebar widths, grid densities, font
sizes — persisted per app), a Settings page/section, and a
screenshot under docs/screenshots/v0.0.8/ that passes the
broken-spaces audit.

## 2. Icons (owner emphasis: open mac-style SVG wherever possible)

- Evaluate WhiteSur's FULL SVG set and MacTahoe (both
  GPL-compatible mac-style themes). Pin in THIRD_PARTY.md:
  licence, source URL, commit, sha256 of the vendored subset.
  Vendor the categories the shell + ecosystem need (apps,
  places, devices, actions, status) — full theme if size allows
  (measure; the .deb budget matters on the 952 MB VPS).
- Resolver order (markhor-render IconCache): theme SVG (resvg path,
  already present) → theme PNG → Icon= alias map (extended:
  LibreOffice suite, browsers, editors, terminals) → letter
  tile LAST.
- `icon_theme` token becomes user-selectable in Settings
  (WhiteSur / MacTahoe / Papirus) with a live re-render of Dock
  + Launchpad proven by screenshot + customize-proof step.

## 3. Versatility / customisation model

- All layout/behaviour values stay token-driven (theme.toml
  [metrics] + per-app TOML). No new hard-coded values;
  audit-hardcoded must stay OK with the extended token list.
- Controls build-out (addendum 2) in markhor-settings, macOS
  structure: Motion & Animation (done v0.0.7) + Scrolling &
  Pagination page (scroll direction natural/traditional, smooth
  scrolling, scrollbar visibility always/automatic/when-scrolling,
  click-in-scrollbar jump-to-page/jump-to-position, scroll speed)
  honoured via SHARED tokens by Launchpad pagination (page dots,
  drag between pages), Settings, Files, Photos, Notification
  Center + Pointer & Keyboard completion (double-click speed
  actually used by the WM, key repeat applied via xset).
- Keyboard shortcuts for all ecosystem apps defined in one
  table (docs + Settings → Keyboard page lists them).
- customize-proof gains ≥2 ecosystem steps (icon-theme switch
  re-renders Dock + Launchpad; widget set persists across
  restart) + the scroll/pagination steps; settings-wiring audit
  extended to every new control (dead toggle = release blocker).

## 4. Gates for v0.0.8

RESULT (2026-12-09): all gates green — cargo test 35/35; proofs
phase0–3, comp-repaint, drag, customize (incl. icon-theme,
pagination, double-click steps) all OK; daily-driver extended
ending DAILY_DRIVER_OK with zero supervisor restarts;
broken-spaces audit over docs/screenshots/v0.0.8/ OK (with the
set's exclusions.json documenting legitimate flat regions);
.deb sha256 in STATUS.md; VPS_SMOKE_OK. Two study rows were NOT
built and are recorded honestly as later, not shipped: the
markhor-lock idle-timeout token and the screen saver
(docs/MACOS-STUDY-V2.md rows for Lock Screen / Screen Saver).

All v0.0.7 proofs stay green; daily-driver extended with the
ecosystem steps above ending DAILY_DRIVER_OK; per-app
screenshots under docs/screenshots/v0.0.8/ inspected + broken-
spaces audit OK; comparison tables + STATUS.md updated; .deb
rebuilt; VPS smoke passed; commit + tag v0.0.8. Never ship a
half-working app as done: an app that cannot meet its row ships
as explicitly out-of-scope with the reason, not as a stub.

## 5. Explicitly out of scope (with reasons)

- **Mail / Messages / FaceTime**: no real backend exists on the
  box. A mail app ships ONLY with real IMAP/SMTP and
  user-supplied in-app credentials (never stored in the repo);
  until then these are out-of-scope — never faked.
- **AI features** (Apple Intelligence, Siri AI, Writing Tools,
  Image Playground): excluded by owner order (MACOS-STUDY-V2).
- **AirDrop/AirPlay/Continuity/iCloud**: Apple-ecosystem
  services with no counterpart on the box.
- **Stage Manager, Control Center module picker, per-app
  notification rules**: later phases, recorded in the study doc.

## 6. Global menus (v0.0.12, item N5)

Transport choice: **X properties, not D-Bus.** Every Markhor component
already speaks X properties (there is no session-bus service to keep
alive), and the panel can read the focused window's menu
synchronously on focus change and again at dropdown-open time. The
rejected alternative was a D-Bus `com.markhor.Menu` service: it would
have needed a daemon, a name-owner, and a second IPC path next to
the one markhor-ipc already provides, for no functional gain.

- Apps publish their tree as JSON in `_MARKHOR_APP_MENU` (UTF8_STRING) on
  their main window: `{"menus": [{"title": "File", "items":
  [{"label": "New Note", "action": "new", "enabled": true}]}]}`.
  The helper is `markhor_appkit::appmenu::publish()`; the panel reads it
  in `refresh_app_menus()` and re-reads at dropdown open so an app
  that published after the focus change is never shown stale.
- A click comes back as a `_MARKHOR_MENU_ACTION` ClientMessage to the
  app window, `data32 = [menu_index, item_index, 0, 0, 0]`, mapped
  back to the action string by `markhor_appkit::appmenu::action_for()`
  and routed through the app's own handler — the same handler its
  toolbar buttons use, so a menu item cannot be decorative.
- The panel owns the app-name menu (About via `markhor-settings
  --about-app <desktop-id>`, Hide via markhor-wm `hide-app`, Quit via
  PID kill) and the Window menu (Close/Minimise/Zoom/Tile/Move to
  Space ▸ — the submenu is a flat per-Space item list, because the
  dropdown has no submenu support; documented, not hidden). Apps
  publish File/Edit/View/Help only.
- Proof: `scripts/menu-proof.sh` — focus markhor-notes, its menus
  appear, File ▸ New creates a note asserted in the store; focus
  Firefox, Quit from the panel menu closes it.

## 7. Owner round 2 close-out + remaining gaps (v0.0.234)

Slices v0.0.224-v0.0.233 (scrollbars/Spotlight/Dock,
Dock area/black border, icon packs, spacing/clipping,
readable names/About, wallpaper/open panel, polkit
agent, Settings depth waves 1-2, GTK replacement) were
re-verified end to end in the v0.0.234 sweep; see
STATUS.md and FEATURE-MATRIX.md for the item-by-item
verdicts and the honest remaining-gap list (Span/per-
display wallpaper, Secret Service, thin Settings pages,
correct-password owner gate, narrow-Settings clipping,
Qt theme, ScreenCast). Next work needs owner decisions
on those gaps plus VPS access recovery before any
install; acceptance is the owner's RDP playtest.
