# Mac-resemblance programme (owner order, 2026-12-26)

Checkpointed batches, X11 only, **no release until the owner
says so** — no version bump, no .deb release, no announcement
from this programme. Each batch: implementation, unit tests,
Xvfb screenshot proof (demo identity Alex), local commit, push
to public `dev`. Honest scope per batch: what is real, what is
bounded, what is not claimed.

Proof screenshots: `docs/screenshots/mac-resemblance/` (local
tree; proof scripts regenerate them, per the public screenshots
policy). Proof scripts: `scripts/mac-resemblance-batchN-proof.sh`.

## Batch 1 — Moonlight: content search, calculator, units, dictionary, actions ✅

Already present before this batch: app/file-name/notes-content/
contacts search, shared calculator engine, basic unit conversion.

Added:
- **File content search**: bounded live scan of text-like files
  under home (≤512 KiB/file, ≤200 reads, ≤4000 visited, hidden
  and build dirs skipped, binary sniffed out), shown after name
  hits as `Contents · <matching line>`, deduped. This is not an
  index daemon; on a very large home the caps bound the query
  instead of hanging it. Queries under 3 chars do not scan.
- **Calculator**: `15% of 200`, `20 percent of 50`, bare
  function calls (`sqrt(144)`), on top of the existing engine.
  Enter copies the result (xclip/xsel; logged no-op if absent).
- **Units**: long-form aliases (`5 feet to metres`,
  `72 fahrenheit in celsius`), `in` separator, speed/area/
  energy/power kinds. No currency (no live rates — not faked).
- **Dictionary**: `define serendipity`, `serendipity
  definition`, or a bare known word. Built-in starter lexicon
  (~80 original short definitions, `dictionary.tsv` in
  markhor-search) — **not** a full English dictionary; users
  extend/override via `~/.local/share/markhor/dictionary.tsv`
  (word<TAB>definition, user entries win). Enter copies.
- **System actions**: Lock Screen, Sleep (systemctl suspend),
  Empty Trash (same store as Dock), Dark/Light Mode, Do Not
  Disturb toggle (notify.toml), Take Screenshot, Open Settings,
  Mission Deck (WM IPC). Each runs the real mechanism.
- Settings → Moonlight gained Dictionary and System Actions
  toggles (search.toml `dictionary`/`actions`, read live).

Tests: `cargo test -p markhor-search` 11 passed (5 new).
Proof: `scripts/mac-resemblance-batch1-proof.sh` —
batch1-moonlight-{dictionary,content,action}.png, visually
verified (definition row; content hit with snippet).

## Batch 2 — Minder: column view, Quick Peek, tags, Get Info, spring-loaded folders ✅

Already present: column view (ancestor columns, Ctrl+3),
Quick Peek on Space with arrow browsing, Get Info window
(kind/size/dates/permissions/Open With), 4 built-in tags with
sidebar filtering, spring-loaded **tabs**.

Added:
- **Spring-loaded folders**: dragging files over a folder
  entry (icon/list/column) or sidebar favourite for the spring
  delay (`spring_tab_delay_ms` token, 600 ms) navigates into
  it while the drag (grab/ghost/payload) continues, so files
  can be carried through nested folders. Current folder and
  dragged items never spring; Places/Trash never spring.
  Pure decision fn + tests; `FILES_FOLDER_SPRING*` log lines.
- **Custom tags**: Tags submenu gains "New Tag…" (prompt,
  validated 1–24 chars, no comma/slash), applied to the
  selection and persisted in files.json. Custom names appear
  in the sidebar, context menu and smart-folder tag field
  with a stable hash colour; a custom tag exists while at
  least one item carries it. Built-ins unchanged.

Tests: `cargo test -p markhor-files` 31 passed (2 new, 1
updated for custom-tag validity).
Proof: `scripts/mac-resemblance-batch2-proof.sh` —
batch2-minder-{column,quickpeek,getinfo}.png, visually
verified (columns + custom "Urgent" tag in sidebar; Quick
Peek preview of readme.txt).

