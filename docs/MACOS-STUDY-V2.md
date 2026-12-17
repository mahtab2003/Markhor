# SPDX-License-Identifier: GPL-3.0-or-later
# macOS Study v2 (2026-12-09) — feature inventory for Markhor v0.0.8

Owner order (2026-12-09, addendum 2): "study mac os desktop again
to implement same features except AI stuff". This inventory maps
every current-macOS (Tahoe-era) desktop feature and System Settings
pane to Markhor status: **implemented** / **v0.0.8** (in this phase) /
**later** / **out-of-scope** (with reason). Apple Intelligence,
Siri AI features, AI writing tools and Image Playground are
**excluded by owner order** and are listed only to record the
exclusion.

## Excluded by owner order (AI)

| macOS feature | Status |
|---|---|
| Apple Intelligence (system-wide) | EXCLUDED — owner order |
| Siri AI / generative answers | EXCLUDED — owner order (a plain command launcher already exists as Spotlight) |
| Writing Tools (AI rewrite/proofread) | EXCLUDED — owner order |
| Image Playground / Genmoji | EXCLUDED — owner order |
| Notification summaries (AI) | EXCLUDED — owner order (plain grouping stays) |

## Desktop / shell features

| macOS feature | Markhor status |
|---|---|
| Menu bar (app menus, status items, clock → Notification Center) | implemented (app name v0.0.7; clock→NC click proof pending) |
| Dock (magnification, recents, minimise to Dock, drag resize) | implemented; recents implemented v0.0.9 (dock.toml show_recents, recent-apps store); minimise effect choice (scale/slide) + auto-hide delay v0.0.9 |
| Launchpad / Applications UI | implemented (frosted grid); pagination + page dots implemented v0.0.8 |
| Mission Control + Spaces | implemented v0.0.7 (live thumbnails); Space create/remove on hover = later |
| Spotlight (apps, files, calc, conversions) | implemented; conversions = later |
| Notification Center + widgets | implemented; ecosystem widgets implemented v0.0.8 |
| Control Center | implemented (frosted v0.0.7); tile glyphs implemented v0.0.8 |
| Finder (icon/list/column/gallery views, tags, Quick Look) | icon/list implemented; column + gallery implemented v0.0.8; tags/favourites implemented v0.0.8; images/PDFs open in markhor-preview v0.0.8 |
| Window tiling (drag to edges, quarter/half) | implemented (drag-proof) |
| Stage Manager | later (no owner demand yet; Spaces cover the need) |
| Lock screen / login window | implemented (v0.0.7 polish); user switching = later |
| Screenshots (⌘⇧3/4/5 toolbar, floating thumbnail, annotate) | markhor-screenshot implemented v0.0.8 |
| Preview (images/PDF, markup) | markhor-preview implemented v0.0.8 |
| QuickTime-style media playback | via markhor-music (audio) implemented v0.0.8; video = later |
| AirDrop / AirPlay / Continuity / Handoff | out-of-scope — Apple-ecosystem protocols, no Linux counterpart service on the box |
| iCloud / Apple Account sync | out-of-scope — Apple service; Markhor data is local by design |
| Time Machine | out-of-scope for the DE itself (system backup tool territory); Files keeps no shadow copies |
| Siri (non-AI voice control) | out-of-scope — no local speech stack on the box; excluded with the AI order in practice |

## Ecosystem apps (macOS → Markhor)

Mapped app-by-app in docs/PLAN-V4-ECOSYSTEM.md: Notes, Calendar,
Reminders, Photos, Music, App Store (markhor-store), Calculator, Clock,
Weather, Preview, Screenshot; Mail/Messages/FaceTime out-of-scope
unless a real backend exists (see plan §5).

## System Settings panes → markhor-settings

