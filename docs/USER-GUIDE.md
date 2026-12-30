# Markhor User Guide

Markhor is a macOS-inspired desktop environment for Linux on X11,
written in Rust. This guide covers the installed session (0.1.4.1, plus
unreleased `dev` behaviour where noted).

## Starting a session

Install the .deb, then pick **Markhor** in your display manager's
session menu. From a TTY: `markhor` starts the supervisor, which starts
the components listed in `~/.config/markhor/session.toml` (or the
built-in default set) and restarts any that crash.

## The desktop

- **Menu bar** (top): the **Markhor** menu (About, Settings, Lock, Log
  Out), the active application's menu, a Window menu (tile / minimise
  / zoom via the window manager), honest status items (only shown when
  the hardware exists), Control Hub and Moonlight buttons, and the
  weekday/date clock (click it for Notice Center).
- **Dock** (bottom): pinned apps (Minder, Markpad, Terminal, Firefox,
  Settings), running apps with indicator dots, a separator and the
  Trash. Hover for labels and magnification; drag the Dock's top edge
  to resize it (persisted). Right-click behaviour and auto-hide live in
  Settings → Desktop & Dock.
- **Windows**: traffic-light buttons (close / minimise / zoom),
  centred titles, drag to move, drag any edge or corner to resize,
  titlebar double-click to zoom, drag a maximised window's titlebar to
  un-maximise.
- **Markpad**: full-screen app grid (Dock icon or Super+Space);
  type to filter, Enter launches. Moonlight search is Ctrl+Space.
  Both are rebindable in Settings → Keyboard.
- **Moonlight**: search across applications, a calculator (`2+3*4`,
  `(1+2)^3`), unit conversion (`10 km to mi`, `100 c to f`) and files
  in your home directory. Enter opens the top result.
- **Mission Deck** (Ctrl+Up): see every window on the current Place as a
  live thumbnail; click a tile to jump to that window; click a Place
  pill to switch Places. Ctrl+← / Ctrl+→ also switch Places.
- **Control Hub** (menu-bar button): tiles for Wi-Fi, Bluetooth,
  Sound and Brightness appear only when the hardware is really there;
  Dark Mode, Do Not Disturb and Night Mode always work.
- **Notifications**: banners appear top-right and are recorded in
  Notice Center (clock click), which has Clear All. Do Not
  Disturb silences banners but keeps history.
- **Widgets**: Clock and Calendar sit at the top-right of the desktop
  by default. Settings → Desktop & Dock → **Desktop Widgets** turns
  the whole stack off or on and has a switch for each card (Clock,
  Calendar, Weather, Reminders, Up Next); changes apply immediately,
  are kept for your next login, and turning widgets off keeps your
  choices.
- **Lock screen**: full-screen, verifies your real password via PAM.
- **Authentication sheet**: when a system action needs administrator
  authentication (installing apps, changing the time zone, …), Markhor
  shows its own macOS-style sheet with the action's message, your
  account picture and name (pick another admin account when several
  are offered), and a masked password field. The password goes only
  to polkit's setuid helper, which checks it via PAM — Markhor never
  verifies or stores it. Enter authenticates, Esc cancels; a wrong
  password shakes the sheet and lets you retry. If the Markhor agent
  cannot register with polkit, the session falls back to lxpolkit
  and says so in the session log.

## Terminal

The Terminal window can be split while it is open, like macOS
Terminal's Cmd+D: **Ctrl+Alt+D** splits side by side and
**Ctrl+Alt+E** splits stacked (Ctrl+Shift+Right / Ctrl+Shift+Down
also work; Ctrl+B then `|` or `-` for tmux users). Drag a divider
to resize panes. Each new pane opens the same styled shell in the
current pane's folder. Closing the window ends its panes — nothing
is left running behind it. Right-clicking the Terminal icon offers
pre-split windows, and Minder's open-terminal-here opens the same
split-capable Terminal in that folder. **Ctrl+Shift+T** opens a new
tab with the same split-capable shell (in the current folder), and
closing a tab or the window ends its panes. Like macOS Terminal
there is no menu bar inside the window; Settings → Appearance →
"Show Terminal menu bar" turns one on. If tmux is not installed the
Terminal still opens as a single pane; `markhor-terminal --plain` (or
`MARKHOR_TERMINAL_NO_TMUX=1`) forces that single-pane mode, tabs
included.

## Minder

Places sidebar, breadcrumbs, thumbnails, double-click to open.
Four views (Icons / List / Columns / Gallery), tabs, favourites and
tags in the sidebar (tags and favourites follow renames and moves),
Quick Peek preview (Space or right-click → Quick Peek; arrow keys
browse), search in this folder or everywhere, and drag-and-drop
within Minder and to other windows. Select a file and choose **Move
to Trash** (or press Delete); open the Trash place to **Put Back**
items to their original location or **Empty Trash**. The sidebar
divider is draggable and its width is remembered.

## Customising

Everything visual is a token: `~/.config/markhor/theme.toml` (colours,
mode, icon/cursor theme) and `~/.config/markhor/metrics.toml`
(sizes, fonts, radii, spacing) — edits reload live, no restart. Per-
component files (`dock.toml`, `notify.toml`, `files-ui.toml`, …) sit
beside them. Settings → Appearance also offers one-click theme
presets. See `docs/DEVELOPMENT.md` for the token rules.

Wallpaper: Settings → Wallpaper shows a desktop preview at your
screen's exact aspect and offers Fill / Fit / Stretch / Centre /
Tile, All Places or This Place scope, Recents, the built-in
Aurora Light/Dark pair (which swaps with Light/Dark appearance),
your own PNG/JPEG/WebP photos, and solid colours/gradients.
Switching Light/Dark never replaces a custom wallpaper. The
choice lives in `~/.config/markhor/wallpapers.toml` (v2:
`[default]`, `[space.N]` overrides, `[[recents]]` — see
`docs/CUSTOMISATION.md`); the desktop, lock screen and screen
saver all read it, and changes repaint live. One wallpaper
covers the whole display: per-display wallpapers and Span need
a multi-display model Markhor does not have yet.

## Command line

`markhorctl` drives a running session: `markhorctl wm tile left`,
`markhorctl wm space 2`, `markhorctl wm mission-control`, `markhorctl notify center`,
`markhorctl launcher spotlight`, `markhorctl theme set-mode dark`,
`markhorctl session status`, `markhorctl session plugins`, `markhorctl probes`.
Back up Markhor's own config with `markhorctl config backup <dir>`
and restore it with `markhorctl config restore <dir>` (dev; config
dir only, never other desktops' settings).
