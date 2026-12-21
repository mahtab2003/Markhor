// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.233 (owner round 2 slice 10, audit E2.3): the
//! token-generated mac-style GTK theme. Before this,
//! markhor-theme published Gtk/ThemeName="Adwaita" and every
//! foreign GTK surface (Mousepad, Ristretto, xfce4-terminal
//! prefs, GTK3 file/print/colour choosers we cannot
//! intercept) looked like stock GNOME. Now the markhor-theme
//! daemon regenerates a real "Markhor" GTK3 + GTK4 theme
//! from the live Markhor tokens on every theme change, so a
//! custom accent/radius/font in Theme Editor reaches GTK
//! apps too. GTK3 and GTK4/libadwaita speak different CSS
//! dialects (node names, named colours), so there are two
//! generators sharing one token mapping, plus a marked
//! @define-color block in ~/.config/gtk-4.0/gtk.css for
//! libadwaita apps that ignore the theme name entirely.
//!
//! Broken-CSS gate: generated CSS is parse-checked
//! (validate_css) before anything is written; a failure
//! keeps the previous files and the daemon logs it, so a
//! bad token can never make every GTK app unusable. The
//! escape hatch is the gtk_follow_theme metric (Settings >
//! Appearance): off publishes Adwaita again and removes
//! the libadwaita marked block.

use crate::{Metrics, Theme};

/// The published Gtk/ThemeName when following Markhor tokens.
pub const GTK_THEME_NAME: &str = "Markhor";

/// Effective GTK theme name for XSETTINGS: ours when the
/// escape hatch is on (the default), Adwaita when the
/// owner turned it off, HighContrast in that mode (the
/// generated theme would defeat its purpose).
pub fn effective_gtk_theme(theme: &Theme, m: &Metrics) -> String {
    if theme.mode == "high-contrast" {
        return "HighContrast".into();
    }
    if m.gtk_follow_theme {
        GTK_THEME_NAME.into()
    } else {
        "Adwaita".into()
    }
}

fn hex(v: &str, fallback: &str) -> String {
    let h = v.trim();
    let ok = h.len() == 7
        && h.starts_with('#')
        && h[1..].chars().all(|c| c.is_ascii_hexdigit());
    if ok { h.to_lowercase() } else { fallback.into() }
}

struct Palette {
    bg: String,
    surface: String,
    text: String,
    secondary: String,
    accent: String,
    border: String,
    selection: String,
    menu: String,
    close: String,
    min: String,
    max: String,
    dark: bool,
    // Text-bearing fills + their inks (filled_pair_hex:
    // white ink, fill minimally deepened to >= 4.6:1;
    // a genuinely light accent keeps black). `accent` /
    // `selection` above stay the TRUE tokens for borders,
    // links, focus rings, switches and progress — only
    // surfaces with words or glyphs on them deepen.
    // 2026-12-21: readable_on_hex alone put BLACK text
    // on the dark-mode blue (black beats white on raw
    // #0a84ff), in GTK suggested-action buttons, menu
    // hover and selection exactly as in the shell.
    accent_fill: String,
    on_accent: String,
    selection_fill: String,
    on_selection: String,
    destructive_fill: String,
    on_destructive: String,
}

/// The one destructive red; text on it goes through
/// filled_pair_hex (#ff3b30 + white is 3.55:1, and the
/// old hardcoded black ink was the same defect as the
/// blue default button).
const DESTRUCTIVE: &str = "#ff3b30";

fn palette(t: &Theme) -> Palette {
    let c = &t.colors;
    let (accent_fill, on_accent) =
        crate::filled_pair_hex(&hex(&c.accent, "#0071e3"));
    let (selection_fill, on_selection) =
        crate::filled_pair_hex(&hex(&c.selection, "#0071e3"));
    let (destructive_fill, on_destructive) =
        crate::filled_pair_hex(DESTRUCTIVE);
    Palette {
        bg: hex(&c.background, "#f5f5f7"),
        surface: hex(&c.surface, "#fcfcfd"),
        text: hex(&c.text, "#1d1d1f"),
        secondary: hex(&c.text_secondary, "#6e6e73"),
        accent: hex(&c.accent, "#0071e3"),
        border: hex(&c.border, "#d2d2d7"),
        selection: hex(&c.selection, "#0071e3"),
        menu: hex(&c.menu_background, "#fcfcfd"),
        close: hex(&c.traffic_close, "#ff5f57"),
        min: hex(&c.traffic_min, "#febc2e"),
        max: hex(&c.traffic_max, "#28c840"),
        dark: t.mode != "light",
        accent_fill,
        on_accent: on_accent.into(),
        selection_fill,
        on_selection: on_selection.into(),
        destructive_fill,
        on_destructive: on_destructive.into(),
    }
}

