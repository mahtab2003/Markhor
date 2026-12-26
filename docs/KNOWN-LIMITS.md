# Known limits

One current list, created 2026-12-20 after the full audit found limits
scattered through `STATUS.md` history and some defects recorded nowhere
(audit S18-012). `STATUS.md` remains the version-by-version history;
this file is what is true **now**. Update it in every release round
(see `RELEASE-CHECKLIST.md`).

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
  `x-special/gnome-copied-files`; Minder must call it on copy/cut/paste
  instead of only its private JSON (wiring tracked in the 2026-12-20
  audit fix notes). Text and XDND work both ways; images via xclip.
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
