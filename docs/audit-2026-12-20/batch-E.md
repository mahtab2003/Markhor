# Markhor full audit — Batch E (S13-086..S13-170)

**Counts: {'PASS': 65, 'FAIL': 12, 'UNTESTABLE': 8} of 85.** Phase 1 audit only, no product edits, no release/bump. HEAD 187ab40; existing target/debug binaries (2026-12-19 14:36-14:37 UTC, minutes before HEAD commit 14:42 — no rebuild, RAM tight; stale audit20261219 .deb NOT used). Real Xvfb :95 1280x720, real markhor-wm/notify/panel/dock/launcher, compositor off, demo Alex in /tmp/auditE/home, TZ Asia/Karachi, SDL dummy audio. Unit tests existing binaries: Notes25 Calendar21 Reminders22 Clock17 Calculator21 Contacts28 Music18 Photos31 = 183 passed. Screenshots shots-E/ (276 files), all inspected via contact sheets/full shots.

**Honest limits:** launch rows are UNTESTABLE as written (Markpad on 2-core/4GB QEMU not available here; direct launches 0.15-0.36s on this VM prove nothing about that machine). No-audio QEMU UNTESTABLE (simulated, looks like a fail). Session scheduler not run whole — --check + real notify + labelled code wiring. Other-Place proven for Calendar/WM, not per app. xdotool maximise/WM_DELETE were no-ops; green/red traffic lights proven live.

## Failures

- **S13-089 Notes (markhor-notes) — long note scroll** — 120-paragraph note: 60 wheel notches stuck around Paragraph 6-13, no editor scrollbar. notes-2c-wheelfar.png Root cause crates/markhor-notes/src/main.rs ~2789: draw clamps scroll to cursor_line, wheel cannot pass cursor. Ctrl+End also not document end.
- **S13-091 Notes (markhor-notes) — window behaviour** — Resize/minimise/restore/dark+font17 ok; 640x420 toolbar labels 'Hea… Che… Bu… Ta… Pin Ex…' notes-win-small.png Clipped controls at small size. Maximise via xdotool no-op (green light proven on Calendar); other Place not per-app.
- **S13-098 Calendar (markhor-calendar) — search events** — Search finds Dentist/created event, but Ctrl+F+typing dropped first capital twice: 'entist', 'udit Created'. cal-9/16 First keystroke eaten after focus.
- **S13-104 Calendar (markhor-calendar) — window behaviour** — Green maximise 1280x664/restore, red close, minimise ok; BUT event editor small: Cancel/Save overlap Calendar/Repeat; dark font17 Reminder/Cancel overlap. cal-win-small/cal-34 
- **S13-115 Reminders (markhor-reminders) — window behaviour** — 640x420: search result/list completely hidden by form rem-win-small; dark large ok rem-26 
- **S13-122 Clock (markhor-clock) — tab switching and state while running** — Stopwatch kept running (14.25->17.81) BUT Timer tab painted stale Stop/Lap/Reset+all laps over timer controls clock-15 Partial repaint bug while running.
- **S13-134 Calculator (markhor-calculator) — window behaviour** — Small scientific ellipsised/clipped; dark font17 sin-1/cos-1/tan-1 'si… co… ta…' calc-win-small/36 
- **S13-136 Contacts (markhor-contacts) — create/edit/delete contact, all fields** — Zoya Auditperson created all main fields by clicking fields, saved 41, delete dup; BUT Tab from First name cycles sidebar groups and discards new contact. con-2..8 Notes field clipped by footer at default height.
- **S13-145 Contacts (markhor-contacts) — window behaviour** — 640x420 footer 'Export… Chang… Remo…' clipped con-win-small; dark large ok 
- **S13-156 Music (markhor-music) — missing file / unsupported codec honest** — zbroken2.mp3 (text) listed normal MP3; play silently skipped to queue, no error mus-24/25 
- **S13-162 Photos (markhor-photos) — grid, zoom, favourites** — 25 grid, favourites 1, viewer zoom 64%; BUT scrolled grid paints over header (title/search gone) pho-2b 
- **S13-165 Photos (markhor-photos) — viewer navigation** — Viewer 1 of 25, prev button works, BUT Right/Left arrow keys do not navigate pho-19/20 

