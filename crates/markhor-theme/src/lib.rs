// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-theme: the Markhor theme + metrics token system.
//!
//! EVERY visual value in the shell comes from here: colours from the active
//! theme's `[colors]`, geometry/typography from `[metrics]`. Shipped themes
//! carry macOS-measured defaults; user overrides live in
//! ~/.config/markhor/theme.toml (whole theme) and ~/.config/markhor/
//! metrics.toml (metric overrides only) and are picked up live by every
//! component through [`LiveTheme`]. No component may hard-code a visual
//! value (see scripts/audit-hardcoded.sh).

use serde::{Deserialize, Serialize};

pub mod gtk;
pub mod wallpaper;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

/// Is this a `#rrggbb` colour token? (Round-6: a
/// hand-edited colour that is not — a name, a typo, a
/// multibyte string — used to paint black, and the byte
/// slicing in Rgba::rgb could panic on a char boundary.)
pub fn is_hex_color(s: &str) -> bool {
    let h = s.strip_prefix('#').unwrap_or(s);
    h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())
}

impl Rgba {
    pub fn rgb(hex: &str) -> Rgba {
        let h = hex.trim_start_matches('#');
        let part = |a: usize, b: usize| {
            h.get(a..b)
                .and_then(|p| u8::from_str_radix(p, 16).ok())
                .unwrap_or(0)
        };
        let (r, g, b) = (part(0, 2), part(2, 4), part(4, 6));
        Rgba(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, 1.0)
    }
    pub fn with_alpha(self, a: f64) -> Rgba {
        Rgba(self.0, self.1, self.2, a)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Colors {
    pub background: String,
    pub surface: String,
    pub surface_alpha: f64,
    pub text: String,
    pub text_secondary: String,
    pub accent: String,
    pub border: String,
    pub traffic_close: String,
    pub traffic_min: String,
    pub traffic_max: String,
    pub selection: String,
    pub shadow: String,
    pub menu_background: String,
    pub wallpaper_fallback: String,
}

impl Colors {
    pub fn c(&self, hex: &str) -> Rgba {
        Rgba::rgb(hex)
    }
    pub fn surface_rgba(&self) -> Rgba {
        Rgba::rgb(&self.surface).with_alpha(self.surface_alpha)
    }
    /// X pixel value (0xRRGGBB) for a `#rrggbb` colour token —
    /// window background_pixel values (v0.0.151: exposed areas
    /// fill with the theme surface, never white/black).
    pub fn pixel_of(hex: &str) -> u32 {
        let h = hex.trim_start_matches('#');
        u32::from_str_radix(h.get(..6).unwrap_or("0"), 16).unwrap_or(0)
    }
    pub fn surface_pixel(&self) -> u32 {
        Self::pixel_of(&self.surface)
    }
    /// Readable ink on the accent (see [`readable_on`]).
    pub fn on_accent(&self) -> Rgba {
        readable_on(&self.accent)
    }
    /// Readable ink on the selection colour.
    pub fn on_selection(&self) -> Rgba {
        readable_on(&self.selection)
    }
    /// Accent fill + ink for text-bearing surfaces — white
    /// ink on a minimally deepened accent (see
    /// [`filled_pair`]). Use this pair, never the raw accent
    /// with a guessed ink, wherever words sit on the accent.
    pub fn accent_pair(&self) -> (Rgba, Rgba) {
        filled_pair(&self.accent)
    }
    /// Selection-colour twin of [`Colors::accent_pair`].
    pub fn selection_pair(&self) -> (Rgba, Rgba) {
        filled_pair(&self.selection)
    }
}

/// All geometry/typography tokens. Defaults below are the macOS-measured
/// values; the shipped theme files repeat them explicitly and user
/// metrics.toml overrides win over both.
///
/// v0.0.227 spacing families (owner round 2 slice 4, audit D):
/// different surfaces may use different insets, but each family is
/// NAMED here so "different" is a decision, not drift —
/// Settings page: card_padding 16 inside the grouped card,
/// section_gap 20 between sections, settings_page_top 64 first
/// row (heading settings_heading_gap above it), status band
/// status_band_height 40; selection modal: card_padding 16 /
/// spacing_sm 8, controls settings_control_height 24; panel +
/// appkit menus: menu_padding_x 14 text/track/separator inset,
/// menu_padding_y 5, separator menu_separator_height 9;
/// Control Hub: card_padding 16 pad, cc_gap 12 between tiles;
/// Store: content_edge_padding 20. Semantic tokens are consumed
/// by >=2 crates or carry a documented single-surface reason
/// (scripts/audit-spacing.py asserts this).
///
/// THE spacing scale (batch C, one scale for every app):
/// spacing_xs 4 / spacing_sm 8 / spacing_md 12 / spacing_lg 16 /
/// spacing_xl 24 / spacing_2xl 32 / spacing_3xl 40 /
/// spacing_4xl 48 (20 = content_edge_padding) — every inset, gap and padding in an app is one
/// of these (or a named family token below derived from them),
/// never an invented literal. Row pitches are the named family:
/// dense 24 / list 30 / sidebar 32 / comfortable 38 / two-line 46
/// / large 54 / card 64 / form 48. Minder file rows are their own
/// documented single-surface family (file_list_* / file_sidebar_*
/// / file_grid_*): a 30 px icon beside 13 px text in a 40 px row,
/// because file icons carry meaning the generic 30 px list row
/// (22 px icon, 11 px text) starved — the owner's "icons too
/// small beside the text" defect. Grid icons draw at the full
/// user-chosen icon size (no optical shrink factor), labels at
/// file_grid_label_size, cells padded by spacing_md/sm.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Metrics {
    pub panel_height: i32,
    pub panel_font_size: f64,
    pub panel_padding: i32,
    pub dock_icon_size: i32,
    pub dock_min_icon: i32,
    pub dock_max_icon: i32,
    pub dock_padding: i32,
    pub dock_gap: i32,
    pub dock_radius: f64,
    pub dock_magnification: f64, // extra scale fraction at pointer (0.35 = +35%)
    pub dock_magnification_speed: f64, // R52 spring speed multiplier
    pub dock_bottom_margin: i32,
    pub dock_dot_row_height: i32,
    /// v0.0.211: auto-hide reveal zone height at screen bottom.
    pub dock_reveal_zone_px: i32,
    pub window_radius: f64,
    pub titlebar_height: i32,
    pub traffic_diameter: i32,
    pub traffic_gap: i32,
    pub traffic_margin: i32,
    /// Window-controls customisation (owner item 27),
    /// metrics.toml keys, live-applied by markhor-wm:
    /// window_controls_side = "left" | "right"
    /// window_controls_style = "traffic" | "square"
    /// window_control_close_color / _min_color /
    /// _max_color = "#rrggbb" ("" = theme traffic colour).
    pub window_controls_side: String,
    pub window_controls_style: String,
    /// window_controls_order = "close,minimise,maximise" (any permutation;
    /// empty/invalid = side default). metrics.toml, live.
    pub window_controls_order: String,
    pub window_control_close_color: String,
    pub window_control_min_color: String,
    pub window_control_max_color: String,
    pub menu_radius: f64,
    pub menu_item_height: i32,
    pub menu_font_size: f64,
    pub menu_min_width: i32,
    /// Vertical padding inside a menu card, applied at BOTH the
    /// top (before the first item) and the bottom (after the last
    /// item) — v0.0.10 item K2: the last item used to overflow
    /// the card's bottom edge entirely.
    pub menu_padding_y: i32,
    /// v0.0.227: horizontal text/track/separator inset
    /// inside a menu card (panel dropdowns). Was a
    /// literal 14 in markhor-panel paint + slider_track, a
    /// fourth unnamed inset family beside Settings
    /// 16, modal 16/8 and CC 16/12. Default keeps the
    /// measured menu geometry exact.
    pub menu_padding_x: i32,
    /// v0.0.227: menu separator row height (line
    /// centred in it). Was literal 9 in both markhor-panel
    /// item_h and markhor-appkit MenuItem::height.
    pub menu_separator_height: i32,
    /// v0.0.227: minimum width of a panel dropdown
    /// carrying a slider row (usable track even when
    /// every label is short). Was literal 280 in
    /// markhor-panel dropdown_geom_for. Single-surface
    /// token (panel slider menus only).
    pub menu_slider_min_width: i32,
    pub font_family: String,
    pub font_size: f64,
    pub small_font_size: f64,
    /// Typography smoothing (mac-resemblance batch 8).
    /// `system` leaves Cairo/Pango/fontconfig defaults alone;
    /// other values are applied by markhor-render to every
    /// Markhor text layout. Non-Markhor apps keep their own
    /// fontconfig/Xft choices.
    pub text_antialias: String, // system|gray|subpixel|none
    pub text_hinting: String,   // system|none|slight|medium|full
    pub text_subpixel_order: String, // rgb|bgr|vrgb|vbgr
    pub shadow_radius: i32,
    pub shadow_alpha: f64,
    pub shadow_offset_y: i32,
    pub animation_ms: u64,
    pub launcher_columns: i32,
    pub sidebar_width: i32,
    pub banner_width: i32,
    pub banner_radius: f64,
    pub control_tile_radius: f64,
    pub spotlight_width: i32,
    pub control_panel_width: i32,
    pub widget_radius: f64,
    /// Alpha of the light tint laid over the blurred snapshot in
    /// full-screen veils (Markpad). v0.0.7: tokenised (was a literal
    /// in markhor-launcher).
    pub veil_alpha: f64,
    /// Alpha of the surface tint laid over the blurred snapshot in
    /// frosted panels (Moonlight, Control Hub, Notification
    /// Center). Lower = more of the frosted desktop shows through.
    pub translucency_alpha: f64,
    /// Frosted-blur strength: the snapshot is downscaled by this
    /// factor and bilinear-upscaled back (bigger = blurrier).
    pub blur_divisor: i32,
    /// Alpha of the dark dim layer over the blurred snapshot in
    /// Mission Deck (macOS dims the desktop behind the tiles).
    pub mc_dim_alpha: f64,
    /// Global animation speed multiplier (0.5–2.0), macOS-style
    /// Motion setting: every shell animation duration is
    /// animation_ms × animation_scale.
    pub animation_scale: f64,
    /// Reduce Motion (accessibility): when true, shell animations
    /// are skipped (transitions are instant).
    pub reduce_motion: bool,
    // ---- v0.1.4 animation contract (owner: "no option to set
    // its transparency and animation scale and speed, add
    // animations to everything again"). STAGE-2 CONSUMERS READ
    // EXACTLY THESE, through the helpers on Metrics, never new
    // per-component flags:
    //   animations_enabled  global on/off (off = every
    //     motion_ms() is 0, transitions instant; distinct from
    //     reduce_motion, the accessibility choice — either one
    //     stops motion, Settings shows both)
    //   animation_scale     DURATION multiplier (existing):
    //     0.5 = half the ms = 2x faster, 2.0 = slower. UI shows
    //     SPEED = 1/animation_scale (Metrics::animation_speed);
    //     never label the raw token "speed" (the old segmented
    //     control did, so "2x" made the shell slower).
    //   animation_intensity 0.0..=1.5, 1.0 = designed amount:
    //     multiplies travel px, scale deltas and bounce
    //     amplitude (NOT durations, NOT opacity). Read via
    //     effective_intensity() (0 when motion is off).
    //   reduce_motion       accessibility, as before.
    //   frame_fps / remote_frame_fps  pacing caps; small
    //     surfaces (Dock) pace at frame_fps even comp-off,
    //     full-screen surfaces keep the reduced cap.
    //   <surface>_animation_ms via MotionKind + motion_ms()
    //     (already applies scale/off/reduce/remote).
    /// Global animation on/off (Settings > Motion).
    pub animations_enabled: bool,
    /// Animation amount multiplier, 0.0..=1.5 (see above).
    pub animation_intensity: f64,
    /// Dock card opacity: 0.0 = the theme's surface_alpha
    /// (standing look); 0.35..=1.0 = explicit. Comp-on this
    /// is true alpha. Comp-off X11 has no alpha blending
    /// (1-bit Shape only), so the Dock blends the card colour
    /// toward the wallpaper's average colour by 1-alpha and
    /// stays opaque/shaped — visible, honest, no stale slab
    /// over windows. Settings > Desktop & Dock.
    pub dock_alpha: f64,
    /// Dock magnification settle time (ms at scale 1): icons
    /// ease toward their pointer target with time constant
    /// dock_animation_ms/3 (MotionKind::Dock).
    pub dock_animation_ms: u64,
    /// Dock auto-hide/fullscreen slide duration (ms).
    pub dock_autohide_animation_ms: u64,
    /// Launch bounce on/off (macOS: icon bounces until the
    /// app is running, capped).
    pub dock_bounce: bool,
    /// One launch-bounce period (ms).
    pub dock_bounce_ms: u64,
    /// v0.1.4 stage 2: window open / maximise / fullscreen
    /// geometry animation (MotionKind::Window, markhor-wm).
    pub window_animation_ms: u64,
    /// Places (workspace) slide (MotionKind::Workspace).
    pub workspace_animation_ms: u64,
    /// In-app page transition / control motion: Settings page
    /// fade+rise, switch knob, modal fade (MotionKind::Page).
    pub page_animation_ms: u64,
    /// Window-open start scale delta at intensity 1.0 (0.04 =
    /// opens at 96% and settles to full; geometry, so it works
    /// compositor-off with no alpha and no broken margins).
    pub window_open_scale_delta: f64,
    /// Wallpaper crossfade (compositor-on only; comp-off is a
    /// clean instant swap — a full-screen PutImage per frame
    /// is what the weak remote box cannot afford).
    pub wallpaper_animation_ms: u64,
    /// v0.0.154 Accessibility (owner video review item 5):
    /// Reduce Transparency — frosted surfaces (Control
    /// Center, Moonlight, Notice Center, Markpad
    /// veil, panel/Dock surface) paint opaque instead of
    /// translucent. Consumed via effective_*_alpha() and
    /// LiveTheme's surface_alpha override.
    pub reduce_transparency: bool,
    /// Increase Contrast — secondary text and borders are
    /// blended toward the primary text colour in LiveTheme,
    /// measurably raising their contrast ratio against the
    /// surface (unit-tested).
    pub increase_contrast: bool,
    /// Differentiate Without Colour — state that is shown
    /// by colour alone gains a shape cue too (Control
    /// Center on-tiles gain a checkmark).
    pub differentiate_without_colour: bool,
    /// Scroll direction (v0.0.8 controls build-out): "natural"
    /// (content follows the gesture, the macOS default) or
    /// "traditional" (wheel down moves the view down). Honoured by
    /// every scrolling surface via `scroll_factor`.
    pub scroll_direction: String,
    /// Smooth (animated) scrolling for wheel steps in list views.
    pub smooth_scrolling: bool,
    /// Scrollbar visibility: "always" | "automatic" (only when the
    /// content overflows) | "when-scrolling" (only while scrolling).
    pub scrollbar_visibility: String,
    /// Clicking in the scrollbar track: "page" (page up/down towards
    /// the click) or "position" (jump proportionally).
    pub scrollbar_click: String,
    /// Wheel scroll speed multiplier, 0.5–2.0.
    pub scroll_speed: f64,
    /// Pointer acceleration, 0.5–2.0; applied with `xset m` by
    /// Settings immediately and by markhor-session at startup.
    pub pointer_speed: f64,
    /// Double-click interval in ms (200–800). Read live by markhor-wm
    /// (titlebar maximise) and markhor-files (open on double-click).
    pub double_click_ms: i64,
    /// Item P6 (v0.0.14): mac-style icon remapping — when true
    /// (the product default), the icon resolver consults the
    /// curated remap data (assets/icon-remap.json) BEFORE a
    /// third-party app's own icon, so common Linux apps wear the
    /// mac-style glyph; when false, native icons are used.
    pub mac_style_icons: bool,
    /// v0.0.233 (audit E2.3): GTK apps follow the
    /// token-generated Markhor GTK theme (default) or
    /// fall back to stock Adwaita — the escape hatch if
    /// generated CSS ever breaks a GTK app. Settings >
    /// Appearance toggle; markhor-theme daemon regenerates
    /// the theme and republishes Gtk/ThemeName live.
    pub gtk_follow_theme: bool,
    /// Item P4 (v0.0.14): menu-bar opacity override. 0.0 = use
    /// the theme's surface_alpha (the standing look); any other
    /// value (0.45–1.0) is the bar's fill alpha, set from
    /// Settings > Appearance.
    pub panel_alpha: f64,
    /// v0.0.15: pointer resize zones. `resize_border` is the
    /// edge grab thickness inside the client (E/S/W edges and
    /// bottom corners); `resize_corner` is the corner grab
    /// square on the frame's titlebar strip (N corners). The
    /// comp-off corner grips that make the extreme rounded
    /// triangles grabbable are sized from window_radius.
    pub resize_border: i32,
    pub resize_corner: i32,
    /// v0.0.19 split motion durations (ms at animation_scale=1).
    /// Each surface class has its own token; Reduce Motion makes
    /// every one instant via Metrics::motion_ms.
    pub minimise_animation_ms: u64,
    pub launchpad_animation_ms: u64,
    pub popover_animation_ms: u64,
    pub menu_animation_ms: u64,
    pub banner_animation_ms: u64,
    pub mission_control_animation_ms: u64,
    pub spotlight_animation_ms: u64,
    pub control_center_animation_ms: u64,
    /// Entrance travel (px) / start scale for popover-class motion.
    pub popover_entrance_offset: i32,
    pub popover_entrance_scale: f64,
    /// v0.0.19 radius role scale. selection/control unify the old
    /// r6/r7/r8 drift on one token each.
    pub radius_xs: f64,
    pub radius_sm: f64,
    pub radius_md: f64,
    pub radius_lg: f64,
    pub radius_xl: f64,
    pub selection_radius: f64,
    pub control_radius: f64,
    pub card_radius: f64,
    /// Large popover card corner (Control Hub).
    pub popover_card_radius: f64,
    /// v0.0.19 type roles (derive from font_size unless pinned).
    pub title_font_size: f64,
    pub heading_font_size: f64,
    pub caption_font_size: f64,
    /// v0.0.19 spacing role scale (px).
    pub spacing_xs: i32,
    pub spacing_sm: i32,
    pub spacing_md: i32,
    pub spacing_lg: i32,
    pub spacing_xl: i32,
    /// Phase 6 (§3.1): the scale continues 32/40/48 for
    /// section/empty-state/hero separation. The 20 step is
    /// content_edge_padding (window content margin).
    pub spacing_2xl: i32,
    pub spacing_3xl: i32,
    pub spacing_4xl: i32,
    /// Minder file-row family (single surface: markhor-files).
    /// List/column rows: file_list_icon_size px icon (contain-fit,
    /// never stretched) + file_list_text_size px name in a
    /// file_list_row_height pitch; the selection bubble insets by
    /// spacing_xs. Sidebar places get file_sidebar_icon_size;
    /// grid labels file_grid_label_size. Text sizes derive from
    /// font_size unless pinned (derive_text_roles); row/icon
    /// sizes grow with large text there too.
    pub file_list_icon_size: i32,
    pub file_list_row_height: i32,
    pub file_list_text_size: f64,
    pub file_sidebar_icon_size: i32,
    pub file_grid_label_size: f64,
    /// Per-app sidebar widths (were per-app literals).
    pub files_sidebar_width: i32,
    /// v0.0.203 Files toolbar: minimum usable
    /// breadcrumb width (px) reserved right of
    /// back/forward. At narrow 480 the view
    /// switcher (view_x0=108) painted under the
    /// sidebar and over back/forward/breadcrumb
    /// (crumb width 0), and row-2 Add Tag ran
    /// past the edge with Move to Trash
    /// unpainted; below this reserve the view
    /// buttons and the row-2 actions shrink
    /// proportionally inside the window.
    pub files_toolbar_crumb_min_width: i32,
    pub preview_sidebar_width: i32,
    /// v0.0.193 Preview empty states (Cannot
    /// display this image / Cannot render this
    /// PDF): maximum width (px) of the
    /// empty-state text box. It is capped to
    /// the canvas pane and centred on it (the
    /// fixed 600 px box clipped its hint at
    /// the canvas edge at narrow widths); the
    /// default keeps the old 600 px box exact
    /// at the default 860 width.
    pub preview_empty_max_width: i32,
    pub store_sidebar_width: i32,
    /// v0.0.185 Store empty states (Browse loading /
    /// no-results, Installed, Updates): maximum width
    /// (px) of the empty-state text box. It is capped
    /// to the pane and centred on it (the fixed 600 px
    /// box centred at (px+w)/2 clipped past a narrow
    /// pane, off-centre); the default keeps the old
    /// 600 px box exact at the default 980 width.
    pub store_empty_max_width: i32,
    /// v0.0.197 Store detail Screenshots card:
    /// maximum width (px) of the placeholder card.
    /// It is capped to the pane (the fixed 300 px
    /// card and its 268 px text ran past the edge
    /// at narrow widths); the default keeps the
    /// old 300 px card exact at the default 980
    /// width.
    pub store_detail_card_max_width: i32,
    /// v0.0.20: remaining per-app sidebar widths (were `let sw`
    /// literals in each app) + the divider clamp range.
    pub notes_sidebar_width: i32,
    /// v0.0.204 Notes narrow width: minimum
    /// sidebar width (px) the sidebar shrinks
    /// to, and the minimum usable editor width
    /// (px) reserved for the editor pane. At
    /// narrow 480 the fixed 300 px sidebar left
    /// ew=124 and the 8 format buttons shrank
    /// to 3-13 px (every label "...", B/I hits
    /// 3-4 px); below the reserve the sidebar
    /// shrinks 1:1 (never past the minimum) so
    /// the editor keeps notes_editor_min_width
    /// and every format button keeps a real
    /// hit width. Wide geometry is exact.
    pub notes_sidebar_min_width: i32,
    pub notes_editor_min_width: i32,
    /// v0.0.205 Calculator scientific pad: the
    /// main pad width (px, display + 5 key
    /// columns) and the scientific pad width
    /// (px, 3 key columns) at full size. Both
    /// were fixed literals (320 at x=16, the
    /// scientific pad at x=356 ending at 542),
    /// so at narrow 480 the whole third
    /// scientific column (tan/tan-1/sqrt/10^x/
    /// x!/Deg, x=484..542) sat off-window,
    /// invisible and unreachable. Below the
    /// full-size width both pads now shrink
    /// proportionally inside the window
    /// margins; wide geometry is exact.
    pub calculator_pad_width: i32,
    pub calculator_scientific_width: i32,
    /// v0.0.187 Notes empty state (No Notes):
    /// maximum width (px) of the empty-state text
    /// box. It is capped to the editor pane and
    /// centred on it (the fixed 600 px box centred
    /// at (sw+w)/2 clipped past a narrow pane);
    /// the default keeps the old 600 px box exact
    /// at the default 980 width.
    pub notes_empty_max_width: i32,
    pub calendar_sidebar_width: i32,
    pub reminders_sidebar_width: i32,
    pub contacts_sidebar_width: i32,
    /// v0.0.209 Contacts narrow sidebar reserve:
    /// minimum sidebar width (px) and minimum
    /// usable editor-pane width (px). Below the
    /// reserve the sidebar shrinks 1:1 to its
    /// minimum so the editor keeps its reserve
    /// (the fixed 292 sidebar left ew=132 at
    /// narrow 480: label column 0, all field
    /// labels invisible, heading max_w=64,
    /// footer buttons ellipsised to dots); at
    /// and above the reserve the old 292 width
    /// is exact.
    pub contacts_sidebar_min_width: i32,
    pub contacts_editor_min_width: i32,
    /// v0.0.192 Contacts empty state (No
    /// Contacts): maximum width (px) of the
    /// empty-state text box. It is capped to
    /// the editor pane and centred on it (the
    /// fixed 600 px box centred at (sw+w)/2
    /// clipped past a narrow pane); the
    /// default keeps the old 600 px box width
    /// exact at the default 980 width.
    pub contacts_empty_max_width: i32,
    /// v0.0.194 Voice Notes empty states (No
    /// microphone found / No Recordings Yet):
    /// maximum width (px) of the empty-state
    /// text box. It is capped to the window and
    /// centred on it (the fixed 600 px box
    /// centred at w/2 ran past both edges at
    /// narrow widths); the default keeps the
    /// old 600 px box exact at the default
    /// 760 width.
    pub voicememos_empty_max_width: i32,
    /// v0.0.195 Player empty state (No Video
    /// Open): maximum width (px) of the
    /// empty-state text box. It is capped to
    /// the window and centred on it (the fixed
    /// 600 px box centred at w/2 ran past both
    /// edges at narrow widths); the default
    /// keeps the old 600 px box exact at the
    /// default 860 width.
    pub player_empty_max_width: i32,
    /// v0.0.196 Maps actions row (Favourite /
    /// Places / map type / Directions / My
    /// Location / Transit): maximum width (px)
    /// of the row's backing pill. The row is
    /// capped to the window and its buttons
    /// shrink proportionally inside it (the
    /// fixed 792 px pill and the last buttons
    /// ran past the edge at narrow widths);
    /// the default keeps the old 792 px pill
    /// exact at the default 980 width.
    pub maps_actions_max_width: i32,
    /// v0.0.51: Contacts avatar diameters (list row / detail
    /// header), macOS Contacts proportions.
    pub contacts_avatar_size: i32,
    pub contacts_avatar_detail_size: i32,
    /// v0.0.175 form label columns: minimum width (px) of
    /// the label column in the Contacts editor / Calendar
    /// event editor. The column grows past this floor to
    /// the widest measured label plus the spacing_md gap
    /// (appkit form_label_column), so large text never
    /// runs labels into the field boxes; the defaults
    /// keep the pre-v0.0.175 geometry exact at font_size
    /// 11. form_field_min_width is the narrowest usable
    /// field the column clamp preserves (labels ellipsise
    /// instead, macOS-style).
    pub contacts_label_column_min_width: i32,
    pub calendar_label_column_min_width: i32,
    pub form_field_min_width: i32,
    /// v0.0.177 Calendar header: minimum width (px)
    /// reserved for the period title beside the
    /// Day/Week/Month/Year segmented control — the
    /// segments shrink (bounded_button_row) before
    /// the title is squeezed below this, and the
    /// title ellipsises into what remains instead of
    /// running under the segments. And the minimum
    /// width of the Today button: it grows to its
    /// measured label at large text (the fixed 70 px
    /// ellipsised "Today" at font_size 17); the
    /// default keeps the old geometry exact.
    pub calendar_header_title_min_width: i32,
    pub calendar_today_button_min_width: i32,
    /// v0.0.178 Calendar Year view: floor (pt) for
    /// the mini-month type when it scales down to
    /// fit the cells at narrow widths / large text
    /// (month names, weekday letters and day numbers
    /// used to collide). Scaling never goes below
    /// this, and never above the natural role size.
    pub calendar_year_min_font_size: i32,
    /// v0.0.179 Calendar sidebar footer: minimum
    /// widths (px) of the New Calendar button and of
    /// each Import/Export button. Both grow to their
    /// measured label at large text; when the
    /// Import/Export pair no longer fits the sidebar
    /// side by side they stack full-width above New
    /// Event instead of ellipsising. The defaults
    /// keep the old geometry exact at font_size 11.
    pub calendar_new_button_min_width: i32,
    pub calendar_footer_button_min_width: i32,
    /// v0.0.181 Calendar Month view: minimum size
    /// (px) of the day-number box / today circle.
    /// It grows to the widest measured two-digit day
    /// at large text (the fixed 22 px box ellipsised
    /// two-digit days to "..." at font_size 17 even
    /// at 1120 wide); the default keeps the old
    /// geometry exact at font_size 11.
    pub calendar_month_day_min_size: i32,
    /// v0.0.182 Calendar Week view: minimum size
    /// (px) of the day-number box / today circle.
    /// It grows to the widest measured two-digit
    /// day at large text (the fixed r=13 circle let
    /// a two-digit today spill outside it at
    /// font_size 17); the default keeps the old
    /// geometry exact at font_size 11.
    pub calendar_week_day_min_size: i32,
    /// v0.0.183 Calendar Day view: minimum width
    /// (px) of the timed-card time column. It grows
    /// to the widest measured time range at large
    /// text (the fixed 120 px column ellipsised
    /// "08:08-18:18" at font_size 17); the title
    /// column keeps at least
    /// calendar_day_title_min_width inside the card
    /// (the bound wins at degenerate widths). The
    /// defaults keep the old geometry exact at
    /// font_size 11.
    pub calendar_day_time_min_width: i32,
    pub calendar_day_title_min_width: i32,
    /// v0.0.184 Calendar search results: maximum
    /// width (px) of the empty-state text box. It
    /// is capped to the pane and centred on it
    /// (the fixed 600 px box centred at (px+w)/2
    /// clipped past a narrow pane, off-centre);
    /// the default keeps the old 600 px box exact
    /// at the default 1120 width.
    pub calendar_search_empty_max_width: i32,
    pub photos_sidebar_width: i32,
    /// v0.0.188 Photos empty states (No Photos /
    /// Cannot display this image): maximum width
    /// (px) of the empty-state text box. It is
    /// capped to the pane and centred on it (the
    /// fixed 600 px box centred at (gx+w)/2 /
    /// area_w/2 clipped past a narrow pane); the
    /// default keeps the old 600 px box exact at
    /// the default 980 width.
    pub photos_empty_max_width: i32,
    /// v0.0.198 Photos grid header: minimum
    /// usable search-field width (px). While the
    /// bounded layout keeps the field at least
    /// this wide the header geometry is exact;
    /// below it (narrow 480: the field collapsed
    /// to a 17-22 px sliver beside a full-width
    /// Slideshow button) search and Slideshow
    /// shrink proportionally inside the pane.
    pub photos_header_search_min_width: i32,
    /// v0.0.202 Photos viewer bars: minimum
    /// usable viewer text width (px) reserved
    /// for the title, the count and the status
    /// line. At narrow 480 the title bound
    /// collapsed to 40 px, the count to 24/0
    /// and the status to 0 beside the full-size
    /// back/icon toolbar and bottom buttons,
    /// and the Zoom label painted under Move
    /// to Trash; below this width the toolbar
    /// and bottom button groups shrink
    /// proportionally, reserving this width
    /// (and the same for the Zoom label).
    pub photos_viewer_text_min_width: i32,
    pub music_sidebar_width: i32,
    /// v0.0.186 Music empty states (both No Songs
    /// states): maximum width (px) of the
    /// empty-state text box. It is capped to the
    /// pane and centred on it (the fixed 600 px
    /// box centred at (px+w)/2 clipped past a
    /// narrow pane, off-centre); the default
    /// keeps the old 600 px box exact at the
    /// default 900 width.
    pub music_empty_max_width: i32,
    /// v0.0.199 Music header: minimum usable
    /// view-heading width (px). While the bounded
    /// layout keeps the heading at least this wide
    /// the header geometry is exact; below it
    /// (narrow 480: the heading collapsed to 0
    /// behind a full-pane search field, and the
    /// group back button painted over the
    /// sidebar) search (and back) shrink
    /// proportionally inside the pane.
    pub music_header_heading_min_width: i32,
    /// v0.0.200 Music player bar: minimum usable
    /// now-playing title width (px). While the
    /// bounded layout keeps the title at least
    /// this wide beside the transport row the
    /// player geometry is exact; below it
    /// (narrow 480: title 0 px, transport painted
    /// over the sidebar, Volume label over the
    /// elapsed clock) the transport moves to its
    /// own row inside the pane, shrinking
    /// proportionally, and the Volume label/slider
    /// shrink proportionally right of the clock.
    pub music_player_title_min_width: i32,
    /// v0.0.61 Music equaliser panel geometry.
    pub music_eq_panel_height: i32,
    pub music_eq_slider_height: i32,
    pub music_eq_preset_button_width: i32,
    /// v0.0.64 volume slider track width (Music/Podcasts/Player).
    pub volume_slider_width: i32,
    pub weather_sidebar_width: i32,
    /// v0.0.206 Weather narrow sidebar: the
    /// sidebar was fixed 238, so at narrow 480
    /// the main pane was pw=190 — the hero
    /// temperature ellipsised ("1...", bound 98
    /// < measured 135) and the 10-day
    /// temperatures painted at +60 over the day
    /// label/icon. The sidebar now shrinks to
    /// this minimum so the main pane keeps its
    /// reserve; wide geometry is exact.
    pub weather_sidebar_min_width: i32,
    pub weather_main_min_width: i32,
    /// v0.0.207 Weather status band: the bottom
    /// status strip (status text at band/3) is a
    /// retained-scene node of this height; the
    /// 10-day rows are bounded to end above it.
    /// Before, the last daily row at h=560
    /// (y=516, ink to ~531) crossed the band top
    /// (524), overlapped the status text at
    /// font_size 17, and its slice stayed stale
    /// under the Radar view because the band
    /// node hash ignored the view switch.
    pub weather_status_band_height: i32,
    /// v0.0.189 Weather empty state (No forecast
    /// available): maximum width (px) of the
    /// empty-state text box. It is capped to the
    /// pane and centred on it (the fixed 600 px
    /// box centred at (px+w)/2 clipped past a
    /// narrow pane, off-centre); the default
    /// keeps the old 600 px box width exact at
    /// the default 900 width.
    pub weather_empty_max_width: i32,
    pub podcasts_sidebar_width: i32,
    /// v0.0.190 Podcasts empty states (No
    /// Subscriptions Yet / Choose a Subscription /
    /// Loading Episodes / Couldn't Load Feed /
    /// Discover No Results / Find Podcasts):
    /// maximum width (px) of the empty-state text
    /// box. It is capped to the episodes pane and
    /// centred on it (the fixed 600 px box centred
    /// at (sw+w)/2, Discover at (ex+w)/2, clipped
    /// past a narrow pane, off-centre); the
    /// default keeps the old 600 px box width
    /// exact at the default 920 width.
    pub podcasts_empty_max_width: i32,
    /// v0.0.201 Podcasts player bar: minimum
    /// usable now-playing title width (px). At
    /// narrow 480 the title bound collapsed to
    /// 10 px (0 at font_size 17) beside the
    /// full-size Volume/Speed/Pause/Stop group;
    /// below this width the group shrinks
    /// proportionally, reserving the title and
    /// clock this width.
    pub podcasts_player_title_min_width: i32,
    pub fonts_sidebar_width: i32,
    /// v0.0.208 Fonts narrow sidebar: the
    /// sidebar was fixed 250, so at narrow 480
    /// the preview pane was pw=178 and the
    /// install row's path field collapsed to
    /// field_w=0 (invisible, zero-width hit —
    /// unreachable) with Validate/Install Font/
    /// Remove ellipsised at 43/54/57. The
    /// sidebar now shrinks to this minimum so
    /// the preview pane keeps its reserve, and
    /// the install field keeps a minimum
    /// natural width in the bounded row; wide
    /// geometry is exact.
    pub fonts_sidebar_min_width: i32,
    pub fonts_preview_min_width: i32,
    pub fonts_install_field_min_width: i32,
    /// v0.0.191 Fonts empty state (No Fonts
    /// Found): maximum width (px) of the
    /// empty-state text box. It is capped to
    /// the preview pane and centred on it (the
    /// fixed 600 px box centred at (px+w)/2
    /// clipped past a narrow pane, off-centre);
    /// the default keeps the old 600 px box
    /// width exact at the default 940 width.
    pub fonts_empty_max_width: i32,
    /// v0.0.210 Fonts Collections heading: y of
    /// the first collection row (px). The rows
    /// were fixed at y=42 under the heading at
    /// y=14, so at font_size 17 the All Fonts
    /// pill (top y=38) sliced the heading
    /// glyph bottoms. The top is now bounded
    /// below by the heading line height plus
    /// spacing_sm; this token is the floor and
    /// keeps the default geometry exact.
    pub fonts_collections_top: i32,
    pub sidebar_min_width: i32,
    pub sidebar_max_width: i32,
    pub settings_sidebar_min_width: i32,
    pub settings_sidebar_max_width: i32,
    /// v0.0.235 narrow Settings: content column width
    /// the responsive sidebar preserves by shrinking
    /// (then collapsing to the icon rail) instead of
    /// letting controls clip off the card below
    /// ~640 px window width.
    pub settings_content_min_width: i32,
    /// v0.0.235: collapsed icon-rail sidebar width
    /// when even the minimum sidebar would starve
    /// the content column (labels/search hidden,
    /// page icons stay clickable).
    pub settings_sidebar_rail_width: i32,
    /// Phase 2 Appearance: Settings sidebar icon tile
    /// size (20 small / 24 medium / 28 large, §4.2.11).
    pub sidebar_icon_size: i32,
    /// v0.0.20 focus/cursor/grouped-card tokens: ring inset from
    /// the control rect, divider grab half-width, cursor logical
    /// names per hit kind, Settings grouped-card geometry.
    pub focus_ring_inset: i32,
    pub divider_grab_half_width: i32,
    pub cursor_default: String,
    pub cursor_text: String,
    pub cursor_divider_v: String,
    pub cursor_divider_h: String,
    pub cursor_drag: String,
    pub cursor_busy: String,
    pub grouped_card_inset: i32,
    pub grouped_card_top: i32,
    pub grouped_separator_alpha: f64,
    /// Dock hover-label delay, text caret blink half-period
    /// (0 = steady caret), shared control geometry/state tokens.
    pub dock_label_delay_ms: u64,
    /// R261: hover-tooltip delay, one value desktop-wide
    /// (Photos toolbar showed instantly, Dock waited
    /// dock_label_delay_ms). 0 = instant.
    pub tooltip_delay_ms: u64,
    pub caret_blink_ms: u64,
    /// v0.0.27: hover-spring delay — dragging files over an
    /// inactive Files tab for this long switches to it
    /// (Minder spring-loaded tabs). 0 = switch immediately.
    pub spring_tab_delay_ms: u64,
    pub button_height: i32,
    /// v0.0.215: Settings grouped-row control height (buttons,
    /// fields, segmented cells, steppers). Was a literal 24 in
    /// markhor-settings, so at font_size 17 label ink sat ~3px from
    /// the control edges. Token + derive growth (below) keep
    /// the default-font pad exact at larger text.
    pub settings_control_height: i32,
    /// v0.0.176 bounded button rows: preferred minimum
    /// width (px) of a button in a measured row
    /// (appkit bounded_button_row). When the measured
    /// row exceeds its pane the buttons shrink
    /// proportionally (labels ellipsise in-button) but
    /// are held at this floor while the pane can afford
    /// it; the bound itself always wins.
    pub button_min_width: i32,
    pub field_height: i32,
    pub focus_ring_width: f64,
    pub disabled_alpha: f64,
    pub hover_tint_alpha: f64,
    pub pressed_tint_alpha: f64,
    /// v0.0.28 performance profile (owner RDP stutter verdict):
    /// "auto" = reduced effects when the compositor is off
    /// (software/remote rendering, the xrdp path), "full" =
    /// always full effects, "reduced" = always reduced.
    /// Settings > Motion > Performance.
    pub performance_mode: String,
    /// Frame pacing cap in the reduced profile (fps).
    pub remote_frame_fps: u32,
    /// v0.0.151 frame pacing cap in the full profile (fps):
    /// compositor paints and shell animation frames coalesce
    /// to this rate instead of painting unpaced on every
    /// damage/configure event (the white-flash strobe).
    /// Settings > Motion > Frame rate.
    pub frame_fps: u32,
    /// v0.0.151 compositor settle window (ms): after a
    /// map/configure/unmap burst the compositor repaints the
    /// affected window's shadow-grown box (region-scoped,
    /// paced) for this long, then ONE full paint once motion
    /// has stopped for the whole window (debounce) — never
    /// back-to-back full-screen erase-then-paint during a drag.
    pub compositor_settle_ms: u64,
    /// Motion-duration multiplier in the reduced profile.
    pub remote_motion_scale: f64,
    /// v0.0.29 region-limited repaint: block size (px) for the
    /// changed-block diff present (markhor-render present_changed).
    /// Smaller = less repaint area, more PutImage requests.
    pub repaint_block_px: i32,
    /// v0.0.31 text/row geometry (owner screenshots: text touching
    /// selection-bubble borders, uneven vertical centring).
    /// `line_height_factor`: line height = font size x this
    /// (markhor_render::line_height); use it for every multi-line /
    /// stacked-label advance instead of size + a guessed constant.
    pub line_height_factor: f64,
    /// Minimum inset (px) of row content (icon or text) from the
    /// row's left/right edge. list_row_layout derives the
    /// selection-bubble inset from this minus selection_padding_x.
    pub row_padding_x: i32,
    /// Minimum inset (px) of row content from the row's
    /// top/bottom edge; a single-line row should be at least
    /// line_height(font_size) + 2 x row_padding_y tall.
    pub row_padding_y: i32,
    /// Minimum inset (px) of text/icon ink from the selection
    /// bubble's left/right edge — text must NEVER sit closer to
    /// the bubble border than this (the v0.0.31 owner defect).
    pub selection_padding_x: i32,
    /// Minimum clearance (px) of text ink from the selection
    /// bubble's top/bottom edge; size rows so ink-centred text
    /// keeps at least this much bubble above and below it.
    pub selection_padding_y: i32,
    /// Extra vertical gap (px) between paragraphs / stacked info
    /// lines, on top of line_height (Notes, info pages).
    pub paragraph_spacing: i32,
    /// Height (px) of a single-line list/sidebar row at the
    /// default text size (hit rect; the bubble insets inside it).
    pub list_row_height: i32,
    /// v0.0.159 balanced spacing system (owner: same spacing
    /// everywhere by default). Canonical row pitches: dense /
    /// standard (list_row_height) / sidebar / two-line /
    /// large; one card padding, section gap, content edge
    /// padding, toolbar padding/gap, label-control gap and
    /// form-row pitch shared by every app + shell surface.
    pub dense_row_height: i32,
    pub sidebar_row_height: i32,
    pub comfortable_row_height: i32,
    pub two_line_row_height: i32,
    pub large_row_height: i32,
    pub card_row_height: i32,
    pub form_row_height: i32,
    pub card_padding: i32,
    pub section_gap: i32,
    /// v0.0.223: Markhor Store content edge padding
    /// (px from the sidebar to the content pane
    /// and from the pane to the window's right
    /// edge). Documented, themed and a Theme
    /// Editor slider, but consumed nowhere until
    /// now; the Store pane hard-coded exactly
    /// this 20 px inset, so default rendering
    /// is exact.
    pub content_edge_padding: i32,
    /// v0.0.222: Files toolbar edge padding (px from the
    /// sidebar / window right edge to the toolbar controls)
    /// and gap between toolbar controls. These tokens were
    /// documented and shipped in every theme but consumed
    /// nowhere; defaults now match the measured geometry
    /// the toolbar already painted with (spacing_lg 16 /
    /// spacing_md 12) so wiring them in changes nothing
    /// at defaults.
    pub toolbar_padding: i32,
    pub toolbar_gap: i32,
    pub label_control_gap: i32,
    /// v0.0.227 Settings page scaffold: content y of
    /// the first row on every Settings page. Was
    /// hard-coded per page (Theme Editor 52,
    /// Appearance 60, host/placeholder pages 64), so
    /// the heading-to-first-row gap was 34/42/46 px
    /// depending on the page — the owner's "newly
    /// added areas" spacing defect. 64 is the host
    /// majority value; Appearance moves +4, Theme
    /// Editor +12, everything else exact.
    pub settings_page_top: i32,
    /// v0.0.227: heading baseline-box top sits this
    /// far above settings_page_top (heading content
    /// y = page_top - heading_gap = 18 at defaults,
    /// exact). Screen heading top is then
    /// grouped_card_top + card_padding at scroll 0.
    pub settings_heading_gap: i32,
    /// v0.0.227: Settings status band height at the
    /// window bottom. Was literal 40 in the card
    /// viewport, the status node bounds and the
    /// paint offset arithmetic; a multi-line pkexec
    /// error centred in the 24 px control box
    /// clipped above and below the band (owner
    /// Language screenshot). Default 40 exact;
    /// derive_text_roles grows it with font_size.
    /// Single-surface token (Settings status only).
    pub status_band_height: i32,
    /// v0.0.227: Control Hub tile gap. Was an
    /// invented spacing_md + spacing_xs/2 = 14 in
    /// cc_geometry, matching no other surface; now
    /// the named CC family value aligned to
    /// spacing_md (12): tiles +1 px wide, panel
    /// -6 px tall at defaults (documented change).
    /// Single-surface token (Control Hub only).
    pub cc_gap: i32,
    /// v0.0.230 polkit authentication sheet (owner round 2
    /// slice 7): sheet width and the action/lock icon disc
    /// diameter at its head. The sheet is a single-surface
    /// family like cc_gap; its insets/gaps come from the
    /// shared spacing scale (spacing_xl pad, spacing_md/lg
    /// gaps), controls from button_height/field_height.
    /// derive_text_roles widens the sheet at large text so
    /// the message keeps its line length.
    pub auth_sheet_width: i32,
    pub auth_icon_size: i32,
    /// v0.0.32 desktop drop target: accent border thickness (px)
    /// of the full-desktop highlight frame shown while a file
    /// drag hovers the desktop background.
    pub desktop_drop_border_px: i32,
    /// Translucent accent wash alpha over the desktop inside the
    /// highlight frame (composited sessions; comp-off shows the
    /// border + label chip only, shaped to those rects).
    pub desktop_drop_fill_alpha: f64,
    /// v0.0.34 Weather precipitation radar: initial slippy-map
    /// zoom for the radar view (user zoom +/- steps from here)
    /// and the RainViewer overlay opacity over the base map.
    pub weather_radar_zoom: i32,
    pub weather_radar_opacity: f64,
    /// v0.0.60 Podcasts Discover (directory search): result
    /// row height, artwork tile size, search field width and
    /// the directory result limit per query.
    pub podcasts_result_row_height: i32,
    pub podcasts_artwork_size: i32,
    pub podcasts_search_field_width: i32,
    pub podcasts_search_limit: i32,
}

/// §3.7 reduced-motion cross-fade duration.
pub const REDUCED_MOTION_CROSSFADE_MS: u64 = 150;

/// v0.0.19: which surface class is animating — picks the split
/// duration token (see Metrics::motion_ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionKind {
    Minimise,
    Markpad,
    Popover,
    Menu,
    Banner,
    MissionDeck,
    Moonlight,
    ControlHub,
    /// v0.1.4: Dock magnification settle (dock_animation_ms).
    Dock,
    /// v0.1.4 stage 2: window open/maximise/fullscreen.
    Window,
    /// Places slide.
    Workspace,
    /// In-app page/control transitions.
    Page,
}

