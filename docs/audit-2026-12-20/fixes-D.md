# Markhor audit fixes — batch D (+E Notes)

files 29, notes 26, store 9 passed (CARGO_BUILD_JOBS=1); Xvfb :94 1280x720 compositor off, not QEMU 2-core/4GB; no PackageKit transaction performed (confirm cancelled)

No commit, no version bump, no release. Settings rows deferred to settings batch; WM/EWMH parts noted.

| ID | Status | Fix | Evidence |
|---|---|---|---|
| S13-004 | FIXED | Favourites ordered Vec (load preserves order, no sort on save); sidebar right-click Move Up/Down/Remove. Menu reorder, not drag. | unit move_favourite |
| S13-008 | FIXED | column_dirs includes immediate parent/every ancestor selecting next; fmt_unix_time localtime_r TZ/DST. | unit vs date; live 18:18 PKT shot files-list |
| S13-014 | FIXED | Scope chip+search reserved from 820px (900 default), full-row search overlay <820 when focused; bounded content search merged (q>=2, <=1MiB, depth6, 4000 files). | live chip 900px; zebra content results=1 |
| S13-017 | FIXED | rename_target refuses existing (incl dangling symlink)/empty/./../slash/NUL with visible status; never replaces. | unit + live one.txt intact, two=TWO-ORIGINAL |
| S13-022 | FIXED | looks_binary NUL/control sniff; Quick Peek honest no-preview+kind+size. | unit |
| S13-023 | FIXED | Get Info y=36, height screen-200 clamp500-620 (520@720p), compact pitches, Plain text kind, local times. | live 240,36 440x520 Close visible files-info |
| S13-032 | FIXED | Rubber-band lasso from empty content (Ctrl keeps base), accent rect; plain click in multi-selection collapses on release. No auto-scroll. | live FILES_LASSO selected=5 |
| S13-033 | FIXED | show_hidden persisted; View menu, context menu, Ctrl+Shift+. and Ctrl+H. | live Ctrl+H .secret shown |
| S13-035 | FIXED | Info sheet 2-column 24 shortcuts incl hidden/enclosing, Done button, no red Delete. | code; not live-driven (menu-only) |
| S13-037 | FIXED | New file create_new / folder errors -> visible status + FILES_NEW_*_ERROR. Trash Delete = confirmed permanent delete, not restore. | code |
| S13-038 | FIXED | Sidebar Places/favourites/tags own menu (Open, Move, Terminal Here, Empty Trash). | code |
| S13-039 | PARTIAL | 600px Cols/Gal. + search overlay; sidebar min grows font20 (Documents/Downloads/Smart Folders whole live). EWMH maximised ignored = WM crate, not mine. | markhor-files-font20 |
| S13-041 | DEFERRED | Settings crate — settings batch. |  |
| S13-044 | DEFERRED | Settings crate — settings batch. |  |
| S13-046 | DEFERRED | Settings crate — settings batch. |  |
| S13-049 | DEFERRED | Settings crate — settings batch. |  |
| S13-050 | DEFERRED | Settings crate — settings batch. |  |
| S13-052 | FIXED | Browse reserves detail only when selected/busy/failed; 142 apt sections -> 12 curated groups + All (13 live). | store-browse rows fill |
| S13-053 | FIXED | Ctrl+A selects Store query; Backspace/Delete clear, typing replaces, selection band. Same in Minder search. | live hello->query= count=89820 |
| S13-055 | FIXED | fmt_download B/KB/MB/GB, 0=size not in catalogue; detail actions contiguous slots no Remove hole. | unit; store-detail-calendar |
| S13-059 | FIXED | Local Markhor version CARGO_PKG_VERSION, part of Markhor, Installed, Open, no Install/Remove; detail keyed by app id. | live Calendar 0.1.4 |
| S13-061 | FIXED | Open/detail/menu keyed by desktop entry id, package fallback only if unique owner. | live 2nd row = Calendar detail |
| S13-063 | FIXED | simulate Result; GUI error status, CLI STORE_PREVIEW_ERROR exit1. | live rc=1 Unable to locate |
| S13-066 | PARTIAL | Row lines from real line heights (no name/subtitle overlap), tab pitch sidebar_row_height, dynamic cat_top, sidebar grows font20. Long status/category may still ellipsise. | markhor-store-font20 |
| S13-074 | FIXED | zsh HISTFILE=$HOME/.zsh_history HISTSIZE/SAVEHIST 10000 share/append; tty pts parsed (ttys001 in pty); folder titles zsh/bash/tmux; MiscConfirmClose; launcher fallback terminals if xfce4-terminal absent. | pty live |
| S13-075 | DEFERRED | Cursor blink/padding Settings UI = settings crate batch. Assets/tokens already honoured. |  |
| S13-079 | FIXED | New note empty, cursor0, Title placeholder. | live typed Shopping = title |
| S13-085 | FIXED | Editor hit pushed before checkboxes so check: wins reverse search. | live NOTES_CHECKLIST_TOGGLE, file - [x] |
| S13-089 | FIXED | Free wheel scroll (follow_cursor off), editor scrollbar+drag, PageUp/Down, Ctrl+Home/End document. | live offset 3..90 max94, notes-scrolled/end |
| S13-091 | PARTIAL | Toolbar measured widths wrap rows, whole labels 640x420 and font20. xdotool maximise no-op = WM. Font20 Folders header still tight. | notes-small, markhor-notes-font20 |
| S13-058-extra | FIXED | Protected packages (markhor, dpkg, apt, libc6, systemd, kernel, xorg, dbus, polkit, PackageKit, lightdm...) refused in UI+request_remove+start_pk; Remove confirm sheet with apt -s changes + co-owned apps; Update All confirm. Curated list, not full Essential analysis. Simulation on UI thread may block ~2s. | live System buttons; featherpad confirm changes=1 cancelled |
| trash-flag-extra | FIXED | --trash / trash:// / --place=trash opens/activates Trash tab. | live FILES_TRASH_ARG dir=trash:// |


## Honest limits
- Favourites reorder is menu-based, not drag. Lasso: no auto-scroll, current folder only.
- Content search bounded (query ≥2 chars, files ≤1 MiB, depth ≤6, 4000 scanned).
- Protected-package list is curated, not full dpkg Essential analysis; apt simulation runs on UI thread and can block ~2 s.
- Store long status text may still ellipsise at font20; Notes scrollbar always shown on overflow; Notes Folders header tight at font20.
- Shortcuts sheet, sidebar menu and read-only errors are code/unit-verified, not all live-driven.
- No true QEMU 2-core/4GB proof; no real PackageKit install/remove/update (no system bus here).
