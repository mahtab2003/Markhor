# Markhor toolkit compatibility audit — 2026-12-19

Real foreign applications in a real Markhor session, at HEAD
`0c8dced` (no version bump, no release). **No code was changed in
this round** — a parallel audit was editing the WM at the same time,
so every fix below is specified, not applied.

## Method and honest limits

- Xvfb 1280×720×24, **compositor off** (the owner's RDP
  configuration), fresh profile, demo identity Alex, Highlands
  default, `markhor-session` from `target/debug` (binaries built
  2026-12-19 13:07–13:13 UTC, i.e. from the tree committed as
  `0c8dced` at 13:29; `markhor-session`/`markhor-theme` binaries are
  older but contain the portal-env and GTK-theme code — verified by
  strings and by their logs).
- Host is **Ubuntu 24.04, not Debian**. Toolkit versions therefore
  differ from Debian 13 trixie (e.g. KDE here is KF5/Qt5 23.08;
  trixie ships Plasma 6 / KF6 / Qt6). Window-manager protocol
  findings are distro-independent; package availability statements
  below were checked against Debian separately.
- Already installed: Mousepad, FeatherPad, Xfce Terminal, Ristretto,
  LibreOffice, Mozilla Firefox 162 tarball (`tools/firefox`).
  Installed for this audit, `--no-install-recommends`, small only:
  `rgbpaint gnome-text-editor gtk-4-examples qbittorrent kcalc gedit`.
  **Not** installed: Plasma, GNOME Shell, Kate (133 new packages),
  GIMP, any Electron app. KCalc was 46 new packages (KF5 libs, no
  Plasma). Xournal (GTK2) was uninstallable here (held
  `libpoppler134` variant), so rgbPaint is the GTK2 witness.
- The portal was tested the way the .deb installs it: the repo's
  `packaging/markhor.portal` + `markhor-portals.conf` fed to a real
  `xdg-desktop-portal` frontend (via `XDG_DESKTOP_PORTAL_DIR`, since
  the frontend only scans `/usr/share` by default). The frontend
  chose `markhor.portal` for FileChooser, Print and Screenshot.
  Icon packs were laid out exactly as `scripts/package.sh` does.
- Screenshots: `docs/screenshots/toolkit-20261219/` (52, all
  inspected). They show test paths and "root account" warnings
  because the audit VM runs as root — **internal evidence, not for
  the website/manual**.
- One false alarm removed: Firefox first appeared unframed at 0,0;
  the parallel audit's proof script had `pkill`-ed this session's WM
  by name. Retested with a live WM. Proof scripts killing by process
  name is itself worth fixing (they kill other sessions).
- LibreOffice produced no window in 90 s **and no window on a bare
  Xvfb control either** — a VM problem, recorded as untested, not a
  Markhor failure.

## Pass/fail table

Legend: ✅ works · ⚠️ works with defect · ❌ broken · — not applicable

