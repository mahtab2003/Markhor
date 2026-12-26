# Customising Markhor

Everything visual in Markhor is driven by **tokens**, not by values
baked into the Rust code. You never need to recompile to change
styling or positioning. There are three layers, from easiest to
deepest:

1. **Settings GUI** — every page. Start with **Settings → Theme
   Editor** for colours, geometry sliders, presets and positioning,
   and **Appearance** for mode/accent/font/icon theme.
2. **TOML files** in `~/.config/markhor/` — edit, save, and the
   desktop updates **live** (every component watches the files).
3. **Direct manipulation** — drag the Dock's top edge to resize it,
   drag sidebar dividers, resize windows by their edges/corners,
   drag Dock icons to reorder/pin.

**Honest limits.** Positioning is *token-level*: you can move and
resize the Dock, menu-bar items, widget stack, sidebars, panels
and spacing everywhere, but you cannot arbitrarily reposition
elements *inside* an app (for example move Music's seek bar above
the artwork) or invent a new layout. There is no CSS layer. If a
value is not a token, it cannot be changed without code — the
token list below is the boundary, and it is audited on every
release (`scripts/audit-hardcoded.sh`) so it stays complete.

---

## Quick start

Change the accent colour and make rows roomier, live:

```toml
# ~/.config/markhor/theme.toml
[colors]
accent = "#ff6482"
selection = "#ff6482"
```

```toml
# ~/.config/markhor/metrics.toml
list_row_height = 34
spacing_md = 14
dock_icon_size = 56
```

Save both files. Panel, Dock, menus and apps repaint within a
second — no logout, no restart.

Or do the same in **Settings → Theme Editor**: click the Accent
swatch, pick a palette colour or type a hex value, drag the
geometry sliders. **Revert** restores the exact files from before
you started editing; **Reset to defaults** writes the built-in
theme for the current mode and clears metric overrides (Revert
undoes that too).

---

## Where things live

All user configuration is in `~/.config/markhor/` (or
`$XDG_CONFIG_HOME/markhor/`). Files are created on first write;
missing files mean built-in defaults.

### Core styling files

| File | What it controls | Live reload |
|---|---|---|
| `theme.toml` | Theme name/mode, icon & cursor theme, cursor size, wallpaper, GTK theme, all `[colors]`, optional `[metrics]` | Yes |
| `metrics.toml` | Metric overrides only — wins over theme `[metrics]` and built-in defaults | Yes |
| `themes/*.toml` | Your saved presets (Theme Editor → Save preset) | Listed on page open |

Resolution order for metrics: **built-in defaults ← theme.toml
`[metrics]` ← metrics.toml**. You only write the keys you change.

### Component files

| File | Keys (main) | Read by |
|---|---|---|
| `dock.toml` | `icon_size`, `magnification`, `autohide`, `reserve_space` (default `false` = floating overlay), `autohide_delay_ms`, `show_running`, `show_recents`, `minimise_effect` (`scale`/`slide`/`genie`), `pinned` | markhor-dock, markhor-wm |
| `panel.toml` | `show_battery`, `show_wifi`, `show_sound`, `show_spotlight`, `show_control_center`, `clock_seconds`, `clock_24h` | markhor-panel |
| `control.toml` | `show_wifi`, `show_bluetooth`, `show_sound`, `show_brightness`, `show_dark_mode`, `show_focus`, `show_night_mode` | markhor-control |
| `widgets.toml` | `enabled` (default `true`, the desktop-widgets master switch), `widgets = ["clock", "calendar", "weather", "reminders", "upnext"]` (selection + stack order; missing = Clock + Calendar, `[]` = none) | markhor-widgets |
| `corners.toml` | `top_left`, `top_right`, `bottom_left`, `bottom_right` → `none`, `mission-control`, `launchpad`, `notification-center`, `lock-screen`, `show-desktop` | markhor-wm |
| `notify.toml` | `dnd`, `disabled_apps` (array) | markhor-notify |
| `lock.toml` | `lock_idle_minutes`, `saver_idle_minutes`, `require_password` | markhor-session, markhor-saver |
| `login.toml` | Login / lock screen: `preset`, box position/offsets/style/opacity/radius, `density`, picture, greeting, clock size/weight/font/seconds, date format, wallpaper/gradient/solid, logo, password field style, power buttons, keyboard/session chips, accent (see Login screen below) | markhor-lock, Settings preview |
| `wm.toml` | `comp_mode` (`auto`/`on`/`off` — applies at next login) | markhor-wm |
| `display.toml` | `mode` (`"1920x1080"`), `scale` | markhor-session (login), Settings applies live |
| `keyboard.toml` | `repeat_delay`, `repeat_rate` | markhor-session, Settings |
| `keybindings.toml` | action → binding (Settings → Keyboard edits this) | markhor-wm |
| `search.toml` | `apps`, `files`, `calculator` (Moonlight categories) | markhor-search |
| `sound.toml` | `bell` | markhor-session |
| `terminal.toml` | `profile` (`pro`/`basic`), `cursor_blink`, `padding_px`, `show_menubar` | Settings applies to terminal |
| `wallpapers.toml` | wallpaper v2: `[default]`, `[space.N]` overrides, `[[recents]]` (see Wallpaper below) | markhor-wm, markhor-lock, markhor-saver, Settings, Photos |
| `settings-ui.toml` | Settings sidebar width (written when you drag it) | markhor-settings |
| `session.toml` | `components`, `alarm_check_secs` (advanced) | markhor-session |
| `plugins.toml` | plugin enablement (advanced) | markhor-session |

Per-app files (`files-ui.toml`, `music.toml`, `photos.toml`,
`weather.toml`, `maps.toml`, `clock.toml`, `calculator.toml`,
`files-smart-folders.toml`) hold app state/preferences and are
written by the apps themselves; editing them by hand is safe but
rarely needed.

---

## Colours — `theme.toml [colors]`

All colours are `#rrggbb` hex strings.

