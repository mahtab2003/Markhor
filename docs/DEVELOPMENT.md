# Markhor Development

Rust 2021 workspace, GPL-3.0. Build with `CARGO_BUILD_JOBS=2` on small
machines. `cargo build`, `cargo test`; proofs live in `scripts/` and
are the definition of done for each phase (see STATUS.md).

## Layout

| Crate | Role |
|---|---|
| markhor-core | Paths, TOML config helpers, hardware probes, .desktop app scanning |
| markhor-x11 | X11 helpers (x11rb): atoms, ARGB windows, cursor themes |
| markhor-ipc | Length-prefixed JSON over Unix sockets |
| markhor-theme | Theme + `[metrics]` tokens, live reload, XSETTINGS daemon |
| markhor-render | cairo/pango drawing helpers, icon cache, strip-wise present |
| markhor-wm | Window manager + compositor + Places + Mission Deck |
| markhor-session | Supervisor + `markhor` entry; plugin host |
| markhor-panel / markhor-dock / markhor-launcher | Menu bar, Dock, Markpad + Moonlight |
| markhor-settings / markhor-files / markhor-widgets | Settings, Files, desktop widgets |
| markhor-notify / markhor-control / markhor-lock | Notifications, Control Hub, lock screen |
| markhor-search | Moonlight providers (apps / calculator / conversion / files) |
| markhorctl | CLI over IPC |
| markhor-plugin-hello | Example plugin |

## Rules that are easy to get wrong

- **ARGB windows**: any depth-32 `CreateWindow` MUST set
  `border_pixel(0)` (see `markhor_x11::argb_visual` docs) or the server
  async-rejects it with BadMatch and the window never exists.
- **Compositor pixmaps**: on Xvfb a window's backing pixmap can be
  replaced after the map/draw burst; the compositor re-names pixmaps
  on every paint instead of caching pictures. Do not "optimise" this
  away without re-running scripts/phase2-proof.sh and the v0.0.5
  repaint proof.
- **No hard-coded visuals**: sizes/colours/fonts come from
  `theme.toml [metrics]` + per-component TOML. `scripts/audit-hardcoded.sh`
  (v0.0.6) guards this.
- **Honest probes**: a Settings/Control Hub tile exists only when
  `markhor_core::probe` says the hardware is there; otherwise show the
  Unavailable reason. Never fake a toggle.

## IPC

Sockets live in `$XDG_RUNTIME_DIR/markhor/<name>.sock`; messages are
u32-LE length-prefixed JSON. Components: `wm`, `panel`, `dock`,
`launcher`, `notify`, `widgets`, `session`. `markhorctl` is the reference
client.

## Plugins

A plugin is any process listed in `~/.config/markhor/plugins.toml`:

```toml
plugins = [{ name = "hello", command = "markhor-plugin-hello" }]
```

The session supervises it (restart on crash) and passes
`MARKHOR_PLUGIN_NAME`. The plugin registers with
`{"cmd": "register-plugin", "name": "..."}` on the `session` socket;
`markhorctl session plugins` lists registered plugins. `markhor-plugin-hello`
is the minimal example.

## Packaging

`scripts/package.sh` stages a .deb with dpkg-deb (cargo-deb is not
required): binaries in /usr/bin, the xsessions file, themes,
wallpapers, icons, fonts, /etc/pam.d/markhor, and THIRD_PARTY.md.