| App (toolkit) | Launch | Frame / titlebar | Markhor theme | Menus | File chooser | Clipboard | Resize | Minimise (Markhor ● / app-requested) |
|---|---|---|---|---|---|---|---|---|
| rgbPaint 0.8.7 (GTK2) | ✅ | ✅ SSD, traffic lights | ❌ stock Raleigh grey | ✅ toolbar | ⚠️ own GTK2 chooser, grey | — (paint; drawing ✅) | ✅ 594×458→880×520 | ✅ / ❌ |
| Mousepad 0.6.1 (GTK3, Xfce) | ✅ | ✅ SSD | ✅ light · ❌ **dark: white text on white** | ✅ themed | ⚠️ built-in GTK3, not portal; sidebar icons clipped at x=0 | ✅ both ways | ✅ | ✅ / ❌ |
| gedit 46.2 (GTK3, GNOME CSD) | ✅ | ❌ **double titlebar, double traffic lights** | ✅ incl. CSD lights | ✅ popover | ⚠️ built-in GTK3, not portal | ✅ | ✅ | ✅ / ❌ (its own yellow is dead) |
| GNOME Text Editor 46.3 (GTK4 + libadwaita) | ❌ **opens fullscreen** | ❌ double titlebar; CSD buttons grey ✕/−/□ | ⚠️ colours only; dark header + white editor | ❌ **black slab around popover** (comp off) | ❌ built-in and **fullscreen too** | ✅ | ✅ once un-fullscreened | ✅ / ❌ |
| FeatherPad 1.4.1 (Qt5) | ✅ | ✅ SSD | ❌ Fusion, stays light in dark mode | ✅ | ⚠️ Qt's own dialog | ✅ | ✅ | ✅ / ❌ |
| qBittorrent 4.6.3 (Qt6) | ⚠️ main window squeezed 614×232 (hint 914×563) | ✅ SSD; dialogs get full traffic lights | ❌ Fusion | ✅ | ⚠️ Qt's own dialog | ✅ | ⚠️ not clamped on screen | ✅ / ❌ |
| KCalc 23.08.5 (KDE KF5/Qt5) | ✅ | ✅ SSD, title from `_NET_WM_NAME` | ❌ Fusion, no Breeze | ✅ | — | ✅ (`123+456` → `579`) | ✅ | ✅ / ❌ |
| Firefox 162 (GTK3/CSD) | ⚠️ maximised; long splash | ❌ double titlebar (own ✕/−/□ in tab bar) | ❌ **hamburger menu black, dark text, unreadable** | ❌ hamburger · ✅ context menu | ⚠️ **Markhor portal opens, but Choose is dead for its own HTML filter** | ✅ | ✅ | ✅ / ❌ |
| Electron / Chromium | — untested | — | — | — | — | — | — | — |
| LibreOffice | — untested (no window even on bare Xvfb) | — | — | — | — | — | — | — |
| GTK1 | — does not exist in Debian (see below) | — | — | — | — | — | — | — |

What genuinely works everywhere: launching, framing SSD apps,
focus, typing, clipboard in both directions (X11 selection, no
clipboard manager — content dies with the owning app), EWMH resize
to the exact requested size, Markhor's yellow button (genie,
`_NET_WM_STATE_HIDDEN` + Iconic `WM_STATE` correctly published),
restore via `_NET_ACTIVE_WINDOW`, Dock icon + running dot for every
app tested, correct app name in the menu bar.

## The five defects that matter

### 1. `_NET_WM_STATE` action values are wrong — GTK4 opens fullscreen (blocker)

EWMH: `0 = REMOVE, 1 = ADD, 2 = TOGGLE`. The WM
(`crates/markhor-wm/src/main.rs`, ClientMessage `_NET_WM_STATE`
handler, ~line 5620 at HEAD) does `1 => true, 2 => false, _ => !cur`
— so **REMOVE toggles and TOGGLE always clears**.

GTK4 sends "remove fullscreen/maximized" while mapping, so GNOME
Text Editor and its file chooser open **fullscreen, panel and Dock
covered**, every time, light and dark
(`03-gtk4-gnome-text-editor.png`, `03e-…`, `10d-…`). Proven
directly: `wmctrl -b remove,fullscreen` on a normal window put it
*into* fullscreen; `toggle,fullscreen` then cleared it. Any app
that politely clears state at startup (GTK4, some Qt/Electron) or
uses F11-style toggle is affected. One-line fix per atom, plus a
proof that sends all three actions.

Also in that handler: `_NET_WM_STATE_HIDDEN` only honours ADD
(cannot un-minimise), and `ABOVE/BELOW/STICKY/DEMANDS_ATTENTION/
SKIP_TASKBAR` are ignored entirely.

### 2. App-requested minimise is dead — `WM_CHANGE_STATE` never handled