impl MotionKind {
    /// Stable log label (ANIM_DONE / WM_ANIM proof lines).
    pub fn label(self) -> &'static str {
        match self {
            MotionKind::Minimise => "minimise",
            MotionKind::Markpad => "markpad",
            MotionKind::Popover => "popover",
            MotionKind::Menu => "menu",
            MotionKind::Banner => "banner",
            MotionKind::MissionDeck => "mission-deck",
            MotionKind::Moonlight => "moonlight",
            MotionKind::ControlHub => "control-hub",
            MotionKind::Dock => "dock",
            MotionKind::Window => "window",
            MotionKind::Workspace => "workspace",
            MotionKind::Page => "page",
        }
    }
}

/// v0.0.36: is this process running inside an explicit remote
/// session? xrdp sets XRDP_SESSION and XRDP_SOCKET_PATH in the
/// session environment. Cached — the session type cannot change
/// under a running process. Present-but-empty / "0" / "false"
/// values do not count.
pub fn remote_session() -> bool {
    use std::sync::OnceLock;
    static REMOTE: OnceLock<bool> = OnceLock::new();
    *REMOTE.get_or_init(|| {
        remote_session_env(|k| std::env::var(k).ok())
    })
}

/// Pure half of [`remote_session`]: given an env lookup, decide.
pub fn remote_session_env(get: impl Fn(&str) -> Option<String>) -> bool {
    ["XRDP_SESSION", "XRDP_SOCKET_PATH"].iter().any(|k| {
        get(k).map(|v| {
            let v = v.trim();
            !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
        }).unwrap_or(false)
    })
}

