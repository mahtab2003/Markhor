# Markhor 0.1.4 — release notes

**23 December 2026.** Markhor is a macOS-inspired desktop
environment for Linux (X11), written in Rust, by NXTSDEV.
GPL-3.0-or-later. Website: https://markhor.nxtsdev.com/

0.1.4 batches everything since 0.1.1 (17 December 2026). It is the
first multi-architecture release and the first to go through the
full one-by-one audit gate before publishing.

## Download and install

Four packages, one per Debian architecture. Check yours with
`dpkg --print-architecture`:

| Package | Machines | Size | SHA-256 |
|---|---|---|---|
| `markhor_0.1.4_amd64.deb` | 64-bit PCs | 28,946,586 bytes (27.6 MiB) | `a3d42f42636cb9781ff237976b05287a4de3db57479a0b5b771581c59e24862a` |
| `markhor_0.1.4_arm64.deb` | Raspberry Pi 3/4/5/Zero 2 W (64-bit OS), other ARM64 | 30,044,730 bytes (28.7 MiB) | `e90c1b296c9458a68ca20db301abf6af7902eeb18211158983b088206d8dc2ae` |
| `markhor_0.1.4_armhf.deb` | Raspberry Pi 2/3/4/5 (32-bit OS), other ARMv7 hard-float | 25,395,816 bytes (24.2 MiB) | `9b13bee9af338abf60c2469a3e8924198468e795f7d16d31f11eaf46e50df561` |
| `markhor_0.1.4_i386.deb` | 32-bit PCs (i686 and later) | 31,427,226 bytes (30.0 MiB) | `d07130928eada14b8e57816cd19764dba0eb33b8b548f6c45c0f486b67a87222` |