| Token | Light default | Dark default | Paints |
|---|---|---|---|
| `background` | `#f5f5f7` | `#1e1e1e` | Window/page background |
| `surface` | `#fcfcfd` | `#2c2c2e` | Cards, panels, Dock, menus base |
| `surface_alpha` | `0.72` | `0.72` | Surface opacity 0–1 (frosted look) |
| `text` | `#1d1d1f` | `#f5f5f7` | Primary text |
| `text_secondary` | `#6e6e73` | `#a1a1a6` | Secondary text |
| `accent` | `#0071e3` | `#0a84ff` | Buttons, switches, highlights |
| `border` | `#d2d2d7` | `#48484a` | Hairlines, card borders |
| `selection` | `#0071e3` | `#0a84ff` | Selected rows/items |
| `menu_background` | `#fcfcfd` | `#2c2c2e` | Menu cards |
| `traffic_close` | `#ff5f57` | `#ff5f57` | Close button |
| `traffic_min` | `#febc2e` | `#febc2e` | Minimise button |
| `traffic_max` | `#28c840` | `#28c840` | Maximise button |
| `shadow` | `#000000` | `#000000` | Window shadow colour |
| `wallpaper_fallback` | `#14122e` | `#14122e` | Surround colour for Fit/Centre wallpapers (when the spec has no `bg`) and the desktop colour if a wallpaper cannot decode |

Other `theme.toml` fields: `name`, `mode` (`light`, `dark`,
`high-contrast`), `icon_theme`, `cursor_theme`, `cursor_size`,
`wallpaper` (fallback file name in the wallpapers dirs, used only
when `wallpapers.toml` has no default), `gtk_theme`.

> Switching Light/Dark in Settings rewrites `[colors]` from the
> built-in palette for that mode. Custom colours you set by hand
> are replaced — save a preset first if you want to keep them.

### Wallpaper — `wallpapers.toml` (v2)

Settings → Wallpaper is the editor: a desktop preview at your
screen's exact aspect (menu bar + Dock mock), fill modes
**Fill / Fit / Stretch / Centre / Tile**, an Apply-to scope
(**All Places** writes `[default]`; **This Place** writes
`[space.N]`), Recents, the built-in Aurora Light/Dark pair,
your pictures, and solid-colour/gradient swatches. Add Photo…
opens a file panel (PNG/JPEG/WebP decode in-process, no
ImageMagick); the copy into `~/.config/markhor/wallpapers/`
happens only when you press Set, so Cancel changes nothing.
Photos → Set as Wallpaper registers the photo the same way and
applies it to all Places. The lock screen and screen saver show
the same spec (blurred).

