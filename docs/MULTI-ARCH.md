# Markhor on 32-bit, ARM and Raspberry Pi

From 0.1.4 Markhor ships `.deb` packages for four Debian
architectures. The desktop is the same code on every architecture —
there are no per-architecture features and no architecture-specific
source files.

## Support matrix

| Debian arch | Package | Machines | Status |
|---|---|---|---|
| `amd64` | `markhor_0.1.4.1_amd64.deb` | 64-bit PCs | **Works** — the daily-tested build (proof suite, XRDP test server) |
| `arm64` | `markhor_0.1.4.1_arm64.deb` | Raspberry Pi 3 / 4 / 5 / Zero 2 W with 64-bit OS, other ARM64 boards/servers | **Built + smoke-tested** under qemu-user; not yet tested on real Pi hardware |
| `armhf` | `markhor_0.1.4.1_armhf.deb` | Raspberry Pi 2 / 3 / 4 / 5 with 32-bit OS, other ARMv7 hard-float boards | **Built + smoke-tested** under qemu-user; not yet tested on real Pi hardware |
| `i386` | `markhor_0.1.4.1_i386.deb` | 32-bit PCs (i686 and later) | **Built + smoke-tested** under qemu-user; not yet tested on real 32-bit hardware |

Not supported:

- **Raspberry Pi 1 / Zero / Zero W** (ARMv6). Debian's `armhf`
  port and Rust's `armv7-unknown-linux-gnueabihf` target both
  require ARMv7, so Markhor binaries cannot run there. The
  Pi Zero **2** W is ARMv8 and works with either ARM package.
- Pre-i686 32-bit x86 (the `i386` package is built for i686).
- Anything without X11: Markhor is an X11 session on every
  architecture, exactly as on amd64.

## Which package do I need?

```sh
dpkg --print-architecture
```

Download the `.deb` whose name ends in that architecture, plus
`SHA256SUMS-0.1.4.1`, then:

```sh
sha256sum -c SHA256SUMS-0.1.4.1
sudo apt install ./markhor_0.1.4.1_<arch>.deb
```

Use `apt install ./…`, not `dpkg -i`, so the dependencies
(fonts-inter, libpam, cairo/pango, xfce4-terminal, …) are pulled
in for you. The dependency names are identical on all four
architectures and all exist in Debian bookworm for each of them.
Then log out and pick **Markhor** in your display manager's
session menu. To remove: `sudo apt remove markhor`.

System floor: all four packages, amd64 included, are linked
against Debian **bookworm** (glibc 2.36; the strongest symbol any
binary requires is `GLIBC_2.34`), so they install and run on
bookworm and anything newer — Debian trixie, Raspberry Pi OS
bookworm or trixie, Ubuntu 24.04+. They will not run on Debian
bullseye or Ubuntu 22.04. One honest wart: the amd64 `markhor-session`
carries weak `GLIBC_2.39` pidfd references from the Rust standard
library, so on bookworm the loader may print a
`weak version GLIBC_2.39 not found` warning when the session
starts. It is harmless — the session runs on bookworm, verified
in a clean bookworm install — and it does not appear on trixie or
Ubuntu 24.04+. The amd64 release package is built against a
bookworm sysroot to keep the floor there; a native build on a
newer distro would spread that warning to every binary.

## Raspberry Pi notes

- **Pi 4 / Pi 5:** use the 64-bit Raspberry Pi OS and the `arm64`
  package — that is the recommended combination. The `armhf`
  package also works if you run the 32-bit OS.
- **Pi 3 / Pi Zero 2 W:** either OS works; 64-bit + `arm64`
  preferred on the Pi 3. RAM is the limit, not the CPU: 1 GB
  models will be tight with a full desktop plus a browser.
  2 GB or more is comfortable.
- **Pi 2:** 32-bit OS + `armhf` package only.
- Raspberry Pi OS on Pi 4/5 defaults to a Wayland session.
  Markhor is X11: pick **Markhor** from the session menu at the
  login screen. If the session menu does not offer it, switch
  the Pi to X11 first (`sudo raspi-config` → Advanced Options →
  Wayland → X11), reboot, then choose Markhor.
- Honest limit: as of 0.1.4.1 the ARM packages are verified by
  cross-compilation, ELF/dependency checks and running the
  binaries under qemu-user emulation — **not** on a real Pi.
  GPU/Xorg driver behaviour, performance and thermals on Pi
  hardware are unproven until someone runs it there. Keep your
  existing session installed (it stays selectable) and report
  what you find.

## Building for another architecture

Native builds are unchanged:

```sh
cargo build --release
sh scripts/package.sh            # native .deb
```

Cross builds need three things: the Rust target, the GNU cross
compiler, and a Debian sysroot with the libraries Markhor links
(cairo, pango, glib, PAM). On Debian/Ubuntu:

```sh
rustup target add aarch64-unknown-linux-gnu      # arm64
rustup target add armv7-unknown-linux-gnueabihf  # armhf
rustup target add i686-unknown-linux-gnu         # i386
sudo apt install gcc-aarch64-linux-gnu gcc-arm-linux-gnueabihf \
                 gcc-i686-linux-gnu debootstrap qemu-user-static

sh scripts/make-sysroot.sh arm64   # or armhf / i386 / amd64 (release floor)
sh scripts/package.sh arm64        # -> markhor_<version>_arm64.deb
```

`make-sysroot.sh` downloads the target architecture's bookworm
packages with `debootstrap --foreign` and extracts them into
`~/workspace/multiarch-sysroots/<arch>` (override with
`MARKHOR_SYSROOT`); nothing is installed on the build machine and
no foreign code runs. `package.sh` then cross-compiles with the
sysroot's pkg-config files, links against the sysroot libraries,
and refuses to stage the package if any binary's ELF machine
does not match the requested architecture. The native architecture
uses its sysroot too when one exists — that is how the 0.1.4/0.1.4.1 amd64
release package keeps the bookworm floor.

Smoke-test a cross binary without hardware:

```sh
qemu-aarch64-static -L ~/workspace/multiarch-sysroots/arm64 \
    target/aarch64-unknown-linux-gnu/release/markhor --version
# qemu-arm-static for armhf, qemu-i386-static for i386
```

Building natively on a Pi also works (`cargo build --release`
with `libglib2.0-dev libcairo2-dev libpango1.0-dev libpam0g-dev
pkg-config` installed); use `CARGO_BUILD_JOBS=1` or `2` on
small-RAM models — the workspace is large.

## Portability notes (0.1.4 audit)

- No x86/NEON intrinsics, no inline assembly, no
  `#[cfg(target_arch)]` code anywhere in the workspace; the
  rendering is cairo/pango on every architecture.
- The whole workspace `cargo check`s clean for
  `aarch64-unknown-linux-gnu`, `armv7-unknown-linux-gnueabihf`
  and `i686-unknown-linux-gnu`, so 32-bit `usize` truncation
  would have been a compile error, not a runtime surprise.
- X11 property payloads use `to_ne_bytes()`: correct, because
  the X protocol carries CARD32 values in the client's native
  byte order, and all four supported architectures are
  little-endian.
- The one real bug found: the fallback polkit-agent search
  hardcoded `/usr/lib/x86_64-linux-gnu/…` paths.
  `markhor-session` now also searches the `aarch64-linux-gnu`,
  `arm-linux-gnueabihf` and `i386-linux-gnu` multiarch dirs.
