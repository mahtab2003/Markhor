# Markhor audit FIX batch B (2026-12-20) — Dock/Panel/Launcher/Search/Control

**24 FIXED, 5 REMAINING, 0 OWNER** of 29. No commit. Crates only: markhor-dock/panel/launcher/search/control (5 files, +1222/-107).
Tests CARGO_BUILD_JOBS=1: dock 11, panel 5, launcher 6, search 6, control 9 = **37 pass** (was 31; +6 new). LIVE Xvfb :92 1280x720 + 1024x600 comp-off fresh Alex, debug, real wm/dock/panel/launcher/control/Mousepad/external XDND v5 source. Shots: shots-B-fix/. Other batches' in-tree changes present (appkit was mid-edit/broken for a while, then green).

## Cross-batch dependencies / follow-ups
- S4-022 Trash: batch D fixed markhor-files --trash in tree; verify in D.
- S5-011/12/13: appkit appmenu enabled model + files/notes/contacts state (panel already honours enabled).
- S5-030: settings Menu Bar Bluetooth switch (panel already reads show_bluetooth).
- S6-002 root: markhor-render should not negative-cache decode failures; launcher guard covers Markpad.
- S4-003: settings should surface show_indicators (Dock menu toggle exists).
- S5-005: session logout still terminates apps after confirm; WM_DELETE-all in markhor-session recommended.
- S4-017: Markpad drag-out needs veil+Dock drag design; Minder XDND + Markpad right-click pin done.

### S4-003 [FIXED]
- Evidence: LIVE :92 comp-off: show_indicators=false vs true dock-band pixel diff sum=6280, shots-B-fix/07,08; dock.toml key + Dock right-click 'Running Indicators' checked toggle
- Notes: Settings UI (markhor-settings, other batch) should also surface show_indicators; control exists in Dock menu today

### S4-008 [FIXED]
- Evidence: LIVE: Calculator label visible OVER maximised Calculator window shots-B-fix/06; show_label raises (StackMode::ABOVE) on every show

### S4-016 [FIXED]
- Evidence: LIVE drag Notes right: DOCK_DRAG_BEGIN, REORDER 2->3->4, DOCK_REORDER_PERSISTED pinned=[files,launchpad,calculator,clock,notes,settings] in dock.toml; unit reorder/merge_order
- Notes: Pinned apps among apps, files among files; running/recents/Trash fixed (macOS). Activation now on release. Missing pins preserved

### S4-017 [REMAINING]
- Evidence: PARTIAL LIVE: external XDND v5 source dropped markhor-weather.desktop -> DOCK_XDND_PINNED app=markhor-weather (Minder/GTK path); Markpad right-click Keep in Dock live-pinned Maps (S6-006)
- Notes: Markpad DRAG-OUT remains: Dock is unmapped under Markpad veil, needs veil+Dock drag session design (macOS shows Dock during Launchpad drag)

### S4-018 [FIXED]
- Evidence: LIVE XDND drop report-drop.txt (source proposed MOVE) -> pinned right of separator, original kept (reported Copy, never Move), shots-B-fix/05; Open/Remove menu was already live in audit
- Notes: Drop appends; position-based insertion not done

### S4-021 [FIXED]
- Evidence: LIVE: unsaved Mousepad, Dock right-click Quit -> DOCK_QUIT wm-delete windows=1, app alive with save prompt shots-B-fix/32,33. No SIGTERM anywhere in dock Quit
- Notes: Hung app = Force Quit territory, no silent kill fallback

### S4-022 [FIXED]
- Evidence: DEPENDENCY batch D: markhor-files now parses --trash/trash:// (files main.rs:9261,9358 FILES_TRASH_ARG) in tree; Dock side unchanged (execs markhor-files --trash)
- Notes: Fixed by D, not B; live proof belongs to D's report - parent verify D landed

### S4-023 [FIXED]
- Evidence: LIVE: trash full vs empty pixel diff sum=49195 (was 0.0), DOCK_TRASH_STATE items=1, shots-B-fix/02,03; user-trash-full(-dark), 1s store poll

### S4-025 [FIXED]
- Evidence: LIVE 1280x720 22 pins icon_size=64: fitted 47px, centres 51..1227, Trash reachable, shots-B-fix/01-overflow-fresh + 01c live-change; unit fitted_icon_size
- Notes: Live-caught+fixed: anim sizes seeded from old list stayed 64; now clamped to fitted. Min 16px

### S4-026 [FIXED]
- Evidence: LIVE 1024x600 same 22 pins/64: fitted 36px, centres 39..984, shots-B-fix/31; unit small-screen
- Notes: Magnification reserve applied only when shrinking needed

### S5-005 [FIXED]
- Evidence: LIVE: Log Out... -> centred modal 'Are you sure you want to log out? All applications will quit. Unsaved changes may be lost.' Cancel/Log Out shots-B-fix/14; Esc -> PANEL_LOGOUT_CANCELLED, session alive
- Notes: Confirm path (Enter/Log Out -> session IPC) not live-fired (would end test session); code single call site. Session crate still terminates apps after confirm - WM_DELETE-all in session is a follow-up for its batch