A fresh profile starts on **Markhor Highlands**
(`markhor-highlands.png`, one of Markhor's own wallpapers) in
both Light and Dark — a single wallpaper, not a light/dark
pair, so switching appearance does not swap it. High Contrast
starts on Markhor Onyx for maximum contrast under desktop
text. This is only the starting point for a profile with
nothing stored: a `wallpapers.toml` default or Place override,
or a `wallpaper` already stored in `theme.toml`, always wins,
so an existing choice is never overwritten by an update. The
Aurora Light/Dark pair is still built in and still swaps with
appearance when you pick it.

```toml
[default]
source = "image"          # image | solid | gradient
file = "my-photo.jpg"
mode = "fit"              # fill | fit | stretch | center | tile
bg = "#0b1026"            # optional Fit/Centre surround
# change_with_appearance = true   # Aurora pair default
# dark_file = "my-photo-dark.jpg" # optional dark variant

[space.1]                 # 0-based Space override
source = "solid"
color = "#0a4d8c"

[[recents]]               # maintained by Settings/Photos
source = "gradient"
from = "#1b2a6b"
to = "#7b2d8b"
angle = 90.0
```

Light/Dark switching never replaces a custom wallpaper; only a
paired wallpaper (the Aurora built-ins, or a spec with
`dark_file` + `change_with_appearance`) swaps its variant.
Centre is strict 1:1 (a larger image centre-crops). Old v1
files (numeric `"0" = "file.png"` keys — treated as 0-based
desktop numbers, as the old writers wrote them — or a
`wallpapers = [...]` array) are migrated on read and rewritten
as v2 on the next Set. Removing a Space renumbers overrides.

**Limit:** Markhor's window manager has a single root window, so
there is one wallpaper for the whole display. Per-display
wallpapers and Span across displays need a multi-display model
that does not exist yet; on a multi-monitor union root, Fill
already spans the union and Fit letterboxes it.

---

## Metrics — `metrics.toml`

Every geometry/typography/behaviour token. Types: `i32`/`u64`/`u32`
integers (px, ms or counts), `f64` floats, `bool`, `String`.
The Theme Editor exposes sliders for the main geometry tokens;
the rest are TOML-only. Out-of-range values are not clamped by
the loader — stay near the defaults (the editor's slider ranges
are a good guide).

<!-- BEGIN GENERATED METRICS TABLE -->
<!-- 232 metrics tokens, generated by scripts/gen-customisation-guide.py -->

| Token | Type | Default | What it moves |
|---|---|---|---|
| `panel_height` | i32 | `28` | Menu bar height (px) |
| `panel_font_size` | f64 | `11.0` | Menu bar text size (pt; derives from font_size unless pinned) |
| `panel_padding` | i32 | `16` | Menu bar horizontal padding / right-cluster gap base (px) |
| `dock_icon_size` | i32 | `48` | Dock icon size (px) |
| `dock_min_icon` | i32 | `24` | Smallest Dock icon size when shrinking to fit (px) |
| `dock_max_icon` | i32 | `96` | Largest Dock icon size (px) |
| `dock_padding` | i32 | `8` | Dock card inner padding (px) |
| `dock_gap` | i32 | `8` | Gap between Dock icons (px) |
| `dock_radius` | f64 | `18.0` | Dock card corner radius (px) |
| `dock_magnification` | f64 | `0.5` | Dock hover magnification extra scale (0.5 = +50%) |
| `dock_bottom_margin` | i32 | `6` | Gap between Dock card and screen bottom (px) |
| `dock_dot_row_height` | i32 | `10` | Dock running-dot row height below icons (px) |
| `dock_reveal_zone_px` | i32 | `16` | Dock auto-hide reveal zone height at screen bottom (px) |
| `window_radius` | f64 | `12.0` | Window corner radius (px) |
| `titlebar_height` | i32 | `28` | Window titlebar height (px) |
| `traffic_diameter` | i32 | `12` | Traffic-light button diameter (px) |
| `traffic_gap` | i32 | `8` | Gap between traffic lights (px) |
| `traffic_margin` | i32 | `12` | Traffic-light inset from window edge (px) |
| `menu_radius` | f64 | `10.0` | Menu card corner radius (px) |
| `menu_item_height` | i32 | `26` | Menu item row height (px) |
| `menu_font_size` | f64 | `11.0` | Menu text size (pt; derives from font_size unless pinned) |
| `menu_min_width` | i32 | `220` | Minimum menu width (px) |
| `menu_padding_y` | i32 | `5` | Menu card top/bottom inner padding (px) |
| `menu_padding_x` | i32 | `14` | Menu card text/track/separator horizontal inset (px) |
| `menu_separator_height` | i32 | `9` | Menu separator row height (px) |
| `menu_slider_min_width` | i32 | `280` | Minimum width of a panel dropdown carrying a slider row (px) |
| `font_family` | String | `"Inter"` | UI font family |
| `font_size` | f64 | `11.0` | Base UI text size (pt) — panel/menu/small derive from it |
| `small_font_size` | f64 | `10.0` | Secondary text size (pt; derives as font_size-2, floor 10, unless pinned) |
| `shadow_radius` | i32 | `28` | Window shadow blur radius (px) |
| `shadow_alpha` | f64 | `0.38` | Window shadow opacity 0-1 |
| `shadow_offset_y` | i32 | `10` | Window shadow vertical offset (px) |
| `animation_ms` | u64 | `160` | Base animation duration (ms) |
| `launcher_columns` | i32 | `7` | Markpad grid columns |
| `sidebar_width` | i32 | `232` | Default app sidebar width (px) |
| `banner_width` | i32 | `360` | Notification banner width (px) |
| `banner_radius` | f64 | `14.0` | Notification banner corner radius (px) |
| `control_tile_radius` | f64 | `16.0` | Control Hub tile corner radius (px) |
| `spotlight_width` | i32 | `680` | Moonlight panel width (px) |
| `control_panel_width` | i32 | `384` | Control Hub panel width (px) |
| `widget_radius` | f64 | `20.0` | Widget card corner radius (px) |
| `veil_alpha` | f64 | `0.55` | Markpad veil tint alpha 0-1 |
| `translucency_alpha` | f64 | `0.72` | Frosted panel tint alpha 0-1 (lower = more see-through) |
| `blur_divisor` | i32 | `16` | Frosted blur strength (snapshot downscale factor; bigger = blurrier) |
| `mc_dim_alpha` | f64 | `0.30` | Mission Deck background dim alpha 0-1 |
| `animation_scale` | f64 | `1.0` | Global animation speed multiplier (0.5-2.0) |
| `reduce_motion` | bool | `false` | Reduce Motion: animations become instant |
| `animations_enabled` | bool | `true` | Global animation on/off (off = transitions instant) |
| `animation_intensity` | f64 | `1.0` | Animation travel/scale/bounce amount 0-1.5 (1 = designed) |
| `dock_alpha` | f64 | `0.0` | Dock card opacity (0 = theme; comp-off blends toward wallpaper colour) |
| `dock_animation_ms` | u64 | `120` | Dock magnification settle time (ms) |
| `dock_autohide_animation_ms` | u64 | `240` | Dock auto-hide slide duration (ms) |
| `dock_bounce` | bool | `true` | Dock launch bounce on/off |
| `dock_bounce_ms` | u64 | `600` | Dock launch-bounce period (ms) |
| `window_animation_ms` | u64 | `240` | Window open/maximise/fullscreen duration (ms) |
| `workspace_animation_ms` | u64 | `320` | Places slide duration (ms) |
| `page_animation_ms` | u64 | `200` | Page/control transition duration (ms) |
| `window_open_scale_delta` | f64 | `0.04` | Window open scale delta at intensity 1 |
| `wallpaper_animation_ms` | u64 | `420` | Wallpaper crossfade duration, compositor-on (ms) |
| `reduce_transparency` | bool | `false` | Reduce Transparency: frosted surfaces paint opaque |
| `increase_contrast` | bool | `false` | Increase Contrast: secondary text/borders blend toward text colour |
| `differentiate_without_colour` | bool | `false` | Differentiate Without Colour: shape cues where colour alone showed state |
| `scroll_direction` | String | `"natural"` | natural (content follows gesture) or traditional |
| `smooth_scrolling` | bool | `true` | Animated wheel scrolling in lists |
| `scrollbar_visibility` | String | `"automatic"` | always | automatic | when-scrolling |
| `scrollbar_click` | String | `"page"` | Track click: page (page up/down) or position (jump) |
| `scroll_speed` | f64 | `1.0` | Wheel scroll speed multiplier 0.5-2.0 |
| `pointer_speed` | f64 | `1.0` | Pointer acceleration 0.5-2.0 (xset m) |
| `double_click_ms` | i64 | `350` | Double-click interval (ms, 200-800) |
| `mac_style_icons` | bool | `true` | Mac-style icon remapping for Linux apps |
| `gtk_follow_theme` | bool | `true` | GTK apps follow the Markhor theme (off = Adwaita escape hatch) |
| `panel_alpha` | f64 | `0.0` | Menu bar opacity override 0.45-1.0 (0 = theme translucency) |
| `resize_border` | i32 | `5` | Window edge resize grab thickness (px) |
| `resize_corner` | i32 | `14` | Window corner resize grab square (px) |
| `minimise_animation_ms` | u64 | `340` | Minimise animation duration (ms) |
| `launchpad_animation_ms` | u64 | `260` | Markpad animation duration (ms) |
| `popover_animation_ms` | u64 | `190` | Popover animation duration (ms) |
| `menu_animation_ms` | u64 | `160` | Menu animation duration (ms) |
| `banner_animation_ms` | u64 | `280` | Notification banner animation duration (ms) |
| `mission_control_animation_ms` | u64 | `320` | Mission Deck animation duration (ms) |
| `spotlight_animation_ms` | u64 | `210` | Moonlight animation duration (ms) |
| `control_center_animation_ms` | u64 | `210` | Control Hub animation duration (ms) |
| `popover_entrance_offset` | i32 | `12` | Popover entrance travel (px) |
| `popover_entrance_scale` | f64 | `0.98` | Popover entrance start scale |
| `radius_xs` | f64 | `4.0` | Extra-small corner radius (px) |
| `radius_sm` | f64 | `6.0` | Small corner radius (px) |
| `radius_md` | f64 | `8.0` | Medium corner radius (px) |
| `radius_lg` | f64 | `10.0` | Large corner radius (px) |
| `radius_xl` | f64 | `14.0` | Extra-large corner radius (px) |
| `selection_radius` | f64 | `7.0` | Selection bubble corner radius (px) |
| `control_radius` | f64 | `7.0` | Button/field corner radius (px) |
| `card_radius` | f64 | `12.0` | Grouped card corner radius (px) |
| `popover_card_radius` | f64 | `18.0` | Large popover (Control Hub) corner radius (px) |
| `title_font_size` | f64 | `18.0` | Title text size (pt) |
| `heading_font_size` | f64 | `13.0` | Heading text size (pt) |
| `caption_font_size` | f64 | `10.0` | Caption text size (pt) |
| `spacing_xs` | i32 | `4` | Extra-small spacing step (px) |
| `spacing_sm` | i32 | `8` | Small spacing step (px) |
| `spacing_md` | i32 | `12` | Medium spacing step (px) |
| `spacing_lg` | i32 | `16` | Large spacing step (px) |
| `spacing_xl` | i32 | `24` | Extra-large spacing step (px) |
| `files_sidebar_width` | i32 | `190` | Files sidebar width (px) |
| `files_toolbar_crumb_min_width` | i32 | `64` | Minimum usable Files breadcrumb width (px; reserved right of back/forward, below it the view switcher and row-2 actions shrink proportionally inside the window) |
| `preview_sidebar_width` | i32 | `150` | Preview sidebar width (px) |
| `preview_empty_max_width` | i32 | `600` | Maximum Preview empty-state text-box width (px; capped to the canvas pane and centred on it) |
| `store_sidebar_width` | i32 | `200` | Store sidebar width (px) |
| `store_empty_max_width` | i32 | `600` | Maximum Store empty-state text-box width (px; capped to the pane and centred on it) |
| `store_detail_card_max_width` | i32 | `300` | Maximum Store detail Screenshots-card width (px; capped to the pane) |
| `notes_sidebar_width` | i32 | `300` | Notes sidebar width (px) |
| `notes_sidebar_min_width` | i32 | `120` | Minimum Notes sidebar width (px; the sidebar shrinks to this at narrow widths so the editor keeps its reserve) |
| `notes_editor_min_width` | i32 | `304` | Minimum usable Notes editor width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the format toolbar keeps real hit widths) |
| `calculator_pad_width` | i32 | `320` | Calculator main pad width (px; display plus 5 key columns, shrinks proportionally with the scientific pad at narrow widths) |
| `calculator_scientific_width` | i32 | `186` | Calculator scientific pad width (px; 3 key columns, shrinks proportionally with the main pad at narrow widths so no column leaves the window) |
| `notes_empty_max_width` | i32 | `600` | Maximum Notes empty-state text-box width (px; capped to the editor pane and centred on it) |
| `calendar_sidebar_width` | i32 | `236` | Calendar sidebar width (px) |
| `reminders_sidebar_width` | i32 | `252` | Reminders sidebar width (px) |
| `contacts_sidebar_width` | i32 | `292` | Contacts sidebar width (px) |
| `contacts_sidebar_min_width` | i32 | `120` | Minimum Contacts sidebar width (px; the sidebar shrinks to this at narrow widths so the editor pane keeps its reserve) |
| `contacts_editor_min_width` | i32 | `304` | Minimum usable Contacts editor-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so field labels, heading and footer buttons stay readable) |
| `contacts_empty_max_width` | i32 | `600` | Maximum Contacts empty-state text-box width (px; capped to the pane and centred on it) |
| `voicememos_empty_max_width` | i32 | `600` | Maximum Voice Notes empty-state text-box width (px; capped to the window and centred on it) |
| `player_empty_max_width` | i32 | `600` | Maximum Player empty-state text-box width (px; capped to the video stage and centred in it) |
| `maps_actions_max_width` | i32 | `792` | Maximum Maps actions-row backing-pill width (px; capped to the window, buttons shrink inside it) |
| `contacts_avatar_size` | i32 | `32` | Contacts list avatar diameter (px) |
| `contacts_avatar_detail_size` | i32 | `56` | Contacts detail avatar diameter (px) |
| `contacts_label_column_min_width` | i32 | `110` | Contacts editor label column minimum width (px; grows to widest measured label + spacing_md) |
| `calendar_label_column_min_width` | i32 | `96` | Calendar event editor label column minimum width (px; grows to widest measured label + spacing_md) |
| `form_field_min_width` | i32 | `160` | Minimum usable form field width the label column clamp preserves (px) |
| `calendar_header_title_min_width` | i32 | `120` | Minimum Calendar period-title width reserved beside the segmented control (px) |
| `calendar_today_button_min_width` | i32 | `70` | Minimum Calendar Today button width (px; grows to the measured label) |
| `calendar_year_min_font_size` | i32 | `8` | Floor for Calendar Year mini-month type when it scales to fit narrow cells (pt) |
| `calendar_new_button_min_width` | i32 | `128` | Minimum Calendar New Calendar button width (px; grows to the measured label) |
| `calendar_footer_button_min_width` | i32 | `100` | Minimum Calendar Import/Export button width (px; grows to the measured label, stacks when the pair overflows the sidebar) |
| `calendar_month_day_min_size` | i32 | `22` | Minimum Calendar Month day-number box / today circle size (px; grows to the widest measured two-digit day) |
| `calendar_week_day_min_size` | i32 | `26` | Minimum Calendar Week day-number box / today circle size (px; grows to the widest measured two-digit day) |
| `calendar_day_time_min_width` | i32 | `120` | Minimum Calendar Day timed-card time-column width (px; grows to the widest measured time range) |
| `calendar_day_title_min_width` | i32 | `120` | Minimum Calendar Day timed-card title-column width preserved inside the card (px; the card bound wins) |
| `calendar_search_empty_max_width` | i32 | `600` | Maximum Calendar search empty-state text-box width (px; capped to the pane and centred on it) |
| `photos_sidebar_width` | i32 | `216` | Photos sidebar width (px) |
| `photos_empty_max_width` | i32 | `600` | Maximum Photos empty-state text-box width (px; capped to the pane and centred on it) |
| `photos_header_search_min_width` | i32 | `120` | Minimum usable Photos grid-header search-field width (px; below it search and Slideshow shrink proportionally inside the pane) |
| `photos_viewer_text_min_width` | i32 | `80` | Minimum usable Photos viewer text width (px; title, count, Zoom and status reserve it, below it the viewer toolbar and bottom buttons shrink proportionally) |
| `music_sidebar_width` | i32 | `224` | Music sidebar width (px) |
| `music_empty_max_width` | i32 | `600` | Maximum Music empty-state text-box width (px; capped to the pane and centred on it) |
| `music_header_heading_min_width` | i32 | `80` | Minimum usable Music view-heading width (px; below it search and the group back button shrink proportionally inside the pane) |
| `music_player_title_min_width` | i32 | `80` | Minimum usable Music now-playing title width (px; below it transport moves to its own row inside the pane and Volume/slider shrink proportionally) |
| `music_eq_panel_height` | i32 | `266` | Music equaliser panel height (px) |
| `music_eq_slider_height` | i32 | `84` | Music EQ slider height (px) |
| `music_eq_preset_button_width` | i32 | `132` | Music EQ preset button width (px) |
| `volume_slider_width` | i32 | `120` | Volume slider track width (px) |
| `weather_sidebar_width` | i32 | `238` | Weather sidebar width (px) |
| `weather_sidebar_min_width` | i32 | `120` | Minimum Weather sidebar width (px; the sidebar shrinks to this at narrow widths so the forecast pane keeps its reserve) |
| `weather_main_min_width` | i32 | `308` | Minimum usable Weather forecast-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the hero temperature and 10-day rows stay whole and unoverlapped) |
| `weather_status_band_height` | i32 | `36` | Weather status-band height (px; the bottom status strip the 10-day rows end above, so no daily row overlaps the status line or lingers stale under Radar) |
| `weather_empty_max_width` | i32 | `600` | Maximum Weather empty-state text-box width (px; capped to the pane and centred on it) |
| `podcasts_sidebar_width` | i32 | `250` | Podcasts sidebar width (px) |
| `podcasts_empty_max_width` | i32 | `600` | Maximum Podcasts empty-state text-box width (px; capped to the pane and centred on it) |
| `podcasts_player_title_min_width` | i32 | `80` | Minimum usable Podcasts now-playing title width (px; below it the Volume/Speed/Pause/Stop group shrinks proportionally, reserving title and clock) |
| `fonts_sidebar_width` | i32 | `250` | Fonts sidebar width (px) |
| `fonts_sidebar_min_width` | i32 | `120` | Minimum Fonts sidebar width (px; the sidebar shrinks to this at narrow widths so the preview pane keeps its reserve) |
| `fonts_preview_min_width` | i32 | `308` | Minimum usable Fonts preview-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the install field and buttons stay reachable) |
| `fonts_install_field_min_width` | i32 | `96` | Minimum natural width of the Fonts install-path field (px; below it the install row shrinks proportionally instead of the field collapsing to zero) |
| `fonts_empty_max_width` | i32 | `600` | Maximum Fonts empty-state text-box width (px; capped to the pane and centred on it) |
| `fonts_collections_top` | i32 | `42` | Fonts Collections first-row top (px; bounded below by the heading line height plus spacing so large text never overlaps the heading) |
| `sidebar_min_width` | i32 | `140` | App sidebar divider minimum width (px) |
| `sidebar_max_width` | i32 | `420` | App sidebar divider maximum width (px) |
| `settings_sidebar_min_width` | i32 | `160` | Settings sidebar minimum width (px) |
| `settings_sidebar_max_width` | i32 | `340` | Settings sidebar maximum width (px) |
| `settings_content_min_width` | i32 | `352` | Settings content column minimum width (px; the sidebar shrinks, then collapses to the icon rail, to preserve it at narrow window widths) |
| `settings_sidebar_rail_width` | i32 | `56` | Settings collapsed icon-rail sidebar width (px; below the minimum sidebar the labels/search hide and page icons stay clickable) |
| `focus_ring_inset` | i32 | `2` | Keyboard focus ring inset from control rect (px) |
| `divider_grab_half_width` | i32 | `4` | Sidebar divider grab half-width (px) |
| `cursor_default` | String | `"left_ptr"` | Default cursor name (cursor theme) |
| `cursor_text` | String | `"text"` | Text-field cursor name |
| `cursor_divider_v` | String | `"ew-resize"` | Vertical divider cursor name |
| `cursor_divider_h` | String | `"ns-resize"` | Horizontal divider cursor name |
| `cursor_drag` | String | `"move"` | Drag cursor name |
| `cursor_busy` | String | `"wait"` | Busy cursor name |
| `grouped_card_inset` | i32 | `16` | Settings grouped-card horizontal inset (px) |
| `grouped_card_top` | i32 | `16` | Settings grouped-card top offset (px) |
| `grouped_separator_alpha` | f64 | `0.5` | Grouped-card separator alpha 0-1 |
| `dock_label_delay_ms` | u64 | `500` | Dock hover label delay (ms) |
| `caret_blink_ms` | u64 | `530` | Text caret blink half-period (ms; 0 = steady) |
| `spring_tab_delay_ms` | u64 | `600` | Files spring-loaded tab delay (ms; 0 = instant) |
| `button_height` | i32 | `26` | Standard button height (px) |
| `settings_control_height` | i32 | `24` | Settings grouped-row control height (px; grows with font_size) |
| `button_min_width` | i32 | `48` | Preferred minimum button width in a bounded measured button row (px; the row bound wins) |
| `field_height` | i32 | `28` | Standard text-field height (px) |
| `focus_ring_width` | f64 | `2.0` | Keyboard focus ring width (px) |
| `disabled_alpha` | f64 | `0.45` | Disabled control opacity 0-1 |
| `hover_tint_alpha` | f64 | `0.08` | Hover tint alpha 0-1 |
| `pressed_tint_alpha` | f64 | `0.16` | Pressed tint alpha 0-1 |
| `performance_mode` | String | `"auto"` | auto | full | reduced effects profile |
| `remote_frame_fps` | u32 | `30` | Frame cap in reduced profile (fps) |
| `frame_fps` | u32 | `60` | Frame cap in full profile (fps) |
| `compositor_settle_ms` | u64 | `300` | Compositor settle repaint window after motion (ms) |
| `remote_motion_scale` | f64 | `1.0` | Motion duration multiplier in reduced profile |
| `repaint_block_px` | i32 | `32` | Changed-block repaint block size (px) |
| `line_height_factor` | f64 | `1.35` | Line height = font size x this factor |
| `row_padding_x` | i32 | `10` | Row content left/right inset (px) |
| `row_padding_y` | i32 | `5` | Row content top/bottom inset (px) |
| `selection_padding_x` | i32 | `8` | Text inset from selection bubble left/right edge (px) |
| `selection_padding_y` | i32 | `4` | Text clearance from selection bubble top/bottom edge (px) |
| `paragraph_spacing` | i32 | `8` | Extra gap between paragraphs/info lines (px) |
| `list_row_height` | i32 | `30` | Single-line list/sidebar row height (px) |
| `dense_row_height` | i32 | `24` | Dense single-line row pitch (compact lists) |
| `sidebar_row_height` | i32 | `32` | Sidebar row pitch (all apps + Settings) |
| `comfortable_row_height` | i32 | `38` | Comfortable row pitch (icon rows, albums) |
| `two_line_row_height` | i32 | `46` | Two-line row pitch (title + subtitle rows) |
| `large_row_height` | i32 | `54` | Large row pitch (icon + two lines, Moonlight/Store) |
| `card_row_height` | i32 | `64` | Card row pitch (three-line list cards, Notes) |
| `form_row_height` | i32 | `48` | Settings/form row pitch (label + control) |
| `card_padding` | i32 | `16` | Grouped card inner padding (px) |
| `section_gap` | i32 | `20` | Gap between sections/groups (px) |
| `content_edge_padding` | i32 | `20` | Markhor Store content edge padding (px; sidebar to content pane and pane to window edge) |
| `toolbar_padding` | i32 | `16` | Files toolbar edge padding (px; sidebar/window edge to controls) |
| `toolbar_gap` | i32 | `12` | Gap between Files toolbar controls (px) |
| `label_control_gap` | i32 | `12` | Gap between a label and its control (px) |
| `settings_page_top` | i32 | `64` | Settings page first-row content y, same on every page (px) |
| `settings_heading_gap` | i32 | `46` | Settings heading top above the first row (px; heading y = settings_page_top - this) |
| `status_band_height` | i32 | `40` | Settings status band height at the window bottom (px; grows with font_size) |
| `cc_gap` | i32 | `12` | Control Hub tile gap (px) |
| `auth_sheet_width` | i32 | `400` | Authentication sheet width (px; grows with font_size) |
| `auth_icon_size` | i32 | `48` | Authentication sheet action/lock icon diameter (px) |
| `desktop_drop_border_px` | i32 | `4` | Desktop drop-target border thickness (px) |
| `desktop_drop_fill_alpha` | f64 | `0.14` | Desktop drop-target wash alpha 0-1 |
| `weather_radar_zoom` | i32 | `7` | Weather radar initial zoom level |
| `weather_radar_opacity` | f64 | `0.8` | Weather radar overlay opacity 0-1 |
| `podcasts_result_row_height` | i32 | `58` | Podcasts Discover result row height (px) |
| `podcasts_artwork_size` | i32 | `44` | Podcasts artwork tile size (px) |
| `podcasts_search_field_width` | i32 | `340` | Podcasts search field width (px) |
| `podcasts_search_limit` | i32 | `25` | Podcasts directory results per query |
<!-- END GENERATED METRICS TABLE -->

