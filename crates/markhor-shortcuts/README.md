# Shortcuts — Markhor automation builder

macOS Shortcuts equivalent, built on markhor-appkit like
Activity. A library of coloured shortcut tiles; each shortcut
is an ordered action list with add / remove / reorder
(↑ ↓ ✕), per-action argument fields, and Run with a live log.

Actions: Open App, Run Shell Script, Show Notification,
Set Wallpaper (via wallpapers.toml), Set Volume, Set
Brightness, Wait, If File Exists (missing file skips the next
action), Copy to Clipboard (xclip/xsel/wl-copy, honest file
fallback), Take Screenshot, Do Not Disturb (notify.toml),
Lock Screen. A failed action stops the run and is logged.

Triggers:
- Manual — Run button / `markhor-shortcuts --run <id-or-name>`
- Hotkey — writes a `[[binding]]` command entry into
  `~/.config/markhor/keybindings.toml` (preserving existing
  bindings, replacing its own); the WM grabs it globally and
  live-reloads. Chord conflicts are reported (WM is first-wins).
- Schedule — installs a systemd user timer
  (`markhor-shortcut-<id>.timer`, OnCalendar from time + days)
  that runs the shortcut even when the app is closed.

Gallery: six templates (Morning Start, Focus Time, Wind Down,
Screenshot & Note, Back Up Documents, Leave Desk) copied into
the library on Add. Import/export JSON via file panel or
`--import <path>` / `--export <path>`; imports get fresh ids
and never replace existing shortcuts. State:
`~/.config/markhor/shortcuts.json`, saved on every edit.

Not yet in the workspace members or package script — the crate
carries an empty `[workspace]` until wired in. A `Cargo.lock`
copy of the root lock is included so standalone builds resolve
the same versions offline.