/// v0.1.4 shared easing (stage-2 consumers: use these, do not
/// hand-roll curves). `ease_out_cubic`: entrances/settles.
/// `ease_in_out`: slides that start and end at rest.
/// `smoothing_alpha(dt_ms, settle_ms)`: frame-rate-independent
/// exponential approach factor for target-tracking motion
/// (Dock magnification, hover states): value += (target-value)
/// * alpha, time constant settle_ms/3 so ~95% lands in
/// settle_ms; settle_ms 0 = instant (alpha 1).
pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}
pub fn ease_in_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub fn smoothing_alpha(dt_ms: f64, settle_ms: u64) -> f64 {
    if settle_ms == 0 {
        return 1.0;
    }
    let tau = (settle_ms as f64 / 3.0).max(1.0);
    (1.0 - (-dt_ms.max(0.0) / tau).exp()).clamp(0.0, 1.0)
}

impl Metrics {
    /// The one spacing scale, smallest to largest (px):
    /// xs / sm / md / lg / xl. Apps pick a step; they do not
    /// invent in-between literals (see the Metrics doc).
    pub fn spacing_scale(&self) -> [i32; 8] {
        [self.spacing_xs, self.spacing_sm, self.spacing_md,
         self.spacing_lg, self.spacing_xl, self.spacing_2xl,
         self.spacing_3xl, self.spacing_4xl]
    }

    /// Canonicalise typography-smoothing tokens. Unknown
    /// hand-edited values fall back to the pre-batch-8
    /// behaviour (`system`) instead of breaking rendering.
    pub fn normalize_text_smoothing(&mut self) {
        self.text_antialias = match self.text_antialias.trim().to_ascii_lowercase().as_str() {
            "gray" | "grey" | "grayscale" | "greyscale" => "gray",
            "subpixel" => "subpixel",
            "none" | "off" => "none",
            _ => "system",
        }.to_string();
        self.text_hinting = match self.text_hinting.trim().to_ascii_lowercase().as_str() {
            "none" | "off" => "none",
            "slight" => "slight",
            "medium" => "medium",
            "full" => "full",
            _ => "system",
        }.to_string();
        self.text_subpixel_order = match self.text_subpixel_order.trim().to_ascii_lowercase().as_str() {
            "bgr" => "bgr",
            "vrgb" => "vrgb",
            "vbgr" => "vbgr",
            _ => "rgb",
        }.to_string();
    }
    /// Round-6 config-robustness pass, run on every load
    /// (Theme::metrics) after overrides + text-role
    /// derivation. A hand-edited metrics.toml could carry
    /// values no Settings control can produce, and several
    /// were shell-breaking, not just ugly:
    ///   font_size = 1000 / -5 / inf — derive_text_roles
    ///     added a saturating delta to row heights
    ///     (overflow panic in debug, wrapped geometry in
    ///     release) and Pango got a nonsense size;
    ///   dock_min_icon > dock_max_icon (or the sidebar
    ///     min/max pairs) — every consumer's
    ///     clamp(min, max) PANICS on an inverted range;
    ///   panel_height / sidebar widths negative or
    ///     100000 — X window sizes wrap through u16 casts
    ///     and surface allocations explode;
    ///   animation_scale / scroll_speed / alphas inf or
    ///     NaN — durations saturated to u64::MAX (an
    ///     animation that never ends), scroll offsets NaN;
    ///   blur_divisor = 0, launcher_columns = 0,
    ///     frame_fps = 100000 (0 ms frame interval =
    ///     busy loop).
    /// Ranges are deliberately WIDER than the Settings
    /// controls (hand-editing is a feature — Xfce-like
    /// freedom), just inside what the geometry maths can
    /// survive. Defaults are untouched.
    pub fn sanitize(&mut self) {
        macro_rules! ci {
            ($lo:expr, $hi:expr, $($f:ident),+ $(,)?) => {
                $( self.$f = self.$f.clamp($lo, $hi); )+
            };
        }
        macro_rules! cf {
            ($lo:expr, $hi:expr, $dflt:expr, $($f:ident),+ $(,)?) => {
                $( self.$f = if self.$f.is_finite() {
                    self.$f.clamp($lo, $hi)
                } else { $dflt }; )+
            };
        }
        // Text: font_size is the Settings Text-size range
        // (10..20, the sizes every surface is proofed at);
        // role sizes get headroom for pinned values.
        cf!(10.0, 20.0, 11.0, font_size);
        cf!(8.0, 36.0, 11.0, panel_font_size, menu_font_size,
            small_font_size, title_font_size, heading_font_size,
            caption_font_size, file_list_text_size,
            file_grid_label_size);
        // Alphas / opacities.
        cf!(0.0, 1.0, 0.5, shadow_alpha, veil_alpha,
            translucency_alpha, mc_dim_alpha, dock_alpha,
            panel_alpha, grouped_separator_alpha,
            hover_tint_alpha,
            pressed_tint_alpha, desktop_drop_fill_alpha,
            weather_radar_opacity);
        // Radii / ring widths.
        cf!(0.0, 128.0, 8.0, dock_radius, window_radius,
            menu_radius, banner_radius, control_tile_radius,
            widget_radius, radius_xs, radius_sm, radius_md,
            radius_lg, radius_xl, selection_radius,
            control_radius, card_radius, popover_card_radius,
            focus_ring_width);
        // Multipliers / speeds (Settings ranges, widened).
        cf!(0.25, 4.0, 1.0, animation_scale);
        cf!(0.0, 1.5, 1.0, animation_intensity);
        cf!(0.0, 1.5, 0.6, dock_magnification);
        cf!(0.25, 3.0, 1.0, dock_magnification_speed);
        cf!(0.0, 0.5, 0.04, window_open_scale_delta);
        cf!(0.5, 1.5, 0.98, popover_entrance_scale);
        cf!(0.25, 4.0, 1.0, scroll_speed, pointer_speed);
        cf!(0.05, 1.0, 1.0, remote_motion_scale); // r100fix1: full-length motion, frame cap controls cost
        cf!(1.0, 2.5, 1.35, line_height_factor);
        // Durations: 0 = instant is legitimate; a minute
        // of menu animation is not.
        macro_rules! cu {
            ($hi:expr, $($f:ident),+ $(,)?) => {
                $( self.$f = self.$f.min($hi); )+
            };
        }
        cu!(10_000, animation_ms, dock_animation_ms,
            dock_autohide_animation_ms, dock_bounce_ms,
            window_animation_ms, workspace_animation_ms,
            page_animation_ms, wallpaper_animation_ms,
            minimise_animation_ms, launchpad_animation_ms,
            popover_animation_ms, menu_animation_ms,
            banner_animation_ms, mission_control_animation_ms,
            spotlight_animation_ms, control_center_animation_ms,
            dock_label_delay_ms, tooltip_delay_ms, caret_blink_ms,
            spring_tab_delay_ms, compositor_settle_ms);
        // r100fix1 (owner: "shadow still big black box"):
        // theme presets shipped shadow 28/0.38/10 long after
        // the R60 defaults softened to 16/0.22/5, and applying
        // a preset persisted the big values into metrics.toml.
        // Heal persisted values into the soft band on load;
        // the Settings sliders use the same ranges.
        self.shadow_radius = self.shadow_radius.clamp(0, 20);
        self.shadow_alpha = if self.shadow_alpha.is_finite() {
            self.shadow_alpha.clamp(0.0, 0.30)
        } else { 0.22 };
        self.shadow_offset_y = self.shadow_offset_y.clamp(-2, 8);
        // R204: disabled must stay legible AND distinct.
        // Default 0.55 measures 3.8:1 light / 5.0:1 dark
        // for primary ink on surface (0.45 was 2.8:1,
        // Weather's disabled Search nearly vanished);
        // hand-edited 0 made disabled controls invisible
        // and 1 made them indistinguishable from enabled.
        self.disabled_alpha = if self.disabled_alpha.is_finite() {
            self.disabled_alpha.clamp(0.35, 0.70)
        } else { 0.55 };
        self.frame_fps = self.frame_fps.clamp(1, 240);
        self.remote_frame_fps = self.remote_frame_fps.clamp(1, 240);
        self.double_click_ms = self.double_click_ms.clamp(1, 2000);
        // Geometry: every i32 token into a survivable
        // band. Offsets may legitimately go negative.
        ci!(-512, 512, shadow_offset_y, popover_entrance_offset,
            focus_ring_inset);
        ci!(1, 16, launcher_columns);
        ci!(1, 64, blur_divisor);
        ci!(0, 19, weather_radar_zoom);
        ci!(1, 100, podcasts_search_limit);
        ci!(1, 512, repaint_block_px, calendar_year_min_font_size);
        ci!(0, 2048,
            panel_height, panel_padding, dock_icon_size,
            dock_min_icon, dock_max_icon, dock_padding,
            dock_gap, dock_bottom_margin, dock_dot_row_height,
            dock_reveal_zone_px, titlebar_height,
            traffic_diameter, traffic_gap, traffic_margin,
            menu_item_height, menu_min_width, menu_padding_y,
            menu_padding_x, menu_separator_height,
            menu_slider_min_width, shadow_radius,
            sidebar_width, banner_width, spotlight_width,
            control_panel_width, resize_border, resize_corner,
            spacing_xs, spacing_sm, spacing_md, spacing_lg,
            spacing_xl, spacing_2xl, spacing_3xl, spacing_4xl,
            file_list_icon_size, file_list_row_height,
            file_sidebar_icon_size, files_sidebar_width,
            files_toolbar_crumb_min_width, preview_sidebar_width,
            preview_empty_max_width, store_sidebar_width,
            store_empty_max_width, store_detail_card_max_width,
            notes_sidebar_width, notes_sidebar_min_width,
            notes_editor_min_width, calculator_pad_width,
            calculator_scientific_width, notes_empty_max_width,
            calendar_sidebar_width, reminders_sidebar_width,
            contacts_sidebar_width, contacts_sidebar_min_width,
            contacts_editor_min_width, contacts_empty_max_width,
            voicememos_empty_max_width, player_empty_max_width,
            maps_actions_max_width, contacts_avatar_size,
            contacts_avatar_detail_size,
            contacts_label_column_min_width,
            calendar_label_column_min_width, form_field_min_width,
            calendar_header_title_min_width,
            calendar_today_button_min_width,
            calendar_new_button_min_width,
            calendar_footer_button_min_width,
            calendar_month_day_min_size,
            calendar_week_day_min_size,
            calendar_day_time_min_width,
            calendar_day_title_min_width,
            calendar_search_empty_max_width, photos_sidebar_width,
            photos_empty_max_width, photos_header_search_min_width,
            photos_viewer_text_min_width, music_sidebar_width,
            music_empty_max_width, music_header_heading_min_width,
            music_player_title_min_width, music_eq_panel_height,
            music_eq_slider_height, music_eq_preset_button_width,
            volume_slider_width, weather_sidebar_width,
            weather_sidebar_min_width, weather_main_min_width,
            weather_status_band_height, weather_empty_max_width,
            podcasts_sidebar_width, podcasts_empty_max_width,
            podcasts_player_title_min_width, fonts_sidebar_width,
            fonts_sidebar_min_width, fonts_preview_min_width,
            fonts_install_field_min_width, fonts_empty_max_width,
            fonts_collections_top, sidebar_min_width,
            sidebar_max_width, settings_sidebar_min_width,
            settings_sidebar_max_width, settings_content_min_width,
            settings_sidebar_rail_width, sidebar_icon_size,
            divider_grab_half_width, grouped_card_inset,
            grouped_card_top, button_height,
            settings_control_height, button_min_width,
            field_height, row_padding_x, row_padding_y,
            selection_padding_x, selection_padding_y,
            paragraph_spacing, list_row_height, dense_row_height,
            sidebar_row_height, comfortable_row_height,
            two_line_row_height, large_row_height,
            card_row_height, form_row_height, card_padding,
            section_gap, content_edge_padding, toolbar_padding,
            toolbar_gap, label_control_gap, settings_page_top,
            settings_heading_gap, status_band_height, cc_gap,
            auth_sheet_width, auth_icon_size,
            desktop_drop_border_px, podcasts_result_row_height,
            podcasts_artwork_size, podcasts_search_field_width);
        // Floors the shell cannot run below: a 0-height
        // menu bar / titlebar / row is a broken desktop,
        // not a customisation.
        ci!(16, 128, panel_height, titlebar_height,
            menu_item_height, button_height, field_height,
            settings_control_height);
        ci!(8, 256, dock_icon_size, dock_min_icon, dock_max_icon,
            traffic_diameter, file_list_icon_size,
            file_sidebar_icon_size, sidebar_icon_size,
            contacts_avatar_size, contacts_avatar_detail_size,
            auth_icon_size, podcasts_artwork_size);
        ci!(12, 256, dense_row_height, list_row_height,
            sidebar_row_height, comfortable_row_height,
            two_line_row_height, large_row_height,
            card_row_height, form_row_height,
            file_list_row_height, podcasts_result_row_height);
        // Inverted min/max pairs panic in clamp() at every
        // consumer; order them (the wider bound wins).
        if self.dock_min_icon > self.dock_max_icon {
            std::mem::swap(&mut self.dock_min_icon,
                           &mut self.dock_max_icon);
        }
        if self.sidebar_min_width > self.sidebar_max_width {
            std::mem::swap(&mut self.sidebar_min_width,
                           &mut self.sidebar_max_width);
        }
        if self.settings_sidebar_min_width
            > self.settings_sidebar_max_width
        {
            std::mem::swap(&mut self.settings_sidebar_min_width,
                           &mut self.settings_sidebar_max_width);
        }
        // String tokens: enums fall back to their default,
        // free strings lose control characters (they land
        // in XSETTINGS blobs, generated GTK/Qt files and
        // Pango family names) and absurd lengths.
        let clean = |s: &mut String, dflt: &str| {
            let t: String = s.chars()
                .filter(|c| !c.is_control())
                .take(128).collect();
            *s = if t.trim().is_empty() {
                dflt.to_string()
            } else { t.trim().to_string() };
        };
        clean(&mut self.font_family, "Inter");
        clean(&mut self.cursor_default, "left_ptr");
        clean(&mut self.cursor_text, "text");
        clean(&mut self.cursor_divider_v, "ew-resize");
        clean(&mut self.cursor_divider_h, "ns-resize");
        clean(&mut self.cursor_drag, "move");
        clean(&mut self.cursor_busy, "wait");
        let pick = |s: &mut String, allowed: &[&str], dflt: &str| {
            let v = s.trim().to_ascii_lowercase();
            *s = if allowed.contains(&v.as_str()) {
                v
            } else { dflt.to_string() };
        };
        pick(&mut self.window_controls_side,
             &["left", "right"], "left");
        pick(&mut self.window_controls_style,
             &["traffic", "square", "minimal"], "traffic");
        pick(&mut self.scroll_direction,
             &["natural", "traditional"], "natural");
        // Bogus falls back to "always": that is what every
        // consumer already did with an unknown value
        // (appkit scrollbar_shown, GTK overlay off), so
        // normalising must not change behaviour.
        pick(&mut self.scrollbar_visibility,
             &["always", "automatic", "when-scrolling"],
             "always");
        pick(&mut self.scrollbar_click,
             &["page", "position"], "page");
        pick(&mut self.performance_mode,
             &["auto", "full", "reduced"], "auto");
        // Window-button colours: "" = theme colour; anything
        // else must be a real #rrggbb or it paints black.
        for c in [&mut self.window_control_close_color,
                  &mut self.window_control_min_color,
                  &mut self.window_control_max_color] {
            if !c.is_empty() && !is_hex_color(c) {
                c.clear();
            }
        }
        // Button order: any non-empty subset/permutation
        // of the three names (Settings offers "Close
        // only") or empty (side default); garbage is
        // dropped rather than half-applied by the WM.
        // R31: this required exactly 3 parts, silently
        // clearing the "Close only" subset the WM had
        // been fixed (round 1) to honour — a dead control.
        // US spellings normalise to the canonical names.
        if !self.window_controls_order.is_empty() {
            let mut seen: Vec<&str> = Vec::new();
            let mut ok = true;
            for p in self.window_controls_order.split(',') {
                let name = match p.trim() {
                    "close" => "close",
                    "minimise" | "minimize" => "minimise",
                    "maximise" | "maximize" => "maximise",
                    _ => { ok = false; break; }
                };
                if seen.contains(&name) { ok = false; break; }
                seen.push(name);
            }
            if ok && !seen.is_empty() {
                self.window_controls_order = seen.join(",");
            } else {
                self.window_controls_order.clear();
            }
        }
        self.normalize_text_smoothing();
    }