### Balanced spacing system (v0.0.159)

One spacing system everywhere by default, on a 4pt scale
(`spacing_xs/sm/md/lg/xl` = 4/8/12/16/24):

| Role | Token | Default |
|---|---|---|
| Line height | `line_height_factor` | 1.35 x font size |
| Paragraph gap | `paragraph_spacing` | 8 |
| Dense row | `dense_row_height` | 24 |
| Standard row | `list_row_height` | 30 |
| Sidebar row | `sidebar_row_height` | 32 |
| Comfortable row | `comfortable_row_height` | 38 |
| Two-line row | `two_line_row_height` | 46 |
| Large row | `large_row_height` | 54 |
| Card row | `card_row_height` | 64 |
| Form row | `form_row_height` | 48 |
| Card padding | `card_padding` | 16 |
| Section gap | `section_gap` | 20 |
| Content edge padding | `content_edge_padding` | 20 |
| Toolbar padding / gap | `toolbar_padding` / `toolbar_gap` | 16 / 12 |
| Label-to-control gap | `label_control_gap` | 12 |

Change one token and every app moves together; per-app
spacing literals are gated by `scripts/audit-spacing.py`.

Text-size roles derive from `font_size` (`panel_font_size` and
`menu_font_size` follow it, `small_font_size` is `font_size − 2`
floored at 10) unless you pin them explicitly in `metrics.toml`.

