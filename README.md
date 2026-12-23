<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/markhor-circle-white.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo/markhor-circle.svg">
    <img src="assets/logo/markhor-circle.svg" width="180" alt="Markhor logo — a leaping markhor in a circle">
  </picture>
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

> **Markhor 0.1.1** (2026-12-17) — the current release, fixing the
> fresh-install bugs a real server caught in 0.1 (a dependency that
> blocked Ubuntu, black Dock corners on older Xorg, hidden desktop
> widgets). **0.1.4 is in development** on `dev`: the Dock rebuilt
> to a measured 60 fps (pointer lag ~0, was up to 0.9 s in debug),
> animations back everywhere including compositor-off/RDP (window
> open/maximise, Places, Notice Center, lock, Settings pages), and
> real Settings sliders for animation speed/intensity, Dock opacity,
> magnification and bounce — on top of 0.1.2/0.1.3 (Minimal login,
> widget switches, spacing fixes, six logo wallpapers). Not a
> published download yet; 0.1.1 below is the release.
> Versioning continues upward: **0.1, 0.1.1, 0.1.2, 0.1.3, 0.1.4, 0.2, …**
> Website: https://markhor.nxtsdev.com/
> The long 0.0.x series before it is development history,
> recorded version by version in `STATUS.md`, known limits
> included. Markhor is usable and heavily proof-tested (hundreds
> of unit tests plus scripted screenshot/interaction gates in
> `scripts/`), but this is a first release series, not a stable one.
> Expect rough edges.

## A note before you install

This project was started as a **hobby**, so **errors and issues
are expected**. It is being done using **AI-assisted coding**,
human-directed by **Mehtab (NXTSDEV)** — the design decisions,
the testing, the screenshots that get sent back with "fix the
spacing", and the final say are human; a lot of the code is
written with AI assistance, then built, tested and proof-gated
before it ships. That is stated plainly here rather than hidden,
because you should know what you are running.

What that means in practice: the test suite and the scripted
proofs are real and you can run them yourself, the known limits
are written down instead of papered over, and there will still be
bugs the proofs did not catch — especially on hardware and
distros it has not been tried on. **Issues are welcome**, and so
are fixes: see [`CONTRIBUTING.md`](CONTRIBUTING.md). If you need
a desktop that never surprises you, use a mature one and try
Markhor in a VM or a second session first.

## Watch the elements