fn defines(p: &Palette) -> String {
    // 2026-12-19 toolkit audit #4: the standard Adwaita
    // named colours, not just markhor_*. Firefox builds
    // its menus from theme_bg_color & friends (absent =
    // black hamburger menu with dark text), and Qt's gtk3
    // platform theme builds the whole Qt palette from
    // them, so this one block themes Firefox AND Qt.
    // theme_selected_* is the filled PAIR (it carries
    // selected text in Firefox menus and becomes Qt's
    // Highlight/HighlightedText); markhor_accent and
    // markhor_selection stay true for strokes/links.
    format!(
        "@define-color markhor_bg {bg};\n@define-color markhor_surface {surface};\n\
         @define-color markhor_text {text};\n@define-color markhor_secondary {secondary};\n\
         @define-color markhor_accent {accent};\n@define-color markhor_border {border};\n\
         @define-color markhor_selection {selection};\n@define-color markhor_menu {menu};\n\
         @define-color theme_bg_color {bg};\n@define-color theme_fg_color {text};\n\
         @define-color theme_base_color {surface};\n@define-color theme_text_color {text};\n\
         @define-color theme_selected_bg_color {selection_fill};\n\
         @define-color theme_selected_fg_color {on_selection};\n\
         @define-color markhor_accent_fill {accent_fill};\n\
         @define-color markhor_selection_fill {selection_fill};\n\
         @define-color markhor_destructive_fill {destructive_fill};\n\
         @define-color markhor_on_destructive {on_destructive};\n\
         @define-color markhor_on_accent {on_accent};\n\
         @define-color markhor_on_selection {on_selection};\n\
         @define-color insensitive_bg_color {bg};\n@define-color insensitive_fg_color {secondary};\n\
         @define-color insensitive_base_color {bg};\n\
         @define-color theme_unfocused_bg_color {bg};\n@define-color theme_unfocused_fg_color {secondary};\n\
         @define-color theme_unfocused_base_color {surface};\n\
         @define-color theme_unfocused_text_color {text};\n\
         @define-color theme_unfocused_selected_bg_color {border};\n\
         @define-color theme_unfocused_selected_fg_color {text};\n\
         @define-color borders {border};\n@define-color unfocused_borders {border};\n\
         @define-color warning_color #ff9500;\n@define-color error_color #ff3b30;\n\
         @define-color success_color #28c840;\n@define-color destructive_color #ff3b30;\n\
         @define-color link_color {accent};\n@define-color link_visited_color {accent};\n\
         @define-color content_view_bg {surface};\n@define-color text_view_bg {surface};\n\
         @define-color wm_bg {surface};\n@define-color wm_title {text};\n\
         @define-color wm_unfocused_title {secondary};\n@define-color wm_border {border};\n\
         @define-color wm_button_hover_color {border};\n\
         @define-color wm_button_active_color {accent};\n",
        bg = p.bg, surface = p.surface, text = p.text,
        secondary = p.secondary, accent = p.accent,
        border = p.border, selection = p.selection, menu = p.menu,
        on_accent = p.on_accent, on_selection = p.on_selection,
        accent_fill = p.accent_fill, selection_fill = p.selection_fill,
        destructive_fill = p.destructive_fill,
        on_destructive = p.on_destructive,
    )
}

/// Rules that must outrank an app's own CSS provider, so
/// they go in the marked block of ~/.config/gtk-*/gtk.css
/// (USER priority), not the theme (THEME priority).
/// GtkSourceView applies its style scheme above the theme:
/// in Markhor Dark that left Mousepad with the scheme's
/// white editor under our light text — white on white
/// (toolkit audit #4). Plain-text foreground/background
/// follow Markhor here; a scheme's syntax colours are
/// still the scheme's, so a light scheme in dark mode can
/// have pale keywords — the app's own scheme picker is
/// the fix for that, and we do not rewrite user prefs.
pub fn user_overrides(theme: &Theme, gtk4: bool) -> String {
    let p = palette(theme);
    let mut out = format!(
        "textview, textview text, .view {{ background-color: {surface}; color: {text}; }}\n\
         textview text selection {{ background-color: {selection_fill}; color: {on_selection}; }}\n\
         textview border {{ background-color: {bg}; color: {secondary}; }}\n",
        surface = p.surface, text = p.text, bg = p.bg,
        secondary = p.secondary, selection_fill = p.selection_fill,
        on_selection = p.on_selection);
    if gtk4 {
        // Compositor-off GTK4 popovers showed a black slab:
        // the shadow margin of an ARGB window with nothing
        // compositing it. No shadow, no margin, our border.
        out.push_str(
            "popover > contents { box-shadow: none; margin: 0; }\n\
             popover > arrow { box-shadow: none; }\n");
        // libadwaita ignores Gtk/ThemeName, so its window
        // buttons stayed grey discs; at USER priority they
        // become the same traffic lights as everything else.
        out.push_str(&format!(
            "windowcontrols button {{ min-width: 12px; min-height: 12px; \
               border-radius: 50%; padding: 0; margin: 0 3px; }}\n\
             windowcontrols button image {{ opacity: 0; }}\n\
             windowcontrols button.close {{ background-color: {}; }}\n\
             windowcontrols button.minimize {{ background-color: {}; }}\n\
             windowcontrols button.maximize {{ background-color: {}; }}\n",
            p.close, p.min, p.max));
    }
    out
}