---

## Login / lock screen — `login.toml`

**Settings → Login Screen** is the easy way: a live preview at the
top, one-click presets (Classic / Centre Card / Left Minimal /
Minimal — your greeting, picture, wallpaper and accent are kept),
and a preview modal with Apply/Cancel for every multi-value field.
Cancel writes nothing. Everything is stored in
`~/.config/markhor/login.toml` and the lock screen reloads it on
every draw, so hand edits apply live too.

What you can change: login box position (centre/left/right/top/
bottom) plus x/y offsets (clamped on screen), box style (card /
minimal / no box — minimal has no box at all, a soft scrim follows
the column so type reads on any wallpaper, and box opacity sets the
scrim strength), column alignment (centred, or left where clock,
picture, name and field share one edge), opacity and corner radius, spacing density
(compact / balanced / spacious — one measured spacing system, so
elements never touch or overlap, including at large text sizes),
user picture (show/hide, size, circle/squircle, ring, custom image
— otherwise `~/.face`, otherwise your initial), user name,
greeting text, clock (position, size, weight, font, 12/24-hour,
seconds), date (full/short/numeric, or hidden), background (your
wallpaper, an own login wallpaper, gradient, or solid; blur and
dim), Markhor logo (show/hide, size, position, auto/white/black/
accent/quiet mark), password field (pill/rounded/underlined/frosted glass), Sleep/Restart/
Shut Down buttons (real logind actions, off by default, they never
unlock the session), keyboard-layout and session-name chips, and
the accent colour. **Lock Now** previews it for real; **Reset
Defaults** restores the classic screen.

