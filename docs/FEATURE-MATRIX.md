# Markhor per-app feature matrix (v0.0.34; started v0.0.12, item N7)

For every nx app: the macOS counterpart's core features, our state, and
— for anything not done — a written technical or legal reason. A row
with no reason is a defect, not a decision: this document is the gate,
and unexplained gaps mean the release is not done.

States: **Done** (works with real data, proven by a gate or a proof),
**Partial** (the core works; a named sub-feature is missing),
**Missing** (not built; reason required), **Out** (deliberately not in
Markhor; reason required).

Transport note (item N5): global menus travel over X properties
(`_MARKHOR_APP_MENU` JSON on the app window, `_MARKHOR_MENU_ACTION`
ClientMessage back) — not D-Bus. Every Markhor component already speaks X
properties, there is no session-bus service to keep alive, and the
panel can read the focused window's menu synchronously. See
docs/PLAN-V4-ECOSYSTEM.md §"Global menus (v0.0.12)".

## Notes — macOS Notes

| macOS core feature | State | Note |
|---|---|---|
| Create / edit / delete notes | Done | Real .md files, autosave, search. List scrollbar painted + thumb drag/track click per scrollbar tokens, wheel clamped at both ends (v0.0.71; was wheel-only, clamped only at the top) |
| Folders / organisation | Done | Folders since v0.0.17; v0.0.23 nested subfolders (tree sidebar, create subfolder, rename/delete subtree to Recently Deleted, move to full path, global search) |
| Rich text, images, tables | Done | Markdown stored in the .md file, rendered styled (markers hidden): **bold**, *italic*, #/##/### headings, bullets, checklists (pre-v0.0.33 — this row was stale); v0.0.33 adds tables (header/zebra/alignment grid, Table toolbar insert) and inline images (![alt](path) rendered scaled with caption, honest "Image not found" placeholder, cached decode). Table cells/image lines edit as their raw markdown line |
| iCloud sync | Out | No Apple account, no iCloud protocol. Local files only; sync is a future provider, not a Notes feature |
| Global menu (File ▸ New, Help) | Done | v0.0.12 N5 |

## Calendar — macOS Calendar

| macOS core feature | State | Note |
|---|---|---|
| Day / Week / Month / Year views, create / edit / delete events | Done | JSON store; Year view v0.0.22 (mini-months, click month/day) |
| All-day events (incl. multi-day spans) | Done | v0.0.22: editor toggle, all-day row in Day/Week, solid chips in Month, bar in Year; ICS VALUE=DATE with exclusive DTEND round-trip |
| ICS import / export | Done | RFC 5545 subset |
| Alarms / reminders for events | Done | Editor alert (at time/5/15/30/60/1440 min), ICS VALARM round-trip; v0.0.23 markhor-session checker runs markhor-calendar/markhor-reminders/markhor-clock --check every 30 s (session.toml alarm_check_secs) so alarms fire with apps closed |
| CalDAV / shared calendars | Out | No account system in Markhor; local + ICS files only |
| Global menu (File ▸ New/Import/Export, View) | Done | v0.0.12 N5 |

## Reminders — macOS Reminders

| macOS core feature | State | Note |
|---|---|---|
| Lists, add / complete / delete | Done | List scrollbar painted + thumb drag/track click per scrollbar tokens, wheel clamped at both ends (v0.0.72; was wheel-only, clamped only at the top) |
| Due dates, due notifications | Done | Due items fire real notifications via markhor-notify |
| Subtasks, tags, repeat | Done | v0.0.22: nested subtasks (add/complete/delete, expand/collapse), tags with sidebar filter + search, repeat daily/weekly/monthly/yearly + every-N rescheduling on completion and firing markhor-notify |
| Smart lists, location reminders | Partial | Today/Scheduled/Flagged/Completed/All + tag filters done; location reminders need a location service the desktop does not have |
| iCloud sync | Out | Same reason as Notes |
| Global menu | Done | v0.0.12 N5 |

## Clock — macOS Clock

| macOS core feature | State | Note |
|---|---|---|
| World clock | Done | Add/remove cities |
| Alarms | Done | Fire via markhor-notify |
| Stopwatch, timer | Done | |
| Global menu | Done | v0.0.12 N5 |

## Calculator — macOS Calculator

| macOS core feature | State | Note |
|---|---|---|
| Basic + scientific expressions | Done | Expression engine in markhor_core::calc |
| History | Done | Persistent, cap 50; column scrollbar painted + thumb drag/track click (scrollbar_visibility/scrollbar_click tokens), wheel over column clamped at both ends, oldest row recallable (v0.0.84; was newest 18 only) |
| Unit / currency conversion | Done | v0.0.23 Convert mode (Ctrl+U / Convert menu): length/weight/volume/temperature/data/time with exact factors + offsets; currency via keyless ECB rates (frankfurter.dev) merged with open.er-api fill for codes ECB lacks (incl. PKR, v0.0.50; ECB wins overlaps), cached with fetched-at stamp + per-source dates labelled in UI, honest offline state, never guessed |
| Global menu (Edit ▸ Clear) | Done | v0.0.12 N5 |

## Music — macOS Music

| macOS core feature | State | Note |
|---|---|---|
| Local library scan + browse | Done | Main list scrollbar painted + thumb drag/track click (scrollbar_visibility/scrollbar_click tokens), wheel clamped at list end (v0.0.68; was wheel-only, unbounded) |
| Playback (play/pause/next/prev/stop) | Done | ffplay subprocess; ID3 via ffprobe; volume slider drag with live preview, commit on release, paused preserved (v0.0.64, replaces +/- step buttons; menu Volume Up/Down remain) |
| Playlists | Done | Sidebar playlist list genuinely scrolls (v0.0.69; was a dead wheel offset — rows painted over the form): painted thumb + drag/track click per scrollbar tokens, wheel clamped at both ends |
| Equaliser | Done | v0.0.61: 10-band presets (Flat/Bass/Treble/Vocal/Rock/Jazz/Classical/Electronic/Acoustic + reducers) + per-band sliders (Custom; press-and-drag with live preview, commit on release — v0.0.62, seek bar draggable the same way), persisted in music.json, applied as an ffplay -af equalizer chain with headroom cut on every launch; changing EQ during playback restarts in place; CLI --eq/--eq-list/--eq-show/--eq-gains |
| Apple Music streaming, store | Out | Apple services |
| Global menu (View, Playback) | Done | v0.0.12 N5 |

## Photos — macOS Photos

| macOS core feature | State | Note |
|---|---|---|
| Browse library, folders | Done | ~/Pictures + configurable folders, cached thumbnails; scrollbar thumb drag + track click (scrollbar_click token) v0.0.65 |
| Full-screen view, prev/next | Done | |
| Albums, search | Partial | Real albums (create/add/remove, persisted) + favourites; search by name and date; no face/object search (needs on-device ML — out of scope) |
| Editing (crop, filters, rotate) | Done | v0.0.24 Edit panel (rotate, centre crop, grayscale, backup + Revert); v0.0.26 free-form crop with draggable handles, brightness/contrast sliders, per-photo edit history with snapshot Undo (cap 10) + CLI --history/--undo-edit; v0.0.27 live brightness/contrast/grayscale preview (preview-scale, ImageMagick-matching maths, non-destructive until Apply); v0.0.30 live rotate/crop preview (transformed image shown, handles on preview edges, drags inverse-mapped). History keyed by file identity (device+inode + SHA-256 content alias, v0.0.32) — survives rename/move/copy; legacy path-keyed stores migrate |
| iCloud Photos | Out | Apple service |
| Global menu | Done | v0.0.12 N5 |

## Preview — macOS Preview

| macOS core feature | State | Note |
|---|---|---|
| Image viewing, PDF viewing | Done | Images + PDF via pdftoppm page renders |
| Zoom to fit, prev/next | Done | |
| Rotate, markup/annotation | Done | v0.0.24 Rotate Right/Left saves to the image file format-preservingly (toolbar, menus, Cmd+R/Cmd+L); annotation Done (pen/rect/arrow/text/highlight, save annotated copy). v0.0.34: PDF Rotate Right/Left rotates the current page and SAVES it into the document (macOS Preview behaviour) — incremental update of the page /Rotate, classic xref tables + xref streams + object-stream pages, inherited /Rotate honoured, encrypted/signed PDFs refused honestly in the status line; CLI --rotate <pdf> [page] / --pdf-rotations. Annotation coordinates are displayed-page coordinates (pdftoppm applies /Rotate; no separate view rotation exists any more) |
| Global menu | Done | v0.0.12 N5 |

## Screenshot — macOS Screenshot (⌘⇧5)

| macOS core feature | State | Note |
|---|---|---|
| Full / region / window capture | Done | Via the compositor overlay region selector |
| Annotate after capture | Done | Interactive annotator existed pre-v0.0.26 (pen/rect/arrow/text/undo/save — this row was stale); v0.0.26 adds Highlight, ink colours, Undo/Redo buttons, status line, tool shortcuts, token-driven layout, fit-scaling for large images (saved full-res), Done saves |
| Global shortcuts | Done | Ctrl+Shift+3 / Ctrl+Shift+4 (N8); rebindable in Settings |

## Weather — macOS Weather

| macOS core feature | State | Note |
|---|---|---|
| Current conditions, forecast | Done | Open-Meteo, no key, configurable locations |
| Hourly forecast, maps, severe alerts | Partial | v0.0.24 hourly: next 24 h from the place's current hour, precip probability, scroll + per-hour feels/wind/humidity/precip detail, offline cache honest. v0.0.34 maps Done: Forecast/Radar views, RainViewer public precipitation tiles (no key) over OpenStreetMap base, centred on the place with marker, frame stepping through the past frames, zoom (weather_radar_zoom/weather_radar_opacity tokens; free radar tiles stop at zoom 7 and are scaled above it), disk tile/frame cache with honest offline state, attribution shown. Severe alerts: real for US places via the National Weather Service (api.weather.gov, no key, cached); remaining Partial reason: no free alert feed covers other regions (Open-Meteo has none) — the app states that instead of faking alerts |
| Global menu | Done | v0.0.12 N5 |

## Store / App Center — macOS App Store

| macOS core feature | State | Note |
|---|---|---|
| Browse the catalogue | Done | The machine's real apt catalogue (89,818 packages) |
| Install / remove with auth | Done | PackageKit + interactive hints; N1 polkit agent autostart makes the auth prompt appear in a real session |
| Installed tab, Updates tab | Done | Installed = .desktop ∩ dpkg; Updates = PackageKit with labelled apt fallback |
| Purchases, Apple ID, ratings | Out | Linux packages are free; no store account exists |
| Global menu | Done | v0.0.12 N5 |

## Files — macOS Finder

