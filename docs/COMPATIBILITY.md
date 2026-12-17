# Markhor Compatibility Matrix

Honest status per application/toolkit, from the proof scripts. An
entry is **Works** only when a proof exercised it; everything else is
**Untested** or **Limited** with the reason. The v0.0.6 daily-driver
script (scripts/daily-driver.sh) is the gate that moves rows to Works.

| Application / toolkit | Status | Evidence / notes |
|---|---|---|
| Xfce Terminal (GTK3) | Works | Framed, tiles, clipboard, Places in phase1/phase2 proofs |
| Mousepad (GTK3) | Untested | Installed locally; daily-driver gate pending (v0.0.6) |
| FeatherPad (Qt) | Untested | Installed locally; daily-driver gate pending (v0.0.6) |
| Ristretto (GTK image viewer) | Untested | Daily-driver gate pending (v0.0.6) |
| Firefox (GTK) | Untested | Mozilla tarball locally (no firefox-esr in Ubuntu 24.04 repos); daily-driver gate pending |
| notify-send (libnotify) | Works | Real D-Bus banner + Notice Center history (phase2 proof) |
| GTK theme/font via XSETTINGS | Works | markhor-theme publishes Gtk/ThemeName, Gtk/FontName, icon/cursor themes; font-size change is the proven mechanism |
| Qt theme via XSETTINGS | Limited | Qt does not read XSETTINGS; Qt apps keep their own theme (framing/clipboard are the WM's job and are tested separately) |
| Electron apps | Untested | No Electron app in the lean test set |
| Fullscreen games (SDL) | Untested | _NET_WM_STATE_FULLSCREEN is implemented; no game tested |
| XWayland | N/A | Markhor is X11-only by design |
| Multi-monitor | Untested | Single-screen proofs only; xrandr facts are shown in Settings → Displays |
| HiDPI | Limited | DPI is published via XSETTINGS; no fractional scaling |

## Known technical limits (X11/Linux)

- Menu-bar menus are Markhor's own (per-app menus come from the
  focused app's IPC actions, not DBusMenu) — global menu extraction
  from arbitrary GTK/Qt apps is not implemented.
- Window shadows/blur are composited approximations (no real backdrop
  blur in the compositor yet).
- The lock screen's keymap assumes a US layout for password entry.
