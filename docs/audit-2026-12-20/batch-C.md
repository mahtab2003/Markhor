# Markhor full audit batch C — 2026-12-20 (Phase 1, audit only)

HEAD 187ab40, sections 8,9,10,11,12,16,17,18,19 — **133 rows: 68 PASS / 36 FAIL / 26 UNTESTABLE / 3 NA**. No product edits, no release/bump.

Conditions: real Xvfb :93 1280x720 (lock small-test :94 800x480), demo Alex in /tmp/mkC, compositor OFF, taskset 0,1, **existing target/debug binaries** (no source newer than binaries; cargo test needed no recompile), shared host with parallel audit batches — performance numbers are debug/shared, NOT QEMU 2-core/4GB or RDP. Screenshots in `shots-C/` (sample inspected). Hardware/QEMU/polkit/NM/BlueZ/printer rows are UNTESTABLE, never PASS from code. Simulated/code-wiring evidence is labelled per row.

## Blockers / worst failures
1. **Notification banners invisible compositor-off** (S8-001/003/010/020): window exists, content never painted, smeared widget slivers. Notice Center works.
2. **Window screenshot always full screen** (S11-003): `window_at` does not exclude its own overlay. **Region Esc dead** (S11-002), **same-second shots overwrite** (S11-014), xclip missing from package deps (S11-006).
3. **File clipboard is private JSON** (S12-003/S16-021): foreign apps cannot paste Minder files.
4. **Portal sheets in huge grey windows; no overwrite confirmation; multiple/directory/SaveFiles wrong** (S12-006..010, S16-005/006).
5. **Dock over screen saver and over context menus** (S10-010, S12-001).
6. **Partial theme.toml [colors] silently ignored; corrupt TOML never logged; 4/6 accents fail contrast** (S17-001/007/012).
7. Urgency/actions/markup unimplemented (S8-002/004), Weather widget silently dropped at 720p (S9-008), no Caps Lock indicator (S10-004), no IME/dead keys (S12-013), no hidden-files toggle in open panel (S12-005).
8. Honest-but-painful gaps: no tray, no Secret Service (gnome-keyring suppressed), no ScreenCast (S16-022..024, PASS only as honest recording).

Good: widgets, Notice Center/DND, lock grab/wrong-password, annotate, XDND to desktop, portal Settings/Screenshot/basic OpenFile, token live reload, 630 unit tests, idle 3.46% one core / 177.7MB (180s), 10 apps 322.8MB.

Sign-off (S19): not possible — fixes, other batches, owner test and a new release order are all pending.