## Batch 3 — Traffic lights, Option-zoom, drag-to-top, Stage Manager ✅

Already present: traffic-light glyphs (× − +) on cluster
hover, double-click titlebar maximise, Mission Deck/Spaces.

Added/changed:
- **Green button mac semantics**: plain click = full screen,
  Option(Alt)+click = zoom (maximise/restore); either exits
  full screen. (Was: plain click maximised.) Double-click
  titlebar still maximises; `markhorctl wm zoom/fullscreen`
  unchanged.
- **Drag-to-top maximise**: titlebar drag released at the
  work-area top edge (+2 px slack) maximises; dragging a
  maximised window still un-maximises as before.
- **Stage Manager grouping**: `markhorctl wm stage-manager`
  toggles (persisted `wm.toml stage_manager`, read at WM
  start). When on, focusing a window minimises other apps'
  visible windows on that desktop; the focused app's windows
  restore when it takes the stage again; switching off
  restores everything it hid. Always-on-top overlays and
  other desktops are untouched. Honest limit: no left-edge
  recent-apps strip yet — grouping behaviour only; the
  Control Center toggle lands in batch 4.

Tests: `cargo test -p markhor-wm` 21 passed (3 new pure
wmcore tests).
Proof: `scripts/mac-resemblance-batch3-proof.sh` —
batch3-wm-{two-apps,traffic-hover,stage-manager}.png,
visually verified (glyphs on hover; Files hidden leaving
Calculator on stage).

## Batch 4 — Control Hub Focus modes + Stage Manager tile ✅

Already present: Wi-Fi/Bluetooth/Sound/Brightness/Dark/
Focus(DND)/Night tiles wired to real backends, Focus schedule.

Added:
- **Focus modes**: Do Not Disturb, Work, Personal, Sleep
  (`notify.toml focus_mode`; legacy `dnd` bool kept in sync).
  Work/Personal/Sleep hold banners except critical urgency
  and apps in `focus_allow_<mode>` (case-insensitive); held
  banners still land in history. Pure decision in
  markhor-core (`focus_holds`, tested); markhor-notify
  enforces it (`BANNER_HELD reason=focus:<mode>`).
- **Control Hub**: Focus tile shows the active mode; disc
  click toggles DND/off, body click opens the Focus list
  (Off + 4 modes, header switch). New **Stage Mgr** tile
  toggles Stage Manager via WM IPC (batch 3), hideable in
  Settings → Control Hub (`show_stage`). Moonlight's Do Not
  Disturb action now syncs `focus_mode` too.
- Honest limit: allow lists are config-edited
  (`focus_allow_work = ["Calendar"]` in notify.toml); no
  per-mode app-picker UI yet.

Tests: markhor-core 55, markhor-control 7, markhor-notify 9
passed (1 new core test).
Proof: `scripts/mac-resemblance-batch4-proof.sh` —
batch4-control-{tiles,focus}.png, visually verified (Focus
tile "Work"; Focus list with Work On).

## Batch 5 — Dock recents, stacks, App Exposé, Trash states ✅

Already present: recent apps section (3, `show_recents`),
Trash full/empty icon following the real count, Empty Trash.

Added:
- **Downloads stack**: Dock item before Trash (when
  ~/Downloads exists; `dock.toml show_stack`, Settings →
  Desktop & Dock toggle). Click opens a popup of the 8
  newest downloads (mtime-desc, hidden skipped) + Open
  Downloads Folder; entries open with the system handler.
  Honest limit: list popup, not the macOS fan/grid animation.
- **App Exposé**: Dock right-click on a running app gains
  "Show All Windows" (multi-window apps) opening Mission
  Deck filtered to that app's windows (WM `app-expose` IPC),
  plus a Windows submenu listing titles to activate directly.
- **Trash state**: context menu shows "N items in Trash".

