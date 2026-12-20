# Markhor full audit batch D — S13-001..085 (Minder, Settings, Store, Terminal, Notes)

HEAD 187ab40. Phase 1 audit only; no product edits, no release/bump.

## Method / limitations
- Live in Xvfb :94 1280x720, demo Alex seeded `/tmp/auditD/home`, apps `taskset -c 0,1`, compositor off; xdotool keys/clicks/Tab-to-action (FOCUS logs), CLI, data files on disk, logs, screenshots `shots-D/` (sample inspected). WM+panel+Dock+launcher session driven for Dock/Markpad/Super+E/Ctrl+Alt+T/zoom/minimise/Place/global menus/Get Info.
- **Not true 2-core/4GB QEMU** — shared VM, RAM tight (~430-650MB available), timings mostly warm. Cold QEMU launch timings remain unproven; launch PASSes are functional, not QEMU performance passes.
- Host apt is Ubuntu noble (89,820 pkgs), no system D-Bus/PackageKit/polkit, no printer/CUPS, no USB. Process runs as root (read-only test done in /sys/kernel).
- Unit tests (existing binaries): files 27, settings 34, store 8, notes 25 — all pass.

## Counts
**49 PASS / 28 FAIL / 8 UNTESTABLE / 0 NA** (85 rows)

## Failures by severity

### High
1. **S13-017 markhor-files — rename collision destroys data.** one.txt(ONE) -> existing two.txt(TWO-ORIGINAL) succeeds silently, only two.txt(ONE) left. `rename_commit()` fs::rename, no existence check. Invalid/empty names silent.
2. **S13-085 markhor-notes — checklist ticking dead.** 24 grid clicks, no toggle. Editor hit pushed last (main.rs:3115), `hits.at()` reverse search => editor always beats `check:<offset>` (3046).
3. **S13-061/059/058 markhor-store — package-keyed actions.** Open on 2nd Installed row launches Calculator (`openapp:markhor`); all Markhor apps share pkg=markhor, so Remove (no confirm/dependency preview, polkit only) could remove the whole desktop. Update All also no confirm.
4. **S13-023 markhor-files+wm — Get Info off-screen at 720p.** Fixed 440x620 at y=128 under WM = bottom 748; Close/default-app controls off-screen/Dock-covered (`shots-D/77-getinfo-wm.png`). Kind "plain (text/plain)", UTC times.

### Medium
- **S13-008 files:** Columns missing immediate parent column; all Minder dates UTC not local (17:36 PKT shown 12:36).
- **S13-014 files:** search scope chip only >=1024px (default 900); <900 Ctrl+F invisible filtering; no content search.
- **S13-032/033/004 files:** no rubber-band selection; no hidden-files toggle anywhere; favourites cannot reorder (HashSet+sorted).
- **S13-035 files:** Keyboard Shortcuts dialog truncated with red Delete button; no enclosing/hidden shortcuts.
- **S13-037/038 files:** read-only create fails silently; sidebar right-click gives empty-space menu.
- **S13-022 files:** binary Quick Peek replacement-glyph garbage.
- **S13-044 settings:** Tab reaches only visible sidebar pages (~18 pages unreachable by keyboard).
- **S13-049/050 settings, S13-066 store, S13-039 files:** font 20 (max) overlaps/truncation — Settings Search over General, "20..."; Store name/subtitle overlap every row; Minder sidebar "Docume...". Notes font20 toolbar He.../Ch... too (S13-084 notes).
- **S13-063 store:** nonexistent package preview = `STORE_PREVIEW_OK changes=0` rc0, apt error swallowed.
- **S13-079 notes:** new note prefilled "Untitled Note", cursor at end — every title Untitled.
- **S13-074 terminal:** zsh HISTFILE empty (ZDOTDIR in assets) = no history; ttys000 always.
- **S13-075 terminal/settings:** cursor blink + padding have no UI, config-file only (config effect proven).
- **Packaging (S13-067 note):** xfce4-terminal only Recommends; `--no-install-recommends` breaks Terminal, no fallback.
- **Markpad (S13-001 note):** draw_ms=856 total_ms=1017 on open.

### Minor
- S13-041/053: Ctrl+A broken in Settings/Store search (deletes 1 char).
- S13-046: destructive confirm is inline row, focus ring misplaced.
- S13-052: Store Browse 150px blank area; raw apt categories.
- S13-055: "0.0 MB download" for small packages.
- Connect-to-server synchronous gio mount on UI thread + stale status; Delete in Trash restores; terminal tabs "Untitled", title "Terminal -", close-with-running-process no warning; natural scroll default inverts physical wheel.

## UNTESTABLE
S13-005 USB eject (no QEMU USB), S13-021 each Open-With candidate/Other (host FeatherPad hangs), S13-025 actual printing (sheet honest, 0 printers), S13-031 between-window/desktop drag + copy/move modifiers (intra-window/tab proven), S13-057/058/060/064 PackageKit install/remove/update/cancel (no system bus; honest failure + code-wiring only).

## Evidence
`batch-D.json` per row; screenshots `shots-D/`; scratch evidence `/tmp/auditD/ev-*.json`, logs `/tmp/auditD/logs/` (ephemeral).
