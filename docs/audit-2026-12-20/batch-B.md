# Markhor audit batch B — Dock / Menu bar / Markpad+Moonlight / Control Hub (2026-12-20)

HEAD 187ab40 (debug binaries target/debug, built 2026-12-19 14:37 UTC, commit 14:42 — same code era; cargo test fresh). LIVE: Xvfb :92 1280x720 + 1024x600, fresh demo Alex profile /tmp, taskset 2 cores, compositor OFF, killed after. Host ran parallel audit batches, so latency numbers are debug+contention, NOT low-spec release timings. No Wi-Fi/Bluetooth/audio/battery/backlight in VM. Unit tests: markhor-dock 10, panel 4, launcher 5, control 8, search 4 (31 total) — all pass (CARGO_BUILD_JOBS=1). Screenshots: shots-B/ (137). PHASE 1 only, no product code edited.

**100 rows: 69 PASS, 29 FAIL, 2 UNTESTABLE.** S4 22/10, S5 22/9/1, S6 16/8, S7 9/2/1.

## Failures

### S4-003 [FAIL] Dock — running indicator dots on/off with setting

- Expected: With seeded demo data, do it for real (running indicator dots on/off with setting); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE+CODE: dots shown shots-B/05; no indicator setting exists. show_running=false removed unpinned Clock but pinned dots stayed (15-showrunning-off.png); dot draw dock:1787 unconditional on item.running
- Severity/crate: MED markhor-dock/settings: 'Show running apps' is not a dots toggle

### S4-008 [FAIL] Dock — hover labels, correct names, no clipping at screen edges

- Expected: With seeded demo data, do it for real (hover labels, correct names, no clipping at screen edges); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: label correct on empty desktop (01) but INVISIBLE over app windows (09/13); xwininfo label 0xa0000a stacked below WM frames, show_label dock:2065 maps without raise
- Severity/crate: HIGH markhor-dock: hover labels hidden in normal use

### S4-016 [FAIL] Dock — drag icon to reorder, persisted

- Expected: With seeded demo data, do it for real (drag icon to reorder, persisted); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: CODE: ButtonPress dock:3178 only menu/resize/activate; no drag-reorder state anywhere
- Severity/crate: HIGH markhor-dock: icons cannot be reordered by drag

### S4-017 [FAIL] Dock — drag app from Markpad/Minder to pin

- Expected: With seeded demo data, do it for real (drag app from Markpad/Minder to pin); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: CODE: Dock has no XDND/drop target; Markpad has no drag-out (launcher ButtonPress clicks only)
- Severity/crate: HIGH markhor-dock/launcher

### S4-018 [FAIL] Dock — drag file to Dock; file item Open / Remove from Dock

- Expected: With seeded demo data, do it for real (drag file to Dock; file item Open / Remove from Dock); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: CODE+LIVE: no drag-to-Dock (no XDND). Config-pinned file did appear, menu Open/Remove from Dock worked live (29-file-menu.png, files=[] after)
- Severity/crate: HIGH: only config/Settings path can pin files

### S4-021 [FAIL] Dock — right-click running app: Quit (and app with unsaved work)

- Expected: With seeded demo data, do it for real (right-click running app: Quit (and app with unsaved work)); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: own Clock Quit via fallback-close ok, but foreign apps with _NET_WM_PID get kill -TERM (dock:2390); panel Quit proof killed unsaved Mousepad with no prompt
- Severity/crate: HIGH markhor-dock/panel: Quit must WM_DELETE first, unsaved work lost

### S4-022 [FAIL] Dock — right-click Trash: Open, Empty Trash

- Expected: With seeded demo data, do it for real (right-click Trash: Open, Empty Trash); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: Empty Trash worked (removed=1) but Trash Open opened Documents, not Trash (172-trash-open.png). Dock execs markhor-files --trash (dock:931); markhor-files never parses --trash
- Severity/crate: HIGH markhor-files/dock

### S4-023 [FAIL] Dock — Trash icon full/empty state

