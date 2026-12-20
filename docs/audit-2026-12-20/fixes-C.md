# Audit FIX batch C — 2026-12-20

36 FAILs: {'FIXED': 28, 'PARTIAL': 7, 'OWNER': 1}. No commit, no bump, no release.

Conditions: Xvfb :93 1280x720 compositor off, demo Alex, debug binaries, manual wm/panel/dock/notify/widgets (not full session, other batches mid-edit), shared host. Not QEMU/RDP/hardware proof.

Tests: CARGO_BUILD_JOBS=1: appkit 52, theme 32, screenshot 12, widgets 12, notify 7, portal 5, polkit-agent 8, lock/saver compile (0 tests). Package syntax ok.

## Root causes worth remembering

- Invisible banners: clipped comp-off slide exposes were swallowed, retained scene presented 0 px, and the settled final frame was never drawn (also the x drift).
- Dock over saver/menus: the Dock already slots below `_NET_WM_STATE_ABOVE` and unmaps for `_MARKHOR_LOCK`; saver/menus/banners never set either signal.
- Window screenshot: own fullscreen overlay was the topmost window. Escape: overlay never grabbed keyboard.
- Grey sheets: 860x600 host for every sheet, plus WM saved-per-app geometry restoring the colour sheet's 343px onto the 181px password sheet — sheets now declare explicit geometry.
- Partial theme: serde failed the whole file on a partial `[colors]`; now deep merge per key with logged skips.
- Lock debug flag logged the typed password — removed entirely.

## Rows

