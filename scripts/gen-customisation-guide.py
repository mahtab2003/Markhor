#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate the metrics-token table in docs/CUSTOMISATION.md from
crates/markhor-theme/src/lib.rs (struct fields + Default impl), so the
guide cannot silently drift from the code.

Usage:
  gen-customisation-guide.py           rewrite the marked table
  gen-customisation-guide.py --check   fail if table is stale or
                                       any token is undocumented
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
GUIDE = ROOT / "docs" / "CUSTOMISATION.md"
BEGIN = "<!-- BEGIN GENERATED METRICS TABLE -->"
END = "<!-- END GENERATED METRICS TABLE -->"

DESC = {
"animations_enabled":"Global animation on/off (off = transitions instant)","animation_intensity":"Animation travel/scale/bounce amount 0-1.5 (1 = designed)",
"dock_alpha":"Dock card opacity (0 = theme; comp-off blends toward wallpaper colour)","dock_animation_ms":"Dock magnification settle time (ms)",
"dock_autohide_animation_ms":"Dock auto-hide slide duration (ms)","dock_bounce":"Dock launch bounce on/off","dock_bounce_ms":"Dock launch-bounce period (ms)","window_animation_ms":"Window open/maximise/fullscreen duration (ms)","workspace_animation_ms":"Places slide duration (ms)","page_animation_ms":"Page/control transition duration (ms)","window_open_scale_delta":"Window open scale delta at intensity 1","wallpaper_animation_ms":"Wallpaper crossfade duration, compositor-on (ms)",
"panel_height":"Menu bar height (px)","panel_font_size":"Menu bar text size (pt; derives from font_size unless pinned)",
"panel_padding":"Menu bar horizontal padding / right-cluster gap base (px)","dock_icon_size":"Dock icon size (px)",
"dock_min_icon":"Smallest Dock icon size when shrinking to fit (px)","dock_max_icon":"Largest Dock icon size (px)",
"dock_padding":"Dock card inner padding (px)","dock_gap":"Gap between Dock icons (px)","dock_dot_row_height":"Dock running-dot row height below icons (px)","dock_reveal_zone_px":"Dock auto-hide reveal zone height at screen bottom (px)","dock_radius":"Dock card corner radius (px)",
"dock_magnification":"Dock hover magnification extra scale (0.5 = +50%)","dock_bottom_margin":"Gap between Dock card and screen bottom (px)",
"window_radius":"Window corner radius (px)","titlebar_height":"Window titlebar height (px)",
"traffic_diameter":"Traffic-light button diameter (px)","traffic_gap":"Gap between traffic lights (px)",
"traffic_margin":"Traffic-light inset from window edge (px)","menu_radius":"Menu card corner radius (px)",
"menu_item_height":"Menu item row height (px)","menu_font_size":"Menu text size (pt; derives from font_size unless pinned)",
"menu_min_width":"Minimum menu width (px)","menu_padding_y":"Menu card top/bottom inner padding (px)",
"menu_padding_x":"Menu card text/track/separator horizontal inset (px)","menu_separator_height":"Menu separator row height (px)","menu_slider_min_width":"Minimum width of a panel dropdown carrying a slider row (px)",
"font_family":"UI font family","font_size":"Base UI text size (pt) — panel/menu/small derive from it",
"small_font_size":"Secondary text size (pt; derives as font_size-2, floor 10, unless pinned)",
"shadow_radius":"Window shadow blur radius (px)","shadow_alpha":"Window shadow opacity 0-1",
"shadow_offset_y":"Window shadow vertical offset (px)","animation_ms":"Base animation duration (ms)",
"launcher_columns":"Markpad grid columns","sidebar_width":"Default app sidebar width (px)",
"banner_width":"Notification banner width (px)","banner_radius":"Notification banner corner radius (px)",
"control_tile_radius":"Control Hub tile corner radius (px)","spotlight_width":"Moonlight panel width (px)",
"control_panel_width":"Control Hub panel width (px)","widget_radius":"Widget card corner radius (px)",
"veil_alpha":"Markpad veil tint alpha 0-1","translucency_alpha":"Frosted panel tint alpha 0-1 (lower = more see-through)",
"blur_divisor":"Frosted blur strength (snapshot downscale factor; bigger = blurrier)",
"mc_dim_alpha":"Mission Deck background dim alpha 0-1","animation_scale":"Global animation speed multiplier (0.5-2.0)",
"reduce_motion":"Reduce Motion: animations become instant","reduce_transparency":"Reduce Transparency: frosted surfaces paint opaque",
"increase_contrast":"Increase Contrast: secondary text/borders blend toward text colour",
"differentiate_without_colour":"Differentiate Without Colour: shape cues where colour alone showed state",
"scroll_direction":"natural (content follows gesture) or traditional","smooth_scrolling":"Animated wheel scrolling in lists",
"scrollbar_visibility":"always | automatic | when-scrolling","scrollbar_click":"Track click: page (page up/down) or position (jump)",
"scroll_speed":"Wheel scroll speed multiplier 0.5-2.0","pointer_speed":"Pointer acceleration 0.5-2.0 (xset m)",
"double_click_ms":"Double-click interval (ms, 200-800)","mac_style_icons":"Mac-style icon remapping for Linux apps","gtk_follow_theme":"GTK apps follow the Markhor theme (off = Adwaita escape hatch)",
"panel_alpha":"Menu bar opacity override 0.45-1.0 (0 = theme translucency)",
"resize_border":"Window edge resize grab thickness (px)","resize_corner":"Window corner resize grab square (px)",
"minimise_animation_ms":"Minimise animation duration (ms)","launchpad_animation_ms":"Markpad animation duration (ms)",
"popover_animation_ms":"Popover animation duration (ms)","menu_animation_ms":"Menu animation duration (ms)",
"banner_animation_ms":"Notification banner animation duration (ms)","mission_control_animation_ms":"Mission Deck animation duration (ms)",
"spotlight_animation_ms":"Moonlight animation duration (ms)","control_center_animation_ms":"Control Hub animation duration (ms)",
"popover_entrance_offset":"Popover entrance travel (px)","popover_entrance_scale":"Popover entrance start scale",
"radius_xs":"Extra-small corner radius (px)","radius_sm":"Small corner radius (px)","radius_md":"Medium corner radius (px)",
"radius_lg":"Large corner radius (px)","radius_xl":"Extra-large corner radius (px)",
"selection_radius":"Selection bubble corner radius (px)","control_radius":"Button/field corner radius (px)",
"card_radius":"Grouped card corner radius (px)","popover_card_radius":"Large popover (Control Hub) corner radius (px)",
"title_font_size":"Title text size (pt)","heading_font_size":"Heading text size (pt)","caption_font_size":"Caption text size (pt)",
"spacing_xs":"Extra-small spacing step (px)","spacing_sm":"Small spacing step (px)","spacing_md":"Medium spacing step (px)",
"spacing_lg":"Large spacing step (px)","spacing_xl":"Extra-large spacing step (px)",
"files_sidebar_width":"Files sidebar width (px)","files_toolbar_crumb_min_width":"Minimum usable Files breadcrumb width (px; reserved right of back/forward, below it the view switcher and row-2 actions shrink proportionally inside the window)","preview_sidebar_width":"Preview sidebar width (px)","preview_empty_max_width":"Maximum Preview empty-state text-box width (px; capped to the canvas pane and centred on it)",
"store_sidebar_width":"Store sidebar width (px)","store_empty_max_width":"Maximum Store empty-state text-box width (px; capped to the pane and centred on it)","store_detail_card_max_width":"Maximum Store detail Screenshots-card width (px; capped to the pane)","notes_sidebar_width":"Notes sidebar width (px)","notes_sidebar_min_width":"Minimum Notes sidebar width (px; the sidebar shrinks to this at narrow widths so the editor keeps its reserve)","notes_editor_min_width":"Minimum usable Notes editor width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the format toolbar keeps real hit widths)","calculator_pad_width":"Calculator main pad width (px; display plus 5 key columns, shrinks proportionally with the scientific pad at narrow widths)","calculator_scientific_width":"Calculator scientific pad width (px; 3 key columns, shrinks proportionally with the main pad at narrow widths so no column leaves the window)","notes_empty_max_width":"Maximum Notes empty-state text-box width (px; capped to the editor pane and centred on it)",
"calendar_sidebar_width":"Calendar sidebar width (px)","reminders_sidebar_width":"Reminders sidebar width (px)",
"contacts_sidebar_width":"Contacts sidebar width (px)","contacts_sidebar_min_width":"Minimum Contacts sidebar width (px; the sidebar shrinks to this at narrow widths so the editor pane keeps its reserve)","contacts_editor_min_width":"Minimum usable Contacts editor-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so field labels, heading and footer buttons stay readable)","contacts_empty_max_width":"Maximum Contacts empty-state text-box width (px; capped to the pane and centred on it)","voicememos_empty_max_width":"Maximum Voice Notes empty-state text-box width (px; capped to the window and centred on it)","player_empty_max_width":"Maximum Player empty-state text-box width (px; capped to the window and centred on it)","maps_actions_max_width":"Maximum Maps actions-row backing-pill width (px; capped to the window, buttons shrink inside it)","contacts_avatar_size":"Contacts list avatar diameter (px)",
"contacts_avatar_detail_size":"Contacts detail avatar diameter (px)",
"contacts_label_column_min_width":"Contacts editor label column minimum width (px; grows to widest measured label + spacing_md)",
"calendar_label_column_min_width":"Calendar event editor label column minimum width (px; grows to widest measured label + spacing_md)",
"form_field_min_width":"Minimum usable form field width the label column clamp preserves (px)","photos_sidebar_width":"Photos sidebar width (px)","photos_empty_max_width":"Maximum Photos empty-state text-box width (px; capped to the pane and centred on it)","photos_header_search_min_width":"Minimum usable Photos grid-header search-field width (px; below it search and Slideshow shrink proportionally inside the pane)","photos_viewer_text_min_width":"Minimum usable Photos viewer text width (px; title, count, Zoom and status reserve it, below it the viewer toolbar and bottom buttons shrink proportionally)",
"music_sidebar_width":"Music sidebar width (px)","music_empty_max_width":"Maximum Music empty-state text-box width (px; capped to the pane and centred on it)","music_header_heading_min_width":"Minimum usable Music view-heading width (px; below it search and the group back button shrink proportionally inside the pane)","music_player_title_min_width":"Minimum usable Music now-playing title width (px; below it transport moves to its own row inside the pane and Volume/slider shrink proportionally)","music_eq_panel_height":"Music equaliser panel height (px)",
"music_eq_slider_height":"Music EQ slider height (px)","music_eq_preset_button_width":"Music EQ preset button width (px)",
"volume_slider_width":"Volume slider track width (px)","weather_sidebar_width":"Weather sidebar width (px)","weather_sidebar_min_width":"Minimum Weather sidebar width (px; the sidebar shrinks to this at narrow widths so the forecast pane keeps its reserve)","weather_main_min_width":"Minimum usable Weather forecast-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the hero temperature and 10-day rows stay whole and unoverlapped)","weather_status_band_height":"Weather status-band height (px; the bottom status strip the 10-day rows end above, so no daily row overlaps the status line or lingers stale under Radar)","weather_empty_max_width":"Maximum Weather empty-state text-box width (px; capped to the pane and centred on it)",
"podcasts_sidebar_width":"Podcasts sidebar width (px)","podcasts_empty_max_width":"Maximum Podcasts empty-state text-box width (px; capped to the pane and centred on it)","podcasts_player_title_min_width":"Minimum usable Podcasts now-playing title width (px; below it the Volume/Speed/Pause/Stop group shrinks proportionally, reserving title and clock)","fonts_sidebar_width":"Fonts sidebar width (px)","fonts_sidebar_min_width":"Minimum Fonts sidebar width (px; the sidebar shrinks to this at narrow widths so the preview pane keeps its reserve)","fonts_preview_min_width":"Minimum usable Fonts preview-pane width (px; reserved at narrow widths, the sidebar shrinks 1:1 below it so the install field and buttons stay reachable)","fonts_install_field_min_width":"Minimum natural width of the Fonts install-path field (px; below it the install row shrinks proportionally instead of the field collapsing to zero)","fonts_empty_max_width":"Maximum Fonts empty-state text-box width (px; capped to the pane and centred on it)","fonts_collections_top":"Fonts Collections first-row top (px; bounded below by the heading line height plus spacing so large text never overlaps the heading)",
"sidebar_min_width":"App sidebar divider minimum width (px)","sidebar_max_width":"App sidebar divider maximum width (px)",
"settings_sidebar_min_width":"Settings sidebar minimum width (px)","settings_sidebar_max_width":"Settings sidebar maximum width (px)","settings_content_min_width":"Settings content column minimum width (px; the sidebar shrinks, then collapses to the icon rail, to preserve it at narrow window widths)","settings_sidebar_rail_width":"Settings collapsed icon-rail sidebar width (px; below the minimum sidebar the labels/search hide and page icons stay clickable)",
"focus_ring_inset":"Keyboard focus ring inset from control rect (px)","divider_grab_half_width":"Sidebar divider grab half-width (px)",
"cursor_default":"Default cursor name (cursor theme)","cursor_text":"Text-field cursor name",
"cursor_divider_v":"Vertical divider cursor name","cursor_divider_h":"Horizontal divider cursor name",
"cursor_drag":"Drag cursor name","cursor_busy":"Busy cursor name",
"grouped_card_inset":"Settings grouped-card horizontal inset (px)","grouped_card_top":"Settings grouped-card top offset (px)",
"grouped_separator_alpha":"Grouped-card separator alpha 0-1","dock_label_delay_ms":"Dock hover label delay (ms)",
"caret_blink_ms":"Text caret blink half-period (ms; 0 = steady)","spring_tab_delay_ms":"Files spring-loaded tab delay (ms; 0 = instant)",
"button_height":"Standard button height (px)","settings_control_height":"Settings grouped-row control height (px; grows with font_size)","button_min_width":"Preferred minimum button width in a bounded measured button row (px; the row bound wins)","calendar_header_title_min_width":"Minimum Calendar period-title width reserved beside the segmented control (px)","calendar_today_button_min_width":"Minimum Calendar Today button width (px; grows to the measured label)","calendar_year_min_font_size":"Floor for Calendar Year mini-month type when it scales to fit narrow cells (pt)","calendar_new_button_min_width":"Minimum Calendar New Calendar button width (px; grows to the measured label)","calendar_footer_button_min_width":"Minimum Calendar Import/Export button width (px; grows to the measured label, stacks when the pair overflows the sidebar)","calendar_month_day_min_size":"Minimum Calendar Month day-number box / today circle size (px; grows to the widest measured two-digit day)","calendar_week_day_min_size":"Minimum Calendar Week day-number box / today circle size (px; grows to the widest measured two-digit day)","calendar_day_time_min_width":"Minimum Calendar Day timed-card time-column width (px; grows to the widest measured time range)","calendar_day_title_min_width":"Minimum Calendar Day timed-card title-column width preserved inside the card (px; the card bound wins)","calendar_search_empty_max_width":"Maximum Calendar search empty-state text-box width (px; capped to the pane and centred on it)","field_height":"Standard text-field height (px)",
"focus_ring_width":"Keyboard focus ring width (px)","disabled_alpha":"Disabled control opacity 0-1",
"hover_tint_alpha":"Hover tint alpha 0-1","pressed_tint_alpha":"Pressed tint alpha 0-1",
"performance_mode":"auto | full | reduced effects profile","remote_frame_fps":"Frame cap in reduced profile (fps)",
"frame_fps":"Frame cap in full profile (fps)","compositor_settle_ms":"Compositor settle repaint window after motion (ms)",
"remote_motion_scale":"Motion duration multiplier in reduced profile","repaint_block_px":"Changed-block repaint block size (px)",
"line_height_factor":"Line height = font size x this factor","row_padding_x":"Row content left/right inset (px)",
"row_padding_y":"Row content top/bottom inset (px)","selection_padding_x":"Text inset from selection bubble left/right edge (px)",
"selection_padding_y":"Text clearance from selection bubble top/bottom edge (px)",
"paragraph_spacing":"Extra gap between paragraphs/info lines (px)","list_row_height":"Single-line list/sidebar row height (px)",
"desktop_drop_border_px":"Desktop drop-target border thickness (px)","desktop_drop_fill_alpha":"Desktop drop-target wash alpha 0-1",
"weather_radar_zoom":"Weather radar initial zoom level","weather_radar_opacity":"Weather radar overlay opacity 0-1",
"podcasts_result_row_height":"Podcasts Discover result row height (px)","podcasts_artwork_size":"Podcasts artwork tile size (px)",
"podcasts_search_field_width":"Podcasts search field width (px)","podcasts_search_limit":"Podcasts directory results per query",
"dense_row_height":"Dense single-line row pitch (compact lists)",
"sidebar_row_height":"Sidebar row pitch (all apps + Settings)",
"comfortable_row_height":"Comfortable row pitch (icon rows, albums)",
"two_line_row_height":"Two-line row pitch (title + subtitle rows)",
"large_row_height":"Large row pitch (icon + two lines, Moonlight/Store)",
"card_row_height":"Card row pitch (three-line list cards, Notes)",
"form_row_height":"Settings/form row pitch (label + control)",
"card_padding":"Grouped card inner padding (px)",
"section_gap":"Gap between sections/groups (px)",
"content_edge_padding":"Markhor Store content edge padding (px; sidebar to content pane and pane to window edge)",
"toolbar_padding":"Files toolbar edge padding (px; sidebar/window edge to controls)",
"toolbar_gap":"Gap between Files toolbar controls (px)",
"label_control_gap":"Gap between a label and its control (px)",
"settings_page_top":"Settings page first-row content y, same on every page (px)","settings_heading_gap":"Settings heading top above the first row (px; heading y = settings_page_top - this)","status_band_height":"Settings status band height at the window bottom (px; grows with font_size)","cc_gap":"Control Hub tile gap (px)","auth_sheet_width":"Authentication sheet width (px; grows with font_size)","auth_icon_size":"Authentication sheet action/lock icon diameter (px)",
}