| macOS pane | Markhor status |
|---|---|
| Appearance (mode, accent, text size) | implemented; text size proven v0.0.14 (P2): +2 pt grows measured ink in Settings, menus, Files, Notes, Clock and the panel — the owner-reported "text size does not change in most places" is closed |
| Accessibility → Motion (Reduce Motion) | implemented v0.0.7 (Motion & Animation page) |
| Animation speed (not a macOS pane; owner order) | implemented v0.0.7 (animation_scale token, measured proof) |
| Desktop & Dock | implemented (size, magnification, autohide, position note) |
| Mouse / Trackpad (pointer speed, scroll direction, natural scrolling, double-click speed) | Mouse page exists (xset); scroll direction + smooth scrolling + double-click tokens implemented v0.0.8; cursor theme picker proven live v0.0.14 (P4): switching Adwaita ↔ WhiteSur changes the on-screen root cursor image (XFixes hash differs and restores) |
| Keyboard (repeat rate/delay, shortcuts) | implemented (xset via keyboard.toml); ecosystem shortcut list implemented v0.0.8 (Settings → Keyboard) |
| Scrollbar behaviour (always / automatic / when scrolling; click-in-scrollbar action) | implemented v0.0.8 (shared tokens honoured by Launchpad, Files, Photos, Notification Center) |
| Displays (resolution, brightness) | implemented v0.0.9: real RANDR mode list + apply (xrandr), scaling 75–200%, persisted in display.toml, re-applied at login by markhor-session; live RANDR resize handled by WM/panel/dock/widgets. Brightness control = not available (no backlight device on test boxes — page states this honestly) |
| Sound (output volume) | implemented (pactl) |
| Network / Bluetooth | pages exist, probe-backed honest states; real toggling = later (no radios on test boxes) |
| Notifications (per-app, Do Not Disturb) | implemented v0.0.9: DND + per-app switches (notify.toml disabled_apps), honoured by markhor-notify (dropped apps log NOTIF_DROPPED, no banner, no history) |
| Battery / Energy | page exists (probe-backed) |
| Privacy & Security | page exists (informational); real permission system = out-of-scope (X11 has no per-app permission model) |
| Users & Groups | page exists (informational) |
| Lock Screen (require password delay, screen saver) | implemented v0.0.9: lock.toml lock_idle_minutes (0 = never) drives markhor-session's idle watcher (MIT-SCREEN-SAVER idle time) → markhor-lock; Settings → Lock Screen page |
| Wallpaper / Screen Saver | implemented v0.0.9: markhor-saver (blurred wallpaper + dim + token Ken Burns drift, clock; any input dismisses → lock screen when a password is required, else the session); saver_idle_minutes token |
| Control Center (module picker) | later |
| Siri & Spotlight settings | Spotlight result-kind toggles implemented v0.0.9 (search.toml: apps/files/calc, read live by markhor-search); Siri EXCLUDED (AI) |
| General (About, Software Update, Storage, Sharing) | About implemented; update/storage = later |

## Standing visual rule (addendum 2)

No black/white broken spaces: every release screenshot set is
scanned by scripts/audit-broken-spaces.py; empty states must be
designed (centred icon + caption), never blank surfaces.

## v0.0.9 additions (2026-12-09)

| Feature | Status |
|---|---|
| Hot Corners (per-corner action: Mission Control / Launchpad / Notification Center / Lock Screen / Show Desktop / none) | implemented v0.0.9 (corners.toml; WM polls the pointer, edge-triggered; Settings → Desktop & Dock pickers) |
| Sound alert (audible bell toggle) | implemented v0.0.9 (sound.toml bell → xset b, re-applied at login) |
| Lock on sleep | skipped — no sleep/suspend stack on the test boxes (Xvfb/VPS); nothing to hook honestly |
| Spaces create/remove on hover | later — Spaces switching exists; create/remove needs a WM workspace-model change, not demanded yet |
| Control Center module picker | later — module set is fixed; a picker without more modules would be a dead control |
| Network / Bluetooth real toggling | later — no radios on test boxes; pages stay probe-backed and honest |

## v0.0.10 additions (2026-12-09)