- Expected: With seeded demo data, do it for real (Trash icon full/empty state); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: trash icon pixel diff full vs empty = 0.0; code dock:926 always user-trash(-dark), trash_counts only gates menu
- Severity/crate: MED markhor-dock

### S4-025 [FAIL] Dock — separator and spacing at many icons (overflow behaviour, scrolling if present)

- Expected: With seeded demo data, do it for real (separator and spacing at many icons (overflow behaviour, scrolling if present)); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: 20 pins at 64px on 1280 -> Dock 1549px X=-134, centres -90..1371, Trash/ends unreachable (31-many-settled.png); layout() has no shrink/scroll
- Severity/crate: HIGH markhor-dock

### S4-026 [FAIL] Dock — Dock on small resolution / many running apps

- Expected: With seeded demo data, do it for real (Dock on small resolution / many running apps); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: normal Dock fine 1024x600 (160), many-apps overflow as S4-025 with no shrink
- Severity/crate: HIGH markhor-dock

### S5-005 [FAIL] Menu bar — Markhor menu: Log Out…

- Expected: With seeded demo data, do it for real (Markhor menu: Log Out…); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: Log Out... ended session IMMEDIATELY, no confirmation; session log 'terminating 14 session app(s)'
- Severity/crate: HIGH markhor-panel/session: ellipsis item, unsaved work at risk

### S5-010 [FAIL] Menu bar — app menu: Quit <app>

- Expected: With seeded demo data, do it for real (app menu: Quit <app>); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: typed UNSAVED text in Mousepad, Quit -> PANEL_QUIT pid=92674 SIGTERM, app gone, NO save prompt (74/75)
- Severity/crate: HIGH markhor-panel: use WM_DELETE, never SIGTERM first

### S5-011 [FAIL] Menu bar — Minder published menus File/Edit/View/Go/Help — every item

- Expected: With seeded demo data, do it for real (Minder published menus File/Edit/View/Go/Help — every item); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE+CODE: all 55 Minder items extracted from _MARKHOR_APP_MENU, every action has handler; View>as List and Go>Documents proven live. BUT appmenu::publish sets enabled=(label!='-') so Undo/Put Back/Extract/Print etc enabled with no selection/trash
- Severity/crate: MED markhor-appkit/files: no enabled-state model

### S5-012 [FAIL] Menu bar — Notes published menus — every item

- Expected: With seeded demo data, do it for real (Notes published menus — every item); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE+CODE: 29 Notes items all handled, File>New Note proven (PANEL_MENU_ACTION menu=0 item=0); Restore/Delete Forever/Undo always enabled (appmenu enabled bug)
- Severity/crate: MED markhor-appkit/notes

### S5-013 [FAIL] Menu bar — Contacts published menus — every item

- Expected: With seeded demo data, do it for real (Contacts published menus — every item); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE+CODE: 25 Contacts items all handled incl edit: (contacts:3383), New Contact proven live; always-enabled bug as S5-011
- Severity/crate: MED markhor-appkit/contacts

### S5-017 [FAIL] Menu bar — menu keyboard navigation (arrows, Enter, Esc, type-ahead if present)

- Expected: With seeded demo data, do it for real (menu keyboard navigation (arrows, Enter, Esc, type-ahead if present)); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: Down/Up skip separators (PANEL_MENU_KEY hover 0->2), Enter/Esc work. CODE: Left/Right only volume slider, do NOT switch menus; no type-ahead
- Severity/crate: MED markhor-panel

### S5-018 [FAIL] Menu bar — menu hover tracking across menus, no stuck menus

- Expected: With seeded demo data, do it for real (menu hover tracking across menus, no stuck menus); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: Markhor menu open, pointer moved to Window title - menu did NOT switch (42-hover-tracking.png, one PANEL_MENU_GEOM)
- Severity/crate: MED markhor-panel: no hover tracking

### S5-024 [UNTESTABLE] Menu bar — Sound dropdown: draggable volume, mute, output device list

- Expected: With seeded demo data, do it for real (Sound dropdown: draggable volume, mute, output device list); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: No audio device/pactl in VM, item absent; slider/mute/sinks code panel:173 + unit tests; same backend proven via fixture pactl in Control Hub (S7-004)
- Severity/crate: Needs real/sim audio for panel dropdown