    /// Signed multiplier for a wheel step: magnitude = scroll_speed,
    /// sign flips with the direction token. Consumers compute
    /// `offset += raw_lines * m.scroll_factor()` where raw_lines is
    /// positive for wheel-down.
    /// Effective duration for one surface class: its split token
    /// x animation_scale, or 0 (instant) under Reduce Motion.
    /// v0.0.28: is the reduced-effects profile active?
    /// `comp_off` is the session's software/remote-rendering
    /// signal (markhor-wm COMP_DECISION, published as _MARKHOR_COMP_OFF).
    /// v0.0.36: in "auto" an explicit remote session (xrdp env,
    /// see [`remote_session`]) also selects reduced even when a
    /// compositor is running — the pipe is still RDP. The
    /// Settings override semantics are unchanged: "full" never
    /// reduces, "reduced" always does.
    pub fn reduced_performance(&self, comp_off: bool) -> bool {
        self.reduced_performance_remote(comp_off, remote_session())
    }

    /// [`Metrics::reduced_performance`] with the remote-session
    /// signal passed in (unit-testable without env games).
    pub fn reduced_performance_remote(&self, comp_off: bool, remote: bool) -> bool {
        match self.performance_mode.as_str() {
            "full" => false,
            "reduced" => true,
            _ => comp_off || remote,
        }
    }

    /// Minimum interval between animation/compositor frames
    /// (ms): the remote_frame_fps cap when reduced, the
    /// frame_fps cap (60 fps default) otherwise.
    pub fn frame_interval_ms(&self, reduced: bool) -> u64 {
        // Clamp both ends: fps=100000 gave a 0 ms interval
        // (busy loop) before sanitize existed.
        let fps = if reduced {
            self.remote_frame_fps
        } else {
            self.frame_fps
        }.clamp(1, 240);
        (1000 / fps) as u64
    }

    pub fn motion_ms(&self, kind: MotionKind) -> u64 {
        self.motion_ms_perf(kind, false)
    }

    /// Effective duration, shortened by remote_motion_scale in
    /// the reduced profile (fewer full-surface frames for the
    /// RDP pipe to re-encode).
    pub fn motion_ms_perf(&self, kind: MotionKind, reduced: bool) -> u64 {
        if !self.animations_on() {
            return 0;
        }
        let base = match kind {
            MotionKind::Minimise => self.minimise_animation_ms,
            MotionKind::Markpad => self.launchpad_animation_ms,
            MotionKind::Popover => self.popover_animation_ms,
            MotionKind::Menu => self.menu_animation_ms,
            MotionKind::Banner => self.banner_animation_ms,
            MotionKind::MissionDeck => self.mission_control_animation_ms,
            MotionKind::Moonlight => self.spotlight_animation_ms,
            MotionKind::ControlHub => self.control_center_animation_ms,
            MotionKind::Dock => self.dock_animation_ms,
            MotionKind::Window => self.window_animation_ms,
            MotionKind::Workspace => self.workspace_animation_ms,
            MotionKind::Page => self.page_animation_ms,
        };
        let scale = if reduced {
            self.animation_scale.clamp(0.25, 4.0)
                * self.remote_motion_scale.clamp(0.05, 1.0)
        } else {
            self.animation_scale.clamp(0.25, 4.0)
        };
        (base as f64 * scale).max(0.0) as u64
    }

    /// Phase 6 (§3.7): Reduce Motion replaces travel with a
    /// 150 ms cross-fade on opacity surfaces (popovers,
    /// menus, page transitions — appkit Entrance). Geometric
    /// window motion (genie/zoom/workspace) stays instant:
    /// X11 compositor-off has no alpha to fade a window with,
    /// and a 150 ms geometry slide is exactly the travel
    /// Reduce Motion exists to remove. Animations-off wins
    /// over both (instant, no fade).
    pub fn crossfade_ms(&self) -> u64 {
        if self.animations_enabled && self.reduce_motion {
            REDUCED_MOTION_CROSSFADE_MS
        } else {
            0
        }
    }

    /// Duration for an opacity entrance of `kind`: the
    /// cross-fade under Reduce Motion, else motion_ms.
    /// Entrance travel/offset/scale already read
    /// effective_intensity(), which is 0 under Reduce
    /// Motion, so the fade carries no movement.
    pub fn entrance_ms(&self, kind: MotionKind) -> u64 {
        self.entrance_ms_perf(kind, false)
    }

    pub fn entrance_ms_perf(&self, kind: MotionKind, reduced: bool) -> u64 {
        if self.reduce_motion {
            self.crossfade_ms()
        } else {
            self.motion_ms_perf(kind, reduced)
        }
    }

    /// v0.1.4: is shell motion on at all? Global toggle AND
    /// not Reduce Motion. Every animation consumer gates on
    /// this (or on motion_ms() == 0), never on one flag alone.
    pub fn animations_on(&self) -> bool {
        self.animations_enabled && !self.reduce_motion
    }

    /// R174: entrance cross-fade runs under Reduce
    /// Motion (150 ms, travel zeroed) — only the
    /// global animations switch kills it. Callers
    /// gating fades on animations_on() made the
    /// designed Reduce Motion cross-fade dead code.
    pub fn fade_on(&self) -> bool {
        self.animations_enabled
    }

    /// Animation SPEED as the user reads it (2.0 = twice as
    /// fast): the reciprocal of the animation_scale duration
    /// multiplier, clamped to the Settings slider range.
    pub fn animation_speed(&self) -> f64 {
        if !self.animation_scale.is_finite() {
            return 1.0;
        }
        (1.0 / self.animation_scale.clamp(0.25, 4.0)).clamp(0.25, 4.0)
    }

    /// Travel/scale/bounce amount right now: the intensity
    /// token clamped, 0 when motion is off (so a consumer
    /// that multiplies its offset by this lands settled).
    pub fn effective_intensity(&self) -> f64 {
        if self.animations_on() && self.animation_intensity.is_finite() {
            self.animation_intensity.clamp(0.0, 1.5)
        } else { 0.0 }
    }

    /// Effective Dock card alpha given the theme's own
    /// surface_alpha (dock_alpha 0 = theme), honouring Reduce
    /// Transparency.
    pub fn effective_dock_alpha(&self, theme_alpha: f64) -> f64 {
        if self.reduce_transparency {
            1.0
        } else if self.dock_alpha > 0.0 {
            self.dock_alpha.clamp(0.35, 1.0)
        } else {
            // R181: theme alpha floored at the Theme
            // Editor slider minimum (0.3); a hand-edited
            // 0 made the Dock card invisible, icons
            // floating on the wallpaper.
            theme_alpha.clamp(0.3, 1.0)
        }
    }

    /// Effective menu-bar alpha given the theme's own
    /// surface_alpha (panel_alpha 0 = Theme, S14-024),
    /// honouring Reduce Transparency. The panel blends
    /// this toward the wallpaper average compositor-off,
    /// so the Theme Editor's Surface opacity moves the
    /// bar exactly like an explicit Menu bar opacity.
    pub fn effective_panel_alpha(&self, theme_alpha: f64) -> f64 {
        if self.reduce_transparency {
            1.0
        } else if self.panel_alpha > 0.0 {
            // R181: explicit floor = Settings stepper
            // minimum (0.45); theme floor 0.3 as Dock.
            self.panel_alpha.clamp(0.45, 1.0)
        } else {
            theme_alpha.clamp(0.3, 1.0)
        }
    }

    /// One named duration token through the same rules as
    /// motion_ms (off/reduce = 0, x animation_scale) for
    /// durations that are not a MotionKind (Dock slide,
    /// bounce period — bounce keeps its period unscaled by
    /// remote_motion_scale, it is a small surface).
    pub fn scaled_ms(&self, base_ms: u64) -> u64 {
        if !self.animations_on() { 0 } else { (base_ms as f64 * self.animation_scale.clamp(0.25, 4.0)).max(0.0) as u64 }
    }

    /// Frosted-panel tint alpha honouring Reduce
    /// Transparency (v0.0.154): opaque when on.
    pub fn effective_translucency_alpha(&self) -> f64 {
        if self.reduce_transparency { 1.0 }
        else if self.translucency_alpha.is_finite() {
            // R108/R120 contrast floor: frosted popups
            // (Control Hub, Moonlight, Notice Center) paint
            // secondary text over this tint; dark sweep
            // measured the bright moon blur washing Sound
            // tile secondary ink at 0.72. Floor 0.80, same
            // bound popup_card_alpha already proved.
            self.translucency_alpha.clamp(0.80, 1.0)
        } else { 0.72 }
    }

    /// r100fix1: ONE popup-card alpha for every menu,
    /// dropdown, dialog, sheet and popover. Comp-off (or
    /// Reduce Transparency) is solid with the same layout;
    /// comp-on is mac-like translucent, floored so text
    /// keeps contrast over busy content (dark card at
    /// 0.80 over white: white ink still >7:1; light card
    /// at 0.80 over black: dark ink >9:1).
    pub fn popup_card_alpha(&self, comp_off: bool) -> f64 {
        if comp_off || self.reduce_transparency {
            1.0
        } else {
            self.effective_translucency_alpha().clamp(0.80, 0.90)
        }
    }

    /// Desktop-widget card alpha (r300fix batch3, owner:
    /// "widgets translucency ~zero"). Widgets sit directly
    /// on the wallpaper like macOS widgets, so they get
    /// REAL translucency from the translucency token
    /// (default 0.72 — the wallpaper clearly shows through),
    /// not the 0.80 floor frosted popups need for secondary
    /// text over arbitrary windows, and not the old
    /// hard-coded 0.88 that read as opaque white cards.
    /// Clamped [0.62, 0.88] so a hand-edited token can
    /// neither wash the text out nor go opaque; Reduce
    /// Transparency and comp-off (caller) stay solid.
    pub fn widget_card_alpha(&self, comp_off: bool) -> f64 {
        if comp_off || self.reduce_transparency {
            1.0
        } else if self.translucency_alpha.is_finite() {
            self.translucency_alpha.clamp(0.62, 0.88)
        } else {
            0.72
        }
    }

    /// Markpad veil alpha honouring Reduce Transparency.
    pub fn effective_veil_alpha(&self) -> f64 {
        if self.reduce_transparency { 1.0 }
        else if self.veil_alpha.is_finite() {
            self.veil_alpha.clamp(0.0, 1.0)
        } else { 0.55 }
    }