| Feature | Status |
|---|---|
| Contacts (markhor-contacts) | implemented v0.0.10: vCard store (contacts.json in the app data dir), add/edit/delete, search, .vcf import/export, Spotlight-indexed names |
| Stickies (markhor-stickies) | implemented v0.0.10: persistent desktop notes, per-note colour cycle, drag by the header band, restored at login at the saved position; daemon exits when the store is empty (RSS budget) |
| Maps (markhor-maps) | implemented v0.0.10: OpenStreetMap tiles (curl, disk cache capped by maps.toml cache_mb, default 64 MB, oldest-first eviction), Nominatim search, centre pins persisted, drag pan + wheel zoom, designed offline/no-tiles state |
| Podcasts (markhor-podcasts) | implemented v0.0.10: RSS subscriptions, episode lists, ffplay playback via the markhor-music plumbing, per-episode progress persisted and resumed; ships with NO preloaded feeds |
| Voice Memos (markhor-voicememos) | implemented v0.0.10: ffmpeg capture probe (Pulse then ALSA); honest designed "No microphone found" state where no device exists; recordings listed with durations, playable, deletable |
| Font Book (markhor-fonts) | implemented v0.0.10: fontconfig families/styles (fc-list), pangram preview at 12–48 px, read-only |
| QuickTime-style video player (markhor-player) | implemented v0.0.10: ffplay-backed (ffplay owns the video window; markhor-player is the control window: open/play/pause/stop/seek-by-restart); Files routes video mime types to it. The study row "QuickTime-style media playback: video = later" is now closed |
| macOS Terminal styling | implemented v0.0.10: Pro (translucent black) + Basic (white) xfce4-terminal profiles rendered from theme tokens by markhor-session at login and by Settings → Appearance; macOS-style greeting ("Last login: … on ttysNNN") + `%` prompt via session-scoped bashrc/.zshrc the .deb ships (user's global shell config untouched) |
| Dock magnification | implemented v0.0.10: cosine-falloff magnification, token-sized, Settings → Desktop & Dock toggle; default OFF (macOS default) |
| Genie minimise | implemented v0.0.10 as an approximation: bottom-anchored funnel (width/x on smoothstep, height squash delayed) toward the Dock; Settings → Desktop & Dock minimise effect: scale / slide / genie. True genie warps a mesh; X11 window geometry cannot — recorded here as the honest limit |
| Popup shadow margin (owner defect K) | fixed v0.0.10 in the shared layer: markhor_render::popup_margin (shadow_radius×2 + \|offset_y\| + 2) around every popup card (panel menus, Control Center, notify banners, Spotlight, Dock, widget cards); pixel-proven in scripts/popup-geometry-proof.sh |
| Window corner transparency (owner defect L) | fixed v0.0.10: frames are depth-32 ARGB windows; the compositor composites framed windows through rounded-corner alpha masks; X Shape bounding regions cover the non-composited path; pixel-proven (corner pixels = wallpaper, not black) |
| Control text alignment (owner defect M) | fixed v0.0.10 in markhor-render: ink-metrics helpers (text_ink / draw_text_vcenter / draw_text_box_vcenter); every control surface migrated; pixel-proven (centroid deltas ≤ 0.82 px) |

### Deliberately NOT cloned (owner-visible decisions, item H1)

| macOS app | Decision | Reason |
|---|---|---|
| Safari | not cloned | Firefox is the session browser; a second browser engine is out of scope and WebKitGTK would break the RSS budget |
| TV / Books stores | not cloned | no content backend exists to sell/serve media; a storefront with nothing behind it would be a fake surface |
| Chess | not cloned | a game, not desktop infrastructure; no engine bundled |
| Home | not cloned | no HomeKit-compatible hub/backend on Linux test boxes |
| Find My | not cloned | depends on Apple's device network; no counterpart service |
| Shortcuts | not cloned | automation runtime is a separate product-class effort; Markhor's IPC (markhorctl) covers scripting needs for now |
| Mail / Messages / FaceTime | not cloned | standing owner rule: out unless a real backend exists |

## v0.0.11 additions (items I + J)

| Area | State | Notes |
|---|---|---|
| Context menus (desktop, Dock, Files, Notes, Photos, Music, Podcasts, Store, Reminders, Contacts, Stickies, Calculator, Clock, Maps, Calendar, Preview, Voice Memos) | implemented | One shared markhor-appkit component (frosted, submenus, checked/disabled genuine-state rows, keyboard navigable); every item performs a real action — audited per app in STATUS.md v0.0.11 |
| Finder-grade Files (Get Info, clipboard, sort, Quick Look, Open With, search scopes, eject) | implemented | phase3 + context-menu proofs assert real on-disk effects |
| App Center (Browse / Installed / Updates tabs) | implemented | Installed from .desktop ∩ dpkg; Updates via PackageKit with a labelled apt fallback (error shown verbatim) |
| Hardware labels (Wi-Fi / Bluetooth / Sound / Backlight / Battery) | implemented | Probe-all-sources with truthful found-via labels and host-managed states; no control is offered that cannot act |
| Compositing on software rendering | implemented | COMP_DECISION probe + token + env override; comp-off shell surfaces paint wallpaper backdrops / drop popup margins so nothing renders as black boxes |

## v0.0.12 additions (items N0–N8, 2026-12-09)

| Area | State | Notes |
|---|---|---|
| Store auth in a real session (N1) | implemented | lxpolkit session agent autostart (mate-polkit crashes under Markhor); Store install/remove proven end-to-end in the owner's session. Note: the owner's `markhor` account is not in sudo, so installs prompt for an administrator password — polkit policy, not a bug |
| Launcher correctness (N3) | implemented | Terminal=true honoured, no silent launch failures (every failure surfaces), Spotlight space-keycode bug fixed |
| First-party icons (N4) | implemented | 21 branded Markhor icons + permanent clean-root resolver gate (ICON_CLEANROOT_OK); librsvg2-bin is a hard Depends |
| Global menus (N5) | implemented | X-property menus for all 17 Markhor apps (see FEATURE-MATRIX.md transport note) |
| Mission Control completion (N6) | implemented | Live thumbnails, Spaces switching |
| Feature matrix (N7) | implemented | docs/FEATURE-MATRIX.md — every app row carries a reason for anything not done |
| Rebindable key bindings (N8) | implemented | 16 bindings, Settings → Keyboard Shortcuts page, live re-grab |
| VPS smoke cleanup (N0) | implemented | PID-scoped cleanup — the old name-based pkill could kill a live session |

## v0.0.13 additions (item O, 2026-12-09)

| Area | State | Notes |
|---|---|---|
| Simulated hardware on the VPS | implemented | Battery (kernel test_power), Wi-Fi (mac80211_hwsim AP `markhor-sim`), Bluetooth (HCI emulator + real bluetoothd), sound (PulseAudio null sink), brightness (fixture). Lets the VPS trial exercise the same Settings pages and tiles the owner will use on real hardware; every simulated source is labelled as simulated. See SIMULATION.md |

## v0.0.14 additions (owner playtest items P1–P10, 2026-12-10)

| macOS behaviour / owner item | State | Notes |
|---|---|---|
| No black boxes anywhere (P1) | fixed | Comp-off frame corners: the WM shapes frames at manage-time; comp-gated (compositor masks corners itself when on). Popup/banner/menu/Spotlight margins pixel-proven comp-off. Dock hover label: map-before-present (drawing to an unmapped window is discarded — the label rendered as a pure-black 80×20 rect until the map/present order was swapped) |
| Text size changes everywhere (P2) | fixed | +2 pt ink growth measured per surface (Settings, menus, Files, Notes, Clock, panel); the Create Launcher editor layout now scales with font size instead of clipping at 15 pt |
| Dock appears at the bottom edge (P3) | fixed | Auto-hide reveal proven over a maximised app (hidden y=728 → shown y=652), clickable, hides again; the Dock's INPUT shape no longer swallows presses on windows beneath it (XFixes input shape on the bar rect only) |
| Cursor theme picker (P4) | implemented | Settings → Mouse & Trackpad theme buttons switch the live root cursor (hash-verified Adwaita ↔ WhiteSur) |
| Launcher / shortcut creation (P5) | implemented | Create Launcher editor (desktop menu, Files menu) writes a real .desktop; Spotlight finds and launches it; desktop-menu New File lands in ~/Desktop |
| Mac-style icons (P6) | implemented | Icon remap toggle proven across 7 Launchpad cells (was proven on 2); first-party icons optically centred (P9, ICON_CENTRE_OK 21/21) |
| Dock + panel context menus, pin customisation (P7) | implemented | Dock empty-area menu, panel clock menu, per-item menu (Open / Options ▸ / Quit); "Keep in Dock" toggles the pin and persists it to dock.toml (toggle + persistence proven; the first icon ships pinned, so the proof asserts either direction) |
| One menu at a time (P8) | implemented | Menu epoch + pointer grab: opening a second menu epoch-closes the first; click-away and Esc close; visually proven (exactly one menu card in the shot). Submenu clicks route to the submenu window (route_root fix) |
| More customisation in Settings (P10) | implemented | Icon pack (WhiteSur/MacTahoe remap), font family, cursor theme/size, text size — 45 controls across 18 pages (SETTINGS_WIRING_OK) |
| Comparison tables (P10) | implemented | This document + docs/FEATURE-MATRIX.md updated for v0.0.12–v0.0.14 |

### Deliberately left in v0.0.14 (with reasons)

| Item | Decision | Reason |
|---|---|---|
| Comp-off corner triangles not resize-grabbable | left | The extreme 5 px corner triangles of a rounded frame are outside the client's bounding shape when comp is off, so a corner drag there cannot start the client's resize grab (edges still resize). Fixing it means a frame-level resize handler in the WM — a WM input-model change, queued, not a v0.0.14 blocker: the corners render correctly, only the grab zone is affected |
| Control Center module picker | left | Module set is fixed; a picker without more modules would be a dead control (same reason as v0.0.9) |
| Stage Manager | left | No owner demand; Spaces cover the need |
| Mail / Messages / FaceTime | left | Standing owner rule: out unless a real backend exists |
| AI features (Apple Intelligence / Siri AI) | EXCLUDED | Owner order |

## v0.0.16 additions (owner order "refine this desktop environment further", 2026-12-10)

Full visual re-audit: 107 captures at 1920x1080, every surface in
light AND dark (docs/screenshots/v0.0.16/light|dark/, script
scripts/v016-screenshots.sh), each inspected. Deviations found,
with severity and disposition:

| # | Surface | Deviation from macOS Tahoe | Severity | Disposition |
|---|---|---|---|---|
| A1 | Files, Settings (comp-on) | Exact 96-row black band across the window body | High | FIXED at root: compositor blanket-cleared all damage objects after each paint, erasing damage that arrived during the paint (a client mid-PutImage-strip); now only consumed damage is subtracted, full paints clear before painting. Proof: V016_FILES_NO_BAND_OK |
| A2 | Dock after light->dark switch | Stale light-grey slab (old wallpaper) above/behind the Dock | High | FIXED by A1 (same damage-erasure class). Proof: V016_DOCK_SLAB_OK (margin pixel follows dark wallpaper) |
| A3 | Desktop + Dock context menus in dark mode | White menu cards (startup appearance kept forever) | High | FIXED: markhor-appkit ContextMenu owned a LiveTheme nothing polled; it now polls on open. Proof: V016_MENU_DARK_OK |
| A4 | App Store first paint | Window mapped BLACK for seconds during catalogue load; rows then partial | High | FIXED: loading state painted before load (STORE_LOADING), catalogue indices instead of cloning ~90k rows per draw, categories cached. Proof: V016_STORE_OK |
| A5 | Contacts / Player / Podcasts empty states | Green "?" fallback tile instead of an app glyph | Medium | FIXED: icon aliases address-book/multimedia-video-player/podcasts -> first-party Markhor icons |
| A6 | Control Center tiles | Names ellipsised ("Dark M...", "Do Not...") | Medium | FIXED: control_panel_width token 320 -> 352, tile text column widened |
| A7 | Settings sidebar | "Scrolling & Paginat..." truncated | Medium | FIXED: sidebar_width token 210 -> 232 |
| A8 | Calendar widget (comp-off) | Header + weekday row occluded by clock widget backdrop | Medium | FIXED: widgets use popup_margin_live (0 comp-off) like every other popup. Proof: V016_CALENDAR_HEADER_OK |
| A9 | Trash in light Dock | Near-white glyph invisible on white card | Medium | FIXED: user-trash-dark variant in light mode. Proof: V016_TRASH_CONTRAST_OK |
| A10 | Notification banner, long body | Ellipsised mid-word at 2 lines; full text nowhere in UI | Medium | FIXED: auto-height banner (wrap, 5-line cap), click opens Center when truncated, Center body wraps 2 lines. Proof: V016_BANNER_AUTOHEIGHT_OK |
| A11 | Store Browse row after install | Row flipped ~30 s after dpkg commit (waited for PackageKit Finished) | Medium | FIXED: 1 s dpkg-state poll while busy + status-filtered installed set + STORE_PK_FINISHED elapsed marker |
| A12 | Maps first paint | White tile grid, one tile loaded, no loading affordance | Low | Deferred: tiles load async from OSM; a designed loading veil is queued (network-dependent surface) |
| A13 | Settings sparse pages (Battery/Bluetooth/Users) | Flat rows on white, no grouped cards (Tahoe groups settings in rounded cards) | Low | Deferred: grouped-card restyle is a Settings-wide layout pass, queued |
| A14 | Desktop | No desktop icons (~/Desktop files not shown) | Low | By design (recorded v0.0.11: no desktop-icon layer); Files + Dock stacks cover it |
| A15 | Fonts preview | Pangram ellipsised at large sizes | Low | Accepted: preview truncates like Font Book at narrow widths |
| A16 | Launchpad labels | Long third-party names ellipsise to 2 lines | Low | Accepted: matches macOS Launchpad label rule |

Residuals carried from STATUS.md (Store refresh lag, calendar
header clip, Trash contrast, banner truncation) are A11/A8/A9/A10
above — all closed with proofs in scripts/v016-proof.sh.

### R3/R4 interaction + consistency audit (delegated read-only audit, folded in)

Headline: token system real but narrow — one animation
duration, no easing/spacing/radius/type-scale tokens, shared
control layer = button/text_field/menu/empty_state only.
Counts: radius literals 108 vs 17 token; 78 button sites with
no hover/pressed/disabled; animated surfaces 4 of ~14.

| Item | Severity | Disposition |
|---|---|---|
| Music/Podcasts/Contacts/Reminders/VoiceMemos lists truncate at fold, items unreachable (no wheel handler) | High | FIXED v0.0.16: wheel scroll (3 rows/notch, sidebar vs main) in all five |
| Launchpad search no matches = blank veil | Medium | FIXED: "No results" |
| Files/Photos smooth scroll ignores Reduce Motion | Medium | FIXED: gated on !reduce_motion |
| Popover/overlay entrance motion absent (Spotlight/CC/menus/banners/MC pop instantly); single 160 ms duration for minimise+Launchpad | High | FIXED v0.0.19: markhor_appkit::Entrance + MotionKind split duration tokens; Reduce Motion instant (V019_PROOF_OK) |
| Control states (hover/pressed/disabled/focus) absent in appkit button; activation on press not release; no Tab traversal | High | FIXED v0.0.19: ControlState + HoverTracker, release activation (pixel-asserted); Tab traversal still deferred |
| No I-beam cursor in text fields; no divider/drag/busy cursors | Medium | FIXED v0.0.19: I-beam over text fields (asserted); divider/drag/busy cursors still deferred |
| Radius/type/spacing role tokens; sidebar widths per-app literals; selection radius drift r6/r7/r8 | Medium | FIXED v0.0.19: radius/type/spacing role scales; radius literals 108->7, tokens 17->196; sidebar-width literals remain |
| Genie targets screen centre, not Dock icon; traffic-light hover glyphs; caret blink; Dock label delay | Medium/Low | FIXED v0.0.19: genie to Dock icon, traffic hover glyphs, caret blink, Dock label delay (all asserted) |