Honest scope: this shapes Markhor's own PAM lock screen. Markhor
ships its own LightDM greeter (`markhor-greeter`, native X11) for
the screen *before* you log in, but it is opt-in: an administrator
enables it in LightDM's config — read
`/usr/share/markhor/greeter/README.md`; it is never applied
automatically, and it does not read `login.toml` yet. There is deliberately no
log-out button on the lock screen: that would be an
unauthenticated session action.


## Positioning

What you can move/resize, and how:

| Element | Options | Where |
|---|---|---|
| Dock | Icon size, gap, padding, bottom margin, magnification, autohide + delay, **Reserve space for Dock** (off by default: the Dock is a floating overlay and windows use the full area below the menu bar; on reserves a band above the Dock, live), recents, minimise effect. **Position is bottom-only** (macOS-style side Docks are not implemented). Drag its top edge to resize. | Theme Editor, Desktop & Dock, `dock.toml`, metrics `dock_*` |
| Menu bar | Height, padding, opacity, which items show, clock format/seconds | Theme Editor, Menu Bar, `panel.toml`, `panel_*` metrics |
| Widgets | **Show desktop widgets** master switch plus one switch per card (Clock, Calendar, Weather, Reminders, Up Next), live; turning the master off keeps your choices, and hand-edited order is honoured (stack is right-anchored, clamped above the Dock) | Desktop & Dock, Theme Editor choices, `widgets.toml` |
| Control Hub | Panel width, tile radius, which modules show | Theme Editor, Control Hub, `control.toml` |
| Sidebars | Per-app widths (metrics `*_sidebar_width`); drag dividers in apps and Settings | Theme Editor sliders, drag |
| Windows | Corner radius, titlebar height, traffic-light size/gap/margin, resize grab thickness, shadow | metrics `window_*`, `traffic_*`, `resize_*`, `shadow_*` |
| Hot corners | Action per corner | Theme Editor, Desktop & Dock, `corners.toml` |
| Moonlight / banners | Widths, radii | metrics `spotlight_width`, `banner_*` |
| Markpad | Grid columns | metric `launcher_columns` |