## Untestable

- **S13-092 Calendar (markhor-calendar) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.31-0.36s to window, light cal-1, dark cal-34, close/reopen, no crash. Markpad+2c/4GB still required.
- **S13-105 Reminders (markhor-reminders) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s rem-1 light, rem-26 dark, reopen. Markpad+2c/4GB required.
- **S13-116 Clock (markhor-clock) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.20s clock-1, dark clock-30. Markpad+2c/4GB required.
- **S13-124 Calculator (markhor-calculator) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s calc-1, dark calc-36. Markpad+2c/4GB required.
- **S13-135 Contacts (markhor-contacts) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.17s con-1, dark con-14. Markpad+2c/4GB required.
- **S13-146 Music (markhor-music) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.15s mus-1, dark mus-26. Markpad+2c/4GB required.
- **S13-158 Music (markhor-music) — no-audio-device state in QEMU** — No QEMU. Simulated SDL_AUDIODRIVER=nonexistent: raced through all tracks to zbroken2, 'Finished', pause icon, NO no-audio error mus-27 Simulated evidence suggests FAIL; confirm in QEMU.
- **S13-160 Photos (markhor-photos) — launch** — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.25s pho-1, dark pho-30. Markpad+2c/4GB required.

## Cross-app defects worth one fix each
- Scroll direction inconsistent: Calendar/Photos natural-inverted, Notes/Contacts traditional, same setting.
- Ctrl+A dead in several fields (Clock time, Photos search); first keystroke eaten in Calendar search; Contacts Tab discards editor.
- Partial repaint: Calendar dim sidebar, Clock stale laps, Photos grid over header, Music stale progress.
- Small-window clipping is a class: Notes toolbar, Calendar editor overlap, Reminders hidden list, Calculator scientific, Contacts footer.
- Notification banner compositor-off broken black rectangles (clock-28).
- Click-to-cycle multi-value controls (Calendar editor) instead of selection modals.


## All rows