- **S8-001 FIXED** — Live Xvfb :93 comp-off: banner 360x124 at x=908 settled, 94.9% of rect changed vs baseline, text/buttons inspected in shots-C-fixes/08-banner-actions.png. Root: clipped slide exposes swallowed + scene present 0px + settled final frame never drawn.
- **S8-002 FIXED** — Action buttons (Snooze/Later) painted; click logged BANNER_ACTION id=1 key=snooze and emits ActionInvoked; default whole-banner action wired. actions capability advertised.
- **S8-003 FIXED** — 5 banners stacked live, all x=908 exact, y 40/134/255/376/497, shots-C-fixes/08-stacked.png.
- **S8-004 FIXED** — Urgency parsed; critical expire 0 still present after 7s (99.2% rect diff); low 4s/normal 5s/critical never by default; markup stripped (<b>Bold stripped</b> shown plain), body-markup no longer advertised. Unit urgency_actions_markup.
- **S8-010 FIXED** — Banner path fixed live; libnotify-bin moved Recommends->Depends in scripts/package.sh. Settings button itself is settings batch.
- **S8-011 FIXED** — BANNER_HELD reason=lock during saver live; reason=fullscreen with fullscreen active window (state set via xprop, fixture); Mission Deck window-name hold in code, not live-opened. Critical breaks DND/fullscreen, never lock.
- **S9-008 FIXED** — All 5 widgets live at 1280x720: Weather present, UpNext in second column x=752; unit all_five_fit_720p_in_columns. shots-C-fixes/09-all5-720.png
- **S10-004 FIXED** — Caps Lock badge live in password pill (10-lock-caps.png), toggles off; query_pointer mask per key+second. Also removed MARKHOR_LOCK_DEBUG password/character logging.
- **S10-010 FIXED** — Saver sets _MARKHOR_LOCK + ABOVE before map, re-raises; live topmost, Dock unmapped (10-saver.png, xwininfo).
- **S11-002 FIXED** — Region overlay grabs keyboard+pointer; live Escape -> SCREENSHOT_CANCELLED exit 0; right-click cancels.
- **S11-003 FIXED** — Own overlay/desktop/compositor excluded; live window capture 368x540 exact Calculator frame, not 1280x720.
- **S11-004 FIXED** — Same window_at path as S11-003; chooser Window mode uses select_and_save window mode (code), CLI window mode live-proven.
- **S11-006 FIXED** — xclip in Depends; live clipboard TARGETS image/png after --copy.
- **S11-014 FIXED** — Atomic create_new + ' 2' suffix; live parallel same-second 300x200 and 111x77 both survive; unit test.
- **S12-001 PARTIAL** — Appkit menus set _NET_WM_STATE_ABOVE + POPUP_MENU (Dock restack slots below ABOVE); Cmd+ labels normalised to Ctrl+. Live context-menu-over-Dock not captured (Calculator has no menu); needs files-batch retest.
- **S12-003 PARTIAL** — Appkit Clipboard::set_files/get_files serve+read text/uri-list and x-special/gnome-copied-files with cut flag. Minder (files batch) has NOT wired it yet - checked grep, no callers outside appkit.
- **S12-005 FIXED** — Hidden button + Ctrl+H live (.secret.txt shown, search empty), pack TXT icon not letter tile (12-panel-multiple.png). Unit test.
- **S12-006 FIXED** — Save existing shows 'audit.txt already exists' Cancel/Replace live (16-save-overwrite.png); Esc backs to panel, Enter replaces.
- **S12-007 FIXED** — Alert exact 400x137 standalone, no grey slab (12-sheet-alert.png). Explicit-geometry flag stops WM saved-size restore.
- **S12-008 FIXED** — Colour exact 400x343 standalone.
- **S12-009 FIXED** — Print 540x263; 'No printers found. Add one in Settings > Printers & Scanners.' fully visible (12-sheet-print.png).
- **S12-010 FIXED** — Password exact 400x181 standalone (was stretched 343 by WM geometry restore before explicit flag).
- **S12-013 PARTIAL** — Dead keys/AltGr/Latin-1/Unicode keysyms + TextEdit undo/redo/word ops unit-tested. CJK IBus/XIM preedit REMAINING; hosts must route Ctrl+arrows where they do not yet.
- **S16-005 FIXED** — Portal D-Bus live: multiple returned 2 URIs (audit.txt, notes.md); directory returned Documents/sub with folder chooser.
- **S16-006 FIXED** — SaveFile overwrite confirm live; SaveFiles folder chooser + collision confirm + ../evil.txt sanitised to sub/evil.txt, returned both URIs.
- **S16-013 PARTIAL** — qt5ct/qt6ct Markhor schemes generated live (verified files), GTK named colours use readable ink. Session env stays gtk3 (session batch); FeatherPad own editor scheme cannot be recoloured - honest limit.
- **S16-014 PARTIAL** — TXT pack icon fixed live; markhor-portal.desktop added (NoDisplay, markhor-files icon) BUT core app scan drops NoDisplay and Dock ignores skip-taskbar, so green M tile still seen live. Dock/core batch must match NoDisplay for icons or skip dialogs.
- **S16-020 FIXED** — Foreign notify-send banner live 360x84 x=908 (16-foreign-banner.png).
- **S16-021 PARTIAL** — Same as S12-003: appkit done, Minder wiring pending files batch.
- **S17-001 FIXED** — Partial [colors] accent=#ff9500 live orange sheet (17-partial-orange.png); deep merge + per-key skip unit test.
- **S17-007 FIXED** — Corrupt theme.toml logged CONFIG_ERROR with path+parse error in app logs, defaults survive; metrics same.
- **S17-012 PARTIAL** — readable_on/on_accent >=4.5:1 all accents unit-tested; appkit/GTK/widgets/notify fixed, black-on-orange live. Non-assigned apps still hard-code white (Calculator = white on orange/yellow seen live) - app batches must adopt on_accent().
- **S17-013 FIXED** — HC calendar today black 20 on yellow live (17-high-contrast-widgets.png).
- **S17-014 FIXED** — audit-gtk-surfaces exits 1 with unacknowledged blockers, 0 only with MARKHOR_ACK_BLOCKERS=keyring,bundled-tools. Broken-spaces: grey slab (old alert 47.6% FAIL), expectations diff_from (old banner 19.7% <25% FAIL), HC pure exempt.
- **S18-012 FIXED** — docs/KNOWN-LIMITS.md created: tray, Secret Service+suppressed keyring, ScreenCast, CJK IME, GTK3/QT limits, clipboard wiring, unproven hardware.
- **S18-013 OWNER** — No held-release notes exist to map; release held, needs full audit pass + owner retest + new explicit order. This file maps batch C claims to evidence only.

## Coordination / honest remaining

- FILES batch: wire Minder copy/cut to Clipboard::set_files and paste to get_files (S12-003/S16-021); retest context menu over Dock (S12-001).
- APP batches: replace white-on-accent with t.colors.on_accent()/on_selection() (S17-012; Calculator visible example).
- DOCK/CORE: match NoDisplay desktop entries for window icons or honour dialog/skip-taskbar (S16-014 M tile).
- SESSION: Qt env decision stays yours; batch C recommends gtk3 default + generated qt5ct/qt6ct schemes.
- SETTINGS: batch C owns scripts/package.sh deps. Depends += xclip libnotify-bin xinput x11-xkb-utils curl xdg-utils libglib2.0-bin fontconfig xfce4-terminal xfconf; Recommends += udisks2 network-manager bluez pulseaudio-utils alsa-utils playerctl cups-client zip unzip file power-profiles-daemon.
- OWNER/REMAINING: StatusNotifier tray, own Secret Service (gnome-keyring suppressed - decide), ScreenCast/PipeWire, CJK IME, release notes/sign-off.

Screenshots: `shots-C-fixes/` (demo Alex only). Known limits: `docs/KNOWN-LIMITS.md`.
