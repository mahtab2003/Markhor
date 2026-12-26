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

> **Markhor 0.1.4.1** (24 December 2026) — the current release, a
> small step after 0.1.4 (23 December). It batches the two rounds
> the owner asked for after testing 0.1.4: a **performance round**
> (SVG glyphs/icons rasterised in-process via librsvg instead of
> forking `rsvg-convert` before first paint — Settings went from
> 129 execve at start to 1; no `which` forks; stripped opt-level-3
> binaries, ~21–29% smaller; session token applies off the startup
> path; remote-motion scale 0.65 so compositor-off/RDP animation
> takes a third fewer frames) and **Player as a single integrated
> window** (video stage embedded in the Player window with every
> control in-window — play/pause, seek bar and clock, volume/mute,
> fullscreen, open file/URL, playlist/recents/chapters/subtitles/
> speed; stage click pauses, double-click is fullscreen). 676 unit
> tests pass; the Player integrated-window proof and the
> daily-driver gate were re-run before release. Honest limits are
> below and in the [0.1.4.1 release notes](docs/RELEASE-0.1.4.1.md):
> the ARM/i386 packages are qemu-smoke-tested, not yet run on real
> Pi or 32-bit hardware, and 96 hardware audit rows remain
> untestable here. Versioning goes slowly upward: **0.1, 0.1.1,
> 0.1.4, 0.1.4.1, then small 0.1.4.2-style steps**; 0.2 is a bigger
> milestone, not a few fixes. Website: https://markhor.nxtsdev.com/
> 0.1.4 itself batched everything since 0.1.1 (17 December): the
> Minimal login redesign, desktop-widget switches, six Markhor logo
> wallpapers with **Markhor Highlands** as the fresh-profile
> default, Dock at a measured 60 fps with animations everywhere
> again, a full 885-row one-by-one audit and its fix rounds, and
> packages for **four architectures — amd64, arm64, armhf
> (Raspberry Pi) and i386**. The long 0.0.x series before 0.1 is
> development history, recorded version by version in `STATUS.md`,
> known limits included. Markhor is usable and heavily
> proof-tested (hundreds of unit tests plus scripted
> screenshot/interaction gates in `scripts/`), but this is a first
> release series, not a stable one. Expect rough edges.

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

## Screenshots

| Light | Dark (compositor off, as in a remote session) |
|---|---|
| ![Markhor 0.1.4 desktop, light, Highlands wallpaper](docs/screenshots/v0.1.4/desktop-light.png) | ![Markhor 0.1.4 desktop, dark, compositor off](docs/screenshots/v0.1.4/desktop-dark-comp-off.png) |
| ![Settings — About, Markhor 0.1.4](docs/screenshots/v0.1.4/about-light.png) | ![Lock screen, dark, demo user Alex](docs/screenshots/v0.1.4/lock-dark.png) |

More, including the customisable login screen, in
`docs/screenshots/`. These are scripted proof screenshots of the
real 0.1.4 session (demo user Alex, Markhor Highlands default
wallpaper; the desktop is unchanged in 0.1.4.1 apart from Player
and performance), not mock-ups.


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
  (Markhor's own LightDM greeter ships opt-in; an administrator
  enables it, the package never switches it on.)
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

**Quick install** — detects your architecture, downloads the
right `.deb` from the GitHub release, verifies its SHA-256 against
the release `SHA256SUMS`, and installs it with apt:

```sh
curl -fsSL https://raw.githubusercontent.com/mahtab2003/Markhor/dev/install.sh | sh
# options: sh -s -- --version 0.1.4.1 --arch arm64 --dry-run --yes
#          sh -s -- --from-source   (clone + build the .deb, needs Rust)
```