Plus `SHA256SUMS-0.1.4` (all four checksums) and
`markhor-manual.pdf` (47 pages, A4, 2,717,596 bytes, SHA-256
`033ea46202b20dc0538df3078b8c08f54fb9e61091ec831b677a6b8edc27dd1f`) from the
[v0.1.4 release](https://github.com/mahtab2003/Markhor/releases/tag/v0.1.4).
Verify before installing — a checksum that differs means do not
install the file:

```sh
sha256sum -c SHA256SUMS-0.1.4   # your package must say OK
sudo apt install ./markhor_0.1.4_amd64.deb   # or _arm64 / _armhf / _i386
```

`apt install ./…` pulls the dependencies (fonts-inter, libpam,
cairo/pango, librsvg2-bin, x11-xserver-utils); plain `dpkg -i`
does not. Then log out and pick **Markhor** in your display
manager's session menu. Markhor is an **X11** session; your
existing desktop stays installed and selectable. To remove:
`sudo apt remove markhor` (your `~/.config/markhor` is left alone).

System floor: Debian **bookworm** (12) or newer, Raspberry Pi OS
bookworm/trixie, or Ubuntu 24.04+, on every architecture — all
four packages are linked against bookworm libraries (strongest
required symbol `GLIBC_2.34`; the amd64 `markhor-session` carries
weak `GLIBC_2.39` pidfd references from Rust std, so bookworm may
print a harmless weak-version loader warning at session start —
it does not appear on trixie or Ubuntu 24.04+). Pi 1 / Zero /
Zero W (ARMv6) cannot run Markhor. Pi install notes and the full
support matrix: [MULTI-ARCH.md](MULTI-ARCH.md).

Do not use a 0.1 package: its dependency bug made it not
installable on Ubuntu. 0.1.1 is superseded by this release.

## What changed since 0.1.1

- **Four architectures.** amd64, arm64, armhf and i386 `.deb`s from
  the same code, cross-built against bookworm sysroots with an
  ELF-architecture guard in packaging. Raspberry Pi notes in
  [MULTI-ARCH.md](MULTI-ARCH.md).
- **Dock at a measured 60 fps, animations everywhere again** —
  including compositor-off and remote sessions, where the reduced
  profile had cut them. Real options in Settings → Motion and
  Animation: speed, intensity, frame rate, per-surface durations,
  Reduce Motion, Dock opacity, magnification amount, launch
  bounce. Every control wired and read back by real clicks.
- **Minimal login redesign.** The customisable PAM lock/login
  screen can be a card, a one-column Minimal layout, or no box,
  with position, offsets, picture, clock, wallpaper, logo,
  greeting and accent — live preview in Settings → Login Screen.
- **Markhor Highlands** is the fresh-profile default wallpaper
  (Light and Dark), with six original Markhor logo wallpapers in
  Built-in. Desktop widgets get real switches in Settings →
  Desktop & Dock (master plus Clock, Calendar, Weather, Reminders,
  Up Next), applied live.
- **Full audit, then fixes.** All 885 rows of the one-by-one audit
  checklist (21 apps, 33 Settings pages, shortcuts, shell surfaces)
  were run; 215 failures were fixed and retested in batches, plus
  an audit-fix round (screenshot layout and annotator, live cursor,
  surface alpha, one clock, foreign clipboard, menu-over-Dock,
  accent contrast to WCAG ≥ 4.5, grey-slab dialog fix) and a
  Settings Ctrl+Q fix found by the final verification round.
- **Performance round, profile-first.** The panel no longer forks
  `date` 33 times a second; media apps no longer execute their
  backend (`ffplay -version`, ~300 ms) just to probe for it; shell
  event loops block on the X socket instead of sleep-polling; Dock
  housekeeping scans are cached; Fonts and Music paint before
  enumerating. Idle shell, measured compositor-off at 1920×1080 on
  2 cores: ~100 ms CPU and ~114 MB RSS per 10 s.
- **Verified before release:** 671 unit tests pass; the
  daily-driver gate passes end to end; all 21 GUI apps launch and
  respond to real interaction; the amd64 package installs cleanly
  in a fresh Debian bookworm system (156 dependency packages, 0
  conflicts) and the session starts there.

## Known issues and honest limits

- **ARM and i386 packages are not yet hardware-tested.** They are
  cross-built, ELF/dependency-checked and smoke-tested under
  qemu-user emulation — not run on a real Raspberry Pi or 32-bit
  PC. GPU/Xorg behaviour, performance and thermals on Pi hardware
  are unproven. Keep your existing session installed and report
  what you find; that report is genuinely useful.
- **96 of the 885 audit rows could not be tested** in the build
  environment: real hardware paths (Wi-Fi, Bluetooth, backlight,
  trackpad, battery, sound devices, printers, real PackageKit
  transactions, destructive storage), low-spec QEMU timing, XRDP,
  GPU, scaled displays, true offline. 18 rows are partial. Final
  audit state: 569 PASS + 196 PASS-retested, 18 PARTIAL, 96
  UNTESTABLE, 5 N/A — and the one FAIL was this release-notes
  mapping, closed by this document.
- **No system tray / StatusNotifier host, no own Secret Service,
  no ScreenCast portal** (browser screen sharing through the
  portal does not work; the Screenshot portal does). Full CJK IME
  does not work. Current list: [KNOWN-LIMITS.md](KNOWN-LIMITS.md).
- **No display-manager greeter of its own** and **X11 only** — no
  Wayland session. The screen before you log in still belongs to
  LightDM/xrdp; opt-in styling files ship in
  `/usr/share/markhor/greeter`, never auto-applied.
- Tested mainly on Debian/Ubuntu, including compositor-off remote
  (RDP/Xvfb) sessions, and on X.Org Server 26.1.0 under Xvfb (real
  hardware Xorg 26.1 not yet tested). Other distros, HiDPI mixes
  and multi-GPU setups will find bugs. Please report them:
  https://github.com/mahtab2003/Markhor/issues

## Hobby project, AI-assisted, no warranty

Markhor was started as a **hobby**, so **errors and issues are
expected**. It is built using **AI-assisted coding**,
human-directed by **Mehtab Hassan (NXTSDEV)** — the design
decisions, the testing and the final say are human; a lot of the
code is written with AI assistance, then built, tested and
proof-gated before it ships.

Markhor, its manual and its website are provided **“AS IS”,
without warranty of any kind, express or implied** — including
merchantability, fitness for a particular purpose, title or
non-infringement. **NXTSDEV, Mehtab Hassan and the contributors
retain no liability whatsoever for damages of any sort** arising
from the use, installation, inability to use, or misuse of
Markhor — including data loss or corruption, system or hardware
damage, loss of profits or any other financial loss. **Use it
entirely at your own risk. Back up your data before installing**,
keep your existing desktop session installed, and try Markhor in
a virtual machine or a second session first if the machine
matters to you. This notice is aligned with sections 15 and 16 of
the GNU General Public License, version 3 (GPL-3.0-or-later).

## Credits and disclaimer

Markhor's own code, artwork, wallpapers, app icons and logo are
GPL-3.0-or-later, © NXTSDEV and contributors. Bundled third-party
assets keep their own licences: WhiteSur and MacTahoe icon themes
and WhiteSur cursors (Vince Liuice, GPL-3.0), Lucide icons (ISC),
Feather icons (MIT), Bootstrap Icons (MIT), Inter as a system font
(SIL OFL 1.1), Rust dependencies (MIT/Apache-2.0/BSD/Zlib and
others). Full audit: [../THIRD_PARTY.md](../THIRD_PARTY.md).

Markhor is an independent open-source project by NXTSDEV. It is
not affiliated with, endorsed by, or sponsored by Apple Inc.
macOS and other Apple product names are trademarks of Apple Inc.;
they are mentioned only to describe what inspired the design.
Markhor contains no Apple code, artwork, fonts or assets.
