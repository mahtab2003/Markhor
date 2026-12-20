# Batch A — S0 setup, S1 install/session, S2 WM, S3 Mission Deck/Places, S15 shortcuts

**124 rows: 93 PASS, 21 FAIL, 10 UNTESTABLE, 0 NA.** Full rows in `batch-A.json`.

Artifact: `markhor_0.1.4_amd64.deb`, 28,430,188 bytes, SHA-256
`5d5479de102348fc7b2a8800b91063110b55018d997472c0ddeb5082b9c0dd5b`, built
2026-12-19 14:45 UTC at HEAD `187ab40`. Unpacked and run live: Xvfb `:91`,
`taskset -c 0,1`, fresh demo Alex profile in `/tmp`, compositor-off primary
(one compositor-on run), 1280×720 / 1920×1080 / 1366×768 / 1024×600, custom
Xlib + real GTK3 test clients, existing XDND proof sources. 115 screenshots in
`shots-A/`, ~20 inspected by eye. Existing unit binaries: markhor-core 52,
markhor-wm 14, markhor-session 15 passed (binaries from 2026-12-19 14:22–14:37,
just before HEAD). No product code edited. QEMU 4GB impossible (555MB RAM
available at start) — those rows are UNTESTABLE, never PASS.

Good, proved live: login 2.1s, idle 2.0% of one core / ~132MB components,
all traffic lights, all 8 resize zones exact, min-size, click-replay focus,
reserve-space live relayout, 3 minimise effects, switcher (1/2/11/minimised/
other-Place, Esc), hot corners, keybind live reload, Num/CapsLock, XDND
copy/move/INCR-300, crash restart of panel/dock/notify/launcher/widgets,
plugins, alarm watcher, autostart hidden, display/keyboard/bell at login,
legacy nxdesk migration, per-Place wallpaper, resolution change without
black bands, comp-on Deck with real thumbnails, logout clean, no panics.

## Failures (21)

### High
1. **S1-010 WM crash loses all apps** (markhor-wm). Supervisor restarts WM <5s
   but existing clients are never re-adopted: processes alive, windows
   invisible, focus empty. Root cause guess: no existing-window scan/adoption
   on WM start (only MapRequest handling). Fix: query tree at startup, manage
   mapped non-override windows, restore desktop/state from EWMH props.
2. **S3-002 Mission Deck has no thumbnails compositor-off** (markhor-wm).
   Flat grey, icon/letter tiles (`A21/A33`); comp-on is excellent (`A83`).
   Comp-off is the RDP/weak-hardware primary mode. Cause: `snapshot_overlay`
   returns None without overlay. Fix: comp-off snapshot via GetImage on root/
   frames before mapping Deck.
3. **S3-005 Deck 10+ windows overflow** (markhor-wm). Fixed 300×200, 3 cols:
   11 windows at 1280×720 = 6 full tiles, rest clipped/off-screen (`A34`).
   Fix: scale tile size/cols to fit count+screen.
4. **S15-020 Region screenshot Esc does not cancel** (markhor-screenshot).
   Proved twice; dim snapshot overlay stayed over the desktop for minutes and
   contaminated later views. Handler exists (`main.rs:1542`) but overlay never
   grabs keyboard/takes focus. Fix: grab keyboard (and pointer) for capture.
5. **S1-014 Idle lock/saver can be blocked forever** (markhor-session).
   `proc_running()` scans global `/proc` comm (`main.rs:152`) including
   zombies and other seats; one zombie `markhor-lock` blocks both idle lock
   and saver. Fix: track own children + check state/uid/display, ignore zombies.
6. **S1-017 Log Out… has no confirmation** (markhor-panel:1621). Ellipsis
   promises a dialog; one click logs out instantly, unsaved work at risk.
7. **S2-030 No desktop icons at all** (markhor-wm). Seeded Desktop files,
   New File and XDND drops are invisible on the desktop; code says "by design"
   (`main.rs:1569`) but the owner checklist/macOS parity expects show/select/
   open/drag. Needs owner decision or an icon layer.

### Medium
8. **S2-010 Fullscreen is not fullscreen** (markhor-wm). Titlebar+traffic
   lights remain, Dock sliver visible, client 692 not 720 (`A13`); foreign
   `_NET_WM_STATE_FULLSCREEN` at map ignored. Fix: drop frame strip, cover
   panel/Dock, honour initial state.
9. **S2-015 No untile** (markhor-wm:4826). Re-tile/tile-none/drag all fail;
   dragging a tiled window moves a 640×664 window mostly off-screen. Each tile
   overwrites saved geometry. Fix: tiled flag, restore on re-tile/drag.
10. **S2-017 Dialogs lost behind parent** (markhor-wm). Clicking parent raises
    it above its transient dialog. Fix: transient stacking group.
11. **S2-018 Always-on-top cleared** (markhor-wm). Framed client's
    `_NET_WM_STATE_ABOVE` is wiped at manage; utility = normal. Shell
    override-redirect above works. Fix: preserve/honour client state.
12. **S0-010 / S3-016 Largest text (20pt) breaks shell** (wm/widgets/settings).
    Titlebar title overflows 28px bar, calendar numbers run together, dates
    truncated, Deck pill labels overflow (`A75/A76`). Fix: scale titlebar/pill/
    widget geometry with font, or cap shell font honestly.
13. **S3-003 Deck shows current Place only** (markhor-wm:4123). No cross-Place
    window activation.
14. **S1-018 Places count not persisted** (markhor-wm:5059 `desktops: 4`).
    Added Place lost on relogin (windows/wallpaper overrides may then mismatch).
15. **S15-022 No media/brightness keys** (markhor-wm/core). No XF86Audio/
    MonBrightness grabs anywhere.
16. **S1-011 Autostart quoted Exec broken** (markhor-session). `Exec=/bin/sh -c
    "…"` → unterminated quoted string; naive split. Simple/Hidden work.

### Low
17. **S2-020 EWMH incomplete** (markhor-wm). No `_NET_SUPPORTING_WM_CHECK`
    (wmctrl -m fails), no desktop geometry/viewport, workarea one desktop.
18. **S1-023 markhorctl WM IPC always ok** (markhor-ipc/wm). `wm boguscmd` and
    unknown `wm show-desktop` return `ok:true queued:true` rc0.
19. **S15-019 No standard quit shortcut** (markhor-appkit). Ctrl+Q does nothing
    in Calculator (keyboard input itself works, 7+8=15).
20. **S15-021 Shortcut conflict silent** (settings/core). Two actions on one
    binding: one silently wins, no warning.
21. (S0-010 and S3-016 counted as two rows in item 12.)

Other notes: saved geometry keyed by WM_CLASS overrides a new window's
requested size and is shared by same-class windows; WM overwrites client
background pixel with surface colour; portal+launcher each took one unexplained
SIGTERM mid-run and were restarted; `.deb` has no dbus/DM dependency and
greeter/xrdp configs are opt-in and admitted untested; Calculator menus
sometimes appear a beat after the window (A82 shows Window only).

## Untestable (10)
S0-002 QEMU 2vCPU/4GB, S0-011 true offline, S0-012 live network fetch,
S1-001 fresh Debian/Ubuntu install, S1-002 .deb upgrade, S1-003 uninstall,
S1-005 LightDM greeter, S1-006 xrdp login, S2-043 Firefox/Qt/Electron
(GTK3/Xlib live-passed), S3-017 QEMU Deck timing (Xvfb 2-core: open 0.58s,
close 0.31s). All still owed before a release gate can pass.