### S5-029 [FAIL] Menu bar — menu bar opacity extremes, text readable over any wallpaper

- Expected: With seeded demo data, do it for real (menu bar opacity extremes, text readable over any wallpaper); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: panel_alpha 0.3 vs 1.0 comp-off pixel diff 0.0; code panel:830 comp_off forces alpha 1.0, unlike Dock blend. Settings opacity stepper dead in RDP/comp-off
- Severity/crate: HIGH markhor-panel: dead control in primary mode

### S5-030 [FAIL] Menu bar — items hidden via Settings actually leave the bar

- Expected: With seeded demo data, do it for real (items hidden via Settings actually leave the bar); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: spotlight+control hidden via panel.toml (51). BUT Menu Bar Settings has Battery/Wi-Fi/Sound/Moonlight/Control only - NO Bluetooth toggle (settings:8217) though panel reads show_bluetooth
- Severity/crate: MED markhor-settings

### S6-002 [FAIL] Launcher — grid lists every installed app once, real icons, no letter tiles where icons exist

- Expected: With seeded demo data, do it for real (grid lists every installed app once, real icons, no letter tiles where icons exist); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE first open: Calculator/Clock/Contacts/Fonts/Maps/Store/Music/Player/Podcasts/Reminders etc LETTER TILES (80-markpad.png) though Dock had real icons; recovered after theme/metrics change (96). lookup() negative-caches failures for process life (render:3672)
- Severity/crate: HIGH markhor-render/launcher: transient rsvg failure = letter tiles until theme change/restart; 41 apps once each

### S6-006 [FAIL] Launcher — right-click / long-press behaviour recorded

- Expected: With seeded demo data, do it for real (right-click / long-press behaviour recorded); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE right-click icon: nothing. CODE: no right-click/long-press/jiggle/Keep-in-Dock/delete in Markpad
- Severity/crate: MED markhor-launcher

### S6-012 [FAIL] Launcher — Create Launcher invalid input errors honestly

- Expected: With seeded demo data, do it for real (Create Launcher invalid input errors honestly); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: empty fields error ok, but 'Bogus App / no-such-binary-xyz' ACCEPTED and written; code also silently overwrites same-slug .desktop (launcher:2353)
- Severity/crate: MED markhor-launcher

### S6-015 [FAIL] Launcher — Moonlight file search (home, nested, hidden excluded as designed) + open

- Expected: With seeded demo data, do it for real (Moonlight file search (home, nested, hidden excluded as designed) + open); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: nested zebra-project.txt found, hidden excluded, BUT new unicorn-file.txt NOT found on repeat query (125) - spot_cache only cleared on apps rescan (launcher:1071)
- Severity/crate: HIGH markhor-launcher: stale results all session

### S6-016 [FAIL] Launcher — Moonlight notes results

- Expected: With seeded demo data, do it for real (Moonlight notes results); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: zebra-ideas.md found by filename; note CONTENT word 'secretcontentword' found nothing (112). search_files name-only
- Severity/crate: MED markhor-search

### S6-020 [FAIL] Launcher — Moonlight ranking, keyboard up/down, scrollbar drag with many results

- Expected: With seeded demo data, do it for real (Moonlight ranking, keyboard up/down, scrollbar drag with many results); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: query 'ma' ranks ImageMagick first, before Maps/Markhor Store (121) - scan order, no exact/prefix ranking (search:238). Down/Up live ok, scrollbar code+unit test
- Severity/crate: MED markhor-search

### S6-021 [FAIL] Launcher — Moonlight categories off in Settings disappear (apps/files/calculator)

- Expected: With seeded demo data, do it for real (Moonlight categories off in Settings disappear (apps/files/calculator)); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: search.toml apps/files/calculator=false, cached 'zebra' STILL showed files (122) - cache not keyed/cleared on toggle
- Severity/crate: HIGH markhor-launcher

### S6-022 [FAIL] Launcher — Moonlight empty query and no-results states