Or manually: 0.1.4.1 ships four packages — `amd64`, `arm64`, `armhf`
(Raspberry Pi 2/3/4/5 with a 32-bit OS) and `i386`. Check yours
with `dpkg --print-architecture`, then download
`markhor_0.1.4.1_<arch>.deb`, `SHA256SUMS-0.1.4.1` and
`markhor-manual.pdf` from the
[v0.1.4.1 release](https://github.com/mahtab2003/Markhor/releases/tag/v0.1.4.1)
(package sizes and SHA-256 values are listed there and on the
[downloads page](https://markhor.nxtsdev.com/downloads.html);
they are deliberately not printed in this README, because this
README ships inside the .deb). Do not use a 0.1 package; its
dependency bug made it not installable on Ubuntu. Verify, then
install:

```sh
sha256sum -c SHA256SUMS-0.1.4.1   # your package must say OK
sudo apt install ./markhor_0.1.4.1_amd64.deb   # or _arm64 / _armhf / _i386
```

`apt install ./…` pulls the dependencies (fonts-inter, libpam,
cairo/pango, librsvg2-bin, x11-xserver-utils) for you; plain
`dpkg -i` does not. Then log out and pick **Markhor** in your
display manager's session menu. Markhor is an **X11** session —
it does not replace a Wayland compositor, and your existing
desktop stays installed and selectable. From a TTY, `markhor`
starts the supervisor. To remove it: `sudo apt remove markhor`
(your `~/.config/markhor` is left alone).

System floor: Debian **bookworm** (12) or newer / Ubuntu 24.04+
on every architecture; the packages are linked against bookworm
libraries. Pi 1 / Zero / Zero W (ARMv6) cannot run Markhor — see
[docs/MULTI-ARCH.md](docs/MULTI-ARCH.md) for the support matrix,
which package a Pi needs, and the honest status (ARM/i386 are
qemu-smoke-tested, not yet run on real Pi/32-bit hardware).
Or, if you would rather see what you are running, build it:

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

## Known issues in 0.1.4.1

Honest list, not exhaustive — `STATUS.md` has the full record.
Unreleased `dev` since 0.1.4.1 adds Markhor's own Secret
Service (`markhor-secrets`), its own opt-in LightDM greeter
(`markhor-greeter`, never auto-enabled, not yet proven on a
real LightDM seat), and Player live mpv IPC controls with
ffplay pre-map adoption; none of that is in the 0.1.4.1
packages below until the next release. See
`docs/SECRET-SERVICE-AND-GREETER.md` and
`docs/KNOWN-LIMITS.md`.

- **No display-manager greeter of its own in 0.1.4.1.** The
  customisable login screen is Markhor's PAM lock screen; the
  screen before you log in still belongs to LightDM/xrdp.
  Opt-in styling files ship in `/usr/share/markhor/greeter`
  (never auto-applied). The own greeter is in unreleased
  `dev`, opt-in only.
- **X11 only — by decision, not by omission.** Markhor is an
  X11 desktop; there is no Wayland session and none is
  planned (owner decision, 2026-12-26). It runs on Xorg/Xvfb/
  XRDP and coexists with a Wayland desktop installed beside
  it; Wayland-only apps need XWayland or that other session.
- **No Secret Service of its own in 0.1.4.1** (own daemon in
  unreleased `dev`, plain sessions only, no keyring import);
  GTK3 built-in choosers, Qt apps and ScreenCast get
  theme/portal integration, not a fully Markhor-drawn surface.
- Wallpaper **Span** and per-display wallpapers are deferred;
  login wallpaper slideshow and entrance animations too.
- Some hardware paths (brightness, Bluetooth, battery, printers,
  polkit correct-password on every setup) are probe-, fixture- or
  simulation-proved rather than proved on a wide range of real
  machines. Tiles appear only when the hardware does, and say so
  when it does not. Of the 885-row one-by-one audit, 96 rows are
  hardware paths that could not be tested in this environment at
  all, and 18 rows are partial (including the StatusNotifier
  tray, ScreenCast portal and CJK IME — see
  `docs/KNOWN-LIMITS.md`).
- **ARM and i386 packages are not yet hardware-tested.** They are
  cross-built against bookworm and smoke-tested under qemu-user;
  GPU/Xorg behaviour, performance and thermals on a real
  Raspberry Pi are unproven until someone runs it there. Keep
  your existing session installed and report what you find.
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
configuration file, all 232 metric tokens, `markhorctl`) and
**Service and Repair Manual** — plus the licence and the no-liability
terms. 47 pages, A4, for Markhor 0.1.4.1 (multi-arch /
Raspberry Pi install, Highlands default, Player integrated
window, performance notes):

**[Download markhor-manual.pdf](https://raw.githubusercontent.com/mahtab2003/markhor-website/dev/assets/markhor-manual.pdf)**
(the same clean PDF attached to the v0.1.4.1 release and
linked from the website's Downloads and Guides pages).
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
