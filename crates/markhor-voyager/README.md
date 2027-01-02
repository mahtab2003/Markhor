# Voyager — Markhor web browser

Safari-equivalent browser on WebKit2GTK 4.1 + GTK3, raw FFI
(no gtk/webkit crates — not vendored for offline builds;
`build.rs` links via pkg-config). Zero crate dependencies.

Features: tabs (reorderable, Ctrl+T/W), address/search bar
(domains → https, other text → DuckDuckGo search), back /
forward / reload / stop, bookmarks (☆, Ctrl+D), persistent
history, downloads to ~/Downloads with a Downloads panel,
find in page (Ctrl+F), zoom (Ctrl +/−/0), reader text size
(A−/A+, persisted), private tabs and `--private` window
(ephemeral WebKit context, no history recorded), start page
with Favourites tiles + recently visited, mac-style toolbar,
target=_blank opens a new tab.

State: `~/.config/markhor/voyager.json` (bookmarks, history,
downloads, font size).

## Packaging (parent wiring)

- Runtime Depends: `libwebkit2gtk-4.1-0`, `libgtk-3-0`
- Build Depends: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `pkg-config`
- Debian bookworm availability: bookworm ships
  `libwebkit2gtk-4.1-0` (the 2.50.x backport line; upstream
  dropped soup2/4.0 after 2.50 so bookworm stays on 2.50.x).
  Every API used here exists since WebKitGTK 2.40, so the
  bookworm floor holds. Developed against 2.52.6.
- Not yet in the workspace members or package script — the
  crate carries an empty `[workspace]` until wired in.
