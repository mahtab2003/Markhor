# Markhor Plan v3 — UI/UX Rebuild to the macOS Standard (v0.0.6)

Owner's final word (2026-12-08): **macOS "as is"** — replicate current
macOS (Tahoe era) look, layout, positions, spacing, interactions and
component behaviour as faithfully as screenshots can measure.
Differences are bugs unless they are (a) legal — no Apple logos,
trademarks, proprietary fonts or assets; open-source WhiteSur icons
and cursors (GPL-3.0), Inter font (OFL); the name "Markhor"/"nx" where
macOS says Apple — or (b) a documented X11/Linux technical limit
(recorded in docs/COMPATIBILITY.md).

**Top priority is the daily-driver gate**: a working desktop
environment for Linux with real applications, not a look-alike shell.
A pretty screenshot with broken apps is a fail; working apps with a
small visual delta is a pass with the delta recorded.

## 1. macOS study (what we are replicating)

Reference: macOS Tahoe (26) on a 1512×982 logical display, from
Apple's Human Interface Guidelines and public screenshots.

- **Menu bar**: full-width, ~24–28 px, translucent with heavy backdrop
  blur and a light border underneath. Left: Apple menu, active-app
  menu (bold app name), then app menus. Right: status icons, Control
  Center toggle, Spotlight magnifier, weekday + date + time clock.
  Clicking the clock opens Notification Center.
- **Windows**: corner radius ~12 px (Tahoe enlarged radii), traffic
  lights 12 px diameter, 8 px apart, 12 px from the left edge,
  vertically centred in a ~28–52 px titlebar; title centred, semibold,
  ~13 pt; inactive windows desaturate the lights to grey. Drag the
  titlebar to move; drag a maximised (zoomed) window's titlebar to
  un-zoom and move it in one gesture; resize from every edge/corner
  with zone-specific cursors; double-click titlebar zooms.
- **Dock**: floating rounded bar (~16–20 px radius), translucent with
  blur, sits ~4–8 px above the screen bottom, icon size 48 px
  default, magnification to ~1.5× on hover, labels above icons on
  hover, running indicators (dots) below running apps, separator
  before the Trash. Dragging the separator/edge resizes the Dock.
- **Launchpad**: full-screen blurred veil, search field centred at
  the top, 7-column icon grid, page dots at the bottom.
- **Spotlight**: centred panel ~680 px wide near the top third, large
  query text, grouped results with the first result highlighted;
  Enter opens it.
- **Control Center**: rounded panel dropping from the menu bar,
  2-column tiles (connectivity cluster, Dark Mode, Focus, brightness
  and volume sliders).
- **Notification Center**: right-side panel with notification groups
  and widgets; banners slide in top-right and auto-expire.
- **System Settings**: left sidebar (search field + grouped list with
  coloured icon tiles), right detail pane; Appearance offers
  Light/Dark/Auto, accent colours and wallpaper thumbnails.
- **Finder**: sidebar with Favourites, toolbar with back/forward,
  segmented view switcher and search; icon view with thumbnails;
  Trash in the sidebar and Dock with restore via "Put Back".
- **Mission Control**: windows shrink to labelled thumbnails, Spaces
  strip across the top, everything over a dimmed desktop.

## 2. Token sheet (defaults = macOS measurements)

All values live in `theme.toml [metrics]` + per-component TOML; the
numbers below are the shipped defaults. User overrides in
`~/.config/markhor/metrics.toml` reload live. `scripts/audit-hardcoded.sh`
fails the build if a component hard-codes a visual value.

| Token | Default | macOS source |
|---|---|---|
| panel_height | 28 | menu bar height |
| panel_blur_alpha | 0.72 | menu bar translucency |
| font_family | Inter | SF Pro substitute (legal) |
| font_size | 13 | system font |
| small_font_size | 11 | small system font |
| titlebar_height | 28 | window titlebar |
| traffic_light_diameter | 12 | traffic lights |
| traffic_light_spacing | 8 | traffic lights |
| window_radius | 12 | Tahoe window corners |
| dock_icon_size | 48 | Dock default |
| dock_magnification | 1.5 | Dock magnification |
| dock_radius | 18 | Dock corners |
| dock_bottom_gap | 6 | Dock float |
| launcher_columns | 7 | Launchpad grid |
| spotlight_width | 680 | Spotlight panel |
| control_panel_width | 320 | Control Center |
| widget_radius | 20 | widget corners |
| banner_width | 360 | notification banner |
| sidebar_width (settings/files) | 210/190 | Settings/Finder sidebars |