### S5-010 [FIXED]
- Evidence: LIVE: unsaved Mousepad Quit -> PANEL_QUIT wm-delete windows=1, Mousepad save-changes prompt, text intact shots-B-fix/29 (was SIGTERM, gone)
- Notes: Desktop-focused Minder: WM_DELETE its windows by class, no pkill

### S5-011 [REMAINING]
- Evidence: Panel side verified correct: published enabled honoured (dim draw, activate_item refuses, keyboard skips). Root still in tree: markhor-appkit appmenu::publish enabled=(label!='-') lib.rs:2175, Menus type has no enabled field
- Notes: APPKIT+APPS: add enabled to Menus/publish, files/notes/contacts supply real state + republish on selection change

### S5-012 [REMAINING]
- Evidence: As S5-011 (panel honours enabled; appkit always publishes true)
- Notes: Notes Restore/Delete Forever/Undo state needs appkit model

### S5-013 [REMAINING]
- Evidence: As S5-011
- Notes: Contacts edit/delete state needs appkit model

### S5-017 [FIXED]
- Evidence: LIVE: Right/Right/Left PANEL_MENU_SWITCH idx=1,2,1 why=key hover=0; type-ahead 'h' -> hover=4; unit type_ahead/neighbour (wrap, disabled skipped, 800ms buffer)
- Notes: Left/Right still adjust volume when slider row selected

### S5-018 [FIXED]
- Evidence: LIVE: menu open, pointer slid along bar -> PANEL_MENU_SWITCH idx=0,3 why=hover, shots-B-fix/13; status items included

### S5-029 [FIXED]
- Evidence: LIVE comp-off: panel_alpha 1.0 bar px (252,252,253) vs 0.3 (163,159,175) was diff 0.0, shots-B-fix/09,10; unit bar_colour
- Notes: Dock-style wallpaper-average blend, clamped >=0.55 for text readability

### S5-030 [REMAINING]
- Evidence: Panel already reads show_bluetooth (load_panel_items); Settings Menu Bar page (settings:9039) still has Battery/Wi-Fi/Sound/Moonlight/Control, no Bluetooth switch_row
- Notes: SETTINGS batch: one switch_row panelitem:show_bluetooth + default-true in handler matches! list (settings:16621)

### S6-002 [FIXED]
- Evidence: Launcher guard on Markpad open: icon file exists (app_icon_origin) but cached lookup None = poisoned negative cache -> drop IconCache, invalidate scenes, MARKPAD_ICON_CACHE_RETRY log. Markpad live shots real icons 22/23
- Notes: Transient rsvg failure not reproduced live (cannot force); ROOT fix recommended in markhor-render: do not negative-cache decode failures (lookup render:3672)

### S6-006 [FIXED]
- Evidence: LIVE: right-click Maps in Markpad -> Open/Keep in Dock/Reveal in Minder shots-B-fix/23b; Keep -> MARKPAD_DOCK_PINNED id=markhor-maps, dock.toml + Dock centre 769
- Notes: Live-caught: menu epoch closed Markpad under own menu; launcher adopts epoch. No jiggle/long-press/delete

### S6-012 [FIXED]
- Evidence: LIVE: Bogus App/no-such-binary-xyz -> 'Command not found on this system', no .desktop written, editor stays open shots-B-fix/30; unit command_program (env/VAR=/quotes)
- Notes: Same-slug overwrite now refused too (code; not separately live)

### S6-015 [FIXED]
- Evidence: LIVE: unicorn no-results, file created, repeat query found unicorn-file.txt shots-B-fix/19,20; cache cleared on open + 2s TTL + toggles in key

### S6-016 [FIXED]
- Evidence: LIVE: 'secretcontentword' (body only) -> zebra-ideas, subtitle 'Notes · the secretcontentword lives here' shots-B-fix/17; unit notes_content_search (name first, trash/dot-dirs excluded, 256KiB cap)
- Notes: Activation still xdg-open .md (pre-existing), not Notes deep-link

### S6-020 [FIXED]
- Evidence: LIVE 'ma': Maps, Markhor Store, Openbox Configuration Manager, Ristretto, ImageMagick last shots-B-fix/18; unit ranking_prefix_beats_substring. Files ranked too, hidden files excluded

### S6-021 [FIXED]
- Evidence: LIVE: search.toml apps/files/calculator=false, cached 'zebra' -> No results shots-B-fix/21 (cache key carries search.toml)

### S6-022 [FIXED]
- Evidence: LIVE: 'No results for "qqzzxx"' centred shots-B-fix/16 (double-subtract removed)

### S7-001 [FIXED]
- Evidence: LIVE shots-B-fix/24,25: 'No Wi-Fi device/No Bluetooth device/No audio device/No backlight' wrapped 2 lines, Wi-Fi lucide glyph (was blank square: full-colour opaque icon tinted), Dark Mode glyph likewise; unit short_reason
- Notes: Raw probe reason logged (cc_log unavailable)

### S7-011 [FIXED]
- Evidence: LIVE: Tab/Down/Down/Right CONTROL_KEY sel=0 wifi,2 sound,4 dark,5 focus, accent focus ring shots-B-fix/25; unit tile_move
- Notes: Enter/Space=body click, Left/Right adjust slider tile, Shift-Tab back; Enter-activate not separately live-fired in final run
