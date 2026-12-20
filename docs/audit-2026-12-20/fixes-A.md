# Fixes A — WM/session/ctl/core (2026-12-20)

19 FIXED, 2 REMAINING (S0-010 widgets/settings part, S15-020 batch C), 0 OWNER. No commit.
Tests: markhor-core 52, markhor-session 15, markhor-wm 16 (2 new), markhorctl ok — CARGO_BUILD_JOBS=1. Live Xvfb :91 comp-off 1280x720, custom Xlib clients; shots in shots-fixes-A/.

- **S0-010 REMAINING** — WM titlebar scales with font (28@11pt, >=40@20pt, unit text20_geometry_grows); Deck pills/labels scale _(Widgets/calendar/Settings 20pt are other batches' crates — row not fully closed by A)_
- **S1-010 FIXED** — Xvfb :91 kill -9 WM: Alpha+Beta alive on root, new WM re-adopted both, active set, Alpha 400x280+100,128 (shots-fixes-A/adopted.png) _(Root causes: no X save-set + reparent UnmapNotify read as withdrawal + unframe destroyed live client; all three fixed)_
- **S1-011 FIXED** — Autostart uses core apps::tokenise_exec (quote-aware, existing tokenise_exec_honours_quotes test passes) _(Not live-session retested)_
- **S1-014 FIXED** — proc_running: same uid + same DISPLAY + State not Z/X _(Code-verified; zombie live test not run)_
- **S1-017 FIXED** — Live: confirm-logout dialog shown (confirm.png), Esc closes, session only logs out on confirmed:true (dialog Log Out / markhorctl session logout --yes); WM unreachable = direct escape hatch _(Panel (B) needs no change: its unconfirmed logout now opens this dialog)_
- **S1-018 FIXED** — places_count in wm.toml; live WM started with places_count=6 -> _NET_NUMBER_OF_DESKTOPS=6; add/remove persist
- **S1-023 FIXED** — Live: markhorctl wm boguscmd -> {ok:false,unknown cmd} rc=1; WM IPC synchronous; show-desktop implemented _(markhorctl exits 1 on any ok:false)_
- **S2-010 FIXED** — Live: fullscreen 1280x720+0,0 (was 692+titlebar), restore exact; initial _NET_WM_STATE_FULLSCREEN client 1280x720+0,0; fullscreen frame raised above ABOVE shell _(No titlebar strip in fullscreen; Esc/keys remain app's)_
- **S2-015 FIXED** — Live: tile left 640x664, same tile again -> 400x280+100,128; tile right + tile none -> exact restore; drag>8px untiles at saved size (code) _(Tiled flag; saved geometry never overwritten by tiling/save_geo)_
- **S2-017 FIXED** — Live: parent activate -> stacking Above,Alpha,Dlg (dialog above parent) _(Transient group in focus())_
- **S2-018 FIXED** — Live: initial ABOVE preserved in _NET_WM_STATE; framed above/utility re-raised (state is on client, old scan only saw root frames) _(Client-message ABOVE add/remove/toggle honoured)_
- **S2-020 FIXED** — Live: wmctrl -m Name: markhor-wm (CHECK was CARDINAL not WINDOW); DESKTOP_GEOMETRY 1280,720; VIEWPORT+WORKAREA per desktop (6)
- **S2-030 FIXED** — Live: 3 seeded items rendered right-side with real icons/labels (icons.png), IPC desktop-icons lists them, double-click notes.txt -> DESKTOP_ICON_OPEN; select, drag-reposition persisted desktop-icons.json, wm.toml desktop_icons=false hides, dirs open Files, files xdg-open _(Settings toggle UI not in A crates (token exists); no icon rename/context menu/trash)_
- **S3-002 FIXED** — Comp-off GetImage root (blurred backdrop) + frames, alpha forced opaque; deck2.png real red/green thumbnails _(Occluded/other-Place windows may be stale/icon on bare server — inherent comp-off)_
- **S3-003 FIXED** — deck.png: 'Other — Place 2' tile present; click switches Place then focuses
- **S3-005 FIXED** — deck_grid() scales cols/tile; unit 11/20@1280x720,6@1024x600 fit; deck.png 12 tiles all on-screen
- **S3-016 FIXED** — Pills/labels/top offset scale with font (unit: 20pt pill >+50px wider, >=44 tall) _(Not screenshot-tested at 20pt)_
- **S15-019 FIXED** — Live: Ctrl+Q closed markhor-calculator-class client (per-client grab, first-party only; terminals/foreign keep Ctrl+Q) _(WM_DELETE to active window, not multi-window app quit; appkit may still add its own)_
- **S15-020 REMAINING** — Screenshot Esc is markhor-screenshot (batch C), not WM/session _(Left to C per task)_
- **S15-021 FIXED** — Live log: KEYBIND_CONFLICT launchpad and spotlight both bound to ctrl+alt+k; launchpad keeps it + notify-send best-effort; core keybinds::set() refuses conflicts by name _(Settings must surface set() Err (other batch))_
- **S15-022 FIXED** — Live: XF86AudioRaiseVolume/MonBrightnessUp fired (MEDIA_KEY ... no device in Xvfb); volume/mute/brightness via core hw, play/next/prev/stop via playerctl _(No OSD; playerctl may be absent (logged))_

## Cross-batch notes
- Panel (B): no change needed for logout — unconfirmed session logout opens WM dialog; `markhorctl session logout --yes` is the forced path (proof scripts using ctl logout must add --yes or click dialog).
- Settings: surface keybinds::set() conflict Err; add desktop_icons toggle (wm.toml, default true); S0-010 widgets/calendar/settings 20pt still owed.
- C: S15-020 screenshot Esc grab.
- Behaviour changes: WM IPC synchronous (3s timeout), markhorctl rc1 on ok:false, Deck shows all Places, fullscreen covers panel/Dock, Ctrl+Q grabbed on first-party clients only.