## 3. Per-component checklists

- [ ] **Panel**: 28 px, translucent, real dropdown menus, status
      items only from real probes, clock with weekday+date opening
      Notification Center, Control Center + Spotlight buttons.
- [ ] **WM/windows**: radius 12, traffic lights per token sheet,
      centred semibold titles, grey inactive lights, resize from all
      edges/corners with per-zone cursors, titlebar-drag un-zoom,
      contextual cursors published as `_MARKHOR_CURSOR`.
- [ ] **Dock**: WhiteSur icons, magnification, hover labels, running
      dots, separator + Trash, top-edge drag resize (persisted),
      auto-hide option.
- [ ] **Launchpad**: blurred veil, centred search, 7-column grid,
      page dots, type-to-filter, Enter launches.
- [ ] **Spotlight**: 680 px panel, apps + calculator + conversion +
      files, Enter/click opens (xdg-open for files).
- [ ] **Control Center**: probe-backed tiles, honest Unavailable,
      Dark Mode / DND / Night Mode functional.
- [ ] **Notifications**: drawn banners, Notification Center with
      history + Clear All, DND.
- [ ] **Settings**: sidebar + all pages; Appearance/Desktop & Dock
      fully bound to TOML; theme gallery; draggable divider.
- [x] **Files**: Places sidebar, breadcrumbs, thumbnails, xdg-open,
      Trash with restore; draggable divider. Evidence: daily-files.png
      (this pass) + daily-driver step 6 DD_FILES_TRASH_RESTORE_OK
      (runs 5–6). Divider drag: drag-proof (see §6).
- [ ] **Mission Control / Spaces**: live thumbnails, Spaces pills,
      Ctrl+←/→, per-Space wallpaper.
- [ ] **Widgets**: clock + calendar on the desktop.
- [ ] **Lock**: PAM, full-screen, password dots.
- [x] **Wallpaper**: bundled original Aurora mesh wallpapers as the
      root pixmap (`_XROOTPMAP_ID`), per-Space choice, live reload —
      never a black desktop. Evidence: aurora wallpaper visible in
      every desktop capture (desktop-1920x1080.png,
      daily-desktop.png, daily-firefox.png left strip).

## 4. Comparison tables (filled during the v0.0.6 pass)

Screenshots at 1920×1080, 1280×800 and 1024×640 under
`docs/screenshots/v0.0.6/`, inspected visually against the macOS
reference behaviours in §1.