| macOS core feature | State | Note |
|---|---|---|
| Icon / list / column / gallery views | Done | Column + gallery added v0.0.8; column-view entries start intra/cross-window drags v0.0.22; scrollbar thumb drag in icon + list views v0.0.65 (list view previously drew no scrollbar; track click page/position unchanged) |
| Copy / move / rename / delete / duplicate | Done | Cut/copy/paste/duplicate/alias, inline rename |
| Get Info, Quick Look, Open With | Done | Quick Look on Space; Open With from the real mime db |
| Tags, favourites, search, sort | Done | |
| Tabs, smart folders, iCloud Drive | Partial | Tabs Done v0.0.25; smart folders Done v0.0.26 (saved searches persisted in files-smart-folders.toml, sidebar section, create/edit/delete GUI + CLI, live results, tab overflow menu, drag-onto-tab move/Alt-copy, Trash-tab drop); hover-spring tab switching Done v0.0.27 (spring_tab_delay_ms token, drop lands in sprung tab's folder); no iCloud (Apple service) |
| Network shares, AirDrop | Out | SMB/NFS browsing is a separate subsystem; AirDrop is Apple-proprietary |
| Drag onto the desktop | Done | v0.0.32: desktop background (root window) is an XDND target into ~/Desktop — plain drag moves, Alt copies, accent highlight + label chip; external X11 text/uri-list sources accepted with their proposed action honoured. No desktop-icon layer (files land in ~/Desktop, visible in Files) |
| Global menu | Done | v0.0.12 N5 |

## System Settings — macOS System Settings

| macOS core feature | State | Note |
|---|---|---|
| Appearance, Dock, Displays, Keyboard, Mouse, Sound, Network, Bluetooth, Battery, Privacy, Lock Screen, Notifications, Spotlight, Users | Done | 18 pages, 47 controls (settings-wiring audit, v0.0.31); every control wired to a real token (wiring audit). v0.0.14: cursor theme picker proven live (root cursor hash changes both ways); text size proven to grow ink on every measured surface  Sidebar scrollbar painted + thumb drag/track click per scrollbar tokens, wheel clamped at both ends, divider drag intact (v0.0.70; was wheel-only, clamped only in draw) |
| Keyboard Shortcuts page | Done | v0.0.12 N8 — configurable global bindings, live re-grab |
| Apple ID, Family, Siri/Apple Intelligence | Out | Apple services; AI features excluded by owner order |
| About <App> dialogs | Done | v0.0.12 N5 — `markhor-settings --about-app <id>` from .desktop data |

## Terminal — macOS Terminal

| macOS core feature | State | Note |
|---|---|---|
| Shell with profiles | Done | xfce4-terminal with Pro/Basic profiles, `%` prompt, "Last login…" greeting (session-scoped) |
| Tabs, split panes | Done | Tabs come free with xfce4-terminal. v0.0.52 live-window split: the default Terminal window runs inside tmux (dedicated -L markhor socket, shipped markhor.tmux.conf) and splits while open — Ctrl+Alt+D side by side, Ctrl+Alt+E stacked (Ctrl+Shift+Right/Down aliases; Ctrl+Shift+D/E tested and never reach tmux through xfce4-terminal/VTE, even with extended-keys; Ctrl+B | / - also work, mouse divider drag, no status bar). New panes open the styled shell in the current pane's directory; closing the window ends its session (destroy-unattached, no orphans, proof-asserted). `--split` / `--split-vertical` pre-split (v0.0.34, also .desktop actions) and Files open-terminal-here land in the same split-capable window; `--plain` / MARKHOR_TERMINAL_NO_TMUX=1 opts out; tmux is a package Recommends and its absence is stated honestly with a single-pane fallback |
| Global menu | Out | xfce4-terminal is a third-party app: the panel shows the standard app menu (About/Hide/Quit) + Window menu for it. Its own internal menus are its own |

## Contacts — macOS Contacts

| macOS core feature | State | Note |
|---|---|---|
| Add / edit / delete, search | Done | vCard store; list scrollbar painted + thumb drag/track click per scrollbar tokens, wheel clamped at both ends (v0.0.73; was wheel-only, clamped only at the top) |
| vCard import / export | Done | GUI + CLI, proven counts; PHOTO embedded base64 folded export + import (TYPE/ENCODING params, data: URI; malformed/oversized ignored, contact kept) since v0.0.51 |
| Photos | Done | v0.0.51: set/change/remove from editor buttons, Card menu and contact context menu (path prompt) or --set-photo/--remove-photo CLI; PNG/JPEG only, magic + decode validated, 2 MiB / 4096 px caps; one file per contact under contact-photos/ (duplicate gets its own copy, delete/replace/remove pruned, no orphans); circular avatar in list rows + detail header, initials fallback for missing/corrupt |
| Groups, CardDAV sync | Partial | Groups Done (GUI create/rename/delete/add/remove/filter existed pre-v0.0.25 — row was stale; v0.0.25 adds CLI --group-* ops, Group menu, pruning); CardDAV sync is out — no account system |
| Global menu | Done | v0.0.12 N5 |

## Stickies — macOS Stickies

| macOS core feature | State | Note |
|---|---|---|
| Persistent desktop notes, colour, drag, delete | Done | Restored at login where left; idle-exit when empty (RSS budget) |
| Fonts / text styling in notes | Done | Per-sticky colour, font family/size, float, collapse (pre-v0.0.33); v0.0.33 adds per-sticky bold/italic/underline (context menu, menubar, Ctrl/Cmd+B/I/U) and opacity levels (100/85/70/55%), all persisted in stickies.json; legacy stores without the new fields load with defaults, legacy translucent bool still honoured |
| Global menu | Done | v0.0.12 N5 |

## Maps — macOS Maps

| macOS core feature | State | Note |
|---|---|---|
| Pan / zoom, search places | Done | OSM tiles (capped cache), Nominatim search, persisted pins |
| Directions / routing | Done | v0.0.21 OSRM directions (live-proven against the real service: route points/km, offline veil + Retry); search cache, favourites/Places, Standard/Satellite |
| Transit directions | Done | v0.0.35: real transit routing via the free no-key Transitous/MOTIS public feed (api.transitous.org, verified live: Berlin Hauptbahnhof → Hackescher Markt S5 itinerary with walk legs, departure times, route polyline on the map); Transit button routes centre → pin, steps panel, disk cache as labelled offline fallback; areas without feed coverage (e.g. Lahore, verified empty itinerary list) state no-coverage honestly instead of faking a route |
| 3D / Flyover, traffic | Out | Apple/Google proprietary data |
| Global menu | Done | v0.0.12 N5 |

## Podcasts — macOS Podcasts

| macOS core feature | State | Note |
|---|---|---|
| Subscribe via RSS, episode list | Done | Tolerant RSS parser, no preloaded feeds; episode-list (v0.0.74), sidebar subscription-list (v0.0.75) and Discover results (v0.0.76) scrollbars painted + thumb drag/track click per scrollbar tokens, wheel clamped at both ends (all were wheel-only, clamped only at the top) |
| Playback with progress resume | Done | ffplay via the music plumbing; seek-bar drag with live preview, commit on release, paused preserved (v0.0.63); volume slider drag the same way + persisted volume, menu Volume Up/Down, CLI --set-volume (v0.0.64 — Podcasts previously had no volume control at all) |
| Directory / search / recommendations | Partial | v0.0.60: Discover directory search via the free no-key iTunes Search API (media=podcast, verified live; real RSS feedUrl per result, entries without one skipped), artwork cached on disk, Subscribe through the existing validated subscribe path (dedupe, disabled Subscribed state), last search disk-cached with fetched-at and labelled offline fallback, CLI --directory-search/--subscribe. Remaining Partial reason: no recommendations/charts (no free no-key source for personalised recommendations; search only, never faked) |
| Global menu | Done | v0.0.12 N5 |

## Voice Memos — macOS Voice Memos

| macOS core feature | State | Note |
|---|---|---|
| Record / list / play / delete | Done | Wired for machines with a mic; honest "No microphone found" state where there is none (device probe is a real ffmpeg capture attempt) |
| Waveform editing, transcription | Partial | v0.0.35 waveform trim editing Done: Trim mode with draggable start/end handles on the waveform (outside-selection bars dimmed, time range label), Save Copy (keep-both naming) or Replace (original backed up to memos/.trim-backups, Undo Trim restores it), via ffmpeg (already a package Recommends; refused honestly when absent), CLI --trim/--undo-trim. Remaining Partial reason: transcription needs a speech stack — still out of scope, not faked |
| iCloud sync | Out | Apple service |
| Global menu | Done | v0.0.12 N5 |

## Font Book — macOS Font Book

| macOS core feature | State | Note |
|---|---|---|
| Browse families / styles, preview | Done | fontconfig, pangram preview at 12/18/24/36/48 px |
| Install / remove / validate fonts | Done | v0.0.25: content validation (magic bytes + fc-query) before install into ~/.local/share/fonts, corrupt files rejected and never copied, user-font-only removal, fc-cache refresh, GUI Validate + CLI --validate/--install/--remove/--list with honest exit codes (install/remove GUI existed pre-v0.0.25, validation was extension-only) |
| Global menu | Done | v0.0.12 N5 (Help only — a read-only browser has no File actions) |

## Player — macOS TV / QuickTime Player

| macOS core feature | State | Note |
|---|---|---|
| Video playback, open / play / pause / stop / seek | Done | ONE integrated window (2026-12-24 owner verdict): video stage embedded in the Player window (mpv `--wid --vo=gpu,x11`, OSC/bindings off — explicit VO list, default-VO fallback loses embedding where GPU init fails, measured mpv 0.37/Xvfb 2026-12-26; ffplay window held UNMAPPED pre-map by markhor-wm via _MARKHOR_ADOPT_WINDOW=[pid, player] then adopted by _NET_WM_PID reparent — ffplay ignores SDL_WINDOWID/SDL_VIDEO_WINDOW_POS, measured; never visible separately on Markhor, brief flash still possible under a foreign WM), all controls in-window: play/pause, seek bar + clock, volume/mute, fullscreen (EWMH on the Player window, control bar retained), open file/URL, playlist/recents/chapters; stage click = pause, double-click = fullscreen, Space/K, arrows/J/L seek, M mute, F fullscreen, Esc exits. mpv when present (JSON IPC position/duration AND live pause/seek/volume/mute/speed/subtitle on the running process, no restart — proof asserts same pid + IPC acks), else ffplay (no control channel: SIGSTOP pause, seek/volume/speed/subtitle restart in place, documented fallback); seek-bar drag with live preview, commit on release, paused preserved; volume slider drag the same way. Proof: scripts/player-integrated-proof.sh (real comp-off session, window-tree + click/key/fullscreen/resize checks) |
| Subtitles, chapters, AirPlay | Partial | Subtitle detection/selection Done (ffprobe track list, in-window + menu selection; embedded tracks via mpv when present (per-type --sid, v0.0.57; mpv in package Recommends), .srt sidecar burned via ffplay otherwise). Chapters Done v0.0.33: real ffprobe chapter list (titled, untitled falls back to "Chapter N"), click-to-seek, prev/next chapter, seek-bar ticks, honest "No chapters in this file", CLI --chapters. Remaining Partial reason: AirPlay is Apple-proprietary |
| Global menu | Done | v0.0.12 N5 |

## Gaps closed in v0.0.12 (feasible rows)

- Global menus for every app (N5) — was the largest missing row across all apps.
- Configurable global shortcuts (N8) — was missing for every action.
- Store auth in a real session (N1) — was the Store's blocking gap.
- Dock alignment (N2), launcher correctness (N3), first-party icons (N4),
  Mission Control completion (N6) — all closed in this release.

## Gaps closed in v0.0.13 (item O)

- Simulated hardware on the VPS (battery / Wi-Fi / Bluetooth / sound /
  brightness) — not a matrix row itself, but it lets the VPS trial
  exercise the Settings pages and tiles the owner will use on real
  hardware. Every simulated source is labelled as simulated.

## Gaps closed in v0.0.14 (owner playtest items P1–P10)

- Dock context menus + Keep in Dock pinning (P7) — the Dock had no
  matrix row (it is a shell component, not an app); the capability is
  now proven: per-item menu, Options submenu, toggle + dock.toml
  persistence.
- One menu at a time (P8) — menu epoch + pointer grab, click-away and
  Esc close, visually proven with exactly one menu card in the shot.
- Launcher creation (P5) — Create Launcher editor writes a real
  .desktop; Spotlight finds and launches it. (No macOS counterpart
  row; the capability is the Finder "make alias" / Launchpad
  equivalent for Markhor.)
- Mac-style icon remap (P6) — proven across 7 Launchpad cells;
  first-party icons optically centred (P9, 21/21).
- Cursor theme switching (P4) — proven live by root-cursor hash.
- Text size (P2) — proven by measured ink growth per surface.
- Comp-off black boxes (P1) — frame corner shapes, popup margins,
  and the Dock hover label (map-before-present) all pixel-proven.

## Remaining gaps with no reason — none

Every row above carries Done, Partial with a named sub-feature, Missing
with a reason, or Out with a reason. If a future pass finds a row that
is none of those, the release is not done.


## Gaps closed in v0.0.16 (full visual re-audit, 107 captures light+dark)

See docs/MACOS-STUDY-V2.md § v0.0.16 for the audit table
(A1-A16: found / fixed / deferred with reasons). Headline
closures: compositor damage-erasure black bands + Dock slab,
context menus ignoring appearance changes, Store black
first paint + row-refresh lag, widget occlusion comp-off,
Trash contrast, banner truncation, empty-state "?" tiles,
Control Center / Settings-sidebar truncation.

## Gaps closed in v0.0.17 (owner: "applications too basic/minimal")

Audit finding: several Finder features existed only in a context
menu, with a 4-item menu bar and almost no keyboard shortcuts —
undiscoverable counts as missing. Every app now publishes a full
menu set (panel owns App/Window; apps publish File/Edit/View/
app-specific/Help, all wired), context menus, and Cmd(=Super or
Ctrl) shortcuts; Edit Undo/Redo/Cut/Copy/Paste/Select All work in
text fields.

| App | Now Done (proof-asserted on disk/state) | Deferred with reason |
|---|---|---|
| Files | Multi-select (toggle/range/all), full File/Edit/View/Go menus + shortcuts, Get Info (recursive size, perms rwx+octal, owner:group, Copy Path, Open With default chooser → mimeapps.list honoured by Open), Open With submenu + Other…, Open Terminal Here, Copy/Cut/Paste (incl. paste-into-folder, keep-both, progress+cancel >20MB/>50 files), Duplicate, Alias, Compress zip / Extract, Copy Path, Trash/Put Back/Empty+Delete confirmations, Undo stack, List view + sort/group, Go to Folder, Connect to Server (gio), sidebar Favourites/Locations+mounts/Tags, search scope, Quick Look text/image/PDF, intra-window drag-drop, cross-window XDND v5 source+target (copy default, Ctrl/Super move, Alt copy, external text/uri-list + gnome-copied-files accepted, drag ghost + drop highlight) — v0.0.21; folder tabs (v0.0.25); smart folders + tab overflow + drag-onto-tab (v0.0.26), hover-spring tab switching (v0.0.27) | Real gio mount/eject untested (no server/removable in Xvfb); XDND INCR transfers refused; desktop drop target Done v0.0.32 (no desktop-icon layer by design) |
| Notes | Folders + nested subfolders (v0.0.23), pin, full search, Markdown formatting+checklists, tables + inline images (v0.0.33), export .md/.txt, Recently Deleted, word count, sort | Locked notes; attachments are path-referenced images, not embedded copies |
| Calendar | Day/Week/Month/Year, all-day + spans, event editor, recurrence+until, alarms firing markhor-notify with app closed via session checker (v0.0.23), coloured calendars+visibility, search, ICS RRULE/VALARM | Timezones, invitees, per-occurrence exceptions |
| Reminders | Real coloured lists CRUD, due date+time, priority, flag, notes, search, smart views, overdue highlight, subtasks/tags/repeat (v0.0.22) | Location reminders (no location service) |
| Contacts | Groups (GUI + CLI --group-* v0.0.25), all fields (4 phones/emails in editor since v0.0.50, 5th+ preserved, address, birthday), photos (v0.0.51: PNG/JPEG validated by magic+decode, per-contact files beside contacts.json, circular avatars in list + detail with initials fallback, Add/Change/Remove in editor/Card/context menus + --set-photo/--remove-photo CLI, vCard PHOTO embedded folded round-trip), search, delete confirm, duplicate, vCard import/export, sort | CardDAV sync (no account system) |
| Stickies | Colours, float-on-top, font size/family, bold/italic/underline + opacity levels per sticky (v0.0.33), translucency token, collapse, export/print-to-file, persistence | — |
| Music | Songs/Albums/Artists, search, shuffle/repeat, queue/Up Next, playlists CRUD, delete-from-library, reveal | — |
| Photos | Albums, favourites, import, slideshow, rotate in place, info, search, zoom, delete-to-Trash, Edit panel (rotate/crop-aspect/brightness/contrast/grayscale + backup/Revert, v0.0.24; free-form crop handles, adjustment sliders, per-photo history + snapshot Undo, v0.0.26; live adjustment preview v0.0.27; live rotate/crop preview v0.0.30); v0.0.160: every line bounded (no plain draw_text left), viewer back/count/Zoom and grid header shift for measured labels at font_size 17; v0.0.161: Edit panel widens for measured Rotate labels + crop reflows 3→2→1 per row (narrow caps/stacks), sidebar footer stacks when measured columns exceed the sidebar, caption cell pitch grows at large text; v0.0.162: Edit panel compact/tight pitch tiers when controls + History hint would not fit (narrow + font_size 17 + Info open), hint visible, no control clipped | History/backup follow file identity since v0.0.32 (rename/move/copy); a copy edited elsewhere before Photos records it is a different photo |
| Podcasts | Discover directory search + subscribe (v0.0.60), refresh, episode search, seek, speed, download/delete, mark played | Recommendations/charts (no free source) |
| Voice Memos | Rename, export, waveform, search, parec recording path, honest no-mic state | Real recording untested (no mic on build box) |
| Player | Single integrated window: embedded video stage + in-window play/pause, seek bar/clock, volume/mute, fullscreen, open file/URL, playlist, recents, speed, subtitle detection/selection (embedded via mpv per-type --sid, live IPC controls incl. sid; mpv in Recommends), chapters list + click-to-seek + prev/next, Playlist/Recent/Chapters wheel scrolling + scrollbar + chapter auto-follow, scrollbar thumb drag + track click in all three columns | Without mpv, ffplay shows an external .srt sidecar only (embedded selection needs the recommended mpv); on Markhor ffplay's window is held unmapped by the WM and adopted pre-map (never visible separately; proof: was_mapped=false + WM_ADOPT_HOLD on every restart); under a foreign WM a brief separate-window flash remains possible (ffplay has no embed/hide flag) |
| Preview | Thumbnail sidebar, page field, PDF search, annotate/crop/export-PDF, print fallback, rotate right/left saved to file (v0.0.24 images; v0.0.34 PDF current page saved into the document) | Encrypted/signed PDFs refuse rotation honestly; print needs CUPS queue |
| Screenshot | Region/window/full, timer, clipboard copy, persisted options, annotate pen/highlight/rect/arrow/text + undo/redo + ink colours + fit-scaling (v0.0.26), wrapping annotate toolbar below 809px (v0.0.27) | — |
| Fonts | Search, collections, editable preview+size, install/remove user fonts, content validation (magic+fc-query) GUI+CLI (v0.0.25), info | WOFF/WOFF2 rejected (fontconfig cannot use them) |
| Store | Detail page, sort, search count/clear, refresh, PackageKit progress+cancel, retry, row-lag fix | App screenshots (no AppStream source); progress/cancel not live-exercised (no system bus in sandbox) |
| Calculator | Scientific mode, memory, persistent clickable history, copy/paste, unit + currency conversion (v0.0.23), PKR via ECB + open.er-api merge (v0.0.50) | — |
| Clock | World clock search+day/night, alarms repeat/sound/snooze, stopwatch laps, timer presets+persisted | Alarm sounds absent on some boxes → notification-only |
| Weather | 10-day, hourly next-24h with precip probability + detail (v0.0.24), °C/°F, reorder, geocode list, details grid, offline retry, precipitation radar map + frame stepping (v0.0.34), NWS severe alerts for US places (v0.0.34); v0.0.157: every line bounded (no plain draw_text left), detail cards yield/shrink for the hero label at large text sizes; v0.0.160: header buttons + daily rows size to measured labels at font_size 17 (Forecast 111, day column 126, temps 142, pitch 27); v0.0.161: hourly/Next-24 strip chain + Add-location block derive from font tokens (no overlap at font_size 17, defaults exact) | Severe alerts outside US coverage (no free feed) |
| Maps | Favourites+Places, Standard/Satellite, OSRM directions, search cache, keyboard pan/zoom, copy coordinates, live OSM tiles + Nominatim + OSRM proven against real services, offline veil + Retry (v0.0.21) | No location source |
| Settings | Search, General/Wallpaper/Screen Saver/Focus/Printers/Date&Time/Language/Software Update/Storage pages, all wired or honestly info-only; v0.0.152: all 27 sidebar glyphs vendored+unique (audit-glyphs gate), CC tile padding tokenised; v0.0.153: WM work area reserves Dock band, spacing token pass, Settings content scroll; v0.0.154: Accessibility page (Reduce Transparency/Increase Contrast/Differentiate Without Colour tokens wired, mirrors for motion/cursor/text/mode); v0.0.155: Login Items (XDG autostart toggles), Default Apps (mimeapps.list picker), Privacy per-app notification switches; v0.0.156: Control Center modules page (control.toml show_<id>, reorder deferred); v0.0.158: Theme Editor page (32 pages, wiring controls=68) — every colour token (palette/hex/RGB sliders, surface opacity), 35 geometry sliders, positioning mirrors, presets apply/save/export/import with validation + revert/reset, all writing theme.toml/metrics.toml live; docs/CUSTOMISATION.md (159 metrics tokens generated from code, guide-check gate) + 4 shipped presets in assets/themes/; v0.0.159: balanced spacing system — canonical row pitches dense 24/list 30/sidebar 32/comfortable 38/two-line 46/large 54/card 64/form 48 as tokens across all apps+shell (48 pitch fns, audit-spacing gate), Theme Editor 45 sliders; v0.0.160: every line bounded (no plain draw_text left), switch/slider/stepper columns shift for canonical labels at font_size 17, shortcut rows single-column (default-size overlap defect); v0.0.161: full-width lines wider than the content column word-wrap with rows below shifting (Keyboard notes/About/Position/Launchpad); v0.0.162: Auto-hide delay value box and Scrolling segmented buttons size/stack/wrap from measured labels at font_size 17, About-app dialog grows for the full .desktop comment (screen/Dock-bounded, wheel-scrolled viewport beyond the cap); v0.0.180: content card is the scroll viewport (grouped_card_top 48->16, heading rests card_padding below card top, bands clip paint+hits to card, Theme Editor sliders from frame metrics snapshot — no escaped/duplicated rows mid-scroll), Dock restacks above maximised/fullscreen clients (WM layout + 400ms Dock self-restack below ABOVE shell overlays), Dock icon+dot group centred in card (dock_dot_row_height token, guide 169 tokens) | Language info-only (no consumer token); Printers read-only without CUPS |
| Terminal | Open-here from Files (cwd asserted, same split-capable window since v0.0.52); profiles/tabs/find are xfce4-terminal's, session-styled; live-window split panes Ctrl+Alt+D/E via tmux engine (v0.0.52; pre-split `--split` since v0.0.34) | Native terminal app not built (documented earlier); new xfce4-terminal tabs are plain shells, not split-capable |

## v0.0.19 (R3/R4 interaction + consistency)

Entrance motion on popovers/Spotlight/Control Center/banners/
menus with split MotionKind duration tokens (Reduce Motion
instant); appkit hover/pressed/disabled/focus states +
HoverTracker + release activation + I-beam + caret blink;
radius/type/spacing role token scales (radius literals
108->7); genie to Dock icon; traffic-light hover glyphs;
Maps loading veil. Deferred: Tab traversal, divider/drag/
busy cursors, per-app sidebar-width literals. Idle PSS
59.9 MB (heap-trim extended to panel/dock/widgets/notify/
launcher). Proof: scripts/v019-proof.sh V019_PROOF_OK.

## v0.0.21 (XDND + Maps live proof)

Cross-window XDND v5 in Files (source and target; copy by
default, Ctrl/Super = move, Alt = explicit copy; external
X11 text/uri-list drops accepted) and Maps live services
proven end-to-end (OSM tiles, Nominatim search, OSRM
directions; offline veil + Retry). Proof:
scripts/v021-proof.sh V021_PROOF_OK. Remaining deferred:
simulated-hardware boot persistence (owner reboot), VPS
kernel update (owner decision), plus the per-app items in
the v0.0.17 table above.

## v0.0.22 (column drag, Calendar all-day/Year, Reminders depth)

Files column-view drag start (intra-window move/Alt-copy,
cross-window XDND copy/Ctrl-move/Alt-copy, plain click still
navigates); Calendar all-day events + Year view (ICS
VALUE=DATE exclusive-DTEND round-trip); Reminders subtasks,
tags (filter/search) and repeat (daily/weekly/monthly/yearly
+ every-N, reschedule on completion, markhor-notify firing).
Proof: scripts/v022-proof.sh V022_PROOF_OK. Remaining
deferred: simulated-hardware boot persistence (owner
reboot), VPS kernel update (owner decision), XDND INCR /
synchronous large-copy limit, no desktop drop target, plus
the per-app Partial/Missing rows above.

## v0.0.24 (Preview rotate-save, Photos editing, Weather hourly)

Audit first: all three rows were stale-partial — Preview GUI
rotate was view-only (CLI saved PNG bytes over any extension),
Photos had rotate only (same format bug), Weather hourly was a
10-hour temperature strip indexed by local hour. Shipped:
format-preserving shared image-edit helper (markhor-appkit), Preview
Rotate Right/Left saving to file, Photos Edit panel with
backup/Revert, Weather 24-hour forecast from the place's current
hour with precipitation probability and per-hour detail.
Proof: scripts/v024-proof.sh V024_PROOF_OK. Remaining deferred:
simulated-hardware boot persistence (owner reboot), VPS kernel
update (owner decision), XDND INCR / synchronous large-copy
limit, no desktop drop target, plus per-app rows above.

## v0.0.25 (Files tabs, Contacts groups CLI, Font Book validation)

Audit first: Files tabs were genuinely missing; Contacts groups
and Font install/remove already existed (detailed rows stale).
Real gaps shipped: Finder-grade Files tabs with persistence;
Contacts CLI group management + Group menu + stale-member
pruning + import membership transfer; Font Book content
validation (magic bytes + fc-query, corrupt files never copied),
CLI --validate/--list and honest exit codes, system-font removal
refused. Proof: scripts/v025-proof.sh V025_PROOF_OK. Remaining
deferred: simulated-hardware boot persistence (owner reboot),
VPS kernel update (owner decision), XDND INCR / synchronous
large-copy limit, no desktop drop target, Files smart folders,
plus per-app rows above.

## v0.0.26 (Files smart folders, Screenshot annotate, Photos editing)

Audit first: the Screenshot annotate row was stale — the
interactive annotator already existed; Highlight, token-driven
layout, large-image fit-scaling, Undo/Redo buttons and
Done-saves are the new parts. Files smart folders + tab
overflow menu + drag-onto-tab and Photos free-form crop +
adjustment sliders + per-photo edit history (snapshot Undo,
cap 10, Revert preserved) were genuinely missing and shipped.
Proof: scripts/v026-proof.sh V026_PROOF_OK. Remaining
deferred: simulated-hardware boot persistence (owner reboot),
VPS kernel update (owner decision), XDND INCR / synchronous
large-copy limit, no desktop drop target, hover-spring tab
switching, Photos live adjustment preview, plus per-app rows
above.

## v0.0.27 (Files hover-spring tabs, Photos live preview, annotate toolbar wrap)

The three deferred items named in v0.0.26, all genuinely
missing on audit. Shipped: hover-spring tab switching
(spring_tab_delay_ms token, 600ms default; quick
drag-onto-tab unchanged); Photos live brightness/contrast/
grayscale preview on the cached preview-scale surface with
ImageMagick-matching maths (non-destructive until Apply,
panel close reverts the display; rotate/crop still preview
via overlay only); annotate toolbar wraps to extra rows
below the 809px one-row width (canvas pushed down, hit
geometry from the same pure placement function, unit-tested
non-overlapping 240-1280px). Proof: scripts/v027-proof.sh
V027_PROOF_OK. Remaining deferred: simulated-hardware boot
persistence (owner reboot), VPS kernel update (owner
decision), XDND INCR / synchronous large-copy limit, no
desktop drop target, plus per-app rows above.

## v0.0.28–v0.0.31 (performance + owner playtest polish)

Remote performance profile + region-limited repaint
(v0.0.28–v0.0.30: Settings Performance Auto/Full/Reduced,
changed-block present for Files scroll, Launchpad search,
Mission Control, Spotlight typing, Control Center; Photos
live rotate/crop preview). v0.0.31 owner defect list: 11 pt
type system with row/selection padding tokens, symmetric
Dock spacing, Launchpad hides Dock, Files multi-select Get
Info, icon toolbars. Proofs: scripts/v028-proof.sh …
scripts/v031-proof.sh. Remaining deferred then: no desktop
drop target, Photos history keyed by path — both closed in
v0.0.32 below.

## v0.0.32 (desktop drop target, Photos history identity, matrix sweep)

Shipped: (1) Desktop drop target — the root window
advertises XdndAware; dragging files from Files onto the
desktop background moves them into ~/Desktop (Alt copies)
with a token-driven accent highlight frame + label chip
(desktop_drop_border_px / desktop_drop_fill_alpha), stacked
below all windows; external X11 XDND text/uri-list sources
are accepted with their proposed copy/move honoured
(deleting originals after a reported move remains the
source's XDND duty). (2) Photos edit history + revert
backup keyed by file identity (device+inode primary,
SHA-256 content + legacy-path aliases recorded after every
edit/undo/revert): history survives rename, move, copy and
cross-filesystem move of the recorded bytes, and in-place
external edits; legacy v1 path-keyed stores migrate to v2
on first lookup. A copy edited elsewhere before Photos
records it, and inode reuse after deletion, are the named
limits. (3) This matrix: stale rows corrected where
STATUS/proof/code evidence shipped work (Maps directions,
Settings 47 controls, Player subtitles, Preview annotation,
Terminal split-panes contradiction); genuine Partial/Missing
rows left named (Weather maps/alerts, Transit, Notes rich
text, Voice Memos transcription, Stickies styling, Reminders
location, Photos face/object search, Player chapters).
Proof: scripts/v032-proof.sh V032_PROOF_OK. Remaining
deferred: simulated-hardware boot persistence (owner
reboot), VPS kernel update (owner decision), XDND INCR /
synchronous large-copy limit, plus the per-app rows above.

## v0.0.33 (Player chapters, Notes tables+images, Stickies styling)

Audit first: two of the three named rows were stale-partial —
Notes already rendered bold/italic/headings/bullets/checklists
from Markdown and Stickies already had per-sticky colour, font
family/size and boolean translucency. Shipped the genuine
remainders: (1) Player chapters from real ffprobe metadata
(list, click-to-seek, prev/next, seek-bar ticks, honest empty
state, --chapters CLI); (2) Notes tables (grid with header,
zebra, alignment; Table toolbar insert) and inline images
(rendered scaled with caption, missing-file placeholder),
persisted as Markdown in the .md; (3) Stickies per-sticky
bold/italic/underline + opacity levels (100/85/70/55%),
persisted, legacy stores load with defaults. Proof:
scripts/v033-proof.sh V033_PROOF_OK. Remaining named
Partial/Missing rows: Weather maps/alerts, Transit, Voice
Memos transcription, Reminders location, Photos face/object
search, Preview PDF-rotate-save, Terminal split panes,
Contacts CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.34 (Preview PDF rotate-save, Weather radar + alerts, Terminal split panes)

Audit first: all three rows were genuine. (1) Preview PDF
rotate now persists: current page /Rotate written by
incremental update (no qpdf/pikepdf dependency — neither is in
the install; the parser handles xref tables, xref streams
with PNG predictors, and page dicts in object streams;
inherited /Rotate is the starting point; encrypted and signed
PDFs are refused with the reason). Page-render cache key now
includes size+mtime so a saved rotation re-renders. (2)
Weather radar: RainViewer verified live from the sandbox
(frame index + tiles), OSM base tiles, both cached; the free
radar tiles stop at zoom 7 (verified "Zoom Level Not
Supported" image at zoom 8) and are scaled above it. Alerts
are real where a free feed exists — NWS for US places — and
named no-feed elsewhere; nothing faked. (3) Terminal split
panes via tmux (present in sandbox, added to package
Recommends), opt-in `--split`/`--split-vertical` + .desktop
actions; XDND INCR was left alone as the riskier item. Proof:
scripts/v034-proof.sh V034_PROOF_OK. Remaining named
Partial/Missing rows: Weather alerts outside the US, Transit,
Voice Memos transcription, Reminders location, Photos
face/object search, Terminal live-window split, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.35 (Voice Memos trim, Maps transit, XDND INCR)

Audit first: all three rows were genuine. (1) Voice Memos
waveform trim: draggable start/end selection on the waveform,
Save Copy / Replace with undo backup, via ffmpeg (already a
package Recommends; honest refusal without it); transcription
stays named out-of-scope. (2) Maps transit: Transitous/MOTIS
public feed verified live from the sandbox before building
(Berlin itinerary with real S-Bahn legs; Lahore returns an
empty itinerary list = no coverage, stated honestly); disk
cache is a labelled offline fallback only. (3) XDND INCR
incremental selection transfer both directions: Files and the
desktop target assemble chunked payloads (16 MiB cap), Files
as source serves payloads over 64 KiB via INCR in 32 KiB
chunks; proven live with 1,200-file payloads (~138 KiB) from
an external source to the desktop and from a Files drag to an
external target. Proof: scripts/v035-proof.sh V035_PROOF_OK.
Remaining named Partial/Missing rows: Weather alerts outside
the US, Voice Memos transcription, Reminders location, Photos
face/object search, Terminal live-window split, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.52 (Terminal live-window split)

Audit first: the Partial was genuine (default window was plain
xfce4-terminal; splits opt-in at launch; Files open-here also
bypassed markhor-terminal). The default Terminal window now runs
inside tmux on a dedicated socket and splits live with
Ctrl+Alt+D / Ctrl+Alt+E (Ctrl+Shift+D/E tested first — they
never reach tmux through xfce4-terminal/VTE, even with
extended-keys — so the shipped chords are the proven ones;
Ctrl+Shift+Right/Down aliases also proven). Closing the window
ends its session with no orphans; --plain opts out; tmux-absent
fallback is honest. Proof: scripts/v052-proof.sh V052_PROOF_OK.
Remaining named Partial/Missing rows: Weather alerts outside
the US, Voice Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files iCloud, Player
AirPlay (proprietary).

## v0.0.54 (Terminal tabs + menubar; profile actually applied)

Audit first: both v0.0.52 deferred items genuine, menubar
worse than stated — xfce4-terminal >= 1.1 reads xfconf, not
terminalrc (and the template key/header were wrong), so the
whole profile never applied and new tabs were plain shells.
Profile now applies via xfconf (merged XML + live sets) and a
corrected terminalrc; Ctrl+Shift+T tabs run the same
split-capable shell (--tab-shell, dedicated tmux socket,
destroy-unattached, --plain tabs stay plain); menubar hidden
by default (terminal.toml show_menubar + Settings switch);
menu bar names the window "Terminal" (StartupWMClass).
Proof: scripts/v054-proof.sh V054_PROOF_OK. Regression sweep
v036-v053 + perf-suite: 21 pass; comp-repaint/v045/v048 fail
identically on the v0.0.53 baseline in this sandbox (named in
STATUS.md). Remaining named Partial/Missing rows: Weather
alerts outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.58 (comp-on resize presents, field truncation)

No matrix row changed state. Two shared-layer defects
closed: comp-on window resize presented 178.5-189.0 Mpx
per scripted drag (markhor-wm 161.9: whole-frame forced
presents + full-surface corner/shape masks + full-surface
shadow at every size step) — now 21.0-22.0 Mpx, the
comp-off band, via strip-clipped frame presents, GC-filled
masks with corner-only presents, and a downscaled shadow
upscaled by the XRender transform. Unfocused text fields
that overflow now middle-ellipsise instead of hard-
clipping the head (Player path field in the v0.0.57
shots). Proof: scripts/v058-proof.sh V058_PROOF_OK.
Remaining named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos transcription,
Reminders location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.59 (app resize block-diff; bit-gravity root cause)

No matrix row changed state. The v0.0.58 deferred item
(Files/other apps full-present per resize step) closed:
app windows had default ForgetGravity bit-gravity, so the
server discarded contents and exposed the whole window at
every resize step. NorthWestGravity in markhor-x11's window
helpers + redraw on ConfigureNotify size change +
region-aware Scene::note_expose in every resizable app;
the block-diff baseline now survives a pure resize.
Measured shrink+grow-back drags: light/comp-on total
11.4 Mpx (Files 4.4), dark/comp-off total 4.0 Mpx (Files
1.7); fresh-window pixel identity diff_px=0 both modes.
Proof: scripts/v059-proof.sh V059_PROOF_OK. Remaining
named Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.60 (Podcasts Discover directory search)

Podcasts "Directory / search / recommendations" Out ->
Partial: Discover search over the free no-key iTunes Search
API (media=podcast; verified live from sandbox and VPS,
23 results for "history", 2 entries without feedUrl
skipped), artwork disk-cached, Subscribe via the existing
validated subscribe path with dedupe, last search cached
with fetched-at + labelled offline fallback, CLI
--directory-search/--subscribe. Recommendations/charts
remain out (no free no-key source; never faked). Proof:
scripts/v060-proof.sh V060_PROOF_OK (fixture server +
LIVE_DIRECTORY_OK). Remaining named Partial/Missing rows
otherwise unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.64 (volume sliders: Music, Podcasts, Player)

Audit: Music/Player volume was +/-10 step buttons only;
Podcasts had no volume control at all. All three now
have the shared token-width volume slider (drag, live
preview, commit on release, paused preserved); Podcasts
gains persisted volume, ffplay -volume, menu Volume
Up/Down and CLI --set-volume. Proof:
scripts/v064-proof.sh V064_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.67 (Notification Center scrollbar thumb drag)

No matrix row changed state (the Center has no row; it is
shell, not an ecosystem app). Audit: the Center painted a
scrollbar thumb but the thumb could not be grabbed and
the track did not respond — the only painted-scrollbar
surface left without drag wiring after Files/Photos
(v0.0.65) and Player (v0.0.66). Now: shared appkit
scrollbar math in row units, one geometry helper for
paint + hit-test, grab offset preserved, 1:1 live scroll,
track click pages/jumps per scrollbar_click, only while
the scrollbar is shown (scrollbar_visibility). Proof:
scripts/v067-proof.sh V067_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.68 (Music main-list scrollbar)

Audit: the Music track/group list scrolled by wheel only —
no scrollbar was painted at all (unlike Files/Photos
v0.0.65, Player v0.0.66, Notification Center v0.0.67) and
the wheel offset was unbounded, so scrolling down past the
end left a blank list. Now: thumb painted per
scrollbar_visibility, shared appkit scrollbar math in row
units, one geometry helper for paint + hit-test, grab
offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click, wheel clamped at both
ends. Proof: scripts/v068-proof.sh V068_PROOF_OK.
Remaining named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos transcription,
Reminders location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.69 (Music sidebar scrollbar)

Audit: the sidebar wheel offset scroll_sub was dead —
incremented unbounded on wheel but never read by
painting, so with more playlists than fit, rows painted
over the playlist form/buttons and the rest were
unreachable. Now: the playlist section scrolls in row
units, thumb painted per scrollbar_visibility, shared
appkit scrollbar math, one geometry helper for paint +
hit-test, grab offset preserved, 1:1 live scroll, track
click pages/jumps per scrollbar_click, wheel clamped at
both ends. Proof: scripts/v069-proof.sh V069_PROOF_OK.
Remaining named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos transcription,
Reminders location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.70 (Settings sidebar scrollbar)

Audit: the Settings sidebar offset was wheel-only
(ButtonPress detail 4/5, +-60, clamped only in draw)
with no painted thumb, no thumb drag and no track
click — even though Settings itself exposes the
scrollbar_visibility / scrollbar_click tokens. Now:
thumb painted per scrollbar_visibility, shared appkit
scrollbar math in pixel units, one geometry helper for
paint + hit-test, grab offset preserved, 1:1 live
scroll, track click pages/jumps per scrollbar_click
checked before row hits and the divider drag, wheel
clamped at both ends. Proof: scripts/v070-proof.sh
V070_PROOF_OK. Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.71 (Notes list scrollbar)

Audit: the Notes list offset was wheel-only
(ButtonPress detail 4/5, +-3 rows, clamped only at
the top — wheeling down ran past the end into a blank
list) with no painted thumb, no thumb drag and no
track click. Now: thumb painted per
scrollbar_visibility, shared appkit scrollbar math in
row units, one geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before note
row hits, wheel clamped at both ends. Proof:
scripts/v071-proof.sh V071_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.72 (Reminders list scrollbar)

Audit: the Reminders main list offset was wheel-only
(ButtonPress detail 4/5, +-3 rows, clamped only at
the top — wheeling down ran past the end into a blank
list, and the sidebar boundary was a literal 252)
with no painted thumb, no thumb drag and no track
click. Now: thumb painted per
scrollbar_visibility, shared appkit scrollbar math in
row units, one geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before
reminder row hits, wheel clamped at both ends. Proof:
scripts/v072-proof.sh V072_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.73 (Contacts list scrollbar)

Audit: the Contacts sidebar list offset was wheel-only
(ButtonPress detail 4/5, +-3 rows, clamped only at
the top — wheeling down ran past the end into a blank
list, and the sidebar boundary was a literal 292)
with no painted thumb, no thumb drag and no track
click. Now: thumb painted per
scrollbar_visibility, shared appkit scrollbar math in
row units, one geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before
contact row hits, wheel clamped at both ends. Proof:
scripts/v073-proof.sh V073_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.74 (Podcasts episode list scrollbar)

Audit: the Podcasts episode list offset was wheel-only
(ButtonPress detail 4/5, +-3 rows, clamped only at
the top — wheeling down ran past the end into a blank
list) with no painted thumb, no thumb drag and no
track click. Now: thumb painted per
scrollbar_visibility, shared appkit scrollbar math in
row units, one geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before
episode row hits, wheel clamped at both ends. Proof:
scripts/v074-proof.sh V074_PROOF_OK. Remaining named
Partial/Missing rows unchanged: Weather alerts outside
the US, Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.77 (Fonts family-list scrollbar)

Audit: the Fonts family list offset was wheel-only
(ButtonPress detail 4/5, +-3 rows, clamped only at
the top — wheeling down ran past the end, draw()
clamped the painted start but the offset itself kept
growing, and the wheel scrolled the list from
anywhere in the window, preview pane included) with
no painted thumb, no thumb drag and no track click.
Now: thumb painted per scrollbar_visibility, shared
appkit scrollbar math in row units, one geometry
helper for paint + hit-test, grab offset preserved,
1:1 live scroll, track click pages/jumps per
scrollbar_click checked before family row hits,
wheel over the sidebar only, clamped at both ends;
keyboard follow uses the real visible row count
(was a literal 10). Proof: scripts/v077-proof.sh
V077_PROOF_OK. Remaining wheel-only lists, named:
Voice Memos (sidebar + main), Store. Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.78 (Voice Memos memo-list scrollbar)

Audit: Voice Memos has no sidebar — the wheel
handler split on x<250 into a scroll_sub offset
that nothing ever painted (dead zone over the left
of the window), while the memo list offset was
wheel-only (+-3 rows, clamped only at the top —
wheeling down ran past the end) with no painted
thumb, no thumb drag and no track click. Now:
thumb painted per scrollbar_visibility, shared
appkit scrollbar math in row units, one geometry
helper for paint + hit-test, grab offset preserved,
1:1 live scroll, track click pages/jumps per
scrollbar_click checked before memo row and
Play/Delete hits, wheel anywhere over the list
(dead zone removed), clamped at both ends; painter
takes exactly the visible-row count so rows never
paint over the waveform node. Proof:
scripts/v078-proof.sh V078_PROOF_OK. Remaining
wheel-only lists, named: Store. Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.79 (Store list scrollbar)

Audit: the Store's shared pixel scroll offset
(Browse catalogue / Installed / Updates) was
wheel-only — wheel anywhere in the window (toolbar,
sidebar, detail page included), clamped only at the
top in the handler (the offset accumulated past the
end), no painted thumb, no thumb drag, no track
click. Worse, the three row painters used the
absolute row index for the row's y after
enumerate().skip(scroll/52), so scrolling down
pushed rows DOWN the window, leaving a growing
blank gap at the list top; and the partial row at a
pixel offset painted over the toolbar/detail pane.
Now: thumb painted per scrollbar_visibility, shared
appkit scrollbar math in pixel units, one geometry
helper for paint + hit-test across the three tabs,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before
row/button hits, wheel over the list only, clamped
at both ends, row y from the viewport position,
rows clipped to the list viewport. Proof:
scripts/v079-proof.sh V079_PROOF_OK over the real
89,820-package catalogue. Remaining named: Browse
category sidebar still truncates at the fold (next
in this pattern). Remaining named Partial/Missing
rows unchanged: Weather alerts outside the US,
Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.80 (Store category sidebar scrollbar)

Audit: the Browse category list (~142 apt sections)
was painted from y=144 at a 31 px pitch and truncated
at the fold — 15 rows reachable in a 620 px window,
the rest unreachable by any means (no offset, no
wheel, no thumb). Now: the sidebar scrolls in row
units, thumb painted per scrollbar_visibility, shared
appkit scrollbar math, one cat_scrollbar geometry
helper for paint + hit-test, grab offset preserved,
1:1 live scroll, track click pages/jumps per
scrollbar_click checked before category row hits,
wheel over the sidebar only, clamped at both ends;
the last category (zope) selects with its real count.
Proof: scripts/v080-proof.sh V080_PROOF_OK over the
real 89,820-package catalogue (142 categories).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player
AirPlay (proprietary).

## v0.0.81 (Clock Alarms list scrollbar)

Audit: Clock alarms were painted from y=116 at a
46 px pitch and truncated at the fold — 6 rows
reachable in the default 720x560 window, every
later alarm's toggle/remove/edit unreachable by any
means (no offset, no wheel, no thumb). Now: the
Alarms list scrolls in row units, thumb painted per
scrollbar_visibility, shared appkit scrollbar math,
one alarm_scrollbar geometry helper for paint +
hit-test, grab offset preserved, 1:1 live scroll,
track click pages/jumps per scrollbar_click checked
before row/toggle/remove hits, wheel over the list
only, clamped at both ends; the last of 20 seeded
alarms toggles on. Proof: scripts/v081-proof.sh
V081_PROOF_OK. Remaining named: World Clock city
list and Stopwatch laps truncate at the fold (same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.82 (World Clock city list scrollbar)

Audit: World Clock cities were painted from y=248
at a 48 px pitch and truncated at the fold — 5
rows reachable in the default 720x560 window,
every later city's remove/context-menu unreachable
by any means (no offset, no wheel, no thumb).
Now: the city list scrolls in row units, thumb
painted per scrollbar_visibility, shared appkit
scrollbar math, one city_scrollbar geometry helper
for paint + hit-test, grab offset preserved, 1:1
live scroll, track click pages/jumps per
scrollbar_click checked before row/remove hits,
wheel over the list only, clamped at both ends;
the last of 20 seeded cities is removed and the
offset clamps to the new max. Proof:
scripts/v082-proof.sh V082_PROOF_OK. Remaining
named: Stopwatch laps truncate at the fold (same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.83 (Stopwatch lap list scrollbar)

Audit: Stopwatch laps were painted newest-first from
y=270 at a 24 px pitch and truncated at the fold —
11 rows reachable in the default 720x560 window,
every older lap unreachable by any means (no offset,
no wheel, no thumb). Now: the lap list scrolls in
row units, thumb painted per scrollbar_visibility,
shared appkit scrollbar math, one lap_scrollbar
geometry helper for paint + hit-test, grab offset
preserved, 1:1 live scroll, track click pages/jumps
per scrollbar_click checked before control hits,
wheel over the list only, clamped at both ends; a
new lap returns to the top, Reset cannot strand the
offset, and Lap 1 of 30 seeded laps is reachable.
Proof: scripts/v083-proof.sh V083_PROOF_OK.
Remaining named: Calculator history column truncates
at the fold (newest 18 of up to 50 painted; same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files iCloud,
Player AirPlay (proprietary).

## v0.0.84 (Calculator history column scrollbar)

Audit: Calculator history (cap 50, persisted) was
painted newest-first from y=48 at a 24 px pitch,
capped at the newest 18 rows in the default 700x560
window — every older row's click-to-recall / context
menu unreachable by any means (no offset, no wheel,
no thumb); the Clear History button also never fired
(its "hist:clear" action matched the row-recall
prefix). Now: the column scrolls in row units, thumb
painted per scrollbar_visibility, shared appkit
scrollbar math, one hist_scrollbar geometry helper
for paint + hit-test, grab offset preserved, 1:1
live scroll, track click pages/jumps per
scrollbar_click checked before row hits, wheel over
the column only, clamped at both ends; a new entry
returns to the top, clear/resize cannot strand the
offset, rows keep absolute indices, and row 1 of 50
seeded entries is reachable, recallable and has its
context menu. Proof: scripts/v084-proof.sh
V084_PROOF_OK. Remaining named: Calculator
memory/Convert row labels ellipsise at the default
width ("..." / "Con..."; measured-width fix).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files iCloud,
Player AirPlay (proprietary).

## v0.0.85 (Calculator memory/Convert row labels)

Audit: the memory + Convert + scientific row used
guessed fixed widths (38/38/38/38/64/84 px); labels
ellipsise inside the button insets, so MC/MR/M+/M-
painted as "..." and Convert as "Con..." at the default
width (v0.0.84 shots). Now: every label measured
(button_width_inset at the selection_padding_x token —
the row_padding_x inset on six buttons overflows the
320 px pad), placed by mem_row_layout (memory cluster
flush left, Convert + Scientific/Basic flush right,
leftover in the middle gap, gaps then widths shrink
before anything can overlap at large text scale); the
Convert panel swap button is measured too. Memory ops
log CALCULATOR_MEMORY, row geometry logs CALC_MEM_ROW.
Proof: scripts/v085-proof.sh V085_PROOF_OK (real M+/
MR/M-/MC, Convert and Scientific toggles, resize
shrink/grow, light + dark shots inspected).
Remaining named: Weather 10-Day Forecast list truncates
at the fold (8 of 10 days at the default 900x600, days
9-10 unreachable without resizing; same pattern).
Remaining named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos transcription,
Reminders location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.86 (Weather 10-Day Forecast list scrollbar)

Audit: daily rows were painted from y=372 at a 24 px
pitch and truncated at the fold — 8 of 10 days at the
default 900x600, days 9-10 unreachable by any means
(no offset, no wheel, no thumb) without resizing
taller. Now: the list scrolls in row units, thumb
painted per scrollbar_visibility, shared appkit
scrollbar math, one daily_scrollbar geometry helper
for paint + hit-test, grab offset preserved, 1:1
live scroll, track click pages/jumps per
scrollbar_click checked before control hits, wheel
over the list only, clamped at both ends; rows keep
absolute indices (weekday names correct), a
fetch/place change returns to Today, resize cannot
strand the offset, and day 10 of 10 seeded days is
reachable. Proof: scripts/v086-proof.sh
V086_PROOF_OK. Remaining named: Weather Locations
sidebar list has no scroll (from about the 13th place
rows paint over the Add location field; same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files iCloud,
Player AirPlay (proprietary).

## v0.0.87 (Weather Locations sidebar list scrollbar)

Audit: place rows were painted from y=44 at a 36 px
pitch with no break — from the 13th place rows painted
over the Add location label/field at the default
900x600 and their hits overlapped the field/Search
hits; further places ran off the window (no offset, no
wheel, no thumb). Now: only the 12 rows that fit above
the Add location block paint/hit, and the list scrolls
in row units, thumb painted per scrollbar_visibility,
shared appkit scrollbar math, one places_scrollbar
geometry helper for paint + hit-test, grab offset
preserved, 1:1 live scroll, track click pages/jumps
per scrollbar_click checked before row hits, wheel
over the sidebar list only, clamped at both ends; rows
keep absolute indices (selection/reorder/remove
correct when scrolled), resize/removal cannot strand
the offset, and the last of 15 seeded places is
reachable and selectable with the Add location field
unobscured. Proof: scripts/v087-proof.sh
V087_PROOF_OK. Remaining named: Weather radar alerts
strip shows 2 alerts plus "+n more" with no scroll or
expand (same pattern). Remaining named Partial/Missing
rows unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files iCloud,
Player AirPlay (proprietary).

## v0.0.88 (Weather radar alerts strip scrollbar)

Audit: the alerts strip painted the first 2 active NWS
alerts plus "+n more" with no offset, wheel or thumb —
every further alert unreachable. Verified geometry: the
strip is bottom-anchored under the radar controls and
attribution (strip top h-84, 2 rows ending at h-36,
above the status line; a taller window grows the map,
not the strip). Now: the strip scrolls in row units,
thumb painted per scrollbar_visibility in a right-edge
gutter the rows shrink clear of, shared appkit
scrollbar math, one alerts_scrollbar geometry helper
for paint + hit-test, grab offset preserved, 1:1 live
scroll, track click pages/jumps per scrollbar_click
checked before control hits, wheel over the strip only,
clamped at both ends; a place change / refresh / fresh
alert list returns to the first alert, resize cannot
strand the offset, and the last of 7 seeded alerts is
reachable. Proof: scripts/v088-proof.sh
V088_PROOF_OK. Remaining named: Maps Favourite Places
panel pin rows have no scroll (panel grows off-window)
and route steps cap at 8 (same pattern). Remaining
named Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.89 (Maps Favourite Places panel scrollbar)

Audit: the panel painted every pin row and its height
grew with the pin count, so from the 14th pin at the
default 980x640 it painted over the status pill and
further pins ran off the window with unreachable
go/remove hits. Now: the panel bottom is capped at
h-36 (13 rows at 640, fewer when route steps show)
and pin rows scroll in row units, thumb painted per
scrollbar_visibility at the panel's right edge, shared
appkit scrollbar math, one favs_scrollbar geometry
helper for paint + hit-test, grab offset preserved,
1:1 live scroll, track click pages/jumps per
scrollbar_click checked before row hits, wheel over
the rows scrolls pins instead of zooming (wheel
elsewhere still zooms), clamped at both ends; rows
keep absolute indices (go/remove correct when
scrolled), adding a pin scrolls it into view,
resize/removal cannot strand the offset, and the last
of 20 seeded pins is reachable with the status pill
unobscured. Proof: scripts/v089-proof.sh
V089_PROOF_OK. Remaining named: Maps route steps cap
at 8 with no scroll (same panel, same pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.90 (Maps route-steps scrollbar)

Audit: route steps painted .take(8) with no scroll, so
a long transit itinerary silently hid every step past
the 8th. Now: steps scroll in step units in the same
8-step viewport (panel height unchanged), thumb painted
per scrollbar_visibility at the panel's right edge
below the pin rows, shared appkit scrollbar math, one
steps_scrollbar geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before row
hits, wheel over the steps scrolls steps instead of
pins/zoom (wheel elsewhere unchanged), clamped at both
ends; new steps reset the offset, resize cannot strand
it, short lists paint no thumb, and the last of 14
seeded steps is reachable with the status pill
unobscured. Proof: scripts/v090-proof.sh
V090_PROOF_OK. Remaining named: Clock Add-city zone
suggestions cap at 4 with no scroll (same pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.91 (Clock Add-city zone suggestions scrollbar)

Audit: Add-city zone suggestions painted .take(4) from
the tz database, so a broad query ("europe/b" = 8
zones, "asia" = 88) silently hid every match past the
4th. Now: suggestions scroll in row units in the same
4-row viewport (layout identical when all fit), thumb
painted per scrollbar_visibility in the gutter right of
the suggestion buttons, shared appkit scrollbar math,
one suggest_scrollbar geometry helper for paint +
hit-test, grab offset preserved, 1:1 live scroll, track
click pages/jumps per scrollbar_click checked before
city-row hits, wheel over the suggestions scrolls
suggestions instead of the city list (wheel elsewhere
unchanged), clamped at both ends; the pick carries the
absolute zone, a query change resets the offset, resize
cannot strand it or leave a stale ghost, and the last
of 8 seeded-query matches (Europe/Busingen) is picked
and added with the field/Add button unobscured. Proof:
scripts/v091-proof.sh V091_PROOF_OK. Remaining named:
Spotlight results cap at 8 with no scroll (markhor-search
can return more than the launcher paints; same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.92 (Spotlight results scrollbar)

Audit: Spotlight painted spot_results .take(8) while
markhor-search can return more (up to 6 apps + 3 notes +
contacts + 5 files), so every result past the 8th was
unreachable and Enter always activated the first row.
Now: results scroll in row units in the same 8-row
viewport (panel height still capped at 8 rows, layout
identical when all fit), thumb painted per
scrollbar_visibility in the card gutter right of the
row bubbles, shared appkit scrollbar math, one
spot_scrollbar geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before row
hits, wheel over the results scrolls results only
(wheel over the header/outside scrolls nothing and
never activates a row), clamped at both ends; rows
carry their absolute result index so a scrolled row
activates the correct result, Up/Down move the
selection with the scroll following, Enter activates
the selection, and a query change resets
offset/selection. Proof: scripts/v092-proof.sh
V092_PROOF_OK (12 seeded results, last zqxfile99.txt
reached and activated by keyboard and by click).
Remaining named: Maps driving steps capped at
summary + 5 at the OSRM fetch (later manoeuvres
discarded before the scrolling steps viewport; same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos face/object
search, Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.93 (Maps driving steps retained in full)

Audit: OSRM directions kept only summary + the first 5
manoeuvres of leg 0 (.take(5) at the fetch), discarding
a long drive's later manoeuvres before the scrolling
steps viewport (v0.0.90) saw them, and dropping the
manoeuvre modifier (left/right) and step distance.
Now: parse_osrm_route retains every step of every leg
with modifier + distance, reachable in the existing
8-step scrolling viewport (drag/track/wheel, clamped,
status pill unobscured). Proof: scripts/v093-proof.sh
V093_PROOF_OK (local OSRM fixture via curl shim,
summary + 20 manoeuvres, MAPS_ROUTE_STEPS total=21
max_off=13, final "arrive right ZqxFinal Avenue"
reached and painted in full; no live OSRM needed).
Remaining named: Settings Notifications per-app
switches cap at 9 (seen.iter().take(9); apps past the
9th have no reachable switch; same pattern). Remaining
named Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.94 (Settings Notifications per-app scrollbar)

Audit: the Notifications page painted seen.iter()
.take(9) from notify-apps.json while markhor-notify
retains up to 50 seen apps, so an app past the 9th
that had sent a notification had no reachable switch.
Now: switches scroll in row units in the same 9-row
viewport (layout identical when all fit, shorter
window shows fewer rows), thumb painted per
scrollbar_visibility in the card gutter right of the
switch column, shared appkit scrollbar math, one
notif_scrollbar geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before the
switch hits, wheel over the list scrolls the list
only (wheel over Do Not Disturb or below the list
scrolls nothing and never toggles), clamped at both
ends; only visible rows carry switch hits and the
last app's switch toggles and persists in
notify.toml. Proof: scripts/v094-proof.sh
V094_PROOF_OK (20 seeded apps, last NotifyApp20
reached, toggled off/on with persistence checked).
Remaining named: Settings Wallpaper choices cap at
10 (files.iter().take(10); wallpapers past the 10th
have no reachable button; same pattern). Remaining
named Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.95 (Settings Wallpaper choices scrollbar)

Audit: the Wallpaper page painted files.iter()
.take(10), so a wallpaper past the 10th in the
config/system dirs had no reachable button.
Now: choices scroll in row units in the same 10-row
viewport (layout identical when all fit, shorter
window shows fewer rows), thumb painted per
scrollbar_visibility in the card gutter right of the
buttons, shared appkit scrollbar math, one
wp_scrollbar geometry helper for paint + hit-test,
grab offset preserved, 1:1 live scroll, track click
pages/jumps per scrollbar_click checked before the
button hits, wheel over the list scrolls the list
only (wheel over the Current line or below the list
scrolls nothing and never picks), clamped at both
ends; only visible rows carry button hits and the
last file's button picks it and persists in
theme.toml. Also: daily-driver seeds its scratch HOME
with the repo + apt-tools .desktop files, so a sandbox
reset that removes the system packages no longer
leaves Launchpad with almost no apps (step 2 was
failing on exactly that; binaries were on PATH).
Proof: scripts/v095-proof.sh V095_PROOF_OK (20 seeded
wallpapers + 2 shipped, last wallpaper-20.png
reached, picked, persistence checked).
Remaining named: markhor-store --search CLI caps at 10
hits and reports the capped count as matches= (the
GUI search is uncapped; same reachable-content
pattern, CLI surface). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.96 (markhor-store --search CLI uncapped)

Audit: the --search CLI filtered name-only and
.take(10), then reported the capped count as
matches=, so every hit past the 10th was unreachable
from the CLI and the count lied, while the GUI
search is uncapped name-or-description. Now:
search_catalogue() (name OR short description,
case-insensitive, catalogue order, no cap) backs
the CLI, which prints every hit and reports the
true matches= count. Proof: scripts/v096-proof.sh
V096_PROOF_OK (real catalogue, "firefox": CLI
matches=100, every package line equal to an
independent apt-cache dumpavail parse, 11th and
last hits present; GUI count=100 light + dark,
screenshots inspected).
Remaining named: Files Quick Look text preview
caps at 28 lines / 96 chars with no scroll (long
text/PDF previews unreachable past the fold; same
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.97 (Files Quick Look text preview scrollbar)

Audit: the Quick Look text preview painted
lines().take(28) with each line cut at 96 chars,
read only the first 16 KiB (PDF: first 2 pages),
re-read the file on every draw, and a wheel over
the card scrolled the grid behind it. Now: full
preview text loaded once and cached per
path+mtime+size (PDF all pages; 4 MiB safety cap
with an honest truncation line), long lines wrap
to the card width (fitting lines verbatim, no
character dropped), wrapped lines scroll in line
units in the same viewport (layout identical when
the text fits, no thumb), thumb painted per
scrollbar_visibility in the card gutter, shared
appkit scrollbar math, one ql_scrollbar geometry
helper for paint + hit-test, grab offset preserved,
track click pages/jumps per scrollbar_click checked
before the close hit, wheel over the preview body
scrolls the preview only, PageUp/PageDown/Home/End
scroll (arrows keep browsing, browsing resets),
clamped at both ends. Proof: scripts/v097-proof.sh
V097_PROOF_OK (60-line file, 347-char line wraps
with tail painted, max=38, QL-LINE-60 reached,
screenshots inspected light + dark).
Remaining named: Spotlight contacts search scans
only the first 50 contacts (take(50) before the
name filter; same reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.98 (Spotlight contacts search uncapped)

Audit: markhor-search iterated contacts.json .take(50)
before the name filter (a contact past the 50th
was never found) and matched the raw query against
the lowercased name (a capitalised query missed);
it read only the legacy name/phone mirrors, so a
first/last + phones[]-only record was invisible,
and Enter on a contact hid Spotlight without
launching Contacts. Now: every contact scanned in
store order, lowercased query matched against
legacy name and joined first+last ("(no name)"
placeholder excluded), subtitle from phone or
phones[0], activation spawns the action command.
Proof: scripts/v098-proof.sh V098_PROOF_OK (61
seeded contacts, target at position 61 found by
capitalised and all-caps queries, Enter opens
Contacts, screenshots inspected light + dark).
Remaining named: markhor-notify seen-apps store
truncates to 50 after sorting, so a 51st notifying
app never reaches Settings → Notifications (same
reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.99 (markhor-notify seen-apps store uncapped)

Audit: record_seen_app sorted notify-apps.json
then truncate(50), so the alphabetically-last app
was dropped on every write and a 51st notifying
app never reached Settings → Notifications (the
list scrolls since v0.0.94; the Settings reader
has no cap; switches persist as disabled_apps in
notify.toml). The notification history FIFO-50
cap is separate and intentional. Now: every seen
app retained, sorted and deduped. Proof:
scripts/v099-proof.sh V099_PROOF_OK (60 seeded
apps + real notify-send as the 61st, store holds
61 with target last, Settings wheeled to the end
light + dark, switch toggles and persists,
screenshots inspected).
Remaining named: Files Get Info Open With chooser
truncates to 4 apps, so a 5th handler for a kind
can never be chosen as its default (same
reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.100 (Files Get Info Open With chooser scrolls)

Audit: draw_info filled the Open With chooser from
the mime handlers, topped up from all installed
apps only until it held 4, then truncate(4) — a
5th handler for a kind could never be chosen as
its default. Now: every handler (sorted) followed
by every other installed app, deduped by desktop
id, in the same 4-row viewport scrolling in row
units (gutter thumb per scrollbar_visibility,
shared appkit math, thumb drag, track click per
scrollbar_click before the row hits, wheel over
the list only, clamped both ends). Proof:
scripts/v100-proof.sh V100_PROOF_OK (9 seeded
text/plain handlers, target at index 8 of 11 apps,
wheeled to offset 6 light + dark, click persists
the default in mimeapps.list, drag to max, track
page-back, screenshots inspected).
Remaining named: markhor-store install/remove Preview
status shows only the first 4 Inst/Remv changes,
so a larger dependency set previews incompletely
with no count of the rest (same reachable-content
pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.101 (markhor-store Preview sheet lists every change)

Audit: the Preview action took the first 4 Inst/Remv
lines from the apt-get -s simulation and joined them
into the one-line status, so a package with more
dependencies previewed incompletely with no count of
the rest; the --preview CLI printed only an Inst
count. Now: preview_changes() returns every Inst/Remv
line uncapped; the GUI shows them in an 8-row sheet
(header with the true count, gutter thumb per
scrollbar_visibility, shared appkit math, thumb drag,
track click per scrollbar_click before the page hits,
wheel over the sheet only, clamped both ends,
Close/Escape dismiss, cleared on navigation); the CLI
prints every change line plus the true count. Proof:
scripts/v101-proof.sh V101_PROOF_OK (CLI vs independent
apt-get -s parse, texlive-latex-base 18 changes; GUI
light + dark wheeled to offset 6, drag to max 10,
track page-back, screenshots inspected).
Remaining named: Files Get Info (multi) Selected list
shows the first 6 names plus "and N more", so names
past the 6th are unreachable in that window (Copy
Paths still copies every path; same reachable-content
pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.102 (Files Get Info (multi) Selected list scrolls)

Audit: draw_info_multi painted the first 6 selected
names plus "and N more", so names past the 6th were
unreachable in that window (Copy Paths still copied
every path). Now: every selected name in the same
6-row viewport scrolling in row units (gutter thumb
per scrollbar_visibility, shared appkit math, thumb
drag, track click per scrollbar_click before the
button hits, wheel over the list only, clamped both
ends, reset on open, Copy Paths unchanged). Proof:
scripts/v102-proof.sh V102_PROOF_OK (11 seeded
files, zqxwlast.txt at index 10, wheeled to offset
3, drag to max 5 light + dark, Copy Paths 11 paths,
track page-back, screenshots inspected).
Remaining named: markhor-photos edit panel History shows
only the newest entries that fit plus "+N earlier
edits", so older edit summaries are unreachable
there (same reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.103 (markhor-photos History list scrolls)

Audit: the edit panel History painted the newest
entries that fit plus "+N earlier edits", so older
edit summaries were unreachable there (Undo still
undid the last edit). Now: every entry newest-first
in the same viewport scrolling in row units (gutter
thumb per scrollbar_visibility, shared appkit math,
thumb drag, track click per scrollbar_click before
the other hits, wheel over the list only, clamped
both ends, reset on panel open / photo change,
retained-scene fingerprint carries the offset).
Proof: scripts/v103-proof.sh V103_PROOF_OK (8 seeded
entries, oldest at index 7, wheeled to offset 3,
drag to max 5 light + dark, track page-back,
screenshots inspected).
Remaining named: Calendar Day view breaks past the
pane bottom with no scrollbar/wheel in markhor-calendar,
so events past the viewport on a busy day are
unreachable there (same reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.104 (Calendar Day view scrolls)

Audit: draw_day painted all-day chips then timed
cards until y passed the pane bottom and broke,
with no scrollbar/wheel in markhor-calendar, so events
past the viewport on a busy day were unreachable
there. Now: the whole day (all-day header + chips,
then timed cards) scrolls in pixel units inside
the same pane, clipped to it (gutter thumb per
scrollbar_visibility, shared appkit math, thumb
drag, track click per scrollbar_click before the
other hits, wheel over the pane only, clamped
both ends, when-scrolling fade, reset on day/view
change, retained-scene fingerprint carries the
offset, hits clamped to the pane).
Proof: scripts/v104-proof.sh V104_PROOF_OK (1
all-day + 14 timed seeded today, last "Zqxw last
event", wheeled to offset 66, drag to max 492
light + dark, track page-back 492 -> 12, view
switch reset, screenshots inspected).
Remaining named: Calendar search results break
past h - 70 with no scrollbar/wheel for the
results list, so matches past the viewport are
unreachable there (same reachable-content
pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.105 (Calendar search results scroll)

Audit: the search results list painted rows until
ry passed h - 70 and broke, with no scrollbar or
wheel handling for the list, so matches past the
viewport were unreachable there (rows clickable,
Enter opens the first result only). Now: every
match scrolls in pixel units inside the same list
area under the fixed result-count header, clipped
to it (gutter thumb per scrollbar_visibility,
shared appkit math, thumb drag, track click per
scrollbar_click before the other hits, wheel over
the list only, clamped both ends, when-scrolling
fade, reset on query/results change or search
close, retained-scene fingerprint carries the
offset, hits clamped to the list).
Proof: scripts/v105-proof.sh V105_PROOF_OK (24
"zqxw" matches seeded today, last "Zqxw last
match", wheeled to offset 50, drag to max 744
light + dark, track page-back 744 -> 294,
close/reopen reset, last match click opens its
editor, screenshots inspected).
Remaining named: Calendar Week-view timed cards
break past the column bottom with no scrollbar,
wheel or "+N more" summary for the column, so
timed events past the column bottom are
unreachable in Week view there (same
reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.106 (Calendar Week view timed grid scrolls)

Audit: draw_week painted timed cards per column
until ey + 44 passed the column bottom and broke,
with no scrollbar, wheel or "+N more" summary for
the column, so timed events past the column bottom
were unreachable in Week view there. Now: the whole
timed grid scrolls as one under the fixed day
headers + all-day row (macOS week behaviour, one
gutter thumb, columns stay aligned) in pixel units,
clipped to the timed area (gutter thumb per
scrollbar_visibility, shared appkit math, thumb
drag, track click per scrollbar_click before the
other hits, wheel over the timed area only, clamped
both ends, when-scrolling fade, reset on week/view
change, retained-scene fingerprint carries the
offset, hits clamped to the timed area).
Proof: scripts/v106-proof.sh V106_PROOF_OK (20
timed seeded today, last "Zqxw last", wheeled to
offset 48, drag to max 538 light + dark, track
page-back 538 -> 122, view switch reset, last event
click opens its editor, screenshots inspected).
Remaining named: markhor-photos Albums sidebar rows
break past h - 190 with no scrollbar/wheel for the
album list, so albums past the fold are
unselectable there (same reachable-content
pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.107 (markhor-photos Albums sidebar list scrolls)

Audit: draw_grid painted album rows until y passed
h - 190 and broke, with no scrollbar or wheel
handling for the album list, so albums past the
fold were unselectable there (and Folders below
started at the break point, colliding with the
folder form at h - 150). Now: the albums list
scrolls in its own bounded viewport above the
Folders section (Library/Favourites above and
Folders + the folder form below stay fixed; the
viewport reserves the Folders section so nothing
overlaps) in pixel units, clipped to the viewport
(gutter thumb per scrollbar_visibility, shared
appkit math, thumb drag, track click per
scrollbar_click before the other hits, wheel over
the list only, clamped both ends, when-scrolling
fade, selecting keeps the place, creating reveals
the new album, retained-scene fingerprint carries
the offset, hits clamped to the viewport; layout
identical when every album fits).
Proof: scripts/v107-proof.sh V107_PROOF_OK (16
albums seeded, last "Zqxw last album", wheeled to
offset 38, drag to max 360 light + dark, last album
click selects it keeping the place, track page-back
360 -> 112, wheel clamps both ends, creating an
album reveals it at new max 398, screenshots
inspected).
Remaining named: markhor-music Up Next queue rows break
past h - 200 in the sidebar with the count in its
header, so queued tracks past the fold are
unreachable there (same reachable-content pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.108 (markhor-music Up Next queue list scrolls)

Audit: queue rows painted after the playlist rows
until y passed h - 200 and broke, with no scrollbar
or wheel handling for the queue, so queued tracks
past the fold were unreachable there — and when the
playlist list filled its viewport the whole Up Next
section was skipped, however long the queue. Now:
the sidebar is partitioned between the playlist
list and the Up Next list (identical layout when
everything fits; on overflow neither section can
starve the other and the playlist form stays fixed
and unobscured), scrolling the queue in pixel
units, clipped to its viewport (gutter thumb per
scrollbar_visibility, shared appkit math, thumb
drag, track click per scrollbar_click before the
other hits, wheel over the queue only, clamped
both ends, when-scrolling fade, adding reveals the
tail / Play Next the front, retained-scene
fingerprint carries the offset).
Proof: scripts/v108-proof.sh V108_PROOF_OK (2
playlists + 16 queued seeded, last "Zqxw last
queued", wheeled to offset 32, drag to max 354
light + dark, track page-back 354 -> 196, wheel
clamps both ends, screenshots inspected).
Remaining named: a long album name in the
markhor-photos grid title overlaps the fixed "N items"
label (observed in the v0.0.107 shots, pre-existing).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.109 (markhor-photos grid header title / items label)

Audit: draw_grid painted the title unbounded via
heading() and the "N items" label at a fixed
gx + 170, so a long album name ran straight
through the label (observed in the v0.0.107
shots) and on into the search field. Now: both
strings are measured (grid_header_layout); the
label keeps its gx + 170 home while the title
fits before it (short titles identical to
before), shifts right past a longer title by the
spacing_md gap, and the title ellipsises into
the width left after reserving the measured
label plus gaps before the search field, so
neither overlaps the other or the field.
Proof: scripts/v109-proof.sh V109_PROOF_OK
(very long album title_w=812 ellipsised to
title_max=318, items_x=562 items_w=50 ending a
gap before search_x=624; medium-long title
311 unellipsised with label shifted to 555;
All Photos label back at 402; light + dark
screenshots inspected).
Remaining named: Files Get Info (multi) header
"size · kinds" line is painted unbounded
(draw_text at x=100 in the 440-wide window), so
a selection spanning many kinds can run past
the window edge (the Kind row below is boxed;
same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.110 (Files Get Info (multi) header line boxed)

Audit: draw_info_multi painted the header
"size · kinds" line unbounded via draw_text at
x=100 in the 440-wide window, so a selection
spanning many kinds ran past the window edge
(the "N items" title above and the Kind row
below were already boxed). Now: the line is
measured and ellipsised into the width left
after the spacing_lg right margin
(info_multi_header_max_w, max_w=324 at default
tokens), so it never crosses the edge at any
kinds count and a short line paints unchanged.
Proof: scripts/v110-proof.sh V110_PROOF_OK
(16 files / 16 kinds seeded, header line_w=1181
ellipsised to max_w=324; 2-file single-kind
line_w=137 unchanged; light + dark screenshots
inspected).
Remaining named: Files Get Info (single) kind
line is painted unbounded (draw_text at x=84),
so a long mime kind (e.g. OOXML, ~130 chars)
can run past the window edge (the Kind row
below is boxed; same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.111 (Files Get Info (single) kind line boxed)

Audit: draw_info painted the kind line unbounded
via draw_text at x=84 in the 440-wide window, so a
long mime kind ran past the window edge (the name
title above and the Kind row below were already
boxed). Now: the line is measured and ellipsised
into the width left after the spacing_lg right
margin (shared info_header_max_w, max_w=340 at
default tokens), so it never crosses the edge at
any kind length and a short kind paints unchanged.
Proof: scripts/v111-proof.sh V111_PROOF_OK (real
ODF presentation seeded, kind line_w=560
ellipsised to max_w=340; short text kind line_w=98
unchanged; light + dark screenshots inspected).
Remaining named: Files Get Info (single) Open With
app-name rows are painted unbounded
(draw_text_vcenter at x=136 in the 300-wide row),
so a long .desktop Name can run past the row and
window edge (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.112 (Files Get Info (single) Open With app names boxed)

Audit: draw_info painted each Open With app name
unbounded via draw_text_vcenter at x=136 in the
300-wide row ending at 420, so a long .desktop
Name ran past the row and window edge (the
selection highlight behind it was already boxed).
Now: the label (✓ default prefix included) is
measured and ellipsised via draw_text_box_vcenter
into the width left after the spacing_lg right
margin inside the row (shared info_header_max_w,
max_w=268 at default tokens), ink still vertically
centred and left-aligned; a short name paints
unchanged. Proof: scripts/v112-proof.sh
V112_PROOF_OK (seeded fake text/plain handlers:
88-char default name, label line_w=669 ellipsised
to max_w=268; short "Aaa" line_w=26 unchanged;
light + dark screenshots inspected).
Remaining named: Clock alarm row label line is
painted unbounded (draw_text_vcenter at x=110,
toggle pill at w-130), so a long user alarm label
can run under the pill and past the window edge
(same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.113 (Clock alarm row label line boxed)

Audit: draw_alarms painted the "label · days ·
sound" line unbounded via draw_text_vcenter at
x=110 with the toggle pill at w-130, so a long
user alarm label ran under the pill and past the
window edge. Now: the line is measured and
ellipsised via draw_text_box_vcenter into the
width left after the spacing_lg margin before
the pill (alarm_label_max_w, max_w=464 at the
default 720-wide window), ink still vertically
centred and left-aligned; a short label paints
unchanged. Proof: scripts/v113-proof.sh
V113_PROOF_OK (seeded disabled alarms: 92-char
label, 114-char line_w=821 ellipsised to
max_w=464; short "Gym" line_w=176 unchanged;
light + dark screenshots inspected).
Remaining named: World Clock city name and
"tz · Day/Night" lines are painted unbounded
(draw_text_vcenter at x=84, time box at w-190),
so a long user city name can run under the time
(same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.114 (World Clock city lines boxed)

Audit: draw_world painted the city name and the
"tz · Day/Night" line unbounded via
draw_text_vcenter at x=84 with the time box at
w-190, so a long user city name ran under the
time and past the window edge. Now: both lines
are measured and ellipsised via
draw_text_box_vcenter into the width left after
the spacing_lg margin before the time box
(city_label_max_w, max_w=430 at the default
720-wide window), ink still vertically centred
and left-aligned; a short name paints unchanged.
Proof: scripts/v114-proof.sh V114_PROOF_OK
(seeded cities: 78-char name name_w=590 and
78-char zone tz_w=619 ellipsised to max_w=430;
short "London" name_w=53 unchanged; light + dark
screenshots inspected).
Remaining named: Clock "Alarm ringing: {label}"
line is painted unbounded (draw_text at x=24,
Snooze button at x=300), so a long user alarm
label can run under the buttons (same
visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.115 (Clock Alarm ringing label boxed)

Audit: draw_alarms painted the "Alarm ringing:
{label}" line unbounded via draw_text at x=24
with the Snooze button at x=300, so a long user
alarm label ran under the Snooze/Dismiss buttons
and past the window edge. Now: the line is
measured and ellipsised via draw_text_box into
the width left after the spacing_lg margin
before the Snooze button (ringing_label_max_w,
max_w=260, ending 16 before the button), ink at
the same top-left origin; a short label paints
unchanged. Proof: scripts/v115-proof.sh
V115_PROOF_OK (seeded due alarms fired by the
real tick: 92-char label, 107-char line_w=794
ellipsised to max_w=260; short "Gym" line_w=138
unchanged; light + dark screenshots inspected).
Remaining named: Podcasts directory status line
is painted unbounded (draw_text at ex,90; the
cached-results line carries the user's search
term), so a long term can run past the window
edge (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.116 (Podcasts Discover directory status boxed)

Audit: draw_discover painted the directory status
line unbounded via draw_text at (ex, 90); the
cached-results line carries the user's search term
(live / offline / error lines do too), so a long
term ran past the window edge. Now: the line is
measured and ellipsised via draw_text_box into the
width left after the spacing_lg right margin
(dir_status_max_w, max_w=626 at the default
920-wide window with ex=278, ending 16 before the
edge), ink at the same top-left origin; a short
status paints unchanged. Proof:
scripts/v116-proof.sh V116_PROOF_OK (seeded
directory cache, no network: 104-char term,
165-char line_w=1091 ellipsised to max_w=626;
short "cast" line_w=417 unchanged; light + dark
screenshots inspected).
Remaining named: Podcasts library status line is
painted unbounded (draw_text at sw+28, h-84; the
subscribe line carries the feed title and error
lines carry the feed URL), so a long title/URL can
run past the window edge (same visual-defect
pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.117 (Podcasts library status boxed)

Audit: draw_body painted the library status line
unbounded via draw_text at (sw + 28, h - 84); the
fetch-error line carries the feed URL ("fetch
failed for <url>", download errors likewise), so a
long URL ran past the window edge. Now: the line is
measured and ellipsised via draw_text_box into the
width left after the spacing_lg right margin
(lib_status_max_w, max_w=626 at the default
920-wide window with x=278, ending 16 before the
edge), ink at the same top-left origin; a short
status paints unchanged. Proof:
scripts/v117-proof.sh V117_PROOF_OK (seeded
subscription with a nonexistent file:// feed, no
network: 106-char URL, 123-char line_w=793
ellipsised to max_w=626; short line_w=206
unchanged; light + dark screenshots inspected).
Remaining named: Maps status strip is painted
unbounded (pill width = measured text + 16 at
16, h-22; the line carries the search query /
found place name), so a long query/name can run
past the window edge (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.118 (Maps status strip boxed)

Audit: the status strip painted unbounded — pill
width was measured text + 16 at x=8 (text at 16,
h-22) and the line carries the search query /
found place name, so a long query/name ran the
pill and ink past the window edge. Now: the text
is measured and ellipsised via draw_text_box into
the width left after the spacing_lg right margin
and the pill's 8+8 padding (status_strip_max_w,
text max_w=940 at the default 980-wide window,
pill capped at 956 ending 16 before the edge),
ink at the same origin; a short status paints
unchanged. Proof: scripts/v118-proof.sh
V118_PROOF_OK (seeded maps-search-cache.json,
offline cached-search path: 157-char place name,
200-char line_w=1323 ellipsised to max_w=940;
short line_w=346 unchanged; light + dark
screenshots inspected). Remaining named: Voice
Memos status line is painted unbounded (draw_text
at 24, h-24; carries memo name / exported path /
error text), so a long name/path can run past the
window edge (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.119 (Voice Memos status line boxed)

Audit: draw_body painted the status line
unbounded via draw_text at (24, h - 24); the
line carries the memo name ("Playing <name>",
"Deleted <name>"), the exported path and error
text, so a long name/path ran past the window
edge. Now: the line is measured and ellipsised
via draw_text_box into the width left after
the spacing_lg right margin (status_max_w,
max_w=720 at the default 760-wide window with
x=24, ending 16 before the edge), ink at the
same origin; a short status paints unchanged.
Proof: scripts/v119-proof.sh V119_PROOF_OK
(seeded 139-char-named memo, Delete click:
147-char line_w=1012 ellipsised to max_w=720;
short line_w=141 unchanged; light + dark
screenshots inspected). Remaining named:
Voice Memos waveform header line is painted
unbounded (draw_text at 24, h-104; carries the
selected memo name and duration), so a long
name can run past the window edge (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.120 (Voice Memos waveform header boxed)

Audit: draw_body painted the waveform header
unbounded via draw_text at (24, h - 104); the
line carries the selected memo name and
duration, so a long name ran past the window
edge. Now: the line is measured and ellipsised
via draw_text_box into the width left after
the spacing_lg right margin (header_max_w,
max_w=720 at the default 760-wide window with
x=24, ending 16 before the edge), ink at the
same origin; a short header paints unchanged.
Proof: scripts/v120-proof.sh V120_PROOF_OK
(seeded 139-char-named memo, auto-selected:
146-char line_w=993 ellipsised to max_w=720;
short line_w=126 unchanged; light + dark
screenshots inspected). Remaining named:
Voice Memos trim hint line is painted
unbounded (draw_text at 24, wy+66; fixed long
hint in trim mode), so it can run past the
window edge at narrow widths (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.121 (Voice Memos trim hint boxed)

Audit: draw_body painted the trim hint unbounded
via draw_text at (24, wy + 66); it is a fixed
105-char hint shown in trim mode (measured
line_w=686), so at narrow widths it ran past the
window edge, though it fits at the default 760
width. Now: the line is measured and ellipsised
via draw_text_box into the width left after the
spacing_lg right margin (trim_hint_max_w,
max_w=720 at the default 760-wide window with
x=24, ending 16 before the edge; max_w=520 at
560 wide), ink at the same origin; where it fits
it paints unchanged. Proof:
scripts/v121-proof.sh V121_PROOF_OK (seeded PCM
WAV memo, Trim… click: 105-char line_w=686
ellipsised to max_w=520 at w=560; fits unchanged
within max_w=720 at w=760; light + dark
screenshots inspected). Remaining named: Weather
status line is painted unbounded (draw_text at
px, h-24; carries the selected place name in the
offline cached-forecast line), so a long place
name can run past the window edge (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.122 (Weather status line boxed)

Audit: draw_body painted the status line
unbounded via draw_text at (px, h - 24),
px=266; the offline cached-forecast line
carries the selected place name, so a long
name ran past the window edge. Now: the line
is measured and ellipsised via draw_text_box
into the width left after the spacing_lg
right margin (status_max_w, max_w=618 at the
default 900-wide window with x=266, ending 16
before the edge), ink at the same origin; a
short status paints unchanged. Proof:
scripts/v122-proof.sh V122_PROOF_OK (seeded
offline cache, no network: 133-char line
line_w=871 ellipsised to max_w=618; short
36-char line_w=235 unchanged; light + dark
screenshots inspected). Remaining named:
Weather radar alerts strip fixed lines are
painted unbounded (draw_text at px, ay;
longest 86 chars), so they can run past the
window edge at narrow widths (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.123 (Weather radar alerts-strip lines boxed)

Audit: draw_radar painted the alerts strip's fixed
lines unbounded via draw_text at (px, ay); the
longest (no-feed / unavailable) are 79 chars,
measured line_w=514, so at narrow widths they ran
past the window edge. Now: each line is measured and
ellipsised via draw_text_box into the strip width pw
(alerts_line_max_w, max_w=610 at the default
900-wide window with x=266, ending 24 before the
edge; max_w=350 at 640 wide), ink at the same
origin; where it fits it paints unchanged. Proof:
scripts/v123-proof.sh V123_PROOF_OK (seeded offline
radar, no network: 79-char line_w=514 ellipsised to
max_w=350 at w=640; fits unchanged within max_w=610
at w=900; light + dark screenshots inspected).
Remaining named: Weather radar frame label is
painted unbounded (draw_text at px+88), so at narrow
widths it can run under the zoom buttons (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay (proprietary).

## v0.0.124 (Weather radar frame label boxed)

Audit: draw_radar painted the controls-row frame
label unbounded via draw_text at (px + 88, cy +
6) while the zoom-out button starts at px + pw -
84; the longest form "Precipitation radar ·
HH:MM UTC (latest)" is 40 chars, measured
line_w=274, so at 640 wide (label x=354, zoom-
out x=532) it ran under the zoom buttons. Now:
the label is measured and ellipsised via
draw_text_box into the width left before the
zoom-out button after the spacing_sm gap
(frame_label_max_w, max_w=170 at 640 wide,
ending 8 before the button; max_w=430 at the
default 900-wide window), ink at the same
origin; where it fits it paints unchanged.
Proof: scripts/v124-proof.sh V124_PROOF_OK
(seeded offline radar index, no network: 40-char
line_w=274 ellipsised to max_w=170 at w=640;
fits unchanged within max_w=430 at w=900; light
+ dark screenshots inspected). Remaining named:
Preview search-hits line is painted unbounded
(draw_text at 330, 54; "Found on page(s) …" with
the full page list), so a long hit list can run
under the Annotate tool row / past the window
edge (same visual-defect pattern). Remaining
named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.125 (Preview search-hits line boxed; 10+-page PDFs render)

Audit: draw_body painted the toolbar row-2
"Found on page(s) ..." line (full hit list,
unbounded length) unbounded via draw_text at
(330, 54) while the Annotate tool row is
right-aligned ending at w - 10 (tools_x=393
at the default 860-wide window); the 54-char
12-hit line measures line_w=306, so it ran
under the tool buttons. Now: the tool row is
laid out first and the line is measured and
ellipsised via draw_text_box into the width
left before the tool row after the
spacing_sm gap (search_hits_max_w, max_w=55
at 860 wide, ending 8 before Annotate;
max_w=435 at 1240 wide), ink at the same
origin; where it fits it paints unchanged,
and the status line carries the full list
boxed. Also fixed: pdftoppm zero-pads page
suffixes ("-01.png") for 10+-page PDFs, but
pdf_pages probed only "-1.png", so such PDFs
opened with zero pages; page_render_path now
probes plain and padded suffixes. Proof:
scripts/v125-proof.sh V125_PROOF_OK
(generated 12-page PDF, no network: items=12,
GUI search hits [1..12], 54-char line_w=306
ellipsised to max_w=55 at w=860, fits within
max_w=435 at w=1240; light + dark screenshots
inspected). Remaining named: Calculator
non-convert status line is painted unbounded
(draw_text at 16, h-24; convert branch
already boxes it), so it can run past the
window edge at narrow widths (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.126 (Calculator status + memory label boxed)

Audit: draw_body painted the non-convert
status line ("Memory <value>" after M+/M-,
unbounded length) unbounded via draw_text at
(16, h - 24) while the convert branch already
boxed the same line; the 68-char 61-digit
memory line measures line_w=518, so at 360
wide it ran past the window edge. The
"M = <value>" display label at (272, 24)
painted unbounded too (65 chars, line_w=524)
and ran out of the display surface across the
history column. Now: the status ellipsises via
draw_text_box into the width between the
spacing_lg margins (status_max_w, max_w=328
at 360 wide, ending 16 before the right edge;
max_w=668 at the default 700-wide window,
where it fits unchanged) and the label into
the width left inside the display after the
spacing_md inset (mem_label_max_w, max_w=52,
ending at 324 aligned with the expression /
result boxes), ink at the same origins; the
full value stays recallable with MR. Proof:
scripts/v126-proof.sh V126_PROOF_OK (seeded
61-digit memory, no network: real M+ click,
status line_w=518 ellipsised to max_w=328 at
w=360, fits within max_w=668 at w=700, label
line_w=524 ellipsised to max_w=52; light +
dark screenshots inspected). Remaining named:
Clock status line is painted unbounded
(draw_text at 24, h - 24; user-typed timer
minutes), so it can run past the window edge
at narrow widths (same visual-defect
pattern). Remaining named Partial/Missing
rows unchanged: Weather alerts outside the
US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.127 (Clock status line boxed)

Audit: draw_body painted the status line
unbounded via draw_text at (24, h - 24), and
"Timer set to {mins} minutes" takes
user-typed minutes; the 38-char line from a
17-digit entry measures line_w=270, so at
260 wide it ran past the window edge. Now:
the status ellipsises via draw_text_box into
the width left after the spacing_lg right
margin (status_max_w, max_w=220 at 260 wide,
ending 16 before the right edge; max_w=680
at the default 720-wide window, where it fits
unchanged), ink at the same origin. Proof:
scripts/v127-proof.sh V127_PROOF_OK (seeded
timer_secs = 0, no network: real Timer-tab
and field clicks, 17-digit entry typed,
Enter to set, status line_w=270 fits within
max_w=680 at w=720, real resize to w=260
ellipsises to max_w=220; light + dark
screenshots inspected). Remaining named:
Store detail/status pane name + version line
is painted unbounded (draw_text at px,
dy + 10; description below already boxed),
so it can run past the window edge at narrow
widths (same visual-defect pattern).
Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US,
Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.128 (Store detail pane name + version boxed)

Audit: the Browse detail pane painted
"{name} {version}" unbounded via draw_text at
(px, dy + 10) while the description below it
was already boxed to pw; the longest real
catalogue line (119 chars) measures line_w=942,
so it ran past the window edge even at the
default 980 wide (px=220, pw=740). Now: the
line ellipsises via draw_text_box into pw
(detail_name_max_w, max_w=740 at w=980 ending
20 before the right edge, max_w=480 at w=720,
fits unchanged within max_w=960 at w=1200),
ink at the same origin. Proof:
scripts/v128-proof.sh V128_PROOF_OK (real apt
catalogue, unique "upsidedowncake" search, row
click + Back, line_w=942 ellipsised at 980 and
720, fits at 1200; light + dark screenshots
inspected). Remaining named: Launcher Create
Launcher dialog status line is painted
unbounded (draw_text at 24, 302*s in a 470-wide
dialog; io-error status can carry a long slug
path), so it can run past the dialog edge
(same visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.129 (Create Launcher status boxed)

Audit: the Create Launcher dialog status line
painted unbounded via draw_text at (24, 302*s),
left of Cancel (x=250) in the 470-wide dialog;
the longest status (34 chars) measures
line_w=246 even at the default text size, so
its ink ended at 270, under Cancel (371 at
font_size 17). Now: the line ellipsises via
draw_text_box into the width before Cancel
after the spacing_sm gap (editor_status_max_w,
max_w=218 ending at 242), ink at the same
origin. Proof: scripts/v129-proof.sh
V129_PROOF_OK (real editor, Enter on empty
fields, line_w=246 and 371 ellipsised to
max_w=218; light + dark screenshots
inspected). Remaining named: Settings
About-app dialog name + version lines are
painted unbounded (draw_text at 116,34 and
116,132 in a 480-wide dialog; name/version
from the .desktop entry and dpkg), so a long
app name can run past the dialog edge (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.130 (About-app name + version boxed)

Audit: the About-app dialog name and version
lines painted unbounded via draw_text at x=116
in the 480-wide dialog, while the comment
between them was already boxed to w-140=340;
a seeded 38-char user .desktop name measures
name_w=465 and the real 51-char
libreoffice-common package+version line
version_w=388 even at the default text size
(621/591 at font_size 17), so both ran past
the dialog edge. Now: both lines ellipsise via
draw_text_box into the width left after the
spacing_xl right margin (about_app_line_max_w,
max_w=340 ending at 456, the comment's content
width), ink at the same origins. Proof:
scripts/v130-proof.sh V130_PROOF_OK (seeded
user .desktop override, version through dpkg
from the real system entry, both lines
ellipsised at default and font_size 17; light
+ dark screenshots inspected). Remaining
named: WM frame title node is centred clamped
only to the frame width with no traffic-light
cluster inset, so a long title's ink runs
under the traffic lights (visible in the
v0.0.130 screenshots; same visual-defect
pattern). Remaining named Partial/Missing
rows unchanged: Weather alerts outside the
US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.131 (WM frame title inset)

Audit: the WM frame title node was centred
clamped only to the frame width with no
traffic-light cluster inset, so a long title's
ink ran under the traffic lights (visible in
the v0.0.130 screenshots at font_size 17: the
44-char title measures text_w=505 in the
480-wide frame, inking from x=0; lights end at
64; 332 even at the default text size, wider
than the 328 between the insets). Now:
frame_title_geometry clamps the node between
symmetric cluster insets (cluster_w=76, title
ellipsises into [76, 404], still centred; a
fitting title inks unchanged). Proof:
scripts/v131-proof.sh V131_PROOF_OK (real About
window, 44-char title ellipsised at default
and font_size 17, short title node unchanged;
light + dark screenshots inspected). Remaining
named: Clock widget time + date lines painted
unbounded at fixed y in the 248-wide card, so
at larger text sizes the date overlaps the
time and runs past the card edge (visible in
the v0.0.131 screenshots; same visual-defect
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US,
Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.132 (Clock widget lines bounded)

Audit: the Clock widget time and date lines
painted unbounded via draw_text at 24,16
(font_size*2.6) and 24,62 in the 248-wide card,
so at font_size 17 the date ink (67..89)
overlapped the time ink (29..75) by 8 px and
ran past the comp-on card bottom (86), and the
date measured 239 px from x=24, ending at 263
past the 242 card edge (longest date 289,
ending at 313). Now: both lines ellipsise via
draw_text_box into the width left after the
spacing_xl right margin (clock_widget_geometry,
max_w=200 ending at 224), the date y derives
from the measured time ink bottom plus the
spacing_sm gap, and the card grows to keep the
spacing_md bottom margin (font_size 17:
date_y=78, card_h=117); default text size
geometry unchanged (date_y=62, card_h=92).
Proof: scripts/v132-proof.sh V132_PROOF_OK
(real Clock widget at default and font_size
17; light + dark screenshots inspected).
Remaining named: Weather widget temperature +
location-name lines painted unbounded at fixed
y in the 248-wide card, so at larger text sizes
a long location name runs past the card edge
(230 px at font_size 17, ending at 252; same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.133 (Weather widget lines bounded)

Audit: the Weather widget temperature and
location-name lines painted unbounded via
draw_text at 84,22 (font_size*2.3) and 22,82 in
the 248-wide card, so a long user-configured
location name ran past the card edge and under
the condition line at 84,84 (the real 18-char
"Thiruvananthapuram" measures 147 px even at
the default text size, ending at 169, and
230 px at font_size 17, ending at 252 past the
242 card edge; name/condition ink also ran past
the comp-on card bottom at font_size 17). Now:
the temperature ellipsises into the width left
after the spacing_xl right margin
(weather_widget_geometry, temp_max_w=140 ending
at 224) and the name into its column before the
condition line minus the spacing_sm gap
(name_max_w=54 ending at 76), the name y
derives from the measured temperature ink
bottom plus the spacing_sm gap, and the primary
block grows to keep the spacing_md bottom
margin (default primary_h=112, font_size 17
primary_h=121; default ink positions unchanged,
extra-location rows shift with the block).
Proof: scripts/v133-proof.sh V133_PROOF_OK
(real Weather widget with seeded long-location
cache at default and font_size 17; light + dark
screenshots inspected). Remaining named:
Weather widget extra-location rows ellipsise
into overlapping boxes (name 48+118 across the
label at 160, label 160+66 across the centred
temperature 196..230), so at larger text sizes
a long extra name/label runs under its
neighbours (222/124 px at font_size 17; same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.134 (Weather widget extra rows two-line)

Audit: the Weather widget extra-location rows
ellipsised into overlapping boxes on one line
(name 48+118 across the condition label at 160,
label 160+66 across the centred temperature
196..230), so a long extra name/label ran under
its neighbours (the real 18-char
"Thiruvananthapuram" measures 146 px at the
default text size and 222 px at font_size 17;
"Partly cloudy" 81/124 px, already past its 66
box; the temperature 38 px at font_size 17,
past its 34 box). Now: each extra row is two
lines — icon + name + temperature, then the
condition label full-width under the name
(weather_extra_row_geometry: temperature box
widens to its measured width against the
spacing_lg right margin ending at 232, name
ellipsises into 142/138 before it minus the
spacing_sm gap, label into the full 184, label
y from the name ink bottom plus spacing_xs,
row_h 45 default / 60 at font_size 17, card
grows by row_h + spacing_md per extra row; no
extra rows keeps the v0.0.133 geometry).
Proof: scripts/v134-proof.sh V134_PROOF_OK
(real Weather widget with seeded short primary
+ long extra location at default and font_size
17; light + dark screenshots inspected).
Remaining named: Up Next widget fixed 84 px
card, when line unbounded at y=60, so at larger
text sizes its ink runs past the card bottom
and a long date/time past the card edge (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.135 (Up Next widget lines bounded)

Audit: the Up Next widget was a fixed 84 px card
with the header and when line painted unbounded
via draw_text at 20,14 and 20,60 in the 248-wide
card (only the title ellipsised, into 208 at
20,36), and the empty-state line unbounded at
20,38, so at larger customised text sizes the
when ink ran past the comp-on card bottom (at
font_size 17 title ink 40..63, when ink 64..82
past the card bottom at 78; even at the default
text size the when ink ends at 75, only 3 px
above the card bottom) and a long date/time
string ran past the card edge (the longest when
form already measures 190 px at font_size 17).
Now: header, title, when and empty-state lines
all ellipsise into max_w=208 (never wider than
the old title box, ending at 228, and never
closer than the spacing_lg right margin to the
card edge), the title y derives from the
measured header ink bottom plus the spacing_sm
gap (upnext_widget_geometry; default title_y=36
unchanged, font_size 17 title_y=38), the when y
from the title ink bottom plus the spacing_sm
gap (default when_y=60 unchanged, font_size 17
when_y=69), and the card grows so the when ink
keeps its spacing_md bottom margin (default
card_h=87, font_size 17 card_h=103; default ink
positions unchanged, only the card taller).
Proof: scripts/v135-proof.sh V135_PROOF_OK
(real Up Next widget with seeded long-title
far-date event at default and font_size 17;
light + dark screenshots inspected). Remaining
named: Reminders widget fixed 22 px row step and
68+n*20 card with header/empty-state lines
unbounded, so at larger text sizes row ink
(23 px tall at font_size 17) overlaps the next
row and the empty-state ink runs past the card
bottom (same visual-defect pattern). Remaining
named Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.136 (Reminders widget lines bounded)

Audit: the Reminders widget header and
empty-state lines were painted unbounded via
draw_text at 20,14 and 20,40 in the 248-wide
card, the rows stepped a fixed 22 px and the
card was 68 + n*20, so at larger customised
text sizes the row ink overlapped the next row
(at font_size 17 row ink 23 px tall, 1 px into
the next row) and the empty-state ink ran past
the card bottom (44..67 at font_size 17 past
the comp-on bottom at 62; even at the default
text size it ends at 59, only 3 px above the
bottom), and a long header ran under the count
badge at x=196. Now: the header ellipsises
into 168 before the count column, the
empty-state line into 212 after the spacing_lg
right margin (ending at 232) and row labels
keep their old 182 box
(reminders_widget_geometry); the content y
derives from the measured header ink bottom
plus the spacing_sm gap (content_y=40 at both
sizes), the row step from the measured row ink
height plus the spacing_xs gap (default 22
unchanged, font_size 17 row_step=27), the
checkbox centres on the row ink, and the card
grows so the last line's ink keeps its
spacing_md bottom margin (empty card_h 71
default / 79 at font_size 17, 4-row card_h 148
default unchanged / 160 at font_size 17;
default ink positions unchanged). Proof:
scripts/v136-proof.sh V136_PROOF_OK (real
Reminders widget, empty state and four seeded
reminders due today at default and font_size
17; light + dark screenshots inspected).
Remaining named: Calendar widget fixed 232 px
card, month header unbounded at 20,14 and
weekday labels ellipsised into fixed 28 px
boxes ("Mo" measures 30 px at small_font_size
15), so at larger text sizes the weekday
labels clip and the fixed day-row step drifts
from the measured ink (same visual-defect
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US,
Voice Memos transcription, Reminders location,
Photos face/object search, Contacts CardDAV,
Files iCloud, Player AirPlay (proprietary).

## v0.0.137 (Calendar widget grid bounded)

Audit: the Calendar widget card was a fixed
232 px with the month header painted unbounded
via draw_text at 20,14 (font_size+1) and the
weekday/day labels ellipsised into fixed 28 px
boxes on a 31 px column step with a fixed 26 px
day-row step and a fixed today circle (centre
y+9, radius 12), so at larger customised text
sizes the weekday labels clipped (at font_size
17, small_font_size 15, "Mo" measures 30 px and
"We" 31 px, past the 28 box) and the today
circle drifted off the day ink (ink 5..20,
centre 12.5, old centre +9 sat 3.5 px high; even
at the default text size the ink centre is 8).
Now: the header ellipsises into 212 after the
spacing_lg right margin (ending at 232), the
column box widens to the widest measured
weekday/day label (default 28/step 31, the old
grid exactly; font_size 17 box 31/step 30, grid
ending at 227 inside the spacing_lg margins,
calendar_widget_geometry), the weekday/day row
y and the day-row step derive from the measured
ink plus spacing gaps, the today circle centres
on today's measured day ink (default centre
13.5,8 instead of the fixed 14,9; font_size 17
15,12.5), and the card grows so the last row
keeps its spacing_md bottom margin (never below
232; 6-row month at font_size 17 card_h 233).
Proof: scripts/v137-proof.sh V137_PROOF_OK (real
Calendar widget at default and font_size 17;
light + dark screenshots inspected). Remaining
named: Weather widget empty state fixed geometry
— "Open Weather to load the forecast." measures
220 px even at the default text size (336 px at
font_size 17) in a fixed 140 px box at 84,56, so
it always truncates, with fixed y 30/56 lines in
the fixed 104 px empty card and a fixed 150 px
condition-line box (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.138 (Weather widget empty state wraps)

Audit: the Weather widget empty state sat at
fixed y 30/56 in the fixed 104 px card, the hint
ellipsised into a fixed 140 px box at 84,56 — it
measures 220 px even at the default text size
(336 px at font_size 17), so "Open Weather to
load the forecast." always truncated; the primary
condition line ellipsised into a fixed 150 px box
ending at 234, only 8 px from the comp-on card
edge, and the real "Thunderstorm · 12m ago"
measures 154 px even at the default text size
(233 px at font_size 17). Now: title, hint and
condition line share max_w=148 after the
spacing_lg right margin (ending at 232,
weather_empty_widget_geometry / sub_max_w), the
hint wraps into it in full (2 lines default, 3 at
font_size 17, never truncated), the hint y derives
from the measured title ink plus the spacing_sm
gap, and the empty card grows so the wrapped hint
ink keeps its spacing_md bottom margin (default
card_h 104 unchanged, font_size 17 card_h 138).
Proof: scripts/v138-proof.sh V138_PROOF_OK (real
Weather widget empty state at default and
font_size 17 plus a seeded Thunderstorm cache for
the condition bound; light + dark screenshots
inspected). Remaining named: Clock World Clock
hero lines are painted unbounded at 176,96 /
176,118 / 176,156 at fixed y, so at larger
customised text sizes the date ink (161..183 at
font_size 17) overlaps the time ink (130..169)
and the longest date measures 283 px from x=176
(same visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.139 (Clock World Clock hero bounded)

Audit: draw_world painted the "Local Time"
title, the big local time and the weekday/date
line unbounded via draw_text at x=176 with
fixed y 96/118/156, so at font_size 17 the
date ink (161..183) overlapped the time ink
(130..169), and the longest date ("Wednesday
30 September", 283 px at font_size 17, 187 px
even at the default text size) ran past the
edge at narrow widths. Now: all three lines
ellipsise into max_w=528 after the spacing_lg
right margin (ending at 704 in the default
720-wide window, hero_geometry), the time y
derives from the measured title ink bottom
plus the spacing_sm gap (never above the old
118) and the date y from the measured time
ink bottom plus the spacing_sm gap (never
above the old 156; default positions
unchanged, font_size 17 date_y=172 with date
ink 177..199, clear of the city rows at
248); the hero scene node now reaches
CITY_TOP instead of ending at y=190, which
clipped the moved date ink. Proof:
scripts/v139-proof.sh V139_PROOF_OK (real
Clock at default and font_size 17 plus a
320-wide resize where all three lines
overflow max_w=128 unbounded; light + dark
screenshots inspected — date fully visible
clear below the time). Remaining named:
Clock Add-city label is painted unbounded at
24,h-76, so at font_size 17 its ink
(bottom rel 27) overlaps the field at h-54
and its 419 px width runs past narrow edges;
Clock alarm-row time is unbounded at x=24
(104 px at font_size 17, ending at 128 under
the label at x=110) (same visual-defect
pattern). Remaining named Partial/Missing
rows unchanged: Weather alerts outside the
US, Voice Memos transcription, Reminders
location, Photos face/object search, Contacts
CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.140 (Clock Add-city label + alarm-row time bounded)

Audit: draw_world painted the "Add city (IANA
zone, e.g. Asia/Karachi)" label unbounded via
draw_text at (24, h-76) with the field at h-54, so
at font_size 17 its ink bottom (rel 31) overlapped
the field and its 405 px width ran past narrow
edges; draw_alarms painted the alarm time
unbounded at x=24 in font_size*1.7 bold with the
label at fixed x=110, so at font_size 17 the 99 px
time ended at 123 under the label. Now: the
Add-city label ellipsises into max_w=680 after the
spacing_lg right margin and its y derives from the
measured ink bottom plus the spacing_xs gap above
the field (default label_y=h-78 ink bottom h-58,
font_size 17 label_y=h-89 ink 478..502 clear of
the field at 506; add_city_geometry); the alarm
label x derives from the measured time width plus
the spacing_sm gap, never left of the old 110
(default time_w=63 label_x=110 max_w=464
unchanged, font_size 17 time_w=99 label_x=131
max_w=443 ending at 574 before the pill;
alarm_row_geometry) and the time ellipsises before
the label. Proof: scripts/v140-proof.sh
V140_PROOF_OK (seeded alarms, real Clock at
default and font_size 17 plus a 320-wide resize
where the label overflows max_w=280 unbounded;
light + dark World Clock and Alarms screenshots
inspected — label clear above the field, alarm
label clear right of the time). Remaining named:
Clock "New alarm" heading overlaps its fields at
font_size 17 and city-row name/tz lines overlap
each other at font_size 17 (same visual-defect
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.141 (Clock city-row lines + New-alarm heading bounded)

Audit: draw_world centred the city name ink in a
fixed 22 px box at the row top and the tz ink in
a fixed 19 px box at y+21, so at font_size 17
the name ink (18 px, 24 px with a descender)
left a 0.5 px gap to the tz ink (20 px) and
Tokyo's name ink overlapped it by 2.5 px;
draw_alarms painted the "New alarm" heading
unbounded at (24, h-128) with the fields at
h-104, so at font_size 17 its ink bottom (rel
25) overlapped the fields. Now: the tz box
drops so its ink clears the name ink bottom by
the spacing_xs gap, both boxes rising together
if the tz ink would pass y+46 (default boxes
unchanged, font_size 17 tz_box_y=y+25, Tokyo
row rises 2 px; city_lines_geometry, city-row
scene node reaches 4 px above the row); the
heading ellipsises into max_w=680 after the
spacing_lg right margin with its y derived from
the measured ink bottom plus the spacing_xs gap
above the fields (default heading_y=h-128,
font_size 17 heading_y=h-133 ink 434..452 clear
of the fields at 456; new_alarm_geometry).
Proof: scripts/v141-proof.sh V141_PROOF_OK
(seeded alarms, real Clock at default and
font_size 17 plus a 320-wide resize; light +
dark World Clock and Alarms screenshots
inspected — city lines separated, heading clear
above the fields). Remaining named: Clock tab
labels and day-of-week/Sound buttons ellipsise
at font_size 17 in their fixed-width buttons
(same visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.142 (Clock tab + day/Sound buttons sized to labels)

Audit: draw_body painted the four segmented tabs
in fixed 118 px buttons and draw_alarms the
seven day buttons in fixed 46 px buttons (52 px
pitch, Sound fixed x=396 w=110), so at
font_size 17 the tab labels ellipsised ("World
...", "Stopwa..."), every day label ellipsised
to "..." and "Sound: Default" truncated — and
even at the default text size the widest day
label (31 px) and Sound label (102 px) never
fitted inside the insets. Now: the equal tab
width derives from the widest measured label
plus row_padding_x insets (never narrower than
118; default 118 unchanged, font_size 17 147
ending at 630; tab_width) and the day width
from the widest measured day label plus compact
selection_padding_x insets with spacing_xs pitch
gap, Sound following after a spacing_sm gap
widened to its measured label plus row_padding_x
insets (default row 47/51/385/122 ending 507,
font_size 17 65/69/511/179 ending 690;
day_row_geometry); both rows cap inside the
spacing_lg right margin at narrow widths.
Proof: scripts/v142-proof.sh V142_PROOF_OK
(seeded alarms, real Clock at default and
font_size 17 plus a 320-wide resize; light +
dark World Clock and Alarms screenshots
inspected — all tab/day/Sound labels legible).
Remaining named: Clock Timer "Minutes" label
under its field and timer preset buttons
ellipsising at font_size 17 (same visual-defect
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.143 (Clock Timer label/presets sized to labels)

Audit: draw_sw_timer painted "Minutes" unbounded
at x=24 with its field fixed at x=90,
Set/Start/Reset fixed at x=172/290/408 w=110 and
the six presets in fixed 78 px buttons on an
86 px pitch, so at font_size 17 the 87 px label
ran under the field, "60 min" (73 px) ellipsised,
and the big countdown ink (bottom 228) ran under
the fixed control row at y=218. Now: the field x
derives from the measured label plus the
spacing_sm gap (never left of 90), buttons follow
after spacing_sm gaps, the equal preset width
from the widest measured preset label plus
row_padding_x insets (never narrower than 78),
and the control row drops to clear the measured
countdown ink by spacing_sm (default unchanged;
font_size 17 field_x=119, preset 93/101 ending
622, control_y=236; timer_geometry +
timer_row_ys); both rows cap inside the
spacing_lg right margin at narrow widths.
Proof: scripts/v143-proof.sh V143_PROOF_OK
(seeded alarms, real Clock at default and
font_size 17 plus a 320-wide resize; light +
dark Timer screenshots inspected — label,
presets and countdown all clear). Remaining
named: Clock Stopwatch elapsed ink under its
button row and unbounded lap / "No alarms" lines
at font_size 17 (same visual-defect pattern).
Remaining named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.144 (Clock Stopwatch row/laps + empty-Alarms line bounded)

Audit: draw_sw_timer painted the big elapsed at
y=130 at font_size*4 with Start/Lap/Reset fixed
at y=220 and lap lines unbounded via draw_text
from y=270, so at font_size 17 the elapsed ink
(bottom 228) ran under the buttons and the fixed
button row ended at 370 in a 320-wide window;
draw_alarms painted "No alarms — add one below."
unbounded at x=24 (308 px at font_size 17). Now:
the control row drops to clear the measured ink
by the spacing_sm gap (never above 220), the lap
top follows 50 px below it (never above 270; lap
scrollbar/visible-rows math takes the derived
top), buttons shrink equally inside the
spacing_lg margin, and lap lines plus the empty
line ellipsise into the width left after that
margin (default unchanged; font_size 17
control_y=236 lap_top=286; stopwatch_geometry +
no_alarms_max_w); both cap inside the margin at
narrow widths. Clock has no unbounded draw_text
left. Proof: scripts/v144-proof.sh V144_PROOF_OK
(no seeded alarms, real Stopwatch run with two
laps at default and font_size 17 plus a 320-wide
resize; light + dark Stopwatch and empty-Alarms
screenshots inspected — ink, laps and empty line
all clear). Remaining named: Voice Memos status
lines unbounded draw_text (same visual-defect
pattern). Remaining named Partial/Missing rows
unchanged: Weather alerts outside the US, Voice
Memos transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.145 (Voice Memos status lines bounded)

Audit: draw_body painted the Recording line,
"No microphone found — playback only", the
device label (all at x=24), the trim range
label at x=146 and "Waveform available for
PCM WAV memos" at x=24 unbounded via
draw_text — the last unbounded draw_text in
the app. Measured: at the default text size
every line fits (177/269/179/145/254 px); at
font_size 17 the trim label (231 px, ending
377) ran under the Save Copy button at x=330
even at 760 wide, and the No-microphone
(419 px) and waveform (385 px) lines ran past
a 320-wide window. Now: the x=24 lines
ellipsise into the width left after the
spacing_lg right margin (720 default / 280 at
320 wide) and the trim label into the smaller
of that bound and the space before Save Copy
less the spacing_sm gap (176 default, ending
322; 158 at 320 wide), ink at the same
origins (voice_lines_geometry). Voice Memos
has no unbounded draw_text left. Proof:
scripts/v145-proof.sh V145_PROOF_OK (seeded
non-PCM memo, no microphone, Trim… clicked
for real at default and font_size 17 plus a
320-wide resize; light + dark screenshots
inspected — all lines legible, trim label
clear of Save Copy). Remaining named: Music
now-playing lines unbounded draw_text (same
visual-defect pattern). Remaining named
Partial/Missing rows unchanged: Weather
alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.146 (Music now-playing lines bounded)

Audit: the player bar painted the no-backend
line and elapsed clock at px=248, "Volume
N%" at bx=px+pw-250 and the EQ preset name
at ex+spacing_lg+92 unbounded via draw_text.
Measured (Inter): at the default text size
"Volume 100%" (85 px) already ran 1 px under
the volume slider fixed at bx+84; at
font_size 17 the no-backend line is 519 px
(past a 760-wide window's edge), the elapsed
clock 115 px (under Shuffle at px+96),
"Volume 100%" 126 px (42 px under the
slider) and the "Equaliser" heading 113 px,
so the preset name overlapped the heading
ink by 21 px. Now: every line ellipsises
into a derived bound and the neighbours move
instead of canonical labels truncating —
Shuffle/Repeat/EQ shift right for the
elapsed clock, the slider shifts right of
"Volume 100%" (volume block shifting left
if needed, drag hit-test sharing the painted
slider x), the preset name starts after the
measured heading (music_lines_geometry /
eq_lines_geometry). Default geometry
unchanged except the slider 9 px right
(slider_x=719); font_size 17 shuffle_off=
123, vol_x=622, preset_off=137; bounds cap
inside the margins at 320 wide. Proof:
scripts/v146-proof.sh V146_PROOF_OK (seeded
volume 100 + Treble Booster, ffplay off PATH
so the no-backend line shows, EQ clicked for
real at default and font_size 17 plus a
320-wide resize; light + dark screenshots
inspected — heading/preset separated, all
lines legible whole, Volume 100% clear of
the slider). Remaining named: Music
Shuffle/Repeat/EQ and EQ preset buttons
truncate at font_size 17 (sized-to-labels
pattern), then sidebar Library/Playlists/Up
Next labels unbounded draw_text. Remaining
named Partial/Missing rows unchanged:
Weather alerts outside the US, Voice Memos
transcription, Reminders location, Photos
face/object search, Contacts CardDAV, Files
iCloud, Player AirPlay (proprietary).

## v0.0.147 (Music Shuffle/Repeat/EQ + EQ preset buttons sized to labels)

Audit: the player-bar buttons were fixed at
78/108/44 px and the EQ preset buttons at the
music_eq_preset_button_width token (132 px),
labels ellipsising inside row_padding_x insets
(boxes 58/88/24/112). Measured (Inter): at the
default text size every label fits (Shuffle 48,
widest Repeat 83, EQ 19, widest preset 102); at
font_size 17 they measure 74/132/31/160 and all
truncated. Now: each button is the larger of its
old width and its widest canonical label plus
the insets (music_buttons_geometry /
eq_preset_geometry); the preset grid wraps to 3
per row / 4 rows and the EQ panel grows to 317
to keep the sliders inside it (267 at default, 1
px over the token for the bottom margin); the
sized Shuffle row (313 px) cannot fit beside
elapsed + volume at font_size 17 in a 900-wide
window (243 px available), so the player bar
grows a second row for it (96 → 138) instead of
truncating any label, with list/scene/EQ-panel
geometry following the derived bar height; at
320 wide the row and preset buttons cap inside
the margins. Proof: scripts/v147-proof.sh
V147_PROOF_OK (EQ clicked at default size; at
font_size 17 the Treble Booster preset and EQ
buttons clicked at their new positions; 320-wide
resize; light + dark screenshots inspected —
every label legible whole). Remaining named:
Music sidebar Library/Playlists/Up Next labels
unbounded draw_text, then the sidebar Rename
button truncating and the sidebar status line
clipping at font_size 17. Remaining named
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.148 (Music sidebar headings/rows bounded, Rename/Delete sized, status lifted)

Audit: Library/Playlists/Up Next headings and
Songs/Albums/Artists rows were unbounded
draw_text; Rename/Delete were fixed 96 px
half-widths ellipsising inside row_padding_x
insets (Rename label 88 px at font_size 17, so
"Rena…"); the two-line status at fixed h-48
clipped at the bottom edge (56 px tall at
font_size 17). Now headings box inside the
16 px margins (192), browse rows inside their
bubble (184), Rename/Delete size to their
labels plus compact selection_padding_x
insets (104/88 at font_size 17, Delete's
slack funding Rename's growth; 96/96 at
default), and the whole playlist form stack
lifts by the status excess (16 px at
font_size 17) with the sidebar partition
shrinking to match, so the status keeps its
bottom margin whole. No unbounded draw_text
remains in markhor-music. Proof:
scripts/v148-proof.sh V148_PROOF_OK (seeded
playlist + queue; Rename clicked at its sized
position, playlist renamed for real through
it; narrow 120 px sidebar caps; light + dark
screenshots inspected — Rename/Delete and
the two-line status legible whole).
Remaining named: unbounded draw_text sweep
continues in other apps (markhor-files next by
count), then per-app Partial/Missing rows
unchanged: Weather alerts outside the US,
Voice Memos transcription, Reminders
location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player
AirPlay (proprietary).

## v0.0.149 (Files text bounded everywhere, buttons sized)

Audit: 40 unbounded draw_text sites remained in
markhor-files. Measured at font_size 17: Smart
Folders 137 / Documents 123 past a narrow
sidebar, date value 171 in a 164 column box,
Columns 86 in an 80 view button, Move to Trash
131 in 110, This Folder 101 in the 92 chip,
Permissions 135 under the Get Info value column
at 128, smart-folder hint 481 in a 384 dialog
box, Connect 91 in 84, "No smart folders" 180
wider than the sidebar margins. Now: no
unbounded draw_text remains in markhor-files; every
site boxes into a derived bound, the Name
column yields so the date box is 179, toolbar/
view/chip/trash/dialog buttons size to labels
plus row_padding_x insets with neighbours
shifting, the info value column shifts to 163,
dialogs widen to 537, field carets clamp, and
the empty smart-folder row reads "None yet".
Default geometry unchanged except the scope
chip 92→94. Proof: scripts/v149-proof.sh
V149_PROOF_OK (list view seeded long names;
Get Info and smart dialog opened for real;
Documents clicked; narrow 640/140 caps; light +
dark screenshots inspected — all canonical
labels legible whole). Remaining named:
unbounded draw_text in Settings/Photos (14
each), then Weather (13); per-app
Partial/Missing rows unchanged: Weather alerts
outside the US, Voice Memos transcription,
Reminders location, Photos face/object search,
Contacts CardDAV, Files iCloud, Player AirPlay
(proprietary).

## v0.0.150 (orphan spin after session death fixed)

Owner incident 2026-12-14: markhor-calendar orphaned by an
RDP teardown spun at 99.3% CPU for 2 days (load ~1.0
on the 2-core VPS, RDP stuttering). Root cause:
markhor-appkit::poll_event swallowed X errors with no
sleep, so all 18 appkit apps busy-spun forever once
their display died; shell surfaces already exited on
Err (all poll sites audited). Fix at the shared layer:
poll_event exits on display loss; markhor-session also
sweeps this session's markhor-* apps (same uid + exact
DISPLAY) on logout/display-loss, SIGTERM then SIGKILL
survivors; markhor-ipc accept loop backs off on error.
Proof scripts/v150-proof.sh V150_PROOF_OK (display
kill → all apps exit ≤5 s; logout with X alive → zero
markhor-* remain). 394/394 tests, DAILY_DRIVER_OK, audits
green, V149 neighbour green. No UI change.

## v0.0.151 (white-flash on movement fixed)

Owner "white shutters appears on moements": compositor
painted bg-first onto the visible overlay unpaced with
300 ms full-screen settle repaints per ConfigureNotify,
so RDP/capture sampled half-erased scenes. Now:
offscreen back buffer + damage-rect SRC present,
region-scoped settle during motion with one full
settle after motion stops, comp-on paints paced to
the frame_fps token (60; Settings > Motion > Frame
rate 30/60/120). Comp-off: theme-surface
background_pixel on app/frame/popup windows,
backing_store=Always, staging-pixmap + CopyArea
presents. Proof scripts/v151-proof.sh: dropouts
comp-on 213 -> 0, comp-off black-spike frames -> 0
(drag/resize/Control Center/app open-close, every
frame sampled). 394/394 tests, DAILY_DRIVER_OK,
audits green (tokens=101, controls=49), V150
neighbour + comp-repaint proofs green, perf ceilings
hold. Owner RDP playtest remains the acceptance gate.

## Owner round 2 close-out (v0.0.224-v0.0.234, 2026-12-17)

Final sweep re-ran every slice proof on the current
build (comp-off dark = owner RDP config, + light/
font17): scrollbar drag, Dock area/black border/icon
gap, icon packs (7 listed, zero letter tiles), spacing/
clipping, readable names + About, wallpaper modes/
preview/open panel, polkit auth sheet (simulated),
Settings depth waves 1-2, GTK replacement (13/15
surfaces PASS, 2 BLOCKERs). v0.0.234 fixed a narrow-
width Settings panic, dishonest keyring labelling, and
a stale customisation guide. Not accepted until the
owner RDP playtests; test-VPS SSH was lost in the
v0.0.233 incident, so v0.0.234 is not installed there.

Deep Settings pages: Storage, Bluetooth, Displays,
Sound, Network, Users, Date & Time, Printers &
Scanners, Keyboard, Mouse & Trackpad, Battery.
Thinner (real controls, shallower than macOS):
General, Privacy & Security, Focus, Notifications,
Spotlight, Control Center, Screen Saver, Lock Screen,
Accessibility, Motion & Animation, Menu Bar, Scrolling
& Pagination, Login Items, Default Apps, Software
Update, Language & Region, Theme Editor, Appearance,
Desktop & Dock, Wallpaper, About.

Honest gaps / owner decisions: Span + per-display
wallpaper (no multi-display model yet); no own Secret
Service (gnome-keyring suppressed — secret-storing apps
have no service in Markhor until the owner commissions
one); correct-password polkit path needs the owner's
real session; Settings narrower than ~640px clips
controls; suspend-after-idle not wired; scanner
listing only (no scan flow); Caps Lock remap only;
automatic timezone not location-based; autologin/guest
editing LightDM-only; avatar is ~/.face only; Qt theme
generation deferred; portal ScreenCast not implemented;
partition creation not offered; bundled terminal/
Mousepad/Ristretto/Firefox internals theme+portal only;
hardware paths (Bluetooth/Sound/Network/printers/
battery charge limit/libinput) fixture-proved only.