- Expected: With seeded demo data, do it for real (Moonlight empty query and no-results states); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: no-results is BLANK white card (118). Code launcher:1596 double-subtracts spot_first_row_y, 'No results' clipped out of node
- Severity/crate: MED markhor-launcher

### S7-001 [FAIL] Control Hub — open/close, tiles for Wi-Fi, Bluetooth, Sound, Brightness, Dark Mode, Focus, Night Mode

- Expected: With seeded demo data, do it for real (open/close, tiles for Wi-Fi, Bluetooth, Sound, Brightness, Dark Mode, Focus, Night Mode); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE: all 7 tiles present (130) but unavailable reasons truncated ('no wireless i...','No audio devi...') and Wi-Fi glyph is blank square
- Severity/crate: MED markhor-control: honest reason unreadable

### S7-010 [UNTESTABLE] Control Hub — chevrons/back navigation, no stuck panel

- Expected: With seeded demo data, do it for real (chevrons/back navigation, no stuck panel); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: No Wi-Fi/BT hardware so no lists/chevrons reachable; back_to_tiles/Esc code control:1221/1524
- Severity/crate: Needs sim hardware

### S7-011 [FAIL] Control Hub — Control Hub keyboard/Esc/outside click

- Expected: With seeded demo data, do it for real (Control Hub keyboard/Esc/outside click); verify the visible result is correct, state persists after close/reopen where it should, no crash, freeze or dead control
- Evidence: LIVE Esc + outside click close ok. CODE: tiles view has NO keyboard navigation (handle_key tiles = true no-op), only lists/password
- Severity/crate: MED markhor-control

## Passes with caveats worth fixing