| Component | macOS behaviour | Markhor result | Status |
|---|---|---|---|
| Menu bar | §1 | 28 px bar, Markhor menu, active-app menu, status icons, clock (weekday+date+time); Control Center + Spotlight buttons present. **v0.0.7: app name resolved from the focused window's .desktop Name= (markhor-core `display_name_for_class`: desktop id → dotted-id tail → Exec basename → prettified class; bare-title heuristic only for titles that look like app names). Proven in docs/screenshots/v0.0.7/panel-terminal.png ("Xfce Terminal", was raw "Xfce4-terminal") and panel-firefox.png ("Mozilla Firefox").** | PASS |
| Window chrome | §1 | Traffic lights coloured when focused, GREY when unfocused (daily-firefox.png: Firefox lights coloured, terminal behind grey; daily-files.png: viewer coloured, markhor-files grey) — the earlier "lights vanish" note is superseded by these captures. Rounded corners, centred titles. Resize from all edges/corners with per-zone cursors: drag-proof (see §6). | PASS |
| Dock | §1 | Floating bar, WhiteSur icons, Trash + separator, running dots, magnification + top-edge drag resize (drag-proof). RESOLVED — the "black backing halo" in the 20:35 captures was an xwd capture artifact, not the compositor (see the note below the table). Letter-tile icons in the 21:03 desktop capture were an environment artifact: that session was started with CWD outside the repo, so the icon resolver could not find assets/icons/WhiteSur; started from the repo root the real icons render. Duplicate-icon bug found and fixed in this pass: running terminals did not match the pinned Terminal item (WM_CLASS "Xfce4-terminal" vs id "terminal") and spawned a generic "X" tile; fixed by exec-basename matching in markhor-dock. | PASS |
| Launchpad | §1 | Type-to-filter + Enter launches (daily-driver step 2, DD_TERMINAL_LAUNCHPAD_OK in runs 12, 14, the sibling's final6 and final7 on the current tree). Veil fix (markhor-launcher _NET_WM_STATE_ABOVE at creation + markhor-wm raise_above_windows) VISUALLY PROVEN 2026-12-09 (watchdog run, own session :97 started from the repo root, GetImage capture launchpad-1920x1080.png, md5 bff6ca6b62b510b308dd35c60c764441): terminal body pixels (0,0,0) black on the desktop capture → (135,135,136) uniform grey under Launchpad, launcher grid paints above the dimmed terminal, launcher window showed _NET_WM_STATE_ABOVE in xprop; two consecutive captures byte-identical. Labels wrap to two lines: "Xfce Terminal" one line vs "Xfce Terminal Settings" two lines — distinguishable; "Ristretto Image Viewer" and "Text Editor Settings" also wrap. Dock shows real WhiteSur icons (Finder face, grid, terminal, Firefox, gear, Trash), no letter tiles — the CWD-relative assets/icons/WhiteSur fallback is verified for a repo-root session. FOUND + FIXED 2026-12-08 (run 11): wrap_label() looped forever on names whose second line never fits (it popped the "…" then re-appended it, reproducing the same string) — hung draw()/show() for "Openbox Configuration Manager"; fix strips a trailing "…" before popping. Verified by isolated repro (new terminal launched from Launchpad) and by step 2 passing in runs 12/14/final6/final7. DELTAS (open): names longer than two lines still truncate with "…" on line 2 ("ImageMagick (color depth=q…", "Openbox Configuration …"); Launchpad grid shows letter-tile fallbacks where the .desktop Icon= name has no WhiteSur file (org.xfce.terminal, org.xfce.terminal-settings, gvim, libreoffice-startcenter, display-im6.q16 — WhiteSur ships 29 icons; Openbox resolves via /usr/share/pixmaps/obconf.png). An Icon= alias map would fix the Terminal tiles. CORRECTION 2026-12-09 03:31 (watchdog run, own session :98, GetImage capture launchpad-1920x1080.png md5 0812d7c478f486df082c9e6a70e53a47): (1) VEIL — the 02:51 claim that the veil "only covers the terminal rectangle" was WRONG; re-sampled :97 PNGs prove a uniform ~53% white overlay over the FULL screen (8/9 non-pill probe points change; black (0,0,0)→(135,135,136)). Direction vs macOS was right (Tahoe light mode whitens, not darkens) but the veil had NO blur — terminal text and the calendar widget stayed sharp and legible through it. FIXED in markhor-launcher: live snapshot of the compositor overlay, heavy-blurred (downscale 1/16 + bilinear upscale), painted under the same 0.55 overlay; flat veil is the fallback if the snapshot fails. Measured: terminal left-edge ramp 180,167,153,139,135 over ~20 px (old veil: hard 194→135 step); titlebar-strip stdev desktop 45.1 / old veil 20.3 / new frosted veil 6.6. Approximation: live-snapshot blur, not a blurred-wallpaper copy, because the veil must frost open windows too (X11 has no backdrop-blur primitive). (2) ICON ALIASES — IconCache::icon_alias added in markhor-render: org.xfce.terminal→utilities-terminal, org.xfce.terminal-settings→preferences-system, gvim→text-editor, display-im6.q16→image-viewer; proven in the :98 capture (Terminal >_ icon, Settings gear, Vim notepad, ImageMagick camera; only LibreOffice keeps a letter tile — no office glyph ships in the bundled WhiteSur set, by design, no new art). (3) TRUNCATION — "ImageMagick (color depth=q…" / "Openbox Configuration …" still truncate with "…" on line 2; macOS does the same (two-line max, ellipsis beyond), so this is macOS-consistent, NOT a bug. NOTE: macOS 26 Tahoe itself replaces Launchpad with a new Applications interface — whether Markhor follows is an owner decision, out of scope here. | PASS — deltas closed (veil frosted, aliases proven; LibreOffice tile + Tahoe question open) |
| Spotlight | §1 | Calc works ("2+3*4" -> "= 14"). **v0.0.7: frosted translucent panel (live snapshot blur + translucency_alpha tint, tokens shared with Launchpad's veil) and content-sized height (the old fixed 460 px mostly-empty panel is gone). Proven in docs/screenshots/v0.0.7/spotlight.png over a busy desktop (terminal + widgets behind).** | PASS |
| Control Center | §1 | 2-column tile grid top-right. **v0.0.7: frosted backdrop (snapshot blur refreshed on every open, translucency_alpha tint); tile state text now ellipsises cleanly at the tile edge via the pango layout instead of hard-cutting mid-word. Proven in docs/screenshots/v0.0.7/control-center.png. OPEN DELTA: tiles still have no glyphs (text-only) — icon work is scheduled with the v0.0.8 SVG icon theme.** **v0.0.14: glyph delta CLOSED — tiles now carry glyphs (Wi-Fi, Bluetooth, Sound, Brightness, Dark Mode, Do Not Disturb, Night Mode icons visible in docs/screenshots/v0.0.14/p1-control-compoff.png, comp-off). NEW DELTA: the panel is clipped at the right screen edge in that capture (right column truncated mid-word: "Do Not Distur…").** | PASS — glyphs closed; right-edge clipping open |
| Notification Center | §1 | Full-height right panel, Clear All, entries listed. **v0.0.7: frosted backdrop (snapshot blur + translucency_alpha tint) — the desktop widgets blur visibly through it in docs/screenshots/v0.0.7/notification-center.png. Banners intentionally unchanged (already translucent at 0.92; macOS banners are near-opaque too).** | PASS |
| Settings | §1 | System-Settings-like sidebar + pages. **v0.0.7: Appearance preset cards now span the full content width (3 across) so theme names render in full — "Sonoma Light / Sonoma Dark / Graphite / Rose / Forest / Midnight" all complete in docs/screenshots/v0.0.7/settings-appearance.png; wallpaper button width is measured from its label. NEW PAGE: Motion & Animation (animation speed 0.5×/1×/2×, Reduce Motion, live duration readout) — docs/screenshots/v0.0.7/settings-motion.png; wiring audited by scripts/audit-settings-wiring.sh (SETTINGS_WIRING_OK).** | PASS |
| Files | §1 | Finder-like: Favourites sidebar, breadcrumb, New Folder, status line, real thumbnails (daily-files.png from final7: clip/notes/page/pic/typed with pic.png thumbnail). xdg-open to a real editor and a real image viewer, Trash + restore: daily-driver final7 all green (DD_FILES_OPEN_TEXT_OK, DD_FILES_OPEN_IMAGE_OK, DD_FILES_TRASH_RESTORE_OK). HISTORY: the step-6 image open failed in runs 12, 14 and the sibling's final6 under the old click order — the pic.png double-click at (580,102) never opened a viewer (press log: the 256 and 472 double-clicks arrived, the 580 double-clicks arrived 0 times in runs 12/14, once in final6). Harness fix (not a product change): step 6 now raises Files before every double-click and clicks the pic.png cell first — the old order clicked page.html first, launching Firefox for it, whose window swallowed the pic.png click. final7 passes on the new order; the isolated Files+Mousepad repro had already shown the clicks reach Files when the window state is quiet. | PASS |
| Mission Control | §1 | **v0.0.7 REWORKED: live per-window thumbnails (GetImage of each frame — the window's own pixels, correct under overlap; snapshot crops proved wrong because overlapped regions show the covering window), background = blurred desktop snapshot dimmed by mc_dim_alpha, Spaces pills along the top, menu bar + Dock stay visible. Proven in docs/screenshots/v0.0.7/mission-control.png: Terminal / Mousepad / System Settings tiles with real contents and labels, 3 real apps at 1920×1080.** | PASS |
| Lock screen | §1 | PAM unlock (phase2 LOCK_PROOF_OK pam=true). **v0.0.7: real screenshot now exists — docs/screenshots/v0.0.7/lock-screen.png. Polish: backdrop is the user's wallpaper, cover-scaled + blurred (built from the wallpaper file, never a desktop snapshot, so no window content can leak onto the lock screen); macOS layout — date line above a large clock, centred avatar + name + pill password field.** | PASS |

**Black-rim root cause (closed):** the hard black rim around widgets/Dock in the
20:35 xwd captures was a **capture artifact, not a compositor bug**. Proven:
the WM's own post-paint GetImage read-back (margin 0xffbca1c7, wallpaper
pink), external GetImage at 1×1/region/fullscreen (same value), and the raw
XWD bytes (repeating pink pattern, no zeros) all show wallpaper-coloured
margins; only `xwd | convert` shows black — the XWD header reports
bpp=24 with bytes_per_line=5120 (a 32-bit stride), which ImageMagick
mis-parses. `scripts/v006-screenshots.sh` `shot()` now captures via
GetImage (`crates/markhor-x11/examples/ovdump.rs` + PIL) instead of xwd; the
21:03 desktop capture (GetImage path) shows soft shadows and no rim.
The compositor itself was exonerated: it composites depth-32 windows with
PictFormat 37 (verified by a debug log line in the WM) and the isolated
OVER composite is correct.

## 4a. v0.0.14 — owner's 10 defects (2026-12-10)

Proof run `scripts/v014-proof.sh` → V014_PROOF_OK (11:11 PKT, forced
compositing OFF). 14 screenshots in `docs/screenshots/v0.0.14/`, all
md5-distinct. Inspected visually 2026-12-10 — the verdicts below are
what the PNGs themselves show; script log/pixel assertions are noted
where they go beyond the pictures.

| Component | macOS behaviour | Markhor result | Status |
|---|---|---|---|
| P1 black boxes (comp-off) | §1 | No large black shadow-margin boxes in any of the five comp-off captures: banner (p1-banner-compoff.png), Control Center (p1-control-compoff.png), app menu (p1-menu-compoff.png), Spotlight (p1-spotlight-compoff.png), overlapping windows (p1-windows-compoff.png) — all cards/windows render clean on the desktop. RESIDUAL: small black right-triangles persist at window corners — visible at the Calculator title-bar corners in p1-windows-compoff.png (verified by zoomed crop) and at all four corners of the Create Launcher dialog in p5-launcher-editor.png. Spotlight shows a pale grey-blue outer band around the white field. Control Center panel is clipped at the right screen edge in its capture (right column truncated mid-word: "Do Not Distur…"). | PARTIAL (corner triangles + CC clipping open) |
| P2 text size | §1 | Text-size control exists and reads 15 pt (p2-settings-15pt.png, "− 15 pt +" stepper; the Settings window itself renders at the larger size). Before/after pair (p2-before-13pt.png vs p2-after-15pt.png): the breadcrumb path grows 14→16 px ink height and the New Folder button label grows — but sidebar labels measure 12→12 px, file names 15→15 px and the menu-bar app name 14→14 px, i.e. unchanged. Growth is real but localised, not everywhere. The larger size also breaks menu spacing: "WindowHelp" runs together in both p2 captures. The script's own maximised-window probes claim all five surfaces grew (P2_TEXT_SCALE_OK); the delivered pair does not show that. | PARTIAL (not everywhere) |
| P3 Dock over apps | §1 | p3-dock-revealed.png: maximised Files window fills the screen and the Dock pill sits on top of it at the bottom edge, overlapping the window's status line — the Dock renders over the app, not behind it. | PASS |
| P4 customisation (icon pack / font / cursor) | §1 | p2-settings-15pt.png shows the Appearance page: icon-theme picker (Adwaita, Humanity, Humanity-Dark, LoginIcons, MacTahoe, WhiteSur selected, default, ubuntu-mono-dark/light), Font row ("Inter — change"), Text size stepper, Wallpaper picker, Accent dots, Mode, Themes gallery, "Mac-style icons for Linux apps" toggle ON, Compositing Auto/On/Off. Icon pack ✓ and font family ✓ visible. Cursor: NO cursor picker is visible in any v0.0.14 screenshot (no Cursor row on the Appearance page; Mouse & Trackpad page not captured). | PARTIAL (cursor unproven) |
| P5 launcher creation | §1 | Create Launcher editor exists (p5-launcher-editor.png: Name / Command / Icon "utilities-terminal" / Category "Utility", Cancel/Create, Tab/Enter/Esc hint) — BUT the "Create Launcher" heading is overlapped by the Name field, the heading's descenders cut by the input's top border (verified by zoomed crop). The created "Proof Tool" launcher appears in Spotlight as an Application result (p5-spotlight-created.png) and in Launchpad (p6 shots, row 3). Its Spotlight result icon is a generic blue "A" tile, not the chosen icon. | PARTIAL (editor heading overlap; generic result icon) |
| P6 Mac-style icons | §1 | Remap toggle works — OFF vs ON (p6-launchpad-remap-off.png vs p6-launchpad-remap-on.png) changes exactly two icons: htop (green bars → green waveform, verified by zoomed crops) and Proof Store (grey gear → blue App Store "A"). Everything else is identical between the two captures: Calculator/Clock/Fonts/Maps/Stickies/Weather still share one red icon, Calendar/Contacts/Notes/Reminders one grey paperclip, Photos/Preview/Screenshot one blue flower, App Store/Files/System Settings/Terminal one grey gear, Music/Player/Podcasts/Voice Memos one pink note. Most icons are still duplicated generic placeholders, not Mac-style. | PARTIAL (toggle proven; coverage not) |
| P7 Dock/panel context menus | §1 | Dock context menu exists (p7-dock-menu.png, "Dock Settings…" highlighted above the Dock) and the panel clock menu exists (p7-panel-clock-menu.png, "Clock Settings…" at the top-right). NEITHER capture shows add/remove-pin entries: the Dock menu's lower items are hidden behind the grey rectangle that sits behind the Dock, and the clock menu shows a single item only. Pin add/remove is not evidenced by these screenshots. | PARTIAL (menus exist; pins unproven) |
| P8 one menu at a time / click-away / Esc | §1 | NOT proven by the screenshots: no delivered PNG shows two menus, a click-away, or an Esc close. The proof script asserts it by log + pixel checks (P8_EPOCH_OK — opening Spotlight closes the panel menu; P8_CLICKAWAY_OK — desktop menu closes on click-away; P8_CC_ESC_OK — Esc closes Control Center) and exited V014_PROOF_OK, but the pictures alone do not show it. | UNPROVEN (script asserts; no visual evidence) |
| P9 refine/polish | §1 | Polish improved (clean comp-off cards, working remap, real Settings controls) but the proof captures themselves carry visible defects: "WindowHelp" menu collision (p2 pair), Control Center clipped at the right edge (p1-control-compoff.png), Create Launcher heading/field overlap (p5-launcher-editor.png), black corner triangles on windows (p1-windows-compoff.png, p5-launcher-editor.png), Settings sidebar labels ellipsised ("Motion & Anima…", p2-settings-15pt.png), and a grey rectangle behind the Dock that occludes menu/window content in p2-settings-15pt.png, p3-dock-revealed.png, p5-spotlight-created.png, p7-dock-menu.png and p7-panel-clock-menu.png. | PARTIAL (defects remain in proof shots) |
| P10 music icon + macOS re-match | §1 | Music glyph (pink/red tile, white note) is centred consistently with its peers in Launchpad (p6-launchpad-remap-on.png): measured glyph-centre offset vs the Calendar paperclip, Photos flower and Notes paperclip icons is within ~2–3 px at 64 px tiles; the zoomed tile shows the note centred in its tile. markhor-music.svg carries an explicit centring translate (-48.0, 13.3). No misalignment is visible in the delivered shots. A full re-match of every icon against macOS is NOT evidenced by these captures (see P6: most icons are still shared generic placeholders). | PARTIAL (music centred; full re-match unproven) |

## 5. Daily-driver gate (scripts/daily-driver.sh)

Real applications, real interactions, zero component crashes:
terminal launched from Dock AND Launchpad; typing + clipboard
terminal → text editor; browser loads a local page, edge/corner
resize, maximise, minimise-to-dock, restore; notify-send banner +
Notification Center entry; Files opens a text file in the real
editor and an image in the real viewer via xdg-open, trash + restore
a real file; Settings appearance change visibly affects a running GTK
app via XSETTINGS; a Qt app frames/tiles with working clipboard; all
apps open together, Spaces switch, Mission Control activates a real
window; clean logout with no orphan processes.

**Result: DAILY_DRIVER_OK on the final v0.0.6 tree** (run final7,
2026-12-08 ~21:45 PKT, /tmp/markhor-dd-final7.log): all 10 steps in
one run, zero component restarts. Screenshots from the run:
docs/screenshots/v0.0.6/daily-*.png. RE-RUN on the frosted-veil +
icon-alias tree (run 0331, 2026-12-09 03:31 PKT,
/tmp/markhor-dd-0331.log): DAILY_DRIVER_OK again, all 10 steps
(DD_TERMINAL_LAUNCHPAD_OK on the new veil, DD_NOTIFY_OK
banner_colors=1447, DD_XSETTINGS_OK pixel diff 75191); daily-*.png
refreshed by that run.

## 6. Customisation proofs

For each of panel height, dock icon size, accent colour, font size
and wallpaper: change the token in TOML (or the Settings GUI), take a
screenshot, assert the change is visible (scripts/customize-proof.sh).
`scripts/drag-proof.sh` drives XTEST drags (window edges/corners,
Dock top edge, Settings/Files dividers) and asserts `_MARKHOR_CURSOR`
values per zone.