Tests: markhor-dock 12, markhor-wm 21 passed (1 new).
Proof: `scripts/mac-resemblance-batch5-proof.sh` —
batch5-dock{,-stack}.png, visually verified (stack icon +
full Trash; popup newest-first).

## Batch 6 — UI sounds + startup chime (off by default) ✅

Added:
- Original synthesized WAVs (`assets/sounds/`: click, pop,
  trash, screenshot, error, startup arpeggio — no vendor
  sounds), installed to `/usr/share/markhor/sounds` by
  package.sh.
- `markhor_core::play_ui_sound`: gated by `sound.toml`
  `ui_sounds` / `startup_chime`, **both default off** —
  silence unless the user opts in, setting respected
  exactly. Playback via paplay/pw-play/aplay; missing
  player/file is a logged no-op.
- Wired events: Empty Trash (Dock), screenshot saved.
  Startup chime plays at session start only when enabled.
- Settings → Sound: "User interface sounds" and "Startup
  chime" switches + Play Chime preview.

Tests: markhor-core 56 passed (1 new).
Proof: `scripts/mac-resemblance-batch6-proof.sh` —
batch6-settings-sound.png (both toggles off by default).
Audio itself is unproven on real hardware (Xvfb has no
sound service; stated, not faked).

## Batch 7 — Dynamic wallpaper by time + screen saver style ✅

Already present: wallpaper store (per-Place, light/dark
pairing, modes), saver with blurred wallpaper + clock +
Ken Burns, idle start, lock-on-wake.

Added:
- **Dynamic wallpaper**: `[dynamic]` in wallpapers.toml
  (enabled, day/night files, day/night start minutes;
  defaults Aurora light 07:00 / dark 19:00). When enabled
  it replaces the default spec by local time; per-Place
  overrides still win. The WM's 250 ms spec re-check makes
  the switch land live with the existing crossfade.
  Settings → Wallpaper toggle + current pair/times line;
  other pictures/times via the [dynamic] table (stated).
- **Saver style**: Settings → Screen Saver Style segmented
  control — Wallpaper (existing) or Clock (big clock/date
  on solid dark, `lock.toml saver_style`).

Tests: markhor-theme 35 passed (1 new).
Proof: `scripts/mac-resemblance-batch7-proof.sh` —
batch7-dynamic-wallpaper.png (forced night file) and
batch7-saver-clock.png, visually verified.

## Batch 8 — Typography smoothing settings ✅

Already present: font family/size tokens, Pango/Cairo text
rendering in markhor-render, grayscale AA for the Calendar
tile's transparent raster.

Added:
- Metrics tokens `text_antialias`
  (`system|gray|subpixel|none`), `text_hinting`
  (`system|none|slight|medium|full`) and
  `text_subpixel_order` (`rgb|bgr|vrgb|vbgr`) in
  metrics.toml. Defaults are `system`/`system`/`rgb`, so
  existing profiles keep fontconfig/Pango defaults.
  Unknown hand-edited values normalise to `system`.
- markhor-render applies the tokens as real Cairo
  FontOptions before creating every Pango layout, with a
  200 ms mtime-throttled cache keyed to theme.toml +
  metrics.toml (live changes, no per-layout file I/O).
  The Calendar tile still forces grayscale AA because
  subpixel fringes show on its transparent raster.
- Settings → Appearance: Text smoothing and Hinting
  segmented controls, plus Subpixel order shown only in
  Subpixel mode. Honest limit stated in-page: this applies
  to Markhor text; other apps keep their own font settings
  (no fake system-wide claim).

Tests: markhor-theme 36 passed, markhor-render 38 passed
(1 new each: token normalisation; Cairo option mapping +
options landing on a real context).
Proof: `scripts/mac-resemblance-batch8-proof.sh` —
batch8-settings-appearance.png (Subpixel/Slight/BGR
selected), visually verified.

## Batch 9 — Gestures: libinput trackpad settings + keyboard equivalents ✅