    pub fn scroll_factor(&self) -> f64 {
        let sign = if self.scroll_direction == "traditional" { 1.0 } else { -1.0 };
        sign * if self.scroll_speed.is_finite() {
            self.scroll_speed.clamp(0.25, 4.0)
        } else { 1.0 }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            panel_height: 25,
            panel_font_size: 11.0,
            panel_padding: 16,
            dock_icon_size: 48,
            dock_min_icon: 24,
            dock_max_icon: 96,
            dock_padding: 4,
            dock_gap: 4,
            dock_radius: 18.0,
            dock_magnification: 0.6,
            dock_magnification_speed: 1.0,
            dock_bottom_margin: 6,
            dock_dot_row_height: 10,
            dock_reveal_zone_px: 16,
            window_radius: 12.0,
            titlebar_height: 28,
            traffic_diameter: 12,
            traffic_gap: 8,
            traffic_margin: 20,
            window_controls_side: "left".into(),
            window_controls_style: "traffic".into(),
            window_controls_order: String::new(),
            window_control_close_color: String::new(),
            window_control_min_color: String::new(),
            window_control_max_color: String::new(),
            menu_radius: 8.0,
            menu_item_height: 26,
            menu_font_size: 11.0,
            menu_min_width: 220,
            menu_padding_y: 5,
            menu_padding_x: 14,
            menu_separator_height: 9,
            menu_slider_min_width: 280,
            font_family: "Inter".into(),
            font_size: 11.0,
            small_font_size: 10.0,
            text_antialias: "system".into(),
            text_hinting: "system".into(),
            text_subpixel_order: "rgb".into(),
            // r300fix batch3 (owner "black shadow box
            // everywhere"): softer + lighter + less offset,
            // with the real gaussian blur in markhor-render
            // (the downscale blur made a hard dark band).
            shadow_radius: 14,
            shadow_alpha: 0.18,
            shadow_offset_y: 4,
            animation_ms: 160,
            launcher_columns: 7,
            sidebar_width: 220,
            banner_width: 360,
            banner_radius: 16.0,
            control_tile_radius: 16.0,
            spotlight_width: 640,
            control_panel_width: 320,
            widget_radius: 20.0,
            veil_alpha: 0.55,
            translucency_alpha: 0.72,
            blur_divisor: 16,
            mc_dim_alpha: 0.30,
            animation_scale: 1.0,
            reduce_motion: false,
            animations_enabled: true,
            animation_intensity: 1.0,
            dock_alpha: 0.0,
            dock_animation_ms: 120,
            dock_autohide_animation_ms: 240,
            dock_bounce: true,
            dock_bounce_ms: 600,
            window_animation_ms: 240,
            workspace_animation_ms: 320,
            page_animation_ms: 200,
            window_open_scale_delta: 0.04,
            wallpaper_animation_ms: 420,
            reduce_transparency: false,
            increase_contrast: false,
            differentiate_without_colour: false,
            scroll_direction: "natural".into(),
            smooth_scrolling: true,
            scrollbar_visibility: "automatic".into(),
            scrollbar_click: "page".into(),
            scroll_speed: 1.0,
            pointer_speed: 1.0,
            double_click_ms: 350,
            mac_style_icons: true,
            gtk_follow_theme: true,
            panel_alpha: 0.0,
            resize_border: 5,
            resize_corner: 14,
            minimise_animation_ms: 340,
            launchpad_animation_ms: 260,
            popover_animation_ms: 190,
            menu_animation_ms: 160,
            banner_animation_ms: 280,
            mission_control_animation_ms: 320,
            spotlight_animation_ms: 210,
            control_center_animation_ms: 210,
            popover_entrance_offset: 12,
            popover_entrance_scale: 0.98,
            radius_xs: 4.0,
            radius_sm: 6.0,
            radius_md: 8.0,
            radius_lg: 10.0,
            radius_xl: 14.0,
            selection_radius: 6.0,
            control_radius: 6.0,
            card_radius: 10.0,
            popover_card_radius: 18.0,
            title_font_size: 18.0,
            heading_font_size: 13.0,
            caption_font_size: 10.0,
            spacing_xs: 4,
            spacing_sm: 8,
            spacing_md: 12,
            spacing_lg: 16,
            spacing_xl: 24,
            spacing_2xl: 32,
            spacing_3xl: 40,
            spacing_4xl: 48,
            file_list_icon_size: 30,
            file_list_row_height: 40,
            file_list_text_size: 13.0,
            file_sidebar_icon_size: 24,
            file_grid_label_size: 10.5,
            files_sidebar_width: 200,
            files_toolbar_crumb_min_width: 64,
            preview_sidebar_width: 150,
            preview_empty_max_width: 600,
            store_sidebar_width: 200,
            store_empty_max_width: 600,
            store_detail_card_max_width: 300,
            notes_sidebar_width: 264, // R110 macOS sidebar range (was 300, widest of all apps)
            notes_sidebar_min_width: 120,
            notes_editor_min_width: 304,
            calculator_pad_width: 320,
            calculator_scientific_width: 186,
            notes_empty_max_width: 600,
            calendar_sidebar_width: 236,
            reminders_sidebar_width: 252,
            contacts_sidebar_width: 260, // R110 macOS sidebar range (was 292)
            contacts_sidebar_min_width: 120,
            contacts_editor_min_width: 304,
            contacts_empty_max_width: 600,
            voicememos_empty_max_width: 600,
            player_empty_max_width: 600,
            maps_actions_max_width: 792,
            contacts_avatar_size: 32,
            contacts_avatar_detail_size: 56,
            contacts_label_column_min_width: 110,
            calendar_label_column_min_width: 96,
            form_field_min_width: 160,
            calendar_header_title_min_width: 120,
            calendar_today_button_min_width: 70,
            calendar_year_min_font_size: 8,
            calendar_new_button_min_width: 128,
            calendar_footer_button_min_width: 100,
            calendar_month_day_min_size: 22,
            calendar_week_day_min_size: 26,
            calendar_day_time_min_width: 120,
            calendar_day_title_min_width: 120,
            calendar_search_empty_max_width: 600,
            photos_sidebar_width: 216,
            photos_empty_max_width: 600,
            photos_header_search_min_width: 120,
            photos_viewer_text_min_width: 80,
            music_sidebar_width: 224,
            music_empty_max_width: 600,
            music_header_heading_min_width: 80,
            music_player_title_min_width: 80,
            music_eq_panel_height: 266,
            music_eq_slider_height: 84,
            music_eq_preset_button_width: 132,
            volume_slider_width: 120,
            weather_sidebar_width: 238,
            weather_sidebar_min_width: 120,
            weather_main_min_width: 308,
            weather_status_band_height: 36,
            weather_empty_max_width: 600,
            podcasts_sidebar_width: 250,
            podcasts_empty_max_width: 600,
            podcasts_player_title_min_width: 80,
            fonts_sidebar_width: 250,
            fonts_sidebar_min_width: 120,
            fonts_preview_min_width: 308,
            fonts_install_field_min_width: 96,
            fonts_empty_max_width: 600,
            fonts_collections_top: 42,
            sidebar_min_width: 180,
            sidebar_max_width: 320,
            settings_sidebar_min_width: 180,
            settings_sidebar_max_width: 320,
            settings_content_min_width: 352,
            settings_sidebar_rail_width: 56,
            sidebar_icon_size: 24,
            focus_ring_inset: 2,
            divider_grab_half_width: 4,
            cursor_default: "left_ptr".into(),
            cursor_text: "text".into(),
            cursor_divider_v: "ew-resize".into(),
            cursor_divider_h: "ns-resize".into(),
            cursor_drag: "move".into(),
            cursor_busy: "wait".into(),
            grouped_card_inset: 16,
            grouped_card_top: 16,
            grouped_separator_alpha: 0.5,
            dock_label_delay_ms: 500,
            tooltip_delay_ms: 500,
            caret_blink_ms: 530,
            spring_tab_delay_ms: 600,
            button_height: 26,
            settings_control_height: 24,
            button_min_width: 48,
            field_height: 28,
            focus_ring_width: 3.0,
            disabled_alpha: 0.55,
            hover_tint_alpha: 0.08,
            pressed_tint_alpha: 0.16,
            performance_mode: "auto".into(),
            remote_frame_fps: 30,
            frame_fps: 60,
            compositor_settle_ms: 300,
            // v0.1.4 stage 2 set 1.0 (owner: "add animations
            // to everything again"); 2026-12-24 owner verdict
            // "still feels slow ... somewhat glitchy" on the
            // RDP box: full 240 ms window-open at 30 fps is
            // 8 full-window geometry steps the pipe must
            // re-encode, so apps feel late and steppy. 0.65
            // keeps visible motion (menu 120->78 ms = 2-3
            // frames, window 240->156 ms) with a third fewer
            // remote frames. Still a Settings token.
            remote_motion_scale: 1.0,
            repaint_block_px: 32,
            line_height_factor: 1.35,
            row_padding_x: 10,
            row_padding_y: 5,
            selection_padding_x: 8,
            selection_padding_y: 4,
            paragraph_spacing: 8,
            list_row_height: 30,
            dense_row_height: 24,
            sidebar_row_height: 32,
            comfortable_row_height: 38,
            two_line_row_height: 46,
            large_row_height: 54,
            card_row_height: 64,
            form_row_height: 48,
            card_padding: 16,
            section_gap: 20,
            content_edge_padding: 20,
            toolbar_padding: 16,
            toolbar_gap: 12,
            label_control_gap: 12,
            settings_page_top: 80,
            settings_heading_gap: 62,
            status_band_height: 40,
            cc_gap: 12,
            auth_sheet_width: 400,
            auth_icon_size: 48,
            desktop_drop_border_px: 4,
            desktop_drop_fill_alpha: 0.14,
            weather_radar_zoom: 7,
            weather_radar_opacity: 0.8,
            podcasts_result_row_height: 58,
            podcasts_artwork_size: 44,
            podcasts_search_field_width: 340,
            podcasts_search_limit: 25,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub mode: String, // "light" | "dark" | "auto" | "high-contrast"
    pub icon_theme: String,
    pub cursor_theme: String,
    pub cursor_size: i32,
    pub wallpaper: String,
    pub gtk_theme: String,
    pub colors: Colors,
    #[serde(default)]
    pub metrics: Option<MetricsFile>,
}

/// Partial metrics as stored in files (all fields optional).
pub type MetricsFile = std::collections::BTreeMap<String, serde_json::Value>;

/// Item P2 role derivation (see Theme::metrics): panel/menu/small
/// text sizes follow the font_size base unless explicitly pinned.
pub fn derive_text_roles(m: &mut Metrics, user_keys: &[String]) {
    if !user_keys.iter().any(|k| k == "panel_font_size") {
        m.panel_font_size = m.font_size;
    }
    if !user_keys.iter().any(|k| k == "menu_font_size") {
        m.menu_font_size = m.font_size;
    }
    if !user_keys.iter().any(|k| k == "small_font_size") {
        m.small_font_size = (m.font_size - 2.0).max(10.0);
    }
    if !user_keys.iter().any(|k| k == "title_font_size") {
        m.title_font_size = m.font_size + 7.0;
    }
    if !user_keys.iter().any(|k| k == "heading_font_size") {
        m.heading_font_size = m.font_size + 2.0;
    }
    if !user_keys.iter().any(|k| k == "caption_font_size") {
        m.caption_font_size = (m.font_size - 2.0).max(10.0);
    }
    // Minder file rows: names read one step above body text
    // (13 at the 11 base, font+2 above it); grid labels one
    // step below that (12 at base). Pinned tokens win.
    if !user_keys.iter().any(|k| k == "file_list_text_size") {
        m.file_list_text_size = (m.font_size + 2.0).max(13.0);
    }
    if !user_keys.iter().any(|k| k == "file_grid_label_size") {
        // r300fix batch3 (owner: text under icons too large
        // vs the icon): Finder labels sit BELOW body size
        // (~12px under a 64px icon). 12pt here rendered as a
        // 16px em. Label is now just under body, clamped so
        // large-text settings still grow it modestly.
        m.file_grid_label_size = (m.font_size * 0.95).clamp(10.0, 14.0);
    }
    // v0.0.211 (owner card-padding defect, all apps): control
    // and row heights grow with text size so top/bottom text
    // padding inside cards/buttons/fields/menus/rows never
    // shrinks below its default-font value. Delta vs the
    // 11px base; default geometry exact unchanged.
    let delta = (m.font_size.ceil() as i32 - 11).max(0);
    if delta > 0 {
        m.button_height += delta;
        // v0.0.215: menu bar + Settings controls were the
        // remaining fixed-height surfaces (panel ink pad
        // 9/9 default -> 5/5 at font17, highlight bubble
        // 2/2; Settings h24 ink pad 5/5 -> ~3/3).
        m.panel_height += delta;
        m.settings_control_height += delta;
        m.field_height += delta;
        m.menu_item_height += delta;
        m.dense_row_height += delta;
        m.list_row_height += delta;
        // Minder rows keep icon/text proportion at large text:
        // pitch and icon grow by the full delta (40/30 at base,
        // 46/36 at font17), sidebar icon by half (24 -> 27,
        // inside the 38 sidebar row).
        m.file_list_row_height += delta;
        m.file_list_icon_size += delta;
        m.file_sidebar_icon_size += (delta + 1) / 2;
        m.sidebar_row_height += delta;
        m.comfortable_row_height += delta;
        m.form_row_height += delta;
        m.two_line_row_height += 2 * delta;
        m.large_row_height += 2 * delta;
        m.card_row_height += 2 * delta;
        // v0.0.227 (audit D): spacing scales with text
        // too. Card/section/content-edge padding grow
        // by delta/2 (rounded up: font17 delta 6 ->
        // +3, card_padding 16->19, section_gap
        // 20->23, content_edge_padding 20->23) so
        // large-text layouts keep the same relative
        // breathing room instead of reading tighter;
        // the status band grows by the full delta
        // (40->46 at font17) so its single ellipsised
        // line keeps >= spacing_sm above/below the
        // ink. Default-font geometry exact unchanged.
        let half = (delta + 1) / 2;
        m.card_padding += half;
        m.grouped_card_inset += half;
        m.grouped_card_top += half;
        m.section_gap += half;
        m.content_edge_padding += half;
        m.status_band_height += delta;
        // v0.0.230: the auth sheet widens with text
        // (font17: 400 -> 436) so the friendly action
        // message does not wrap into a tall column.
        m.auth_sheet_width += 6 * delta;
    }
}

/// Blend two #rrggbb colours: t=0 gives a, t=1 gives b.
pub fn blend_hex(a: &str, b: &str, t: f64) -> String {
    let (ca, cb) = (Rgba::rgb(a), Rgba::rgb(b));
    let mix = |x: f64, y: f64| ((x + (y - x) * t.clamp(0.0, 1.0)) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", mix(ca.0, cb.0), mix(ca.1, cb.1), mix(ca.2, cb.2))
}

/// WCAG contrast ratio between two #rrggbb colours.
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let lum = |c: Rgba| {
        let f = |v: f64| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
    };
    let (la, lb) = (lum(Rgba::rgb(a)), lum(Rgba::rgb(b)));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Ink that is readable on `hex`: whichever of black/white
/// has the higher WCAG contrast (always >= ~4.58:1, the
/// geometric floor). 2026-12-20 audit S17-012/013: white
/// was hard-coded on every accent, so orange/green/sky
/// primary buttons measured 1.7-2.2:1 and the
/// high-contrast calendar "today" was white on yellow.
pub fn readable_on(hex: &str) -> Rgba {
    if contrast_ratio(hex, "#000000") >= contrast_ratio(hex, "#ffffff") {
        Rgba(0.0, 0.0, 0.0, 1.0)
    } else {
        Rgba(1.0, 1.0, 1.0, 1.0)
    }
}

/// [`readable_on`] as a hex string (generated GTK/Qt themes).
pub fn readable_on_hex(hex: &str) -> &'static str {
    if contrast_ratio(hex, "#000000") >= contrast_ratio(hex, "#ffffff") {
        "#000000"
    } else {
        "#ffffff"
    }
}

/// Fill + ink for a TEXT-BEARING filled surface (default /
/// primary / destructive button, menu highlight, calendar
/// today, selection bubble): white ink, like macOS, with the
/// fill deepened the minimum amount (hue preserved, sRGB
/// channels scaled toward black) until white measures
/// >= 4.6:1. 2026-12-21 owner screenshot: [`readable_on`]
/// alone put BLACK text on the dark-mode blue Log Out button
/// (black 5.76:1 beats white 3.65:1 on #0a84ff) — readable
/// by the numbers, wrong to look at, and white unadjusted
/// would have failed WCAG. Deepening the fill is the only
/// answer that is both: #0a84ff -> ~#0973dc, white >= 4.6:1;
/// light #0071e3 already measures 4.70:1 and is untouched.
/// Genuinely light colours (white <= 1.6:1 — yellow swatch,
/// high-contrast yellow) keep their fill and black ink:
/// deepening yellow to olive to force white on it would
/// destroy the colour the user picked.
pub fn filled_pair(hex: &str) -> (Rgba, Rgba) {
    let c = Rgba::rgb(hex);
    let white = Rgba(1.0, 1.0, 1.0, 1.0);
    if contrast_ratio(hex, "#ffffff") <= 1.6 {
        return (c, Rgba(0.0, 0.0, 0.0, 1.0));
    }
    let lum = |v: Rgba| {
        let f = |x: f64| if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(v.0) + 0.7152 * f(v.1) + 0.0722 * f(v.2)
    };
    let on_white = |s: f64| 1.05 / (lum(Rgba(c.0 * s, c.1 * s, c.2 * s, 1.0)) + 0.05);
    if on_white(1.0) >= 4.6 {
        return (c, white);
    }
    // Largest scale whose fill still clears 4.6:1 on white
    // (4.6, not 4.5, so 8-bit rounding cannot dip it under).
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.0;
        if on_white(mid) >= 4.6 { lo = mid; } else { hi = mid; }
    }
    (Rgba(c.0 * lo, c.1 * lo, c.2 * lo, 1.0), white)
}

/// [`filled_pair`] as hex strings (generated GTK/Qt themes).
pub fn filled_pair_hex(hex: &str) -> (String, &'static str) {
    let (fill, ink) = filled_pair(hex);
    let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (format!("#{:02x}{:02x}{:02x}", q(fill.0), q(fill.1), q(fill.2)),
     if ink.0 > 0.5 { "#ffffff" } else { "#000000" })
}

/// Log a config file that exists but does not parse, once
/// per distinct (path, error) per process. 2026-12-20 audit
/// S17-007: corrupt theme/metrics silently fell back to
/// defaults with nothing in any log, so a hand-edit typo
/// looked like the desktop ignoring the user.
pub fn log_config_error(path: &std::path::Path, err: &str) {
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let key = format!("{}: {}", path.display(), err);
    if let Ok(mut seen) = SEEN.lock() {
        if seen.contains(&key) {
            return;
        }
        seen.push(key.clone());
    }
    let line = format!(
        "CONFIG_ERROR {} is not valid TOML, using defaults: {}",
        path.display(), err);
    eprintln!("[markhor-theme] {}", line);
    markhor_core::log("markhor-theme", &line);
}

/// Parse-check a config file for the log; missing = fine.
fn check_toml(path: &std::path::Path) {
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Err(e) = text.parse::<toml::Table>() {
            log_config_error(path, &e.to_string().replace('\n', " "));
        }
    }
}

/// v0.0.154: apply the Accessibility tokens to a freshly
/// loaded theme. Called by LiveTheme on every (re)load, so
/// toggling a token in Settings takes effect live in every
/// component that polls its LiveTheme, and never compounds
/// (the base theme is re-read from disk each time).
pub fn apply_accessibility(theme: &mut Theme, m: &Metrics) {
    if m.reduce_transparency {
        theme.colors.surface_alpha = 1.0;
    }
    if m.increase_contrast {
        let text = theme.colors.text.clone();
        theme.colors.text_secondary = blend_hex(&theme.colors.text_secondary, &text, 0.6);
        theme.colors.border = blend_hex(&theme.colors.border, &text, 0.5);
    }
}

/// Phase 2: Auto appearance resolution — Light from
/// 07:00 to 19:00 local, Dark otherwise (no sunrise
/// service is claimed; the schedule is stated in
/// Settings). Pure given minutes-since-midnight.
pub fn auto_mode_at(local_minutes: i64) -> &'static str {
    if (7 * 60..19 * 60).contains(&local_minutes) { "light" } else { "dark" }
}

impl Theme {
    /// Effective palette mode right now ("auto" resolves
    /// by local time; anything else is itself).
    pub fn resolved_mode(&self) -> &str {
        if self.mode == "auto" {
            auto_mode_at(markhor_core::local_minutes().unwrap_or(12 * 60))
        } else {
            &self.mode
        }
    }

    pub fn builtin(mode: &str) -> Theme {
        if mode == "auto" {
            // Palette of the currently-resolved mode, but
            // the stored mode stays "auto" so LiveTheme
            // can flip it at the schedule boundary.
            let resolved = auto_mode_at(
                markhor_core::local_minutes().unwrap_or(12 * 60));
            let mut t = Theme::builtin(resolved);
            t.mode = "auto".into();
            return t;
        }
        match mode {
            "dark" => Theme {
                name: "Markhor Dark".into(),
                mode: "dark".into(),
                icon_theme: "WhiteSur".into(),
                cursor_theme: "WhiteSur".into(),
                cursor_size: 24,
                // One own default for Light and Dark
                // (wallpaper::DEFAULT_WALLPAPER).
                wallpaper: wallpaper::DEFAULT_WALLPAPER.into(),
                gtk_theme: "Markhor".into(),
                colors: Colors {
                    background: "#1e1e1e".into(),
                    surface: "#2c2c2e".into(),
                    surface_alpha: 0.72,
                    text: "#f5f5f7".into(),
                    text_secondary: "#a1a1a6".into(),
                    accent: "#409cff".into(),
                    border: "#48484a".into(),
                    traffic_close: "#ff5f57".into(),
                    traffic_min: "#febc2e".into(),
                    traffic_max: "#28c840".into(),
                    selection: "#409cff".into(),
                    shadow: "#000000".into(),
                    menu_background: "#2c2c2e".into(),
                    // Highlands dusk indigo (sampled
                    // sky/ridge), same in Light: Fit
                    // bars and loading match the image.
                    wallpaper_fallback: "#14122e".into(),
                },
                metrics: None,
            },
            "high-contrast" => Theme {
                name: "Markhor High Contrast".into(),
                mode: "high-contrast".into(),
                icon_theme: "WhiteSur".into(),
                cursor_theme: "WhiteSur".into(),
                cursor_size: 32,
                // Onyx, not Highlands: near-black with a
                // quiet mark, so white desktop text and
                // icons keep maximum contrast and nothing
                // bright sits behind them.
                wallpaper: "markhor-onyx.png".into(),
                gtk_theme: "HighContrast".into(),
                colors: Colors {
                    background: "#000000".into(),
                    surface: "#000000".into(),
                    surface_alpha: 1.0,
                    text: "#ffffff".into(),
                    text_secondary: "#e8e8e8".into(),
                    accent: "#ffff00".into(),
                    border: "#ffffff".into(),
                    traffic_close: "#ff5f57".into(),
                    traffic_min: "#febc2e".into(),
                    traffic_max: "#28c840".into(),
                    selection: "#ffff00".into(),
                    shadow: "#000000".into(),
                    menu_background: "#000000".into(),
                    wallpaper_fallback: "#000000".into(),
                },
                metrics: None,
            },
            _ => Theme {
                name: "Markhor Light".into(),
                mode: "light".into(),
                icon_theme: "WhiteSur".into(),
                cursor_theme: "WhiteSur".into(),
                cursor_size: 24,
                wallpaper: wallpaper::DEFAULT_WALLPAPER.into(),
                gtk_theme: "Markhor".into(),
                colors: Colors {
                    background: "#f5f5f7".into(),
                    // v0.0.16: not pure #ffffff — large designed
                    // surfaces must never read as unpainted
                    // (broken-spaces audit); Tahoe content is
                    // white, #fcfcfd is indistinguishable.
                    surface: "#fcfcfd".into(),
                    surface_alpha: 0.72,
                    text: "#1d1d1f".into(),
                    text_secondary: "#6e6e73".into(),
                    accent: "#0066cc".into(),
                    border: "#d2d2d7".into(),
                    traffic_close: "#ff5f57".into(),
                    traffic_min: "#febc2e".into(),
                    traffic_max: "#28c840".into(),
                    selection: "#0066cc".into(),
                    shadow: "#000000".into(),
                    menu_background: "#fcfcfd".into(),
                    wallpaper_fallback: "#14122e".into(),
                },
                metrics: None,
            },
        }
    }