/// GTK3 dialect (Mousepad/Ristretto/xfce4-terminal and
/// their built-in choosers — themed, not replaced; the
/// honest interception limit from audit E2.1#2).
pub fn gtk3_css(theme: &Theme, m: &Metrics) -> String {
    let p = palette(theme);
    let r = m.control_radius.max(0.0);
    let wr = m.window_radius.max(0.0);
    let fh = m.field_height.max(20);
    format!(
        "/* Markhor GTK3 theme — generated from Markhor tokens, do not edit. */\n{defines}\
window, dialog, .background {{ background-color: @markhor_bg; color: @markhor_text; }}\n\
headerbar, .titlebar {{ background-color: @markhor_surface; background-image: none; color: @markhor_text; \
  border-bottom: 1px solid @markhor_border; border-radius: {wr}px {wr}px 0 0; \
  padding: 6px 10px; min-height: {tb}px; }}\n\
headerbar button.titlebutton {{ min-width: 12px; min-height: 12px; \
  border-radius: 50%; padding: 0; margin: 0 3px; border: none; \
  box-shadow: none; background-image: none; }}
headerbar button.titlebutton image {{ opacity: 0; }}\n\
headerbar button.titlebutton.close {{ background-color: {close}; color: transparent; }}\n\
headerbar button.titlebutton.minimize {{ background-color: {min}; color: transparent; }}\n\
headerbar button.titlebutton.maximize {{ background-color: {max}; color: transparent; }}\n\
button {{ background-color: @markhor_surface; color: @markhor_text; \
  border: 1px solid @markhor_border; border-radius: {r}px; padding: 4px 12px; \
  min-height: {bh}px; box-shadow: none; }}\n\
button:hover {{ border-color: @markhor_accent; }}\n\
button:active, button:checked {{ background-color: @markhor_accent_fill; color: @markhor_on_accent; }}\n\
button.suggested-action {{ background-color: @markhor_accent_fill; color: @markhor_on_accent; border-color: @markhor_accent; }}\n\
button.destructive-action {{ background-color: @markhor_destructive_fill; color: @markhor_on_destructive; border-color: #ff3b30; }}\n\
button:disabled, entry:disabled {{ opacity: 0.45; }}\n\
entry, spinbutton, combobox button {{ background-color: @markhor_surface; color: @markhor_text; \
  border: 1px solid @markhor_border; border-radius: {r}px; min-height: {fh}px; padding: 2px 8px; }}\n\
entry:focus {{ border-color: @markhor_accent; box-shadow: 0 0 0 2px alpha(@markhor_accent, 0.35); }}\n\
menu, .menu, popover, popover.background {{ background-color: @markhor_menu; color: @markhor_text; \
  border: 1px solid @markhor_border; border-radius: {mr}px; padding: 4px; }}\n\
menuitem, modelbutton {{ border-radius: {sr}px; padding: 4px 10px; min-height: {mh}px; }}\n\
menuitem:hover, modelbutton:hover {{ background-color: @markhor_accent_fill; color: @markhor_on_accent; }}\n\
treeview, list, iconview {{ background-color: @markhor_surface; color: @markhor_text; }}\n\
treeview:selected, list row:selected, iconview:selected, calendar:selected, \
textview selection, entry selection {{ background-color: @markhor_selection_fill; color: @markhor_on_selection; }}\n\
notebook > header {{ background-color: @markhor_bg; border-color: @markhor_border; }}\n\
notebook tab {{ border-radius: {r}px {r}px 0 0; padding: 4px 12px; }}\n\
notebook tab:checked {{ background-color: @markhor_surface; color: @markhor_text; }}\n\
scrollbar {{ background-color: transparent; border: none; }}\n\
scrollbar slider {{ background-color: alpha(@markhor_secondary, 0.55); \
  border-radius: 4px; min-width: 6px; min-height: 24px; border: none; }}\n\
switch {{ border-radius: 12px; background-color: @markhor_border; \
  min-width: 40px; min-height: 22px; }}
switch slider {{ min-width: 18px; min-height: 18px; border-radius: 50%; \
  background-color: @markhor_surface; border: 1px solid @markhor_border; }}\n\
switch:checked {{ background-color: @markhor_accent; }}\n\
check, radio {{ min-width: 16px; min-height: 16px; \
  border: 1px solid @markhor_border; border-radius: 4px; \
  background-color: @markhor_surface; color: @markhor_on_accent; }}
radio {{ border-radius: 50%; }}
check:checked, radio:checked {{ background-color: @markhor_accent_fill; \
  border-color: @markhor_accent; color: @markhor_on_accent; }}\n\
progressbar progress, scale highlight {{ background-color: @markhor_accent; }}\n\
infobar, .app-notification {{ background-color: @markhor_surface; color: @markhor_text; \
  border: 1px solid @markhor_border; border-radius: {r}px; }}\n\
label.dim-label, .dim-label {{ color: @markhor_secondary; }}\n\
separator {{ background-color: @markhor_border; }}\n\
tooltip {{ background-color: @markhor_menu; color: @markhor_text; \
  border: 1px solid @markhor_border; border-radius: {sr}px; }}\n\
textview, textview text, .view, calendar, viewport {{ \
  background-color: @markhor_surface; color: @markhor_text; }}\n\
textview border {{ background-color: @markhor_bg; color: @markhor_secondary; }}\n\
sidebar, placessidebar, .sidebar {{ background-color: @markhor_bg; color: @markhor_text; }}\n\
placessidebar row, sidebar row {{ padding: 4px 8px; min-height: {mh}px; }}\n\
placessidebar image, sidebar image {{ margin-right: 6px; }}\n\
filechooser, filechooserwidget {{ background-color: @markhor_bg; color: @markhor_text; }}\n\
toolbar, .toolbar, actionbar, statusbar {{ background-color: @markhor_surface; \
  color: @markhor_text; border-color: @markhor_border; padding: 4px; }}\n\
menubar {{ background-color: @markhor_surface; color: @markhor_text; }}\n\
paned > separator {{ background-color: @markhor_border; }}\n\
frame > border, .frame {{ border: 1px solid @markhor_border; border-radius: {r}px; }}\n\
*:disabled {{ color: @markhor_secondary; }}\n\
link, *:link {{ color: @markhor_accent; }}\n",
        defines = defines(&p),
        wr = wr, tb = m.titlebar_height.max(24),
        close = p.close, min = p.min, max = p.max,
        r = r, bh = m.button_height.max(20), fh = fh,
        mr = m.menu_radius.max(0.0), sr = m.selection_radius.max(0.0),
        mh = m.menu_item_height.max(18),
    )
}

/// GTK4 dialect: node names differ (windowcontrols,
/// popover > contents, columnview) and libadwaita reads
/// its own named colours, defined here from tokens.
pub fn gtk4_css(theme: &Theme, m: &Metrics) -> String {
    let p = palette(theme);
    let r = m.control_radius.max(0.0);
    format!(
        "/* Markhor GTK4 theme — generated from Markhor tokens, do not edit. */\n{defines}{adw}\
window, dialog, .background {{ background-color: @window_bg_color; color: @window_fg_color; }}\n\
headerbar {{ background-color: @headerbar_bg_color; color: @headerbar_fg_color; \
  border-bottom: 1px solid @markhor_border; padding: 6px 10px; min-height: {tb}px; }}\n\
windowcontrols button {{ min-width: 12px; min-height: 12px; border-radius: 50%; \
  padding: 0; margin: 0 3px; color: transparent; }}\n\
windowcontrols button.close {{ background-color: {close}; }}\n\
windowcontrols button.minimize {{ background-color: {min}; }}\n\
windowcontrols button.maximize {{ background-color: {max}; }}\n\
button {{ background-color: @card_bg_color; color: @card_fg_color; \
  border: 1px solid @markhor_border; border-radius: {r}px; padding: 4px 12px; \
  min-height: {bh}px; box-shadow: none; }}\n\
button:hover {{ border-color: @accent_color; }}\n\
button:active, button:checked, button.suggested-action {{ \
  background-color: @accent_bg_color; color: @accent_fg_color; }}\n\
button.destructive-action {{ background-color: @destructive_bg_color; color: @destructive_fg_color; }}\n\
entry, spinbutton {{ background-color: @view_bg_color; color: @view_fg_color; \
  border: 1px solid @markhor_border; border-radius: {r}px; min-height: {fh}px; padding: 2px 8px; }}\n\
entry:focus-within {{ border-color: @accent_color; }}\n\
popover > contents, menu {{ background-color: @popover_bg_color; \
  color: @popover_fg_color; border: 1px solid @markhor_border; \
  border-radius: {mr}px; padding: 4px; }}\n\
modelbutton {{ border-radius: {sr}px; padding: 4px 10px; min-height: {mh}px; }}\n\
modelbutton:hover {{ background-color: @accent_bg_color; color: @accent_fg_color; }}\n\
listview, columnview, gridview, textview, textview text, .view {{ background-color: @view_bg_color; color: @view_fg_color; }}\n\
listview row:selected, columnview row:selected, gridview child:selected, \
list row:selected {{ background-color: @accent_bg_color; color: @accent_fg_color; }}\n\
text selection {{ background-color: @markhor_selection_fill; color: @markhor_on_selection; }}\n\
scrollbar slider {{ background-color: alpha(@markhor_secondary, 0.55); \
  border-radius: 4px; min-width: 6px; min-height: 24px; }}\n\
switch {{ min-width: 40px; min-height: 22px; }}
switch slider {{ min-width: 18px; min-height: 18px; border-radius: 50%; }}
switch:checked {{ background-color: @accent_color; }}\n\
check, radio {{ min-width: 16px; min-height: 16px; \
  border: 1px solid @markhor_border; border-radius: 4px; }}
check:checked, radio:checked {{ background-color: @accent_bg_color; color: @accent_fg_color; }}\n\
progressbar progress, scale highlight {{ background-color: @accent_color; }}\n\
.dim-label {{ color: @markhor_secondary; }}\n\
separator {{ background-color: @markhor_border; }}\n",
        defines = defines(&p),
        adw = libadwaita_defines(theme),
        tb = m.titlebar_height.max(24),
        close = p.close, min = p.min, max = p.max,
        r = r, bh = m.button_height.max(20),
        fh = m.field_height.max(20),
        mr = m.menu_radius.max(0.0), sr = m.selection_radius.max(0.0),
        mh = m.menu_item_height.max(18),
    )
}

/// libadwaita named colours from tokens. Also written as
/// a marked block into ~/.config/gtk-4.0/gtk.css, which
/// libadwaita apps honour even though they ignore
/// Gtk/ThemeName.
pub fn libadwaita_defines(theme: &Theme) -> String {
    let p = palette(theme);
    format!(
        // accent_color is the true token (foreground,
        // links, focus); accent_bg_color carries
        // accent_fg_color text in libadwaita, so the
        // bg/fg two are the filled pair.
        "@define-color accent_color {accent};\n\
         @define-color accent_bg_color {accent_fill};\n\
         @define-color accent_fg_color {on_accent};\n\
         @define-color window_bg_color {bg};\n\
         @define-color window_fg_color {text};\n\
         @define-color view_bg_color {surface};\n\
         @define-color view_fg_color {text};\n\
         @define-color headerbar_bg_color {surface};\n\
         @define-color headerbar_fg_color {text};\n\
         @define-color card_bg_color {surface};\n\
         @define-color card_fg_color {text};\n\
         @define-color popover_bg_color {menu};\n\
         @define-color popover_fg_color {text};\n\
         @define-color dialog_bg_color {bg};\n\
         @define-color dialog_fg_color {text};\n\
         @define-color sidebar_bg_color {bg};\n\
         @define-color sidebar_fg_color {text};\n\
         @define-color destructive_bg_color {destructive_fill};\n\
         @define-color destructive_fg_color {on_destructive};\n",
        accent = p.accent, accent_fill = p.accent_fill,
        bg = p.bg, text = p.text,
        surface = p.surface, menu = p.menu, on_accent = p.on_accent,
        destructive_fill = p.destructive_fill,
        on_destructive = p.on_destructive,
    )
}

pub const MARK_BEGIN: &str = "/* markhor-gtk-theme:begin (generated, do not edit) */";
pub const MARK_END: &str = "/* markhor-gtk-theme:end */";

/// Merge the marked block into existing user CSS,
/// preserving everything outside the markers (the
/// terminal-padding block in gtk-3.0/gtk.css is the
/// precedent). `None` removes the block (escape hatch).
pub fn merge_marked_block(existing: &str, block: Option<&str>) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in existing.lines() {
        if line.trim() == MARK_BEGIN {
            inside = true;
            continue;
        }
        if line.trim() == MARK_END {
            inside = false;
            continue;
        }
        if !inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    if block.is_none() {
        // Removal restores the user's file exactly
        // (no dangling blank line where the block was).
        while out.ends_with("\n\n") {
            out.pop();
        }
    }
    if let Some(b) = block {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(MARK_BEGIN);
        out.push('\n');
        out.push_str(b);
        if !b.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(MARK_END);
        out.push('\n');
    }
    out
}

/// Broken-CSS gate: structural parse check run before
/// any generated file is written. Balanced braces and
/// comments, every @define-color value a valid hex, no
/// stray control characters, and the accent actually
/// present (a generator regression that drops tokens
/// must fail here, not on the owner's screen).
pub fn validate_css(css: &str, accent: &str) -> Result<(), String> {
    if css.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err("control character in CSS".into());
    }
    let mut depth = 0i32;
    let mut chars = css.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut closed = false;
                while let Some(d) = chars.next() {
                    if d == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    return Err("unterminated comment".into());
                }
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return Err("unbalanced closing brace".into());
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(format!("unbalanced braces (depth {})", depth));
    }
    for line in css.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("@define-color") {
            let mut parts = rest.split_whitespace();
            let _name = parts.next().ok_or("define-color without name")?;
            let value = parts.next().ok_or("define-color without value")?
                .trim_end_matches(';');
            if !(value.len() == 7 && value.starts_with('#')
                && value[1..].chars().all(|c| c.is_ascii_hexdigit()))
            {
                return Err(format!("bad define-color value {}", value));
            }
        }
    }
    let accent = hex(accent, "#0071e3");
    if !css.to_lowercase().contains(&accent) {
        return Err("accent token missing from generated CSS".into());
    }
    Ok(())
}

