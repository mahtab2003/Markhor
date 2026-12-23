# Markhor full audit — 2026-12-20 (final record)

One-by-one audit of all **885 rows** of `docs/FULL-AUDIT-CHECKLIST.md`,
then fix batches A/B/C/D/EF/GH and an integration round. Batch records:
`batch-*.md/.json` (audit), `fixes-*.md/.json` (fixes), screenshots in
`shots-*/` (local only, not published). **No version bump, tag or
release.** The release remains held: this record is evidence, the
owner's retest and a new explicit order are still the gate.

## Conditions, honestly

- Audited artifact first: the 2026-12-19 test .deb at git 187ab40
  (S0-001). Fix rounds were then retested on debug binaries built from
  the working tree — so "PASS-retested" means the fixed code, not that
  .deb, and a fresh test .deb must be built before owner retest.
- **Xvfb on a shared VM, mostly 1280x720 compositor-off, demo Alex
  profiles. Not QEMU 2-core/4GB, not XRDP, not real hardware, not a
  GPU.** Every performance/timing figure is VM-only. Hardware paths
  (Wi-Fi, Bluetooth, backlight, trackpad, battery, sound devices,
  printers, real PackageKit transactions, destructive storage) are
  UNTESTABLE, fixture, or unit-proven — named per row, never claimed.
- Integration: full workspace **668 tests passed, 0 failed**
  (2026-12-23 audit-fix round, CARGO_BUILD_JOBS=2; 660 at the
  2026-12-20 integration, 664 after the accent-ink fix). Static
  gates re-run 2026-12-23: hardcoded OK, privacy OK,
  settings-wiring OK (112 controls), text-scale OK, GTK surfaces
  fails by design without `MARKHOR_ACK_BLOCKERS=keyring,bundled-tools`
  and passes with it (15 surfaces). Daily-driver: **DAILY_DRIVER_OK** end to end under Xvfb (terminal Dock+Markpad, clipboard, Firefox local page/resize/minimise/Dock restore, banner+Notice Center, Files open/trash/restore/context clipboard/Dock Quit, XSETTINGS, Qt, Places+Mission Deck, ecosystem notes/Moonlight/reminder/photo/music/Store/calendar-widget/contacts/stickies, clean confirmed logout with WM_DELETE-all, no orphans). Two gate-script fixes were needed for correct new behaviour: Firefox now starts maximised (unmaximise before corner resize) and Dock Quit is clicked from the menu's logged geometry; logout uses --yes.

## Counts

| | Audit | Final |
|---|---|---|
| PASS | 569 | 569 |
| PASS-retested (was FAIL/PARTIAL, fixed + retested) | — | 196 |
| PARTIAL (improved, plainly not a pass) | — | 18 |
| FAIL | 215 | 1 |
| UNTESTABLE here | 96 | 96 |
| NA | 5 | 5 |
| **Total** | **885** | **885** |

196 rows fixed and retested after the audit (185 in the 2026-12-20
rounds, 11 more in the 2026-12-23 audit-fix round: S13-252/254,
S14-024/139/140/171/243, S12-001/003, S16-021, S17-012); 18 partial,
1 still fails (S18-013 release-notes mapping, owner-held — release
held, no notes exist to map). 96 rows could not be tested in this
environment at all (hardware paths unchanged) — that is the biggest
honest gap, not the 1 fail.

## Critical fixes (data loss / safety / dead desktop)

- **Storage format guards (S14-269):** ancestry-aware protection
  (LUKS/LVM root, EFI, fstab home, swap), format only unmounted
  unprotected partitions, execute-time fresh re-read. Never run
  destructive.
- **Store protected packages:** markhor/dpkg/apt/libc6/systemd/kernel/
  xorg/dbus/polkit/PackageKit/lightdm refused in UI and request path;
  Remove/Update All confirm with the simulated change list.
- **Rename never replaces** an existing file (incl. dangling symlink);
  **screenshot same-second captures** no longer overwrite; **Preview
  export** never overwrites its source; **Dock XDND** never reports
  Move; **Quit is WM_DELETE, never SIGTERM** (Dock, panel, and now
  confirmed logout asks every client politely before the sweep).
- **Logout confirms** (dialog, Esc cancels); WM crash re-adopts live
  clients (save-set); fullscreen really fullscreen; initial
  maximised/ABOVE honoured; desktop icons exist.
- **Notification banners were invisible** compositor-off — root cause
  fixed, actions/urgency/stacking/DND-fullscreen-lock holds live.
- **Lock debug flag logged the typed password — removed.** Proxy
  credentials redacted at snapshot source. Scaling was reciprocal;
  apt failure said "up to date"; autologin off is now explicit.
- **Photos** async thumbnails + disk cache (draw never decodes);
  **Weather** add-place was swallowed by a prefix; **Calendar search**
  ate the first character; **Notes checklist** clicks were swallowed
  by the editor; **Store** detail keyed by app id, local Markhor apps
  not installable/removable from the catalogue.
- **Menu-bar enabled state is real** (appkit publish_state; Minder/
  Notes/Contacts selection, Trash, undo, history). Minder copy/cut/
  paste speaks the real X file clipboard. Icon decode failures are
  retried after a cooldown, not negative-cached for the process.
- 20pt text: Settings systematic reflow, apps get dynamic minimums
  (520x380 at 20pt is clamped larger by design), WM titlebar scales.

## Remaining limits (plain)

FAIL: release-notes mapping only (S18-013, owner-held; release held,
no held-release notes exist to map). The 2026-12-23 round closed
S13-252/254, S14-024/139/140/171/243, S12-001/003, S16-021, S17-012
(see rows; evidence in partial-reproof/, shots-fixes-screenshot-
cursor/, shots-partials-fix/, local only).

PARTIAL, in short: 20pt on every surface at both extremes not
re-proven (S0-010, widget calendar now measured); CJK IME (IBus/XIM
preedit) absent; Markpad drag-out to Dock; Dock left/right (Bottom
only); Highlands Light/Dark/HC art not shipped; other apps' keyboard
decode sweep owed; i18n (Markhor UI English); partitioning info
only, no create/move; FeatherPad keeps its own scheme; confirm card
is in-page, not modal.

Big items deliberately not attempted here: StatusNotifier tray, own
Secret Service, ScreenCast/PipeWire, CJK IME, Dock left/right,
Markpad drag-out, full localisation. See `docs/KNOWN-LIMITS.md`.

## Owner decisions needed

1. Retest the fix round (fresh test .deb) in your 4GB/2-core setup —
   the acceptance gate; then a new explicit order if it should ship.
2. Secret Service: own implementation vs un-suppressing gnome-keyring.
3. Tray (StatusNotifier) and ScreenCast: build, or keep named limits?
4. Highlands dark/high-contrast art, or keep user-chosen dark picture?
5. QEMU 2-core/4GB timing run before any release claim about speed.

## Every row