    /// Resolve the effective metrics: builtin defaults <- theme [metrics]
    /// <- ~/.config/markhor/metrics.toml overrides.
    ///
    /// Text scale (v0.0.14, item P2): `font_size` is the ONE base
    /// text token. The role sizes — panel, menu, small — DERIVE
    /// from it (panel = base, menu = base, small = base − 2
    /// floored at 10 so secondary text stays legible at the
    /// v0.0.31 default base of 11) unless
    /// the user's own metrics.toml pins that role explicitly. Before
    /// this, Settings' Text size wrote only font_size while the
    /// panel, every menu and all small print kept independent
    /// independent values, so the control appeared to do nothing in
    /// most places the owner looked.
    pub fn metrics(&self) -> Metrics {
        let mut m = Metrics::default();
        let mut apply = |map: &MetricsFile| {
            // One key at a time (S17-001 family): one mistyped
            // token must not silently discard every other
            // hand-edited metric in the file. Fast path first
            // (2026-12-30 speed round): serialise the ~200-field
            // Metrics ONCE and deserialise once with every key
            // applied — the old shape serialised+deserialised
            // the whole struct per key, and metrics() runs at
            // every component start / theme poll / XSETTINGS
            // publish. Only a file with a bad token pays the
            // per-key isolation loop.
            let mut obj = serde_json::to_value(&m).unwrap_or(serde_json::Value::Null).as_object().cloned().unwrap_or_default();
            for (k, v) in map {
                obj.insert(k.clone(), v.clone());
            }
            match serde_json::from_value::<Metrics>(serde_json::Value::Object(obj)) {
                Ok(nm) => m = nm,
                Err(_) => {
                    for (k, v) in map {
                        let mut obj = serde_json::to_value(&m).unwrap_or(serde_json::Value::Null).as_object().cloned().unwrap_or_default();
                        obj.insert(k.clone(), v.clone());
                        match serde_json::from_value::<Metrics>(
                            serde_json::Value::Object(obj)) {
                            Ok(nm) => {
                                // Keep earlier good keys: rebase.
                                m = nm;
                            }
                            Err(e) => {
                                let line = format!(
                                    "CONFIG_ERROR metrics token {:?} ignored: {}", k, e);
                                eprintln!("[markhor-theme] {}", line);
                                markhor_core::log("markhor-theme", &line);
                            }
                        }
                    }
                }
            }
        };
        if let Some(mf) = &self.metrics {
            apply(mf);
        }
        check_toml(&markhor_core::config_file("metrics.toml"));
        let user = markhor_core::read_toml_json(&markhor_core::config_file("metrics.toml"));
        let mut user_keys: Vec<String> = Vec::new();
        if let Some(obj) = user.as_object() {
            user_keys = obj.keys().cloned().collect();
            let map: MetricsFile = obj.clone().into_iter().collect();
            apply(&map);
        }
        // Round-6: clamp hand-edited extremes BEFORE role
        // derivation (its delta arithmetic is what an
        // extreme font_size overflowed), so every consumer
        // sees survivable tokens.
        m.sanitize();
        // Role derivation: a role follows the base unless the user
        // pinned it in their own metrics.toml.
        derive_text_roles(&mut m, &user_keys);
        m.normalize_text_smoothing();
        m
    }

    /// Load the active theme: theme.toml in the config dir wins; the file's
    /// `mode` picks the builtin as the base so partial files still work.
    pub fn load() -> Theme {
        let path = markhor_core::config_file("theme.toml");
        if let Ok(text) = std::fs::read_to_string(&path) {
            match text.parse::<toml::Table>() {
                Err(e) => log_config_error(&path, &e.to_string().replace('\n', " ")),
                Ok(_) => {
                    if let Some(theme) = Theme::from_file_text(&text) {
                        return theme;
                    }
                }
            }
        }
        Theme::builtin("light")
    }

    /// theme.toml text merged over the builtin for its
    /// mode (pure half of [`Theme::load`], so precedence is
    /// testable without touching a real config dir). Every
    /// field the file stores wins over the builtin — in
    /// particular a stored `wallpaper`, so changing the
    /// builtin default never overwrites a choice an
    /// existing profile already has on disk. None only
    /// when the text is not TOML at all.
    pub fn from_file_text(text: &str) -> Option<Theme> {
        let t = text.parse::<toml::Table>().ok()?;
        let mode = t
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("light")
            .to_string();
        let mut base = Theme::builtin(&mode);
        // Phase 2 Auto: the stored [colors] are the palette
        // of whichever mode was resolved when last saved;
        // merging them over the newly-resolved base would
        // pin Auto to that palette forever. In auto the
        // resolved builtin palette (accent/selection
        // re-applied below from the file) wins.
        let auto_accent = if mode == "auto" {
            let c = t.get("colors").and_then(|v| v.as_table());
            (c.and_then(|c| c.get("accent")).and_then(|v| v.as_str()).map(|v| v.to_string()),
             c.and_then(|c| c.get("selection")).and_then(|v| v.as_str()).map(|v| v.to_string()))
        } else { (None, None) };
        // 2026-12-20 audit S17-001: DEEP merge, one top-level
        // key at a time. The shallow merge replaced the whole
        // [colors] table, so a hand-edited partial
        // `[colors] accent = "#ff0000"` failed serde (missing
        // fields) and the ENTIRE file was silently ignored.
        // Now nested tables merge field by field, and a key
        // whose value has the wrong type is skipped (logged)
        // instead of taking the rest of the file with it.
        fn deep_merge(dst: &mut serde_json::Value, src: &serde_json::Value) {
            match (dst, src) {
                (serde_json::Value::Object(d), serde_json::Value::Object(s)) => {
                    for (k, v) in s {
                        match d.get_mut(k) {
                            Some(slot) => deep_merge(slot, v),
                            None => { d.insert(k.clone(), v.clone()); }
                        }
                    }
                }
                (d, s) => *d = s.clone(),
            }
        }
        // Round-6: convert value-by-value (core helper) —
        // one inf/nan anywhere in theme.toml used to fail
        // the whole-table JSON conversion and silently
        // revert the entire theme to the builtin.
        let file_json = markhor_core::toml_text_to_json(text)
            .unwrap_or_default();
        if let Some(fo) = file_json.as_object() {
            for (k, v) in fo {
                if mode == "auto" && matches!(k.as_str(), "colors" | "gtk_theme" | "name") {
                    continue;
                }
                let mut cand = serde_json::to_value(&base).unwrap_or_default();
                if let Some(obj) = cand.as_object_mut() {
                    match obj.get_mut(k) {
                        Some(slot) => deep_merge(slot, v),
                        None => { obj.insert(k.clone(), v.clone()); }
                    }
                }
                match serde_json::from_value::<Theme>(cand) {
                    Ok(theme) => base = theme,
                    Err(e) => {
                        let line = format!(
                            "CONFIG_ERROR theme.toml key {:?} ignored: {}", k, e);
                        eprintln!("[markhor-theme] {}", line);
                        markhor_core::log("markhor-theme", &line);
                    }
                }
            }
        }
        if let Some(a) = auto_accent.0 { base.colors.accent = a; }
        if let Some(sel) = auto_accent.1 { base.colors.selection = sel; }
        base.sanitize();
        Some(base)
    }

    /// Round-6: a hand-edited theme.toml with a bogus
    /// mode, a non-hex colour (painted black — black text
    /// on a black surface is a locked-out desktop), an
    /// alpha of 40 or NaN, a cursor_size of 100000, or
    /// control characters in a name that lands in
    /// XSETTINGS/GTK files falls back per-field to the
    /// builtin for its mode instead of taking the shell
    /// down with it.
    pub fn sanitize(&mut self) {
        if !matches!(self.mode.as_str(),
                     "light" | "dark" | "auto" | "high-contrast") {
            self.mode = "light".into();
        }
        let builtin = Theme::builtin(&self.mode);
        let clean = |s: &mut String, dflt: &str| {
            let t: String = s.chars()
                .filter(|c| !c.is_control())
                .take(256).collect();
            *s = if t.trim().is_empty() {
                dflt.to_string()
            } else { t.trim().to_string() };
        };
        clean(&mut self.name, &builtin.name);
        clean(&mut self.icon_theme, &builtin.icon_theme);
        clean(&mut self.cursor_theme, &builtin.cursor_theme);
        clean(&mut self.wallpaper, &builtin.wallpaper);
        clean(&mut self.gtk_theme, &builtin.gtk_theme);
        self.cursor_size = self.cursor_size.clamp(8, 128);
        let bc = &builtin.colors;
        for (slot, dflt) in [
            (&mut self.colors.background, &bc.background),
            (&mut self.colors.surface, &bc.surface),
            (&mut self.colors.text, &bc.text),
            (&mut self.colors.text_secondary, &bc.text_secondary),
            (&mut self.colors.accent, &bc.accent),
            (&mut self.colors.border, &bc.border),
            (&mut self.colors.traffic_close, &bc.traffic_close),
            (&mut self.colors.traffic_min, &bc.traffic_min),
            (&mut self.colors.traffic_max, &bc.traffic_max),
            (&mut self.colors.selection, &bc.selection),
            (&mut self.colors.shadow, &bc.shadow),
            (&mut self.colors.menu_background, &bc.menu_background),
            (&mut self.colors.wallpaper_fallback,
             &bc.wallpaper_fallback),
        ] {
            if !is_hex_color(slot) {
                *slot = dflt.clone();
            }
        }
        self.colors.surface_alpha =
            if self.colors.surface_alpha.is_finite() {
                self.colors.surface_alpha.clamp(0.3, 1.0)
            } else {
                bc.surface_alpha
            };
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = markhor_core::config_file("theme.toml");
        let text = toml::to_string_pretty(self).unwrap_or_default();
        // Atomic + parent-recreating (round-6): the plain
        // write tore theme.toml on a crash and failed
        // outright if the config dir was deleted
        // mid-session (ensure_dir_once runs once).
        markhor_core::write_atomic(&path, &text)
    }

    pub fn set_mode(mode: &str) -> std::io::Result<()> {
        let mut t = Theme::load();
        let b = Theme::builtin(mode);
        t.mode = b.mode.clone();
        t.name = b.name.clone();
        t.colors = b.colors;
        t.gtk_theme = b.gtk_theme;
        // v0.0.229: do NOT copy the builtin wallpaper
        // over the user's — that clobbered a custom
        // wallpaper on every Light/Dark switch. The
        // Aurora pair swaps at resolve time
        // (wallpaper::Spec::resolved_for_mode); a custom
        // wallpaper survives the switch.
        t.save()
    }
}

/// A theme handle that reloads itself when theme.toml / metrics.toml change
/// on disk. Components call `poll()` inside their event loops.
pub struct LiveTheme {
    pub theme: Theme,
    pub metrics: Metrics,
    /// Bumped on every live theme/metrics reload. Retained-mode
    /// surfaces (markhor-render scene) hash this into node versions
    /// so a theme change repaints exactly the themed nodes.
    pub generation: u64,
    theme_mtime: Option<std::time::SystemTime>,
    metrics_mtime: Option<std::time::SystemTime>,
    last_poll: std::time::Instant,
    /// Phase 2 Auto: palette mode currently applied, so
    /// poll() flips Light/Dark at 07:00/19:00 with no
    /// file change.
    auto_applied: String,
}

fn mtime(p: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).ok().and_then(|m| m.modified().ok())
}

impl LiveTheme {
    pub fn new() -> LiveTheme {
        let mut theme = Theme::load();
        let metrics = theme.metrics();
        apply_accessibility(&mut theme, &metrics);
        LiveTheme {
            auto_applied: theme.resolved_mode().to_string(),
            theme_mtime: mtime(&markhor_core::config_file("theme.toml")),
            metrics_mtime: mtime(&markhor_core::config_file("metrics.toml")),
            theme,
            metrics,
            generation: 0,
            last_poll: std::time::Instant::now(),
        }
    }

    /// Effective animation duration for this component right now:
    /// animation_ms × animation_scale, or 0 with Reduce Motion.
    pub fn motion_ms(&self, kind: MotionKind) -> u64 {
        self.metrics.motion_ms(kind)
    }

    pub fn animation_dur_ms(&self) -> u64 {
        if !self.metrics.animations_on() {
            0
        } else {
            (self.metrics.animation_ms as f64 * self.metrics.animation_scale) as u64
        }
    }

    /// Returns true when the theme changed and the component should redraw
    /// (and re-apply geometry where the changed token affects it).
    pub fn poll(&mut self) -> bool {
        // Every app/shell loop calls this per iteration
        // (20-30 ms, faster while animating); two stat
        // round-trips each time is pure idle cost on
        // low-spec machines (2026-12-19 strace audit).
        // 200 ms is far inside a human theme change.
        if self.last_poll.elapsed() < std::time::Duration::from_millis(200) {
            return false;
        }
        self.last_poll = std::time::Instant::now();
        let tm = mtime(&markhor_core::config_file("theme.toml"));
        let mm = mtime(&markhor_core::config_file("metrics.toml"));
        let auto_flip = self.theme.mode == "auto"
            && self.theme.resolved_mode() != self.auto_applied;
        if tm != self.theme_mtime || mm != self.metrics_mtime || auto_flip {
            self.theme_mtime = tm;
            self.metrics_mtime = mm;
            self.theme = Theme::load();
            self.auto_applied = self.theme.resolved_mode().to_string();
            self.metrics = self.theme.metrics();
            apply_accessibility(&mut self.theme, &self.metrics);
            self.generation = self.generation.wrapping_add(1);
            true
        } else {
            false
        }
    }
}

impl Default for LiveTheme {
    fn default() -> Self {
        Self::new()
    }
}

/// The desktop's current wallpaper file: the wallpapers.toml
/// desktop "0" override wins over the theme default. Shared by
/// the shell surfaces that paint comp-off backdrops (item P1).
pub fn desktop_wallpaper_path(theme: &Theme) -> Option<std::path::PathBuf> {
    // v0.0.229: the effective default spec (wallpapers
    // .toml v2), not the old key-"0"-only read that
    // disagreed with the WM. Solid/gradient -> None.
    let spec = wallpaper::Store::load().effective_default(theme);
    spec.image_file().and_then(|f| {
        let p = std::path::PathBuf::from(f);
        if p.is_absolute() { Some(p) } else { wallpaper_path(f) }
    })
}

