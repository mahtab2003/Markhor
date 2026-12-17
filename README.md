<p align="center">
  <img src="assets/logo/markhor-circle.svg" width="180" alt="Markhor logo — a leaping markhor in a circle">
</p>

<h1 align="center">Markhor</h1>

<p align="center">
  A macOS-inspired desktop environment for Linux (X11), written in Rust.<br>
  By <strong>NXTSDEV</strong> · GPL-3.0-or-later
</p>

Markhor is named for the markhor, the spiral-horned wild goat of the
Hindu Kush and the national animal of Pakistan. It is a complete,
token-driven desktop: a framing window manager with its own
compositor, a menu bar, a Dock, and a full set of first-party apps —
with every size, colour, radius, duration and spacing value living in
live-reloaded TOML tokens instead of hard-coded numbers.

> **Status: 0.0.x, in active development.** Markhor is usable and
> heavily proof-tested (hundreds of unit tests plus scripted
> screenshot/interaction gates in `scripts/`), but it has not had a
> stable release yet. Expect rough edges, and read `STATUS.md` for the
> honest, version-by-version record — including the known limits.

## What's inside

- **Window manager + compositor** — traffic-light titlebars, drag /
  resize from every edge, tiling, minimise effects (including the
  Magic Lamp), per-Place wallpapers, damage-region compositing, and a
  clean compositor-off path for remote sessions.
- **Menu bar** — the Markhor menu, the focused app's real global
  menus, honest status items (only when the hardware exists),
  **Control Hub** and **Moonlight** buttons, clock with **Notice
  Center**.
- **Dock** — pinned and running apps, magnification, drag to resize,
  auto-hide, floating-overlay or reserved-space, Trash.
- **Markpad** — full-screen app grid with search. **Moonlight** —
  search apps, files, notes and contacts, with a calculator and unit
  conversion. **Mission Deck** — every window as a live thumbnail,
  with **Places** (workspaces) and **Hot Edges**.
- **Minder** — the file manager: tabs, icon/list/column/gallery
  views, tags, smart folders, **Quick Peek**, Trash, drag and drop.
- **System Settings** — real controls only, no dead toggles:
  appearance, theme editor, wallpaper (fill/fit/stretch/center/tile),
  Dock, menu bar, network, Bluetooth, sound, displays, keyboard,
  mouse, battery, privacy, lock screen, notifications, Moonlight,
  users, default apps, printers, date & time, language, storage,
  software update, About. Multi-value fields open a preview modal
  with Apply/Cancel.
- **Apps** — Notes, Calendar, Reminders, Photos, Music, Player,
  Podcasts, Voice Notes, Contacts, Maps, Clock, Weather, Calculator,
  Preview, Screenshot, Fonts, Sticky Notes, Widgets and the
  **Markhor Store** (apt/PackageKit-backed, never runs the GUI as
  root).
- **Login / lock screen** (real PAM) you can restructure in
  Settings -> Login Screen: login box position and offsets,
  card / minimal / no box, user picture, clock, own wallpaper,
  logo, greeting, accent and power buttons, with a live preview.
  (Markhor ships no display-manager greeter yet, so the LightDM
  greeter before login stays LightDM's.)
- **Authentication**: polkit authentication sheet in
  Markhor's own style, xdg-desktop-portal backend, notifications
  service, screen saver, plugins, and `markhorctl` for scripting the
  session over IPC.

## Names

Markhor's features have their own names, close enough to feel
familiar, ours enough to be honest: **Minder** (files), **Moonlight**
(search), **Markpad** (app grid), **Mission Deck** (window overview),
**Control Hub**, **Notice Center**, **Markhor Store**, **Quick Peek**,
**Hot Edges**, **Places**, **Magic Lamp** minimise, **Sticky Notes**,
**Voice Notes**.

## Build and install

Debian/Ubuntu, X11. You need a Rust toolchain plus cairo/pango
development libraries, `librsvg2-bin`, `fonts-inter` and PAM headers
(or the system `libpam` — see `tools/lib/`).

```sh
cargo build --release        # CARGO_BUILD_JOBS=2 on small machines
cargo test
sh scripts/package.sh        # builds markhor_<version>_<arch>.deb
```

Install the .deb, then pick **Markhor** in your display manager's
session menu. From a TTY, `markhor` starts the supervisor.

Upgrading from the project's pre-rename builds: your configuration
and data are **copied** across automatically on first start
(`~/.config/markhor`, `~/.local/share/markhor`), with old binary
names in config files rewritten. The old directories are left
untouched, and nothing you already have in the new ones is
overwritten. The Debian package declares `Provides` / `Replaces` /
`Conflicts` for the old package name.

## Customising

Everything visual is a token: `~/.config/markhor/theme.toml` and
`~/.config/markhor/metrics.toml`, live-reloaded with no restart, plus
per-component TOML beside them, theme presets, and a Theme Editor in
Settings. See `docs/CUSTOMISATION.md`, `docs/USER-GUIDE.md` and
`docs/DEVELOPMENT.md`.

## Credits and licences

Markhor's own code, artwork, wallpapers, app icons and logo are
**GPL-3.0-or-later** (see `LICENSE`; full text in
`assets/licences/GPL-3.0.txt`), © NXTSDEV and contributors.

Bundled third-party assets keep their own licences — every one allows
redistribution and modification, and share-alike assets stay under
their own licence. Full audit, pinned commits and hashes:
[`THIRD_PARTY.md`](THIRD_PARTY.md). Licence texts: `assets/licences/`.

| Project | Author | Licence | Link |
|---|---|---|---|
| WhiteSur icon theme | Vince Liuice | GPL-3.0 | https://github.com/vinceliuice/WhiteSur-icon-theme |
| MacTahoe icon theme | Vince Liuice | GPL-3.0 | https://github.com/vinceliuice/MacTahoe-icon-theme |
| WhiteSur cursors | Vince Liuice | GPL-3.0 | https://github.com/vinceliuice/WhiteSur-cursors |
| Lucide icons | Lucide Contributors | ISC | https://github.com/lucide-icons/lucide |
| Feather icons (Lucide subset) | Cole Bemis | MIT | https://github.com/feathericons/feather |
| Bootstrap Icons | The Bootstrap Authors | MIT | https://github.com/twbs/icons |
| Inter (system font, not bundled) | Rasmus Andersson | SIL OFL 1.1 | https://github.com/rsms/inter |
| Rust dependencies | crates.io authors | MIT / Apache-2.0 / BSD / Zlib … | `assets/licences/RUST-DEPENDENCIES.md` |

No sounds, fonts or third-party source code are bundled; sounds and
fonts come from your system packages, and Rust crates are fetched at
build time.

## Disclaimer

Markhor is an independent open-source project by NXTSDEV. It is not
affiliated with, endorsed by, or sponsored by Apple Inc. macOS and
other Apple product names are trademarks of Apple Inc.; they are
mentioned here and in the comparison documents only to describe what
inspired the design. Markhor is macOS-*inspired* — it contains no
Apple code, artwork, fonts or assets, and its name, logo and feature
names are its own. Third-party names and icons in the credited icon
themes belong to their respective owners and are used only to
identify the applications they launch.