The atom exists in `markhor-x11` and is never matched in the WM.
`gtk_window_iconify()`, Qt `showMinimized()`, Firefox, `xdotool
windowminimize` — all silently ignored, for **every** app in the
table. Seen as a user: gedit's own yellow CSD button does nothing
(Markhor's yellow, 28 px above it, works). Fix: handle
`WM_CHANGE_STATE` (data[0]=3 Iconic → `set_minimised(true)`,
1 Normal → restore). Small, isolated, high value.

### 3. CSD apps get a second titlebar

gedit, GNOME Text Editor and Firefox all set `_MOTIF_WM_HINTS`
decorations = none; the WM never reads it (no Motif/CSD code at all)
and adds its 28 px frame anyway: two titles, two sets of window
buttons, one of which is half-dead (defect 2). This is the most
visible "GNOME apps look wrong on Markhor" defect.

Decision needed from the owner, because both routes are legitimate:
(a) honour Motif hints — CSD apps keep their headerbar (already
themed with traffic lights for GTK3; libadwaita's stay grey), lose
Markhor's titlebar drag/genie origin/title; or (b) keep SSD and ask
GTK not to draw CSD (`GTK_CSD=0` in the session env — simple, but
GNOME apps lose headerbar buttons into a plain toolbar and
libadwaita apps largely ignore it). Recommendation: (a), it is what
every other WM does, plus defect 2 so their buttons work. Note
`_NET_WM_MOVERESIZE` is neither handled nor advertised; GTK CSD
drag still worked here via its ConfigureRequest fallback (exact
+100/+50 stepwise drag), but edge-resize of CSD windows and Qt
frameless drag will not be reliable until it is implemented.

### 4. Dark mode breaks foreign apps; Firefox menu is black in light mode too

- **Mousepad in Markhor Dark: white text on a white text view**
  (`10b-dark-gtk3.png`) — unreadable. The generated GTK3 CSS
  (`crates/markhor-theme/src/gtk.rs::gtk3_css`) sets `window` and
  `treeview/list` backgrounds but **no `textview` background**, and
  GtkSourceView's light style scheme supplies white. Light mode hid
  this because everything was near-white anyway.
- GNOME Text Editor dark: dark headerbar, white editor pane
  (`10e-…`) — source-view style variant / Settings-portal
  colour-scheme not reaching it.
- **Firefox hamburger menu: black background, dark-grey text**
  (`08h-firefox-menu.png`); its context menu is fine. Firefox reads
  GTK named colours (`theme_bg_color`, `theme_fg_color`,
  `theme_base_color`, `theme_text_color`, `theme_selected_*`,
  `insensitive_*`, `borders`, …) that the generated theme never
  defines — it only defines `markhor_*`. Defining the standard
  Adwaita named colours from the same tokens is likely to fix
  Firefox and a class of GTK apps at once.
- GTK4 popovers comp-off: a **black rectangle** around the menu
  (`03d-gtk4-menu.png`) — the popover's shadow margin with no
  compositor and no shape. Mitigations: zero popover shadow/margin
  in the generated GTK4 CSS when comp is off, or accept and document.
- GTK3 file-chooser sidebar icons are clipped at the left edge
  (`01c-…`, `02c-…`) — theme padding for `placessidebar`.
- Qt5/Qt6/KDE/GTK2: **no Markhor theming at all**, in either mode.
  No `gtk-2.0` theme dir or `.gtkrc-2.0`, no Qt platform theme /
  qt5ct-qt6ct / Kvantum config, no `kdeglobals`, Qt font is not
  Inter. Qt apps stay light in Markhor Dark (`10c-…`). Cheapest real
  improvement: generate a GTK2 rc + Qt colour scheme (Fusion palette
  via `~/.config/qt5ct`/`qt6ct`, or ship `qt6-gtk-platformtheme`
  style integration) from the same tokens, and set
  `QT_QPA_PLATFORMTHEME` in the session.

### 5. Portal file chooser: opens for Firefox, then refuses the file

The good news first: with the .deb's portal registration, Firefox
Ctrl+O opened **Markhor's own chooser**, not GTK's
(`08i-…`) — the portal backend is real. But Firefox's filters are
globs like `*.[hH][tT][mM][lL]`, and
`markhor-portal::filter_extensions` takes the text after the last
dot verbatim, producing extensions `"[hh][tt][mm][ll]"`,
`"[pp][nn][gg]"`, … (in the session log). Result: `page.html` is
shown greyed, selectable, and **Choose stays disabled** (`08m-…`,
`08n-…`). Fix: parse character classes in globs (and `*.{a,b}`,
`*.*`), with the Firefox filter list as a unit test.

Scope honesty: Mousepad, gedit, GNOME Text Editor, FeatherPad,
qBittorrent and rgbPaint all used their **built-in** choosers despite
`GTK_USE_PORTAL=1` — they use non-native dialog APIs, so the portal
only reaches Firefox/Chromium/Electron/Flatpak-style callers. Those
built-in dialogs can be themed, never replaced. GTK3 choosers also
opened at 1203×664 filling the workarea, bottom row under the
overlaying Dock.

## Smaller findings

- `_NET_SUPPORTED` advertises only 12 atoms. Missing in code, not
  just in the list: `_NET_WM_MOVERESIZE`, `_NET_CLOSE_WINDOW`,
  `_NET_RESTACK_WINDOW`, `_NET_REQUEST_FRAME_EXTENTS`,
  `_NET_WM_ACTION_*`, `_NET_WM_STRUT` handling for foreign docks,
  `_GTK_SHOW_WINDOW_MENU` (Alt+Space / headerbar right-click menu),
  `_NET_WM_SYNC_REQUEST` (advertised as an atom, unused — resize
  tearing), `WM_TAKE_FOCUS` clients, urgency (`WM_HINTS` urgency /
  demands-attention → no Dock bounce).
- **No system tray** (`_NET_SYSTEM_TRAY` / StatusNotifierItem appear
  nowhere in `crates/`). qBittorrent, Telegram, Discord, network
  applets etc. have nowhere to put an icon; "minimise to tray" apps
  will appear to vanish. KDE/GNOME apps also expect SNI.
- EWMH move is off by the titlebar: `windowmove 80 80` landed the
  client at y=108 (ConfigureRequest/`_NET_MOVERESIZE_WINDOW` add
  `titlebar()` to client coordinates). Apps that restore their own
  geometry will creep 28 px down per session.
- Resize is not clamped on screen: qBittorrent resized at (390,330)
  to 880×520 ends at y=850 on a 720 screen.
- qBittorrent's main window opened at its minimum 614×232 in the
  legal-notice dialog's position, ignoring its 914×563 size hint —
  worth checking against the new app-size contract.
- Dialogs (Qt legal notice, Qt/GTK choosers) get full traffic
  lights including maximise; `WM_TRANSIENT_FOR` is never read in the
  WM, so transient stacking/centring is whatever the app requests.
  The portal chooser also appears in the Dock as a letter "M" icon.
- No global menu extraction (already documented): the menu bar shows
  "gedit  Window" while the real menus stay in the window. KDE apps
  export DBusMenu, GTK3 mostly does not on X11 without a module —
  do not promise this.
- No clipboard manager: copy from an app, close it, paste is gone.
  macOS users will notice.
- Input methods (IBus/Fcitx), Secret Service, `org.gnome.SessionManager`
  / KDE session services, screen-cast portal: absent or previously
  documented; GNOME/KDE apps that hard-require them degrade.
  `XDG_CURRENT_DESKTOP=Markhor` also means `OnlyShowIn=GNOME/KDE`
  entries and some app integrations (e.g. Firefox/KDE file dialog
  selection) will not trigger — correct, but worth knowing.
- Fonts: GTK gets Inter 11 via XSETTINGS/settings.ini; Qt/KDE/GTK2
  do not.

## GTK1, GTK2 and Debian — the honest answer

- **GTK1 does not exist in Debian and has not for ~17 years.**
  `gtk+1.2` was removed from unstable in 2009 (bug #520441, "Gtk1.2
  will not be shipping with Squeeze", Debian 6, 2011); upstream's
  last release was 2001. There is no `libgtk1.2` in trixie or in this
  VM's apt cache. Nothing to support: a GTK1 binary would need
  vendored 2001 libraries, and if one ever ran it would be a plain
  X11 client the WM would frame like rgbPaint. **Do not list GTK1 as
  supported or planned.**
- **GTK2 is still in Debian 13 trixie** (`libgtk2.0-0t64 2.24.33-7`,
  oldlibs) and works on Markhor today, unthemed. The Debian GNOME
  team has announced removing GTK2 from forky before **Debian 14
  (2027)**, so GTK2 theming is a small, time-boxed nicety, not a
  platform investment.
- Debian 13 reality check for claims: GNOME is GTK4/libadwaita
  (defects 1, 3, 4 hit it directly), KDE is Plasma 6 / KF6 / Qt6
  (untested here — this VM only has KF5; a trixie VM run with Kate /
  Dolphin / Konsole is the missing test), Xfce is GTK3 (best-behaved
  foreign toolkit on Markhor today).

## Electron / Chromium

Untested: no Electron app and no GUI Chromium on this VM (only
`chrome-headless-shell`; Ubuntu's `chromium-browser` is a snap stub).
Do not claim Electron support from this round. Expected risk areas,
from the code: CSD/frameless windows (defect 3), `_NET_WM_MOVERESIZE`
drag, state-action bug (defect 1), tray, screen-share portal,
notifications. One VS Code or Element run on a trixie VM would settle
it; it is the single most valuable missing test, ahead of Kate.

## Recommended fix order

1. `_NET_WM_STATE` action values (+ proof for REMOVE/ADD/TOGGLE) —
   unblocks all of GTK4/GNOME. ~10 lines.
2. `WM_CHANGE_STATE` minimise/restore. ~15 lines.
3. Portal glob parsing (`[hH][tT]…`, braces) + Firefox filter test.
4. Generated GTK theme: `textview` and friends, standard Adwaita
   named colours, placessidebar padding, comp-off popover shadow;
   dark-mode screenshot gate with Mousepad + Firefox menu.
5. CSD decision (owner) — honour `_MOTIF_WM_HINTS`, then
   `_NET_WM_MOVERESIZE`.
6. Qt/GTK2 token theming + Inter for Qt; clipboard manager; tray
   (SNI) — bigger, in that order.
7. Trixie VM round: Kate/Dolphin/Konsole (KF6), Nautilus, VS Code
   (Electron), LibreOffice, comp-on spot checks.

## What can be said publicly today

True: "GTK2, GTK3, GTK4, Qt5, Qt6, KDE and Firefox applications run,
are framed, focus, type, copy/paste, resize and minimise from the
Dock and traffic lights; GTK3/GTK4 apps follow Markhor's colours,
accent and font in light mode; Firefox uses Markhor's own file
chooser through the portal."

Not true yet: GNOME apps look native (double titlebar, GTK4 opens
fullscreen), dark mode is consistent across toolkits, Qt/KDE apps are
themed, Electron is tested, GTK1 is supported.

## Fixed the same day (dev, unversioned)

Blockers 1-5 above are fixed and re-proven with the real apps
(`scripts/toolkit-proof.py`, 39 checks ALL_OK, shots in
`docs/screenshots/toolkit-fixed-20261219/`, internal evidence —
test paths/root warnings). See STATUS.md "toolkit blockers" for
the measured results and the remaining honest limits
(FeatherPad/KF5 palette overrides, KF6/Electron untested, tray,
clipboard manager, GTK2 unthemed). One audit finding was
corrected by measurement: the 28 px EWMH "creep" was wmctrl -lG
adding frame extents to its report; a GTK probe proves the WM's
frame-gravity handling exact.