## Rows
| ID | Verdict | Evidence | Notes |
|---|---|---|---|
| S8-001 | FAIL | LIVE gdbus Notify AuditApp: window 360x84+908+40 exists, shots-C/08-banner.png + 08-banner-t5.png show NO banner text/card compositor-off — smeared shifted widget slivers only, still broken 5s after | BLOCKER. Entrance slide moves window, retained scene never repaints content comp-off (notify draw_banner). Daemon/history work, visible banner does not. |
| S8-002 | FAIL | Expiry live (diff vs base 0.0 after 9s), click dismiss live; actions ['default','Open','snooze','Snooze'] produced no buttons; code _actions ignored, caps=[body,body-markup,icon-static,persistence] | No action buttons/ActionInvoked. Capability list honestly omits actions, row still unmet. |
| S8-003 | FAIL | 5 banners: 5 windows stacked y=40..481, long body height clamped 149; shots-C/08-stacked5.png all smeared/invisible, x drifts 908/916/918/920/922 | Same root as S8-001; geometry/bounding correct. |
| S8-004 | FAIL | Critical urgency=2 expire=0: gone by 6s (diff 0.0); _hints ignored, expire_ms<=0=>5000; DND suppresses all; '<b>' shown literally in Notice Center despite body-markup cap | Urgency, never-expire and markup all unimplemented/misadvertised. |
| S8-005 | PASS | dnd=true: no banner window diff (0.0), DndApp present in history + Notice Center shots-C/08-center.png | Focus schedule code also read. |
| S8-006 | PASS | disabled_apps=[MutedApp]: no banner, absent from notifications.json |  |
| S8-007 | PASS | markhorctl notify center {ok:true}; shots-C/08-center.png newest-first correct app/summary/body/time | Clock click code-wiring only (panel). |
| S8-008 | PASS | Wheel scroll live shots-C/08-center-scrolled.png; Clear All visible; markhorctl clear => notifications.json [] | Thumb drag code-wiring (center_scrollbar shared geometry), not drag-proven. |
| S8-009 | PASS | History in ~/.local/share/markhor/notifications.json, load_history on start; Privacy clear action in Settings code | Full relogin not done in batch; file+loader evidence labelled. |
| S8-010 | FAIL | Settings notif-test spawns notify-send (libnotify-bin only Recommends in package.sh); resulting banner invisible comp-off per S8-001 | Honest error if notify-send missing. |
| S8-011 | FAIL | Lock: banner window BELOW lock, no content leak shots-C/10-lock-notification.png. No fullscreen/Mission Deck suppression in notify code at all | Lock pass, fullscreen/Deck unhandled. |
| S8-012 | NA | Notice Center shows history only, no widgets (08-center.png) | Row is 'if shown'. |
| S8-013 | PASS | Owns org.freedesktop.Notifications (:1.15), GetServerInformation Markhor 0.1.4/1.2; external gdbus Notify recorded | Visible banner defect is S8-001. |
| S9-001 | PASS | enabled=false => zero widget windows; true restores live, shots-C/09-off.png |  |
| S9-002 | PASS | 17:35 Sunday 20 December correct, updated across shots |  |
| S9-003 | PASS | December 2026, 20 marked, shots-C/00-desktop.png |  |
| S9-004 | PASS | Seeded weather-Lahore cache => 22° Lahore Partly cloudy just now (09-data-cards.png); unconfigured empty card exists (09-weather-empty.png, WEATHER_WIDGET empty=1) |  |
| S9-005 | PASS | reminders.json: 2 due today shown, done/future excluded |  |
| S9-006 | PASS | calendar.json next = Design review Tomorrow 09:30 | Recurring events not handled in next_event code (date/start only) — note. |
| S9-007 | PASS | Each selection via widgets.toml live; Settings switches wiring audit green | Hand-edit order is respected (reversed test), Settings writes canonical set. |
| S9-008 | FAIL | All five at 1280x720: WIDGETS_CLAMPED shown=4 of 5, Weather silently dropped (log only), shots-C/09-all5-with-weather.png | No clipping, but enabled card vanishes with no user notice. Designed drop order in code. |
| S9-009 | PASS | Calculator moved over cards stacks above (xwininfo + 09-window-above.png); desktop clicks worked |  |
| S9-010 | PASS | Multiple widgets.toml hand-edits rebuilt live ~1-2s |  |
| S9-011 | PASS | IPC hide=>[], config change while hidden clears hide, toggle/show correct |  |
| S9-012 | PASS | Long reminder/event ellipsised inside cards (09-data-cards.png) |  |
| S9-013 | PASS | Light + Dark readable over Highlands (09-dark.png) | Busy-wallpaper sample only. |
| S10-001 | PASS | Ctrl+Alt+L live locked; panel menu, hot corners (corners.toml), Settings Lock Now code-wiring |  |
| S10-002 | UNTESTABLE | Demo Alex is not a system account; no credentials created. PAM FFI + unix_chkpwd fallback in code, no test passwords | Needs QEMU/real user. Never PASS from code. |
| S10-003 | PASS | Wrong password: 'Incorrect password — try again', field cleared, no unlock (10-lock-wrong-t9.png); typed value absent from logs (grep) | Message took >5s for unknown user (PAM faildelay); shake not frame-proven. |
| S10-004 | FAIL | Empty Enter no unlock; 80-char masked bounded (10-lock-long.png); Caps_Lock shot identical diff 0.0 — no Caps Lock indicator, no caps code in lock |  |
| S10-005 | PASS | Alt+Tab/Super/Ctrl+Alt+T/Esc during lock: lock remained topmost only surface | Keyboard+pointer grab. |
| S10-006 | PASS | Clock/date correct; login.toml greeting 'Welcome back, Alex' shown (10-lock-configured.png) | Greeting/name spacing very tight. |
| S10-007 | PASS | Blurred wallpaper file only; windows/widgets not visible in lock shots |  |
| S10-008 | PASS | show_power/keyboard/session => Sleep/Restart/Shut Down + US/Markhor chips (10-lock-configured.png) | Power buttons not clicked (would act on host). |
| S10-009 | UNTESTABLE | lock_idle_minutes=0.1 did not fire: proc_running('markhor-lock') is global, parallel batch lock on another display blocked it; require_password=false saver path tested | Real defect note: idle check not display/session scoped. Retest alone/QEMU. |
| S10-010 | FAIL | Saver clock + Ken Burns diff 0.0222 over 3s, input dismisses; BUT Dock drawn OVER saver shots-C/10-saver.png | Dock re-raises above saver. |
| S10-011 | PASS | require_password=true saver input => lock; false => straight back, exit 0 |  |
| S10-012 | PASS | Settings Preview spawns markhor-saver (code); saver itself live-proven | Dock-over-saver is S10-010. |
| S10-013 | PASS | 800x480 + font_size 17: no clipping shots-C/10-lock-800x480-large-text.png |  |
| S10-014 | PASS | Notification during lock below lock window, no content visible | Alarms not separately fired. |
| S10-015 | UNTESTABLE | No correct-password unlock possible here (S10-002) |  |
| S11-001 | PASS | Ctrl+Shift+3 live saved file; --full 1280x720 in 0.5s |  |
| S11-002 | FAIL | Drag region 300x200 correct; tiny 4x3 rect saved; Escape did NOT cancel (proc alive, no SCREENSHOT_CANCELLED, twice) | Overlay is override-redirect, never focused/grabbed, KeyPress not delivered. |
| S11-003 | FAIL | --window click on Calculator saved 1280x720 full screen. window_at() walks root children top-down and does not exclude its own fullscreen overlay | BLOCKER, always full screen. |
| S11-004 | FAIL | Chooser shows Full/Region/Window, timer, copy, thumbnail, folder (11-chooser.png); Window mode broken per S11-003 |  |
| S11-005 | PASS | --delay 5 took 5.49s; 0/10 options round-trip | 10s not waited out. |
| S11-006 | FAIL | Copy works here (xclip image/png 133253 bytes, PNG magic) but xclip is in neither Depends nor Recommends (package.sh); clean install copy silently fails. Folder field present |  |
| S11-007 | PASS | Thumbnail 220x160 bottom-right 'Click to annotate' (11-thumbnail.png); --no-thumb works | Thumbnail click not separately driven; annotate direct-proven. |
| S11-008 | PASS | Pen/highlight/rectangle/arrow/text all drawn, log ops 1-5, 11-annotated.png | Text very small at 51% zoom. |
| S11-009 | PASS | Red/blue/green/black used; undo count 5->4, redo 4->5 |  |
| S11-010 | PASS | Save wrote 800x500 annotated PNG; Done closed; Copy code = xclip path | xclip dep defect S11-006. |
| S11-011 | PASS | --set-delay 10 / options / reset persisted in screenshot.toml |  |
| S11-012 | UNTESTABLE | Compositor-off capture correct incl Dock/widgets; compositor-on not run in this batch |  |
| S11-013 | UNTESTABLE | Xvfb single 1280x720 mode, no scaling |  |
| S11-014 | FAIL | Same-second captures OVERWRITE: 400x250 region replaced by 4x3 same timestamp name; full shots likewise. save_surface has no uniquifier | Name sane, opens as PNG; data loss. |
| S12-001 | FAIL | Submenus (Open With/Tags), disabled, keyboard Down, right-edge flip live; BUT Dock covers bottom menu item 'Move to Trash' (12-minder-ctx.png); shortcuts labelled Cmd+T/Cmd+W on Linux | Long-menu scroll code+unit tests. |
| S12-002 | PASS | Notes ctx Undo/Cut/Copy/Paste/Select All/Format submenu; Ctrl+A/C/V live; edit actions in apps | Sample, not every field type. |
| S12-003 | FAIL | Text both ways live (xclip read 'ClipTest Alpha Bravo'; foreign ForeignPasteXYZ pasted). Files: Ctrl+C in Minder writes private files-clipboard.json, X CLIPBOARD unchanged — foreign apps cannot paste files, Minder cannot paste foreign uri-list. Image only via xclip |  |
| S12-004 | PASS | Minder->desktop XDND live: text/uri-list, accept, drop, move success, folder moved; uri-list/gnome/INCR code+tests | Foreign-app drag and cancel not live-driven. |
| S12-005 | FAIL | Browse/search ('No matches'), Grid/List, Cancel live; NO hidden-files toggle — Ctrl+H typed 'h' into search; TXT letter tile instead of icon |  |
| S12-006 | FAIL | Save panel with existing audit.txt + Enter returned path immediately, NO overwrite confirmation | New Folder/name present. |
| S12-007 | FAIL | Alert Esc cancels, buttons correct; sheet hosted in huge grey 860x572 window (12-sheet-alert.png) | Broken grey space, all portal sheets. |
| S12-008 | FAIL | Swatches/sliders/hex, invalid hex rejected in code, Esc cancel; same grey host window |  |
| S12-009 | FAIL | No printer honest + copies/pages, Print disabled; grey host and no-printer line truncated 'Settings > Printers ...' | Real printer UNTESTABLE. |
| S12-010 | FAIL | Masked dots + Show toggle + Esc cancel (12-sheet-password-masked.png); grey host window |  |
| S12-011 | PASS | --about-app Notes/Minder/Screenshot windows live | Sample of 3, not all apps. |
| S12-012 | PASS | Wheel scroll live (Minder 1000, Notice Center); thumb/track/visibility token code across apps | Track-click not frame-proven. |
| S12-013 | FAIL | Selection/undo/redo in Notes; no IME, dead keys explicitly dropped in appkit decode, shared TextEdit has no undo/word ops | Accented/CJK input impossible in own apps. |
| S12-014 | PASS | Tab moved focus with visible ring (12-notes-tab2.png); focus_order/ring code, AUDIT_FOCUS apps=18 | Search field kept ring too (double ring). Shift+Tab not proven. |
| S12-015 | PASS | No tofu/emoji icons in ~70 shots; AUDIT_GLYPHS_OK refs=39; Dock/Photos tooltips code | Letter tiles noted S16-014. |
| S16-001 | UNTESTABLE | No system bus/logind session here. --simulate sheet live (16-polkit-simulate.png), helper protocol code | Real pkexec needs QEMU/real. |
| S16-002 | UNTESTABLE | Correct/wrong real polkit impossible here; shake/retry/cancel code+unit tests |  |
| S16-003 | PASS | Simulate 2 identities: Alex selected + Second Admin row live | Labelled simulation, not real polkitd. |
| S16-004 | PASS | Password only to helper stdin, zeroized, not logged (code); session lxpolkit fallback on registration failure | Code-wiring. |
| S16-005 | FAIL | Impl OpenFile live returned file URI; BUT multiple and directory options read then ignored (_multiple/_directory) — multi-select and folder choosers wrong | Request Close not served (documented). |
| S16-006 | FAIL | SaveFile panel live, no overwrite confirm; SaveFiles uses file open panel and treats chosen path as directory |  |
| S16-007 | PASS | Settings ReadAll light color-scheme 2 + accent (0,.443,.890); dark => 1; SettingChanged code |  |
| S16-008 | PASS | Portal Screenshot returned uint32 0 + file URI | No interactive/region option, no permission prompt. |
| S16-009 | UNTESTABLE | No printer/CUPS queue; print sheet honest, fd->tmp->sheet code |  |
| S16-010 | UNTESTABLE | No NetworkManager system bus; SecretAgent + password sheet code, sheet live |  |
| S16-011 | UNTESTABLE | No BlueZ; Agent1 confirm/password code |  |
| S16-012 | PASS | Generated ~/.local/share/themes/Markhor GTK3+4, settings.ini Markhor/WhiteSur/Inter; Mousepad live framed; built-in chooser limit documented | GTK3 chooser shot 16-gtk3-chooser.png. |
| S16-013 | FAIL | Qt only QT_QPA_PLATFORMTHEME=gtk3; audit-gtk-surfaces: 'Qt theme generation deferred'; FeatherPad pure-white 18.2% and stays light in dark per STATUS | qBittorrent dark claimed in STATUS, not retested. |
| S16-014 | FAIL | Mousepad pack icon in Dock; BUT portal sheets get letter 'M' Dock tile, open panel TXT letter tile |  |
| S16-015 | UNTESTABLE | gtk-cursor WhiteSur 24 written; cursor not visible in Xvfb shots | Only WhiteSur shipped. |
| S16-016 | PASS | Inter UI, no tofu in shell/GTK/Qt shots; glyph gate green | Emoji font not tested. |
| S16-017 | PASS | xdg-mime: png/pdf=Preview, directory=Minder; text/plain=foreign featherpad, html none in this VM | No own text editor MIME; clean install depends Recommends. |
| S16-018 | PASS | Shared mimeapps.list helpers in markhor-core used by Settings/Minder, unit test roundtrip | Code+test, not UI-driven. |
| S16-019 | PASS | .trashinfo write/restore/orphan handling in Minder code (freedesktop trash dirs) | Foreign FM not installed here. |
| S16-020 | FAIL | Foreign Notify recorded but banner invisible comp-off (S8-001) |  |
| S16-021 | FAIL | Text/XDND work; file clipboard private JSON (S12-003) |  |
| S16-022 | PASS | Honest state: NO StatusNotifier/system tray host anywhere in crates; tray apps have nowhere to go | PASS is for honest recording only — user-visible gap, release decision needed. |
| S16-023 | PASS | Honest: no Secret Service, gnome-keyring autostart SUPPRESSED ('no Secret Service yet'), GTK_SURFACE 7 BLOCKER | Apps needing secrets will break; suppressing keyring is worse than allowing it. Owner decision. |
| S16-024 | PASS | ScreenCast not implemented, documented in portal + GTK audit; portals.conf does not claim it | Screen sharing in browsers will not work via portal. |
| S16-025 | UNTESTABLE | Xvfb only, no QEMU in batch; no protocol errors in session log |  |
| S16-026 | UNTESTABLE | Single Xvfb screen; code is single-root (wallpaper comment: no per-display/Span) |  |
| S16-027 | UNTESTABLE | Xvfb one mode 1280x720 max; WM SCREEN_RESIZED polling code exists | Needs QEMU/RDP resize. |
| S16-028 | NA | No QEMU suspend in this batch | Row allows N/A. |
| S16-029 | UNTESTABLE | No audio hardware/QEMU |  |
| S16-030 | UNTESTABLE | No USB/block device attach here |  |
| S17-001 | FAIL | Partial [colors] accent=#ff0000 SILENTLY IGNORED (ctl still #0071e3, diff 0.0): shallow merge replaces colors, serde fails, builtin used. Full colors block works live diff 0.1358 | Hand-edit trap. |
| S17-002 | PASS | metrics.toml panel_height=44 => panel 44px live; removal restores 28; metrics-over-theme in code |  |
| S17-003 | PASS | dock.toml icon_size=72 => Dock 317x106 to 437x142 live; panel/control readers code |  |
| S17-004 | PASS | widgets.toml + notify.toml live-proven; corners.toml read per call in WM |  |
| S17-005 | PASS | login.toml greeting/power/chips + lock.toml require_password live |  |
| S17-006 | PASS | Wallpaper scalar live; keybindings/search/wallpapers readers in WM/search/theme code | Partial live. |
| S17-007 | FAIL | Corrupt theme+metrics: desktop survives, defaults used, BUT error never logged (read_toml_json swallows parse errors, from_file_text None silent) |  |
| S17-008 | PASS | Fresh profile + removed metrics/dock files => defaults |  |
| S17-009 | PASS | WhiteSur and MacTahoe applied live, dock diff 0.005 (17-icons-*.png) | Markpad/Minder not re-shot per pack. |
| S17-010 | UNTESTABLE | Only WhiteSur cursor shipped; cursor invisible in Xvfb shots |  |
| S17-011 | PASS | All 8 wallpapers set live, distinct hashes/diffs; aurora pair resolves by mode | Dark re-check sample only. |
| S17-012 | FAIL | White-on-accent contrast: blue 4.7, purple/pink 3.52, orange 2.2, green 2.02, sky 1.72; appkit always white text on accent | 4 of 6 accents unreadable for primary buttons. |
| S17-013 | FAIL | HC shell readable overall (17-high-contrast.png) BUT calendar today '20' white/pale on yellow, near-invisible |  |
| S17-014 | FAIL | Green: hardcoded, settings-wiring (112 controls), spacing, card-padding, glyphs, icons-per-pack, text-scale, privacy. audit-gtk-surfaces exit 0 while printing 2 BLOCKERs. broken-spaces on shots-C exit 1 (HC pure black, FeatherPad white 18.2%) and it did NOT catch invisible banners/grey sheets | Gates green != correct. |
| S17-015 | PASS | cargo test --workspace: 630 passed 0 failed, no recompile (fresh HEAD builds) |  |
| S17-016 | UNTESTABLE | daily-driver (Firefox, full session) not run: RAM tight, parallel batches, no full rebuild instruction | Must run before release. |
| S18-001 | UNTESTABLE | No QEMU boot. Session start to dock/panel/widgets 2.58s debug binaries, taskset 0,1, shared host |  |
| S18-002 | PASS | 180s idle (not 5min): total 3.46% of one core all :93 procs, panel 1.04 dock 0.88 wm 0.53; RSS 177.7MB incl dbus/portal; no spin | Debug, shared CPU, comp-off 1280x720. |
| S18-003 | UNTESTABLE | Dock hover sweep completed, no fps instrumentation captured; window geometry unchanged | Needs frame timing on QEMU/RDP. |
| S18-004 | UNTESTABLE | Synthetic drag grab missed titlebar, no honest fps; no tearing claim made |  |
| S18-005 | PASS | Markpad visible 0.47s, Moonlight 0.31s, Deck shot at 1.31s; ANIM markpad 8f/283ms moonlight 8f/218ms deck 8f/332ms | Few apps/windows, debug. |
| S18-006 | UNTESTABLE | Settings launch 1.05s; Wallpaper/Storage page times not isolated |  |
| S18-007 | PASS | Minder 1000-file folder window 1.09s, scroll responsive (18-minder-1000.png) | Photos large library + long note not tested. |
| S18-008 | PASS | 10 own apps at once: all alive, 322.8MB RSS apps, Alt+Tab responded, no OOM | Host not capped at 4GB; taskset 2 cores. |
| S18-009 | PASS | ANIM_DONE banners/widgets 4-14 frames per ~280-354ms (~15-45fps debug shared); Reduce Motion instant in code | Notice Center 3 frames; comp-off banner invisible regardless. |
| S18-010 | PASS | 8 open/close cycles: session RSS 190.7 -> 190.8MB | Short soak only. |
| S18-011 | UNTESTABLE | Owner QEMU/RDP configuration not available in batch; Dock-over-menu and banner defects are in owner class | His retest required. |
| S18-012 | FAIL | Documented limits mostly true, but invisible comp-off banners, window-capture=full, Esc-dead region, same-second overwrite, private file clipboard are NOT in known-limits list |  |
| S18-013 | FAIL | No release notes for held release to map; STATUS claims 'DRAWN stacked banners' and portal/screenshot completeness contradicted above |  |
| S19-001 | UNTESTABLE | Phase 1 only; FAILs not fixed or retested yet | Pending Phase 2. |
| S19-002 | UNTESTABLE | Batch C complete 133/133; other batches pending at write time |  |
| S19-003 | UNTESTABLE | Owner has not tested this artifact; his retest is the gate |  |
| S19-004 | NA | Release held, no new explicit release order; no bump/tag/publish done |  |