The Dock is a **floating overlay by default** (v0.0.246): window
placement, maximise, tiling and `_NET_WORKAREA` use the full area
below the menu bar whether auto-hide is on or off, and the Dock
card floats above the windows — clicks beside the card reach the
app underneath. In true fullscreen the Dock hides and reveals
only while the pointer is at the bottom edge inside the Dock's
width. Turn on **Reserve space for Dock** (Desktop & Dock, or
`reserve_space = true` in `dock.toml`) if you would rather
windows stop above the Dock band; maximised windows re-lay out
immediately either way.

### Desktop widgets

Settings → **Desktop & Dock** → **Desktop Widgets** has a
**Show desktop widgets** master switch and one switch per card:
Clock, Calendar, Weather, Reminders and Up Next. Every switch
applies immediately — cards appear or disappear without logging
out — and is kept for your next login. Turning the master switch
off hides the whole stack but keeps your choices, so turning it
back on restores the same cards; you can also change the choices
while it is off. A card switched back on returns to its usual
place in the stack.

The same state is `widgets.toml`: `enabled = true|false` plus
`widgets = [...]` in stack order. No file (or no `widgets` key)
means Clock + Calendar; `widgets = []` really means none.
Unknown names are ignored and duplicates collapse. The Theme
Editor's **Desktop widget choices** chips edit the same
selection; the master switch lives in Desktop & Dock.

---

## Settings GUI map

