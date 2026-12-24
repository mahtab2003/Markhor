# Markhor 0.1.4.1 — release notes

**24 December 2026.** Markhor is a macOS-inspired desktop
environment for Linux (X11), written in Rust, by NXTSDEV.
GPL-3.0-or-later. Website: https://markhor.nxtsdev.com/

0.1.4.1 is a small step after 0.1.4 (23 December 2026). It batches
the two rounds the owner asked for after testing 0.1.4 on a
2-core/956 MB compositor-off remote session: a performance round
and Player as a single integrated window. The owner verdict on the
result was overall good, with the Player fix done, and this minor
release was ordered on that verdict.

## Download and install

Four packages, one per Debian architecture. Check yours with
`dpkg --print-architecture`:

| Package | Machines | Size | SHA-256 |
|---|---|---|---|
| `markhor_0.1.4.1_amd64.deb` | 64-bit PCs | 23,735,166 bytes (22.6 MiB) | `dad0b23ee540e41dcd7895a8308a54622330bf1af618a85dbbd3fcc92cbcdb5d` |
| `markhor_0.1.4.1_arm64.deb` | Raspberry Pi 3/4/5/Zero 2 W (64-bit OS), other ARM64 | 22,831,398 bytes (21.8 MiB) | `76099b11ed4b10bd2df67c698ca75f386a98bbe399bdf47397176f786bad7ff2` |
| `markhor_0.1.4.1_armhf.deb` | Raspberry Pi 2/3/4/5 (32-bit OS), other ARMv7 hard-float | 20,185,104 bytes (19.3 MiB) | `7b671e911644f67fde2bc9e2b5a3bb5e7453c7b7fc26ad9196f30951e8315ab0` |
| `markhor_0.1.4.1_i386.deb` | 32-bit PCs (i686 and later) | 26,069,582 bytes (24.9 MiB) | `9d825727574960bff4d2e7b0f8c83375ea1e95d5d4f05c94518542c175ce6558` |

Plus `SHA256SUMS-0.1.4.1` (all checksums) and
`markhor-manual.pdf` (47 pages, A4, 2,720,908 bytes, SHA-256
`f608acf8729055042e79278773bce0eac4dd04e8ae9491d7a0674b7200029c76`) from the
[v0.1.4.1 release](https://github.com/mahtab2003/Markhor/releases/tag/v0.1.4.1).
Verify before installing — a checksum that differs means do not
install the file:

```sh
sha256sum -c SHA256SUMS-0.1.4.1   # your package must say OK
sudo apt install ./markhor_0.1.4.1_amd64.deb   # or _arm64 / _armhf / _i386
```

`apt install ./…` pulls the dependencies (fonts-inter, libpam,
cairo/pango, librsvg2-bin, x11-xserver-utils); plain `dpkg -i`
does not. Then log out and pick **Markhor** in your display
manager's session menu. Markhor is an **X11** session; your
existing desktop stays installed and selectable. To remove:
`sudo apt remove markhor` (your `~/.config/markhor` is left alone).
Upgrading from 0.1.4 is the same command; dpkg ordering
0.1.4 < 0.1.4.1 < 0.1.4.2 < 0.1.5 is verified, so apt upgrades
sort correctly.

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
installable on Ubuntu. 0.1.1 and 0.1.4 are superseded by this
release.

## What changed since 0.1.4

- **Performance round.** SVG glyphs and icons are rasterised
  in-process via librsvg instead of forking `rsvg-convert` before
  first paint (execve at start, fresh profile, compositor off:
  Settings 129 → 1, Files 97 → 1, panel 61 → 1, launcher 17 → 1;
  the `rsvg-convert` subprocess remains as a fallback). No `which`
  forks anywhere. Shipped binaries are stripped opt-level-3
  builds, about 21–29% smaller (Calculator −29%, Settings −21%,
  Dock −26%). Session sound/terminal/pointer token applies and
  the hardware probe move off the startup path, so the desktop
  appears before they finish. Remote-motion scale defaults to
  0.65 (still a Settings token): a 240 ms window-open becomes
  156 ms in remote sessions, a third fewer frames for the RDP
  pipe to re-encode, motion still visible. Wall-clock launch
  times were not re-measured on a quiet box; the numbers above
  are load-insensitive counts and sizes, and the owner's retest
  is the real gate. Detail: [perf-2026-12-24.md](perf-2026-12-24.md).
- **Player: one integrated window.** The video stage is now
  embedded in the Player window with every control in-window:
  play/pause, seek bar and clock, volume/mute, fullscreen
  (control bar retained), open file/URL, playlist, recents,
  chapters, subtitles and speed. mpv embeds directly; ffplay's
  window is adopted into the stage. Clicking the stage pauses,
  double-clicking is fullscreen, the wheel changes volume, and
  Space/K, arrow keys/J/L, M, F, Esc and N/P work as expected.
  An ffplay seek-position double-count is fixed. Without mpv,
  ffplay may show its window separately for a fraction of a
  second before adoption, and embedded subtitle selection still
  needs the recommended mpv (an external .srt sidecar works
  without it).
- **Version source.** The display/package version now lives in
  one repo-root `VERSION` file consumed by the code, the
  packaging script and the tests, because Cargo semver cannot
  express 0.1.4.1-style steps. `markhor --version` and Settings →
  About report 0.1.4.1.
- **Verified before release:** 676 unit tests pass; the
  daily-driver gate and the Player integrated-window proof
  (real compositor-off session: window tree, stage click, keys,
  seek, mute, fullscreen, resize, open field) pass; privacy,
  spacing, card-padding, hardcoded-token, settings-wiring,
  glyph, icon-pack and text-scale audits pass, and the GTK
  surfaces audit passes with its two known blockers (keyring,
  bundled-tools) acknowledged by name. The amd64 package was
  installed with dpkg into a fresh Debian bookworm (12.15) tree
  with its full Depends closure resolved from bookworm (225
  packages), and `markhor --version` runs there; the
  arm64/armhf/i386 packages were smoke-tested under qemu-user
  (`markhor --version`, `markhorctl version`, all reporting
  0.1.4.1).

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
  audit state carried from 0.1.4: 569 PASS + 196 PASS-retested,
  18 PARTIAL, 96 UNTESTABLE, 5 N/A, with the Player
  integrated-window row retested for this release.
- **No system tray / StatusNotifier host, no own Secret Service,
  no ScreenCast portal** (browser screen sharing through the
  portal does not work; the Screenshot portal does). Full CJK IME
  does not work. Current list: [KNOWN-LIMITS.md](KNOWN-LIMITS.md).
- **No display-manager greeter of its own** and **X11 only** — no
  Wayland session. The screen before you log in still belongs to
  LightDM/xrdp; opt-in styling files ship in
  `/usr/share/markhor/greeter`, never auto-applied.
- Tested mainly on Debian/Ubuntu, including compositor-off remote
  (RDP/Xvfb) sessions. Other distros, HiDPI mixes and multi-GPU
  setups will find bugs. Please report them:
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