Already present: natural scrolling, tap-to-click,
acceleration speed/profile via xinput/libinput with login
re-apply; rebindable global shortcuts; Mission Deck
Ctrl+Up, Places Ctrl+1..4, Moonlight/Markpad shortcuts.

Added:
- **Real libinput trackpad settings** in Settings →
  Mouse & Trackpad, shown only when a device reports the
  property: Click method (Button areas/Clickfinger),
  Scroll method (Two-finger/Edge/Button), Middle-button
  emulation, Disable while typing, Tap and drag, Drag
  lock, Left-handed. Applied live via xinput, persisted
  in mouse.toml only after a device accepts, re-applied
  at login by markhor-session. Only allow-listed values
  from `markhor_core::trackpad` ever reach xinput.
- **Keyboard equivalents** for gestures X11 cannot
  deliver, all rebindable in Settings → Keyboard:
  App Exposé Ctrl+Down, Show Desktop Super+D,
  Stage Manager Ctrl+Alt+S, Control Hub Super+C,
  Previous/Next Place Ctrl+Left/Right.
- Honest limit stated in-page: three/four-finger swipes
  and pinch are not delivered to X11 by libinput, so
  Markhor does not offer or fake them.

Tests: markhor-core 58 passed (2 new), markhor-wm 21,
markhor-session 15, markhor-settings 35 (parser covered).
Proof: `scripts/mac-resemblance-batch9-proof.sh` —
batch9-settings-trackpad.png, visually verified.
Fixture disclosed in the script: stub xinput reporting a
trackpad (this host has none); real trackpad hardware
remains unproven.

## Batch 10 — Clipboard history + sync codec; phone sync honestly absent ✅

Already present: ICCCM clipboard text/files/image in
markhor-appkit, Minder file clipboard, Moonlight
copy-on-Enter, local notification daemon/history.

Added:
- **Local clipboard history**: new `markhor-clipboard`
  session component polls the X11 CLIPBOARD selection
  for text changes (dedicated process, so selection
  event pumping cannot steal launcher/notify events)
  and records into
  `~/.local/share/markhor/clipboard-history.json`.
  Privacy limits: text only, newest 50, 64 KiB/entry,
  dedupe/move-to-front, empty/NUL/oversized rejected,
  owner-only 0600 file, write-then-rename.
- **Controls**: Settings → Moonlight gains Clipboard
  History result toggle, Record Clipboard History,
  Pause Clipboard History and Clear Clipboard History
  (with live count), backed by clipboard.toml and read
  live by the watcher. Pausing forgets the current
  selection so stale paused-period text is not recorded
  on resume.
- **Recall**: Moonlight searches history (`clipboard`,
  `clip …`, `paste …`, or entry-text match); Enter
  copies the entry back via xclip/xsel.
- **Sync codec only**: versioned JSON `SyncMessage`
  (clipboard-text/notification) with strict validation,
  exercised by `markhor-clipboard --export/--import`
  through a local file. This is a real codec seam, not
  a network protocol.
- **Honest limit**: phone clipboard sync and phone
  notifications are NOT available — Markhor has no
  phone companion app, pairing flow, authentication,
  encryption or transport. Settings states this plainly;
  no fake pairing UI was built.

Tests: markhor-core 62 passed (4 new clipboard tests),
markhor-search 11, markhor-session 15; clipboard/
launcher/settings build.
Proof: `scripts/mac-resemblance-batch10-proof.sh` —
real xclip text recorded by the watcher, export/clear/
import round-trip asserted, and
batch10-settings-moonlight-clipboard.png visually
verified (Clear shows the 1 recorded entry).

## Programme status

All 10 batches implemented, checkpointed in this file,
committed locally and pushed to public `dev` per batch.
No version bump and no release were made; that remains
Mehtab's call. Remaining honest limits are recorded per
batch above (no full dictionary/currency, no Stage
Manager strip, no Dock fan animation, audio/trackpad/
real-hardware unproven, no multitouch gestures on X11,
no phone sync/notifications).