- S4-001: Firefox correctly omitted (not installed), pin_spec dock main.rs:494 — LIVE Xvfb :92 1280x720 comp-off fresh Alex: DOCK_READY items=6, centres Minder/Markpad/Terminal/Settings/sep/Trash, real icons shots-B/00-desktop.png
- S4-002: Active click minimises by design (2026-12-19), inactive activates — LIVE: click Minder launched (DOCK_BOUNCE id=files), 2nd click DOCK_TOGGLE Minimise, 3rd Restore; one window throughout
- S4-006: fps not isolated: debug build + parallel audit batches on host — LIVE: magnification on via Dock menu; width 373->443px at first sample <171ms, settled magnified Settings 09-mag-hover.png, sweep no stuck/jitter seen; paced frame loop code
- S4-010: Owner overlay rule honoured — LIVE: _NET_WORKAREA 0,28,1280,692 autohide off; maximised under Dock 24-max-overlay.png
- S4-012: Comp-off wallpaper blend; clamp 0.35 — LIVE comp-off: dock_alpha 0.35 vs 1.0 band diff 0.30, card px (123,118,140)->(252,252,253), icons readable 17/18
- S4-013: Stepper itself code-wiring, drag+config live — LIVE: icon_size=64 applied; top-edge drag -> icon_size=84 persisted in dock.toml (20-drag-resized.png); Settings +/- stepper code settings:7937
- S4-015: Not timed in isolation under parallel load — CODE: Settings dock-speed -> dock_animation_ms -> MotionKind::Dock (theme:1080) -> smoothing_alpha in step_animation
- S4-029: Not a live clock — LIVE 28-calendar-clock-file.png: Clock icon is STATIC art (~10:10 at 17:39), recorded honestly
- S4-030: Cursor not captured by scrot — CODE+LIVE clicks: pointer (hand) cursor on enter, ns-resize top 5px (dock:3095/3141); centres clicked accurately all session
- S4-031: Live RANDR resize not possible in fixed Xvfb — LIVE: logout, relogin 1024x600, pins/recents/icon size persisted, Dock centred (160); RANDR poll DOCK_RESIZED code
- S4-032: NOT release/QEMU timing; debug+host contention, retest on low-spec release — LIVE debug, taskset 2 cores, parallel batches: magnify settled <171ms first sample, Calculator click-to-window 1.23s, Markpad total 179-325ms warm
- S5-004: Unlock not tested (demo user has no PAM password) — LIVE: Lock Screen fullscreen Alex, Dock hidden, date/time (150-lock.png)
- S5-008: Opens System Settings, not per-app preferences — CODE: app Settings... -> markhor-settings (panel dispatch settings)
- S5-020: No widgets in Notice Center, notifications only — LIVE: clock click opens Notice Center (46), click again closes
- S5-022: Hardware connect UNPROVEN — LIVE: no Wi-Fi hardware/nmcli in VM, item honestly absent from bar; dropdown code+unit test wifi_menu_items_real_states
- S5-023: Hardware UNPROVEN — LIVE: no Bluetooth, item absent; bt dropdown code+unit tests
- S5-026: Status items absent here so those links code-only — LIVE clock link; CODE open_bar_menu panel:1111 Wi-Fi/Bluetooth/Sound/Battery/Menu Bar/Desktop & Dock pages all real Settings pages
- S5-031: 800px not tested; menus node clips rather than overlaps by code — LIVE 1024x600 Contacts (longest menus): menus end ~500px, status ~800px, no overlap (161)
- S6-004: Drag only from empty veil, not icons — LIVE: dots, wheel both ways, veil drag, Right/Left keys all paged (pixel diffs 0.176); 41 apps/28 per page=2 dots correct
- S6-005: Icon click itself code-wiring — CODE+LIVE Enter path: icon click hide()+launch_entry launcher:2070, same launch path proven
- S6-010: Debug+parallel load, not release timing — LIVE comp-off: ENTRANCE 260ms, MARKPAD_OPEN total 789ms cold debug, 179-325ms warm, backdrop=root blur
- S6-011: Icon is raw name cycle (utilities-terminal), no preview/picker; not auto-pinned to Dock — LIVE: Create Launcher My Clock/markhor-clock -> my-clock.desktop, found in Markpad (97-100)
- S6-017: Does not select the contact — LIVE: Zara Khan contact with phone (113); activation opens Contacts code
- S6-018: Errors are silent blank, Enter on calc does nothing (no copy) — LIVE: 2+3*4=14 (114); 1/0 no bogus result (115); unit tests calc_basics
- S6-019: Only 'X unit to unit' syntax — LIVE: 100 c to f = 212 f (116), 10 km to mi (117); unit tests
- S6-024: Walk caps 20,000 visited entries (search:125): larger homes can silently miss files; synchronous per keystroke — LIVE: 12,000 seeded files, needlezz found <0.86s incl typing (129)
- S7-002: Hardware UNPROVEN — LIVE: Unavailable in VM, tile inert; disc toggle/list/password/disconnect code control:1284-1380
- S7-003: Hardware UNPROVEN — LIVE: Unavailable, inert; power/list/pair/connect code
- S7-004: Real audio unproven; fixture labelled — FIXTURE LIVE: fake pactl on PATH, slider 50% dragged to 77% (set-sink-volume calls logged), disc mute set-sink-mute 1 (142-144)
- S7-005: Reason truncated, see S7-001 — LIVE: no backlight, unavailable tile, no dead slider
- S7-007: Banner itself partly behind widgets - notify batch note — LIVE: Focus on -> notify.toml dnd=true, notify-send banner suppressed (only post-DND id=2 BANNER_SHOWN in log)
- S7-008: Relogin-with-on not live-tested — LIVE: Night on -> xrandr Gamma 1.0:1.2:1.5 Brightness 0.95, control.toml persisted; off restored. Session login re-apply code

## Cross-batch notes
- Notification banner renders partly behind desktop widgets (white sliver, shots-B/135).
- Own apps publish no _NET_WM_PID (Dock Quit falls back to graceful close; foreign SIGTERM is the dangerous path).
- _MARKHOR_DOCK_ICON_CENTERS: Trash overwrites markhor-files key (genie target may misaim).
- Create Launcher icon is a raw icon-name cycle, no picker/preview.
- Moonlight: files only (no folders), apps capped ~6, notes 3, files 5, hidden files in visible dirs can match, calc Enter does nothing, 20k-entry walk cap.