/// Merge managed keys into a gtk settings.ini,
/// preserving the user's other keys/sections. Needed
/// because GtkSettings reads settings.ini AFTER
/// XSETTINGS: a distro /etc/gtk-3.0/settings.ini
/// (gtk-theme-name=Yaru on Ubuntu) otherwise wins over
/// the published Gtk/ThemeName and GTK apps stay
/// Adwaita-class despite XSETTINGS (proved v0.0.233).
pub fn merge_settings_ini(existing: &str,
                          pairs: &[(&str, &str)]) -> String {
    let managed: Vec<&str> = pairs.iter().map(|(k, _)| *k).collect();
    let mut out: Vec<String> = Vec::new();
    let mut in_settings = false;
    let mut saw_settings = false;
    for line in existing.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_settings {
                for (k, v) in pairs {
                    out.push(format!("{}={}", k, v));
                }
            }
            in_settings = t == "[Settings]";
            saw_settings |= in_settings;
            out.push(line.to_string());
            continue;
        }
        if in_settings {
            if let Some((k, _)) = t.split_once('=') {
                if managed.contains(&k.trim()) {
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if in_settings || !saw_settings {
        if !saw_settings {
            out.push("[Settings]".into());
        }
        for (k, v) in pairs {
            out.push(format!("{}={}", k, v));
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

fn write_settings_ini(home: &std::path::Path, theme: &Theme,
                      m: &Metrics) -> Result<(), String> {
    let pairs: Vec<(&str, String)> = vec![
        ("gtk-theme-name", effective_gtk_theme(theme, m)),
        ("gtk-icon-theme-name", theme.icon_theme.clone()),
        ("gtk-cursor-theme-name", theme.cursor_theme.clone()),
        ("gtk-cursor-theme-size",
            theme.cursor_size.clamp(1, 128).to_string()),
        ("gtk-font-name",
            format!("{} {}", m.font_family, m.font_size as i32)),
        ("gtk-application-prefer-dark-theme",
            if theme.mode == "light" { "0" } else { "1" }.into()),
        ("gtk-decoration-layout", "close,minimize,maximize:".into()),
        ("gtk-enable-animations",
            if m.reduce_motion { "0" } else { "1" }.into()),
    ];
    let refs: Vec<(&str, &str)> = pairs.iter()
        .map(|(k, v)| (*k, v.as_str())).collect();
    for ver in ["gtk-3.0", "gtk-4.0"] {
        let path = home.join(format!(".config/{}/settings.ini", ver));
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let merged = merge_settings_ini(&existing, &refs);
        if merged != existing {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, merged).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Write the generated theme under `home` (split out for
/// tests/proof): ~/.local/share/themes/Markhor/{index.theme,
/// gtk-3.0/gtk.css, gtk-3.0/gtk-dark.css, gtk-4.0/gtk.css,
/// gtk-4.0/gtk-dark.css} + the libadwaita marked block in
/// ~/.config/gtk-4.0/gtk.css. Dark variants come from the
/// dark builtin colours with the owner's accent kept, so
/// a GTK app asking for the dark variant matches the
/// shell's dark mode. Escape hatch off: marked block
/// removed, theme files left (unreferenced — XSETTINGS
/// publishes Adwaita). Returns a log line.
/// Qt colour scheme (qt5ct/qt6ct format) from the same
/// tokens, S16-013. The session's default Qt path is the
/// gtk3 platform theme (which reads the named colours
/// above and covers Qt5+Qt6 with one env var); this scheme
/// is the real fallback for qt5ct/qt6ct users and for a
/// session that switches platform theme. 21 QPalette roles
/// in qt5ct order, #AARRGGBB. An app's OWN editor scheme
/// (FeatherPad syntax colours) is still the app's — no
/// platform theme can recolour it, recorded in
/// docs/KNOWN-LIMITS.md.
pub fn qt_color_scheme(theme: &Theme) -> String {
    let p = palette(theme);
    let a = |h: &str| format!("#ff{}", &h[1..]);
    // WindowText, Button, Light, Midlight, Dark, Mid, Text,
    // BrightText, ButtonText, Base, Window, Shadow,
    // Highlight, HighlightedText, Link, LinkVisited,
    // AlternateBase, NoRole, ToolTipBase, ToolTipText,
    // PlaceholderText. Highlight carries
    // HighlightedText, so those two are the filled
    // pair; Link/LinkVisited keep the true accent.
    let active = [
        &p.text, &p.surface, &p.surface, &p.border, &p.border,
        &p.border, &p.text, &p.surface, &p.text, &p.surface,
        &p.bg, &p.border, &p.accent_fill, &p.on_accent, &p.accent,
        &p.accent, &p.bg, &p.bg, &p.menu, &p.text, &p.secondary,
    ];
    let disabled: Vec<&String> = active.iter().enumerate()
        .map(|(i, c)| if matches!(i, 0 | 6 | 8 | 19) { &p.secondary } else { *c })
        .collect();
    let join = |v: &[&String]| v.iter().map(|c| a(c)).collect::<Vec<_>>().join(", ");
    format!("[ColorScheme]\nactive_colors={}\ndisabled_colors={}\ninactive_colors={}\n",
        join(&active), join(&disabled), join(&active))
}

fn install_qt_schemes(home: &std::path::Path, theme: &Theme) {
    let scheme = qt_color_scheme(theme);
    for tool in ["qt5ct", "qt6ct"] {
        let dir = home.join(format!(".config/{}/colors", tool));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("Markhor.conf");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(scheme.as_str()) {
            let _ = std::fs::write(&path, &scheme);
        }
        // Point a FRESH qt*ct config at our scheme; an
        // existing user config is never rewritten.
        let cfg = home.join(format!(".config/{}/{}.conf", tool, tool));
        if !cfg.exists() {
            let _ = std::fs::write(&cfg, format!(
                "[Appearance]\ncolor_scheme_path={}\ncustom_palette=true\nicon_theme={}\nstyle=Fusion\n",
                path.display(), theme.icon_theme));
        }
    }
}

pub fn install_gtk_theme(home: &std::path::Path, theme: &Theme, m: &Metrics)
    -> Result<String, String>
{
    let cfg4 = home.join(".config/gtk-4.0/gtk.css");
    let cfg3 = home.join(".config/gtk-3.0/gtk.css");
    if !m.gtk_follow_theme || theme.mode == "high-contrast" {
        for cfg in [&cfg4, &cfg3] {
            let existing = std::fs::read_to_string(cfg).unwrap_or_default();
            let merged = merge_marked_block(&existing, None);
            if merged != existing {
                if let Some(d) = cfg.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                std::fs::write(cfg, merged).map_err(|e| e.to_string())?;
            }
        }
        write_settings_ini(home, theme, m)?;
        return Ok(format!(
            "GTK_THEME_OFF published={} marked-block=removed",
            effective_gtk_theme(theme, m)));
    }
    let mut dark = Theme::builtin("dark");
    dark.colors.accent = theme.colors.accent.clone();
    dark.colors.selection = theme.colors.selection.clone();
    dark.icon_theme = theme.icon_theme.clone();
    let files: Vec<(std::path::PathBuf, String)> = vec![
        (home.join(".local/share/themes/Markhor/gtk-3.0/gtk.css"), gtk3_css(theme, m)),
        (home.join(".local/share/themes/Markhor/gtk-3.0/gtk-dark.css"), gtk3_css(&dark, m)),
        (home.join(".local/share/themes/Markhor/gtk-4.0/gtk.css"), gtk4_css(theme, m)),
        (home.join(".local/share/themes/Markhor/gtk-4.0/gtk-dark.css"), gtk4_css(&dark, m)),
    ];
    // Gate first: nothing is written unless every file parses.
    for (path, css) in &files {
        validate_css(css, &theme.colors.accent)
            .map_err(|e| format!("{}: {}", path.display(), e))?;
    }
    let index = "[Desktop Entry]\nType=X-GNOME-Metatheme\nName=Markhor\n\
        Comment=macOS-style theme generated from Markhor tokens\n\
        Encoding=UTF-8\n\n[X-GNOME-Metatheme]\nGtkTheme=Markhor\n\
        IconTheme=WhiteSur\nCursorTheme=WhiteSur\n";
    let index_path = home.join(".local/share/themes/Markhor/index.theme");
    if let Some(d) = index_path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&index_path, index).map_err(|e| e.to_string())?;
    for (path, css) in &files {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // Write only on change: GTK apps watch these files
        // and a same-content rewrite would restyle them
        // on every daemon poll.
        if std::fs::read_to_string(path).ok().as_deref() != Some(css.as_str()) {
            std::fs::write(path, css).map_err(|e| e.to_string())?;
        }
    }
    for (cfg, block) in [
        (&cfg4, format!("{}{}", libadwaita_defines(theme),
            user_overrides(theme, true))),
        (&cfg3, user_overrides(theme, false)),
    ] {
        let existing = std::fs::read_to_string(cfg).unwrap_or_default();
        let merged = merge_marked_block(&existing, Some(&block));
        if merged != existing {
            if let Some(d) = cfg.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(cfg, merged).map_err(|e| e.to_string())?;
        }
    }
    write_settings_ini(home, theme, m)?;
    install_qt_schemes(home, theme);
    Ok(format!(
        "GTK_THEME_OK name=Markhor mode={} accent={} dark={}",
        theme.mode, theme.colors.accent,
        palette(theme).dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_css_valid_both_dialects_light_dark() {
        let m = Metrics::default();
        for mode in ["light", "dark"] {
            let t = Theme::builtin(mode);
            validate_css(&gtk3_css(&t, &m), &t.colors.accent).unwrap();
            validate_css(&gtk4_css(&t, &m), &t.colors.accent).unwrap();
            assert!(gtk3_css(&t, &m).contains("headerbar button.titlebutton.close"));
            assert!(gtk4_css(&t, &m).contains("windowcontrols button.close"));
            assert!(gtk4_css(&t, &m).contains("@define-color window_bg_color"));
        }
    }

    #[test]
    fn standard_named_colours_and_textview_present() {
        let m = Metrics::default();
        for mode in ["light", "dark"] {
            let t = Theme::builtin(mode);
            let css = gtk3_css(&t, &m);
            // Firefox menus + Qt gtk3 palette read these.
            for n in ["theme_bg_color", "theme_fg_color",
                      "theme_base_color", "theme_text_color",
                      "theme_selected_bg_color", "insensitive_fg_color",
                      "borders", "link_color", "content_view_bg"] {
                assert!(css.contains(&format!("@define-color {} #", n)),
                    "{} {}", mode, n);
            }
            assert!(css.contains("textview, textview text"));
            assert!(css.contains("placessidebar row"));
            let u = user_overrides(&t, false);
            assert!(u.contains("textview text"));
            // Dark editor must be dark, light editor light.
            let surface = palette(&t).surface;
            assert!(u.contains(&surface));
            let v = u32::from_str_radix(&surface[1..3], 16).unwrap();
            assert_eq!(v < 128, mode == "dark", "{} {}", mode, surface);
        }
        assert!(user_overrides(&Theme::builtin("dark"), true)
            .contains("popover > contents { box-shadow: none; margin: 0; }"));
    }

    #[test]
    fn custom_accent_reaches_css() {
        let m = Metrics::default();
        let mut t = Theme::builtin("light");
        t.colors.accent = "#bf5af2".into();
        assert!(gtk3_css(&t, &m).contains("#bf5af2"));
        // True token as the foreground colour; the
        // text-bearing bg is the deepened filled pair
        // (#bf5af2 + white is only 3.52:1).
        let adw = libadwaita_defines(&t);
        assert!(adw.contains("accent_color #bf5af2"), "{}", adw);
        assert!(adw.contains(&format!(
            "accent_bg_color {}", crate::filled_pair_hex("#bf5af2").0)), "{}", adw);
        assert!(!adw.contains("accent_bg_color #bf5af2"));
    }

    #[test]
    fn broken_css_rejected() {
        assert!(validate_css("window { color: red;", "#0071e3").is_err());
        assert!(validate_css("@define-color x notacolor;\n", "#0071e3").is_err());
        assert!(validate_css("window { color: #0071e3; } /* open", "#0071e3").is_err());
        assert!(validate_css("window { color: #111111; }", "#0071e3").is_err());
    }

    #[test]
    fn escape_hatch_publishes_adwaita() {
        let mut m = Metrics::default();
        let t = Theme::builtin("dark");
        assert_eq!(effective_gtk_theme(&t, &m), "Markhor");
        m.gtk_follow_theme = false;
        assert_eq!(effective_gtk_theme(&t, &m), "Adwaita");
        let hc = Theme::builtin("high-contrast");
        m.gtk_follow_theme = true;
        assert_eq!(effective_gtk_theme(&hc, &m), "HighContrast");
    }

    #[test]
    fn marked_block_preserves_user_css() {
        let user = "/* mine */\nwindow { padding: 2px; }\n";
        let merged = merge_marked_block(user, Some("@define-color a #0071e3;\n"));
        assert!(merged.starts_with(user));
        assert!(merged.contains(MARK_BEGIN));
        let again = merge_marked_block(&merged, Some("@define-color a #ff375f;\n"));
        assert_eq!(again.matches(MARK_BEGIN).count(), 1);
        assert!(again.contains("#ff375f") && !again.contains("#0071e3"));
        let removed = merge_marked_block(&again, None);
        assert_eq!(removed, user);
    }

    #[test]
    fn settings_ini_merge_preserves_user_keys() {
        let user = "[Settings]\ngtk-theme-name=Yaru\ngtk-toolbar-style=icons\n";
        let merged = merge_settings_ini(user,
            &[("gtk-theme-name", "Markhor")]);
        assert!(merged.contains("gtk-theme-name=Markhor"));
        assert!(!merged.contains("Yaru"));
        assert!(merged.contains("gtk-toolbar-style=icons"));
        let fresh = merge_settings_ini("", &[("gtk-theme-name", "Markhor")]);
        assert!(fresh.starts_with("[Settings]"));
    }

    #[test]
    fn text_bearing_fills_are_the_filled_pair_not_raw_accent() {
        // 2026-12-21 defect, GTK/Qt side: readable_on_hex
        // put black text on the dark blue #0a84ff, and
        // destructive hardcoded black on #ff3b30.
        let m = Metrics::default();
        for accent in ["#0a84ff", "#0071e3", "#ff453a", "#ff9f0a",
                       "#ffd60a", "#30d158", "#64d2ff", "#bf5af2",
                       "#ff375f", "#ffff00"] {
            let mut t = Theme::builtin("dark");
            t.colors.accent = accent.into();
            t.colors.selection = accent.into();
            let p = palette(&t);
            for (fill, ink) in [(&p.accent_fill, &p.on_accent),
                                (&p.selection_fill, &p.on_selection),
                                (&p.destructive_fill, &p.on_destructive)] {
                assert!(crate::contrast_ratio(fill, ink) >= 4.5,
                    "{} {} on {}", accent, ink, fill);
            }
            // White ink except genuinely light accents,
            // which keep their fill and black ink.
            let light = crate::contrast_ratio(accent, "#ffffff") <= 1.6;
            assert_eq!(p.on_accent, if light { "#000000" } else { "#ffffff" },
                "{}", accent);
            if light { assert_eq!(p.accent_fill, accent); }
            assert_eq!(p.on_destructive, "#ffffff");
            let g3 = gtk3_css(&t, &m);
            for rule in ["button:active, button:checked { background-color: @markhor_accent_fill;",
                         "button.suggested-action { background-color: @markhor_accent_fill;",
                         "menuitem:hover, modelbutton:hover { background-color: @markhor_accent_fill;",
                         "textview selection, entry selection { background-color: @markhor_selection_fill;",
                         "check:checked, radio:checked { background-color: @markhor_accent_fill;",
                         "button.destructive-action { background-color: @markhor_destructive_fill; color: @markhor_on_destructive;"] {
                assert!(g3.contains(rule), "{} missing {}", accent, rule);
            }
            // Borders, links, focus, switch and progress
            // keep the TRUE accent, and it is defined.
            assert!(g3.contains(&format!("@define-color markhor_accent {};", accent)));
            for rule in ["button:hover { border-color: @markhor_accent; }",
                         "entry:focus { border-color: @markhor_accent;",
                         "switch:checked { background-color: @markhor_accent; }",
                         "progressbar progress, scale highlight { background-color: @markhor_accent; }",
                         "link, *:link { color: @markhor_accent; }"] {
                assert!(g3.contains(rule), "{} missing {}", accent, rule);
            }
            assert!(g3.contains(&format!(
                "@define-color theme_selected_bg_color {};", p.selection_fill)));
            assert!(g3.contains(&format!(
                "@define-color theme_selected_fg_color {};", p.on_selection)));
            assert!(g3.contains(&format!("@define-color link_color {};", accent)));
            let g4 = gtk4_css(&t, &m);
            assert!(g4.contains(&format!(
                "@define-color accent_bg_color {};", p.accent_fill)));
            assert!(g4.contains(&format!(
                "@define-color accent_fg_color {};", p.on_accent)));
            assert!(g4.contains("switch:checked { background-color: @accent_color; }"));
            assert!(g4.contains(
                "progressbar progress, scale highlight { background-color: @accent_color; }"));
            assert!(g4.contains("text selection { background-color: @markhor_selection_fill;"));
            assert!(!g3.contains("color: #000000; border-color: #ff3b30"));
            assert!(!g4.contains("#ff3b30; color: #000000"));
            // USER-priority textview selection too.
            assert!(user_overrides(&t, false).contains(&format!(
                "selection {{ background-color: {}; color: {}; }}",
                p.selection_fill, p.on_selection)));
            // Qt: Highlight/HighlightedText (12/13) are
            // the pair, Link (14) the true accent.
            let qt = qt_color_scheme(&t);
            let active: Vec<&str> = qt.lines()
                .find(|l| l.starts_with("active_colors=")).unwrap()
                .trim_start_matches("active_colors=")
                .split(", ").collect();
            assert_eq!(active.len(), 21);
            assert_eq!(active[12], format!("#ff{}", &p.accent_fill[1..]));
            assert_eq!(active[13], format!("#ff{}", &p.on_accent[1..]));
            assert_eq!(active[14], format!("#ff{}", &accent[1..]));
        }
        // Light blue already clears 4.6:1: untouched.
        assert_eq!(palette(&Theme::builtin("light")).accent_fill, "#0071e3");
        // Dark blue deepens, ink is white not black.
        let dark = palette(&Theme::builtin("dark"));
        assert_ne!(dark.accent_fill, "#0a84ff");
        assert_eq!(dark.on_accent, "#ffffff");
    }

    #[test]
    fn install_writes_and_escape_removes() {
        let home = std::env::temp_dir()
            .join(format!("markhor-gtk-theme-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".config/gtk-4.0")).unwrap();
        std::fs::write(home.join(".config/gtk-4.0/gtk.css"),
            "/* user */\n").unwrap();
        let t = Theme::builtin("dark");
        let mut m = Metrics::default();
        let log = install_gtk_theme(&home, &t, &m).unwrap();
        assert!(log.contains("GTK_THEME_OK"));
        for f in ["gtk-3.0/gtk.css", "gtk-3.0/gtk-dark.css",
                  "gtk-4.0/gtk.css", "gtk-4.0/gtk-dark.css"] {
            assert!(home.join(".local/share/themes/Markhor").join(f).exists(), "{}", f);
        }
        let cfg = std::fs::read_to_string(home.join(".config/gtk-4.0/gtk.css")).unwrap();
        assert!(cfg.contains("/* user */") && cfg.contains("accent_color #0a84ff"));
        assert!(cfg.contains(&format!(
            "accent_bg_color {}", crate::filled_pair_hex("#0a84ff").0)), "{}", cfg);
        m.gtk_follow_theme = false;
        let log = install_gtk_theme(&home, &t, &m).unwrap();
        assert!(log.contains("GTK_THEME_OFF"));
        let cfg = std::fs::read_to_string(home.join(".config/gtk-4.0/gtk.css")).unwrap();
        assert!(!cfg.contains(MARK_BEGIN) && cfg.contains("/* user */"));
        let _ = std::fs::remove_dir_all(&home);
    }
}