def tokens():
    src = (ROOT / "crates/markhor-theme/src/lib.rs").read_text()
    struct = src.split("pub struct Metrics {", 1)[1].split("\n}\n", 1)[0]
    fields = []
    for line in struct.splitlines():
        m = re.match(r"\s+pub (\w+): ([\w<>]+),", line)
        if m:
            fields.append((m.group(1), m.group(2)))
    defaults = {}
    dflt = src.split("impl Default for Metrics", 1)[1].split("\n    }\n}", 1)[0]
    for m in re.finditer(r"^\s+(\w+): (.+?),\s*$", dflt, re.M):
        defaults[m.group(1)] = m.group(2).replace(".into()", "")
    return fields, defaults


def table():
    fields, defaults = tokens()
    lines = [
        f"<!-- {len(fields)} metrics tokens, generated by scripts/gen-customisation-guide.py -->",
        "",
        "| Token | Type | Default | What it moves |",
        "|---|---|---|---|",
    ]
    for name, ty in fields:
        desc = DESC.get(name)
        if desc is None:
            raise SystemExit(f"GUIDE_FAIL: no description for metrics token {name} "
                             "(add one to scripts/gen-customisation-guide.py)")
        lines.append(f"| `{name}` | {ty} | `{defaults[name]}` | {desc} |")
    return "\n".join(lines), fields


def main():
    tbl, fields = table()
    guide = GUIDE.read_text()
    if BEGIN not in guide or END not in guide:
        raise SystemExit("GUIDE_FAIL: generated-table markers missing in docs/CUSTOMISATION.md")
    head, rest = guide.split(BEGIN, 1)
    _, tail = rest.split(END, 1)
    new = head + BEGIN + "\n" + tbl + "\n" + END + tail
    if "--check" in sys.argv:
        missing = [n for n, _ in fields if f"`{n}`" not in guide]
        if missing:
            raise SystemExit(f"GUIDE_FAIL: tokens missing from guide: {missing}")
        if new != guide:
            raise SystemExit("GUIDE_FAIL: metrics table stale — run scripts/gen-customisation-guide.py")
        print(f"CUSTOMISATION_GUIDE_OK tokens={len(fields)}")
    else:
        GUIDE.write_text(new)
        print(f"guide table written: {len(fields)} tokens")


if __name__ == "__main__":
    main()
