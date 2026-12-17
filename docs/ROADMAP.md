# Markhor Roadmap (rebuild, 2026-12-08)

Rebuilt from scratch on the sandbox after the original build container was
lost. Versioning is 0.0.x only.

- **Phase 0 — v0.0.1**: markhor-core, markhor-x11, markhor-ipc, markhor-theme (tokens +
  XSETTINGS daemon), markhor-render, minimal markhor-wm, markhor-session supervisor +
  `markhor` entry. Xvfb window proof + supervisor restart proof.
- **Phase 1 — v0.0.2**: framing WM, panel, dock, launcher, basic settings,
  full session proof.
- **Phase 2 — v0.0.3**: compositor, Places + Mission Deck, notify daemon
  (D-Bus + banners), Control Hub, PAM lock, full settings pages, markhorctl.
- **Phase 3 — v0.0.4**: Files, Moonlight search engine, widgets, plugins,
  theme gallery, docs, compatibility matrix.
- **v0.0.5**: compositor repaint fix — damage-track every window, fresh
  root pixmap per paint, overlay pixel regression proof.
- **v0.0.6**: UI/UX rebuild to the "macOS as-is" standard (docs/
  PLAN-V3-UIUX.md): token-driven everything, WhiteSur icons/cursors,
  direct manipulation with contextual cursors, per-component screenshot
  verification, real-app daily-driver gate.
