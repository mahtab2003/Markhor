# Known limits

One current list, created 2026-12-20 after the full audit found limits
scattered through `STATUS.md` history and some defects recorded nowhere
(audit S18-012). `STATUS.md` remains the version-by-version history;
this file is what is true **now** (last swept 2026-12-30
against `dev`). Update it in every release round
(see `RELEASE-CHECKLIST.md`).

## X11 only (owner decision, 2026-12-26)

Markhor is an **X11-only** desktop. There is no Wayland
session, no Wayland compositor, and none is planned — this
is the owner's explicit decision (2026-12-26), not a gap
waiting on a port. Consequences, stated plainly:

- Markhor runs where an X server runs: Xorg on hardware,
  Xvfb, XRDP/X11 remote sessions. The compositor-off remote
  path is a first-class target, which X11 serves directly.
- It coexists with a Wayland desktop installed beside it;
  pick the session at the display manager. Markhor does not
  replace or break that session.
- Wayland-only applications do not run natively in Markhor;
  they need XWayland (inside another session) or an X11
  build. X11 applications, GTK/Qt/Electron via X11, and the
  EWMH/ICCCM window-management model are the supported
  surface.
- Features that only exist as Wayland protocols (e.g.
  PipeWire ScreenCast portal capture) stay limited or
  absent here; the Screenshot portal works, ScreenCast does
  not (below). That trade-off is accepted with the decision.

## Integration gaps (owner decisions, not silent)

- **No system tray / StatusNotifier host.** Tray apps have nowhere to
  put an icon.
- **Secret Service is Markhor's own now** (`markhor-secrets`,
  org.freedesktop.secrets; Argon2id + XChaCha20-Poly1305 keyring,
  prompt-sheet unlock). Limits: plain sessions only (DH-negotiated
  clients refused), one password for all collections, no
  gnome-keyring/KWallet import, labels/attributes readable in the
  0600 keyring file (secrets are not). See
  `docs/SECRET-SERVICE-AND-GREETER.md`.
- **LightDM greeter is Markhor's own but opt-in**
  (`markhor-greeter`, native X11 via liblightdm-gobject): the
  package never switches `greeter-session`; an admin enables it
  per `packaging/greeter/README.md`. Not yet proven on a real
  LightDM seat.
- **No ScreenCast portal** (PipeWire project). Browser screen sharing
  through the portal does not work; the Screenshot portal does.
- **Player backends**: with mpv, controls are live IPC on the
  running backend (no restarts); ffplay has no control channel,
  so seek/volume/speed/subtitle changes restart it in place at
  position (brief black stage), and pause is SIGSTOP. On
  Markhor's WM the ffplay window is held unmapped until adopted
  into the Player stage (no separate-window flash); on a foreign
  WM there is no hold and a brief flash remains possible.
  mpv/ffmpeg are Recommends, not Depends.
- **GTK3 built-in choosers** (file/print/colour inside GTK3 apps)
  cannot be intercepted — token theme only. Portal-using apps get the
  Markhor sheets.
- **Qt**: the session uses the gtk3 platform theme (one env var covers
  Qt5+Qt6) reading Markhor's named colours, plus generated qt5ct/qt6ct
  Markhor schemes. An app's **own editor/syntax scheme** (e.g.
  FeatherPad) is still the app's; running Qt apps do not restyle live
  on a theme switch — restart them.
- **IME**: European dead keys, AltGr, Latin-1 and Unicode keysyms work
  in Markhor apps. Full CJK input (IBus/XIM preedit) does not.
- **File clipboard**: `markhor-appkit` serves/reads `text/uri-list` +
  `x-special/gnome-copied-files`, and Minder copy/cut/paste uses it
  (private JSON is only the fallback for when the copying window has
  closed). Text and XDND work both ways; a copied image pastes as a
  PNG file. (The 2026-12-20 "must call it" wiring note was stale.)
- **Trackpad gestures**: three/four-finger swipes and pinch are not
  delivered to X11 by libinput, so they are not offered; the Mouse
  page states this and lists the keyboard equivalents. Two natural-
  scroll settings exist (libinput device + Markhor-apps direction);
  both on inverts twice in Markhor apps — both pages say so.
- **Config backup/restore** is CLI-only (`markhorctl config
  backup|restore`, dev), covers Markhor's config dir only, and
  restore never deletes. Minder favourites/tags are per-window in
  memory: a second Minder window can overwrite the first's tag
  change on its next save.
- Portal Request `Close` is not served; cancel in the sheet itself.
  Portal Screenshot has no interactive/region option or permission
  prompt.
- Notification `body-markup` is not advertised: markup is stripped to
  plain text, not rendered rich. No notification sounds per hint,
  no inline reply.
- Single root window: no per-display wallpaper/Span; multi-monitor is
  one X screen.
- xfce4-terminal / Mousepad / Ristretto / Firefox internals are not
  replaced; own terminal/text editor is an owner-scale decision.

## Fixed 2026-12-20 (were unrecorded defects)

Invisible compositor-off notification banners, window screenshot
always full-screen, region Escape dead, same-second screenshot
overwrite, portal sheets in grey slabs, no overwrite confirmation,
portal multiple/directory/SaveFiles ignored, Dock over saver and
context menus, partial `theme.toml` silently ignored, corrupt TOML
never logged, white text on light accents / high-contrast yellow,
Weather widget silently dropped at 720p, no Caps Lock indicator, no
hidden-files toggle in the open panel, audit gates exiting 0 with
blockers. Evidence: `docs/audit-2026-12-20/fixes-C.md`.

## Unproven (needs QEMU / real hardware / owner test)

Real polkit correct-password path, NetworkManager/BlueZ agents on real
devices, printers, suspend, audio, USB attach, BIOS install, real
Wi-Fi/GPU/sound, RDP performance and resize, correct-password unlock
on a system account, compositor-on screenshot, scaling/HiDPI.
Internal Xvfb audits are not release readiness; the owner's retest
and a full one-by-one audit pass gate every release.