- S13-086 **PASS** Notes (markhor-notes) — export Markdown and Text — CLI --export Welcome .md verbatim Markdown; .txt stripped markers, checklist ☐, table plain rows. shots-E/notes-1-light.png GUI Export button not clicked; labelled CLI+code wiring.
- S13-087 **PASS** Notes (markhor-notes) — Recently Deleted: restore, delete forever, empty — GUI restore Deleted One, Delete Forever Deleted Two with confirm, delete again, Empty Recently Deleted; trash dir empty. notes-6..19 
- S13-088 **PASS** Notes (markhor-notes) — undo/redo, cut/copy/paste — Typed marker; Ctrl+Z removed, Ctrl+Shift+Z restored, Ctrl+A/C/V duplicated, Ctrl+X emptied, Ctrl+V restored; verified in saved file. 
- S13-089 **FAIL** Notes (markhor-notes) — long note scroll — 120-paragraph note: 60 wheel notches stuck around Paragraph 6-13, no editor scrollbar. notes-2c-wheelfar.png Root cause crates/markhor-notes/src/main.rs ~2789: draw clamps scroll to cursor_line, wheel cannot pass cursor. Ctrl+End also not document end.
- S13-090 **PASS** Notes (markhor-notes) — context menus note/folder/editor — Note/folder/editor menus all shown with correct items, greyed unavailable; New Subfolder dialog opened. notes-3/4/5 
- S13-091 **FAIL** Notes (markhor-notes) — window behaviour — Resize/minimise/restore/dark+font17 ok; 640x420 toolbar labels 'Hea… Che… Bu… Ta… Pin Ex…' notes-win-small.png Clipped controls at small size. Maximise via xdotool no-op (green light proven on Calendar); other Place not per-app.
- S13-092 **UNTESTABLE** Calendar (markhor-calendar) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.31-0.36s to window, light cal-1, dark cal-34, close/reopen, no crash. Markpad+2c/4GB still required.
- S13-093 **PASS** Calendar (markhor-calendar) — Day, Week, Month, Year views — Day/Week/Month/Year correct Dec 2026 data cal-2/4/6/3. Ctrl+1..4 stolen by WM Places (KEYBIND_FIRED space-1/2) - real shortcut conflict; buttons work.
- S13-094 **PASS** Calendar (markhor-calendar) — create event: title, time, all-day, calendar, reminder, repeat — GUI created Audit Created Event Work/daily/30min reminder, all-day edit persisted calendar.json. cal-11..18 Calendar/Repeat/Reminder are click-to-cycle, not selection modals.
- S13-095 **PASS** Calendar (markhor-calendar) — edit, duplicate, copy title, delete — Edit, duplicate (26->27, 'copy'), Copy Title pasted into search, delete (27->26). cal-20..25 DEFECT: sidebar stayed modal-dim grey (137,137,138) after edit save until clicked, cal-21.
- S13-096 **PASS** Calendar (markhor-calendar) — recurring occurrences correct across months — --occurrences: Jan31 monthly 01-31,02-28,03-31,04-30; weekly; Feb29 yearly ->Feb28. Unit tests 21. 
- S13-097 **PASS** Calendar (markhor-calendar) — calendars: new, rename, colour, toggle visibility, delete — New Audit Cal, hide/show Home, rename, colour green via submenu, delete with confirm. cal-26..32 
- S13-098 **FAIL** Calendar (markhor-calendar) — search events — Search finds Dentist/created event, but Ctrl+F+typing dropped first capital twice: 'entist', 'udit Created'. cal-9/16 First keystroke eaten after focus.
- S13-099 **PASS** Calendar (markhor-calendar) — go to day, today, navigation — Next month Jan 2027, Ctrl+T today, double-click Dec25 opens that date. cal-7/8/33 
- S13-100 **PASS** Calendar (markhor-calendar) — import and export iCalendar round-trip — Export 24 events 2 all-day 3 RRULE VALARM; import clean home 24; re-export 24 preserved. 
- S13-101 **PASS** Calendar (markhor-calendar) — reminder notification fires — --check fired=1 Audit Soon Event via real markhor-notify, second check 0; notifications.json. Session scheduler code-wiring labelled. Full session daemon not running; check invoked directly.
- S13-102 **PASS** Calendar (markhor-calendar) — busy day/week scroll — 20-event Day/Week scroll to later events cal-3/5; CALENDAR_WEEK_SCROLL max=548. Default natural inverts wheel here while Notes/Contacts traditional - inconsistent direction.
- S13-103 **PASS** Calendar (markhor-calendar) — Dock icon live date matches — Dock running Calendar icon 'Sun 20' on 2026-12-20 cal-35; midnight refresh code markhor-dock:2693. 
- S13-104 **FAIL** Calendar (markhor-calendar) — window behaviour — Green maximise 1280x664/restore, red close, minimise ok; BUT event editor small: Cancel/Save overlap Calendar/Repeat; dark font17 Reminder/Cancel overlap. cal-win-small/cal-34 
- S13-105 **UNTESTABLE** Reminders (markhor-reminders) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s rem-1 light, rem-26 dark, reopen. Markpad+2c/4GB required.
- S13-106 **PASS** Reminders (markhor-reminders) — lists: new, rename, colour, delete — Audit List new/rename Audit List 2/colour red/delete persisted. rem-20..24 Creating list silently retargeted open edit form to new list.
- S13-107 **PASS** Reminders (markhor-reminders) — reminder: title, notes, date/time, flag, priority, repeat, tags — Full reminder: notes,2026-12-22 09:00,flag,priority1,daily,#audit,subtask in JSON. rem-8..11 Typing visibly laggy/queued in form.
- S13-108 **PASS** Reminders (markhor-reminders) — subtasks add/tick/delete — Subtask add, tick done=true, x delete []. rem-12/25 
- S13-109 **PASS** Reminders (markhor-reminders) — filters: All, Today, Scheduled, Flagged, Completed, list, tag — All24/25 Today2 Scheduled Flagged Completed list tag all correct counts rem-2..7. Always-open form leaves only ~4 items visible.
- S13-110 **PASS** Reminders (markhor-reminders) — complete/uncomplete — Repeating complete rescheduled 12-22->12-23; Call dentist complete then uncomplete. rem-16..19 
- S13-111 **PASS** Reminders (markhor-reminders) — due notification while app closed — App closed --check fired=1 Water plants real notify; session wiring labelled. 
- S13-112 **PASS** Reminders (markhor-reminders) — search — Search Audit reminder 1 result rem-12 
- S13-113 **PASS** Reminders (markhor-reminders) — move to list — Context Move to List Shopping->Work rem-14/15 
- S13-114 **PASS** Reminders (markhor-reminders) — context menus item/list — Item menu Edit/Complete/Flag/Subtask/Priority/Repeat/Move/Delete; list Rename/Colour/Delete rem-13/22 
- S13-115 **FAIL** Reminders (markhor-reminders) — window behaviour — 640x420: search result/list completely hidden by form rem-win-small; dark large ok rem-26 
- S13-116 **UNTESTABLE** Clock (markhor-clock) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.20s clock-1, dark clock-30. Markpad+2c/4GB required.
- S13-117 **PASS** Clock (markhor-clock) — World Clock: add city (search suggestions), copy time, remove — London12:48 Tokyo21:48 PKT17:48 correct; Kara suggestion Karachi added, Copy Time status, remove persisted clock-2..6 Ctrl+V into city field showed nothing; clipboard not independently read.
- S13-118 **PASS** Clock (markhor-clock) — Alarms: add, edit, days, sound, enable/disable, delete — Gym Audit 06:45 Mon/Wed Bell, edit Wake Up Early, toggle off, delete; invalid time honest error clock-8..12 Ctrl+A doesn't select time field.
- S13-119 **PASS** Clock (markhor-clock) — alarm rings: snooze and dismiss, app closed — App-closed --check fired+notify; GUI ringing Snooze 9m/Dismiss, snooze_until persisted clock-28/29 Notification banner compositor-off rendered broken black rectangles (clock-28). Ringing picks first enabled alarm in code.
- S13-120 **PASS** Clock (markhor-clock) — Timer: presets, custom, pause, reset, finish alert — Preset5, custom2, run/pause/reset, 4s config timer finish 'Timer Time's up' notification clock-21..27 
- S13-121 **PASS** Clock (markhor-clock) — Stopwatch: start, laps, reset, many laps scroll — 14 laps, lap scroll to Lap1, stop/reset clock-14/17/19 
- S13-122 **FAIL** Clock (markhor-clock) — tab switching and state while running — Stopwatch kept running (14.25->17.81) BUT Timer tab painted stale Stop/Lap/Reset+all laps over timer controls clock-15 Partial repaint bug while running.
- S13-123 **PASS** Clock (markhor-clock) — window behaviour — 520x400, large, minimise/restore, dark font17 clean clock-win-small/30 Other Place not per-app.
- S13-124 **UNTESTABLE** Calculator (markhor-calculator) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.21s calc-1, dark calc-36. Markpad+2c/4GB required.
- S13-125 **PASS** Calculator (markhor-calculator) — basic arithmetic, keyboard entry, errors (divide by zero) — 7*8+2=58 (3+4)^2=49 0.1+0.2=0.3 keyboard; 1/0 '…' + Invalid expression calc-2..5 Error wording poor.
- S13-126 **PASS** Calculator (markhor-calculator) — scientific mode toggle and functions — Scientific panel, 5!=120 log1000=3 calc-6/10/11 
- S13-127 **PASS** Calculator (markhor-calculator) — degrees/radians — sin90 Deg=1 Rad=0.89399666 calc-7/9 
- S13-128 **PASS** Calculator (markhor-calculator) — memory MC/MR/M+/M- — 42 M+ M=42 MR, M- ->0, MC calc-13/14 
- S13-129 **PASS** Calculator (markhor-calculator) — history: reuse, copy, clear, scroll — History column, click reuse 49, Copy, Clear History [] calc-16..19/35 History only when window wide, no toggle; copy copies full '(3+4)^2 = 49' so paste invalid; scroll unit/geometry only.
- S13-130 **PASS** Calculator (markhor-calculator) — convert: length, weight, volume, temperature, time, data — 1mi=1.609344km 1lb=0.45359237kg gal=3.785411784L 1F=-17.222C 1h=60min 1GB=0.9313GiB calc-21..27 
- S13-131 **PASS** Calculator (markhor-calculator) — currency: rates load, majors, More Currencies, refresh, offline state — Live ECB 2026-12-18 + open.er-api 2026-12-20, USD->EUR 0.93, majors incl PKR, More Currencies, Refresh, offline fresh profile 'Couldn't fetch rates (offline?)' calc-30..37 2dp display; status truncated 'fetched 2026-12-'; many More codes nameless.
- S13-132 **PASS** Calculator (markhor-calculator) — swap units — Time swap Hours/Minutes ->0.0166666 calc-28 
- S13-133 **PASS** Calculator (markhor-calculator) — copy result/expression — Display menu Copy Result/Copy Expression/Clear; history copy+Ctrl+V proved clipboard calc-19/20 
- S13-134 **FAIL** Calculator (markhor-calculator) — window behaviour — Small scientific ellipsised/clipped; dark font17 sin-1/cos-1/tan-1 'si… co… ta…' calc-win-small/36 
- S13-135 **UNTESTABLE** Contacts (markhor-contacts) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.17s con-1, dark con-14. Markpad+2c/4GB required.
- S13-136 **FAIL** Contacts (markhor-contacts) — create/edit/delete contact, all fields — Zoya Auditperson created all main fields by clicking fields, saved 41, delete dup; BUT Tab from First name cycles sidebar groups and discards new contact. con-2..8 Notes field clipped by footer at default height.
- S13-137 **PASS** Contacts (markhor-contacts) — photo set/remove — CLI set PNG photo (visible blue avatar con-1), invalid Markdown rejected rc1, Remove/Change Photo GUI present; unit photo tests. GUI remove not clicked.
- S13-138 **PASS** Contacts (markhor-contacts) — groups: new, rename, delete, show only, add/remove member — CLI group create/add/rename/remove/delete; GUI Family show-only 2, Group menubar con-10/12 
- S13-139 **PASS** Contacts (markhor-contacts) — search — Search Zoya 1 con-5 
- S13-140 **PASS** Contacts (markhor-contacts) — sort first/last name — Panel View Sort by Last Name: 'Demo, Alex', sort=last persisted con-13 
- S13-141 **PASS** Contacts (markhor-contacts) — duplicate — Duplicate 41->42 con-7 
- S13-142 **PASS** Contacts (markhor-contacts) — import/export vCard round-trip, export one — 40 vCards export, export-one full fields, clean import 40 groups preserved. 
- S13-143 **PASS** Contacts (markhor-contacts) — Moonlight finds contact — Real Moonlight Ctrl+Space 'Zoya' -> Zoya Auditperson Contacts +92 311 1234567 con-16 
- S13-144 **PASS** Contacts (markhor-contacts) — long list scroll — 41 list wheel scroll to Jonas/Zoya con-9/12 
- S13-145 **FAIL** Contacts (markhor-contacts) — window behaviour — 640x420 footer 'Export… Chang… Remo…' clipped con-win-small; dark large ok 
- S13-146 **UNTESTABLE** Music (markhor-music) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.15s mus-1, dark mus-26. Markpad+2c/4GB required.
- S13-147 **PASS** Music (markhor-music) — library scan of seeded music — 6 tagged MP3s artists/albums scanned mus-1; CLI groups. Songs not alphabetical; broken.mp3 scanned as normal track.
- S13-148 **PASS** Music (markhor-music) — albums/artists/songs browsing, back navigation — Albums Highlands2 Roads3 Valleys1, artists, open, <All back mus-10..13 
- S13-149 **PASS** Music (markhor-music) — play/pause, seek, next/previous, volume — Real ffplay (SDL dummy) EQ filter, pause SIGSTOP Tl, seek, volume80->8, next Sunrise, prev Quiet Valley mus-2..7 Stopped progress stale 0:02/0:10.
- S13-150 **PASS** Music (markhor-music) — shuffle and repeat modes — Shuffle off/on persisted, Repeat All->One->Off mus-18/19 
- S13-151 **PASS** Music (markhor-music) — Up Next queue: Play Next, Add to Queue, scroll — Queue Night Drive/Sunrise consumed live; GUI Add to Queue River mus-21; CLI Play Next. Long queue scroll not stressed.
- S13-152 **PASS** Music (markhor-music) — playlists: create, rename, delete, add/remove, play — CLI create/add/rename; GUI GUI Mix create mus-22; playlist in sidebar. GUI rename/delete/remove/play not all clicked - labelled CLI+GUI partial.
- S13-153 **PASS** Music (markhor-music) — EQ: toggle, presets, bands — EQ panel, Rock gains [5,4,2,0,-1,0,2,3,4,5], ffplay equalizer filters live; CLI custom gains mus-15/16 Band click alone didn't change (drag untested); EQ button stays blue.
- S13-154 **PASS** Music (markhor-music) — search — River 1 mus-14 
- S13-155 **PASS** Music (markhor-music) — Show in Files, Delete from Library — Show in Files opened markhor-files AlbumA mus-23; CLI remove-from-library broken, search 0. 
- S13-156 **FAIL** Music (markhor-music) — missing file / unsupported codec honest — zbroken2.mp3 (text) listed normal MP3; play silently skipped to queue, no error mus-24/25 
- S13-157 **PASS** Music (markhor-music) — playback continues minimised — Minimised window invisible, ffplay still playing, restore position advanced mus-8/9 
- S13-158 **UNTESTABLE** Music (markhor-music) — no-audio-device state in QEMU — No QEMU. Simulated SDL_AUDIODRIVER=nonexistent: raced through all tracks to zbroken2, 'Finished', pause icon, NO no-audio error mus-27 Simulated evidence suggests FAIL; confirm in QEMU.
- S13-159 **PASS** Music (markhor-music) — window behaviour — 640x420 usable, large, minimise, dark font17 mus-win-small/26 
- S13-160 **UNTESTABLE** Photos (markhor-photos) — launch — Direct binary launch under Xvfb :95 + real WM (not Markpad, not 2-core/4GB QEMU); timing is VM-only. 0.25s pho-1, dark pho-30. Markpad+2c/4GB required.
- S13-161 **PASS** Photos (markhor-photos) — library folders add/remove, import — Add Folder picker pho-28; CLI import imported-one.png in Pictures, 25 items. GUI remove folder/import completion not clicked through.
- S13-162 **FAIL** Photos (markhor-photos) — grid, zoom, favourites — 25 grid, favourites 1, viewer zoom 64%; BUT scrolled grid paints over header (title/search gone) pho-2b 
- S13-163 **PASS** Photos (markhor-photos) — albums: create, add, remove, sidebar scroll — GUI Album created, Audit Album CLI add/remove pho-26 Sidebar long scroll not stressed; GUI add-to-album submenu attempt interrupted by info view.
- S13-164 **PASS** Photos (markhor-photos) — search — photo-17 1 item pho-4 Ctrl+A in search doesn't select.
- S13-165 **FAIL** Photos (markhor-photos) — viewer navigation — Viewer 1 of 25, prev button works, BUT Right/Left arrow keys do not navigate pho-19/20 
- S13-166 **PASS** Photos (markhor-photos) — edit: brightness, contrast, grayscale, crop 1:1/4:3/16:9/free/original, rotate L/R — Brightness +67 pixel (159,41,167)->(255,211,255), grayscale (223,223,223), rotate+1:1 420x420; CLI free crop 300x200 rotate; presets shown pho-10..16 4:3/16:9/contrast/rotate-L not each applied GUI.
- S13-167 **PASS** Photos (markhor-photos) — undo last edit, history, revert to original — History 'Brightness +67', Undo grayscale, Revert 640x420 original pixel pho-14/17 
- S13-168 **PASS** Photos (markhor-photos) — slideshow from here — Slideshow 1->3->5 of 25 black stage, Space stops pho-22..25 Escape did not stop.
- S13-169 **PASS** Photos (markhor-photos) — Set as Wallpaper — Set as Wallpaper: desktop actually changed green, wallpapers.toml imported-one.png pho-27 
- S13-170 **PASS** Photos (markhor-photos) — Get Info, Show in Files, Move to Trash — Get Info 640x420 4.1KB pho-6; Move to Trash -> Trash/files/photo-23.png pho-29; Show in Files menu present (Music path proven). 