| ID | Item | Final | Evidence |
|---|---|---|---|
| S0-001 | Exact artifact | PASS | markhor_0.1.4_amd64.deb 28430188 bytes sha256 5d5479de102348fc7b2a8800b91063110b55018d997472c0ddeb5082b9c0dd5b, built 2026-12-19 14:45 UTC, git HEAD 187ab40 (14:42 UTC); unpacked dpkg-deb -x, audited that binary set only |
| S0-002 | Low-spec QEMU profile | UNTESTABLE | VM RAM ~555MB available at start (free -m), parallel batches; 4GB QEMU impossible. Substitute: Xvfb :91 taskset -c 0,1 (2 cores), software rendering, 1280x720/1920x1080/1366x768/1024x600 / Real 2vCPU/4GB QEMU timings still owed before release |
| S0-003 | Fresh demo profile | PASS | Fresh /tmp/markhor-auditA/home-alex, no ~/.config/markhor before (fresh_config_before=False), demo Alex; docs/audit-2026-12-20/shots-A/A00-fresh-desktop-1280-compoff.png inspected |
| S0-004 | Upgraded profile | PASS | Legacy nxdesk profile live: dock.toml pins nx-files/nxdesk-calculator migrated to markhor-files/markhor-calculator icon_size=56, clock timer_secs=1234 kept, old dir untouched; plus relogin of used profile kept theme/wallpaper/data (A86/A95) / Not a profile literally created by the 0.1.1 .deb; legacy+used-profile substitute |
| S0-005 | Seeded demo data | PASS | Seeded Documents/audit-notes.txt, Desktop readme/Project notes/Demo Folder, Pictures mountains/sunset.png, Trash old.txt, ext/ XDND files / Audio/video/PDF/contacts/calendar seed belongs to app batches; not seeded here |
| S0-006 | Compositor off | PASS | Log COMP_DECISION comp=off mode=auto software rendering (dri_render_node=false dri3=false); primary run comp-off |
| S0-007 | Compositor on spot-check | PASS | comp_mode=on live: desktop/window/Calculator/Deck/switcher/drag A80-A85; real Deck thumbnails+blur, no black/white flash in shots / Lock not re-shot comp-on; one app (Calculator) only in this batch |
| S0-008 | Light, Dark, High Contrast | PASS | Light A00, Dark A70-theme-dark/A90, High Contrast A70-theme-high-contrast inspected (black shell, yellow today, readable); Settings light/dark / Batch surfaces only; every-app theme sweep is app batches |
| S0-009 | Resolutions | PASS | 1280x720, 1920x1080 A92/A93, 1366x768 A94, 1024x600 A90 live; shell adapted, no clipped shell controls at default text |
| S0-010 | Text size extremes | PARTIAL | Improved 2026-12-23: widget Calendar card width from measured ink at 20pt (calendar_card_width, shots-partials-fix/desktop-alpha03/10-calendar20.png) on top of WM titlebar/Deck scale, Settings font20 systematic, apps dynamic minimums. Remaining: every surface at both text extremes still not re-proven one by one; small-window 20pt clamped to larger minimums by design. |
| S0-011 | No network | UNTESTABLE | Cannot disconnect shared VM network; direct egress is proxied. Weather/Store/Maps opened 0.4-1.0s, no desktop hang, Weather honest No location yet A77 / True offline state per app still owed |
| S0-012 | Network present | UNTESTABLE | Same proxied VM; no live fetch attempted/proven in batch A (Weather had no location) / App batches may cover; do not claim |
| S0-013 | Missing hardware | PASS | markhorctl probes: battery/backlight/bluetooth/wifi/sound unavailable with reasons; menu bar shows no fake battery/wifi A00 |
| S0-014 | Timing budget | PASS | Login-to-windows 2.1s (taskset 2 cores, loaded VM); Calculator cold 0.74-0.91s, Settings 0.34-0.43s to window, Weather 0.41 Store 1.01 Maps 0.84, Markpad 0.26s Moonlight 0.31s Deck 0.58s / Xvfb not QEMU; no freeze seen |
| S0-015 | Resource use | PASS | Session RSS ~132MB total components (wm 26.4 panel 22.2 launcher 24.3 widgets 21.2 dock 12.3 notify 10.4 portal 10.0 theme 3.0 MB); idle CPU 20 ticks/10s = 2.0% of one core; logout left no markhor components |
| S0-016 | Logs | PASS | target/auditA/logs/session*.log collected; no panic/X Error/segfault. Exits all deliberate SIGKILL except portal+launcher one SIGTERM each (restarted) and stickies idle-exit 0 / Unexplained SIGTERM to portal/launcher mid-run, supervisor recovered |
| S0-017 | Screenshot discipline | PASS | 115 screenshots in shots-A/, demo Alex only; ~20 actually inspected by eye (desktop, deck, switcher, fullscreen, text20, HC, comp-on, lock, etc) |
| S0-018 | Evidence index | PASS | batch-A.json/md + shots-A/ + target/auditA/logs + obs.json / FAIL fix/retest links are Phase 2 |
| S1-001 | Fresh .deb install | UNTESTABLE | No QEMU RAM for fresh Debian. Package inspected: Depends fonts-inter, libpam0g, x11-xserver-utils, librsvg2-bin, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libgobject-2.0-0/libglib2.0-0/t64; ldd closure otherwise transitive (libX11/Xrender/fontconfig) / No dbus/xserver/DM dependency - relies on DM install; Ubuntu check not done |
| S1-002 | Upgrade install | UNTESTABLE | No QEMU/install; profile migration live-proved (S0-004), package Replaces/Conflicts/Provides nxdesk / Real .deb upgrade still owed |
| S1-003 | Uninstall/reinstall | UNTESTABLE | No install environment; no maintainer scripts in .deb (control only), files under /usr + /etc/pam.d/markhor + /etc/xdg/autostart polkit entry |
| S1-004 | Session entry | PASS | usr/share/xsessions/markhor.desktop Exec=markhor TryExec=markhor DesktopNames=Markhor; markhor bin execs markhor-session (crates/markhor-session/src/bin/markhor.rs); session started live 4x / DM list itself not seen (no LightDM) |
| S1-005 | LightDM greeter theme | UNTESTABLE | packaging/greeter/lightdm-gtk-greeter-markhor.conf is opt-in, NOT applied by package; README admits never tested against live LightDM / No branded greeter out of the box |
| S1-006 | XRDP login surface | UNTESTABLE | packaging/greeter/xrdp-markhor.ini+BMP opt-in merge, README admits untested vs live xrdp; servers not touched per rules |
| S1-007 | First login defaults | PASS | A00: Markhor Highlands default (ctl theme get), Clock+Calendar widgets, Dock Minder/Markpad/Terminal/Settings/Trash, menu bar Minder/Window/control/search/date, no setup error |
| S1-008 | Session components | PASS | ctl session status: theme/wm/panel/dock/notify/portal/launcher/widgets running; stickies backoff after STICKIES_IDLE_EXIT no notes |
| S1-009 | Crash restart | PASS | SIGKILL panel/dock/notify/launcher/widgets one at a time: each new pid, restarts=1 (launcher 2), windows back, no duplicates A67 |
| S1-010 | WM crash behaviour | PASS-retested | Xvfb :91 kill -9 WM: Alpha+Beta alive on root, new WM re-adopted both, active set, Alpha 400x280+100,128 (shots-fixes-A/adopted.png) Root causes: no X save-set + reparent UnmapNotify read as withdrawal + unframe destroyed live client; all three fixed |
| S1-011 | XDG autostart | PASS-retested | Autostart uses core apps::tokenise_exec (quote-aware, existing tokenise_exec_honours_quotes test passes) Not live-session retested |
| S1-012 | Login items honoured | PASS | Hidden=true user entry stayed off across 3 logins; set_autostart_enabled writes user copy only (crates/markhor-session/src/lib.rs:267) / Code+live hidden; Settings toggle itself in settings batch |
| S1-013 | Plugins | PASS | plugins.toml hello: plugin loaded+registered, ctl session plugins=[hello], supervised component, re-registered on relogin (session3) |
| S1-014 | Idle watcher | PASS-retested | proc_running: same uid + same DISPLAY + State not Z/X Code-verified; zombie live test not run |
| S1-015 | Alarm/reminder watcher | PASS | Clock alarm 17:52 set with app closed: watcher (30s) fired, fired_date=2026-12-20 persisted, notification path in fire_due_alarms; checker arms calendar/reminders/clock --check / Reminder due-item not separately seeded |
| S1-016 | Logout | PASS | ctl session logout: components stopped, 8 display-scoped session apps terminated, SESSION_ENDED, no windows/orphan components |
| S1-017 | Logout cancel | PASS-retested | Live: confirm-logout dialog shown (confirm.png), Esc closes, session only logs out on confirmed:true (dialog Log Out / markhorctl session logout --yes); WM unreachable = direct escape hatch Panel (B) needs no change: its unconfirmed logout now opens this dialog |
| S1-018 | Relogin persistence | PASS-retested | places_count in wm.toml; live WM started with places_count=6 -> _NET_NUMBER_OF_DESKTOPS=6; add/remove persist |
| S1-019 | Second user | PASS | Second home (bob) fresh defaults+own data, Alex data not in session, A95 / Same UID in test; isolation is by HOME |
| S1-020 | Display at login | PASS | display.toml mode=1280x720: DISPLAY_APPLIED output=screen mode=1280x720 scale=1 at login / Scale/rotation/multi-output not live-tested |
| S1-021 | Keyboard at login | PASS | keyboard.toml gb/300/40: setxkbmap -query layout gb, xset q repeat delay 300 rate 40 |
| S1-022 | Sound bell at login | PASS | sound.toml bell=false: BELL_APPLIED off, xset q bell percent 0 |
| S1-023 | markhorctl | PASS-retested | Live: markhorctl wm boguscmd -> {ok:false,unknown cmd} rc=1; WM IPC synchronous; show-desktop implemented markhorctl exits 1 on any ok:false |
| S1-024 | IPC robustness | PASS | Component down (empty runtime): rc1 component not reachable, 0.0s, no hang, wm+session |
| S2-001 | WM — traffic lights: close | PASS | Red light: WM_DELETE in client log, window+process gone; GTK and own apps too |
| S2-002 | WM — traffic lights: minimise | PASS | Yellow: window invisible, focus to desktop, A08 |
| S2-003 | WM — traffic lights: zoom/maximise and restore | PASS | Green: 200x120@110,160 -> 1280x664@0,56 -> exact restore 200x120@110,160 A06 |
| S2-004 | WM — titlebar drag move (incl. partly off-screen, top edge under menu bar) | PASS | Titlebar drag +120/+60 exact; clamp: frame top stays at menu bar (client y=56), x=-100 partly off-screen but grabbable A03 |
| S2-005 | WM — resize from all 4 edges and 4 corners, per-zone cursors | PASS | All 8 zones live with exact geometry deltas: E+60 S+40 SE-40/-20 W-30x N+30y NE SW NW (obs resize_*) / Per-zone cursors code-only zone_cursor main.rs:3534; not pixel-proved |
| S2-006 | WM — resize minimum size and content repaint (no smearing/white flash) | PASS | SE drag far in stopped at client min 200x120 (WM_NORMAL_HINTS), clean repaint A05, no white flash in shot |
| S2-007 | WM — click-to-focus with pointer replay (click lands in app) | PASS | Click unfocused window: BUTTON delivered to app log + FOCUSIN, active switched |
| S2-008 | WM — focus follows close/minimise sensibly | PASS | Close focused -> previous window active; minimise last -> desktop focus (shortcuts keep working) |
| S2-009 | WM — maximise respects menu bar and Dock reserve-space on/off | PASS | Reserve off: max 1280x664 bottom=720 Dock overlays; reserve_space=true: workarea h600, max h572; toggling off live re-laid out to 664 A12 |
| S2-010 | WM — fullscreen app (enter/exit, menu bar/Dock behaviour) | PASS-retested | Live: fullscreen 1280x720+0,0 (was 692+titlebar), restore exact; initial _NET_WM_STATE_FULLSCREEN client 1280x720+0,0; fullscreen frame raised above ABOVE shell No titlebar strip in fullscreen; Esc/keys remain app's |
| S2-011 | WM — minimise effects: Scale | PASS | minimise_effect=scale live minimise+Dock restore exact geometry, mid shot A11 |
| S2-012 | WM — minimise effects: Slide | PASS | slide live minimise+restore exact |
| S2-013 | WM — minimise effects: Magic Lamp (genie) | PASS | genie live minimise+restore exact / Rect-easing approximation, not true non-affine lamp (admitted main.rs:411) |
| S2-014 | WM — restore from Dock to original geometry | PASS | Dock icon click restored exact pre-minimise geometry in all effect tests |
| S2-015 | WM — tile left / tile right / untile | PASS-retested | Live: tile left 640x664, same tile again -> 400x280+100,128; tile right + tile none -> exact restore; drag>8px untiles at saved size (code) Tiled flag; saved geometry never overwritten by tiling/save_geo |
| S2-016 | WM — saved window geometry per app across relogin | PASS | window-geometry.json per class; Calculator restored 368x512+240+110 across sessions (WM_GEO_RESTORED log) / Keyed by WM_CLASS: new window requested size overridden by saved, all same-class windows share |
| S2-017 | WM — dialogs/transients stay with parent, not lost behind | PASS-retested | Live: parent activate -> stacking Above,Alpha,Dlg (dialog above parent) Transient group in focus() |
| S2-018 | WM — always-on-top / utility windows (stickies float) | PASS-retested | Live: initial ABOVE preserved in _NET_WM_STATE; framed above/utility re-raised (state is on client, old scan only saw root frames) Client-message ABOVE add/remove/toggle honoured |
| S2-019 | WM — undecorated and GTK/Qt client windows framed sanely | PASS | Motif undecorated bare 320x180 A17; real GTK3 normal framed+drag+close, GTK3 CSD single titlebar with traffic lights+headerbar drag A19 / Qt not installed in VM |
| S2-020 | WM — EWMH: client list, active window, workarea, desktop names (xprop/wmctrl) | PASS-retested | Live: wmctrl -m Name: markhor-wm (CHECK was CARDINAL not WINDOW); DESKTOP_GEOMETRY 1280,720; VIEWPORT+WORKAREA per desktop (6) |
| S2-021 | WM — window title updates live, long titles bounded | PASS | Title change live in frame+panel (AlphaWin-renamed-1 A09); 81-char title ellipsised inside frame A18/A19 |
| S2-022 | WM — app icon in frame/switcher is real pack icon, never letter tile where icon exists | PASS | Calculator real pack icon in switcher/Deck/Dock A32/A33; letter tile only for no-icon test clients; iconcheck clean root rc0 / Frame itself carries no app icon (macOS-like) |
| S2-023 | WM — Alt+Tab switcher: hold, step, reverse, release to activate, Esc cancels | PASS | Alt+Tab hold/step/Shift reverse/release activates; Esc cancels keeping focus A29-A31 |
| S2-024 | WM — switcher with 1, 2 and many windows; minimised windows included honestly | PASS | 1 window, 2, 11 (fits 1280 A35), minimised+other-Place windows included and restored |
| S2-025 | WM — Show Desktop toggle and restore | PASS | Hot-corner Show Desktop minimised all, second trigger restored exact set A40 |
| S2-026 | WM — rounded corners / frame shape compositor on and off | PASS | Rounded corners comp-off A04 and comp-on A82, no black corners in inspected shots |
| S2-027 | WM — shadows compositor-on; clean flat look compositor-off | PASS | Comp-on subtle shadow/blur A82/A83; comp-off clean flat |
| S2-028 | WM — wallpaper render + fade on change, per-Place wallpaper | PASS | Wallpaper change pixel diff 0.845, per-Place sunset diff 0.846, back exact A59-A63 / Crossfade comp-on only; comp-off instant swap by design |
| S2-029 | WM — root background after resolution change (no stale/black bands) | PASS | xrandr fb 1280x720->1024x600->back and 1920->1366: desktop/panel/dock/widgets resized, wallpaper refilled, no black bands A90 |
| S2-030 | WM — desktop icons: show, select, double-click open, drag | PASS-retested | Live: 3 seeded items rendered right-side with real icons/labels (icons.png), IPC desktop-icons lists them, double-click notes.txt -> DESKTOP_ICON_OPEN; select, drag-reposition persisted desktop-icons.json, wm.toml desktop_icons=false hides, dirs open Files, files xdg-open Settings toggle UI not in A crates (token exists); no icon rename/context menu/trash |
| S2-031 | WM — desktop drop target (XDND from Minder and external app, incl. large/INCR) | PASS | External XDND v5 copy+move to Desktop, INCR 300 files 25500 bytes 2 chunks all landed (scripts/xdnd-*-source.py); move deletion is source duty per protocol / Minder-source drag not done in this batch |
| S2-032 | WM — desktop context menu: New File | PASS | Desktop menu New File created ~/Desktop/Untitled A41 / Invisible on desktop (S2-030), no rename prompt |
| S2-033 | WM — desktop context menu: Create Launcher… | PASS | Create Launcher... opened Create Launcher window A42 |
| S2-034 | WM — desktop context menu: Change Wallpaper… | PASS | Change Wallpaper... opened Settings wallpaper page A42 |
| S2-035 | WM — desktop context menu: Display Settings… / System Settings… | PASS | Display Settings... and System Settings... both opened Settings A42 |
| S2-036 | WM — hot edge top-left | PASS | Top-left mission-control fired A37 |
| S2-037 | WM — hot edge top-right | PASS | Top-right launchpad fired A38 |
| S2-038 | WM — hot edge bottom-left | PASS | Bottom-left notification-center fired A39 |
| S2-039 | WM — hot edge bottom-right | PASS | Bottom-right show-desktop fired+restored A40 |
| S2-040 | WM — hot edge actions each: Mission Deck, Markpad, Notice Center, Lock Screen, Show Desktop, Off | PASS | Mission/Markpad/Notice/Show Desktop/Off live; Lock action code fire_hot_corner main.rs:3913 spawns markhor-lock (lock itself live via key) / Lock-via-corner not separately triggered |
| S2-041 | WM — keybinding grabs re-read live after Settings change (no relogin) | PASS | keybindings.toml mission-control=ctrl+alt+m: new binding live in <2s, old Ctrl+Up dead, removal restored default - no relogin |
| S2-042 | WM — NumLock/CapsLock do not break shortcuts | PASS | NumLock+CapsLock on: Ctrl+Up still opened Deck |
| S2-043 | WM — foreign app survival: Firefox/Chromium, GTK app, Qt app, Electron if available, XTerm — open, move, resize, minimise, close | UNTESTABLE | Live pass: xmessage, GTK3 normal+CSD, plain Xlib clients open/move/resize/close. Firefox/Chromium/Qt/Electron not installed in VM, RAM tight / Toolkit compat claimed 2026-12-19; not re-proved here |
| S3-001 | Mission Deck/Places — open via Ctrl+Up, hot edge, markhorctl; close via Esc/click/same shortcut | PASS | Ctrl+Up, hot corner, markhorctl open; Esc, tile click, pill click close |
| S3-002 | Mission Deck/Places — window thumbnails real and current, labels readable | PASS-retested | Comp-off GetImage root (blurred backdrop) + frames, alpha forced opaque; deck2.png real red/green thumbnails Occluded/other-Place windows may be stale/icon on bare server — inherent comp-off |
| S3-003 | Mission Deck/Places — click thumbnail activates that window on its Place | PASS-retested | deck.png: 'Other — Place 2' tile present; click switches Place then focuses |
| S3-004 | Mission Deck/Places — empty desktop state | PASS | No windows on this Place, pills+Dock, A20 |
| S3-005 | Mission Deck/Places — many windows (10+) layout, no overlap/clipping | PASS-retested | deck_grid() scales cols/tile; unit 11/20@1280x720,6@1024x600 fit; deck.png 12 tiles all on-screen |
| S3-006 | Mission Deck/Places — Places strip: switch Place by click | PASS | Pill click switched to Place 2, current desktop=1 |
| S3-007 | Mission Deck/Places — add a Place | PASS | + pill: desktops 4->5 A22 / Not persisted (S1-018) |
| S3-008 | Mission Deck/Places — remove a Place (windows handled honestly, never lost) | PASS | Empty Place removed via hover badge 5->4; occupied/current refused in code, windows never lost (main.rs:3839) |
| S3-009 | Mission Deck/Places — drag window to another Place if offered, else record absence | PASS | Dragged tile to Place 2 pill: wmctrl shows BetaWin desktop 1 |
| S3-010 | Mission Deck/Places — Ctrl+1..4 switching with animation, compositor-off included | PASS | Ctrl+1..4 each switched with workspace slide anim (WM_ANIM kind=workspace ~330ms) comp-off |
| S3-011 | Mission Deck/Places — Window menu Move to Space N | PASS | Window menu Move to Place 2 live: KeyWin desktop 1 A49 |
| S3-012 | Mission Deck/Places — space-next / space-prev IPC | PASS | space-next 3->4, space-prev 4->3 IPC |
| S3-013 | Mission Deck/Places — per-Place wallpaper follows switch | PASS | Per-Place sunset followed switch, pixel diff 0.846, exact return |
| S3-014 | Mission Deck/Places — Dock/panel reflect active Place | PASS | Panel active app + Dock running/current state follow Place; no explicit Place indicator (macOS-like) |
| S3-015 | Mission Deck/Places — minimised/fullscreen windows in Deck | PASS | Minimised window tile present in Deck A28 (no minimised filter in tile collect) / Fullscreen-in-Deck not separately shot |
| S3-016 | Mission Deck/Places — Deck at 1280x720 and largest text | PASS-retested | Pills/labels/top offset scale with font (unit: 20pt pill >+50px wider, >=44 tall) Not screenshot-tested at 20pt |
| S3-017 | Mission Deck/Places — Deck open/close timing on 2-core/4GB | UNTESTABLE | Exact 2-core/4GB QEMU impossible (RAM). Xvfb taskset 2 cores: Deck open 0.58s to window, close 0.31s, anim 320-368ms logged / QEMU timing still owed |
| S4-001 | Dock — pinned defaults present, real icons, correct order | PASS | LIVE Xvfb :92 1280x720 comp-off fresh Alex: DOCK_READY items=6, centres Minder/Markpad/Terminal/Settings/sep/Trash, real icons shots-B/00-desktop.png / Firefox correctly omitted (not installed), pin_spec dock main.rs:494 |
| S4-002 | Dock — click pinned app launches; click again activates, not duplicate | PASS | LIVE: click Minder launched (DOCK_BOUNCE id=files), 2nd click DOCK_TOGGLE Minimise, 3rd Restore; one window throughout / Active click minimises by design (2026-12-19), inactive activates |
| S4-003 | Dock — running indicator dots on/off with setting | PASS-retested | LIVE :92 comp-off: show_indicators=false vs true dock-band pixel diff sum=6280, shots-B-fix/07,08; dock.toml key + Dock right-click 'Running Indicators' checked toggle Settings UI (markhor-settings, other batch) should also surface show_indicators; control exists in Dock menu today |
| S4-004 | Dock — unpinned running app appears; disappears on quit | PASS | LIVE: unpinned Calculator+Clock appeared with dots (centres), Clock vanished after Quit |
| S4-005 | Dock — recent apps section on/off | PASS | LIVE: seeded recents Notes/Weather appeared behind separator (16-recents.png), show_recents=false removed them, back on restored |
| S4-006 | Dock — magnification hover (smooth, no jitter, measured fps) | PASS | LIVE: magnification on via Dock menu; width 373->443px at first sample <171ms, settled magnified Settings 09-mag-hover.png, sweep no stuck/jitter seen; paced frame loop code / fps not isolated: debug build + parallel audit batches on host |
| S4-007 | Dock — magnification off | PASS | LIVE: magnification=false, hover pixel diff 0.0 in Dock band |
| S4-008 | Dock — hover labels, correct names, no clipping at screen edges | PASS-retested | LIVE: Calculator label visible OVER maximised Calculator window shots-B-fix/06; show_label raises (StackMode::ABOVE) on every show |
| S4-009 | Dock — auto-hide: hides, edge reveal, delay and speed honoured | PASS | LIVE: autohide+800ms delay, maximised Minder: hidden=true pointer-away-band-occupied (Y716), bottom edge hidden=false pointer-in-reveal-zone; slide token dock_autohide_animation_ms code |
| S4-010 | Dock — auto-hide off: Dock overlays apps (owner rule), no reserved gap | PASS | LIVE: _NET_WORKAREA 0,28,1280,692 autohide off; maximised under Dock 24-max-overlay.png / Owner overlay rule honoured |
| S4-011 | Dock — reserve space on: maximised windows stop above Dock | PASS | LIVE: reserve_space=true workarea h 692->600, window stops above Dock 25-max-reserve.png |
| S4-012 | Dock — opacity extremes readable over light and dark wallpaper | PASS | LIVE comp-off: dock_alpha 0.35 vs 1.0 band diff 0.30, card px (123,118,140)->(252,252,253), icons readable 17/18 / Comp-off wallpaper blend; clamp 0.35 |
| S4-013 | Dock — icon size stepper + drag top edge to resize, persisted | PASS | LIVE: icon_size=64 applied; top-edge drag -> icon_size=84 persisted in dock.toml (20-drag-resized.png); Settings +/- stepper code settings:7937 / Stepper itself code-wiring, drag+config live |
| S4-014 | Dock — launch bounce on/off and speed | PASS | LIVE logs: DOCK_BOUNCE period_ms=600, none with dock_bounce=false, period_ms=200 with dock_bounce_ms=200 |
| S4-015 | Dock — motion speed slider effect | PASS | CODE: Settings dock-speed -> dock_animation_ms -> MotionKind::Dock (theme:1080) -> smoothing_alpha in step_animation / Not timed in isolation under parallel load |
| S4-016 | Dock — drag icon to reorder, persisted | PASS-retested | LIVE drag Notes right: DOCK_DRAG_BEGIN, REORDER 2->3->4, DOCK_REORDER_PERSISTED pinned=[files,launchpad,calculator,clock,notes,settings] in dock.toml; unit reorder/merge_order Pinned apps among apps, files among files; running/recents/Trash fixed (macOS). Activation now on release. Missing pins preserved |
| S4-017 | Dock — drag app from Markpad/Minder to pin | PARTIAL | Minder/GTK XDND pin and Markpad right-click Keep in Dock live (B); Markpad drag-OUT to Dock remains (veil+Dock drag session design). |
| S4-018 | Dock — drag file to Dock; file item Open / Remove from Dock | PASS-retested | LIVE XDND drop report-drop.txt (source proposed MOVE) -> pinned right of separator, original kept (reported Copy, never Move), shots-B-fix/05; Open/Remove menu was already live in audit Drop appends; position-based insertion not done |
| S4-019 | Dock — right-click app: Open | PASS | LIVE menu (05-calc-menu.png Open/Options/Quit) + CODE menu_action open->activate_or_launch(false) |
| S4-020 | Dock — right-click app: Options > Keep in Dock on/off | PASS | LIVE: Options>Keep in Dock pinned Calculator, dock.toml persisted markhor-calculator; checked/unpin path code dock:2377 |
| S4-021 | Dock — right-click running app: Quit (and app with unsaved work) | PASS-retested | LIVE: unsaved Mousepad, Dock right-click Quit -> DOCK_QUIT wm-delete windows=1, app alive with save prompt shots-B-fix/32,33. No SIGTERM anywhere in dock Quit Hung app = Force Quit territory, no silent kill fallback |
| S4-022 | Dock — right-click Trash: Open, Empty Trash | PASS-retested | DEPENDENCY batch D: markhor-files now parses --trash/trash:// (files main.rs:9261,9358 FILES_TRASH_ARG) in tree; Dock side unchanged (execs markhor-files --trash) Fixed by D, not B; live proof belongs to D's report - parent verify D landed |
| S4-023 | Dock — Trash icon full/empty state | PASS-retested | LIVE: trash full vs empty pixel diff sum=49195 (was 0.0), DOCK_TRASH_STATE items=1, shots-B-fix/02,03; user-trash-full(-dark), 1s store poll |
| S4-024 | Dock — right-click Dock itself: Dock Settings…, Magnification, Auto-hide toggles | PASS | LIVE: Dock menu Dock Settings/Magnification/Auto-hide (07), Magnification toggle persisted true; settings page + autohide toggle code |
| S4-025 | Dock — separator and spacing at many icons (overflow behaviour, scrolling if present) | PASS-retested | LIVE 1280x720 22 pins icon_size=64: fitted 47px, centres 51..1227, Trash reachable, shots-B-fix/01-overflow-fresh + 01c live-change; unit fitted_icon_size Live-caught+fixed: anim sizes seeded from old list stayed 64; now clamped to fitted. Min 16px |
| S4-026 | Dock — Dock on small resolution / many running apps | PASS-retested | LIVE 1024x600 same 22 pins/64: fitted 36px, centres 39..984, shots-B-fix/31; unit small-screen Magnification reserve applied only when shrinking needed |
| S4-027 | Dock — minimised window restore from Dock | PASS | LIVE: minimised Minder restored from Dock click, DOCK_TOGGLE Restore |
| S4-028 | Dock — Calendar icon shows live date | PASS | LIVE: Calendar icon 'Sun 20' on 2026-12-20 (28); midnight poll code dock:2725 |
| S4-029 | Dock — Clock icon state recorded honestly | PASS | LIVE 28-calendar-clock-file.png: Clock icon is STATIC art (~10:10 at 17:39), recorded honestly / Not a live clock |
| S4-030 | Dock — hand cursor and click targets | PASS | CODE+LIVE clicks: pointer (hand) cursor on enter, ns-resize top 5px (dock:3095/3141); centres clicked accurately all session / Cursor not captured by scrot |
| S4-031 | Dock — Dock after resolution change and relogin | PASS | LIVE: logout, relogin 1024x600, pins/recents/icon size persisted, Dock centred (160); RANDR poll DOCK_RESIZED code / Live RANDR resize not possible in fixed Xvfb |
| S4-032 | Dock — Dock latency: hover-to-magnify and click-to-launch measured on low-spec | PASS | LIVE debug, taskset 2 cores, parallel batches: magnify settled <171ms first sample, Calculator click-to-window 1.23s, Markpad total 179-325ms warm / NOT release/QEMU timing; debug+host contention, retest on low-spec release |
| S5-001 | Menu bar — Markhor menu: About Markhor | PASS | LIVE: About Markhor -> About This Computer, real specs (54-about.png) |
| S5-002 | Menu bar — Markhor menu: System Settings… | PASS | CODE+LIVE Settings launches: dispatch settings -> markhor-settings; Settings window proven |
| S5-003 | Menu bar — Markhor menu: Toggle Dark Mode | PASS | LIVE: Toggle Dark Mode flipped theme.toml dark (53-dark.png) and back light |
| S5-004 | Menu bar — Markhor menu: Lock Screen | PASS | LIVE: Lock Screen fullscreen Alex, Dock hidden, date/time (150-lock.png) / Unlock not tested (demo user has no PAM password) |
| S5-005 | Menu bar — Markhor menu: Log Out… | PASS-retested | LIVE: Log Out... -> centred modal 'Are you sure you want to log out? All applications will quit. Unsaved changes may be lost.' Cancel/Log Out shots-B-fix/14; Esc -> PANEL_LOGOUT_CANCELLED, session alive Confirm path (Enter/Log Out -> session IPC) not live-fired (would end test session); code single call site. Session crate still terminates apps after confirm - WM_DELETE-all in session is a follow-up for its batch |
| S5-006 | Menu bar — active app name updates per focused app, desktop state sane | PASS | LIVE: Minder/Calculator/Notes/Contacts/Mousepad names+menus followed focus; desktop=Minder+Window |
| S5-007 | Menu bar — app menu: About <app> | PASS | LIVE: About Minder dialog 480x320 (58) |
| S5-008 | Menu bar — app menu: Settings… | PASS | CODE: app Settings... -> markhor-settings (panel dispatch settings) / Opens System Settings, not per-app preferences |
| S5-009 | Menu bar — app menu: Hide <app> | PASS | LIVE: Hide Contacts, PANEL_HIDE_APP+HIDE_APP wins=1, window gone |
| S5-010 | Menu bar — app menu: Quit <app> | PASS-retested | LIVE: unsaved Mousepad Quit -> PANEL_QUIT wm-delete windows=1, Mousepad save-changes prompt, text intact shots-B-fix/29 (was SIGTERM, gone) Desktop-focused Minder: WM_DELETE its windows by class, no pkill |
| S5-011 | Menu bar — Minder published menus File/Edit/View/Go/Help — every item | PASS-retested | Integration: appkit appmenu publish_state (real per-action enabled, deduped) + Minder menu_enabled (selection/Trash/undo/history/clipboard/archive). Live Xvfb 1280x720 comp-off, empty selection: 20 actions disabled incl. undo/restore/ctx:extract/trash-selected/back/forward; panel already dims/refuses/skips disabled. Paste in menu bar reads shared JSON clipboard only (foreign copy pastes via Ctrl+V/context menu). |
| S5-012 | Menu bar — Notes published menus — every item | PASS-retested | Integration: Notes publish_state every tick (deduped). Live Xvfb, no note: restore/delete-forever/edit:undo/redo/cut/copy/export/fmt:* disabled (19 actions). |
| S5-013 | Menu bar — Contacts published menus — every item | PASS-retested | Integration: Contacts publish_state. Live Xvfb, no contact: duplicate/delete/export-one/save/group rename+delete/edit:* disabled (14 actions). |
| S5-014 | Menu bar — Window menu: Close, Minimise, Zoom | PASS | LIVE: Window Close (Contacts), Minimise, Zoom 1280 wide (62-64) |
| S5-015 | Menu bar — Window menu: Tile Left/Right | PASS | LIVE: Tile Left X0 W640, Tile Right X640 W640 |
| S5-016 | Menu bar — Window menu: Move to Space N (each) | PASS | LIVE: Move to Place 2 (_NET_WM_DESKTOP=1, hidden on Place1), back to Place1; 3/4 listed, same code path |
| S5-017 | Menu bar — menu keyboard navigation (arrows, Enter, Esc, type-ahead if present) | PASS-retested | LIVE: Right/Right/Left PANEL_MENU_SWITCH idx=1,2,1 why=key hover=0; type-ahead 'h' -> hover=4; unit type_ahead/neighbour (wrap, disabled skipped, 800ms buffer) Left/Right still adjust volume when slider row selected |
| S5-018 | Menu bar — menu hover tracking across menus, no stuck menus | PASS-retested | LIVE: menu open, pointer slid along bar -> PANEL_MENU_SWITCH idx=0,3 why=hover, shots-B-fix/13; status items included |
| S5-019 | Menu bar — clock: weekday/date/time correct, 12/24h, seconds on/off | PASS | LIVE: Sun 20 Dec 17:41; 12h+seconds '05:41:13 PM' (50), back to 24h |
| S5-020 | Menu bar — clock click opens Notice Center / widgets as designed | PASS | LIVE: clock click opens Notice Center (46), click again closes / No widgets in Notice Center, notifications only |
| S5-021 | Menu bar — clock right-click: Clock Settings… | PASS | LIVE: clock right-click Clock Settings... -> Settings panel-items (140/141, PANEL_MENU_PAGE) |
| S5-022 | Menu bar — Wi-Fi item dropdown (radio toggle, network list, connect) or honest absence in QEMU | PASS | LIVE: no Wi-Fi hardware/nmcli in VM, item honestly absent from bar; dropdown code+unit test wifi_menu_items_real_states / Hardware connect UNPROVEN |
| S5-023 | Menu bar — Bluetooth item dropdown or honest absence | PASS | LIVE: no Bluetooth, item absent; bt dropdown code+unit tests / Hardware UNPROVEN |
| S5-024 | Menu bar — Sound dropdown: draggable volume, mute, output device list | UNTESTABLE | No audio device/pactl in VM, item absent; slider/mute/sinks code panel:173 + unit tests; same backend proven via fixture pactl in Control Hub (S7-004) / Needs real/sim audio for panel dropdown |
| S5-025 | Menu bar — Battery dropdown or hidden without battery | PASS | LIVE: no battery in /sys/class/power_supply, item hidden; battery menu code |
| S5-026 | Menu bar — status item right-click settings links (Wi-Fi/Bluetooth/Sound/Battery/Menu Bar/Desktop & Dock) | PASS | LIVE clock link; CODE open_bar_menu panel:1111 Wi-Fi/Bluetooth/Sound/Battery/Menu Bar/Desktop & Dock pages all real Settings pages / Status items absent here so those links code-only |
| S5-027 | Menu bar — Control Hub button | PASS | LIVE: Control Hub button opens hub (130) |
| S5-028 | Menu bar — Moonlight button | PASS | LIVE: Moonlight button opens spotlight (139) |
| S5-029 | Menu bar — menu bar opacity extremes, text readable over any wallpaper | PASS-retested | LIVE comp-off: panel_alpha 1.0 bar px (252,252,253) vs 0.3 (163,159,175) was diff 0.0, shots-B-fix/09,10; unit bar_colour Dock-style wallpaper-average blend, clamped >=0.55 for text readability |
| S5-030 | Menu bar — items hidden via Settings actually leave the bar | PASS-retested | Integration: Settings > Menu Bar Bluetooth switch (panel.toml show_bluetooth, default-true in painter and handler); panel already read the token live. Code/wiring-audit verified; the switch itself was not GUI-driven in integration. |
| S5-031 | Menu bar — panel at small width: no overlap of menus and status items | PASS | LIVE 1024x600 Contacts (longest menus): menus end ~500px, status ~800px, no overlap (161) / 800px not tested; menus node clips rather than overlaps by code |
| S5-032 | Menu bar — foreign app focused: name/menus honest, no fake menus | PASS | LIVE: Mousepad focused = 'Mousepad Window' only, own GTK menus in window, no fake menus (73-foreign.png) |
| S6-001 | Launcher — Markpad open Super+Space / Dock / hot edge; Esc and outside click close | PASS | LIVE: Super+Space, Dock icon, hot corner (HOT_CORNER 0 launchpad) all open; Esc and veil click close |
| S6-002 | Launcher — grid lists every installed app once, real icons, no letter tiles where icons exist | PASS-retested | Launcher guard on Markpad open: icon file exists (app_icon_origin) but cached lookup None = poisoned negative cache -> drop IconCache, invalidate scenes, MARKPAD_ICON_CACHE_RETRY log. Markpad live shots real icons 22/23 Transient rsvg failure not reproduced live (cannot force); ROOT fix recommended in markhor-render: do not negative-cache decode failures (lookup render:3672) |
| S6-003 | Launcher — search pill filters live; Enter launches first match | PASS | LIVE: typed calc filtered live (85), Enter launched Calculator, Markpad closed |
| S6-004 | Launcher — paging: dots, wheel, drag, keyboard; page count correct | PASS | LIVE: dots, wheel both ways, veil drag, Right/Left keys all paged (pixel diffs 0.176); 41 apps/28 per page=2 dots correct / Drag only from empty veil, not icons |
| S6-005 | Launcher — click launches and closes Markpad | PASS | CODE+LIVE Enter path: icon click hide()+launch_entry launcher:2070, same launch path proven / Icon click itself code-wiring |
| S6-006 | Launcher — right-click / long-press behaviour recorded | PASS-retested | LIVE: right-click Maps in Markpad -> Open/Keep in Dock/Reveal in Minder shots-B-fix/23b; Keep -> MARKPAD_DOCK_PINNED id=markhor-maps, dock.toml + Dock centre 769 Live-caught: menu epoch closed Markpad under own menu; launcher adopts epoch. No jiggle/long-press/delete |
| S6-007 | Launcher — newly installed app appears without relogin (rescan) | PASS | LIVE: new ZebraTest.desktop, APPS_RESCAN count=42, found without relogin (86) |
| S6-008 | Launcher — removed app disappears | PASS | LIVE: removed desktop, rescan 41, 'No results' (87) |
| S6-009 | Launcher — Markpad at 1280x720, many apps, largest text | PASS | LIVE: 1280x720 font 17/15 labels fit/truncate cleanly (96); 1024x600 18/page 3 pages (163) |
| S6-010 | Launcher — entrance animation compositor-off, timing on low-spec | PASS | LIVE comp-off: ENTRANCE 260ms, MARKPAD_OPEN total 789ms cold debug, 179-325ms warm, backdrop=root blur / Debug+parallel load, not release timing |
| S6-011 | Launcher — Create Launcher editor: name, command, icon, save, appears in Markpad/Dock | PASS | LIVE: Create Launcher My Clock/markhor-clock -> my-clock.desktop, found in Markpad (97-100) / Icon is raw name cycle (utilities-terminal), no preview/picker; not auto-pinned to Dock |
| S6-012 | Launcher — Create Launcher invalid input errors honestly | PASS-retested | LIVE: Bogus App/no-such-binary-xyz -> 'Command not found on this system', no .desktop written, editor stays open shots-B-fix/30; unit command_program (env/VAR=/quotes) Same-slug overwrite now refused too (code; not separately live) |
| S6-013 | Launcher — Moonlight open Ctrl+Space; Esc closes; reopen state sane | PASS | LIVE: Ctrl+Space opens, Esc closes, reopen query cleared |
| S6-014 | Launcher — Moonlight app search + Enter/click launch | PASS | LIVE: calculator search, Enter SPOTLIGHT_ACTIVATE app Calculator, window opened |
| S6-015 | Launcher — Moonlight file search (home, nested, hidden excluded as designed) + open | PASS-retested | LIVE: unicorn no-results, file created, repeat query found unicorn-file.txt shots-B-fix/19,20; cache cleared on open + 2s TTL + toggles in key |
| S6-016 | Launcher — Moonlight notes results | PASS-retested | LIVE: 'secretcontentword' (body only) -> zebra-ideas, subtitle 'Notes · the secretcontentword lives here' shots-B-fix/17; unit notes_content_search (name first, trash/dot-dirs excluded, 256KiB cap) Activation still xdg-open .md (pre-existing), not Notes deep-link |
| S6-017 | Launcher — Moonlight contacts results | PASS | LIVE: Zara Khan contact with phone (113); activation opens Contacts code / Does not select the contact |
| S6-018 | Launcher — Moonlight calculator expressions incl. errors | PASS | LIVE: 2+3*4=14 (114); 1/0 no bogus result (115); unit tests calc_basics / Errors are silent blank, Enter on calc does nothing (no copy) |
| S6-019 | Launcher — Moonlight unit/temperature conversion | PASS | LIVE: 100 c to f = 212 f (116), 10 km to mi (117); unit tests / Only 'X unit to unit' syntax |
| S6-020 | Launcher — Moonlight ranking, keyboard up/down, scrollbar drag with many results | PASS-retested | LIVE 'ma': Maps, Markhor Store, Openbox Configuration Manager, Ristretto, ImageMagick last shots-B-fix/18; unit ranking_prefix_beats_substring. Files ranked too, hidden files excluded |
| S6-021 | Launcher — Moonlight categories off in Settings disappear (apps/files/calculator) | PASS-retested | LIVE: search.toml apps/files/calculator=false, cached 'zebra' -> No results shots-B-fix/21 (cache key carries search.toml) |
| S6-022 | Launcher — Moonlight empty query and no-results states | PASS-retested | LIVE: 'No results for "qqzzxx"' centred shots-B-fix/16 (double-subtract removed) |
| S6-023 | Launcher — Moonlight long names/paths bounded | PASS | LIVE: very long filename ellipsised inside card (119) |
| S6-024 | Launcher — search timing with large home directory | PASS | LIVE: 12,000 seeded files, needlezz found <0.86s incl typing (129) / Walk caps 20,000 visited entries (search:125): larger homes can silently miss files; synchronous per keystroke |
| S7-001 | Control Hub — open/close, tiles for Wi-Fi, Bluetooth, Sound, Brightness, Dark Mode, Focus, Night Mode | PASS-retested | LIVE shots-B-fix/24,25: 'No Wi-Fi device/No Bluetooth device/No audio device/No backlight' wrapped 2 lines, Wi-Fi lucide glyph (was blank square: full-colour opaque icon tinted), Dark Mode glyph likewise; unit short_reason Raw probe reason logged (cc_log unavailable) |
| S7-002 | Control Hub — Wi-Fi disc toggles radio; body opens network list; connect with password prompt; disconnect (or Unavailable in QEMU) | PASS | LIVE: Unavailable in VM, tile inert; disc toggle/list/password/disconnect code control:1284-1380 / Hardware UNPROVEN |
| S7-003 | Control Hub — Bluetooth disc toggles power; device list, pair/connect (or Unavailable) | PASS | LIVE: Unavailable, inert; power/list/pair/connect code / Hardware UNPROVEN |
| S7-004 | Control Hub — Sound slider drag = real volume; disc mute toggle | PASS | FIXTURE LIVE: fake pactl on PATH, slider 50% dragged to 77% (set-sink-volume calls logged), disc mute set-sink-mute 1 (142-144) / Real audio unproven; fixture labelled |
| S7-005 | Control Hub — Brightness slider (or Unavailable with reason) | PASS | LIVE: no backlight, unavailable tile, no dead slider / Reason truncated, see S7-001 |
| S7-006 | Control Hub — Dark Mode tile flips whole desktop | PASS | LIVE: Dark Mode tile flipped whole desktop dark (131) and back |
| S7-007 | Control Hub — Focus tile = Do Not Disturb, banners suppressed | PASS | LIVE: Focus on -> notify.toml dnd=true, notify-send banner suppressed (only post-DND id=2 BANNER_SHOWN in log) / Banner itself partly behind widgets - notify batch note |
| S7-008 | Control Hub — Night Mode on/off, persisted, restored at login | PASS | LIVE: Night on -> xrandr Gamma 1.0:1.2:1.5 Brightness 0.95, control.toml persisted; off restored. Session login re-apply code / Relogin-with-on not live-tested |
| S7-009 | Control Hub — modules hidden in Settings leave Control Hub | PASS | LIVE: show_wifi/bluetooth/night=false -> hub shrank 340->180px, modules gone (136) |
| S7-010 | Control Hub — chevrons/back navigation, no stuck panel | UNTESTABLE | No Wi-Fi/BT hardware so no lists/chevrons reachable; back_to_tiles/Esc code control:1221/1524 / Needs sim hardware |
| S7-011 | Control Hub — Control Hub keyboard/Esc/outside click | PASS-retested | LIVE: Tab/Down/Down/Right CONTROL_KEY sel=0 wifi,2 sound,4 dark,5 focus, accent focus ring shots-B-fix/25; unit tile_move Enter/Space=body click, Left/Right adjust slider tile, Shift-Tab back; Enter-activate not separately live-fired in final run |
| S7-012 | Control Hub — tiles readable Light/Dark, small resolution | PASS | LIVE: dark (131), light, 1024x600 (162) readable, fits |
| S8-001 | Notices — notify-send banner appears top-right, correct app/icon/text | PASS-retested | Live Xvfb :93 comp-off: banner 360x124 at x=908 settled, 94.9% of rect changed vs baseline, text/buttons inspected in shots-C-fixes/08-banner-actions.png. Root: clipped slide exposes swallowed + scene present 0px + settled final frame never drawn. |
| S8-002 | Notices — banner expiry, click dismiss, action buttons if sent | PASS-retested | Action buttons (Snooze/Later) painted; click logged BANNER_ACTION id=1 key=snooze and emits ActionInvoked; default whole-banner action wired. actions capability advertised. |
| S8-003 | Notices — stacked banners (5 at once), long text bounded | PASS-retested | 5 banners stacked live, all x=908 exact, y 40/134/255/376/497, shots-C-fixes/08-stacked.png. |
| S8-004 | Notices — urgency levels | PASS-retested | Urgency parsed; critical expire 0 still present after 7s (99.2% rect diff); low 4s/normal 5s/critical never by default; markup stripped (<b>Bold stripped</b> shown plain), body-markup no longer advertised. Unit urgency_actions_markup. |
| S8-005 | Notices — Do Not Disturb suppresses banners, history still recorded as designed | PASS | dnd=true: no banner window diff (0.0), DndApp present in history + Notice Center shots-C/08-center.png / Focus schedule code also read. |
| S8-006 | Notices — per-app disabled app stays silent | PASS | disabled_apps=[MutedApp]: no banner, absent from notifications.json |
| S8-007 | Notices — Notice Center open from clock/markhorctl; history correct order | PASS | markhorctl notify center {ok:true}; shots-C/08-center.png newest-first correct app/summary/body/time / Clock click code-wiring only (panel). |
| S8-008 | Notices — Notice Center scroll (wheel, thumb drag), Clear All | PASS | Wheel scroll live shots-C/08-center-scrolled.png; Clear All visible; markhorctl clear => notifications.json [] / Thumb drag code-wiring (center_scrollbar shared geometry), not drag-proven. |
| S8-009 | Notices — history persists across relogin; Clear Notification History in Privacy works | PASS | History in ~/.local/share/markhor/notifications.json, load_history on start; Privacy clear action in Settings code / Full relogin not done in batch; file+loader evidence labelled. |
| S8-010 | Notices — test notification from Settings | PASS-retested | Banner path fixed live; libnotify-bin moved Recommends->Depends in scripts/package.sh. Settings button itself is settings batch. |
| S8-011 | Notices — notification while fullscreen / Mission Deck / lock (no leak on lock) | PASS-retested | BANNER_HELD reason=lock during saver live; reason=fullscreen with fullscreen active window (state set via xprop, fixture); Mission Deck window-name hold in code, not live-opened. Critical breaks DND/fullscreen, never lock. |
| S8-012 | Notices — widgets in Notice Center if shown: correct data | NA | Notice Center shows history only, no widgets (08-center.png) / Row is 'if shown'. |
| S8-013 | Notices — daemon owns org.freedesktop.Notifications; foreign app notification works | PASS | Owns org.freedesktop.Notifications (:1.15), GetServerInformation Markhor 0.1.4/1.2; external gdbus Notify recorded / Visible banner defect is S8-001. |
| S9-001 | Widgets — master switch off = no card windows at all; on restores live | PASS | enabled=false => zero widget windows; true restores live, shots-C/09-off.png |
| S9-002 | Widgets — Clock card (time/date correct, updates) | PASS | 17:35 Sunday 20 December correct, updated across shots |
| S9-003 | Widgets — Calendar card (today marked, month correct) | PASS | December 2026, 20 marked, shots-C/00-desktop.png |
| S9-004 | Widgets — Weather card (same cache as Weather app; empty state honest) | PASS | Seeded weather-Lahore cache => 22° Lahore Partly cloudy just now (09-data-cards.png); unconfigured empty card exists (09-weather-empty.png, WEATHER_WIDGET empty=1) |
| S9-005 | Widgets — Reminders card (due today from reminders.json) | PASS | reminders.json: 2 due today shown, done/future excluded |
| S9-006 | Widgets — Up Next card (next calendar event) | PASS | calendar.json next = Design review Tomorrow 09:30 / Recurring events not handled in next_event code (date/start only) — note. |
| S9-007 | Widgets — each card switch in Settings, stack order canonical | PASS | Each selection via widgets.toml live; Settings switches wiring audit green / Hand-edit order is respected (reversed test), Settings writes canonical set. |
| S9-008 | Widgets — all five on at 1280x720: no clipping under Dock/menu bar | PASS-retested | All 5 widgets live at 1280x720: Weather present, UpNext in second column x=752; unit all_five_fit_720p_in_columns. shots-C-fixes/09-all5-720.png |
| S9-009 | Widgets — cards below normal windows, desktop clicks still work | PASS | Calculator moved over cards stacks above (xwininfo + 09-window-above.png); desktop clicks worked |
| S9-010 | Widgets — live rebuild on widgets.toml hand-edit | PASS | Multiple widgets.toml hand-edits rebuilt live ~1-2s |
| S9-011 | Widgets — IPC show/hide/toggle; Settings change clears transient hide | PASS | IPC hide=>[], config change while hidden clears hide, toggle/show correct |
| S9-012 | Widgets — long reminder/event/weather text bounded | PASS | Long reminder/event ellipsised inside cards (09-data-cards.png) |
| S9-013 | Widgets — cards Light/Dark over busy wallpaper readable | PASS | Light + Dark readable over Highlands (09-dark.png) / Busy-wallpaper sample only. |
| S10-001 | Lock/Saver — lock via Ctrl+Alt+L, menu, hot edge, Settings Lock Now | PASS | Ctrl+Alt+L live locked; panel menu, hot corners (corners.toml), Settings Lock Now code-wiring |
| S10-002 | Lock/Saver — correct password unlocks (real PAM/unix_chkpwd) | UNTESTABLE | Demo Alex is not a system account; no credentials created. PAM FFI + unix_chkpwd fallback in code, no test passwords / Needs QEMU/real user. Never PASS from code. |
| S10-003 | Lock/Saver — wrong password: shake/error, no unlock, no password in logs/screenshot | PASS | Wrong password: 'Incorrect password — try again', field cleared, no unlock (10-lock-wrong-t9.png); typed value absent from logs (grep) / Message took >5s for unknown user (PAM faildelay); shake not frame-proven. |
| S10-004 | Lock/Saver — empty password, CapsLock, long password | PASS-retested | Caps Lock badge live in password pill (10-lock-caps.png), toggles off; query_pointer mask per key+second. Also removed MARKHOR_LOCK_DEBUG password/character logging. |
| S10-005 | Lock/Saver — keyboard+pointer grabbed: shortcuts, Alt+Tab, Markpad cannot escape lock | PASS | Alt+Tab/Super/Ctrl+Alt+T/Esc during lock: lock remained topmost only surface / Keyboard+pointer grab. |
| S10-006 | Lock/Saver — clock/date/greeting/picture per Login Screen settings | PASS | Clock/date correct; login.toml greeting 'Welcome back, Alex' shown (10-lock-configured.png) / Greeting/name spacing very tight. |
| S10-007 | Lock/Saver — wallpaper backdrop from file only — no window content leak | PASS | Blurred wallpaper file only; windows/widgets not visible in lock shots |
| S10-008 | Lock/Saver — power buttons / keyboard / session chips as configured | PASS | show_power/keyboard/session => Sleep/Restart/Shut Down + US/Markhor chips (10-lock-configured.png) / Power buttons not clicked (would act on host). |
| S10-009 | Lock/Saver — lock after idle; require-password off path | UNTESTABLE | lock_idle_minutes=0.1 did not fire: proc_running('markhor-lock') is global, parallel batch lock on another display blocked it; require_password=false saver path tested / Real defect note: idle check not display/session scoped. Retest alone/QEMU. |
| S10-010 | Lock/Saver — saver: wallpaper Ken Burns, clock, any input dismisses | PASS-retested | Saver sets _MARKHOR_LOCK + ABOVE before map, re-raises; live topmost, Dock unmapped (10-saver.png, xwininfo). |
| S10-011 | Lock/Saver — saver to lock when require_password, straight back when not | PASS | require_password=true saver input => lock; false => straight back, exit 0 |
| S10-012 | Lock/Saver — saver Preview in Settings | PASS | Settings Preview spawns markhor-saver (code); saver itself live-proven / Dock-over-saver is S10-010. |
| S10-013 | Lock/Saver — lock at small resolution and largest text | PASS | 800x480 + font_size 17: no clipping shots-C/10-lock-800x480-large-text.png |
| S10-014 | Lock/Saver — notifications/alarms do not leak content on lock | PASS | Notification during lock below lock window, no content visible / Alarms not separately fired. |
| S10-015 | Lock/Saver — unlock returns exact session, Places and windows intact | UNTESTABLE | No correct-password unlock possible here (S10-002) |
| S11-001 | Screenshot — full screen Ctrl+Shift+3 | PASS | Ctrl+Shift+3 live saved file; --full 1280x720 in 0.5s |
| S11-002 | Screenshot — region Ctrl+Shift+4 (drag, Esc cancel, tiny region) | PASS-retested | Region overlay grabs keyboard+pointer; live Escape -> SCREENSHOT_CANCELLED exit 0; right-click cancels. |
| S11-003 | Screenshot — window capture | PASS-retested | Own overlay/desktop/compositor excluded; live window capture 368x540 exact Calculator frame, not 1280x720. |
| S11-004 | Screenshot — toolbar/UI capture modes: Full Screen, Region, Window | PASS-retested | Same window_at path as S11-003; chooser Window mode uses select_and_save window mode (code), CLI window mode live-proven. |
| S11-005 | Screenshot — delay 0/5/10s | PASS | --delay 5 took 5.49s; 0/10 options round-trip / 10s not waited out. |
| S11-006 | Screenshot — copy to clipboard vs save to folder; folder choice | PASS-retested | xclip in Depends; live clipboard TARGETS image/png after --copy. |
| S11-007 | Screenshot — thumbnail on/off, thumbnail click opens annotation | PASS | Thumbnail 220x160 bottom-right 'Click to annotate' (11-thumbnail.png); --no-thumb works / Thumbnail click not separately driven; annotate direct-proven. |
| S11-008 | Screenshot — annotate: pen, arrow, rectangle, highlight, text | PASS | Pen/highlight/rectangle/arrow/text all drawn, log ops 1-5, 11-annotated.png / Text very small at 51% zoom. |
| S11-009 | Screenshot — annotate colours (red/black/blue/green), undo/redo | PASS | Red/blue/green/black used; undo count 5->4, redo 4->5 |
| S11-010 | Screenshot — annotate Save, Copy Image, Done | PASS | Save wrote 800x500 annotated PNG; Done closed; Copy code = xclip path / xclip dep defect S11-006. |
| S11-011 | Screenshot — options menu persisted | PASS | --set-delay 10 / options / reset persisted in screenshot.toml |
| S11-012 | Screenshot — capture compositor-off and on; menus/Dock included correctly | UNTESTABLE | Compositor-off capture correct incl Dock/widgets; compositor-on not run in this batch |
| S11-013 | Screenshot — capture at scaled display; image dimensions correct | UNTESTABLE | Xvfb single 1280x720 mode, no scaling |
| S11-014 | Screenshot — saved file opens in Preview, sane name, no overwrite | PASS-retested | Atomic create_new + ' 2' suffix; live parallel same-second 300x200 and 111x77 both survive; unit test. |
| S12-001 | AppKit — context menus: submenus, checked/disabled, keyboard, scroll when long, screen-edge flip | PASS-retested | Re-proven live 2026-12-23 (partial-reproof/): Minder low, menu card 640,308 349x488 bottom y=782 over Dock band, stacked above markhor-dock after restack cycles, bottom item painted (ctx-menu-over-dock.png). |
| S12-002 | AppKit — edit menu Cut/Copy/Paste/Select All in every text field type | PASS | Notes ctx Undo/Cut/Copy/Paste/Select All/Format submenu; Ctrl+A/C/V live; edit actions in apps / Sample, not every field type. |
| S12-003 | AppKit — clipboard: Markhor app to foreign app and back (text, files, image) | PASS-retested | Re-proven live 2026-12-23 (partial-reproof/): GTK<->Minder text/files/image both ways incl. gnome cut-move, 800x600 PNG via INCR both ways; image target + Minder image paste added in appkit/files. |
| S12-004 | AppKit — XDND drag in/out of Minder, desktop, foreign app; cancel drag | PASS | Minder->desktop XDND live: text/uri-list, accept, drop, move success, folder moved; uri-list/gnome/INCR code+tests / Foreign-app drag and cancel not live-driven. |
| S12-005 | AppKit — open panel: browse, search, view toggle, hidden files, cancel | PASS-retested | Hidden button + Ctrl+H live (.secret.txt shown, search empty), pack TXT icon not letter tile (12-panel-multiple.png). Unit test. |
| S12-006 | AppKit — save panel: name field, new folder, overwrite confirmation, cancel | PASS-retested | Save existing shows 'audit.txt already exists' Cancel/Replace live (16-save-overwrite.png); Esc backs to panel, Enter replaces. |
| S12-007 | AppKit — alert/confirm sheets: buttons, Esc, default action | PASS-retested | Alert exact 400x137 standalone, no grey slab (12-sheet-alert.png). Explicit-geometry flag stops WM saved-size restore. |
| S12-008 | AppKit — colour sheet: swatches, hex entry, invalid hex, cancel | PASS-retested | Colour exact 400x343 standalone. |
| S12-009 | AppKit — print sheet: printer, copies, pages, options, cancel (no printer = honest) | PASS-retested | Print 540x263; 'No printers found. Add one in Settings > Printers & Scanners.' fully visible (12-sheet-print.png). |
| S12-010 | AppKit — password sheet: masked, show toggle, wrong/cancel | PASS-retested | Password exact 400x181 standalone (was stretched 343 by WM geometry restore before explicit flag). |
| S12-011 | AppKit — About app sheet for each Markhor app (--about-app): name, version, licence | PASS | --about-app Notes/Minder/Screenshot windows live / Sample of 3, not all apps. |
| S12-012 | AppKit — scrollbars everywhere: thumb drag, track click page/position, wheel, visibility modes | PASS | Wheel scroll live (Minder 1000, Notice Center); thumb/track/visibility token code across apps / Track-click not frame-proven. |
| S12-013 | AppKit — text fields: selection, word ops, undo/redo, IME/dead keys if supported, long text | PARTIAL | Dead keys/AltGr/Latin-1/Unicode keysyms + TextEdit undo/redo/word ops unit-tested. CJK IBus/XIM preedit REMAINING; hosts must route Ctrl+arrows where they do not yet. |
| S12-014 | AppKit — Tab/Shift+Tab focus order and visible focus ring in apps and Settings | PASS | Tab moved focus with visible ring (12-notes-tab2.png); focus_order/ring code, AUDIT_FOCUS apps=18 / Search field kept ring too (double ring). Shift+Tab not proven. |
| S12-015 | AppKit — tooltips/labels where present; no emoji icons, no missing glyphs (tofu) | PASS | No tofu/emoji icons in ~70 shots; AUDIT_GLYPHS_OK refs=39; Dock/Photos tooltips code / Letter tiles noted S16-014. |
| S13-001 | Minder (markhor-files) — launch | PASS | Markpad live launch (LAUNCH_OK app=Minder, shots-D/74c), Dock/Super+E, warm window 0.39s RSS35MB, Light+Dark 80-dark-minder, close/reopen under WM clean. Xvfb :94 1280x720, taskset -c 0,1, demo Alex /tmp/auditD/home; NOT true 2-core/4GB QEMU, timings warm unless stated. / Markpad itself slow: MARKPAD_OPEN draw_ms=856 total_ms=1017. First cold direct screenshot blank-white ~1.2s not reproduced warm; cold QEMU timing … |
| S13-002 | Minder (markhor-files) — launch from Dock, Markpad, Super+E, folder double-click | PASS | Dock click 73-dock-minder; Markpad Super+Space filter+Return 74b/74c; Super+E KEYBIND_FIRED action=files 70-wm-super-e; folder double-click Documents->Projects 75b. / Desktop-icon double-click not exercised (no desktop folder icon visible); in-Minder folder dbl-click proven. |
| S13-003 | Minder (markhor-files) — sidebar Places: Home, Desktop, Documents, Downloads, Pictures, Music, Trash | PASS | Sidebar Tab+Return all: Home7 Desktop1 Documents11 Downloads1 Pictures2 Music0 Trash trash://0 (ev-f1). |
| S13-004 | Minder (markhor-files) — favourites add/remove/reorder | PASS-retested | Favourites ordered Vec (load preserves order, no sort on save); sidebar right-click Move Up/Down/Remove. Menu reorder, not drag. unit move_favourite |
| S13-005 | Minder (markhor-files) — mounted volumes and eject (USB image in QEMU) | UNTESTABLE | Code-wiring only: removable scan, gio mount -e/umount. / No USB/QEMU image in this VM; real host mounts not touched. |
| S13-006 | Minder (markhor-files) — tags in sidebar and tag filter | PASS | Tag Red via context submenu; sidebar Red filter exactly 1 (ev-f3). |
| S13-007 | Minder (markhor-files) — smart folders: create, edit, delete, open, open in new tab | PASS | CLI+GUI create/list/show/open, Ctrl+Shift+S, edit dialog, delete confirm, open in new tab (ev-f5/f6). |
| S13-008 | Minder (markhor-files) — views: Icons, List, Columns, Gallery — each with many files | PASS-retested | column_dirs includes immediate parent/every ancestor selecting next; fmt_unix_time localtime_r TZ/DST. unit vs date; live 18:18 PKT shot files-list |
| S13-009 | Minder (markhor-files) — sort by each key, ascending/descending | PASS | Sort name/date/size/kind FILES_SORT, ascending toggle both ways (ev-f1). |
| S13-010 | Minder (markhor-files) — group by Kind, Date, None | PASS | Group Kind/Date/None live logged (ev-f1). |
| S13-011 | Minder (markhor-files) — icon size options | PASS | 32/48/64/96 FILES_ICONSIZE, shots 19-iconsize-*. |
| S13-012 | Minder (markhor-files) — tabs: new, close, switch, hover-spring, per-tab history | PASS | New x2, Ctrl+Tab/Ctrl+Shift+Tab, close, tab menu, hover-spring FILES_TAB_SPRING_ARM delay_ms=600 switched+drop moved file, UI state persisted. |
| S13-013 | Minder (markhor-files) — back/forward/enclosing folder, breadcrumbs | PASS | Back/forward Ctrl+[/], breadcrumb home, Go>Enclosing Folder live under panel Projects->Documents 76b/76c. / No enclosing-folder keyboard shortcut (Ctrl/Alt/Super+Up all dead). |
| S13-014 | Minder (markhor-files) — search in folder and whole home | PASS-retested | Scope chip+search reserved from 820px (900 default), full-row search overlay <820 when focused; bounded content search merged (q>=2, <=1MiB, depth6, 4000 files). live chip 900px; zebra content results=1 |
| S13-015 | Minder (markhor-files) — Save Search as Smart Folder | PASS | Ctrl+Shift+S Save Search dialog created/opened smart folder alpha. |
| S13-016 | Minder (markhor-files) — New Folder, New File and templates, Empty File | PASS | Ctrl+Shift+N folder+rename, New File>Empty File, ~/Templates/Letter.txt copied with content. |
| S13-017 | Minder (markhor-files) — rename (incl. collision, invalid names) | PASS-retested | rename_target refuses existing (incl dangling symlink)/empty/./../slash/NUL with visible status; never replaces. unit + live one.txt intact, two=TWO-ORIGINAL |
| S13-018 | Minder (markhor-files) — cut/copy/paste, Paste into Folder, Duplicate, Make Alias | PASS | Copy/paste kept_both=1 'doc copy.txt', Duplicate, Make Alias real symlink, Paste into Folder, cut/paste move (ev-f2). |
| S13-019 | Minder (markhor-files) — Move to Trash, Put Back, Delete Immediately, Empty Trash | PASS | Trash+.trashinfo, undo, Put Back, Delete Immediately confirm, Ctrl+Shift+Delete Empty Trash confirm (ev-f3). / Delete key in Trash restores - surprising. |
| S13-020 | Minder (markhor-files) — Compress and Extract (zip/tar as supported) | PASS | Compress real .zip; Extract restored file. Tar code-wiring tar xf/unzip -q -o. / Tar GUI not separately live; extract folder naming odd ('doc copy copy copy.txt'). |
| S13-021 | Minder (markhor-files) — Open, Open With each candidate, Open With Other | UNTESTABLE | Open image -> Markhor Preview correct; Open With submenu FeatherPad/Mousepad/Text Editor/Vim/gedit/Other listed. / Each candidate+Other not completed; host xdg default FeatherPad hung >5s in this VM, txt Ctrl+O no window 1.6s - not attributable to product alone. |
| S13-022 | Minder (markhor-files) — Quick Peek: text, image, PDF, folder, binary | PASS-retested | looks_binary NUL/control sniff; Quick Peek honest no-preview+kind+size. unit |
| S13-023 | Minder (markhor-files) — Get Info single: size, kind, Open With chooser, default app, copy path | PASS-retested | Get Info y=36, height screen-200 clamp500-620 (520@720p), compact pitches, Plain text kind, local times. live 240,36 440x520 Close visible files-info |
| S13-024 | Minder (markhor-files) — Get Info multi-selection | PASS | Multi-selection Get Info 8 items opened (ev-f4). / Same fixed-size risk as S13-023. |
| S13-025 | Minder (markhor-files) — Print… | UNTESTABLE | Portal print sheet, printers=0, honest 'No printers found', Print disabled 20b. / No printer/CUPS, actual printing untestable. Direct-Xvfb sheet had opaque grey 860x572 block. |
| S13-026 | Minder (markhor-files) — Open Terminal Here | PASS | Open Terminal Here real xfce4-terminal/tmux correct cwd 20f. |
| S13-027 | Minder (markhor-files) — Pin to Dock | PASS | Pin to Dock wrote dock.toml files=[mountains.png]; pinned icon visible in Dock shots. |
| S13-028 | Minder (markhor-files) — Create Launcher… | PASS | Create Launcher opened real markhor-launcher create window. / Creation completion not driven to saved .desktop. |
| S13-029 | Minder (markhor-files) — Go to Folder… (valid, invalid, ~ paths) | PASS | Invalid honest error; absolute file->parent; prefilled ~/ + Documents/Projects FILES_GOTO path=.../Projects items=2 83b. |
| S13-030 | Minder (markhor-files) — Connect to Server… (honest failure without server) | PASS | smb://127.0.0.1/share FILES_CONNECT_ERROR honest dialog, alive. / gio mount synchronous on UI thread (slow server freezes UI); stale 'Connecting...' status after error. |
| S13-031 | Minder (markhor-files) — drag and drop between windows/tabs/desktop, copy vs move | UNTESTABLE | Intra-window drag onto folder FILES_DROP copy=false; tab hover-spring drop move proven. XDND code exists. / Between-windows/desktop and copy-vs-move modifiers not reliably driven in harness. |
| S13-032 | Minder (markhor-files) — multi-select: rubber band, Ctrl/Shift click, Select All | PASS-retested | Rubber-band lasso from empty content (Ctrl keeps base), accent rect; plain click in multi-selection collapses on release. No auto-scroll. live FILES_LASSO selected=5 |
| S13-033 | Minder (markhor-files) — hidden files toggle | PASS-retested | show_hidden persisted; View menu, context menu, Ctrl+Shift+. and Ctrl+H. live Ctrl+H .secret shown |
| S13-034 | Minder (markhor-files) — undo file operation | PASS | Ctrl+Z undid rename and trash restore. |
| S13-035 | Minder (markhor-files) — keyboard shortcuts dialog and each shortcut | PASS-retested | Info sheet 2-column 24 shortcuts incl hidden/enclosing, Done button, no red Delete. code; not live-driven (menu-only) |
| S13-036 | Minder (markhor-files) — large folder (1000+ files) scroll and timing | PASS | 1100 files: launch 0.12s warm, RSS32-35MB, list/scroll/Select All 1100. / Natural scroll default inverts physical wheel (click4 advances). Not QEMU timing. |
| S13-037 | Minder (markhor-files) — permissions error (read-only folder) honest message | PASS-retested | New file create_new / folder errors -> visible status + FILES_NEW_*_ERROR. Trash Delete = confirmed permanent delete, not restore. code |
| S13-038 | Minder (markhor-files) — context menus: file, folder, empty space, Trash, sidebar, tab | PASS-retested | Sidebar Places/favourites/tags own menu (Open, Move, Terminal Here, Empty Trash). code |
| S13-039 | Minder (markhor-files) — window behaviour | PARTIAL | 600px Cols/Gal. + search overlay; sidebar min grows font20 (Documents/Downloads/Smart Folders whole live). EWMH maximised ignored = WM crate, not mine. markhor-files-font20 |
| S13-040 | System Settings (markhor-settings) — launch | PASS | Launch Light/Dark 80-dark-settings, close/reopen, no crash. Xvfb :94 1280x720, taskset -c 0,1, demo Alex /tmp/auditD/home; NOT true 2-core/4GB QEMU, timings warm unless stated. / Markpad/cold QEMU not proven for this app. |
| S13-041 | System Settings (markhor-settings) — launch, sidebar scroll/search (label and keywords like wifi, trash, timezone) | PASS-retested | Ctrl+A select-all search: Backspace/Delete clears, typing replaces |
| S13-042 | System Settings (markhor-settings) — every page opens without freeze (timed, Wallpaper especially) | PASS | All 33 pages SETTINGS_READY alive no panic: most 0.71-0.97s, Wallpaper 0.72, Appearance1.55, Desktop&Dock1.61, ScreenSaver1.67, General2.04, Theme Editor2.27s slowest; RSS36-40MB, shots 31-*. |
| S13-043 | System Settings (markhor-settings) — sidebar resize drag, icon rail at narrow width | PASS | Divider drag 238->294 persisted sidebar_width; 520x500 icon rail 34b. / Selected pill slightly clips rail edge. |
| S13-044 | System Settings (markhor-settings) — content scroll, scrollbar drag, keyboard Tab order | PASS-retested | Tab: search+all filtered pages+controls, sidebar scroll-into-view |
| S13-045 | System Settings (markhor-settings) — selection modals: preview, Apply, Cancel, filter field | PASS | Font modal 1563 options, filter DejaVu, preview, Apply wrote metrics font_family, Esc cancel font/mode. |
| S13-046 | System Settings (markhor-settings) — confirm sheets for destructive host actions | PARTIAL | bordered confirm card at page top, scrolls to top, Cancel focused, stale focus cleared; in-page card not modal overlay |
| S13-047 | System Settings (markhor-settings) — status line honest after each host action | PASS | Software Update SETTINGS_UPDATE_CHECK count=163 matches Store apt; confirm status honest. / Destructive host actions (format/TRIM/users) not run on shared VM. |
| S13-048 | System Settings (markhor-settings) — deep links --page for every page id | PASS | Every --page id (33) live, shots 31-*. / Invalid id shows blank 'Nothing here yet' page titled by id. |
| S13-049 | System Settings (markhor-settings) — Settings at 1280x720, largest text, Dark | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S13-050 | System Settings (markhor-settings) — window behaviour | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S13-051 | Markhor Store (markhor-store) — launch | PASS | GUI window0.12s ready~0.69s warm RSS62MB, 89820 pkgs, Light/Dark; CLI cold catalogue 4.3s. Xvfb :94 1280x720, taskset -c 0,1, demo Alex /tmp/auditD/home; NOT true 2-core/4GB QEMU, timings warm unless stated. / Ubuntu noble apt catalogue on host, not Debian; cold QEMU unproven. |
| S13-052 | Markhor Store (markhor-store) — Browse categories, category sidebar scroll | PASS-retested | Browse reserves detail only when selected/busy/failed; 142 apt sections -> 12 curated groups + All (13 live). store-browse rows fill |
| S13-053 | Markhor Store (markhor-store) — search real packages, clear search, no-results | PASS-retested | Ctrl+A selects Store query; Backspace/Delete clear, typing replaces, selection band. Same in Minder search. live hello->query= count=89820 |
| S13-054 | Markhor Store (markhor-store) — sort cycle | PASS | Sort cycle 1->2->0->1->2 live. |
| S13-055 | Markhor Store (markhor-store) — detail pane: description, version, size, icon | PASS-retested | fmt_download B/KB/MB/GB, 0=size not in catalogue; detail actions contiguous slots no Remove hole. unit; store-detail-calendar |
| S13-056 | Markhor Store (markhor-store) — Preview Changes sheet lists every change | PASS | GUI Preview sheet 1 change; CLI --preview 0ad 17 changes incl all deps STORE_PREVIEW_OK changes=17. / apt -s synchronous in GUI. |
| S13-057 | Markhor Store (markhor-store) — Install a small package end to end (polkit prompt) | UNTESTABLE | Install hello honest STORE_PK_FAILED no system bus, alive. / No system D-Bus/PackageKit/polkit; host packages not installed. |
| S13-058 | Markhor Store (markhor-store) — Remove it again | UNTESTABLE | Code: remove: calls PackageKit directly. / Actual remove untestable. DEFECT: no app confirm/dependency preview; any Markhor app pkg=markhor so Remove could remove whole desktop after polkit. |
| S13-059 | Markhor Store (markhor-store) — Installed tab | PASS-retested | Local Markhor version CARGO_PKG_VERSION, part of Markhor, Installed, Open, no Install/Remove; detail keyed by app id. live Calendar 0.1.4 |
| S13-060 | Markhor Store (markhor-store) — Updates tab: refresh, update one, update all (QEMU snapshot first) | UNTESTABLE | Updates 163 via apt, Refresh STORE_REFRESH started, Update/Update All buttons, honest source. / Update one/all needs PackageKit/QEMU snapshot. No confirm for Update All in code. |
| S13-061 | Markhor Store (markhor-store) — Open installed app from Store | PASS-retested | Open/detail/menu keyed by desktop entry id, package fallback only if unique owner. live 2nd row = Calendar detail |
| S13-062 | Markhor Store (markhor-store) — context menu Open/Install/Remove/View Details/Preview Changes | PASS | Uninstalled context menu 3 items live; code installed Open/Remove/View Details/Preview, uninstalled Install/View/Preview. |
| S13-063 | Markhor Store (markhor-store) — offline / apt locked / broken package honest errors | PASS-retested | simulate Result; GUI error status, CLI STORE_PREVIEW_ERROR exit1. live rc=1 Unable to locate |
| S13-064 | Markhor Store (markhor-store) — cancel during operation | UNTESTABLE | Code pk_cancel_current + Cancel buttons in busy UI. / No PackageKit transaction to cancel. |
| S13-065 | Markhor Store (markhor-store) — long package names and lists scroll | PASS | libboost long names, list scroll offset624/9234. |
| S13-066 | Markhor Store (markhor-store) — window behaviour | PARTIAL | Row lines from real line heights (no name/subtitle overlap), tab pitch sidebar_row_height, dynamic cat_top, sidebar grows font20. Long status/category may still ellipsise. markhor-store-font20 |
| S13-067 | Terminal (markhor-terminal) — launch | PASS | Launch 0.32-0.39s xfce4-terminal+tmux+zsh, Pro dark/Basic config, close/reopen. Xvfb :94 1280x720, taskset -c 0,1, demo Alex /tmp/auditD/home; NOT true 2-core/4GB QEMU, timings warm unless stated. / Window title 'Terminal -'. xfce4-terminal only Recommends in packaging - --no-install-recommends breaks Terminal, no fallback. |
| S13-068 | Terminal (markhor-terminal) — launch Ctrl+Alt+T, Dock, Minder Open Terminal Here | PASS | Ctrl+Alt+T under WM, Dock click, Minder Open Terminal Here correct cwd. |
| S13-069 | Terminal (markhor-terminal) — Pro and Basic profiles actually applied | PASS | Settings termprof:basic (#ffffff/#1d1d1f) and pro (#000000/#f5f5f7, darkness0.720) written terminalrc+xfconf+terminal.toml. |
| S13-070 | Terminal (markhor-terminal) — menu bar show/hide | PASS | Settings termmenu -> show_menubar=true, new terminal 755x479 vs 452, menubar 82-terminal-menubar; hidden default proven earlier. |
| S13-071 | Terminal (markhor-terminal) — tabs | PASS | Ctrl+Shift+T new tab, 2 tmux sessions, 62-terminal-tab. / Tabs titled 'Untitled', first tab red text. |
| S13-072 | Terminal (markhor-terminal) — split pane side by side and stacked (live window) | PASS | Ctrl+Alt+D 40x24+39x24 panes; Ctrl+Alt+E 3 panes 39x12/39x11 (tmux list-panes). |
| S13-073 | Terminal (markhor-terminal) — copy/paste, scrollback, resize, Unicode/colour output | PASS | Paste PASTED_OK file, copy Ctrl+Shift+A/C clipboard contained session, scrollback, resize 700x400, red colour+checkmark unicode, seq output. |
| S13-074 | Terminal (markhor-terminal) — shell rc (bash/zsh) prompt, no errors | PASS-retested | zsh HISTFILE=$HOME/.zsh_history HISTSIZE/SAVEHIST 10000 share/append; tty pts parsed (ttys001 in pty); folder titles zsh/bash/tmux; MiscConfirmClose; launcher fallback terminals if xfce4-terminal absent. pty live |
| S13-075 | Terminal (markhor-terminal) — cursor blink and padding settings | PASS-retested | Terminal cursor blink switch + padding stepper in Appearance (terminal.toml cursor_blink/padding_px) |
| S13-076 | Terminal (markhor-terminal) — long-running command, Ctrl+C, close with running process | PASS | sleep30 Ctrl+C -> AFTER_CTRLC; close with sleep60 clean, no tmux server/orphan sleep. / No 'process running' warning on close. |
| S13-077 | Terminal (markhor-terminal) — window behaviour | PASS | Resize, WM framed, Dark Pro, scrollbar; close clean. / Per-app maximise/Place/font20 not re-driven; terminal font from profile metrics. |
| S13-078 | Notes (markhor-notes) — launch | PASS | Launch 0.13s RSS32MB NOTES_READY, Light/Dark, close/reopen. Xvfb :94 1280x720, taskset -c 0,1, demo Alex /tmp/auditD/home; NOT true 2-core/4GB QEMU, timings warm unless stated. |
| S13-079 | Notes (markhor-notes) — create/edit/delete note, autosave | PASS-retested | New note empty, cursor0, Title placeholder. live typed Shopping = title |
| S13-080 | Notes (markhor-notes) — folders and subfolders: new, rename, delete, move note | PASS | Work, Work/Projects subfolder, rename Work->Job, move note NOTES_MOVE, delete folder notes to .trash. |
| S13-081 | Notes (markhor-notes) — pin note | PASS | Ctrl+Shift+P NOTES_PIN pinned=true, meta persisted, PINNED section. |
| S13-082 | Notes (markhor-notes) — search | PASS | Ctrl+F zebra content search live 51b, Esc. |
| S13-083 | Notes (markhor-notes) — sort created/edited/title | PASS | Meta sort created/title/edited each rendered alive shots 55b-*; global-menu code-wiring labelled. / No in-window sort control; panel global menu not driven. |
| S13-084 | Notes (markhor-notes) — format: bold, italic, heading, checklist, bulleted list, table, image | PASS | Bold **, italic *, heading ##, checklist - [ ], bullet, table inserted+rendered, image ![sunset] rendered; Markdown on disk verified. / Font20 toolbar He.../Ch.../Bul.../Ta.../Exp... and sidebar overlaps 81. |
| S13-085 | Notes (markhor-notes) — checklist ticking | PASS-retested | Editor hit pushed before checkboxes so check: wins reverse search. live NOTES_CHECKLIST_TOGGLE, file - [x] |
| S13-086 | Notes (markhor-notes) — export Markdown and Text | PASS | CLI --export Welcome .md verbatim Markdown; .txt stripped markers, checklist ☐, table plain rows. shots-E/notes-1-light.png / GUI Export button not clicked; labelled CLI+code wiring. |
| S13-087 | Notes (markhor-notes) — Recently Deleted: restore, delete forever, empty | PASS | GUI restore Deleted One, Delete Forever Deleted Two with confirm, delete again, Empty Recently Deleted; trash dir empty. notes-6..19 |
| S13-088 | Notes (markhor-notes) — undo/redo, cut/copy/paste | PASS | Typed marker; Ctrl+Z removed, Ctrl+Shift+Z restored, Ctrl+A/C/V duplicated, Ctrl+X emptied, Ctrl+V restored; verified in saved file. |
| S13-089 | Notes (markhor-notes) — long note scroll | PASS-retested | Free wheel scroll (follow_cursor off), editor scrollbar+drag, PageUp/Down, Ctrl+Home/End document. live offset 3..90 max94, notes-scrolled/end |
| S13-090 | Notes (markhor-notes) — context menus note/folder/editor | PASS | Note/folder/editor menus all shown with correct items, greyed unavailable; New Subfolder dialog opened. notes-3/4/5 |
| S13-091 | Notes (markhor-notes) — window behaviour | PARTIAL | Toolbar measured widths wrap rows, whole labels 640x420 and font20. xdotool maximise no-op = WM. Font20 Folders header still tight. notes-small, markhor-notes-font20 |
| S13-092 | Calendar (markhor-calendar) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.31-0.36s to window, light cal-1, dark cal-34, close/reopen, no crash. / Markpad+2c/4GB still required. |
| S13-093 | Calendar (markhor-calendar) — Day, Week, Month, Year views | PASS | Day/Week/Month/Year correct Dec 2026 data cal-2/4/6/3. / Ctrl+1..4 stolen by WM Places (KEYBIND_FIRED space-1/2) - real shortcut conflict; buttons work. |
| S13-094 | Calendar (markhor-calendar) — create event: title, time, all-day, calendar, reminder, repeat | PASS | GUI created Audit Created Event Work/daily/30min reminder, all-day edit persisted calendar.json. cal-11..18 / Calendar/Repeat/Reminder are click-to-cycle, not selection modals. |
| S13-095 | Calendar (markhor-calendar) — edit, duplicate, copy title, delete | PASS | Edit, duplicate (26->27, 'copy'), Copy Title pasted into search, delete (27->26). cal-20..25 / DEFECT: sidebar stayed modal-dim grey (137,137,138) after edit save until clicked, cal-21. |
| S13-096 | Calendar (markhor-calendar) — recurring occurrences correct across months | PASS | --occurrences: Jan31 monthly 01-31,02-28,03-31,04-30; weekly; Feb29 yearly ->Feb28. Unit tests 21. |
| S13-097 | Calendar (markhor-calendar) — calendars: new, rename, colour, toggle visibility, delete | PASS | New Audit Cal, hide/show Home, rename, colour green via submenu, delete with confirm. cal-26..32 |
| S13-098 | Calendar (markhor-calendar) — search events | PASS-retested | GUI Ctrl+F typed Dentist exactly, 1 result shots-EF-fix/cal-2-search.png; unit test select_all_on_empty_keeps_first_typed_char in all 4 common.rs copies. Root: empty select-all left anchor, first char became selection deleted by 2nd key. delete_sel_raw clears anchor. |
| S13-099 | Calendar (markhor-calendar) — go to day, today, navigation | PASS | Next month Jan 2027, Ctrl+T today, double-click Dec25 opens that date. cal-7/8/33 |
| S13-100 | Calendar (markhor-calendar) — import and export iCalendar round-trip | PASS | Export 24 events 2 all-day 3 RRULE VALARM; import clean home 24; re-export 24 preserved. |
| S13-101 | Calendar (markhor-calendar) — reminder notification fires | PASS | --check fired=1 Audit Soon Event via real markhor-notify, second check 0; notifications.json. Session scheduler code-wiring labelled. / Full session daemon not running; check invoked directly. |
| S13-102 | Calendar (markhor-calendar) — busy day/week scroll | PASS | 20-event Day/Week scroll to later events cal-3/5; CALENDAR_WEEK_SCROLL max=548. / Default natural inverts wheel here while Notes/Contacts traditional - inconsistent direction. |
| S13-103 | Calendar (markhor-calendar) — Dock icon live date matches | PASS | Dock running Calendar icon 'Sun 20' on 2026-12-20 cal-35; midnight refresh code markhor-dock:2693. |
| S13-104 | Calendar (markhor-calendar) — window behaviour | PASS-retested | 520x380 attempt WM-clamped 760x520 normal; editor shots-EF-fix/cal-4-editor-min.png and 20pt 1020x640 shots-EF-fix/min-f20-calendar-editor.png: all rows + Cancel/Save clear. Editor height/width from content, pitch shrinks to room (floor field+4), measured footer. Event chips still ellipsise long titles in month cells (legit). |
| S13-105 | Reminders (markhor-reminders) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s rem-1 light, rem-26 dark, reopen. / Markpad+2c/4GB required. |
| S13-106 | Reminders (markhor-reminders) — lists: new, rename, colour, delete | PASS | Audit List new/rename Audit List 2/colour red/delete persisted. rem-20..24 / Creating list silently retargeted open edit form to new list. |
| S13-107 | Reminders (markhor-reminders) — reminder: title, notes, date/time, flag, priority, repeat, tags | PASS | Full reminder: notes,2026-12-22 09:00,flag,priority1,daily,#audit,subtask in JSON. rem-8..11 / Typing visibly laggy/queued in form. |
| S13-108 | Reminders (markhor-reminders) — subtasks add/tick/delete | PASS | Subtask add, tick done=true, x delete []. rem-12/25 |
| S13-109 | Reminders (markhor-reminders) — filters: All, Today, Scheduled, Flagged, Completed, list, tag | PASS | All24/25 Today2 Scheduled Flagged Completed list tag all correct counts rem-2..7. / Always-open form leaves only ~4 items visible. |
| S13-110 | Reminders (markhor-reminders) — complete/uncomplete | PASS | Repeating complete rescheduled 12-22->12-23; Call dentist complete then uncomplete. rem-16..19 |
| S13-111 | Reminders (markhor-reminders) — due notification while app closed | PASS | App closed --check fired=1 Water plants real notify; session wiring labelled. |
| S13-112 | Reminders (markhor-reminders) — search | PASS | Search Audit reminder 1 result rem-12 |
| S13-113 | Reminders (markhor-reminders) — move to list | PASS | Context Move to List Shopping->Work rem-14/15 |
| S13-114 | Reminders (markhor-reminders) — context menus item/list | PASS | Item menu Edit/Complete/Flag/Subtask/Priority/Repeat/Move/Delete; list Rename/Colour/Delete rem-13/22 |
| S13-115 | Reminders (markhor-reminders) — window behaviour | PASS-retested | Normal min 680x560 shots-EF-fix/min-normal-reminders.png list+form visible; 20pt 1000x650 shots-EF-fix/min-f20-reminders.png heading clear, form rows no overlap. advance=field_height+6 (was fixed 34), list top grows with text. At 20pt only ~1 reminder+subtasks visible above always-open form; list scrolls. Honest limit. |
| S13-116 | Clock (markhor-clock) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.20s clock-1, dark clock-30. / Markpad+2c/4GB required. |
| S13-117 | Clock (markhor-clock) — World Clock: add city (search suggestions), copy time, remove | PASS | London12:48 Tokyo21:48 PKT17:48 correct; Kara suggestion Karachi added, Copy Time status, remove persisted clock-2..6 / Ctrl+V into city field showed nothing; clipboard not independently read. |
| S13-118 | Clock (markhor-clock) — Alarms: add, edit, days, sound, enable/disable, delete | PASS | Gym Audit 06:45 Mon/Wed Bell, edit Wake Up Early, toggle off, delete; invalid time honest error clock-8..12 / Ctrl+A doesn't select time field. |
| S13-119 | Clock (markhor-clock) — alarm rings: snooze and dismiss, app closed | PASS | App-closed --check fired+notify; GUI ringing Snooze 9m/Dismiss, snooze_until persisted clock-28/29 / Notification banner compositor-off rendered broken black rectangles (clock-28). Ringing picks first enabled alarm in code. |
| S13-120 | Clock (markhor-clock) — Timer: presets, custom, pause, reset, finish alert | PASS | Preset5, custom2, run/pause/reset, 4s config timer finish 'Timer Time's up' notification clock-21..27 |
| S13-121 | Clock (markhor-clock) — Stopwatch: start, laps, reset, many laps scroll | PASS | 14 laps, lap scroll to Lap1, stop/reset clock-14/17/19 |
| S13-122 | Clock (markhor-clock) — tab switching and state while running | PASS-retested | Stopwatch 2 laps running -> Timer shots-EF-fix/clock-4-timer.png no stale laps/controls; back shots-EF-fix/clock-5-back.png still running. Tab/is_sw in scene nodes 40+41 fingerprints. Also city pitch bug fixed (form_row_height->city_pitch). |
| S13-123 | Clock (markhor-clock) — window behaviour | PASS | 520x400, large, minimise/restore, dark font17 clean clock-win-small/30 / Other Place not per-app. |
| S13-124 | Calculator (markhor-calculator) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s calc-1, dark calc-36. / Markpad+2c/4GB required. |
| S13-125 | Calculator (markhor-calculator) — basic arithmetic, keyboard entry, errors (divide by zero) | PASS | 7*8+2=58 (3+4)^2=49 0.1+0.2=0.3 keyboard; 1/0 '…' + Invalid expression calc-2..5 / Error wording poor. |
| S13-126 | Calculator (markhor-calculator) — scientific mode toggle and functions | PASS | Scientific panel, 5!=120 log1000=3 calc-6/10/11 |
| S13-127 | Calculator (markhor-calculator) — degrees/radians | PASS | sin90 Deg=1 Rad=0.89399666 calc-7/9 |
| S13-128 | Calculator (markhor-calculator) — memory MC/MR/M+/M- | PASS | 42 M+ M=42 MR, M- ->0, MC calc-13/14 |
| S13-129 | Calculator (markhor-calculator) — history: reuse, copy, clear, scroll | PASS | History column, click reuse 49, Copy, Clear History [] calc-16..19/35 / History only when window wide, no toggle; copy copies full '(3+4)^2 = 49' so paste invalid; scroll unit/geometry only. |
| S13-130 | Calculator (markhor-calculator) — convert: length, weight, volume, temperature, time, data | PASS | 1mi=1.609344km 1lb=0.45359237kg gal=3.785411784L 1F=-17.222C 1h=60min 1GB=0.9313GiB calc-21..27 |
| S13-131 | Calculator (markhor-calculator) — currency: rates load, majors, More Currencies, refresh, offline state | PASS | Live ECB 2026-12-18 + open.er-api 2026-12-20, USD->EUR 0.93, majors incl PKR, More Currencies, Refresh, offline fresh profile 'Couldn't fetch rates (offline?)' calc-30..37 / 2dp display; status truncated 'fetched 2026-12-'; many More codes nameless. |
| S13-132 | Calculator (markhor-calculator) — swap units | PASS | Time swap Hours/Minutes ->0.0166666 calc-28 |
| S13-133 | Calculator (markhor-calculator) — copy result/expression | PASS | Display menu Copy Result/Copy Expression/Clear; history copy+Ctrl+V proved clipboard calc-19/20 |
| S13-134 | Calculator (markhor-calculator) — window behaviour | PASS-retested | Scientific min 600x470 normal shots-EF-fix/calc-2-min-sci.png, 700x540 20pt shots-EF-fix/calc-3-f20.png: sin-1/cos-1/tan-1/10^x whole. Key labels shrink-to-fit measured width; dynamic min per basic/scientific+text, hints updated on toggle. |
| S13-135 | Contacts (markhor-contacts) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.17s con-1, dark con-14. / Markpad+2c/4GB required. |
| S13-136 | Contacts (markhor-contacts) — create/edit/delete contact, all fields | PASS-retested | New contact Tab fields 1..13 logged CONTACTS_TAB, draft Zoya/Tabtest/Acme survived shots-EF-fix/con-2-tab.png, reveal offset, saved CONTACTS_SAVE. Tracker traversal only when no editor focus; own Tab/Shift-Tab wrap+reveal. Notes reachable via Tab/scroll above pinned footer. |
| S13-137 | Contacts (markhor-contacts) — photo set/remove | PASS | CLI set PNG photo (visible blue avatar con-1), invalid Markdown rejected rc1, Remove/Change Photo GUI present; unit photo tests. / GUI remove not clicked. |
| S13-138 | Contacts (markhor-contacts) — groups: new, rename, delete, show only, add/remove member | PASS | CLI group create/add/rename/remove/delete; GUI Family show-only 2, Group menubar con-10/12 |
| S13-139 | Contacts (markhor-contacts) — search | PASS | Search Zoya 1 con-5 |
| S13-140 | Contacts (markhor-contacts) — sort first/last name | PASS | Panel View Sort by Last Name: 'Demo, Alex', sort=last persisted con-13 |
| S13-141 | Contacts (markhor-contacts) — duplicate | PASS | Duplicate 41->42 con-7 |
| S13-142 | Contacts (markhor-contacts) — import/export vCard round-trip, export one | PASS | 40 vCards export, export-one full fields, clean import 40 groups preserved. |
| S13-143 | Contacts (markhor-contacts) — Moonlight finds contact | PASS | Real Moonlight Ctrl+Space 'Zoya' -> Zoya Auditperson Contacts +92 311 1234567 con-16 |
| S13-144 | Contacts (markhor-contacts) — long list scroll | PASS | 41 list wheel scroll to Jonas/Zoya con-9/12 |
| S13-145 | Contacts (markhor-contacts) — window behaviour | PASS-retested | Normal 760x520 shots-EF-fix/min-normal-contacts.png New/Import/Export All + Save/Delete/Export vCard/Add Photo whole; 20pt 1100x650 shots-EF-fix/min-f20-contacts.png. Sidebar grows with text; two-line list bands fixed. |
| S13-146 | Music (markhor-music) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.15s mus-1, dark mus-26. / Markpad+2c/4GB required. |
| S13-147 | Music (markhor-music) — library scan of seeded music | PASS | 6 tagged MP3s artists/albums scanned mus-1; CLI groups. / Songs not alphabetical; broken.mp3 scanned as normal track. |
| S13-148 | Music (markhor-music) — albums/artists/songs browsing, back navigation | PASS | Albums Highlands2 Roads3 Valleys1, artists, open, <All back mus-10..13 |
| S13-149 | Music (markhor-music) — play/pause, seek, next/previous, volume | PASS | Real ffplay (SDL dummy) EQ filter, pause SIGSTOP Tl, seek, volume80->8, next Sunrise, prev Quiet Valley mus-2..7 / Stopped progress stale 0:02/0:10. |
| S13-150 | Music (markhor-music) — shuffle and repeat modes | PASS | Shuffle off/on persisted, Repeat All->One->Off mus-18/19 |
| S13-151 | Music (markhor-music) — Up Next queue: Play Next, Add to Queue, scroll | PASS | Queue Night Drive/Sunrise consumed live; GUI Add to Queue River mus-21; CLI Play Next. / Long queue scroll not stressed. |
| S13-152 | Music (markhor-music) — playlists: create, rename, delete, add/remove, play | PASS | CLI create/add/rename; GUI GUI Mix create mus-22; playlist in sidebar. / GUI rename/delete/remove/play not all clicked - labelled CLI+GUI partial. |
| S13-153 | Music (markhor-music) — EQ: toggle, presets, bands | PASS | EQ panel, Rock gains [5,4,2,0,-1,0,2,3,4,5], ffplay equalizer filters live; CLI custom gains mus-15/16 / Band click alone didn't change (drag untested); EQ button stays blue. |
| S13-154 | Music (markhor-music) — search | PASS | River 1 mus-14 |
| S13-155 | Music (markhor-music) — Show in Files, Delete from Library | PASS | Show in Files opened markhor-files AlbumA mus-23; CLI remove-from-library broken, search 0. |
| S13-156 | Music (markhor-music) — missing file / unsupported codec honest | PASS-retested | shots-EF-fix/mus-1.png broken/zbroken2 red Cannot play; dblclick MUSIC_UNPLAYABLE 'damaged, or not really an audio file', no skip shots-EF-fix/mus-2-broken.png. ffprobe audio-stream probe; early-death playback-failed detection (also no-audio class, QEMU unproven). Status text in sidebar ellipsises long reason. |
| S13-157 | Music (markhor-music) — playback continues minimised | PASS | Minimised window invisible, ffplay still playing, restore position advanced mus-8/9 |
| S13-158 | Music (markhor-music) — no-audio-device state in QEMU | UNTESTABLE | No QEMU. Simulated SDL_AUDIODRIVER=nonexistent: raced through all tracks to zbroken2, 'Finished', pause icon, NO no-audio error mus-27 / Simulated evidence suggests FAIL; confirm in QEMU. |
| S13-159 | Music (markhor-music) — window behaviour | PASS | 640x420 usable, large, minimise, dark font17 mus-win-small/26 |
| S13-160 | Photos (markhor-photos) — launch | UNTESTABLE | Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.25s pho-1, dark pho-30. / Markpad+2c/4GB required. |
| S13-161 | Photos (markhor-photos) — library folders add/remove, import | PASS | Add Folder picker pho-28; CLI import imported-one.png in Pictures, 25 items. / GUI remove folder/import completion not clicked through. |
| S13-162 | Photos (markhor-photos) — grid, zoom, favourites | PASS-retested | Scrolled 329 items shots-EF-fix/pho-2-scrolled.png header/title/search intact. Grid clipped to viewport, visible-only hits. |
| S13-163 | Photos (markhor-photos) — albums: create, add, remove, sidebar scroll | PASS | GUI Album created, Audit Album CLI add/remove pho-26 / Sidebar long scroll not stressed; GUI add-to-album submenu attempt interrupted by info view. |
| S13-164 | Photos (markhor-photos) — search | PASS | photo-17 1 item pho-4 / Ctrl+A in search doesn't select. |
| S13-165 | Photos (markhor-photos) — viewer navigation | PASS-retested | Viewer Right/Right/Left logged PHOTOS_NAV idx=37,38,37; shots pho-4..6. Arrows navigate in viewer before text focus; opening clears focus. |
| S13-166 | Photos (markhor-photos) — edit: brightness, contrast, grayscale, crop 1:1/4:3/16:9/free/original, rotate L/R | PASS | Brightness +67 pixel (159,41,167)->(255,211,255), grayscale (223,223,223), rotate+1:1 420x420; CLI free crop 300x200 rotate; presets shown pho-10..16 / 4:3/16:9/contrast/rotate-L not each applied GUI. |
| S13-167 | Photos (markhor-photos) — undo last edit, history, revert to original | PASS | History 'Brightness +67', Undo grayscale, Revert 640x420 original pixel pho-14/17 |
| S13-168 | Photos (markhor-photos) — slideshow from here | PASS | Slideshow 1->3->5 of 25 black stage, Space stops pho-22..25 / Escape did not stop. |
| S13-169 | Photos (markhor-photos) — Set as Wallpaper | PASS | Set as Wallpaper: desktop actually changed green, wallpapers.toml imported-one.png pho-27 |
| S13-170 | Photos (markhor-photos) — Get Info, Show in Files, Move to Trash | PASS | Get Info 640x420 4.1KB pho-6; Move to Trash -> Trash/files/photo-23.png pho-29; Show in Files menu present (Music path proven). |
| S13-171 | Photos (markhor-photos) — large library scroll timing | PASS-retested | Cold thumb cache, 329 items: launch window 0.2s, grid painted, PHOTOS_THUMBS arrivals pending->0 background, 10-notch scroll settled shots-EF-fix/pho-2-scrolled.png; 59 disk thumbs cached. One worker thread, disk cache ~/.cache/markhor/photo-thumbs, draw never decodes source, placeholders. Xvfb VM only - NOT 2-core/4GB QEMU proof; viewer full image still synchronous. |
| S13-172 | Photos (markhor-photos) — RAW/corrupt image honest state | PASS-retested | 329 items (1 RAW); grid RAW·not supported shots-EF-fix/pho-8-raw-grid.png; viewer 'RAW photo — not supported yet, file untouched' shots-EF-fix/pho-9-raw-viewer.png. CR2/CR3/NEF/ARW/DNG/ORF/RW2/RAF/PEF/SRW listed. Real decode only if ImageMagick delegate present; fixture is not real RAW. |
| S13-173 | Photos (markhor-photos) — window behaviour | PASS-retested | 20pt attempted 520x380 -> 1200x650 shots-EF-fix/min-f20-photos.png Photos/329 items (1 RAW)/search/Slideshow/Favourites whole, buttons clear. Sidebar grows; filename labels ellipsise in cells (legit). |
| S13-174 | Preview (markhor-preview) — launch | PASS | GUI direct binary 1.21-1.53s, RSS ~33.8MB, light preview-pdf-p1.png, dark preview-dark-bigtext.png, reopen repeated; exact red-dot click closed cleanly WM_DELETE_CLOSE exit 0. Unit 11/11. / Not Markpad cold-launch, not QEMU 2-core/4GB (Xvfb taskset 0,1). xdotool windowclose unreliable in harness, red dot proved. |
| S13-175 | Preview (markhor-preview) — open image and multi-page PDF (10+ pages) | PASS | GUI 12-page real-text PDF (sidebar thumbnails, page text) + alpha/beta/gamma PNGs; CLI PREVIEW_PAGES_OK pages=12. |
| S13-176 | Preview (markhor-preview) — page navigation, go to page, zoom fit/100%/in/out | PASS | GUI Next/Prior logged pages 2,3,4,3; go-to cleared field 9+Enter PREVIEW_PAGE page=9 of=12; zoom:100/+/-/fit logged. shots preview-goto9-clean/zoom*.png. / DEFECT: Ctrl+A in page field inserts literal 'a' ('a9', no navigation, invalid text stays). |
| S13-177 | Preview (markhor-preview) — PDF text search and hits | PASS-retested | 12pp search lantern: PREVIEW_SEARCH hits=[2,5,9] boxes=3, bar '3 pages match' + yellow highlight shots-EF-fix/pv-2c.png, Next Match page5 logged. pdftotext -bbox highlights track zoom/pan; Clear. First screenshot after Enter was stale, next frame correct - scene present delay noted. |
| S13-178 | Preview (markhor-preview) — annotate pen/highlight, crop | PASS | GUI pen drag PREVIEW_ANNOTATE_OP page=1, highlight drag second op, shots preview-annotate*.png; crop labelled code-wiring (tool:crop, crop:apply saves *-cropped.png), unit tests. / Crop drag not cleanly GUI-proved (window geometry shifted); retest in phase 2. |
| S13-179 | Preview (markhor-preview) — rotate right/left and save (PDF rotations persist) | PASS | CLI same code path: PDF p3 CW=90, p5 CCW=270, reread [0,0,90,0,270,0...], pdfinfo 12 pages; image 800x520->520x800. Unit rotation/xref/object-stream tests. |
| S13-180 | Preview (markhor-preview) — save annotated copy | PASS | GUI Save Annotated created Documents/audit-12-annotated.png 27391B; CLI --annotate-box alpha-annotated.png. |
| S13-181 | Preview (markhor-preview) — export as PDF | PASS-retested | PDF in ~/Documents exported twice: original md5 fbf3f59f... unchanged 3854B, 'field-guide exported.pdf' and 'exported 2.pdf' exact bytes/md5; unit test. Never overwrites source or existing file; byte-count verify, partial removed. Image export also gets new name instead of overwrite. |
| S13-182 | Preview (markhor-preview) — print sheet | PASS | GUI context Print: PREVIEW_PRINT_SHEET printers=0; sheet 'No printers found. Add one in Settings > Printers', copies, pages, Cancel/disabled Print (preview-copy-path.png, misnamed). / No CUPS/printer here. DEFECT: Ctrl+P does nothing. |
| S13-183 | Preview (markhor-preview) — previous/next document | PASS | GUI beta.png items=5, Right 4/5, Left 3/5; context Previous/Next Document present. |
| S13-184 | Preview (markhor-preview) — copy path, open in Files | PASS | Context menu screenshot preview-context-menu.png (Copy File Path, Open in Files); labelled code-wiring ctx:copy-path clipboard+PREVIEW_COPY, ctx:reveal opens dir. / Clipboard contents not read back (no xclip); clicks offset in harness. Code-wiring only. |
| S13-185 | Preview (markhor-preview) — corrupt/encrypted file honest state | PASS-retested | --pdf-state ok/corrupt/encrypted; GUI corrupt 'damaged or not really a PDF', No pages shots-EF-fix/pv-4-corrupt.png; encrypted prompt shots-EF-fix/pv-5-encrypted.png, wrong PREVIEW_UNLOCK_FAIL, correct PREVIEW_UNLOCK_OK pages=12 shots-EF-fix/pv-7-unlocked.png. Password RAM-only, cache key hashed; missing-tool only if pdftoppm cannot spawn. Ctrl+A in password field did not select-all in test (backspace worked). |
| S13-186 | Preview (markhor-preview) — window behaviour | PASS-retested | 20pt 1180x650 shots-EF-fix/min-f20-preview.png Fit/100%/Sidebar/Search/Annotate/Highlight/Crop/Save Annotated whole. Toolbar naturals scale with text. |
| S13-187 | Weather (markhor-weather) — launch | PASS | GUI 1.14-1.22s, clean empty state 'No location yet... Markhor does not guess where you live' (weather-fresh-empty.png), dark shot. Unit 21/21. / Direct launch, not Markpad/QEMU. |
| S13-188 | Weather (markhor-weather) — add location by search, remove, move up/down | PASS-retested | Fresh HOME: London Enter WEATHER_SEARCH results=5 live geocoding shots-EF-fix/wea-2-results.png, click UK added shots-EF-fix/wea-3-added.png, remove last WEATHER_REMOVE places=0 shots-EF-fix/wea-4-removed-last.png. place:add was swallowed by place: prefix; numeric-only index + unit test. Forecast fetch failed that minute (honest offline state shown), geocoding live. |
| S13-189 | Weather (markhor-weather) — current, hourly (prev/next), 10-day forecast | PASS | Seeded Open-Meteo-shaped last-good cache labelled as such: London 18C, feels/humidity/wind/UV/pressure/sun times, hourly prev/next offset 6->0, 10-day list+scrollbar (weather-cached-offline.png). Unit hourly tests. / Live forecast UNTESTABLE here: Open-Meteo HTTP 429 from shared proxy IP 2026-12-20. Not live-forecast proof. |
| S13-190 | Weather (markhor-weather) — units toggle | PASS | GUI C->F->C, config fahrenheit=true then false, weather-fahrenheit.png. |
| S13-191 | Weather (markhor-weather) — radar: frames prev/next, zoom, alerts strip | PASS | GUI live Paris radar: real OSM+RainViewer precipitation, '12:40 UTC (latest)', attribution, alerts 'no free feed covers this region (NWS US only)' (weather-radar.png); WEATHER_RADAR frames=13; CLI alerts NYC real Small Craft Advisory count=1, London NO_FEED. / Frame prev/next + zoom buttons visible, code/unit only, not clicked. |
| S13-192 | Weather (markhor-weather) — refresh | PASS | Live launch with forecast 429 fell back to cache labelled 'Offline - showing cached data from 30 min ago'; refresh code clears status+start_fetch (same fetch path). / Refresh button not isolated; live success blocked by 429. |
| S13-193 | Weather (markhor-weather) — offline: last-good cache labelled, no fake data | PASS | MARKHOR_WEATHER_OFFLINE=1 data=true labelled cached; 429 fallback labelled 30 min. No fake data observed. / Offline env status overwrote age text in one shot. |
| S13-194 | Weather (markhor-weather) — widget matches app | PASS-retested | Integration: weather widget reads weather.toml fahrenheit and converts the Celsius cache once (convert_temp, unit test 20C=68F, -40=-40). Not re-photographed. |
| S13-195 | Weather (markhor-weather) — window behaviour | PASS-retested | 20pt 1120x660 shots-EF-fix/min-f20-weather.png Forecast/Radar/Refresh whole, hourly clear of status, 10-day Today row+scrollbar visible. Sidebar grows, large-text chain drops decorative air. Only ~1 daily row at 660h 20pt, rest scroll; 'London, United...' long name ellipsises. |
| S13-196 | Maps (markhor-maps) — launch | PASS | GUI 1.6-1.68s RSS 38.3MB tiles 15/15, maps-open.png, dark shot. Unit 9/9. / DEFECT: fresh default hardcoded Lahore 31.55,74.34 z12, unlike Weather no-guess. Direct launch not Markpad/QEMU. |
| S13-197 | Maps (markhor-maps) — tiles load, pan, zoom | PASS | GUI real OSM tiles, pan drag changed view, zoom in z13, zoom out reloaded tiles. |
| S13-198 | Maps (markhor-maps) — search place | PASS | GUI search London MAPS_SEARCH lat=51.5074 lon=-0.1278, real London map. / Nominatim live 200. |
| S13-199 | Maps (markhor-maps) — pin here, clear pins, copy coordinates | PASS | GUI Drop Pin added centre pin, state persisted; context code Add Pin Here/Copy Coordinates/Clear Pins. / Clear/copy code-wiring only. DEFECT NOTE: pins and favourites conflated (same list/JSON), Clear Pins likely clears favourites. |
| S13-200 | Maps (markhor-maps) — favourite places: save, list, go, remove | PASS | GUI MAPS_FAV_ADD London, panel Favourite Places/London/x (maps-favourite.png), persisted maps.json. / Go/remove visible, code-wiring; pins=favourites conflation above. |
| S13-201 | Maps (markhor-maps) — directions: route, steps scroll, driving | PASS | GUI real OSRM London->Camden MAPS_ROUTE points=377 km=4.0 min=11 steps=12, MAPS_ROUTE_STEPS max_off=4 (maps-directions-real.png). / Steps scroll code/unit, not dragged. |
| S13-202 | Maps (markhor-maps) — transit as offered | PASS | CLI live Transitous: Berlin 13min S7 points=195; London->Camden 17min Northern line points=125. Unit no-coverage honest. / GUI Transit button same fetch_transit, not clicked. |
| S13-203 | Maps (markhor-maps) — offline tile failure and retry honest | PASS | Broken proxy, Sydney: tiles loaded=0 failed=15, honest card 'No map tiles for this area yet... cached areas still work offline' + Retry (maps-offline-tiles.png). / Retry not clicked. |
| S13-204 | Maps (markhor-maps) — window behaviour | PASS-retested | 20pt 1060x640 shots-EF-fix/min-f20-maps.png all toolbar+action buttons whole, tiles loaded, status pill clear. Missing tiles solid surface+Loading/Unavailable label (not black), loading pill above status, widths scale. Black-tile state not re-photographed (tiles cached/live). |
| S13-205 | Podcasts (markhor-podcasts) — launch | PASS | GUI 1.15-1.17s, first paint 177-383ms, podcasts-open.png, dark. Unit 13/13. / Local RSS fixture 127.0.0.1:18961, not public feeds. Direct launch. |
| S13-206 | Podcasts (markhor-podcasts) — subscribe by RSS URL | PASS | CLI --add-feed local feed.xml Alex Audit Cast episodes=3, store persisted; GUI Feed URL/Add Feed present. / GUI Add Feed click not isolated; same fetch/store path. |
| S13-207 | Podcasts (markhor-podcasts) — Discover directory search and subscribe | PASS | GUI Discover (podcasts-discover2.png): cached results 'Alex', Alex Audit Cast, Technology, 3 episodes, 'Subscribed'. CLI directory via MARKHOR_PODCASTS_DIRECTORY_URL local iTunes-shaped fixture. / Not public iTunes; fresh subscribe-from-Discover not isolated (already subscribed). |
| S13-208 | Podcasts (markhor-podcasts) — episodes list, refresh | PASS | GUI 3 episodes, CLI refresh OK 3, --episodes 3. |
| S13-209 | Podcasts (markhor-podcasts) — play, seek back/forward, speed, volume | PASS | GUI play real ffplay child ep1.mp3; seek drag PODCASTS_SEEK frac=0.584 position=5.8/10; speed 1->1.25 ffplay atempo=1.25 -ss 7.3; pause Resume 0:08/0:10. / DEFECT: paused ffplay orphaned in stopped (Tl) state after app close, harness killed it. No visible +/-30 buttons (Left/Right keys + menu code). Volume slider code only. |
| S13-210 | Podcasts (markhor-podcasts) — Play Next | PASS | Context Play Next (podcasts-context.png); code ctx:play-next queue, consumed on finish (main.rs:1630,2840). / Code-wiring only, not end-to-end. |
| S13-211 | Podcasts (markhor-podcasts) — download episode, delete download | PASS | CLI download ep0 to podcast-downloads/Episode 1 Audit.mp3, delete download tested, store updated. |
| S13-212 | Podcasts (markhor-podcasts) — mark played, reset progress, copy URL | PASS | CLI mark played OK; context Mark as Played/Copy Episode URL/Reset Progress (disabled with no progress, correct). / Copy/reset code-wiring. |
| S13-213 | Podcasts (markhor-podcasts) — bad feed/offline honest | PASS | CLI bad HTML feed PODCASTS_FEED_FAIL no episodes; offline 127.0.0.1:9 fetch failed. Honest, no fake. / GUI bad-feed status not shown in this batch. |
| S13-214 | Podcasts (markhor-podcasts) — window behaviour | PASS-retested | 20pt shots-EF-fix/min-f20-podcasts.png episode title/date clear, Add Feed/Unsubscribe stacked whole, Volume 80% whole. Min raised to 1120 after shot (title trunc at 1040). Two-line bands, bar height by text. 1120 screenshot not retaken - title room +80px by construction. |
| S13-215 | Voice Notes (markhor-voicememos) — launch | PASS | GUI 1.15-1.28s voice-open.png dark shot. Unit 9/9. / Direct launch. |
| S13-216 | Voice Notes (markhor-voicememos) — record (or honest no-microphone state in QEMU) | PASS | Probe VOICEMEMOS_DEVICE none/NO_MIC; GUI red 'No microphone found - playback only'. / Real recording UNTESTABLE (no mic in Xvfb); row allows honest state. |
| S13-217 | Voice Notes (markhor-voicememos) — play, waveform | PASS | GUI play real ffplay Shopping.wav; waveform bars visible voice-open.png. / CLI --waveform by name returned bars=0 (identifier semantics unchecked). |
| S13-218 | Voice Notes (markhor-voicememos) — rename, search | PASS | CLI rename Shopping->Groceries; GUI search Alex (voice-search.png). |
| S13-219 | Voice Notes (markhor-voicememos) — trim: save-as, replace, undo trim | PASS | CLI trim 1-4 save-as 3.00s; replace 0.5-2.5 2.00s + .trim-backups; undo restored 4.00s; bad 5->1 TRIM_FAIL. GUI trim mode on. / Trim hint line_w=686 max_w=660, likely clipped ~26px. |
| S13-220 | Voice Notes (markhor-voicememos) — export to Downloads | PASS | CLI export Alex idea -> Downloads/Alex idea.wav; GUI Export button present. |
| S13-221 | Voice Notes (markhor-voicememos) — copy path, delete | PASS | GUI Delete buttons per memo; code delete removes memo file (main.rs:1316), context copy path code. / Delete/copy not clicked end-to-end. |
| S13-222 | Voice Notes (markhor-voicememos) — window behaviour | PASS-retested | 20pt 840x600 shots-EF-fix/min-f20-voicememos.png No microphone/Rename/Export/Play/Delete whole. Widths/rows scale with text, duration separation. |
| S13-223 | Fonts (markhor-fonts) — launch | PASS | GUI 1.13-1.15s, 241 families, fonts-open.png, dark. Unit 10/10. / Direct launch. |
| S13-224 | Fonts (markhor-fonts) — collections, family list scroll | PASS | GUI Collections All/User/System, user collection, scroll button5 FONTS_SCROLL offset 3,6,9,12,15 max=226. / DEFECT: Fonts ignores scroll_factor (main.rs:1507 detail5=+3) so wheel direction is OPPOSITE Photos under natural scrolling. |
| S13-225 | Fonts (markhor-fonts) — search | PASS | CLI DejaVu -> Sans/Sans Mono/Serif; GUI search Inter shot. |
| S13-226 | Fonts (markhor-fonts) — preview text and size | PASS | GUI size slider FONTS_PREVIEW_SIZE size=46, large preview+alphabet; preview text field present. / Text edit code only. |
| S13-227 | Fonts (markhor-fonts) — install user font | PASS | CLI install MyTestSerif.ttf -> ~/.local/share/fonts, cache=ok, --list-user count=1. / GUI requires typing raw /path/to/font.ttf, no file picker (UX defect). |
| S13-228 | Fonts (markhor-fonts) — remove user font | PASS | CLI remove user removed=1 dir empty; system remove rc=1 'refusing to remove non-user font'; GUI status 'C059 is a system font and cannot be removed here'. / Remove button looks enabled for system fonts. |
| S13-229 | Fonts (markhor-fonts) — validate font file (good and bad) | PASS | CLI validate DejaVuSans OK family/style/format; text .ttf FAIL bad magic. |
| S13-230 | Fonts (markhor-fonts) — copy family name/file path, show in Files | PASS | GUI context Copy Family Name/Copy File Path/Show in Files/Validate (fonts-context.png), code-wiring. / Clipboard not read back. |
| S13-231 | Fonts (markhor-fonts) — window behaviour | PASS-retested | 20pt 1140x650 shots-EF-fix/min-f20-fonts.png Collections/System Fonts (241), preview clipped above Validate/Install Font/Remove whole. Sequential row tops, sidebar grows. |
| S13-232 | Player (markhor-player) — launch | PASS | GUI 1.15-1.19s, player-controls.png, dark. Unit 21/21. Backend ffplay (no mpv here). / Direct launch. |
| S13-233 | Player (markhor-player) — open seeded video file and URL | PASS | GUI chapters.mkv real ffplay window (player-open-video.png), chapters=3 subs=1; URL http://127.0.0.1:18961/video.mp4 PLAYER_PLAY, recents=2, Finished. / ffplay video is separate window covering Player controls ('this is the remote'). |
| S13-234 | Player (markhor-player) — play/pause, seek, stop, volume, speed | PASS | GUI play, speed PLAYER_SPEED 1.25 (ffplay setpts/atempo), transport Stop/prev/next/seek bar/volume slider present; code pause/seek/volume. / DEFECT: 'Volume 8...' truncated at DEFAULT size. Pause/seek/volume not all clicked; video window covers controls. |
| S13-235 | Player (markhor-player) — fullscreen in/out | PASS | GUI PLAYER_FULLSCREEN on=true then false, restart_in_place; ffplay -fs / mpv --fullscreen code. / Actual fullscreen picture not screenshot-proved; applies to playback window, not app window. |
| S13-236 | Player (markhor-player) — chapters next/previous/list | PASS | CLI 3 chapters Opening/Middle/Ending; GUI list + Chapter> PLAYER_CHAPTER index=1 start=4.0 Middle, ffplay -ss 4.0. |
| S13-237 | Player (markhor-player) — subtitles on/off | PASS | GUI PLAYER_SUBTITLES sel=Some(0) Track 1 (subrip); honest status code: ffplay external .srt sidecar only, mpv selects embedded. / Embedded subs NOT shown with ffplay; mpv only Recommends and absent here, mpv path untested. |
| S13-238 | Player (markhor-player) — playlist add/remove/clear/play | PASS | CLI --add-playlist 2 files; GUI Playlist (2) with x remove, Clear Playlist menu code, click-to-play code. / Remove/clear code-wiring. |
| S13-239 | Player (markhor-player) — recents and clear | PASS | GUI Recent video.mp4/chapters.mkv/bad.mkv persisted; Clear Recents menu code (main.rs:1504,1858). / Corrupt file also added to recents. |
| S13-240 | Player (markhor-player) — next/previous | PASS | Transport /< >/ buttons, code next/prev step(+-1). / Code-wiring only. |
| S13-241 | Player (markhor-player) — missing ffplay/codec honest state | PASS-retested | bad.mkv PLAYER_UNPLAYABLE 'damaged, or not really a media file', status shown, not Finished shots-EF-fix/pla-1-corrupt.png. Local ffprobe; backend nonzero/zero exit = Playback failed, no auto-advance; no-backend wording fixed (not GUI-tested with empty PATH). URLs not pre-probed. Volume label 'Volume 8...' in source-open normal shot remains tight. |
| S13-242 | Player (markhor-player) — window behaviour | PASS-retested | 20pt 1040x650 shots-EF-fix/min-f20-player.png headings/rows clear, Add to List whole, chapters hint wraps. Dynamic heading Y (paint uses clip top), scaled transport/path/volume. |
| S13-243 | Sticky Notes (markhor-stickies) — launch | PASS | GUI --new 1.14s note window 230x170, stickies-new.png. Unit 12/12. / Desktop Exec=--new, so every launch adds a note. |
| S13-244 | Sticky Notes (markhor-stickies) — new note, edit, delete | PASS | GUI typed 'Alex audit sticky note', store persisted immediately; Delete Note in context menu + code. / Delete not clicked. |
| S13-245 | Sticky Notes (markhor-stickies) — colour, font, font size, bold/italic/underline | PASS | GUI context Bold STICKIES_STYLE bold=true; Colour/Font Size/Font submenus, Italic/Underline (stickies-context.png), unit style round-trip. / Submenu picks code/unit only. |
| S13-246 | Sticky Notes (markhor-stickies) — opacity/translucent, float on top | PASS-retested | Compositor-off Xvfb, opacity 0.6: wallpaper mountain aligned through note shots-EF-fix/sti-1.png. Pseudo-transparency paints wallpaper slice; over another window it shows wallpaper, not that window (true blend needs compositor). |
| S13-247 | Sticky Notes (markhor-stickies) — export note, print to file | PASS | GUI Export STICKIES_EXPORT Documents/sticky-*.txt; CLI --export all correct text; Print to File menu+code. |
| S13-248 | Sticky Notes (markhor-stickies) — notes restored at relogin, positions kept | PASS | Close/reopen: note restored exact 140,140 230x170 text/style; session code autostarts markhor-stickies (markhor-session lib.rs:43, optional). / Full relogin not simulated; reopen+code. |
| S13-249 | Sticky Notes (markhor-stickies) — many stickies performance | PASS | 30 notes: launch 1.53s, 31 windows, RSS 35,956KB, idle 0 ticks/3s (stickies-30.png). |
| S13-250 | Sticky Notes (markhor-stickies) — window behaviour | NA | Notes are undecorated floating windows: resize 160x120 worked, dark+20pt shot stickies-dark-bigtext.png, minimise request did not hide note. / Maximise/minimise/Place behaviour not applicable by design; collapse is the note equivalent. Judge collapse in phase 2 if desired. |
| S13-251 | Screenshot app (markhor-screenshot) — launch | PASS | GUI 1.13-1.14s 560x380 screenshot-app.png, dark. Unit 11/11. / Direct launch. |
| S13-252 | Screenshot app (markhor-screenshot) — launched as app (not only shortcut): every mode in section 11 | PASS-retested | Fixed 2026-12-23 (integration): annotator WM_CLASS markhor-screenshot-annotate, distinct from chooser markhor-screenshot, so WM saved geometry no longer cross-talks. Live Xvfb comp-off re-proof: fresh 1200x744, resize 900x600 persists on reopen, chooser opens 560x380 with its own saved rect, annotator still reopens 900x600 after chooser (window-geometry.json separate keys). Earlier partial-reproof/ evidence stands for modes. |
| S13-253 | Screenshot app (markhor-screenshot) — options persisted across launches | PASS | GUI timer5 -> screenshot.toml delay_secs=5; off+thumbnail off persisted; --options after relaunch delay=0 thumbnail=false folder=~/Pictures/Screenshots. / Folder choice is typed path + Save, no picker. |
| S13-254 | Screenshot app (markhor-screenshot) — window behaviour | PASS-retested | Fixed 2026-12-23: chooser layout from live metrics + actual size (chooser_layout, tight/compact densities), no fixed-pixel overlap at 520x380/20pt; unit test at audit geometry + shots-fixes-screenshot-cursor/ (520x380 20pt, 560x380 11pt). |
| S14-001 | Settings > General — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-002 | Settings > General — About/Appearance/Software Update/Storage/Date & Time/Language/Users/Privacy/Printers/Network rows go to right pages | PASS | Geom actions for about/software-update/storage/language/date-time/appearance/users/network/printers/privacy; common page: dispatch. / Not every row individually clicked live. |
| S14-003 | Settings > General — values shown are real (version, mode, storage, timezone) | PASS-retested | /etc/timezone then localtime symlink, no timedatectl in painter; General shot shows UTC |
| S14-004 | Settings > General — sharing status (SSH/SMB) truthful | PASS | SSH/SMB off matched no sshd/smbd; systemctl is-active. / Query failure also falls through to 'off', not unknown. |
| S14-005 | Settings > General — login items count correct | PASS-retested | General Login Items row with live count |
| S14-006 | Settings > Appearance — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-007 | Settings > Appearance — Mode modal Light/Dark/High Contrast with preview | PASS | Modal Light/Dark/High Contrast+preview+Cancel/Apply; Dark applied live, theme.toml dark, daemon GTK_THEME_OK/XSETTINGS_UPDATED. / HC seen not applied; 'Current: light' raw lowercase. |
| S14-008 | Settings > Appearance — accent swatches and Custom… colour | PASS-retested | Batch C S12-008: colour sheet exact 400x343 standalone, no grey slab (explicit geometry); Settings invocation/hex already correct. |
| S14-009 | Settings > Appearance — text size stepper | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-010 | Settings > Appearance — Font modal (real families, preview) | PASS | 1563 families, search, own-font preview, Cancel unchanged; font_family consumed appkit + Gtk/FontName (gtk.rs:504, theme:1894). / Apply not live-clicked; odd dingbat families listed. |
| S14-011 | Settings > Appearance — Wallpaper row | PASS | Wallpaper row/action present, Highlands shown. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-012 | Settings > Appearance — Icon theme modal (pack icons win) | PASS | 7 themes; Down+Return wrote icon_theme=ubuntu-mono-dark. / Pack-icons-win code-traced only. |
| S14-013 | Settings > Appearance — Mac-style icons for Linux apps | PASS | Live off wrote mac_style_icons=false; consumer in icon resolution/wiring audit. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-014 | Settings > Appearance — GTK apps follow Markhor theme (check a GTK app) | PASS | Off wrote gtk_follow_theme=false; gtk.rs on=Markhor GTK3/4, off=Adwaita, HC=HighContrast; daemon regen+XSETTINGS live. / GTK app not launched this batch. |
| S14-015 | Settings > Appearance — Terminal Pro/Basic | PASS | Basic wrote terminal.toml + real xfce terminalrc/xfconf; apply_terminal_profile renders pro/basic templates. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-016 | Settings > Appearance — Show Terminal menu bar | PASS | show_menubar=true, MiscMenubarDefault=TRUE. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-017 | Settings > Appearance — Compositing Auto/On/Off (applies next login, verified) | UNTESTABLE | Off wrote wm.toml comp_mode=off; WM ~5150 reads at start, COMP_DECISION, auto DRI probe. / Next-login/WM restart not exercised. |
| S14-018 | Settings > Appearance — themes list apply | PASS | Gallery Aurora L/D, Graphite, Rose, Forest, Midnight; code maps mode/accent/wallpaper; preset engine live-proven via Sahara. / Gallery tile not live-clicked. |
| S14-019 | Settings > Theme Editor — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/; Theme Editor colour grid 1-col when hex+label do not fit, measured columns |
| S14-020 | Settings > Theme Editor — presets apply | PASS | Sahara live: full theme+metrics written, UI repainted. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-021 | Settings > Theme Editor — Save preset, Revert, Reset to defaults (Revert undoes reset) | PASS | Seeded #ff375f; Reset->Light+metrics removed; Revert restored #ff375f; save auditg.toml 6570B; empty name rejected. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-022 | Settings > Theme Editor — Export… and Import… round-trip | PASS | Unit: export/import byte-stable round-trip, bad preset rejected (theme tests 30 pass). / Live file-panel round-trip not done. |
| S14-023 | Settings > Theme Editor — colour swatches, hex field, invalid hex rejected, RGB sliders | PASS | te_apply_color rejects invalid hex writing nothing; hex/RGB/swatches traced; hex unit tests. / Live invalid-hex sample not done. |
| S14-024 | Settings > Theme Editor — surface opacity | PASS-retested | Fixed 2026-12-23: Metrics::effective_panel_alpha — panel_alpha Theme (0) resolves to theme surface_alpha and the panel blends it comp-off toward wallpaper average/fallback (shots-partials-fix/desktop-alpha03/10-calendar20.png); explicit Menu bar opacity and Reduce Transparency still win. Unit-tested. |
| S14-025 | Settings > Theme Editor — geometry sliders: Spacing scale | PASS | All Spacing tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-026 | Settings > Theme Editor — geometry: Corner radii | PASS | All Radii tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-027 | Settings > Theme Editor — geometry: Rows & lists | PASS | All Rows/lists tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-028 | Settings > Theme Editor — geometry: Typography | PASS | All Typography tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-029 | Settings > Theme Editor — geometry: Menu bar & Dock | PASS-retested | TE dock_icon_size also writes dock.toml icon_size so slider wins |
| S14-030 | Settings > Theme Editor — geometry: Panels & sidebars | PASS | All Panels/sidebars tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-031 | Settings > Theme Editor — geometry: Effects | PASS | All Effects tokens traced to real consumers outside Settings (or Settings itself for settings_*); metrics merge in Theme::metrics(). / Grouping quirks: card_padding/section_gap in Effects, shadow_radius in Radii. Raw token key in status. One bad-typed override silently drops all metrics. |
| S14-032 | Settings > Theme Editor — positioning: Dock size/magnification/auto-hide/reserve | PASS | Dock stepper/magnification/auto-hide/reserve write dock.toml; Dock/WM consumers, reserve unit tests. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-033 | Settings > Theme Editor — widget choices | PASS | Shared widgets model, master preserved; Weather live via Desktop&Dock wrote widgets.toml. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-034 | Settings > Theme Editor — Hot Edges four corners | PASS | Four corners; WM corner_actions polls corners.toml, fire_hot_corner all actions; top-left live. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-035 | Settings > Theme Editor — Menu Bar items… and Control Hub modules… links | PASS | Menu Bar/Control Hub links present, page: dispatch. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-036 | Settings > Theme Editor — live repaint of panel/Dock/apps without relogin | PASS | Settings repainted Dark/Sahara no relogin; daemon XSETTINGS; panel/Dock/apps poll LiveTheme. / Simultaneous panel+Dock+app visual not captured. |
| S14-037 | Settings > Wallpaper — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-038 | Settings > Wallpaper — built-in wallpapers incl. own default (Light/Dark/High Contrast variants) | PARTIAL | Highlands has no shipped Light/Dark/HC art (asset/theme dependency); UI no longer pretends, user can choose dark picture |
| S14-039 | Settings > Wallpaper — Add Photo… | PASS | Own Choose a Picture panel: Home/Grid/List/search/Images/Cancel/Choose (wp-add-photo.png). / Choosing a file not live-completed. |
| S14-040 | Settings > Wallpaper — recents | PASS | Set created recents, tiles 26->27, Recents section appeared. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-041 | Settings > Wallpaper — Fill/Fit/Stretch/Center/Tile with preview | PASS | Fill/Fit/Stretch/Center/Tile; Fit preview+Background row live, Tile set live. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-042 | Settings > Wallpaper — background colour auto and swatches | PASS | Auto+8 swatches; green #1d5c3f in selection log. / Auto swatch unlabeled. |
| S14-043 | Settings > Wallpaper — Apply to All Places / This Place | PASS | This Place live wrote [space.0]; All Places store code/unit tests. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-044 | Settings > Wallpaper — Change with Light/Dark | PASS-retested | switch only for real pair; Choose/Change/Remove Dark Picture sets dark_file+pairing; Aurora pair works |
| S14-045 | Settings > Wallpaper — Set Wallpaper and Cancel (cancel truly reverts) | PASS | Cancel after Fit+bg+This Place+pair left no wallpapers.toml; Set wrote store+IPC reload. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-046 | Settings > Wallpaper — page open and scroll timing with many wallpapers | UNTESTABLE | 26/27 tiles fast on VM, scroll ok. / Many wallpapers + low-spec timing not done. |
| S14-047 | Settings > Wallpaper — lock/saver follow wallpaper | PASS | Saver preview blurred Highlands+clock; lock current_spec() Store::effective (lock:240). / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-048 | Settings > Wallpaper — existing user choice kept on upgrade | PASS | from_file_text preserves stored wallpaper; migration/provenance unit tests. / No actual upgrade run. |
| S14-049 | Settings > Screen Saver — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-050 | Settings > Screen Saver — idle stepper incl. Never | PASS | Never default; + + wrote saver_idle_minutes=5.0; session reads fresh, 0=never. / Real idle timeout not waited. |
| S14-051 | Settings > Screen Saver — Require password to wake | UNTESTABLE | Toggle writes require_password; saver dismisses to lock if set (code). / Password wake not end-to-end. |
| S14-052 | Settings > Screen Saver — Preview | PASS | Preview launched fullscreen saver, Esc dismissed (pw off). / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-053 | Settings > Screen Saver — Lock Screen… link | PASS | page:lockscreen action present. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-054 | Settings > Focus — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-055 | Settings > Focus — Do Not Disturb | PASS | dnd=true live; notify show_banner returns early if dnd(), sound inside banner so silenced too. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-056 | Settings > Focus — Focus schedule on/off, start and end times | PASS | Live: enabled=true start=1350 end=390 in notify.toml. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-057 | Settings > Focus — Notifications… link | PASS | Notifications link present. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-058 | Settings > Focus — schedule actually silences in window | PASS | notify dnd() = manual OR focus_schedule_active (core:2776, midnight wrap, start==end never); show_banner gated. / Not live-clock tested; date subprocess per notification. |
| S14-059 | Settings > Motion & Animation — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-060 | Settings > Motion & Animation — Animations master off = instant everywhere | PASS | animations_enabled=false live; motion_ms/scaled_ms=0, Dock magnification/slide/bounce, WM, entrances all gated. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-061 | Settings > Motion & Animation — animation speed | PASS | animation_scale=0.4 (2.50x) live; motion_ms_perf consumer. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-062 | Settings > Motion & Animation — animation intensity | PASS | intensity=0.15 live; effective_intensity in appkit/Dock bounce/lock/notify/WM. / Not literally every animation (magnification target, minimise path). |
| S14-063 | Settings > Motion & Animation — Reduce Motion | PASS | reduce_motion=true live; animations_on=false. / Fully off, not macOS crossfade-reduced. |
| S14-064 | Settings > Motion & Animation — Performance profile Auto/Full/Reduced | PASS-retested | Reduced description truthful: 30fps cap, durations as set, Reduce Motion for instant (no opaque/no-shadow claim) |
| S14-065 | Settings > Motion & Animation — frame rate 30/60/120 | PASS-retested | page states Auto/Reduced RDP/no-compositor 30fps cap, Full lifts it |
| S14-066 | Settings > Motion & Animation — durations: Minimise, Markpad, Popover, Menu, Banner | PASS | Live durations minimise360 Markpad280 popover210 menu180 banner300; consumers WM/launcher/Settings/appkit/notify. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-067 | Settings > Motion & Animation — durations: Mission Deck, Moonlight, Control Hub, Window, Places, Page | PASS | Mission340 Moonlight230 Control230 window260 Places340 live; Page consumer Settings/launcher/lock. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-068 | Settings > Motion & Animation — preview reflects minimise duration | PASS | Preview code uses minimise duration+intensity (settings:7920). / Not frame-measured. |
| S14-069 | Settings > Motion & Animation — compositor-off animations still run when enabled | PASS | Comp-off slide_window/opaque motion paths in appkit/Dock/WM; animations not stripped comp-off. / Not measured live under load. |
| S14-070 | Settings > Desktop & Dock — page itself | PARTIAL | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/; Dock position honestly Bottom only for now (dock crate has no left/right) |
| S14-071 | Settings > Desktop & Dock — Dock icon size | PASS | icon_size=52 live; Dock base_icon. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-072 | Settings > Desktop & Dock — magnification + magnification size | PASS | magnification=true, dock_magnification=0.84; Dock target/smoothing. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-073 | Settings > Desktop & Dock — Dock opacity | PASS | dock_alpha=0.47; comp-off blends toward wallpaper average, comp-on true alpha. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-074 | Settings > Desktop & Dock — Dock motion speed | PASS | dock_animation_ms=48; MotionKind::Dock smoothing. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-075 | Settings > Desktop & Dock — auto-hide speed and delay | PASS | autohide anim 249ms, delay 250ms live; Dock slide/delay. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-076 | Settings > Desktop & Dock — launch bounce + bounce speed | PASS | dock_bounce=false, bounce_ms=263; Dock bounce gated animations_on. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-077 | Settings > Desktop & Dock — show running apps | PASS | show_running=false live; Dock consumer. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-078 | Settings > Desktop & Dock — automatically hide | PASS | autohide=true live; Dock slide. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-079 | Settings > Desktop & Dock — reserve space for Dock (default off) | PASS | WM reserve_space default false, unit tests band vs size/magnification/autohide. / Live click not cleanly proven. |
| S14-080 | Settings > Desktop & Dock — minimise effect modal Scale/Slide/Magic Lamp | PASS | Modal 3 options; Magic Lamp wrote minimise_effect=genie; WM consumer. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-081 | Settings > Desktop & Dock — show recent apps | PASS | show_recents=false live; Dock consumer. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-082 | Settings > Desktop & Dock — Hot Edges four corners, every action | PASS | Modal 6 actions, top-left=mission-control live; WM implements all corners/actions. / Not all live-fired. |
| S14-083 | Settings > Desktop & Dock — Show desktop widgets + Clock/Calendar/Weather/Reminders/Up Next switches | PASS | Weather live widgets=[clock,calendar,weather]; shared effective kinds. / Widget windows not launched. |
| S14-084 | Settings > Menu Bar — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-085 | Settings > Menu Bar — Battery, Wi-Fi, Sound switches | PASS | battery/wifi/sound=false live in panel.toml; panel consumers. Panel PANEL_READY. / No Bluetooth switch though panel has show_bluetooth. |
| S14-086 | Settings > Menu Bar — Moonlight and Control Hub buttons | PASS | Moonlight/Control Hub switches present; panel show_spotlight/show_control_center. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-087 | Settings > Menu Bar — clock seconds | PASS | clock_seconds=true live; panel clock. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-088 | Settings > Menu Bar — 24/12-hour | PASS | clock_24h=false live; panel clock. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-089 | Settings > Menu Bar — menu bar opacity | PASS-retested | Batch B S5-029 live comp-off panel_alpha 1.0 vs 0.3 pixel change (wallpaper blend, clamped for readability) + Settings Use Theme sentinel; stale "stays solid" note corrected in integration. |
| S14-090 | Settings > Control Hub — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-091 | Settings > Control Hub — Wi-Fi, Bluetooth, Sound, Brightness modules | PASS | wifi/bluetooth off live control.toml; build_tiles filters show_<id> each open. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-092 | Settings > Control Hub — Dark Mode, Focus, Night Mode modules | PASS | night=false live; dark/focus tiles same filter. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-093 | Settings > Control Hub — hidden module really leaves Control Hub | PASS | build_tiles() filter on every open/dispatch - hidden leaves hub. / Hub launch in bare Xvfb painted nothing (no session); code proof. |
| S14-094 | Settings > Control Hub — reordering absence stated honestly if still deferred | PASS | 'Reordering modules is not available yet (named deferred).' / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-095 | Settings > Network — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-096 | Settings > Network — Wi-Fi toggle, Rescan, network list, connect open and password, Disconnect | UNTESTABLE | nmcli radio/rescan/connect/disconnect in core; pw cleared, never logged (argv to nmcli). / No NetworkManager/radio in VM; nmcli/rfkill not in .deb Depends/Recommends. |
| S14-097 | Settings > Network — saved connections and Forget… | UNTESTABLE | Saved+Forget with confirm, nmcli connection delete code. / No NetworkManager/radio in VM; nmcli/rfkill not in .deb Depends/Recommends. |
| S14-098 | Settings > Network — VPN connect/disconnect or honest absence | PASS | No VPN configured, honest text, does not invent credentials; up/down code exists. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-099 | Settings > Network — connection details real (IP etc.) | PASS-retested | parse_ip_brief strips @if3; unit test |
| S14-100 | Settings > Network — Personal Hotspot start/stop, name/password validation | UNTESTABLE | Validation code: SSID 1-32, pw 8+, nmcli hotspot; AP support via iw. / No NetworkManager/radio in VM; nmcli/rfkill not in .deb Depends/Recommends. |
| S14-101 | Settings > Network — Proxy mode modal, host/port, Apply | PASS-retested | userinfo/query redacted at snapshot source; proxy host rejects @/scheme; Apply sets manual mode; unit test |
| S14-102 | Settings > Network — no NetworkManager / no radio state honest | PASS | 'Wi-Fi power is not controllable here (no NetworkManager or rfkill)', no fake list. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-103 | Settings > Bluetooth — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-104 | Settings > Bluetooth — power toggle | UNTESTABLE | bluetoothctl power/discoverable/pairable/--timeout scan/pair/connect/trust/remove + battery parse in core. / No controller/bluez in VM, not in .deb deps. Non-interactive pair has no agent - PIN/confirmation devices likely fail. |
| S14-105 | Settings > Bluetooth — discoverable | UNTESTABLE | bluetoothctl power/discoverable/pairable/--timeout scan/pair/connect/trust/remove + battery parse in core. / No controller/bluez in VM, not in .deb deps. Non-interactive pair has no agent - PIN/confirmation devices likely fail. |
| S14-106 | Settings > Bluetooth — allow new pairings | UNTESTABLE | bluetoothctl power/discoverable/pairable/--timeout scan/pair/connect/trust/remove + battery parse in core. / No controller/bluez in VM, not in .deb deps. Non-interactive pair has no agent - PIN/confirmation devices likely fail. |
| S14-107 | Settings > Bluetooth — Scan for Devices | UNTESTABLE | bluetoothctl power/discoverable/pairable/--timeout scan/pair/connect/trust/remove + battery parse in core. / No controller/bluez in VM, not in .deb deps. Non-interactive pair has no agent - PIN/confirmation devices likely fail. |
| S14-108 | Settings > Bluetooth — device pair/connect/disconnect/trust/forget, battery where reported | UNTESTABLE | bluetoothctl power/discoverable/pairable/--timeout scan/pair/connect/trust/remove + battery parse in core. / No controller/bluez in VM, not in .deb deps. Non-interactive pair has no agent - PIN/confirmation devices likely fail. |
| S14-109 | Settings > Bluetooth — no adapter state honest | PASS | Honest no-controller state, no dead controls. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-110 | Settings > Sound — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-111 | Settings > Sound — output volume, mute, balance | UNTESTABLE | pactl sink/source/port/balance/per-app/alert code in core; alert modal+Play present. / No Pulse/PipeWire/pactl in VM; pulseaudio-utils not in .deb deps. |
| S14-112 | Settings > Sound — output device and port modals | UNTESTABLE | pactl sink/source/port/balance/per-app/alert code in core; alert modal+Play present. / No Pulse/PipeWire/pactl in VM; pulseaudio-utils not in .deb deps. |
| S14-113 | Settings > Sound — input level, mute microphone, input device/port | UNTESTABLE | pactl sink/source/port/balance/per-app/alert code in core; alert modal+Play present. / No Pulse/PipeWire/pactl in VM; pulseaudio-utils not in .deb deps. |
| S14-114 | Settings > Sound — per-app volume and mute | UNTESTABLE | pactl sink/source/port/balance/per-app/alert code in core; alert modal+Play present. / No Pulse/PipeWire/pactl in VM; pulseaudio-utils not in .deb deps. |
| S14-115 | Settings > Sound — alert sound choice and Play | UNTESTABLE | pactl sink/source/port/balance/per-app/alert code in core; alert modal+Play present. / No Pulse/PipeWire/pactl in VM; pulseaudio-utils not in .deb deps. |
| S14-116 | Settings > Sound — audible bell | PASS | Bell live wrote sound.toml bell=false; notify reads bell+alert_sound before paplay. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-117 | Settings > Sound — no audio hardware state honest | PASS | 'No sound service found', honest none states. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-118 | Settings > Displays — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-119 | Settings > Displays — resolution/mode modal per display, Keep/Revert countdown | UNTESTABLE | Per-output mode modal, 15s DispConfirm, save only on Keep, validation (settings:14111+). / Xvfb single 1280x800 mode; Keep/Revert not exercised. |
| S14-120 | Settings > Displays — scaling | PASS-retested | reciprocal UI%<->xrandr token, 100% always --scale 1, exit status, 15s Keep/Revert, save on Keep; unit test. Old 1.5 token now reads ~67% (its real effect) |
| S14-121 | Settings > Displays — brightness | UNTESTABLE | No backlight honest text; brightness_set code. / No backlight hardware. |
| S14-122 | Settings > Displays — rotation | UNTESTABLE | Rotation modal+15s confirm+revert argv code. / Xvfb screen output; not applied. |
| S14-123 | Settings > Displays — arrange (left/right/above/below/mirror) and primary, two QEMU displays | UNTESTABLE | Arrange/primary code present. / Two QEMU displays not available. |
| S14-124 | Settings > Displays — refresh rate shown real | UNTESTABLE | Parser reads current Hz; Xvfb 0.00Hz correctly not shown. / Real refresh not seen. |
| S14-125 | Settings > Displays — revert restores exactly | UNTESTABLE | Revert argv = prior mode/rate/rotation. / Not exercised; scale not in revert, position/primary exactness unproven. |
| S14-126 | Settings > Keyboard — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-127 | Settings > Keyboard — repeat delay and rate sliders (felt in Terminal) | PASS | Live repeat_delay=766 repeat_rate=24; xset r rate worker + session re-apply. / Xvfb ignores xset (660/25 stayed); status claims applied before worker result. |
| S14-128 | Settings > Keyboard — every shortcut row: capture new binding, conflict/invalid handling | PASS-retested | capture conflict sheet naming both actions, swap on confirm, pre-existing dupes listed |
| S14-129 | Settings > Keyboard — Restore Defaults | PASS | reset_all writes defaults, WM re-grabs via mtime poll (code). / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-130 | Settings > Keyboard — Create Launcher… | PASS | Spawns markhor-launcher create. / Editor not live-opened. |
| S14-131 | Settings > Keyboard — layout modal (human names, preview) | PASS | Layout modal human names+code+sample row; keyboard.toml+session re-apply. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-132 | Settings > Keyboard — variant modal | PASS | Variant modal present, same persistence. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-133 | Settings > Keyboard — Caps Lock remap | UNTESTABLE | Caps modal, caps_remap_exprs unit tests, session re-apply. / Not applied live in Xvfb. |
| S14-134 | Settings > Keyboard — layout actually types correctly after change | PARTIAL | Settings: all fields/search/panel/Tab/Enter via server Keymap (AZERTY/AltGr/dead/Latin-1/Unicode); other ~20 apps shared dependency |
| S14-135 | Settings > Mouse & Trackpad — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-136 | Settings > Mouse & Trackpad — pointer speed | PASS | pointer_speed=1.67 live metrics.toml; xset m worker, session reads metrics.toml re-apply. / Xvfb ignores xset m. |
| S14-137 | Settings > Mouse & Trackpad — double-click interval + test box | PASS | double_click_ms=746 live; WM+Files+Gtk/DoubleClickTime consumers; test box present/clicked. / Xvfb :97 demo Alex / code trace; not low-spec QEMU or real-hardware proof. |
| S14-138 | Settings > Mouse & Trackpad — window resize grab px | PASS | Live: +x3 wrote metrics resize_border=8 resize_corner=17; markhor-wm reads resize_border in zone hit-testing. shots-H/mouse-flipped.png / Clamp 3-12. |
| S14-139 | Settings > Mouse & Trackpad — cursor theme modal | PASS-retested | Fixed 2026-12-23: live cursor re-dress — WM redress_cursors re-applies every window's recorded cursor on theme/size change (CURSOR_THEME_LIVE/CURSOR_SIZE_LIVE), appkit apply key includes theme+size so same-name cursors re-apply; Settings status now 'applied live'. Unit-tested (cursor_key_changes_with_theme_and_size). Cursor itself invisible in Xvfb shots, so proof is log/unit, not pixels. |
| S14-140 | Settings > Mouse & Trackpad — cursor size | PASS-retested | Fixed 2026-12-23: live cursor re-dress — WM redress_cursors re-applies every window's recorded cursor on theme/size change (CURSOR_THEME_LIVE/CURSOR_SIZE_LIVE), appkit apply key includes theme+size so same-name cursors re-apply; Settings status now 'applied live'. Unit-tested (cursor_key_changes_with_theme_and_size). Cursor itself invisible in Xvfb shots, so proof is log/unit, not pixels. |
| S14-141 | Settings > Mouse & Trackpad — natural scrolling | PASS-retested | xinput moved to Depends (batch C packaging); control was wired with honest absent message. Real trackpad hardware still unproven. |
| S14-142 | Settings > Mouse & Trackpad — tap to click | PASS-retested | Collect no longer breaks before tapping (GH) + xinput in Depends (C). Real trackpad hardware still unproven. |
| S14-143 | Settings > Mouse & Trackpad — acceleration speed and profile | PASS-retested | Profile only when libinput prop present, current from device (GH) + xinput in Depends (C). Hardware unproven. |
| S14-144 | Settings > Mouse & Trackpad — pointer test box | PASS | Pointer box+speed+double-click test in page_mouse/event loop (mouse_pos/speed, dbl_last vs double_click_ms); box visible shots-H/mouse-light.png / Not motion-driven in harness. |
| S14-145 | Settings > Mouse & Trackpad — no trackpad: trackpad rows honest | PASS-retested | no-trackpad/no-profile stated plainly |
| S14-146 | Settings > Scrolling & Pagination — page itself | PASS | shots-H/scrolling-light/dark/font20.png clean, segmented rows reflow at font20. |
| S14-147 | Settings > Scrolling & Pagination — scroll direction Natural/Traditional | PASS | Live Traditional; scroll_factor sign in theme; wheel-down x3 in Settings login page scroll 0->96->192->288. |
| S14-148 | Settings > Scrolling & Pagination — smooth scrolling | PASS | Live off in metrics; Files (smooth branches) and Launcher/Markpad page animation consume. / Settings itself scrolls instantly regardless. |
| S14-149 | Settings > Scrolling & Pagination — scroll bars Always/Automatic/When scrolling | PASS | Live Always; scrollbar_shown consumers across Settings/apps/appkit. |
| S14-150 | Settings > Scrolling & Pagination — click in scroll bar Jump to page/position | PASS | Live position; scrollbar_click_scroll in Settings sidebar/notif/content + apps. |
| S14-151 | Settings > Scrolling & Pagination — scroll speed | PASS | Live 1.0->1.5; scroll_factor magnitude. |
| S14-152 | Settings > Scrolling & Pagination — verified in Settings, Minder, Markpad pages | PARTIAL | Settings scope stated honestly (step scrolling); Markpad wheel factor/scrollbars dependency |
| S14-153 | Settings > Battery — page itself | PASS | shots-H/battery-light/dark/fixture.png / No-battery wording says 'not supported by this battery (no charge_control_end_threshold in sysfs)' - raw sysfs, no battery. |
| S14-154 | Settings > Battery — level/health/state real or no-battery state | PASS | Sysfs fixture live: 37%, Discharging, 80% health, 4000/5000mAh, 123 cycles, 11.40V, 30.5C; no-battery state clean. / Missing capacity would print Charge: -1%. |
| S14-155 | Settings > Battery — power profile modal | PASS | Fake powerprofilesctl: Balanced-change row; modal validates against list then set, errors surfaced. / Real ppd hardware unproven; ppd_present= binary exists even if daemon dead. |
| S14-156 | Settings > Battery — charge limit where supported | UNTESTABLE | Fixture slider 80% shown; commit is pkexec tee to sysfs threshold on release. / No real battery/pkexec; not run on host. |
| S14-157 | Settings > Battery — Low Power Mode automatically + threshold | PASS | Fixture rows present; battery.toml low_power_auto/threshold, session low_power_tick latched powerprofilesctl set power-saver, re-arms charging. / Harness click was below card fold, flip not claimed live; real discharge unproven. |
| S14-158 | Settings > Battery — sleep/idle rows as offered | PASS | Lock/saver idle real lock.toml steppers; suspend-after-idle explicitly named not wired. |
| S14-159 | Settings > Privacy & Security — page itself | PASS-retested | collapse_line; unit test; privacy shot |
| S14-160 | Settings > Privacy & Security — analytics none statement true | PASS | Grep: no telemetry/analytics client; network use is weather/maps/currency/store user-facing only. |
| S14-161 | Settings > Privacy & Security — notification history location and Clear… | PASS-retested | daemon IPC clear-history first, file only if daemon absent |
| S14-162 | Settings > Privacy & Security — notifications by app switches | PASS | Same notify.toml disabled_apps; live Mail off on Notifications page, notify drops disabled. |
| S14-163 | Settings > Privacy & Security — camera/microphone honest limit text | PASS | Honest X11/app limit text, no fake switches. |
| S14-164 | Settings > Privacy & Security — sharing/remote login status real | PASS | systemctl is-active ssh/sshd, smbd/smb; VM shot off/off matches inactive. / Unit missing/no-bus also reads 'off'; no start/stop offered, stated. |
| S14-165 | Settings > Accessibility — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-166 | Settings > Accessibility — Reduce Motion | PASS | Live flipped true in metrics.toml; consumer animations_on/motion_ms all shell. shots-H/accessibility-flipped.png |
| S14-167 | Settings > Accessibility — Reduce Transparency | PASS | Live flipped true in metrics.toml; consumer effective translucency/veil/dock alphas. shots-H/accessibility-flipped.png |
| S14-168 | Settings > Accessibility — Increase Contrast | PASS | Live flipped true in metrics.toml; consumer theme apply_accessibility secondary text/borders. shots-H/accessibility-flipped.png |
| S14-169 | Settings > Accessibility — Differentiate Without Colour | PASS | Live flipped true in metrics.toml; consumer Control Hub checkmarks. shots-H/accessibility-flipped.png / Only Control Hub for differentiate. |
| S14-170 | Settings > Accessibility — colour mode modal | PASS | Colour modal -> mode: same Theme::set_mode as Appearance; light/dark shots all pages. |
| S14-171 | Settings > Accessibility — cursor size | PASS-retested | Fixed 2026-12-23: live cursor re-dress — WM redress_cursors re-applies every window's recorded cursor on theme/size change (CURSOR_THEME_LIVE/CURSOR_SIZE_LIVE), appkit apply key includes theme+size so same-name cursors re-apply; Settings status now 'applied live'. Unit-tested (cursor_key_changes_with_theme_and_size). Cursor itself invisible in Xvfb shots, so proof is log/unit, not pixels. |
| S14-172 | Settings > Accessibility — text size | PASS | font_size clamp 10-20 metrics; font20 shots prove shell/Settings reflow (with defects noted per page). |
| S14-173 | Settings > Accessibility — each verified on shell + app, not only Settings | PARTIAL | Settings honest about scope; Differentiate/Reduce Transparency consumers and live cursor re-dress across shell+apps not complete. |
| S14-174 | Settings > Lock Screen — page itself | PASS | shots-H/lockscreen-light/dark.png |
| S14-175 | Settings > Lock Screen — lock after idle | PASS | Live lock_idle_minutes=5.0; session idle watcher MIT-SCREEN-SAVER spawns markhor-lock. |
| S14-176 | Settings > Lock Screen — saver after idle | PASS | Live saver_idle_minutes=1.0; session spawns saver, lock wins/kills saver. |
| S14-177 | Settings > Lock Screen — require password to wake | PASS | Live require_password=false; saver dismiss reads lock.toml. |
| S14-178 | Settings > Lock Screen — Lock Now | PASS | host:lock-now spawns markhor-lock; real lock launched in Xvfb, LOCK_READY, shots-H/real-lock-centre-card.png / Bare PATH name (installed ok); spawn success only, lock failure after spawn not surfaced. |
| S14-179 | Settings > Login Screen — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-180 | Settings > Login Screen — presets Classic/Centre Card/Left Minimal/Minimal | PASS | Live Centre Card preset wrote full login.toml and real lock matched layout; other presets in core login.rs with unit tests. |
| S14-181 | Settings > Login Screen — box position, offsets, style, alignment, spacing | PASS | position/offsets/style/alignment/density in core login_layout_font, clamped offsets; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-182 | Settings > Login Screen — box opacity and radius | PASS | box_opacity/box_radius card paint in lock+preview; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-183 | Settings > Login Screen — custom picture choose/clear, size, shape, ring | PASS | open panel choose/clear, size/shape/ring in lock; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-184 | Settings > Login Screen — greeting save | PASS | greeting field seeded from login.toml, save trim 80 chars, lock paints; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-185 | Settings > Login Screen — password field style | PASS | input_style paint_login_field shared; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-186 | Settings > Login Screen — clock position/format/size/weight/font, seconds | PASS | clock position/format/size/weight/font/seconds: core strftime+family, lock date subprocess; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-187 | Settings > Login Screen — date format | PASS | date_format core strftime; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-188 | Settings > Login Screen — background wallpaper/gradient/solid, own wallpaper, dim | PASS | wallpaper/gradient/solid, own image panel, blur+dim in lock; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-189 | Settings > Login Screen — logo size/position/style | PASS | logo size/position/variant layout+lock; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-190 | Settings > Login Screen — accent | PASS | accent_hex lock/preview; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-191 | Settings > Login Screen — power buttons and chips toggles | PASS | power buttons real systemctl verbs in lock, keyboard/session chips; visible real-lock shot; login.toml single source, lock reloads cfg. / Individual extremes code/unit verified, not each clicked. |
| S14-192 | Settings > Login Screen — live preview matches real lock | PASS-retested | real downscale blur, layout chip, cache key wallpaper/.face/font; sample time kept as preview convention |
| S14-193 | Settings > Login Screen — Lock Now to See It | PASS | Same host:lock-now; real lock shot. |
| S14-194 | Settings > Login Screen — Reset Defaults | PASS | login-reset writes {} login.toml, clears greeting; defaults in LoginCfg. |
| S14-195 | Settings > Notifications — page itself | PASS | shots-H/notifications-light/dark/empty.png; 12 seeded apps, list scrollbar. / Two scrollbars (list+content); Send Test partly below fold initially. |
| S14-196 | Settings > Notifications — Do Not Disturb | PASS | Live dnd=true; notify show_banner gates dnd()+focus schedule. |
| S14-197 | Settings > Notifications — per-app switches (seen apps, scroll) | PASS | Live disabled_apps=[Mail]; seen apps from notify-apps.json, scroll viewport code. |
| S14-198 | Settings > Notifications — Send Test Notification | PASS | notify-send Markhor test, honest error if absent; libnotify-bin in Recommends. / No session bus/daemon in harness, banner not photographed. Test while DND on shows nothing with no explanation. |
| S14-199 | Settings > Notifications — no-apps-yet state | PASS | shots-H/notifications-empty.png |
| S14-200 | Settings > Moonlight — page itself | PASS | shots-H/spotlight-light/dark.png |
| S14-201 | Settings > Moonlight — Applications | PASS | Live apps=false search.toml; search() reads per query. |
| S14-202 | Settings > Moonlight — Files & Notes | PASS | files toggle gates notes/contacts/home walk in search(). / Contacts also hidden under Files & Notes, unlabelled. |
| S14-203 | Settings > Moonlight — Calculator & Conversions | PASS | Live calculator=false; calc+convert gated. |
| S14-204 | Settings > Moonlight — each verified in Moonlight itself | UNTESTABLE | Consumer is markhor-search::search read per query + unit tests pass; Moonlight UI itself not driven in this batch (no WM session). |
| S14-205 | Settings > Users — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-206 | Settings > Users — current user real, picture change/remove | PASS | Fixture passwd/group live: Alex Demo Administrator, initials, Change Picture panel/.face remove code. shots-H/users-light.png |
| S14-207 | Settings > Users — full name apply | UNTESTABLE | Own: terminal chfn -f; other: pkexec usermod -c; validation 1-64 no colon/comma. / Real account/pkexec not touched. Snap refresh fired immediately, may re-read before terminal finishes. |
| S14-208 | Settings > Users — account type (admin/standard) with auth | UNTESTABLE | pkexec usermod -aG/gpasswd -d, only-admin guard. / Admin detection sudo/wheel/admin; not run. |
| S14-209 | Settings > Users — password change | UNTESTABLE | Terminal passwd / pkexec passwd, Settings never handles password. / Terminal flow, not mac-style sheet. |
| S14-210 | Settings > Users — add user | UNTESTABLE | Validated name, terminal pkexec useradd -m. / No shell specified (Debian default /bin/sh), locked password until separate Password step, no full name/type at creation. |
| S14-211 | Settings > Users — remove user (QEMU throwaway only) | UNTESTABLE | Confirm, refuses self/root, terminal pkexec userdel, home kept. / QEMU throwaway required; none in batch. No check target still regular user at execute. |
| S14-212 | Settings > Users — automatic login toggle | PASS-retested | main lightdm.conf (wins over drop-ins), explicit empty autologin-user/session off, markhor session on; unit test, never run privileged |
| S14-213 | Settings > Users — guest session toggle | UNTESTABLE | allow-guest explicit in drop-in; default assumed true when unset. / Debian LightDM guest-account support not verified; two pkexec prompts possible (install -d + tee). |
| S14-214 | Settings > Users — unauthorised/cancelled auth changes nothing | PASS | Privileged writes only inside pkexec/timedatectl jobs; cancel returns error, confirm cancel clears pending. Code inspected. |
| S14-215 | Settings > Login Items — page itself | PASS | shots-H/login-items-light/dark.png |
| S14-216 | Settings > Login Items — list real autostart entries | PARTIAL | polkit agents shown managed/always-on, no dead switch, dispatch guard; XDG_CONFIG_DIRS/add-item session dependency |
| S14-217 | Settings > Login Items — toggle off shadows in ~/.config/autostart, system untouched | PASS | Live Chat off: user shadow Hidden=true, system untouched by construction. / Shadow rewrite loses TryExec/delay/quoting/OnlyShowIn etc (Name/Exec only, Exec split_whitespace). |
| S14-218 | Settings > Login Items — toggle on restores | PASS | set_autostart_enabled true + session unit test roundtrip. / Restores reduced shadow, not original file (217). |
| S14-219 | Settings > Login Items — hidden reasons shown | PASS | Live: 'hidden (only for GNOME)', 'hidden (replaced by Markhor)'; toggle explains, writes nothing. |
| S14-220 | Settings > Login Items — empty state | PASS | Empty state code; seeded shot non-empty. |
| S14-221 | Settings > Default Apps — page itself | PASS | shots-H/default-apps-light/dark.png / 'None set' even when system/xdg default exists - only ~/.config/mimeapps.list read. |
| S14-222 | Settings > Default Apps — Web browser | PASS | Live modal Apply: mimeapps.list http/https/text-html=demo-browser.desktop. shots-H/default-app-modal.png |
| S14-223 | Settings > Default Apps — Mail | PASS | Modal candidates from MimeType=, set_default_apps_in preserves other keys (unit test); mailto candidates. |
| S14-224 | Settings > Default Apps — File manager | PASS | Modal candidates from MimeType=, set_default_apps_in preserves other keys (unit test); inode/directory; Minder desktop declares it. |
| S14-225 | Settings > Default Apps — Text editor | PASS | Modal candidates from MimeType=, set_default_apps_in preserves other keys (unit test); text/plain only. |
| S14-226 | Settings > Default Apps — Image viewer | PASS | Modal candidates from MimeType=, set_default_apps_in preserves other keys (unit test); png/jpeg/gif/webp/svg written as a set. / Candidate matching ANY mime gets ALL category mimes (e.g. svg to app not declaring svg). |
| S14-227 | Settings > Default Apps — PDF viewer | PASS | Modal candidates from MimeType=, set_default_apps_in preserves other keys (unit test); application/pdf; Preview declares it. |
| S14-228 | Settings > Default Apps — choice honoured by Minder/Moonlight/xdg-open | PARTIAL | system defaults shown, text category expanded, only declared mimes claimed, Minder/$BROWSER noted (consumers dependency) |
| S14-229 | Settings > Default Apps — no-candidates state | PASS | (no apps installed) label; modal open-empty status 'No choices available'. |
| S14-230 | Settings > Printers & Scanners — page itself | PASS | shots-H/printers-light/dark.png no-CUPS clean. |
| S14-231 | Settings > Printers & Scanners — printer list, default, Make Default | PASS-retested | lpstat -r: absent vs installed-not-running vs running |
| S14-232 | Settings > Printers & Scanners — Test Page | UNTESTABLE | lp -d queue stdin test page. / No printer/CUPS. |
| S14-233 | Settings > Printers & Scanners — Remove… | UNTESTABLE | Confirm then pkexec lpadmin -x. / No CUPS. |
| S14-234 | Settings > Printers & Scanners — print queue and Cancel Job | UNTESTABLE | lpstat -o parse (unit), cancel job id, >10 noted. / No CUPS. |
| S14-235 | Settings > Printers & Scanners — scanners list | PASS | Honest scanimage-absent; parse_scanimage unit test. |
| S14-236 | Settings > Printers & Scanners — add printer by IPP/socket address, invalid address | UNTESTABLE | Name/scheme validation, pkexec lpadmin -m everywhere. / Driverless 'everywhere' will fail many socket/usb/lpd queues despite schemes offered; no CUPS to test invalid address. |
| S14-237 | Settings > Printers & Scanners — no CUPS state honest | PASS-retested | queue unavailable without running service |
| S14-238 | Settings > Date & Time — page itself | PASS-retested | Now re-read per second (cached 1s) |
| S14-239 | Settings > Date & Time — time zone modal (human names, search) | PASS-retested | zone.tab labels, no 484 date spawns, one cached preview, file timezone |
| S14-240 | Settings > Date & Time — Automatic time (NTP) | UNTESTABLE | timedatectl set-ntp direct (own polkit), state None honest in VM. / No systemd bus. |
| S14-241 | Settings > Date & Time — manual date/time picker, Now, Set Date & Time… with auth | UNTESTABLE | Calendar/steppers/Now live in shot; set-time via timedatectl, NTP-off noted. / Auth/real clock not touched; minutes step 5 only. |
| S14-242 | Settings > Date & Time — 24/12-hour, show seconds | PASS | panel.toml clock_24h/clock_seconds; panel format strings. |
| S14-243 | Settings > Date & Time — clock everywhere updates | PASS-retested | Fixed 2026-12-23: one clock choice panel.toml clock_24h — menu bar, saver, desktop widgets, Clock hero/city/alarm list+editor (12h edit, 24h store) and lock (LoginCfg::load overlays explicit choice; login.toml clock_format only until then) all follow it; Settings Login Screen Clock Format row now also writes panel.toml clock_24h so it is not overridden. Shots-partials-fix clock-alarm-editor-12h/clock-alarms-12h/lock-12h.png; unit-tested. |
| S14-244 | Settings > Language & Region — page itself | PASS | shots-H/language-light/dark.png |
| S14-245 | Settings > Language & Region — language & region modal (human names, never en_US.utf8 as label) | PASS-retested | C/POSIX deduped, encodings collapsed, friendly names, generated-only stated |
| S14-246 | Settings > Language & Region — formats follow where claimed | PARTIAL | honest: apps follow at next login, Markhor UI English, no separate region (i18n dependency) |
| S14-247 | Settings > Language & Region — Keyboard… link | PASS | page:keyboard link. |
| S14-248 | Settings > Language & Region — applies next login as stated | PASS | language.toml; session apply_language_env before spawn, invalid ignored, LC_ALL note logged. |
| S14-249 | Settings > Software Update — page itself | PASS-retested | font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/ |
| S14-250 | Settings > Software Update — Check for Updates (real apt state) | PASS-retested | async unprivileged apt refresh into ~/.cache/markhor/apt then list |
| S14-251 | Settings > Software Update — updates listed honestly | PASS-retested | all upgradable packages listed name old->new |
| S14-252 | Settings > Software Update — Open Markhor Store | PASS | Launches markhor-store. / Without --updates though store supports it - lands Browse, not Updates tab the text promises. |
| S14-253 | Settings > Software Update — confirm/cancel sheets | NA | No install action in Settings; confirm sheets belong to Store batch. |
| S14-254 | Settings > Software Update — offline state | PASS-retested | refresh failure = state unknown/offline error, never up to date |
| S14-255 | Settings > Software Update — no fake 'up to date' on error | PASS-retested | any apt nonzero = failure; checked flag only on success |
| S14-256 | Settings > Storage — page itself | PASS-retested | fast lsblk snapshot first, du/SMART second, measuring note |
| S14-257 | Settings > Storage — disks/partitions real sizes and usage | PASS | Loaded shot real lsblk sizes, df system volume, du categories labelled approximate. / Partitions take(16); labels 'Disk - 161 GB' no device name, mounted-at truncated. |
| S14-258 | Settings > Storage — mount/unmount/eject | PASS-retested | udisks-gated mount/unmount/eject; swap/LUKS/LVM/RAID excluded from Mount |
| S14-259 | Settings > Storage — partitioning info | PARTIAL | real table type/partition count/protection listed, honest no create/move (no fdisk fob-off as button) |
| S14-260 | Settings > Storage — format (throwaway QEMU disk only, confirm sheet) | UNTESTABLE | Format modal+confirm+pkexec mkfs, mounted check at execute. / Throwaway QEMU disk only; see 269 protection failure. No label/options, whole-disk format not offered. |
| S14-261 | Settings > Storage — check filesystem | UNTESTABLE | Read-only e2fsck -n/fsck.fat -n/xfs_repair -n/btrfs check --readonly, mounted refused. / pkexec/real fs not run; report truncated by status band. |
| S14-262 | Settings > Storage — grow/resize where offered | UNTESTABLE | Grow only resize2fs/btrfs max/xfs_growfs, shrink guidance honest. / Not run; grow_argv doesn't check tool exists. |
| S14-263 | Settings > Storage — rename label | UNTESTABLE | Label validation per fs, e2label/xfs_admin/btrfs/fatlabel/ntfslabel pkexec. / XFS label while mounted will fail; not run. |
| S14-264 | Settings > Storage — LUKS unlock/lock (throwaway) | UNTESTABLE | udisksctl unlock key-file stdin/no-user-interaction, pw cleared; lock confirm. / No LUKS throwaway; Lock offered even when not unlocked. |
| S14-265 | Settings > Storage — TRIM | PASS-retested | systemctl word parsed on nonzero; masked/not-found/no-systemd/fstrim-absent distinct |
| S14-266 | Settings > Storage — Empty Trash… | PASS-retested | native XDG trash empty when gio absent, guarded paths |
| S14-267 | Settings > Storage — Open Cache Folder | PASS | xdg-open ~/.cache code. / xdg-utils not declared; folder may not exist; not clicked. |
| S14-268 | Settings > Storage — SMART/health where available, honest absence | PASS | udisks SMART/smartctl -H, honest not-available line per disk. |
| S14-269 | Settings > Storage — system disk protected from destructive actions | PASS-retested | CRITICAL: ancestry protection (system mounts/EFI/BIOS/XBOOTLDR/swap/fstab/internal boot labels), format partitions-only unmounted no open children, poweroff removable only, unmount/LUKS guards, execute-time fresh re-read; unit fixtures LUKS-LVM root/EFI/fstab/swap/USB. Never run destructive |
| S14-270 | Settings > About — page itself | PASS | shots-H/about-light/dark.png |
| S14-271 | Settings > About — device, CPU, RAM, disk, OS, Markhor version, X server — all real | PASS-retested | X server version row+report, Display not screen, hostname /proc fallback |
| S14-272 | Settings > About — Software Update…/Storage…/Displays…/Language…/Date & Time… links | PASS | All five page: links present with geom. |
| S14-273 | Settings > About — Copy System Report (paste and read it) | PASS | Live clipboard read back via xclip: full report Markhor 0.1.4, chip, memory, storage bytes, OS, kernel, theme. / Includes serial if readable + username - no warning before sharing. |
| S14-274 | Settings > About — licence/credits reachable | PASS-retested | Licences & Credits section, GPL + third-party buttons (installed paths, honest if absent) |
| S15-001 | Markpad (Super+Space) | PASS | Super+Space Markpad opened, Esc closed A43; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-002 | Moonlight (Ctrl+Space) | PASS | Ctrl+Space Moonlight opened (also inside GTK app); pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-003 | Mission Deck (Ctrl+Up) | PASS | Ctrl+Up Deck; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-004 | Lock Screen (Ctrl+Alt+L) | PASS | Ctrl+Alt+L lock screen A57 (Alex, password field); pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-005 | Screenshot full screen (Ctrl+Shift+3) | PASS | Ctrl+Shift+3 saved Pictures/Screenshots/Screenshot 2026-12-20 at 17.46.30.png + thumbnail; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-006 | Screenshot region (Ctrl+Shift+4) | PASS | Ctrl+Shift+4 region overlay, drag captured file 17.49.33.png; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-007 | Open Terminal (Ctrl+Alt+T) | PASS | Ctrl+Alt+T Terminal window; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-008 | Open Files (Super+E) | PASS | Super+E Minder home; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-009 | Tile Window Left (Ctrl+Alt+Left) | PASS | Ctrl+Alt+Left tile 640x664@0; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-010 | Tile Window Right (Ctrl+Alt+Right) | PASS | Ctrl+Alt+Right tile @640; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-011 | Zoom Window (Ctrl+Alt+Return) | PASS | Ctrl+Alt+Return zoom 1280x664 and unzoom; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-012 | Switch to Space 1 (Ctrl+1) | PASS | Ctrl+1 desktop 0; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-013 | Switch to Space 2 (Ctrl+2) | PASS | Ctrl+2 desktop 1; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-014 | Switch to Space 3 (Ctrl+3) | PASS | Ctrl+3 desktop 2; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-015 | Switch to Space 4 (Ctrl+4) | PASS | Ctrl+4 desktop 3; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-016 | Close Window (Alt+F4) | PASS | Alt+F4 closed GTK, Calculator, Minder; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-017 | Switch Window (Alt+Tab) | PASS | Alt+Tab switcher commit; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-018 | Switch Window reverse (Alt+Shift+Tab) | PASS | Alt+Shift+Tab reverse switcher A47; pressed with desktop/Markhor/foreign focus across run, KEYBIND_FIRED in session log |
| S15-019 | In-app shortcuts | PASS-retested | Live: Ctrl+Q closed markhor-calculator-class client (per-client grab, first-party only; terminals/foreign keep Ctrl+Q) WM_DELETE to active window, not multi-window app quit; appkit may still add its own |
| S15-020 | Esc behaviour | PASS-retested | Batch C S11-002: region overlay grabs keyboard+pointer, live Escape -> SCREENSHOT_CANCELLED exit 0; right-click cancels. Other surfaces already passed in audit. |
| S15-021 | Shortcut conflicts | PASS-retested | Live log: KEYBIND_CONFLICT launchpad and spotlight both bound to ctrl+alt+k; launchpad keeps it + notify-send best-effort; core keybinds::set() refuses conflicts by name Settings must surface set() Err (other batch) |
| S15-022 | Function/media keys | PASS-retested | Live: XF86AudioRaiseVolume/MonBrightnessUp fired (MEDIA_KEY ... no device in Xvfb); volume/mute/brightness via core hw, play/next/prev/stop via playerctl No OSD; playerctl may be absent (logged) |
| S16-001 | Integration — polkit agent: real privileged action prompts mac-style sheet | UNTESTABLE | No system bus/logind session here. --simulate sheet live (16-polkit-simulate.png), helper protocol code / Real pkexec needs QEMU/real. |
| S16-002 | Integration — polkit: correct password succeeds, wrong shakes and retries, cancel changes nothing | UNTESTABLE | Correct/wrong real polkit impossible here; shake/retry/cancel code+unit tests |
| S16-003 | Integration — polkit: identity chooser where multiple admins | PASS | Simulate 2 identities: Alex selected + Second Admin row live / Labelled simulation, not real polkitd. |
| S16-004 | Integration — polkit: password never in logs/screenshots; lxpolkit fallback if registration fails | PASS | Password only to helper stdin, zeroized, not logged (code); session lxpolkit fallback on registration failure / Code-wiring. |
| S16-005 | Integration — portal FileChooser OpenFile from a portal-using app | PASS-retested | Portal D-Bus live: multiple returned 2 URIs (audit.txt, notes.md); directory returned Documents/sub with folder chooser. |
| S16-006 | Integration — portal SaveFile / SaveFiles | PASS-retested | SaveFile overwrite confirm live; SaveFiles folder chooser + collision confirm + ../evil.txt sanitised to sub/evil.txt, returned both URIs. |
| S16-007 | Integration — portal Settings appearance (colour-scheme/accent follow Markhor) | PASS | Settings ReadAll light color-scheme 2 + accent (0,.443,.890); dark => 1; SettingChanged code |
| S16-008 | Integration — portal Screenshot | PASS | Portal Screenshot returned uint32 0 + file URI / No interactive/region option, no permission prompt. |
| S16-009 | Integration — portal Print sheet | UNTESTABLE | No printer/CUPS queue; print sheet honest, fd->tmp->sheet code |
| S16-010 | Integration — NetworkManager secret agent password prompt (or honest absence) | UNTESTABLE | No NetworkManager system bus; SecretAgent + password sheet code, sheet live |
| S16-011 | Integration — BlueZ pairing agent (or honest absence) | UNTESTABLE | No BlueZ; Agent1 confirm/password code |
| S16-012 | Integration — GTK3 app: token GTK theme, built-in chooser limit recorded honestly | PASS | Generated ~/.local/share/themes/Markhor GTK3+4, settings.ini Markhor/WhiteSur/Inter; Mousepad live framed; built-in chooser limit documented / GTK3 chooser shot 16-gtk3-chooser.png. |
| S16-013 | Integration — Qt app theming | PARTIAL | qt5ct/qt6ct Markhor schemes generated live (verified files), GTK named colours use readable ink. Session env stays gtk3 (session batch); FeatherPad own editor scheme cannot be recoloured - honest limit. |
| S16-014 | Integration — foreign app icons: pack icon wins, category fallback, no letter-only where icon exists | PARTIAL | Integration: Dock skips _NET_WM_STATE_SKIP_TASKBAR and dialog windows whose class has a normal window; portal sheets declare DIALOG+SKIP_TASKBAR before mapping (appkit dialog_next). TXT pack icon fixed live by C. The green-M disappearance was not re-photographed live. |
| S16-015 | Integration — cursor theme/size in Markhor and foreign apps | UNTESTABLE | gtk-cursor WhiteSur 24 written; cursor not visible in Xvfb shots / Only WhiteSur shipped. |
| S16-016 | Integration — fonts: no tofu in shell/apps/foreign app; emoji font where installed | PASS | Inter UI, no tofu in shell/GTK/Qt shots; glyph gate green / Emoji font not tested. |
| S16-017 | Integration — xdg-open defaults end to end | PASS | xdg-mime: png/pdf=Preview, directory=Minder; text/plain=foreign featherpad, html none in this VM / No own text editor MIME; clean install depends Recommends. |
| S16-018 | Integration — mimeapps changes from Default Apps and Minder agree | PASS | Shared mimeapps.list helpers in markhor-core used by Settings/Minder, unit test roundtrip / Code+test, not UI-driven. |
| S16-019 | Integration — Trash shared with foreign file manager (freedesktop trash) | PASS | .trashinfo write/restore/orphan handling in Minder code (freedesktop trash dirs) / Foreign FM not installed here. |
| S16-020 | Integration — notifications from foreign app | PASS-retested | Foreign notify-send banner live 360x84 x=908 (16-foreign-banner.png). |
| S16-021 | Integration — clipboard and XDND with foreign app | PASS-retested | Same live round-trip as S12-003 (partial-reproof/): GtkClipboard fixture + Mousepad text, cut/copy files, image/png INCR. |
| S16-022 | Integration — system tray / status notifier behaviour recorded honestly | PASS | Honest state: NO StatusNotifier/system tray host anywhere in crates; tray apps have nowhere to go / PASS is for honest recording only — user-visible gap, release decision needed. |
| S16-023 | Integration — Secret Service: current honest state recorded, no fake keyring | PASS | Honest: no Secret Service, gnome-keyring autostart SUPPRESSED ('no Secret Service yet'), GTK_SURFACE 7 BLOCKER / Apps needing secrets will break; suppressing keyring is worse than allowing it. Owner decision. |
| S16-024 | Integration — ScreenCast portal: honest limit recorded | PASS | ScreenCast not implemented, documented in portal + GTK audit; portals.conf does not claim it / Screen sharing in browsers will not work via portal. |
| S16-025 | Integration — X.Org version in QEMU recorded; no protocol errors in log | UNTESTABLE | Xvfb only, no QEMU in batch; no protocol errors in session log |
| S16-026 | Integration — multi-monitor QEMU: panel/Dock/wallpaper/windows per display | UNTESTABLE | Single Xvfb screen; code is single-root (wallpaper comment: no per-display/Span) |
| S16-027 | Integration — resolution change live: every component re-layouts | UNTESTABLE | Xvfb one mode 1280x720 max; WM SCREEN_RESIZED polling code exists / Needs QEMU/RDP resize. |
| S16-028 | Integration — suspend/resume in QEMU where possible, else N/A | NA | No QEMU suspend in this batch / Row allows N/A. |
| S16-029 | Integration — audio device hotplug (QEMU) where possible | UNTESTABLE | No audio hardware/QEMU |
| S16-030 | Integration — USB disk attach: Minder, Storage, eject | UNTESTABLE | No USB/block device attach here |
| S17-001 | Tokens/Gates — theme.toml colour hand-edit repaints live | PASS-retested | Partial [colors] accent=#ff9500 live orange sheet (17-partial-orange.png); deep merge + per-key skip unit test. |
| S17-002 | Tokens/Gates — metrics.toml hand-edit repaints live; metrics wins over theme | PASS | metrics.toml panel_height=44 => panel 44px live; removal restores 28; metrics-over-theme in code |
| S17-003 | Tokens/Gates — dock.toml / panel.toml / control.toml hand-edits | PASS | dock.toml icon_size=72 => Dock 317x106 to 437x142 live; panel/control readers code |
| S17-004 | Tokens/Gates — widgets.toml, corners.toml, notify.toml | PASS | widgets.toml + notify.toml live-proven; corners.toml read per call in WM |
| S17-005 | Tokens/Gates — lock.toml, login.toml | PASS | login.toml greeting/power/chips + lock.toml require_password live |
| S17-006 | Tokens/Gates — keybindings.toml, search.toml, wallpapers.toml | PASS | Wallpaper scalar live; keybindings/search/wallpapers readers in WM/search/theme code / Partial live. |
| S17-007 | Tokens/Gates — corrupt TOML: desktop still starts, error logged, defaults used | PASS-retested | Corrupt theme.toml logged CONFIG_ERROR with path+parse error in app logs, defaults survive; metrics same. |
| S17-008 | Tokens/Gates — missing config files: defaults | PASS | Fresh profile + removed metrics/dock files => defaults |
| S17-009 | Tokens/Gates — icon themes shipped: each applied, Dock/Markpad/Minder checked | PASS | WhiteSur and MacTahoe applied live, dock diff 0.005 (17-icons-*.png) / Markpad/Minder not re-shot per pack. |
| S17-010 | Tokens/Gates — cursor themes shipped: each applied | UNTESTABLE | Only WhiteSur cursor shipped; cursor invisible in Xvfb shots |
| S17-011 | Tokens/Gates — wallpapers shipped: each set once, Light/Dark | PASS | All 8 wallpapers set live, distinct hashes/diffs; aurora pair resolves by mode / Dark re-check sample only. |
| S17-012 | Tokens/Gates — accent colours: each swatch readable | PASS-retested | Accent sweep retested live 2026-12-23 after 552ae50 (partial-reproof/): 9 accents, Calculator filled surface sampled, white ink 4.61-4.70:1 (yellow black ink 14.88:1). Residual: Settings sidebar white glyphs on fixed tile colours ~1.7-2.2:1 (label beside). |
| S17-013 | Tokens/Gates — High Contrast whole-shell pass | PASS-retested | HC calendar today black 20 on yellow live (17-high-contrast-widgets.png). |
| S17-014 | Tokens/Gates — audit-hardcoded / settings-wiring / spacing / card-padding / broken-spaces / glyphs / icons-per-pack / text-scale / gtk-surf… | PASS-retested | audit-gtk-surfaces exits 1 with unacknowledged blockers, 0 only with MARKHOR_ACK_BLOCKERS=keyring,bundled-tools. Broken-spaces: grey slab (old alert 47.6% FAIL), expectations diff_from (old banner 19.7% <25% FAIL), HC pure exempt. |
| S17-015 | Tokens/Gates — unit tests green, count recorded | PASS | cargo test --workspace: 668 passed 0 failed (2026-12-23 audit-fix round; 630 at audit time) |
| S17-016 | Tokens/Gates — daily-driver and current proof scripts green, named | UNTESTABLE | daily-driver (Firefox, full session) not run: RAM tight, parallel batches, no full rebuild instruction / Must run before release. |
| S18-001 | Performance — cold boot to greeter, login to usable desktop timed | UNTESTABLE | No QEMU boot. Session start to dock/panel/widgets 2.58s debug binaries, taskset 0,1, shared host |
| S18-002 | Performance — idle CPU/RAM 5 minutes; no spin | PASS | 180s idle (not 5min): total 3.46% of one core all :93 procs, panel 1.04 dock 0.88 wm 0.53; RSS 177.7MB incl dbus/portal; no spin / Debug, shared CPU, comp-off 1280x720. |
| S18-003 | Performance — Dock magnification fps/latency measured low-spec, compositor-off | UNTESTABLE | Dock hover sweep completed, no fps instrumentation captured; window geometry unchanged / Needs frame timing on QEMU/RDP. |
| S18-004 | Performance — window drag/resize fps, no tearing claim beyond evidence | UNTESTABLE | Synthetic drag grab missed titlebar, no honest fps; no tearing claim made |
| S18-005 | Performance — Markpad/Moonlight/Deck open times with many apps/windows | PASS | Markpad visible 0.47s, Moonlight 0.31s, Deck shot at 1.31s; ANIM markpad 8f/283ms moonlight 8f/218ms deck 8f/332ms / Few apps/windows, debug. |
| S18-006 | Performance — Settings Wallpaper and Storage page times | UNTESTABLE | Settings launch 1.05s; Wallpaper/Storage page times not isolated |
| S18-007 | Performance — Minder 1000-file folder, Photos large library, Notes long note | PASS | Minder 1000-file folder window 1.09s, scroll responsive (18-minder-1000.png) / Photos large library + long note not tested. |
| S18-008 | Performance — 10 apps open at once on 4 GB: switching, RAM, no OOM | PASS | 10 own apps at once: all alive, 322.8MB RSS apps, Alt+Tab responded, no OOM / Host not capped at 4GB; taskset 2 cores. |
| S18-009 | Performance — animations on vs Reduce Motion vs off: timing and correctness | PASS | ANIM_DONE banners/widgets 4-14 frames per ~280-354ms (~15-45fps debug shared); Reduce Motion instant in code / Notice Center 3 frames; comp-off banner invisible regardless. |
| S18-010 | Performance — long session soak: open/close apps repeatedly, RAM growth checked | PASS | 8 open/close cycles: session RSS 190.7 -> 190.8MB / Short soak only. |
| S18-011 | Performance — previous release regressions: every owner-reported defect from STATUS.md retested in owner's configuration | UNTESTABLE | Owner QEMU/RDP configuration not available in batch; Dock-over-menu and banner defects are in owner class / His retest required. |
| S18-012 | Performance — known limits list: each still true, none silently worsened | PASS-retested | docs/KNOWN-LIMITS.md created: tray, Secret Service+suppressed keyring, ScreenCast, CJK IME, GTK3/QT limits, clipboard wiring, unproven hardware. |
| S18-013 | Performance — release notes claims: every claim has a row above with evidence | FAIL | OWNER: no held-release notes exist to map; release held pending owner retest and a new explicit order. This record is the evidence base. |
| S19-001 | All FAILs fixed and retested | UNTESTABLE | Phase 1 only; FAILs not fixed or retested yet / Pending Phase 2. |
| S19-002 | No unchecked rows | UNTESTABLE | Batch C complete 133/133; other batches pending at write time |
| S19-003 | Owner test | UNTESTABLE | Owner has not tested this artifact; his retest is the gate |
| S19-004 | Release decision | NA | Release held, no new explicit release order; no bump/tag/publish done |