| Page | Controls |
|---|---|
| General | Overview links |
| Appearance | Mode, accent, text size, font, wallpaper, icon theme, mac-style icons, terminal profile/menu bar, compositing, theme gallery |
| **Theme Editor** | Presets (apply/save/export/import), revert/reset, every colour (palette + hex + RGB sliders), surface opacity, geometry sliders, positioning mirrors |
| Wallpaper | Wallpaper choice |
| Screen Saver / Lock Screen | Idle timeouts, require password |
| Login Screen | Presets, live preview, box position/style/spacing density, picture, greeting, clock/date, background, logo, password field, power buttons, chips, accent; preview modals with Apply/Cancel |
| Focus | Do Not Disturb |
| Motion & Animation | Animation speed, Reduce Motion, performance profile, frame rate |
| Desktop & Dock | Dock size/magnification/autohide/reserve space (overlay default)/recents/minimise effect/hot corners, desktop widgets (master switch + Clock/Calendar/Weather/Reminders/Up Next) |
| Menu Bar | Panel items, clock, opacity |
| Control Hub | Module visibility |
| Network / Bluetooth / Battery / Storage / Printers & Scanners / Language & Region / Users | Status (honest info pages) |
| Sound | Volume, bell |
| Displays | Resolution, scaling |
| Keyboard | Repeat delay/rate, rebindable shortcuts |
| Mouse & Trackpad | Pointer speed, double-click, cursor theme/size |
| Scrolling & Pagination | Direction, smooth scrolling, scrollbar visibility/click/speed |
| Privacy & Security | Per-app notification switches |
| Accessibility | Reduce Motion/Transparency, Increase Contrast, Differentiate Without Colour, text/cursor size |
| Notifications | Do Not Disturb, per-app switches |
| Moonlight | Result categories |
| Login Items | Autostart toggles |
| Default Apps | Browser/mail/files/text/image/PDF defaults |
| Date & Time | Clock format |
| Software Update | apt update check, open Store |
| About | Version/theme/icons |

Every control writes the same TOML files described here — the GUI
and hand-editing never fight; last write wins, live.

---

## Presets: apply, save, share

A preset is **one TOML file**: theme fields + `[colors]` +
a complete `[metrics]` table. Shipped presets live in
`/usr/share/markhor/themes/` (repo: `assets/themes/`); yours live
in `~/.config/markhor/themes/`.

- **Apply** — Settings → Theme Editor → click a preset name.
  Applying replaces `theme.toml` and `metrics.toml` (Revert
  restores both).
- **Save current** — type a name, click Save. The complete
  effective theme + metrics are written, so the preset reproduces
  your desktop exactly.
- **Export** — type a path (e.g. `~/my-theme.toml`), click Export.
  Send that one file to anyone; it is the whole theme.
- **Import** — type the path, click Import. The file is validated
  first (mode, every colour hex, every metrics key known and
  correctly typed); a bad file changes nothing and says why.
  Export → import → export is byte-stable.

### Shipped example themes

| Preset | Look |
|---|---|
| Markhor Light | Built-in light palette, default metrics |
| Markhor Dark | Built-in dark palette, default metrics |
| Sahara | Warm sand light theme, larger radii, roomier rows |
| Midnight Teal | Deep teal dark theme, tighter radii/spacing |

![Sahara preset](screenshots/customisation/preset-sahara.png)

![Midnight Teal preset](screenshots/customisation/preset-midnight-teal.png)

![Markhor Dark preset](screenshots/customisation/preset-markhor-dark.png)

The files are complete worked examples — copy one and edit it:
`assets/themes/sahara.toml` in the repo, or
`/usr/share/markhor/themes/sahara.toml` on an installed system.

---

## Recipes

**Compact mode** (more on screen):

```toml
# metrics.toml
font_size = 10.0
list_row_height = 24
spacing_md = 8
spacing_lg = 12
panel_height = 24
dock_icon_size = 40
```

**Large text / accessibility:**

```toml
# metrics.toml
font_size = 16.0
list_row_height = 40
row_padding_x = 14
reduce_transparency = true
increase_contrast = true
```

(Or Settings → Accessibility — same tokens.)

**Minimal Dock:**

```toml
# dock.toml
autohide = true
show_recents = false
magnification = false
icon_size = 40
```

**Colourful accent everywhere:** set `accent` *and* `selection`
to the same hex in `theme.toml [colors]`, or use the Theme
Editor accent swatch (it writes both).

**Square, flat look:**

```toml
# metrics.toml
window_radius = 4.0
card_radius = 4.0
dock_radius = 8.0
shadow_alpha = 0.15
translucency_alpha = 1.0
```

**Back up your whole setup:** copy `~/.config/markhor/` — that
directory *is* your customisation. Restore by copying it back.

---

## Troubleshooting

- **I edited a file and nothing changed.** Check the file is in
  `~/.config/markhor/` and the key is spelled exactly as in the
  tables. Unknown metrics keys are ignored. Some things apply at
  next login by design: `wm.toml comp_mode`, display mode/scale
  (Settings applies those live), login items.
- **I broke theme.toml.** Invalid TOML or an invalid colour makes
  the loader fall back to the built-in light theme — your desktop
  keeps working, it just looks default. Fix the file, or delete
  `theme.toml`/`metrics.toml` to return to defaults. The Theme
  Editor's Reset does the same from the GUI.
- **My colours reset when I switched Light/Dark.** Mode switching
  rewrites `[colors]` from the built-in palette. Save a preset
  before switching if your colours matter.
- **A metric made layout look broken.** Extreme values (huge
  spacing, tiny sidebar) are honoured literally. Delete the key
  from `metrics.toml` to return that token to its default, or use
  Theme Editor → Reset.
- **Import was rejected.** The status line names the problem
  (unknown token, bad hex, wrong type). Nothing was written.
- **Where is the guide on an installed system?**
  `/usr/share/doc/markhor/CUSTOMISATION.md`; presets in
  `/usr/share/markhor/themes/`.