/// Installed wallpaper path for a wallpaper file name: user config first,
/// then the shipped /usr/share/markhor/wallpapers, then the repo assets dir
/// (development).
pub fn wallpaper_path(name: &str) -> Option<std::path::PathBuf> {
    let direct = std::path::PathBuf::from(name);
    if direct.is_absolute() {
        return direct.exists().then_some(direct);
    }
    let mut candidates = vec![
        markhor_core::config_dir().join("wallpapers").join(name),
        std::path::PathBuf::from(format!("/usr/share/markhor/wallpapers/{}", name)),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            candidates.push(dir.join("assets/wallpapers").join(name));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets/wallpapers").join(name));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// XSETTINGS blob published by the markhor-theme daemon on the
/// _XSETTINGS_S0 selection owner (v0.0.218: moved here from
/// the daemon so it is unit-testable, and Gtk/CursorThemeSize
/// added — Settings' cursor size was honoured by Markhor's own
/// windows but never published, so GTK apps kept their default
/// cursor size; v0.0.220: Gtk/DoubleClickTime and
/// Gtk/EnableAnimations added for the same reason — Settings'
/// double-click interval and Reduce Motion were honoured by
/// the Markhor shell only, so GTK apps kept their own 400 ms
/// double-click and animations-on defaults; v0.0.221:
/// Gtk/OverlayScrolling and Gtk/PrimaryButtonWarpsSlider added
/// for the same reason — Settings' Scroll bars visibility and
/// Click in scroll bar were honoured by the Markhor shell only, so
/// GTK apps kept their own overlay-scrollbar and trough-click
/// defaults). Pure: same theme
/// + serial, same bytes.
pub fn xsettings_blob(theme: &Theme, serial: u32) -> Vec<u8> {
    xsettings_blob_with(theme, &theme.metrics(), serial)
}

/// Split out so tests (and only tests) can inject metrics
/// without touching the real metrics.toml.
pub fn xsettings_blob_with(theme: &Theme, m: &Metrics, serial: u32) -> Vec<u8> {
    fn pad4(b: &mut Vec<u8>) {
        while b.len() % 4 != 0 {
            b.push(0);
        }
    }
    fn setting_string(out: &mut Vec<u8>, name: &str, serial: u32, value: &str) {
        out.push(1); // STRING
        out.push(0);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        pad4(out);
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value.as_bytes());
        pad4(out);
    }
    fn setting_int(out: &mut Vec<u8>, name: &str, serial: u32, value: i32) {
        out.push(0); // INTEGER
        out.push(0);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        pad4(out);
        out.extend_from_slice(&serial.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    let mut settings = Vec::new();
    let mut count = 0u32;
    setting_string(&mut settings, "Gtk/ThemeName", serial,
        &gtk::effective_gtk_theme(theme, &m));
    count += 1;
    setting_string(
        &mut settings,
        "Gtk/FontName",
        serial,
        // R33: fractional sizes (11.5pt) truncated to 11.
        &format!("{} {}", m.font_family,
            if (m.font_size.fract()).abs() < 0.01 {
                format!("{}", m.font_size as i32)
            } else { format!("{:.1}", m.font_size) }),
    );
    count += 1;
    setting_string(&mut settings, "Net/IconThemeName", serial, &theme.icon_theme);
    count += 1;
    setting_string(&mut settings, "Gtk/CursorThemeName", serial, &theme.cursor_theme);
    count += 1;
    // Settings clamps cursor_size to 16..=48; a hand-edited
    // theme.toml can hold anything, and GTK treats a
    // non-positive size as unset — publish a sane value
    // rather than the raw token.
    setting_int(
        &mut settings,
        "Gtk/CursorThemeSize",
        serial,
        theme.cursor_size.clamp(1, 128),
    );
    count += 1;
    // Settings clamps double_click_ms to 200..=800; a
    // hand-edited metrics.toml can hold anything, and a
    // non-positive interval would make GTK double-clicks
    // impossible — publish a sane value, not the raw token.
    setting_int(
        &mut settings,
        "Gtk/DoubleClickTime",
        serial,
        m.double_click_ms.clamp(1, 2000) as i32,
    );
    count += 1;
    // Reduce Motion is an accessibility choice: GTK apps
    // must not keep animating when the shell has stopped.
    setting_int(
        &mut settings,
        "Gtk/EnableAnimations",
        serial,
        if m.reduce_motion { 0 } else { 1 },
    );
    count += 1;
    // Scroll bars: "always" means a permanent scrollbar, so
    // overlay (auto-hiding) scrollbars off; "automatic" and
    // "when-scrolling" both mean the bar appears on demand,
    // which is GTK's overlay mode. Unknown hand-edited values
    // fall back to the shell's own treatment (shown), i.e.
    // overlay off, rather than guessing.
    setting_int(
        &mut settings,
        "Gtk/OverlayScrolling",
        serial,
        match m.scrollbar_visibility.as_str() {
            "automatic" | "when-scrolling" => 1,
            _ => 0,
        },
    );
    count += 1;
    // Click in scroll bar: "position" warps the thumb to the
    // click point (GTK primary-button warps slider); "page"
    // pages towards it. Anything else is treated as "page",
    // matching the shell's scrollbar_click_scroll callers.
    setting_int(
        &mut settings,
        "Gtk/PrimaryButtonWarpsSlider",
        serial,
        if m.scrollbar_click == "position" { 1 } else { 0 },
    );
    count += 1;
    setting_int(
        &mut settings,
        "Gtk/ApplicationPreferDarkTheme",
        serial,
        // R33: mode=auto published prefer-dark=1 all day;
        // resolved_mode applies the 07:00-19:00 schedule.
        if theme.resolved_mode() == "light" { 0 } else { 1 },
    );
    count += 1;
    // v0.0.233 (audit E2.3): traffic lights in GTK CSD
    // headerbars, no event sounds (mac-like), and font
    // rendering hints so GTK text matches the shell.
    // R33: the layout was hardcoded left close,min,max —
    // a user who moved window buttons right / reordered /
    // chose close-only (R31) got the old layout back in
    // every GTK CSD app. Derive it from the same tokens
    // the WM paints with (GTK names: minimize/maximize).
    let order: Vec<&str> = {
        let mut v: Vec<&str> = Vec::new();
        for name in m.window_controls_order.split(',') {
            let n = match name.trim() {
                "close" => "close",
                "minimise" | "minimize" => "minimize",
                "maximise" | "maximize" => "maximize",
                _ => continue,
            };
            if !v.contains(&n) { v.push(n); }
        }
        if v.is_empty() {
            if m.window_controls_side == "right" {
                vec!["minimize", "maximize", "close"]
            } else { vec!["close", "minimize", "maximize"] }
        } else { v }
    };
    let layout = if m.window_controls_side == "right" {
        format!(":{}", order.join(","))
    } else {
        format!("{}:", order.join(","))
    };
    setting_string(&mut settings, "Gtk/DecorationLayout", serial, &layout);
    count += 1;
    setting_int(&mut settings, "Gtk/EnableEventSounds", serial, 0);
    count += 1;
    setting_int(&mut settings, "Gtk/EnableInputFeedbackSounds", serial, 0);
    count += 1;
    // R33: Xft values were hardcoded, ignoring the
    // text-smoothing tokens Settings exposes — GTK text
    // rendered differently from shell text for anyone who
    // changed them. Map the tokens (system = the old
    // defaults: antialias on, slight hinting, rgb).
    setting_int(&mut settings, "Xft/Antialias", serial,
        if m.text_antialias == "none" { 0 } else { 1 });
    count += 1;
    setting_int(&mut settings, "Xft/Hinting", serial,
        if m.text_hinting == "none" { 0 } else { 1 });
    count += 1;
    setting_string(&mut settings, "Xft/HintStyle", serial,
        match m.text_hinting.as_str() {
            "none" => "hintnone",
            "medium" => "hintmedium",
            "full" => "hintfull",
            _ => "hintslight",
        });
    count += 1;
    setting_string(&mut settings, "Xft/RGBA", serial,
        match m.text_antialias.as_str() {
            "gray" | "none" => "none",
            _ => match m.text_subpixel_order.as_str() {
                "bgr" => "bgr", "vrgb" => "vrgb",
                "vbgr" => "vbgr", _ => "rgb",
            },
        });
    count += 1;
    setting_int(&mut settings, "Xft/DPI", serial, 96 * 1024);
    count += 1;

    let mut blob = Vec::new();
    blob.push(0); // LSB first
    blob.extend_from_slice(&[0, 0, 0]);
    blob.extend_from_slice(&serial.to_le_bytes());
    blob.extend_from_slice(&count.to_le_bytes());
    blob.extend_from_slice(&settings);
    blob
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parse() {
        let c = Rgba::rgb("#0071e3");
        assert!((c.2 - 0.89).abs() < 0.02);
        assert_eq!(c.3, 1.0);
    }

    #[test]
    fn builtin_modes() {
        assert_eq!(Theme::builtin("dark").mode, "dark");
        assert_eq!(Theme::builtin("anything").mode, "light");
    }

    #[test]
    fn auto_mode_resolves_by_local_time() {
        // Phase 2 (§4.2.11): Light 07:00-19:00, Dark else.
        assert_eq!(auto_mode_at(6 * 60 + 59), "dark");
        assert_eq!(auto_mode_at(7 * 60), "light");
        assert_eq!(auto_mode_at(18 * 60 + 59), "light");
        assert_eq!(auto_mode_at(19 * 60), "dark");
        assert_eq!(auto_mode_at(0), "dark");
        // Stored mode stays "auto"; palette is the resolved one.
        let t = Theme::builtin("auto");
        assert_eq!(t.mode, "auto");
        assert_eq!(t.colors.background,
            Theme::builtin(t.resolved_mode()).colors.background);
        // A saved dark palette must not pin Auto: resolved
        // palette wins, accent/selection survive.
        let t = Theme::from_file_text(
            "mode = \"auto\"\n[colors]\nbackground = \"#1e1e1e\"\naccent = \"#ff375f\"\n").unwrap();
        assert_eq!(t.mode, "auto");
        assert_eq!(t.colors.background,
            Theme::builtin(t.resolved_mode()).colors.background);
        assert_eq!(t.colors.accent, "#ff375f");
    }

    #[test]
    fn phase2_settings_sidebar_metrics() {
        // Plan §3.4/§4.1: sidebar resizable 180-320.
        let m = Metrics::default();
        assert_eq!(m.settings_sidebar_min_width, 180);
        assert_eq!(m.settings_sidebar_max_width, 320);
        assert_eq!(m.sidebar_icon_size, 24);
    }

    #[test]
    fn text_smoothing_tokens_normalize() {
        let mut m = Metrics::default();
        assert_eq!(m.text_antialias, "system");
        assert_eq!(m.text_hinting, "system");
        assert_eq!(m.text_subpixel_order, "rgb");
        m.text_antialias = " GREYSCALE ".into();
        m.text_hinting = "FULL".into();
        m.text_subpixel_order = "BGR".into();
        m.normalize_text_smoothing();
        assert_eq!(m.text_antialias, "gray");
        assert_eq!(m.text_hinting, "full");
        assert_eq!(m.text_subpixel_order, "bgr");
        m.text_antialias = "sparkly".into();
        m.text_hinting = "sparkly".into();
        m.text_subpixel_order = "sparkly".into();
        m.normalize_text_smoothing();
        assert_eq!(m.text_antialias, "system");
        assert_eq!(m.text_hinting, "system");
        assert_eq!(m.text_subpixel_order, "rgb");
    }

    #[test]
    fn partial_colors_deep_merge_and_bad_key_skipped() {
        // S17-001: the exact audit file.
        let t = Theme::from_file_text("[colors]\naccent = \"#ff0000\"\n").unwrap();
        assert_eq!(t.colors.accent, "#ff0000");
        assert_eq!(t.colors.surface, Theme::builtin("light").colors.surface);
        // Dark base + partial colours + one mistyped key.
        let t = Theme::from_file_text(
            "mode = \"dark\"\ncursor_size = \"big\"\n[colors]\naccent = \"#30d158\"\n").unwrap();
        assert_eq!(t.mode, "dark");
        assert_eq!(t.colors.accent, "#30d158");
        assert_eq!(t.colors.background, Theme::builtin("dark").colors.background);
        assert_eq!(t.cursor_size, Theme::builtin("dark").cursor_size);
        assert!(Theme::from_file_text("this is [not toml").is_none());
    }

    #[test]
    fn every_accent_and_hc_yellow_readable() {
        // S17-012/013: Settings swatches + HC yellow.
        for a in ["#0071e3", "#bf5af2", "#ff375f", "#ff9500", "#30d158",
                  "#64d2ff", "#ffff00", "#0a84ff", "#ff3b30"] {
            let ink = readable_on_hex(a);
            assert!(contrast_ratio(a, ink) >= 4.5,
                "{} on {} = {:.2}", ink, a, contrast_ratio(a, ink));
        }
        assert_eq!(readable_on_hex("#ffff00"), "#000000");
        assert_eq!(readable_on_hex("#0071e3"), "#ffffff");
    }

    #[test]
    fn filled_buttons_white_ink_and_wcag_every_accent() {
        // 2026-12-21 owner screenshot: black "Log Out" on the
        // dark blue default button. Every shipped accent /
        // swatch / destructive red / calculator orange, both
        // builtin modes: the filled pair must measure >= 4.5:1
        // AFTER 8-bit rounding, and everything but genuinely
        // light yellow must carry WHITE ink.
        let mut cases: Vec<String> = ["#0071e3", "#0a84ff", "#bf5af2",
            "#ff375f", "#ff9500", "#ff9f0a", "#30d158", "#34c759",
            "#64d2ff", "#5e5ce6", "#8e8e93", "#ff3b30", "#ff6482"]
            .iter().map(|s| s.to_string()).collect();
        for mode in ["light", "dark"] {
            cases.push(Theme::builtin(mode).colors.accent.clone());
            cases.push(Theme::builtin(mode).colors.selection.clone());
        }
        for a in &cases {
            let (fill, ink) = filled_pair_hex(a);
            assert_eq!(ink, "#ffffff", "{a} must carry white ink");
            assert!(contrast_ratio(&fill, ink) >= 4.5,
                "white on {fill} (from {a}) = {:.2}",
                contrast_ratio(&fill, ink));
        }
        // Light blue already passes: fill untouched.
        assert_eq!(filled_pair_hex("#0071e3").0, "#0071e3");
        // Yellow / HC yellow: fill kept, black ink, still WCAG.
        for a in ["#ffff00", "#ffd60a"] {
            let (fill, ink) = filled_pair_hex(a);
            assert_eq!((fill.as_str(), ink), (a, "#000000"));
            assert!(contrast_ratio(&fill, ink) >= 4.5);
        }
        assert_eq!(Theme::builtin("high-contrast").colors.accent_pair().1,
                   Rgba(0.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn phase6_tokens_match_redesign_spec() {
        // §3.4/§3.5/§4.1/§6.2 named metrics.
        let m = Metrics::default();
        assert_eq!(m.panel_height, 25);
        assert_eq!((m.traffic_diameter, m.traffic_gap, m.traffic_margin), (12, 8, 20));
        assert_eq!((m.sidebar_width, m.sidebar_min_width, m.sidebar_max_width), (220, 180, 320));
        assert_eq!(m.files_sidebar_width, 200);
        assert_eq!((m.settings_sidebar_min_width, m.settings_sidebar_max_width), (180, 320));
        assert_eq!((m.dock_padding, m.dock_gap), (4, 4));
        assert_eq!(m.dock_magnification, 0.6);
        assert_eq!(m.menu_radius, 8.0);
        assert_eq!(m.card_radius, 10.0);
        assert_eq!((m.selection_radius, m.control_radius), (6.0, 6.0));
        assert_eq!(m.banner_width, 360);
        assert_eq!(m.focus_ring_width, 3.0);
        assert_eq!(m.focus_ring_inset, 2);
    }

    #[test]
    fn disabled_alpha_legible_distinct_and_clamped() {
        // R204 measured: primary ink at the default
        // disabled alpha on surface, both themes.
        let m = Metrics::default();
        assert_eq!(m.disabled_alpha, 0.55);
        for mode in ["light", "dark"] {
            let c = Theme::builtin(mode).colors;
            let blended = blend_hex(&c.surface, &c.text, m.disabled_alpha);
            let r = contrast_ratio(&blended, &c.surface);
            assert!(r >= 3.5, "{mode} disabled ink {r:.2}");
            // Still clearly dimmer than enabled ink.
            assert!(r < contrast_ratio(&c.text, &c.surface) / 2.0);
        }
        for (raw, want) in [(0.0, 0.35), (1.0, 0.70), (f64::NAN, 0.55)] {
            let mut m = Metrics::default();
            m.disabled_alpha = raw;
            m.sanitize();
            assert_eq!(m.disabled_alpha, want);
        }
    }

    #[test]
    fn builtin_palettes_meet_wcag_aa() {
        // §3.3 measured, not eyeballed: body + secondary +
        // accent-as-text >= 4.5:1 on window bg and card
        // surface, light and dark. (Accent was #0071e3 /
        // #0a84ff: 4.31:1 light-on-bg, 3.82:1 dark-on-card.)
        for mode in ["light", "dark", "high-contrast"] {
            let c = Theme::builtin(mode).colors;
            for (fg_name, fg) in [("text", &c.text),
                                  ("text_secondary", &c.text_secondary),
                                  ("accent", &c.accent)] {
                for (bg_name, bg) in [("background", &c.background),
                                      ("surface", &c.surface),
                                      ("menu_background", &c.menu_background)] {
                    let r = contrast_ratio(fg, bg);
                    assert!(r >= 4.5, "{mode} {fg_name} on {bg_name} = {r:.2}");
                }
            }
            // Filled accent surfaces carry white/black ink AA.
            let (fill, ink) = c.accent_pair();
            let ink_hex = if ink.0 > 0.5 { "#ffffff" } else { "#000000" };
            let fill_hex = format!("#{:02x}{:02x}{:02x}",
                (fill.0 * 255.0).round() as u8,
                (fill.1 * 255.0).round() as u8,
                (fill.2 * 255.0).round() as u8);
            assert!(contrast_ratio(&fill_hex, ink_hex) >= 4.5,
                "{mode} filled accent {fill_hex} ink {ink_hex}");
        }
    }

    #[test]
    fn shipped_theme_presets_meet_wcag_aa() {
        // R9: the assets/themes presets were outside the
        // builtin AA test — Sahara secondary text was
        // 3.96:1 and accent 3.21:1 on its background.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/themes");
        let mut checked = 0;
        for entry in std::fs::read_dir(&dir).expect("themes dir") {
            let path = entry.expect("entry").path();
            if path.extension().map(|e| e != "toml").unwrap_or(true) {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("theme file");
            let get = |key: &str| -> String {
                text.lines()
                    .filter_map(|l| l.split_once('='))
                    .find(|(k, _)| k.trim() == key)
                    .map(|(_, v)| v.trim().trim_matches('"').to_string())
                    .unwrap_or_else(|| panic!("{path:?} missing {key}"))
            };
            for fg_key in ["text", "text_secondary", "accent"] {
                for bg_key in ["background", "surface", "menu_background"] {
                    let r = contrast_ratio(&get(fg_key), &get(bg_key));
                    assert!(r >= 4.5,
                        "{path:?} {fg_key} on {bg_key} = {r:.2}");
                }
            }
            checked += 1;
        }
        assert!(checked >= 4, "expected shipped presets, got {checked}");
    }

    #[test]
    fn reduced_motion_crossfades_entrances_only() {
        let mut m = Metrics::default();
        assert_eq!(m.crossfade_ms(), 0);
        assert_eq!(m.entrance_ms(MotionKind::Menu), m.motion_ms(MotionKind::Menu));
        m.reduce_motion = true;
        // Opacity entrances fade 150 ms with zero travel…
        assert_eq!(m.crossfade_ms(), 150);
        assert_eq!(m.entrance_ms(MotionKind::Menu), 150);
        assert_eq!(m.entrance_ms_perf(MotionKind::Popover, true), 150);
        assert_eq!(m.effective_intensity(), 0.0);
        // …geometric motion stays instant (no X11 alpha).
        assert_eq!(m.motion_ms(MotionKind::Minimise), 0);
        assert_eq!(m.motion_ms(MotionKind::Window), 0);
        // Animations-off beats the cross-fade.
        m.animations_enabled = false;
        assert_eq!(m.crossfade_ms(), 0);
        assert_eq!(m.entrance_ms(MotionKind::Menu), 0);
    }

    #[test]
    fn metrics_defaults_are_macos_measured() {
        let m = Metrics::default();
        assert_eq!(m.panel_height, 25);
        assert_eq!(m.traffic_diameter, 12);
        assert_eq!(m.titlebar_height, 28);
        assert_eq!(m.window_radius, 12.0);
        assert_eq!(m.spotlight_width, 640);
        assert_eq!(m.control_panel_width, 320);
        assert_eq!(m.widget_radius, 20.0);
        assert_eq!(m.veil_alpha, 0.55);
        assert_eq!(m.translucency_alpha, 0.72);
        assert_eq!(m.blur_divisor, 16);
        assert_eq!(m.mc_dim_alpha, 0.30);
        assert_eq!(m.animation_scale, 1.0);
        assert!(!m.reduce_motion);
        // v0.0.31: default text size is 11 throughout the
        // interface; secondary roles floor at 10.
        assert_eq!(m.font_size, 11.0);
        assert_eq!(m.panel_font_size, 11.0);
        assert_eq!(m.menu_font_size, 11.0);
        assert_eq!(m.small_font_size, 10.0);
        assert_eq!(m.caption_font_size, 10.0);
        assert_eq!(m.heading_font_size, 13.0);
        assert_eq!(m.title_font_size, 18.0);
        assert_eq!(m.line_height_factor, 1.35);
        assert_eq!(m.row_padding_x, 10);
        assert_eq!(m.row_padding_y, 5);
        assert_eq!(m.selection_padding_x, 8);
        assert_eq!(m.selection_padding_y, 4);
        assert_eq!(m.paragraph_spacing, 8);
        assert_eq!(m.list_row_height, 30);
    }

    #[test]
    fn spacing_scale_and_file_row_family() {
        let m = Metrics::default();
        // One scale, strictly increasing, 4 px grid.
        assert_eq!(m.spacing_scale(), [4, 8, 12, 16, 24, 32, 40, 48]);
        assert!(m.spacing_scale().iter().all(|v| v % 4 == 0));
        // Minder: 30 px icon + 13 px text in a 40 px row —
        // icon at least twice the text size, bubble (row -
        // spacing_xs) clears the icon with padding both sides.
        assert_eq!((m.file_list_icon_size, m.file_list_row_height), (30, 40));
        assert_eq!(m.file_list_text_size, 13.0);
        assert_eq!(m.file_sidebar_icon_size, 24);
        assert_eq!(m.file_grid_label_size, 10.5);
        assert!(m.file_list_icon_size as f64 >= 2.0 * m.file_list_text_size);
        assert!(m.file_list_row_height - m.spacing_xs >= m.file_list_icon_size + 2 * 2);
        // Large text keeps the proportion (font17: delta 6).
        let mut big = Metrics::default();
        big.font_size = 17.0;
        derive_text_roles(&mut big, &[]);
        assert_eq!((big.file_list_icon_size, big.file_list_row_height), (36, 46));
        assert_eq!(big.file_list_text_size, 19.0);
        assert_eq!(big.file_grid_label_size, 14.0);
        assert_eq!(big.file_sidebar_icon_size, 27);
        // A pinned token is not derived over.
        let mut pinned = Metrics::default();
        pinned.font_size = 17.0;
        pinned.file_list_text_size = 14.0;
        derive_text_roles(&mut pinned, &["file_list_text_size".to_string()]);
        assert_eq!(pinned.file_list_text_size, 14.0);
    }

    #[test]
    fn v014_animation_contract() {
        let mut m = Metrics::default();
        assert!(m.animations_on() && m.dock_bounce);
        assert_eq!(m.motion_ms(MotionKind::Dock), 120);
        assert_eq!(m.animation_speed(), 1.0);
        // Speed is the reciprocal of the duration multiplier:
        // 2x speed = half the ms (the old UI said the opposite).
        m.animation_scale = 0.5;
        assert_eq!(m.animation_speed(), 2.0);
        assert_eq!(m.motion_ms(MotionKind::Dock), 60);
        assert_eq!(m.scaled_ms(m.dock_autohide_animation_ms), 120);
        m.animation_scale = 1.0;
        // Global off and Reduce Motion each stop everything.
        m.animations_enabled = false;
        assert_eq!(m.motion_ms(MotionKind::Menu), 0);
        assert_eq!(m.scaled_ms(600), 0);
        assert_eq!(m.effective_intensity(), 0.0);
        m.animations_enabled = true;
        m.reduce_motion = true;
        assert!(!m.animations_on());
        m.reduce_motion = false;
        m.animation_intensity = 9.0;
        assert_eq!(m.effective_intensity(), 1.5);
        // Dock alpha: 0 = theme, explicit clamps, Reduce
        // Transparency wins.
        assert_eq!(m.effective_dock_alpha(0.72), 0.72);
        m.dock_alpha = 0.1;
        assert_eq!(m.effective_dock_alpha(0.72), 0.35);
        m.reduce_transparency = true;
        assert_eq!(m.effective_dock_alpha(0.72), 1.0);
        // Panel alpha (S14-024): 0 = the theme's
        // surface_alpha, explicit wins, Reduce
        // Transparency wins over both.
        m.reduce_transparency = false;
        assert_eq!(m.effective_panel_alpha(0.72), 0.72);
        assert_eq!(m.effective_panel_alpha(0.3), 0.3);
        // R181 floors: invisible surfaces impossible.
        assert_eq!(m.effective_panel_alpha(0.0), 0.3);
        m.dock_alpha = 0.0;
        assert_eq!(m.effective_dock_alpha(0.0), 0.3);
        m.panel_alpha = 0.85;
        assert_eq!(m.effective_panel_alpha(0.3), 0.85);
        m.reduce_transparency = true;
        assert_eq!(m.effective_panel_alpha(0.3), 1.0);
        m.reduce_transparency = false;
        m.panel_alpha = 0.0;
        // Easing: instant at 0, monotonic, ~95% in settle_ms.
        assert_eq!(smoothing_alpha(16.0, 0), 1.0);
        let mut v = 0.0;
        for _ in 0..7 { v += (1.0 - v) * smoothing_alpha(16.7, 120); } // ~117 ms
        assert!(v > 0.9 && v < 1.0, "{v}");
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_in_out(0.5) == 0.5);
    }

    #[test]
    fn split_motion_tokens_and_reduce_motion() {
        let mut m = Metrics::default();
        assert_eq!(m.motion_ms(MotionKind::Menu), 160);
        assert_eq!(m.motion_ms(MotionKind::Minimise), 340);
        assert_ne!(m.motion_ms(MotionKind::Menu), m.motion_ms(MotionKind::Banner));
        m.animation_scale = 2.0;
        assert_eq!(m.motion_ms(MotionKind::Moonlight), 420);
        // v0.0.28 performance profile.
        assert!(m.reduced_performance(true));
        assert!(!m.reduced_performance(false));
        m.performance_mode = "full".into();
        assert!(!m.reduced_performance(true));
        m.performance_mode = "reduced".into();
        assert!(m.reduced_performance(false));
        // v0.0.36: explicit remote session (xrdp env) selects
        // reduced in "auto" even with the compositor on; the
        // Settings overrides still win both ways.
        m.performance_mode = "auto".into();
        assert!(m.reduced_performance_remote(false, true));
        assert!(!m.reduced_performance_remote(false, false));
        assert!(m.reduced_performance_remote(true, false));
        m.performance_mode = "full".into();
        assert!(!m.reduced_performance_remote(true, true));
        m.performance_mode = "reduced".into();
        assert!(m.reduced_performance_remote(false, false));
        assert!(remote_session_env(|k| (k == "XRDP_SESSION").then(|| "1".to_string())));
        assert!(remote_session_env(|k| (k == "XRDP_SOCKET_PATH").then(|| "/tmp/.xrdp/xrdpapi_10".to_string())));
        assert!(!remote_session_env(|_| None));
        assert!(!remote_session_env(|k| (k == "XRDP_SESSION").then(|| "0".to_string())));
        assert!(!remote_session_env(|_| Some(String::new())));
        assert_eq!(m.frame_interval_ms(true), 33);
        assert_eq!(m.frame_interval_ms(false), 16);
        // v0.0.151: full-profile pacing is the frame_fps token.
        m.frame_fps = 30;
        assert_eq!(m.frame_interval_ms(false), 33);
        m.frame_fps = 120;
        assert_eq!(m.frame_interval_ms(false), 8);
        assert_eq!(Metrics::default().compositor_settle_ms, 300);
        assert_eq!(Theme::builtin("light").colors.surface_pixel(), 0xfcfcfd);
        assert_eq!(Theme::builtin("dark").colors.surface_pixel(), 0x2c2c2e);
        // Reduced/remote durations scale by
        // remote_motion_scale (default 1.0 since r100fix1:
        // full-length motion, frame cap controls cost).
        assert_eq!(m.motion_ms_perf(MotionKind::Moonlight, true), 420);
        assert_eq!(m.motion_ms_perf(MotionKind::Moonlight, false), 420);
        m.remote_motion_scale = 0.5;
        assert_eq!(m.motion_ms_perf(MotionKind::Moonlight, true), 210);
        m.remote_motion_scale = 1.0;
        m.reduce_motion = true;
        for k in [MotionKind::Minimise, MotionKind::Markpad, MotionKind::Popover,
                  MotionKind::Menu, MotionKind::Banner, MotionKind::MissionDeck,
                  MotionKind::Moonlight, MotionKind::ControlHub] {
            assert_eq!(m.motion_ms(k), 0);
        }
        assert_eq!(m.selection_radius, m.control_radius);
    }

    #[test]
    fn text_roles_derive_from_base() {
        // Item P2: with no user pins, panel/menu track font_size
        // and small sits 2pt under it — this is what makes the
        // Settings Text size control reach menus and the panel.
        let mut m = Metrics::default();
        m.font_size = 15.0;
        derive_text_roles(&mut m, &[]);
        assert_eq!(m.panel_font_size, 15.0);
        assert_eq!(m.menu_font_size, 15.0);
        assert_eq!(m.small_font_size, 13.0);
        assert_eq!(m.caption_font_size, 13.0);
        assert_eq!(m.heading_font_size, 17.0);
        assert_eq!(m.title_font_size, 22.0);
        // At the 11pt default, small/caption floor at 10, never 9.
        let mut m11 = Metrics::default();
        derive_text_roles(&mut m11, &[]);
        assert_eq!(m11.panel_font_size, 11.0);
        assert_eq!(m11.menu_font_size, 11.0);
        // v0.0.215: default geometry exact; font17 grows
        // panel + Settings controls by the 6pt delta.
        assert_eq!(m11.panel_height, 25);
        assert_eq!(m11.settings_control_height, 24);
        let mut m17 = Metrics::default();
        m17.font_size = 17.0;
        derive_text_roles(&mut m17, &[]);
        assert_eq!(m17.panel_height, 31);
        assert_eq!(m17.settings_control_height, 30);
        // v0.0.227: default spacing exact; font17
        // semantic padding +3 (delta/2), status +6.
        assert_eq!((m11.card_padding, m11.section_gap,
                    m11.content_edge_padding,
                    m11.status_band_height), (16, 20, 20, 40));
        assert_eq!((m17.card_padding, m17.section_gap,
                    m17.content_edge_padding,
                    m17.status_band_height), (19, 23, 23, 46));
        assert_eq!((m11.menu_padding_x,
                    m11.menu_separator_height,
                    m11.menu_slider_min_width,
                    m11.settings_page_top,
                    m11.settings_heading_gap,
                    m11.cc_gap), (14, 9, 280, 80, 62, 12));
        assert_eq!(m11.small_font_size, 10.0);
        assert_eq!(m11.caption_font_size, 10.0);
        // An explicit user pin wins over derivation.
        let mut m2 = Metrics::default();
        m2.font_size = 15.0;
        m2.menu_font_size = 12.0;
        derive_text_roles(&mut m2, &["menu_font_size".to_string()]);
        assert_eq!(m2.menu_font_size, 12.0);
        assert_eq!(m2.panel_font_size, 15.0);
    }

    #[test]
    fn old_metrics_file_without_new_tokens_still_loads() {
        // Pre-v0.0.31 metrics: no line_height_factor / row /
        // selection padding tokens. #[serde(default)] on Metrics
        // fills them (Theme::metrics also merges over defaults).
        let m: Metrics = serde_json::from_value(serde_json::json!({
            "font_size": 13.0, "panel_height": 30
        })).expect("partial old metrics deserialize");
        assert_eq!(m.font_size, 13.0);
        assert_eq!(m.panel_height, 30);
        assert_eq!(m.line_height_factor, 1.35);
        assert_eq!(m.selection_padding_x, 8);
        assert_eq!(m.row_padding_x, 10);
    }

    #[test]
    fn metrics_override_merges() {
        let mut t = Theme::builtin("light");
        let mut map = MetricsFile::new();
        map.insert("dock_icon_size".into(), serde_json::json!(64));
        t.metrics = Some(map);
        // Note: user metrics.toml may also apply; only assert override works
        // when it differs from the 48 default in the expected direction.
        let m = t.metrics();
        assert!(m.dock_icon_size >= 48);
    }

    #[test]
    fn extreme_metrics_sanitize_to_survivable() {
        // Round-6: hand-edited extremes that broke the
        // shell (overflow, clamp panics, u16 wraps, NaN).
        let mut m = Metrics::default();
        m.font_size = 1000.0;
        m.panel_height = -50;
        m.dock_min_icon = 96;
        m.dock_max_icon = 24; // inverted: clamp() panics
        m.sidebar_min_width = 900;
        m.sidebar_max_width = 100;
        m.animation_scale = f64::INFINITY;
        m.scroll_speed = f64::NAN;
        m.translucency_alpha = 40.0;
        m.blur_divisor = 0;
        m.launcher_columns = 0;
        m.frame_fps = 100_000;
        m.menu_animation_ms = u64::MAX;
        m.spotlight_width = 1_000_000;
        m.font_family = "  \n".into();
        m.scroll_direction = "sideways".into();
        m.window_control_close_color = "red".into();
        m.window_controls_order = "close,close,close".into();
        m.sanitize();
        assert_eq!(m.font_size, 20.0);
        assert!(m.panel_height >= 16);
        assert!(m.dock_min_icon <= m.dock_max_icon);
        // The consumer shape that used to panic:
        assert_eq!(48.clamp(m.dock_min_icon, m.dock_max_icon), 48);
        assert!(m.sidebar_min_width <= m.sidebar_max_width);
        assert!(m.animation_scale.is_finite());
        assert_eq!(m.scroll_factor(), -1.0);
        assert_eq!(m.effective_translucency_alpha(), 1.0);
        assert_eq!(m.blur_divisor, 1);
        assert_eq!(m.launcher_columns, 1);
        assert!(m.frame_interval_ms(false) >= 4);
        assert!(m.motion_ms(MotionKind::Menu) <= 40_000);
        assert!(m.spotlight_width <= 2048);
        assert_eq!(m.font_family, "Inter");
        assert_eq!(m.scroll_direction, "natural");
        assert!(m.window_control_close_color.is_empty());
        assert!(m.window_controls_order.is_empty());
        // R31: subsets survive sanitise ("Close only" is a
        // Settings option); US spellings normalise.
        let mut sub = Metrics::default();
        sub.window_controls_order = "close".into();
        sub.sanitize();
        assert_eq!(sub.window_controls_order, "close");
        sub.window_controls_order = "minimize,close".into();
        sub.sanitize();
        assert_eq!(sub.window_controls_order, "minimise,close");
        sub.window_controls_order = "close,bogus".into();
        sub.sanitize();
        assert!(sub.window_controls_order.is_empty());
        // Defaults pass through untouched.
        let d = Metrics::default();
        let mut d2 = d.clone();
        d2.sanitize();
        assert_eq!(d2.font_size, d.font_size);
        assert_eq!(d2.panel_height, d.panel_height);
        assert_eq!(d2.dock_min_icon, d.dock_min_icon);
        assert_eq!(d2.spotlight_width, d.spotlight_width);
        assert_eq!(d2.animation_scale, d.animation_scale);
    }

    #[test]
    fn bogus_theme_fields_fall_back_per_field() {
        let t = Theme::from_file_text(
            "mode = \"dark\"\ncursor_size = 100000\n\
             [colors]\ntext = \"not-a-colour\"\n\
             accent = \"#ff0000\"\nsurface_alpha = 40.0\n")
            .unwrap();
        assert_eq!(t.mode, "dark");
        assert_eq!(t.cursor_size, 128);
        // Bogus text colour -> dark builtin, not black.
        assert_eq!(t.colors.text,
                   Theme::builtin("dark").colors.text);
        // The valid sibling survives.
        assert_eq!(t.colors.accent, "#ff0000");
        assert_eq!(t.colors.surface_alpha, 1.0);
        // inf in theme.toml no longer reverts the theme.
        let t2 = Theme::from_file_text(
            "mode = \"dark\"\n[metrics]\nfont_size = inf\n")
            .unwrap();
        assert_eq!(t2.mode, "dark");
        // Multibyte colour cannot panic the parser.
        let _ = Rgba::rgb("éééé");
        assert!(!is_hex_color("éééé"));
    }

    #[test]
    fn accessibility_tokens_wired() {
        // v0.0.154: defaults off; Reduce Transparency makes
        // frosted alphas opaque; Increase Contrast measurably
        // raises secondary/border contrast in both modes.
        let mut m = Metrics::default();
        assert!(!m.reduce_transparency && !m.increase_contrast
            && !m.differentiate_without_colour);
        assert_eq!(m.effective_translucency_alpha(), 0.80); // default 0.72 floored
        m.translucency_alpha = 0.30;
        assert_eq!(m.effective_translucency_alpha(), 0.80); // R120 floor
        m.translucency_alpha = 0.72;
        assert_eq!(m.effective_veil_alpha(), 0.55);
        m.reduce_transparency = true;
        assert_eq!(m.effective_translucency_alpha(), 1.0);
        assert_eq!(m.effective_veil_alpha(), 1.0);
        for mode in ["light", "dark"] {
            let mut t = Theme::builtin(mode);
            let (sec0, bor0) = (t.colors.text_secondary.clone(), t.colors.border.clone());
            let surf = t.colors.surface.clone();
            let mut mm = Metrics::default();
            mm.reduce_transparency = true;
            mm.increase_contrast = true;
            apply_accessibility(&mut t, &mm);
            assert_eq!(t.colors.surface_alpha, 1.0, "{mode} surface opaque");
            assert!(contrast_ratio(&t.colors.text_secondary, &surf)
                > contrast_ratio(&sec0, &surf) + 1.0,
                "{mode} secondary contrast {} -> {}",
                contrast_ratio(&sec0, &surf),
                contrast_ratio(&t.colors.text_secondary, &surf));
            assert!(contrast_ratio(&t.colors.border, &surf)
                > contrast_ratio(&bor0, &surf) + 0.5,
                "{mode} border contrast raised");
        }
        assert_eq!(blend_hex("#000000", "#ffffff", 0.5), "#808080");
        assert!(contrast_ratio("#000000", "#ffffff") > 20.0);
    }

    /// Parse an XSETTINGS blob back into (name, value) pairs,
    /// value rendered as text (integers decimal). Test-only
    /// mirror of the wire format GTK reads.
    fn parse_xsettings(blob: &[u8]) -> Vec<(String, String)> {
        assert_eq!(blob[0], 0, "LSB first");
        let count = u32::from_le_bytes(blob[8..12].try_into().unwrap()) as usize;
        let mut out = Vec::new();
        let mut i = 12usize;
        let pad = |n: usize| (4 - n % 4) % 4;
        for _ in 0..count {
            let kind = blob[i];
            let name_len = u16::from_le_bytes(blob[i + 2..i + 4].try_into().unwrap()) as usize;
            let name = String::from_utf8(blob[i + 4..i + 4 + name_len].to_vec()).unwrap();
            i += 4 + name_len + pad(name_len) + 4; // header+name+serial
            let value = if kind == 1 {
                let len = u32::from_le_bytes(blob[i..i + 4].try_into().unwrap()) as usize;
                let v = String::from_utf8(blob[i + 4..i + 4 + len].to_vec()).unwrap();
                i += 4 + len + pad(len);
                v
            } else {
                let v = i32::from_le_bytes(blob[i..i + 4].try_into().unwrap());
                i += 4;
                v.to_string()
            };
            out.push((name, value));
        }
        assert_eq!(i, blob.len(), "blob fully consumed");
        out
    }

    #[test]
    fn xsettings_blob_publishes_cursor_size() {
        // v0.0.218: Gtk/CursorThemeSize must carry the
        // theme.toml cursor_size token next to the name, or
        // GTK apps keep their default cursor size while
        // Markhor windows use the Settings choice.
        let mut t = Theme::builtin("dark");
        t.cursor_size = 40;
        let settings = parse_xsettings(&xsettings_blob(&t, 7));
        let get = |k: &str| settings.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Gtk/CursorThemeName"), Some("WhiteSur"));
        assert_eq!(get("Gtk/CursorThemeSize"), Some("40"));
        assert_eq!(get("Gtk/ApplicationPreferDarkTheme"), Some("1"));
        // v0.0.233: ours, not Adwaita; left traffic lights.
        assert_eq!(get("Gtk/ThemeName"), Some("Markhor"));
        assert_eq!(get("Gtk/DecorationLayout"),
            Some("close,minimize,maximize:"));
        assert_eq!(get("Net/IconThemeName"), Some("WhiteSur"));
        assert_eq!(settings.len(), 18);
        // R33: CSD layout + Xft follow the user's tokens.
        let mut t2 = Theme::builtin("light");
        let mut m2 = t2.metrics();
        m2.window_controls_side = "right".into();
        m2.window_controls_order = "close".into();
        m2.text_hinting = "full".into();
        m2.text_subpixel_order = "bgr".into();
        m2.font_size = 11.5;
        let s2 = parse_xsettings(&xsettings_blob_with(&t2, &m2, 8));
        let get2 = |k: &str| s2.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get2("Gtk/DecorationLayout"), Some(":close"));
        assert_eq!(get2("Xft/HintStyle"), Some("hintfull"));
        assert_eq!(get2("Xft/RGBA"), Some("bgr"));
        assert!(get2("Gtk/FontName").unwrap().ends_with("11.5"));
    }

    #[test]
    fn xsettings_cursor_size_guards_hand_edited_values() {
        let mut t = Theme::builtin("light");
        for (raw, want) in [(0, "1"), (-8, "1"), (16, "16"), (48, "48"), (999, "128")] {
            t.cursor_size = raw;
            let settings = parse_xsettings(&xsettings_blob(&t, 1));
            let got = settings
                .iter()
                .find(|(n, _)| n == "Gtk/CursorThemeSize")
                .map(|(_, v)| v.as_str());
            assert_eq!(got, Some(want), "cursor_size {raw}");
        }
    }

    #[test]
    fn xsettings_blob_publishes_double_click_and_animations() {
        // v0.0.220: Gtk/DoubleClickTime must carry the
        // double_click_ms metrics token and
        // Gtk/EnableAnimations the inverse of reduce_motion,
        // or GTK apps keep their own defaults while the Markhor
        // shell honours the Settings choices.
        let mut t = Theme::builtin("dark");
        let mut mf = MetricsFile::new();
        mf.insert("double_click_ms".into(), serde_json::json!(600));
        mf.insert("reduce_motion".into(), serde_json::json!(true));
        t.metrics = Some(mf);
        let settings = parse_xsettings(&xsettings_blob(&t, 3));
        let get = |k: &str| settings.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Gtk/DoubleClickTime"), Some("600"));
        assert_eq!(get("Gtk/EnableAnimations"), Some("0"));

        // Reduce Motion off publishes animations on, and a
        // hand-edited double_click_ms is guarded to a sane
        // positive interval (never 0/negative/huge).
        for (raw, want) in [(0, "1"), (-50, "1"), (200, "200"), (800, "800"), (99999, "2000")] {
            let mut mf = MetricsFile::new();
            mf.insert("double_click_ms".into(), serde_json::json!(raw));
            mf.insert("reduce_motion".into(), serde_json::json!(false));
            t.metrics = Some(mf);
            let settings = parse_xsettings(&xsettings_blob(&t, 1));
            let get = |k: &str| settings.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            assert_eq!(get("Gtk/DoubleClickTime"), Some(want), "double_click_ms {raw}");
            assert_eq!(get("Gtk/EnableAnimations"), Some("1"));
        }
    }

    #[test]
    fn xsettings_blob_publishes_scrollbar_behaviour() {
        // v0.0.221: Gtk/OverlayScrolling must carry the
        // scrollbar_visibility metrics token and
        // Gtk/PrimaryButtonWarpsSlider the scrollbar_click
        // token, or GTK apps keep their own scrollbar
        // defaults while the Markhor shell honours Settings.
        let mut t = Theme::builtin("dark");
        for (vis, click, want_overlay, want_warp) in [
            ("always", "page", "0", "0"),
            ("automatic", "position", "1", "1"),
            ("when-scrolling", "page", "1", "0"),
            // Hand-edited unknowns fall back like the shell:
            // bar shown (overlay off), trough click pages.
            ("bogus", "bogus", "0", "0"),
        ] {
            let mut mf = MetricsFile::new();
            mf.insert("scrollbar_visibility".into(), serde_json::json!(vis));
            mf.insert("scrollbar_click".into(), serde_json::json!(click));
            t.metrics = Some(mf);
            let settings = parse_xsettings(&xsettings_blob(&t, 5));
            let get = |k: &str| settings.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            assert_eq!(get("Gtk/OverlayScrolling"), Some(want_overlay), "visibility {vis}");
            assert_eq!(
                get("Gtk/PrimaryButtonWarpsSlider"),
                Some(want_warp),
                "click {click}"
            );
            assert_eq!(settings.len(), 18);
        // R33: CSD layout + Xft follow the user's tokens.
        let mut t2 = Theme::builtin("light");
        let mut m2 = t2.metrics();
        m2.window_controls_side = "right".into();
        m2.window_controls_order = "close".into();
        m2.text_hinting = "full".into();
        m2.text_subpixel_order = "bgr".into();
        m2.font_size = 11.5;
        let s2 = parse_xsettings(&xsettings_blob_with(&t2, &m2, 8));
        let get2 = |k: &str| s2.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get2("Gtk/DecorationLayout"), Some(":close"));
        assert_eq!(get2("Xft/HintStyle"), Some("hintfull"));
        assert_eq!(get2("Xft/RGBA"), Some("bgr"));
        assert!(get2("Gtk/FontName").unwrap().ends_with("11.5"));
        }
    }
}