[![Markhor Desktop — Elements: 85-second animated tour of the design system (click to play)](docs/video/markhor-elements-poster.jpg)](https://github.com/mahtab2003/Markhor/blob/dev/docs/video/markhor-elements-720p.mp4)

**[Markhor Desktop — Elements](https://github.com/mahtab2003/Markhor/blob/dev/docs/video/markhor-elements-720p.mp4)**
(1:25, 720p, 5.2 MB, voiceover with captions burned in) — tokens,
the glass Dock assembling, Settings, wallpapers and apps, animated
from Markhor's real tokens, logo, icons and wallpapers. Honestly a
motion-graphics explainer, not a live screen recording. Also on the
[website](https://markhor.nxtsdev.com/#video).

## Screenshots

| Light | Dark (compositor off, as in a remote session) |
|---|---|
| ![Markhor desktop, light](docs/screenshots/dev-highlands-website/desktop-light.png) | ![Markhor desktop, dark](docs/screenshots/dev-highlands-website/desktop-dark-comp-off.png) |
| ![Settings — About (current development build)](docs/screenshots/dev-highlands-website/about-light.png) | ![Lock screen, dark](docs/screenshots/dev-highlands-website/lock-dark.png) |

Screenshots above were re-captured on 18 December 2026 from the
current development build (0.1.4 in development, Markhor Highlands
default wallpaper, demo user Alex); 0.1.1 is the current release
and still opens on Aurora. More, including the customisable login
screen, in `docs/screenshots/dev-highlands-website/` (historical sets kept alongside). These are scripted proof screenshots of the
real session, not mock-ups.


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

## Install (Debian / Ubuntu, .deb)

Download `markhor_0.1.1_amd64.deb` (25,029,046 bytes, SHA-256
`92d43fcc4d111d862dc341fec3aa88afcccd62d66d9dbc5e21339889efe20fa9`)
and `SHA256SUMS-0.1.1` from the
[v0.1.1 release](https://github.com/mahtab2003/Markhor/releases/tag/v0.1.1)
— do not use a 0.1 package; its dependency bug made it not
installable on Ubuntu — verify, and install:

```sh
sha256sum -c SHA256SUMS-0.1.1
sudo apt install ./markhor_0.1.1_amd64.deb
```

`apt install ./…` pulls the dependencies (fonts-inter, libpam,
cairo/pango, librsvg2-bin, x11-xserver-utils) for you; plain
`dpkg -i` does not. Then log out and pick **Markhor** in your
display manager's session menu. Markhor is an **X11** session —
it does not replace a Wayland compositor, and your existing
desktop stays installed and selectable. From a TTY, `markhor`
starts the supervisor. To remove it: `sudo apt remove markhor`
(your `~/.config/markhor` is left alone).

The 0.1.1 .deb is amd64. From 0.1.4 there are also `arm64`,
`armhf` (Raspberry Pi) and `i386` packages — see
[docs/MULTI-ARCH.md](docs/MULTI-ARCH.md) for the support matrix
and Pi install notes. Or, if you would rather see what you are
running, build it:

## Build from source

Debian/Ubuntu, X11. You need a Rust toolchain plus cairo/pango
development libraries, `librsvg2-bin`, `fonts-inter` and PAM headers
(or the system `libpam` — see `tools/lib/`).

```sh
cargo build --release        # CARGO_BUILD_JOBS=2 on small machines
cargo test
sh scripts/package.sh        # builds markhor_<version>_<arch>.deb
```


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
Settings. See the [customisation guide](docs/CUSTOMISATION.md) (tokens,
presets, positioning, the login screen, recipes), the
[user guide](docs/USER-GUIDE.md) and
[`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).

## Known issues in 0.1.1

Honest list, not exhaustive — `STATUS.md` has the full record.

- **No display-manager greeter of its own.** The customisable
  login screen is Markhor's PAM lock screen; the screen before
  you log in still belongs to LightDM/xrdp. Opt-in styling files
  ship in `/usr/share/markhor/greeter` (never auto-applied, not
  yet tested against a live LightDM/xrdp).
- **X11 only.** No Wayland session.
- **No Secret Service of its own** yet; GTK3 built-in choosers,
  Qt apps and ScreenCast get theme/portal integration, not a
  fully Markhor-drawn surface.
- Wallpaper **Span** and per-display wallpapers are deferred;
  login wallpaper slideshow and entrance animations too.
- Some hardware paths (brightness, Bluetooth, battery, printers,
  polkit correct-password on every setup) are probe-, fixture- or
  simulation-proved rather than proved on a wide range of real
  machines. Tiles appear only when the hardware does, and say so
  when it does not.
- Tested mainly on Debian/Ubuntu, including compositor-off remote
  (RDP/Xvfb) sessions. Other distros, HiDPI mixes and multi-GPU
  setups will find bugs. Please report them.
- It is a hobby project built with AI-assisted coding (above):
  expect errors, and keep your previous session installed.

## Contributing

Issues, fixes, themes and docs welcome — branch from `dev`, pull
request to `dev`. Build/test instructions, the token and spacing
rules, asset licence rules and the no-Apple-assets rule are in
[`CONTRIBUTING.md`](CONTRIBUTING.md).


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

## The complete manual (PDF)

One document, five books: **Getting Started Guide, Instruction Manual
and Guide, Operating Instructions, Reference Manual** (every
configuration file, all 220 metric tokens, `markhorctl`) and
**Service and Repair Manual** — plus the licence and the no-liability
terms. 46 pages, A4, for Markhor 0.1.1 (screenshots refreshed 18 December 2026 from current development):

**[Download markhor-manual.pdf](https://raw.githubusercontent.com/mahtab2003/markhor-website/dev/assets/markhor-manual.pdf)**
(2.5 MB, linked from the website's Downloads and Guides pages).
Read the notice on page 3 before installing.

## No warranty and no liability

**Markhor is a hobby project**, developed with AI-assisted coding under human direction by Mehtab Hassan (NXTSDEV). **Errors and issues are expected.** It is a first release, not a stable or commercially supported product, and no support, maintenance or fitness for any particular purpose is promised.

Markhor, this manual and the Markhor website are provided **“AS IS”, without warranty of any kind, express or implied** — including, but not limited to, any implied warranties of merchantability, fitness for a particular purpose, title or non-infringement. The entire risk as to the quality and performance of the software is with you.

**NXTSDEV, Mehtab Hassan and the contributors retain no liability whatsoever for damages of any sort arising from the use, installation, inability to use, or misuse of Markhor** — including data loss or corruption, system or hardware damage, loss of profits or any other financial loss, business interruption, loss of goodwill, and any indirect, incidental, special, exemplary or consequential damages — **even if advised of the possibility of such damages**. If the software proves defective, you assume the entire cost of any servicing, repair or correction.

**Use it entirely at your own risk. Back up your data before installing**, keep your existing desktop session installed, and try Markhor in a virtual machine or a second session first if the machine matters to you.

This notice is aligned with **sections 15 (Disclaimer of Warranty) and 16 (Limitation of Liability) of the GNU General Public License, version 3**, under which Markhor is licensed (GPL-3.0-or-later). The full licence text is in the repository. Where applicable law does not allow a limitation of liability in full, liability is limited to the greatest extent that law permits.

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
