// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-launcher — Markpad. A full-screen translucent window with a
//! search pill and a grid of every installed application (from .desktop
//! files), toggled over IPC ("launcher" socket: launchpad / hide).
//! Typing filters the grid; Enter launches the first match; Esc closes;
//! clicking an icon launches it. Moonlight mode (Phase 3): a centred
//! panel with ranked results from markhor-search (apps, calculator, unit
//! conversion, files); Enter/click activates (apps launch, files open
//! with xdg-open).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_theme::LiveTheme;

type Conn = markhor_x11::Conn;

/// v0.0.19 entrance motion: shared markhor_appkit::Entrance on
/// markhor-theme split duration tokens (0/instant under Reduce Motion).
use markhor_appkit::Entrance;

/// (alpha, offset) for this frame. Reduce Motion is read live
/// from the current metrics, so toggling it mid-entrance (live
/// theme reload) settles the surface instantly.
fn entrance_frame(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> (f64, f64) {
    match e {
        Some(e) if m.fade_on() => { e.note_frame(); (e.alpha(), e.offset(m)) }
        _ => (1.0, 0.0),
    }
}

/// Root property the Dock follows (v0.0.31, owner defect
/// "dock is showing in launchpad"): set to 1 BEFORE Markpad
/// maps (and before the veil snapshot, so the blurred Dock is
/// not baked into the backdrop), cleared in hide() — every
/// close path (Esc, veil click, app launch, popup epoch,
/// toggle) funnels through hide(). Moonlight never sets it:
/// macOS keeps the Dock visible under Moonlight.
fn set_launchpad_open(conn: &Conn, root: Window, open: bool) {
    if let Ok(cookie) = conn.intern_atom(false, b"_MARKHOR_LAUNCHPAD_OPEN") {
        if let Ok(reply) = cookie.reply() {
            let _ = conn.change_property32(
                PropMode::REPLACE,
                root,
                reply.atom,
                AtomEnum::CARDINAL,
                &[open as u32],
            );
            let _ = conn.flush();
        }
    }
}

/// Markpad grid geometry (v0.0.31, owner defect "icons too
/// tight"): the icon is drawn at LP_ICON inside a
/// LP_ICON_SLOT box centred in the cell, so trim-normalised
/// icons (markhor-render scales opaque content to the full box)
/// keep optical padding on every side instead of filling
/// their slot edge-to-edge; the label sits LP_LABEL_GAP below
/// the slot and is padded LP_LABEL_PAD from the cell edges.
const LP_CELL_W: i32 = 128;
const LP_CELL_H: i32 = 124;
const LP_ICON_SLOT: i32 = 68;
const LP_ICON: i32 = 60;
const LP_LABEL_GAP: i32 = 8;
const LP_LABEL_PAD: i32 = 8;
/// Widest a cell grows on a large screen. The icon stays
/// LP_ICON (one cached raster per app at every resolution);
/// only the breathing room and the label width grow, the
/// way macOS spreads its 7 columns instead of leaving a
/// 896 px grid stranded in the middle of a 1920 screen.
const LP_CELL_W_MAX: i32 = 192;
/// Grid band: below the search pill (y 46, h 30) and above
/// the page-dot band, so neither can be covered by a cell.
const LP_GRID_TOP: i32 = 104;
const LP_GRID_BOTTOM: i32 = 56;

/// Markpad grid for one screen size (2026-12-19 owner QEMU
/// test: "not full screen, clipped bar, stray panel").
/// Pure, so every resolution the owner uses is asserted in
/// tests instead of eyeballed once at 1280.
///
/// The old layout was `cols = launcher_columns` at a fixed
/// 128 px cell whatever the screen was: at 1024 the 896 px
/// grid nearly touched both edges, below ~900 px it ran
/// off them, and at 1920 it was a small island. Now the
/// token is the MOST columns, the screen decides how many
/// minimum cells fit inside a tenth-of-the-screen margin,
/// and the cell widens to use the room that is left. Rows
/// are whatever fits the band, centred in it; pages (and
/// their dots) exist only when the apps overflow one page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LpLayout {
    cols: i32,
    rows: i32,
    cell_w: i32,
    gx: i32,
    gy: i32,
    per_page: usize,
    pages: usize,
}

fn lp_layout(sw: i32, sh: i32, token_cols: i32, count: usize) -> LpLayout {
    let sw = sw.max(1);
    let sh = sh.max(1);
    let side = (sw / 10).clamp(24, 220).min(sw / 4);
    let avail_w = (sw - 2 * side).max(LP_CELL_W.min(sw));
    let cols = token_cols.max(1).min((avail_w / LP_CELL_W).max(1));
    let cell_w = (avail_w / cols).clamp(1, LP_CELL_W_MAX).min(sw / cols).max(1);
    let avail_h = (sh - LP_GRID_TOP - LP_GRID_BOTTOM).max(LP_CELL_H.min(sh));
    // §6.1 Moonlight grid is 7x5 paged: rows cap at 5 even
    // on tall screens (extra height centres the grid).
    let rows = (avail_h / LP_CELL_H).clamp(1, 5);
    let per_page = (cols * rows).max(1) as usize;
    LpLayout {
        cols,
        rows,
        cell_w,
        gx: (sw - cols * cell_w) / 2,
        gy: LP_GRID_TOP + ((avail_h - rows * LP_CELL_H) / 2).max(0),
        per_page,
        pages: count.div_ceil(per_page),
    }
}

/// Moonlight result-row geometry (v0.0.31, owner defect
/// "uneven alignment on spotlight items and text"). Built on
/// markhor-render's shared list_row_layout + line_height helpers
/// (markhor-theme row/selection padding + line_height_factor
/// tokens): the selection bubble is inset symmetrically from
/// the card, the icon sits in a padded slot, title and
/// subtitle share one text x at least selection_padding_x
/// from the bubble edge, and the two-line block is centred
/// in the row with SPOT_LINE_GAP between lines.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SpotRow {
    bubble_x: f64,
    bubble_w: f64,
    row_h: i32,
    pitch: i32,
    icon_x: f64, // absolute, card coordinates
    icon_size: f64,
    text_x: f64, // absolute, card coordinates
    text_w: f64,
    title_y: i32, // relative to row top
    title_h: i32,
    sub_y: i32,
    sub_h: i32,
}

/// v0.0.215 (card-padding audit): Moonlight bubble ink pad
/// was 6/14 default and 4/9 at font17 — the row height came
/// from large_row_height alone while the two-line block
/// (line_height boxes) outgrew it. Row height now derives
/// from the block plus balanced spacing_sm padding (title
/// offset spacing_sm+2: measured ink sits ~2px above its
/// line box), pitch keeps a spacing_xs gap between bubbles,
/// and the header/first-row/empty heights grow by the same
/// font delta theme derive uses. Default: row 53 (was 50),
/// pitch 57 (was 54), header exact.
fn spot_font_delta(m: &markhor_theme::Metrics) -> i32 {
    (m.font_size.ceil() as i32 - 11).max(0)
}
fn spot_block_h(m: &markhor_theme::Metrics) -> i32 {
    let title_h = markhor_render::line_height(m, m.font_size + 1.0).ceil() as i32;
    let sub_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32;
    title_h + SPOT_LINE_GAP + sub_h
}
fn spot_title_y(m: &markhor_theme::Metrics) -> i32 { m.spacing_sm.max(0) + 2 }
fn spot_row_h(m: &markhor_theme::Metrics) -> i32 {
    spot_title_y(m) + spot_block_h(m) + m.spacing_sm.max(0)
}
fn spot_row_pitch(m: &markhor_theme::Metrics) -> i32 {
    m.large_row_height.max(spot_row_h(m) + m.spacing_xs.max(0))
}
fn spot_first_row_y(m: &markhor_theme::Metrics) -> i32 { 66 + spot_font_delta(m) }
const SPOT_LINE_GAP: i32 = 4;
const SPOT_ICON_SIZE: f64 = 34.0;

fn spot_row_layout(pw: i32, m: &markhor_theme::Metrics) -> SpotRow {
    // Row rect 12..pw-12: list_row_layout insets the bubble a
    // further max(row_padding_x - selection_padding_x, 4), so
    // with the default tokens the bubble is 16..pw-16 — 10 px
    // inside the card (6..pw-6) on BOTH sides. (The old
    // hand-rolled bubble was 14..pw-26: 8 px left, 20 px right.)
    let l = markhor_render::list_row_layout(
        m,
        12.0,
        0.0,
        (pw - 24) as f64,
        spot_row_h(&m) as f64,
        true,
        SPOT_ICON_SIZE,
    );
    // Two-line block centred in the row, line heights from the
    // shared line_height helper.
    let title_h = markhor_render::line_height(m, m.font_size + 1.0).ceil() as i32;
    let sub_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32;
    let title_y = spot_title_y(m);
    SpotRow {
        bubble_x: l.bubble_x,
        bubble_w: l.bubble_w,
        row_h: spot_row_h(&m),
        pitch: spot_row_pitch(&m),
        icon_x: l.icon_x,
        icon_size: l.icon_size,
        text_x: l.text_x,
        text_w: l.text_max_w,
        title_y,
        title_h,
        sub_y: title_y + title_h + SPOT_LINE_GAP,
        sub_h,
    }
}

/// Panel height for `n` result rows (content-sized, as before).
/// R167: one Moonlight card width everywhere. Window
/// sizing clamped the token to screen width while draw/
/// scrollbar/wheel clamped to 4096, so on a small screen
/// with a wide token the card drew wider than its
/// window and the scrollbar sat off-card unreachable.
fn spot_width(token: i32, screen_w: i32) -> i32 {
    token.clamp(320, screen_w.max(320).min(4096))
}

fn spot_panel_height(n: i32, empty_note: bool, m: &markhor_theme::Metrics) -> i32 {
    if n > 0 {
        spot_first_row_y(m) + (n - 1) * spot_row_pitch(m)
            + spot_row_h(m) + m.spacing_md.max(0)
    } else if empty_note {
        130 + spot_font_delta(m)
    } else {
        76 + spot_font_delta(m)
    }
}

/// v0.0.92 Moonlight results scrollbar. Audit: spot_draw
/// painted spot_results .take(8) while markhor-search can
/// return more (up to 6 apps + 3 notes + contacts + 5
/// files), so every result past the 8th was unreachable —
/// no scroll, and Enter always activated the first row.
/// The same 8-row viewport now genuinely scrolls in row
/// units with the shared appkit scrollbar math, one
/// geometry helper shared by painting and the press
/// hit-test, mirroring Clock suggestions (v0.0.91).
/// Layout is identical when every result fits (no thumb):
/// the 6 px thumb sits in the card gutter right of the
/// row bubbles (bubble ends pw-16, card edge pw-6).
/// Rows keep their absolute result index in spot_hits,
/// so a scrolled row activates the correct result; a
/// query change resets offset and selection, and
/// Up/Down move the selection with the scroll following.
const SPOT_VISIBLE: i32 = 8;

fn spot_max_off(total: usize) -> i32 {
    (total as i32 - SPOT_VISIBLE).max(0)
}

struct SpotScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn spot_scrollbar(pw: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<SpotScrollbar> {
    let max_off = spot_max_off(total);
    if max_off <= 0 {
        return None;
    }
    let track_y = spot_first_row_y(m);
    let track_h = (SPOT_VISIBLE - 1) * spot_row_pitch(m) + spot_row_h(m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, SPOT_VISIBLE, max_off, off.clamp(0, max_off));
    Some(SpotScrollbar {
        track_x: pw - 14, track_y, track_h,
        thumb_y, thumb_h, max_off, page: SPOT_VISIBLE,
    })
}

/// Scroll offset that keeps `sel` inside the 8-row
/// viewport, moving only when the selection leaves it.
fn spot_follow(sel: i32, off: i32, total: usize) -> i32 {
    let max_off = spot_max_off(total);
    let mut off = off.clamp(0, max_off);
    if sel < off {
        off = sel;
    } else if sel >= off + SPOT_VISIBLE {
        off = sel - SPOT_VISIBLE + 1;
    }
    off.clamp(0, max_off)
}

fn entrance_active(e: Option<&Entrance>, m: &markhor_theme::Metrics) -> bool {
    m.fade_on() && e.map(|e| e.active() && e.due(m.frame_interval_ms(false))).unwrap_or(false)
}

/// A Moonlight row's resolved icon (v0.0.36): resolved once per
/// frame so it can be hashed into the row node's version.
#[derive(Clone)]
enum SpotRowIcon {
    App(String, String, String), // icon, name, categories
    Icon(String, String),        // icon, label
}

/// Spotlight preview pane width (macOS right-hand preview).
const SPOT_PREVIEW_W: i32 = 264;
fn spot_preview_w(base_pw: i32, screen_w: i32, has_results: bool) -> i32 {
    if has_results && screen_w >= base_pw + SPOT_PREVIEW_W + 32 {
        SPOT_PREVIEW_W
    } else {
        0
    }
}

fn fmt_bytes(n: u64) -> String {
    if n < 1024 { format!("{} B", n) }
    else if n < 1024 * 1024 { format!("{:.1} KB", n as f64 / 1024.0) }
    else if n < 1024 * 1024 * 1024 { format!("{:.1} MB", n as f64 / 1048576.0) }
    else { format!("{:.2} GB", n as f64 / 1073741824.0) }
}

/// Preview detail lines for the selected result: real
/// metadata (file size/path, app comment/categories,
/// full definition), never placeholder text.
fn spot_preview_lines(r: &markhor_search::ResultItem,
    apps: &[markhor_core::apps::AppEntry]) -> Vec<String> {
    match r.kind.as_str() {
        "file" => {
            let path = std::path::Path::new(&r.action);
            let mut lines = vec![if path.is_dir() { "Folder".into() } else { "File".into() }];
            if let Ok(md) = std::fs::metadata(path) {
                if md.is_file() { lines.push(format!("Size  {}", fmt_bytes(md.len()))); }
            }
            if let Some(parent) = path.parent() {
                lines.push(parent.to_string_lossy().to_string());
            }
            if !r.subtitle.is_empty() && !r.subtitle.starts_with('/') {
                lines.push(r.subtitle.clone());
            }
            lines.push("Enter opens \u{b7} Ctrl+Enter reveals".into());
            lines
        }
        "app" => {
            let app = r.action.strip_prefix("appid:")
                .and_then(|id| apps.iter().find(|a| a.id == id));
            match app {
                Some(a) => {
                    let mut lines = vec!["Application".to_string()];
                    if !a.comment.is_empty() { lines.push(a.comment.clone()); }
                    let cats: Vec<&str> = a.categories.split(';').filter(|c| !c.is_empty()).collect();
                    if !cats.is_empty() { lines.push(cats.join(" \u{b7} ")); }
                    lines.push("Enter opens \u{b7} Ctrl+Enter reveals".into());
                    lines
                }
                None => vec![r.subtitle.clone()],
            }
        }
        "define" => vec![r.subtitle.clone(), "Enter copies the definition".into()],
        "calc" | "convert" => vec![r.subtitle.clone(), "Enter copies the result".into()],
        "web" => vec!["Opens in your default browser".into(), r.action.clone()],
        _ => vec![r.subtitle.clone()],
    }
}

/// Moonlight card background in card coordinates (shadow +
/// frosted glass / fallback fill + border). The comp-off
/// wallpaper backdrop is painted by the caller in window
/// coordinates before translating to card origin.
#[allow(clippy::too_many_arguments)]
fn spot_paint_card(
    ctx: &cairo::Context,
    m: &markhor_theme::Metrics,
    t: &markhor_theme::Theme,
    pw: i32,
    ph: i32,
    mg: i32,
    bg: Option<&cairo::ImageSurface>,
    spot_x: i32,
    spot_y: i32,
) {
    if mg > 0 {
        markhor_render::draw_shadow(ctx, m, 6.0, 6.0, (pw - 12) as f64, (ph - 12) as f64, m.radius_xl);
    } else {
        // v0.0.53 comp-off: opaque card filling the window
        // (window shaped to it), no backdrop/frost.
        markhor_render::fill_rounded(ctx, 0.0, 0.0, pw as f64, ph as f64, m.radius_xl, t.colors.c(&t.colors.surface).with_alpha(1.0));
        markhor_render::stroke_rounded(ctx, 0.0, 0.0, pw as f64, ph as f64, m.radius_xl, t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
        return;
    }
    // Frosted glass (v0.0.7): blurred desktop snapshot under a
    // surface tint at the translucency_alpha token; the old
    // near-opaque 0.97 fill is the no-snapshot fallback.
    if let Some(bg) = bg {
        ctx.save().unwrap();
        markhor_render::rounded_rect(ctx, 6.0, 6.0, (pw - 12) as f64, (ph - 12) as f64, m.radius_xl);
        ctx.clip();
        let _ = ctx.set_source_surface(bg, -(spot_x as f64), -(spot_y as f64));
        let _ = ctx.paint();
        ctx.restore().unwrap();
        markhor_render::fill_rounded(ctx, 6.0, 6.0, (pw - 12) as f64, (ph - 12) as f64, m.radius_xl, t.colors.c(&t.colors.surface).with_alpha(m.effective_translucency_alpha()));
    } else {
        markhor_render::fill_rounded(ctx, 6.0, 6.0, (pw - 12) as f64, (ph - 12) as f64, m.radius_xl, t.colors.c(&t.colors.surface).with_alpha(m.popup_card_alpha(false)));
    }
    markhor_render::stroke_rounded(ctx, 6.0, 6.0, (pw - 12) as f64, (ph - 12) as f64, m.radius_xl, t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
}

/// Owner #13: Moonlight header geometry. The card top is
/// y=6 and the separator y=58+delta, so the header band
/// centre is 32+delta/2. The old paint ink-centred the text
/// in box (8, 44+delta) — centre 30+delta/2, already 2 px
/// high — and ink-centring cap-height placeholder text
/// ("Moonlight Search", no descenders) sat it higher still
/// and made the baseline jump when typing started. macOS
/// centres by font metrics: baseline = band centre +
/// (ascent-descent)/2, identical for placeholder and query.
fn spot_header_centre(m: &markhor_theme::Metrics) -> f64 {
    32.0 + spot_font_delta(m) as f64 / 2.0
}
fn spot_header_baseline(m: &markhor_theme::Metrics, ascent: f64, descent: f64) -> f64 {
    // -1 optical: pure metric centring measured +2.0 px
    // ink-centre vs band centre in the Xvfb screenshot
    // (was -2.5 px before); -1 lands it at ~+1.
    spot_header_centre(m) + (ascent - descent) / 2.0 - 1.0
}

/// Moonlight query header in card coordinates.
fn spot_paint_header(ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, pw: i32, query: &str) {
    // Grayscale AA: header/row text lives on a transparent
    // retained node raster over the frosted card; subpixel
    // (LCD) masks lose their per-channel alpha in the
    // premultiplied raster and fringe when composited.
    // Grayscale is also what translucent surfaces should use.
    let mut fo = cairo::FontOptions::new().unwrap();
    fo.set_antialias(cairo::Antialias::Gray);
    ctx.set_font_options(&fo);
    let shown = if query.is_empty() { "Moonlight Search".to_string() } else { query.to_string() };
    let col = if query.is_empty() {
        t.colors.c(&t.colors.text_secondary)
    } else {
        t.colors.c(&t.colors.text)
    };
    // Owner #13: metric-centred baseline in the true band
    // (see spot_header_baseline), magnifier at the left like
    // macOS Spotlight, caret after a typed query.
    let delta = spot_font_delta(m) as f64;
    let centre = spot_header_centre(m);
    let size = m.font_size + 7.0;
    // Magnifier: ring + handle, centred on the band.
    let ink = t.colors.c(&t.colors.text_secondary);
    markhor_render::set(ctx, ink);
    ctx.set_line_width(2.0);
    ctx.arc(34.0, centre - 1.0, 7.0, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    ctx.move_to(39.0, centre + 4.0);
    ctx.line_to(44.0, centre + 9.0);
    let _ = ctx.stroke();
    let (_, _, _, _, baseline_rel, ascent, descent) =
        markhor_render::text_ink(ctx, &m.font_family, size, markhor_render::Weight::Normal, &shown);
    let baseline = spot_header_baseline(m, ascent, descent);
    let text_x = 56.0;
    let tw = markhor_render::draw_text(ctx, text_x, baseline - baseline_rel, &m.font_family, size, markhor_render::Weight::Normal, col, &shown);
    if !query.is_empty() {
        markhor_render::fill_rounded(ctx, text_x + tw + 2.0, baseline - ascent, 1.5, ascent + descent, 0.75, t.colors.c(&t.colors.accent));
    }
    markhor_render::fill_rounded(ctx, 16.0, 58.0 + delta, (pw - 32) as f64, 1.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.7));
}

/// One Moonlight result row in card coordinates (`y` = row top).
#[allow(clippy::too_many_arguments)]
fn spot_paint_row(
    ctx: &cairo::Context,
    icons: &mut markhor_render::IconCache,
    m: &markhor_theme::Metrics,
    t: &markhor_theme::Theme,
    row: &SpotRow,
    y: i32,
    selected: bool,
    r: &markhor_search::ResultItem,
    icon: &SpotRowIcon,
) {
    if selected {
        markhor_render::draw_selection_bubble(ctx, row.bubble_x, y as f64, row.bubble_w, row.row_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
    }
    let icon_y = y as f64 + (row.row_h as f64 - row.icon_size) / 2.0;
    match icon {
        SpotRowIcon::App(icon, name, cats) => {
            icons.draw_icon_app(ctx, icon, name, cats, row.icon_x, icon_y, row.icon_size);
        }
        SpotRowIcon::Icon(icon, label) => {
            icons.draw_icon(ctx, icon, label, row.icon_x, icon_y, row.icon_size);
        }
    }
    // Grayscale AA, as in spot_paint_header.
    let mut fo = cairo::FontOptions::new().unwrap();
    fo.set_antialias(cairo::Antialias::Gray);
    ctx.set_font_options(&fo);
    // Title/subtitle share one x; the two-line block is centred
    // in the row (spot_row_layout).
    markhor_render::draw_text_box_vcenter(ctx, row.text_x, (y + row.title_y) as f64, row.text_w, row.title_h as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &r.title, false);
    markhor_render::draw_text_box_vcenter(ctx, row.text_x, (y + row.sub_y) as f64, row.text_w, row.sub_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &r.subtitle, false);
}

/// 2026-12-20 audit S6-015/021: Moonlight cache key. The old
/// cache was keyed on the query alone and only cleared on an
/// apps rescan, so a file created mid-session stayed invisible
/// and cached results ignored the Settings category toggles
/// all session. Now the key carries the search.toml contents
/// and entries live 2 s (backspace-and-retype stays instant;
/// anything a human does between queries is seen), and the
/// cache is cleared on every Moonlight open.
fn spot_cache_key(query: &str) -> String {
    let toggles = std::fs::read_to_string(markhor_core::config_file("search.toml")).unwrap_or_default();
    format!("{}\u{1}{}", toggles, query)
}
const SPOT_CACHE_TTL_MS: u128 = 2000;

/// S6-012: the program a Create-Launcher command will run —
/// first token, skipping VAR=value prefixes and a leading
/// `env`, honouring simple quotes. None for an empty command.
fn command_program(command: &str) -> Option<String> {
    let mut rest = command.trim();
    loop {
        if rest.is_empty() {
            return None;
        }
        let (tok, tail) = if let Some(q) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\'')) {
            let end = q.find(['"', '\'']).unwrap_or(q.len());
            (q[..end].to_string(), q[end..].trim_start_matches(['"', '\'']).trim_start())
        } else {
            match rest.split_once(char::is_whitespace) {
                Some((a, b)) => (a.to_string(), b.trim_start()),
                None => (rest.to_string(), ""),
            }
        };
        let is_assign = tok.split_once('=').map(|(k, _)| {
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }).unwrap_or(false);
        if tok == "env" || is_assign {
            rest = tail;
            continue;
        }
        return Some(tok);
    }
}

/// S6-006: dock.toml pinned list, seeded with the Dock's own
/// defaults when the file has none (appending to an empty list
/// would silently drop every default pin).
fn dock_pinned() -> Vec<String> {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"));
    v.get("pinned").and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
        .filter(|a: &Vec<String>| !a.is_empty())
        .unwrap_or_else(|| vec!["files".into(), "launchpad".into(), "terminal".into(), "firefox".into(), "settings".into()])
}

fn set_dock_pinned(pinned: &[String]) {
    let path = markhor_core::config_file("dock.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v.as_object_mut().unwrap().insert("pinned".into(), serde_json::json!(pinned));
    let _ = markhor_core::write_toml_json(&path, &v);
}

/// Markpad folders + custom order (macOS Launchpad model):
/// persisted in launchpad.toml as {order:[token...],
/// folders:[{name, apps:[id...]}]} where a token is an app
/// id or "folder:<name>". Default (no file) is the scan's
/// alphabetical order; new apps append alphabetically,
/// vanished ids drop out, foldered apps leave the top grid
/// but stay findable by search. Pure helpers, unit-tested.
#[derive(Clone, Debug, PartialEq)]
struct LpFolder { name: String, apps: Vec<String> }

#[derive(Clone, Copy, Debug, PartialEq)]
enum LpItem { App(usize), Folder(usize) }

fn lp_load() -> (Vec<String>, Vec<LpFolder>) {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("launchpad.toml"));
    let order = v.get("order").and_then(|o| o.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|t| t.to_string())).collect())
        .unwrap_or_default();
    let folders = v.get("folders").and_then(|f| f.as_array())
        .map(|a| a.iter().filter_map(|f| {
            let name = f.get("name")?.as_str()?.to_string();
            let apps = f.get("apps").and_then(|x| x.as_array())
                .map(|x| x.iter().filter_map(|y| y.as_str().map(|t| t.to_string())).collect())
                .unwrap_or_default();
            Some(LpFolder { name, apps })
        }).collect())
        .unwrap_or_default();
    (order, folders)
}

fn lp_save(order: &[String], folders: &[LpFolder]) {
    let v = serde_json::json!({
        "order": order,
        "folders": folders.iter().map(|f| serde_json::json!({"name": f.name, "apps": f.apps})).collect::<Vec<_>>(),
    });
    let _ = markhor_core::write_toml_json(&markhor_core::config_file("launchpad.toml"), &v);
}

/// Top-grid items from apps+order+folders. `apps` is the
/// alphabetical scan; foldered ids are excluded from the
/// top level. Tokens naming vanished apps/folders drop;
/// unlisted items append (folders first in folder order,
/// then apps alphabetically) so nothing is ever hidden.
fn lp_items(apps: &[markhor_core::apps::AppEntry], order: &[String], folders: &[LpFolder]) -> Vec<LpItem> {
    let foldered: std::collections::HashSet<&str> =
        folders.iter().flat_map(|f| f.apps.iter().map(|a| a.as_str())).collect();
    let mut out: Vec<LpItem> = Vec::new();
    let mut seen_app = std::collections::HashSet::new();
    let mut seen_folder = std::collections::HashSet::new();
    for tok in order {
        if let Some(name) = tok.strip_prefix("folder:") {
            if let Some(fi) = folders.iter().position(|f| f.name == name) {
                if seen_folder.insert(fi) { out.push(LpItem::Folder(fi)); }
            }
        } else if !foldered.contains(tok.as_str()) {
            if let Some(ai) = apps.iter().position(|a| a.id == *tok) {
                if seen_app.insert(ai) { out.push(LpItem::App(ai)); }
            }
        }
    }
    for (fi, _) in folders.iter().enumerate() {
        if seen_folder.insert(fi) { out.push(LpItem::Folder(fi)); }
    }
    for (ai, a) in apps.iter().enumerate() {
        if !foldered.contains(a.id.as_str()) && seen_app.insert(ai) {
            out.push(LpItem::App(ai));
        }
    }
    out
}

/// Token list naming every top item in display order —
/// what a reorder/folder edit persists.
fn lp_tokens(items: &[LpItem], apps: &[markhor_core::apps::AppEntry], folders: &[LpFolder]) -> Vec<String> {
    items.iter().map(|it| match it {
        LpItem::App(ai) => apps[*ai].id.clone(),
        LpItem::Folder(fi) => format!("folder:{}", folders[*fi].name),
    }).collect()
}

/// Move the item at `from` to slot `to` (clamped).
fn lp_reorder(items: &mut Vec<LpItem>, from: usize, to: usize) {
    if from >= items.len() || items.is_empty() { return; }
    let to = to.min(items.len() - 1);
    if from == to { return; }
    let it = items.remove(from);
    items.insert(to, it);
}

/// Folder name from the shared category when both apps
/// agree on a known one, else "Folder" (macOS naming).
fn lp_folder_name(a_cats: &str, b_cats: &str) -> String {
    for (cat, label) in [("Utility", "Utilities"), ("Development", "Development"),
        ("Graphics", "Graphics"), ("AudioVideo", "Media"), ("Game", "Games"),
        ("Office", "Productivity"), ("Network", "Internet"), ("System", "System"),
        ("Education", "Education")] {
        if a_cats.split(';').any(|c| c == cat) && b_cats.split(';').any(|c| c == cat) {
            return label.to_string();
        }
    }
    "Folder".to_string()
}

/// Unique folder name ("Folder", "Folder 2", ...).
fn lp_unique_name(base: &str, folders: &[LpFolder]) -> String {
    if !folders.iter().any(|f| f.name == base) { return base.to_string(); }
    for n in 2..100 {
        let cand = format!("{} {}", base, n);
        if !folders.iter().any(|f| f.name == cand) { return cand; }
    }
    base.to_string()
}

struct Launcher {
    conn: Conn,
    screen: usize,
    root: Window,
    win: Window,
    atoms: markhor_x11::Atoms,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    visual: Visualid,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    colormap: Colormap,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    apps: Vec<markhor_core::apps::AppEntry>,
    query: String,
    visible: bool,
    page: usize,
    /// Blurred snapshot of the composited desktop taken when Markpad
    /// opens (None = snapshot unavailable, fall back to the flat veil).
    veil_bg: Option<cairo::ImageSurface>,
    hits: Vec<(i32, i32, i32, i32, usize)>, // x,y,w,h, app index (into filtered list)
    /// Page-dot hit rects (v0.0.8): x,y,w,h, page number.
    dot_hits: Vec<(i32, i32, i32, i32, usize)>,
    /// Apps per page, recomputed by draw() (event handlers need it).
    per_page: usize,
    /// Button-1 press x on the Markpad window, for drag paging.
    press_x: Option<i32>,
    /// In-flight page slide (smooth scrolling token): from page,
    /// direction (+1 = forward), start time.
    slide: Option<(usize, i32, std::time::Instant)>,
    filtered: Vec<usize>,
    // Moonlight state.
    spot_win: Window,
    spot_visible: bool,
    spot_query: String,
    spot_results: Vec<markhor_search::ResultItem>,
    spot_hits: Vec<(i32, i32, i32, i32, usize)>, // x,y,w,h, result index
    // v0.0.92: results scrollbar (row units) + selection.
    spot_scroll: i32,
    spot_sel: i32,
    spot_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_spot_scroll: std::time::Instant,
    /// Frosted backdrop snapshot for Moonlight (v0.0.7), taken before
    /// the panel maps; None = fall back to the near-opaque fill.
    spot_bg: Option<cairo::ImageSurface>,
    spot_x: i32,
    spot_y: i32,
    spot_h: i32,
    /// v0.1.4 stage 2: results height easing (current px,
    /// target, last frame, frames this run). 0 = snap (open).
    spot_h_cur: f64,
    spot_h_target: i32,
    spot_h_at: Option<std::time::Instant>,
    spot_h_frames: u32,
    spot_h_start: Option<std::time::Instant>,
    /// Item P1: Moonlight's live margin (0 under comp-off), fixed
    /// at show time so draw/hit-test agree with the window size.
    spot_mg: i32,
    /// Item P8: popup epoch + grab state for both surfaces.
    epoch: u32,
    epoch_atom: Atom,
    spot_grabbed: bool,
    /// v0.0.19 entrance motion: Markpad (MotionKind::Markpad)
    /// and Moonlight (MotionKind::Moonlight).
    entrance: Option<Entrance>,
    spot_entrance: Option<Entrance>,
    /// v0.0.28: app scan + Moonlight result caches. scan() parses
    /// every .desktop file; it ran on EVERY Markpad/Moonlight
    /// open, and search() walked $HOME on every keystroke.
    /// v0.0.56: invalidation is by scan_stamp (install/edit/remove
    /// of a .desktop file), not a 60 s TTL — the TTL hid a newly
    /// installed app from Markpad/Moonlight for up to a minute.
    apps_stamp: u64,
    /// v0.0.38: retained Markpad scene (veil + pill +
    /// per-app cells + dots; see draw()).
    lp_scene: markhor_render::scene::Scene,
    /// Bumped per veil snapshot so the veil node notices a
    /// fresh backdrop.
    veil_gen: u64,
    lp_prev_animating: bool,
    spot_prev_alpha: f64,
    lp_exposes: u32,
    /// v0.0.36: retained-mode Moonlight scene (card + header
    /// + per-row nodes; see spot_draw).
    spot_scene: markhor_render::scene::Scene,
    /// Bumped per backdrop snapshot so row/card versions
    /// notice a fresh frosted background.
    spot_bg_gen: u64,
    spot_exposes: u32,
    /// v0.0.53: next Expose burst is our own shape/resize;
    /// content was just presented at final geometry, so do
    /// not invalidate (full re-present) for it.
    spot_self_expose: bool,
    spot_cache: std::collections::HashMap<String, (std::time::Instant, Vec<markhor_search::ResultItem>)>,
    /// R86: Moonlight search + .desktop rescan run on
    /// worker threads; results arrive on these channels
    /// and are applied by poll_workers (stale query
    /// results dropped). The UI thread never walks $HOME
    /// or parses .desktop files on a keystroke/open.
    spot_rx: Option<std::sync::mpsc::Receiver<(String, Vec<markhor_search::ResultItem>, bool, u128)>>,
    apps_rx: Option<std::sync::mpsc::Receiver<(u64, Vec<markhor_core::apps::AppEntry>)>>,
    /// v0.0.224 server keymap snapshot, refreshed on
    /// every show (RDP layout is not evdev: hardcoded
    /// 111/116 made Moonlight arrows dead there).
    keymap: Option<markhor_appkit::Keymap>,
    /// Size the Markpad window was last CONFIGURED to.
    /// The window used to be created once at the
    /// connect-time screen size and never resized, while
    /// draw() laid out for the live size — so any display
    /// that changed after login (QEMU auto-resize to the
    /// host window, xrandr, an RDP client resize, a
    /// monitor hotplug) got a Markpad clipped to the old
    /// rectangle with the menu bar clock and the desktop
    /// widgets showing in the uncovered strip. The panel,
    /// Dock and desktop all followed resizes; this was the
    /// one shell window that did not, and resize-proof.sh
    /// never started the launcher. Owner QEMU screenshot
    /// 2026-12-19, reproduced on Xvnc (1024x768 session ->
    /// 1280x720: launcher still 1024x768).
    lp_size: (i32, i32),
    /// Cached blurred wallpaper veil (key, surface) for
    /// when no desktop snapshot is available at all.
    /// Decoded once per wallpaper/size, never per frame.
    wp_veil: Option<(String, cairo::ImageSurface)>,
    /// Idle icon prewarm: next app to rasterise, and when
    /// the process started (session start is busy enough).
    prewarm_idx: usize,
    /// (icon theme, mac remap) the prewarm ran under; a
    /// Light/Dark switch does not clear the icon cache and
    /// must not restart the warm-up either.
    prewarm_sig: (String, bool),
    started: std::time::Instant,
    /// S6-006: Markpad right-click menu + its app index.
    menu: markhor_appkit::ContextMenu,
    menu_app: Option<usize>,
    /// Folders/custom order/selection/drag (see LpFolder).
    lp_order: Vec<String>,
    lp_folders: Vec<LpFolder>,
    items: Vec<LpItem>,
    lp_sel: usize,
    lp_cols: i32,
    open_folder: Option<usize>,
    menu_folder: Option<usize>,
    lp_rename: Option<(usize, String)>,
    /// Pending press: (item pos, x, y). Release decides
    /// click (launch/open) vs drag (reorder/folder).
    lp_press: Option<(usize, i32, i32)>,
    /// Active drag: (item pos, cur x, cur y).
    lp_drag: Option<(usize, i32, i32)>,
    /// Drop target while dragging: (item pos, into-folder).
    lp_drop: Option<(usize, bool)>,
}

/// (v0.0.7: the blur implementation moved to markhor_render::blur_surface so
/// every frosted surface — Markpad, Moonlight, Control Hub,
/// Notice Center, Mission Deck — shares one implementation,
/// parameterised by the blur_divisor token.)

/// Full-screen veil blur: downscale by the blur_divisor
/// token, then come back up in doublings. The shared
/// one-step blur_surface is right for a card, but at full
/// screen a single 16x bilinear upscale shows its 80x45
/// source as visible blocks (2026-12-19 proof shot: the
/// Highlands ridge was a staircase of squares behind the
/// grid). Doubling steps are the standard cheap gaussian
/// approximation; the intermediate surfaces sum to less
/// than the final one, and this runs once per open.
fn veil_blur(src: &cairo::ImageSurface, sw: i32, sh: i32, divisor: i32) -> cairo::ImageSurface {
    let divisor = divisor.max(1);
    let mut cur = markhor_render::new_surface((sw / divisor).max(1), (sh / divisor).max(1));
    {
        if let Ok(ctx) = cairo::Context::new(&cur) {
            ctx.scale(cur.width() as f64 / sw.max(1) as f64,
                      cur.height() as f64 / sh.max(1) as f64);
            let pat = cairo::SurfacePattern::create(src);
            pat.set_filter(cairo::Filter::Good);
            let _ = ctx.set_source(&pat);
            let _ = ctx.paint();
        }
    }
    while cur.width() < sw || cur.height() < sh {
        let (nw, nh) = ((cur.width() * 2).min(sw).max(1), (cur.height() * 2).min(sh).max(1));
        let next = markhor_render::new_surface(nw, nh);
        if let Ok(ctx) = cairo::Context::new(&next) {
            ctx.scale(nw as f64 / cur.width().max(1) as f64,
                      nh as f64 / cur.height().max(1) as f64);
            let pat = cairo::SurfacePattern::create(&cur);
            pat.set_filter(cairo::Filter::Bilinear);
            let _ = ctx.set_source(&pat);
            let _ = ctx.paint();
        }
        cur = next;
    }
    cur
}

/// Folder tile: frosted rounded square with up to four
/// mini app icons (macOS Launchpad folder look), drawn in
/// an LP_ICON box at the node origin.
fn paint_folder_icon(ctx: &cairo::Context, icons: &mut markhor_render::IconCache,
    m: &markhor_theme::Metrics, t: &markhor_theme::Theme,
    folder: &LpFolder, apps: &[markhor_core::apps::AppEntry]) {
    let s = LP_ICON as f64;
    markhor_render::fill_rounded(ctx, 0.0, 0.0, s, s, m.radius_lg,
        t.colors.c(&t.colors.surface).with_alpha(0.82));
    markhor_render::stroke_rounded(ctx, 0.5, 0.5, s - 1.0, s - 1.0, m.radius_lg,
        t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
    let mini = 25.0;
    let gap = (s - 2.0 * mini) / 3.0;
    for (i, id) in folder.apps.iter().take(4).enumerate() {
        if let Some(a) = apps.iter().find(|a| a.id == *id) {
            let x = gap + (i % 2) as f64 * (mini + gap);
            let y = gap + (i / 2) as f64 * (mini + gap);
            icons.draw_icon_app(ctx, &a.icon, &a.name, &a.categories, x, y, mini);
        }
    }
}

impl Launcher {
    /// Frosted-glass veil, the macOS Markpad look (PLAN §1: "full-screen
    /// blurred veil"): snapshot the compositor's already-painted overlay
    /// with GetImage (the same read ovdump.rs uses for screenshots),
    /// heavy-blur it by downscale/upscale, and paint it as the
    /// background under the translucent white overlay. The blur is what
    /// makes text unreadable underneath; the flat white overlay alone
    /// left the terminal text sharp (measured 2026-12-09: uniform
    /// ~53% white over the whole screen, every probe point changed).
    /// Taken BEFORE the launcher maps, so the launcher itself is never
    /// in the snapshot; cached for the open session (typing redraws
    /// reuse it) and re-taken on every open. Any failure returns None
    /// and draw() falls back to the flat veil — Markpad never fails
    /// to open because the snapshot did.
    fn snapshot_veil(&self) -> Option<cairo::ImageSurface> {
        let ov = markhor_render::overlay_window(&self.conn, self.root, &self.atoms);
        let snap = markhor_render::snapshot_overlay(&self.conn, self.screen, ov)?;
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        Some(veil_blur(&snap, sw as i32, sh as i32, self.theme.metrics.blur_divisor))
    }

    /// The Markpad backdrop, and where it came from
    /// (2026-12-19: "opaque black, no transparency").
    ///
    /// `frosted_background` only ever read the compositor
    /// OVERLAY, so with the compositor off — QEMU, software
    /// rendering, XRDP, i.e. most of the machines the owner
    /// actually tests on — it returned None and draw()
    /// filled the veil at alpha 1.0: a flat (30,30,30) slab,
    /// exactly the screenshot. Three sources, best first:
    ///
    /// 1. overlay — compositor on, the real composited
    ///    desktop, blurred (unchanged);
    /// 2. root — compositor off, GetImage on the root IS
    ///    the screen: X has already painted every window
    ///    into the framebuffer. One GetImage plus the
    ///    downscale/upscale blur, once per open. This is a
    ///    static snapshot, not live alpha (X11 without a
    ///    compositor has none), and it is the honest
    ///    equivalent macOS itself fakes: the desktop you
    ///    were just looking at, blurred and dimmed. It is
    ///    also why this is not a wallpaper slice — a slice
    ///    over an open window shows wallpaper where the
    ///    window is, the stale-partial-render defect
    ///    v0.0.53 removed from every card. It doubles as
    ///    the compositor-on rescue when the overlay is
    ///    still the pre-resize size and its GetImage fails;
    /// 3. wallpaper — no snapshot readable at all: the
    ///    current Space's wallpaper through the shared
    ///    renderer, blurred, CACHED by spec+size so the
    ///    2560x1440 decode happens once, not per open and
    ///    never per frame.
    ///
    /// None only if all three fail, and then the flat veil.
    /// Callers must take this BEFORE Markpad maps.
    fn veil_backdrop(&mut self) -> (Option<cairo::ImageSurface>, &'static str) {
        if let Some(bg) = self.snapshot_veil() {
            return (Some(bg), "overlay");
        }
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (sw, sh) = (sw as i32, sh as i32);
        if let Some(snap) = markhor_render::snapshot_overlay(&self.conn, self.screen, self.root) {
            return (
                Some(veil_blur(&snap, sw, sh, self.theme.metrics.blur_divisor)),
                "root",
            );
        }
        let spec = markhor_theme::wallpaper::Store::load()
            .effective(markhor_x11::current_desktop(&self.conn, self.screen), &self.theme.theme);
        let key = format!("{}|{}x{}|{}", spec.key(), sw, sh, self.theme.metrics.blur_divisor);
        if let Some((k, surf)) = &self.wp_veil {
            if *k == key {
                return (Some(surf.clone()), "wallpaper-cached");
            }
        }
        let target = markhor_render::new_surface(sw, sh);
        let painted = cairo::Context::new(&target)
            .map(|ctx| {
                markhor_render::paint_wallpaper(
                    &ctx, &spec, &self.theme.theme, 0.0, 0.0, sw as f64, sh as f64)
            })
            .unwrap_or(false);
        if !painted {
            return (None, "none");
        }
        let blurred = veil_blur(&target, sw, sh, self.theme.metrics.blur_divisor);
        self.wp_veil = Some((key, blurred.clone()));
        (Some(blurred), "wallpaper")
    }

    /// Configure the Markpad window to the live screen.
    /// Called on every open and whenever draw() sees the
    /// size move, so the window can never again be the
    /// rectangle the display had at login. Returns whether
    /// it changed (the retained present is then void).
    fn ensure_lp_window(&mut self, sw: i32, sh: i32) -> bool {
        if self.lp_size == (sw, sh) {
            return false;
        }
        let _ = self.conn.configure_window(
            self.win,
            &ConfigureWindowAux::new()
                .x(0)
                .y(0)
                .width(sw.max(1) as u32)
                .height(sh.max(1) as u32),
        );
        println!("MARKPAD_RESIZE from={}x{} to={}x{}", self.lp_size.0, self.lp_size.1, sw, sh);
        self.lp_size = (sw, sh);
        self.lp_scene.invalidate_present();
        true
    }

    /// Rasterise one more app icon while nothing is on
    /// screen (2026-12-19 low-spec audit). Icons were
    /// already cached three ways — retained scene rasters,
    /// IconCache surfaces, the on-disk SVG raster cache —
    /// but every cache was COLD on a fresh profile, and a
    /// cold SVG icon is an `rsvg-convert` subprocess. The
    /// first Markpad open therefore spawned one subprocess
    /// per icon on the first page, in series, inside the
    /// first draw, on a 2-core QEMU guest: the veil mapped
    /// and then nothing moved. The launcher process runs
    /// for the whole session and is idle almost all of it,
    /// so it warms one icon per loop tick (25 ms) starting
    /// a few seconds in, in grid order, and stops for good
    /// when the list is done. One icon is the unit so an
    /// open request is never stuck behind more than a
    /// single rasterisation.
    fn prewarm_one_icon(&mut self) {
        if self.visible || self.spot_visible {
            return;
        }
        if self.started.elapsed() < std::time::Duration::from_millis(1500) {
            return;
        }
        let sig = (self.theme.theme.icon_theme.clone(), self.theme.metrics.mac_style_icons);
        if sig != self.prewarm_sig {
            self.prewarm_sig = sig;
            self.prewarm_idx = 0;
        }
        if self.prewarm_idx >= self.apps.len() {
            return;
        }
        // Time-boxed, not count-boxed: disk-cached icons
        // warm in a handful of ticks, a cold rsvg-convert
        // is still never joined by a second one.
        let t0 = std::time::Instant::now();
        let scratch = markhor_render::new_surface(LP_ICON, LP_ICON);
        while self.prewarm_idx < self.apps.len() {
            let app = self.apps[self.prewarm_idx].clone();
            self.prewarm_idx += 1;
            if let Ok(ctx) = cairo::Context::new(&scratch) {
                self.icons.draw_icon_app(
                    &ctx, &app.icon, &app.name, &app.categories, 0.0, 0.0, LP_ICON as f64);
            }
            if t0.elapsed() >= std::time::Duration::from_millis(30) {
                break;
            }
        }
        if self.prewarm_idx == self.apps.len() {
            println!("MARKPAD_ICONS_PREWARMED apps={}", self.apps.len());
            self.prewarm_idx += 1; // say it once
        }
    }

    fn refilter(&mut self) {
        let q = self.query.to_lowercase();
        self.filtered = self
            .apps
            .iter()
            .enumerate()
            .filter(|(_, a)| markhor_core::multi_term_match(&[&a.name], &q))
            .map(|(i, _)| i)
            .collect();
        // Display items: search flattens (foldered apps are
        // findable); an open folder shows its apps; else
        // the persisted top grid.
        self.items = if !self.query.is_empty() {
            self.filtered.iter().map(|i| LpItem::App(*i)).collect()
        } else if let Some(fi) = self.open_folder {
            self.lp_folders.get(fi).map(|f| f.apps.iter()
                .filter_map(|id| self.apps.iter().position(|a| a.id == *id))
                .map(LpItem::App).collect()).unwrap_or_default()
        } else {
            lp_items(&self.apps, &self.lp_order, &self.lp_folders)
        };
        self.lp_sel = 0;
        self.page = 0;
        self.slide = None;
        self.press_x = None;
        self.lp_press = None;
        self.lp_drag = None;
        self.lp_drop = None;
    }

    fn lp_persist(&mut self) {
        if self.open_folder.is_none() && self.query.is_empty() {
            self.lp_order = lp_tokens(&self.items, &self.apps, &self.lp_folders);
        }
        lp_save(&self.lp_order, &self.lp_folders);
        println!("MARKPAD_LAYOUT_SAVED order={} folders={}", self.lp_order.len(), self.lp_folders.len());
    }

    /// Activate display item `pos` (launch app / open folder).
    fn lp_activate(&mut self, pos: usize) {
        match self.items.get(pos).copied() {
            Some(LpItem::App(ai)) => {
                let app = self.apps[ai].clone();
                self.hide();
                markhor_core::apps::record_recent(&app);
                let _ = markhor_core::apps::launch_entry(&app, &[], &[], "markhor-launcher");
            }
            Some(LpItem::Folder(fi)) => {
                self.open_folder = Some(fi);
                println!("MARKPAD_FOLDER_OPEN name={}", self.lp_folders[fi].name);
                self.refilter();
                self.draw();
            }
            None => {}
        }
    }

    /// Drop dragged item `from` on target `to`: centre =
    /// folder create/join, edge = reorder. Inside an open
    /// folder a drop on empty veil (to == usize::MAX)
    /// removes the app from the folder.
    fn lp_drop_item(&mut self, from: usize, to: usize, into: bool) {
        if self.query.is_empty() && self.open_folder.is_none() {
            if into && from != to {
                let (Some(src), Some(dst)) = (self.items.get(from).copied(), self.items.get(to).copied()) else { return };
                match (src, dst) {
                    (LpItem::App(sa), LpItem::App(da)) => {
                        let base = lp_folder_name(&self.apps[sa].categories, &self.apps[da].categories);
                        let name = lp_unique_name(&base, &self.lp_folders);
                        let ids = vec![self.apps[da].id.clone(), self.apps[sa].id.clone()];
                        self.lp_folders.push(LpFolder { name: name.clone(), apps: ids });
                        println!("MARKPAD_FOLDER_CREATED name={}", name);
                    }
                    (LpItem::App(sa), LpItem::Folder(fi)) => {
                        let id = self.apps[sa].id.clone();
                        if !self.lp_folders[fi].apps.contains(&id) {
                            self.lp_folders[fi].apps.push(id);
                        }
                        println!("MARKPAD_FOLDER_JOIN name={}", self.lp_folders[fi].name);
                    }
                    _ => { lp_reorder(&mut self.items, from, to); }
                }
            } else {
                lp_reorder(&mut self.items, from, to);
            }
            self.lp_persist();
            self.refilter();
            self.draw();
        } else if let Some(fi) = self.open_folder {
            // Reorder inside the folder, or drag out to veil.
            if to == usize::MAX {
                if let Some(LpItem::App(ai)) = self.items.get(from).copied() {
                    let id = self.apps[ai].id.clone();
                    self.lp_folders[fi].apps.retain(|a| a != &id);
                    println!("MARKPAD_FOLDER_REMOVE app={} folder={}", id, self.lp_folders[fi].name);
                    if self.lp_folders[fi].apps.len() <= 1 {
                        // macOS dissolves a one-app folder.
                        let rest = self.lp_folders[fi].apps.clone();
                        let name = self.lp_folders[fi].name.clone();
                        self.lp_folders.remove(fi);
                        self.lp_order.retain(|t| t != &format!("folder:{}", name));
                        self.lp_order.extend(rest);
                        self.open_folder = None;
                        println!("MARKPAD_FOLDER_DISSOLVED name={}", name);
                    }
                    lp_save(&self.lp_order, &self.lp_folders);
                    self.refilter();
                    self.draw();
                }
            } else if from != to {
                let mut ids: Vec<String> = self.items.iter().filter_map(|it| match it {
                    LpItem::App(ai) => Some(self.apps[*ai].id.clone()), _ => None }).collect();
                if from < ids.len() && to < ids.len() {
                    let id = ids.remove(from);
                    ids.insert(to, id);
                    self.lp_folders[fi].apps = ids;
                    lp_save(&self.lp_order, &self.lp_folders);
                    self.refilter();
                    self.draw();
                }
            }
        }
    }

    /// Retained-mode Markpad (v0.0.38): frosted veil node
    /// (full screen, painted once per open) + search pill node
    /// + icon and label nodes per app cell (ids hashed from
    /// the app's index in the scan, so search typing repaints
    /// only cells whose app changed, an app that merely moves
    /// slots is recomposited from its cached rasters, and page
    /// slides move rasters without repainting; icon/label are
    /// separate tight nodes because contiguous whole-cell
    /// bounds merge into whole-grid damage on typing — that
    /// measured worse than the old changed-block present)
    /// + page-dots node.
    /// Entrance: pill/cells/dots carry the fade as node
    /// opacity and the rise as bounds; the veil is full
    /// strength from frame one, as before. Named deltas:
    /// entrance offset rounded to whole pixels, cell/pill text
    /// grayscale AA on the transparent retained raster.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        if !self.visible {
            return;
        }
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (sw, sh) = (sw as i32, sh as i32);
        // The window follows the screen even while Markpad
        // is open (a QEMU/RDP resize mid-open), not only at
        // show time.
        self.ensure_lp_window(sw, sh);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (alpha, dy) = entrance_frame(self.entrance.as_ref(), &m);
        let dy_i = dy.round() as i32;
        // Captured before the slide-end clear below: the final
        // slide frame also presents via block diff.
        let animating = alpha < 0.999 || self.slide.is_some();

        let lp = lp_layout(sw, sh, m.launcher_columns, self.items.len());
        self.lp_cols = lp.cols;
        if self.lp_sel >= self.items.len() { self.lp_sel = self.items.len().saturating_sub(1); }
        let (cols, cell_w, per_page, pages) = (lp.cols, lp.cell_w, lp.per_page, lp.pages);
        self.per_page = per_page;
        // A bigger screen means fewer pages: without this
        // clamp a resize (or a search that shrank the list
        // under a later page) left Markpad showing an
        // empty veil with dots for pages that no longer
        // exist.
        if self.page >= pages {
            self.page = pages.saturating_sub(1);
            self.slide = None;
        }

        // Which pages are on screen (slide shows two).
        let slide_ease = self.slide.map(|(from, dir, start)| {
            let dur = m
                .motion_ms_perf(
                    markhor_theme::MotionKind::Markpad,
                    m.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)),
                )
                .max(1) as f64;
            let e = (start.elapsed().as_millis() as f64 / dur).min(1.0);
            (from, dir, 1.0 - (1.0 - e) * (1.0 - e), e)
        });
        if let Some((_, _, _, e)) = slide_ease {
            if e >= 1.0 {
                self.slide = None;
            }
        }
        let page_offsets: Vec<(usize, i32, bool)> = match slide_ease {
            Some((from, dir, ease, _)) if self.slide.is_some() => vec![
                (from, (-dir as f64 * ease * sw as f64).round() as i32, false),
                (self.page, (dir as f64 * (1.0 - ease) * sw as f64).round() as i32, false),
            ],
            _ => vec![(self.page, 0, true)],
        };

        // Cell layout + hit rects (settled page only).
        struct Cell {
            pos: usize,
            item: LpItem,
            cx: i32,
            cy: i32,
        }
        let mut cells: Vec<Cell> = Vec::new();
        self.hits.clear();
        for (page, x_off, record) in &page_offsets {
            let gx = lp.gx + x_off;
            let start = page * per_page;
            for (slot, item) in self.items.iter().skip(start).take(per_page).enumerate() {
                let cx = gx + (slot as i32 % cols) * cell_w;
                let cy = lp.gy + (slot as i32 / cols) * LP_CELL_H;
                cells.push(Cell { pos: start + slot, item: *item, cx, cy });
                if *record {
                    self.hits.push((cx, cy, cell_w, LP_CELL_H, start + slot));
                }
            }
        }
        self.dot_hits.clear();
        if pages > 1 {
            let dots_w = pages as f64 * 16.0;
            let mut dx = (sw as f64 - dots_w) / 2.0;
            for p in 0..pages {
                self.dot_hits.push((dx as i32 - 4, sh - 40, 16, 28, p));
                dx += 16.0;
            }
        }

        let veil_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .u64(self.veil_gen)
                .bool(self.veil_bg.is_some())
                .i32(sw)
                .i32(sh);
            v.finish()
        };
        let pill_text = if let Some((_, name)) = &self.lp_rename {
            format!("{}|", name)
        } else if let Some(fi) = self.open_folder {
            self.lp_folders.get(fi).map(|f| f.name.clone()).unwrap_or_default()
        } else {
            self.query.clone()
        };
        let pill_version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation).str(&pill_text).i32(sw);
            v.finish()
        };
        let pill_w = 280.min((sw - 32).max(80));
        let pill_x = (sw - pill_w) / 2;
        let mut specs: Vec<NodeSpec> = vec![
            NodeSpec::new(1, Bounds::new(0, 0, sw, sh), veil_version),
            NodeSpec::new(2, Bounds::new(pill_x, 46 + dy_i, pill_w, 30), pill_version)
                .with_opacity(alpha),
        ];
        if self.items.is_empty() {
            let version = VersionBuilder::new().u64(self.theme.generation).i32(sw).finish();
            specs.push(
                NodeSpec::new(3, Bounds::new(0, sh / 2 + dy_i, sw, 40), version)
                    .with_opacity(alpha),
            );
        }
        // Keyboard selection bubble behind the selected cell
        // (only when it is on the settled page).
        let sel_cell = cells.iter().find(|c| c.pos == self.lp_sel && self.slide.is_none());
        if let Some(c) = sel_cell {
            let version = VersionBuilder::new().u64(self.theme.generation)
                .u64(self.lp_sel as u64).i32(cell_w).finish();
            specs.push(NodeSpec::new(5, Bounds::new(c.cx + 6, c.cy + dy_i, cell_w - 12, LP_CELL_H - 4), version)
                .with_opacity(alpha));
        }
        // Drop-target ring while dragging (accent = into folder).
        if let (Some((dpos, into)), Some(_)) = (self.lp_drop, self.lp_drag) {
            if let Some(c) = cells.iter().find(|c| c.pos == dpos) {
                let version = VersionBuilder::new().u64(self.theme.generation)
                    .u64(dpos as u64).bool(into).i32(cell_w).finish();
                specs.push(NodeSpec::new(7, Bounds::new(c.cx + 4, c.cy - 2 + dy_i, cell_w - 8, LP_CELL_H), version)
                    .with_opacity(alpha));
            }
        }
        // Cell specs in page order; ids by app identity so a
        // surviving app keeps its rasters across filter/page
        // moves. Duplicate ids (same app twice in the scan)
        // keep the first, per the scene contract.
        // (id, item, cx, cy, is_icon)
        let mut cell_specs: Vec<(u64, LpItem, i32, i32, bool)> = Vec::new();
        for cell in &cells {
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .str(&t.icon_theme)
                    .bool(m.mac_style_icons);
                match cell.item {
                    LpItem::App(ai) => {
                        let app = &self.apps[ai];
                        v.str(&app.name).str(&app.icon).str(&app.categories)
                            .str(&markhor_render::dynamic_icon_version(&app.icon, &app.categories));
                    }
                    LpItem::Folder(fi) => {
                        let f = &self.lp_folders[fi];
                        v.str(&f.name);
                        for id in f.apps.iter().take(4) {
                            v.str(id);
                            if let Some(a) = self.apps.iter().find(|a| a.id == *id) {
                                v.str(&a.icon).str(&a.categories);
                            }
                        }
                    }
                }
                v.finish()
            };
            let ix = cell.cx + (cell_w - LP_ICON_SLOT) / 2 + (LP_ICON_SLOT - LP_ICON) / 2;
            let iy = cell.cy + (LP_ICON_SLOT - LP_ICON) / 2;
            // The icon raster is LP_ICON at every resolution,
            // so a resize repaints only the labels (whose
            // width really changed), never the icons.
            let label_version = VersionBuilder::new().u64(version).i32(cell_w).finish();
            for (kind, bounds, is_icon, version) in [
                ("lp-icon", Bounds::new(ix, iy + dy_i, LP_ICON, LP_ICON), true, version),
                (
                    "lp-label",
                    Bounds::new(
                        cell.cx + LP_LABEL_PAD,
                        cell.cy + LP_ICON_SLOT + LP_LABEL_GAP + dy_i,
                        cell_w - 2 * LP_LABEL_PAD,
                        LP_CELL_H - LP_ICON_SLOT - LP_LABEL_GAP,
                    ),
                    false,
                    label_version,
                ),
            ] {
                let id = VersionBuilder::new()
                    .str(kind)
                    .u64(match cell.item { LpItem::App(ai) => ai as u64, LpItem::Folder(fi) => 0xF000_0000 + fi as u64 })
                    .finish();
                if cell_specs.iter().any(|(cid, _, _, _, _)| *cid == id) {
                    continue;
                }
                let dim = self.lp_drag.map(|d| d.0) == Some(cell.pos);
                specs.push(NodeSpec::new(id, bounds, version)
                    .with_opacity(if dim { alpha * 0.35 } else { alpha }));
                cell_specs.push((id, cell.item, cell.cx, cell.cy, is_icon));
            }
        }
        if pages > 1 {
            let dots_w = pages as i32 * 16;
            let version = {
                let mut v = VersionBuilder::new();
                v.u64(self.theme.generation)
                    .u64(self.page as u64)
                    .u64(pages as u64)
                    .i32(sw)
                    .i32(sh);
                v.finish()
            };
            specs.push(
                NodeSpec::new(
                    4,
                    Bounds::new((sw - dots_w) / 2 - 8, sh - 40 + dy_i, dots_w + 16, 28),
                    version,
                )
                .with_opacity(alpha),
            );
        }

        // Drag ghost: the dragged icon follows the pointer.
        if let Some((dpos, dx, dy2)) = self.lp_drag {
            if let Some(item) = self.items.get(dpos).copied() {
                let version = VersionBuilder::new().u64(self.theme.generation)
                    .u64(match item { LpItem::App(ai) => ai as u64, LpItem::Folder(fi) => 0xF000_0000 + fi as u64 })
                    .finish();
                specs.push(NodeSpec::new(6, Bounds::new(dx - LP_ICON / 2, dy2 - LP_ICON / 2, LP_ICON, LP_ICON), version)
                    .with_opacity(alpha * 0.9));
            }
        }
        let query = pill_text.clone();
        let page = self.page;
        let apps = &self.apps;
        let folders = &self.lp_folders;
        let drag_item = self.lp_drag.and_then(|d| self.items.get(d.0).copied());
        let drop_into = self.lp_drop.map(|d| d.1).unwrap_or(false);
        let icons = &mut self.icons;
        let veil_bg = &self.veil_bg;
        let conn = &self.conn;
        let win = self.win;
        let painter = &mut |id, ctx: &cairo::Context, _nw, _nh| {
            match id {
                1 => {
                    // Frosted veil: blurred snapshot + translucent
                    // overlay; flat overlay alone is the fallback.
                    if let Some(bg) = veil_bg {
                        // Scaled to the live screen: the
                        // snapshot is blurred past recognition,
                        // so a resize while open stretches it
                        // instead of leaving an unpainted strip
                        // (re-snapshotting is impossible here —
                        // Markpad itself is what the root shows).
                        let (bw, bh) = (bg.width().max(1) as f64, bg.height().max(1) as f64);
                        let _ = ctx.save();
                        ctx.scale(sw as f64 / bw, sh as f64 / bh);
                        let _ = ctx.set_source_surface(bg, 0.0, 0.0);
                        let _ = ctx.paint();
                        let _ = ctx.restore();
                    }
                    markhor_render::set(ctx, t.colors.c(&t.colors.background).with_alpha(if veil_bg.is_some() { m.effective_veil_alpha() } else { 1.0 }));
                    ctx.rectangle(0.0, 0.0, sw as f64, sh as f64);
                    let _ = ctx.fill();
                }
                2 => {
                    // Search pill, node-local = pill coords.
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, pill_w as f64, 30.0, m.radius_md, t.colors.surface_rgba());
                    markhor_render::stroke_rounded(ctx, 0.0, 0.0, pill_w as f64, 30.0, m.radius_md, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
                    let shown = if query.is_empty() { "Search".to_string() } else { query.clone() };
                    let col = if query.is_empty() {
                        t.colors.c(&t.colors.text_secondary)
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    // Owner #13 class: metric-centred baseline
                    // in the 30 px pill (was line-height box
                    // centring, placeholder sat high).
                    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &shown);
                    let (_, _, _, _, baseline_rel, ascent, descent) =
                        markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &shown);
                    let baseline = 15.0 + (ascent - descent) / 2.0;
                    // Plain magnifier + text as one centred
                    // group (Spotlight icon is panel-only).
                    let group_w = tw + 22.0;
                    let gx = (pill_w as f64 - group_w) / 2.0;
                    markhor_appkit::draw_search_magnifier(ctx, gx + 6.0, 14.0, 5.5, t.colors.c(&t.colors.text_secondary));
                    markhor_render::draw_text(ctx, gx + 22.0, baseline - baseline_rel, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, &shown);
                }
                3 => {
                    // Search with no matches (v0.0.16 R3).
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    markhor_render::draw_text_box(ctx, 0.0, 0.0, sw as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Normal, markhor_theme::Rgba(1.0, 1.0, 1.0, 0.85), "No results", true);
                }
                4 => {
                    // Page dots, node-local origin ((sw-dots_w)/2-8, sh-40).
                    let dots_w = pages as f64 * 16.0;
                    let mut dx = 8.0;
                    for p in 0..pages {
                        let a = if p == page { 0.9 } else { 0.35 };
                        markhor_appkit::draw_dot(ctx, dx + 4.0, 14.0,
                            markhor_appkit::DOT_R_MED,
                            t.colors.c(&t.colors.text).with_alpha(a));
                        dx += 16.0;
                    }
                    let _ = dots_w;
                }
                5 => {
                    // Selection bubble (node-local = cell box).
                    markhor_render::fill_rounded(ctx, 0.0, 0.0, (cell_w - 12) as f64, (LP_CELL_H - 4) as f64,
                        m.radius_lg, t.colors.c(&t.colors.selection).with_alpha(0.32));
                }
                7 => {
                    markhor_render::stroke_rounded(ctx, 1.0, 1.0, (cell_w - 10) as f64, (LP_CELL_H - 2) as f64,
                        m.radius_lg, t.colors.c(&t.colors.accent).with_alpha(if drop_into { 0.95 } else { 0.45 }),
                        if drop_into { 2.5 } else { 1.5 });
                }
                6 => {
                    match drag_item {
                        Some(LpItem::App(ai)) => {
                            let app = &apps[ai];
                            icons.draw_icon_app(ctx, &app.icon, &app.name, &app.categories, 0.0, 0.0, LP_ICON as f64);
                        }
                        Some(LpItem::Folder(fi)) => {
                            paint_folder_icon(ctx, icons, &m, &t, &folders[fi], apps);
                        }
                        None => {}
                    }
                }
                _ => {
                    let Some((_, item, cx, cy, is_icon)) =
                        cell_specs.iter().find(|(cid, _, _, _, _)| *cid == id)
                    else {
                        return;
                    };
                    if *is_icon {
                        match item {
                            LpItem::App(ai) => {
                                let app = &apps[*ai];
                                icons.draw_icon_app(ctx, &app.icon, &app.name, &app.categories, 0.0, 0.0, LP_ICON as f64);
                            }
                            LpItem::Folder(fi) => {
                                paint_folder_icon(ctx, icons, &m, &t, &folders[*fi], apps);
                            }
                        }
                    } else {
                        let mut fo = cairo::FontOptions::new().unwrap();
                        fo.set_antialias(cairo::Antialias::Gray);
                        ctx.set_font_options(&fo);
                        let label = match item {
                            LpItem::App(ai) => apps[*ai].name.clone(),
                            LpItem::Folder(fi) => folders[*fi].name.clone(),
                        };
                        markhor_render::draw_text_multiline(ctx, 0.0, 0.0, (cell_w - 2 * LP_LABEL_PAD) as f64, &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, 2, true);
                    }
                    let _ = (cx, cy);
                }
            }
        };
        if animating || self.lp_prev_animating {
            // Entrance/slide (+ first settled frame): block-
            // diff present, cached rasters (see
            // Scene::frame_present_changed).
            self.lp_scene.frame_present_changed(conn, win, sw, sh, &specs, painter, m.repaint_block_px);
        } else {
            self.lp_scene.frame(conn, win, sw, sh, &specs, painter);
        }
        self.lp_prev_animating = animating;
    }

    /// Change the Markpad page, honouring the scroll tokens:
    /// with smooth scrolling (and motion allowed) the pages slide;
    /// otherwise the change is instant.
    fn set_page(&mut self, to: usize) {
        let per_page = self.per_page.max(1);
        let pages = (self.items.len() + per_page - 1) / per_page;
        if pages == 0 || to >= pages || to == self.page {
            return;
        }
        let from = self.page;
        self.page = to;
        if self.theme.metrics.smooth_scrolling && self.theme.motion_ms(markhor_theme::MotionKind::Markpad) > 0 {
            self.slide = Some((from, if to > from { 1 } else { -1 }, std::time::Instant::now()));
        }
        self.draw();
    }

    fn rescan_apps(&mut self) {
        // R86: stamp+scan on a worker (scan_stamp stats
        // every .desktop; scan parses them). poll_workers
        // swaps in only when the stamp actually changed.
        if self.apps_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.apps_rx = Some(rx);
        std::thread::spawn(move || {
            let stamp = markhor_core::apps::scan_stamp();
            let apps = markhor_core::apps::scan();
            let _ = tx.send((stamp, apps));
        });
    }

    /// R86: apply worker results (search + app scan).
    fn poll_workers(&mut self) {
        if let Some(rx) = &self.apps_rx {
            if let Ok((stamp, apps)) = rx.try_recv() {
                self.apps_rx = None;
                if self.apps.is_empty() || stamp != self.apps_stamp {
                    self.apps = apps;
                    self.apps_stamp = stamp;
                    self.spot_cache.clear();
                    self.prewarm_idx = 0;
                    println!("APPS_RESCAN count={}", self.apps.len());
                    if self.visible { self.refilter(); self.draw(); }
                }
            }
        }
        if let Some(rx) = &self.spot_rx {
            if let Ok((key, results, truncated, ms)) = rx.try_recv() {
                self.spot_rx = None;
                println!("SPOTLIGHT_SEARCH_MS ms={} results={} truncated={} async=1",
                         ms, results.len(), truncated);
                self.spot_cache.insert(key.clone(), (std::time::Instant::now(), results.clone()));
                if key == spot_cache_key(&self.spot_query) {
                    self.spot_results = results;
                    if self.spot_visible { self.spot_draw(); }
                }
            }
        }
    }

    fn show(&mut self) {
        let open_t0 = std::time::Instant::now();
        self.visible = true;
        self.lp_exposes = 0;
        self.query.clear();
        self.open_folder = None;
        self.lp_rename = None;
        let (order, folders) = lp_load();
        self.lp_order = order;
        self.lp_folders = folders;
        self.rescan_apps();
        self.retry_poisoned_icons();
        self.refilter();
        // Live geometry first (2026-12-19): the display may
        // have changed since login, and the window must be
        // the screen, not the login-time rectangle.
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let (sw, sh) = (sw as i32, sh as i32);
        self.ensure_lp_window(sw, sh);
        // Item P8, moved before the snapshot: opening closes
        // every other shell popup, so Control Hub / Notice
        // Center are gone from the blurred backdrop too,
        // not just from the stacking order. Still before
        // grabbing, so the grab holder has released
        // (v0.0.224).
        self.epoch = markhor_x11::bump_popup_epoch(&self.conn, self.root, &self.atoms);
        // v0.0.31: tell the Dock to unmap BEFORE the snapshot,
        // so neither the crisp Dock nor its blurred ghost is in
        // Markpad. The short settle lets the Dock process the
        // property and the compositor repaint without it; it is
        // a one-off cost on open, not per frame.
        set_launchpad_open(&self.conn, self.root, true);
        std::thread::sleep(std::time::Duration::from_millis(80));
        // Snapshot the desktop BEFORE mapping: the unmapped launcher is
        // not in the composited image yet.
        let snap_t0 = std::time::Instant::now();
        let (backdrop, backdrop_src) = self.veil_backdrop();
        self.veil_bg = backdrop;
        let snapshot_ms = snap_t0.elapsed().as_millis();
        self.veil_gen = self.veil_gen.wrapping_add(1);
        self.lp_scene.invalidate_present();
        // v0.0.151: comp-off the fullscreen veil maps over a
        // theme-background fill, not transparent-black.
        markhor_x11::set_background_pixel(
            &self.conn,
            self.win,
            if markhor_x11::comp_off(&self.conn, self.root) {
                0xff00_0000 | markhor_theme::Colors::pixel_of(&self.theme.theme.colors.background)
            } else {
                0
            },
        );
        let _ = self.conn.map_window(self.win);
        let _ = self.conn.configure_window(self.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.set_input_focus(InputFocus::PARENT, self.win, Time::CURRENT_TIME);
        self.grab_keys(self.win, "LAUNCHPAD");
        let entrance = Entrance::new_perf(&self.theme.metrics, markhor_theme::MotionKind::Markpad, self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        println!("ENTRANCE kind=launchpad dur_ms={}", entrance.duration_ms());
        self.entrance = Some(entrance);
        let draw_t0 = std::time::Instant::now();
        self.draw();
        let draw_ms = draw_t0.elapsed().as_millis();
        if let Some(e) = &mut self.entrance { e.restart(); }
        let _ = self.conn.flush();
        // One line that answers "Markpad is slow / black /
        // the wrong size" from a user's log alone.
        println!(
            "MARKPAD_OPEN size={}x{} comp_off={} backdrop={} apps={} per_page={} snapshot_ms={} draw_ms={} total_ms={}",
            sw, sh, markhor_x11::comp_off(&self.conn, self.root), backdrop_src,
            self.items.len(), self.per_page, snapshot_ms, draw_ms,
            open_t0.elapsed().as_millis());
    }

    /// S6-002: markhor-render negative-caches icon lookups for
    /// the process life, so one transient rsvg failure at login
    /// (parallel startup load) left Calculator/Clock/Contacts…
    /// as letter tiles until a theme change. Launcher-side
    /// guard: on open, an app whose icon FILE exists on disk
    /// (app_icon_origin) but whose cached lookup is None proves
    /// a poisoned cache — drop it and re-resolve. Genuinely
    /// icon-less apps never trigger this. (Root fix belongs in
    /// markhor-render: do not negative-cache decode failures.)
    fn retry_poisoned_icons(&mut self) {
        let probe: Vec<(String, String, String)> = self.apps.iter()
            .map(|a| (a.icon.clone(), a.categories.clone(), a.name.clone())).collect();
        let poisoned: Vec<String> = probe.into_iter()
            .filter(|(icon, cats, _)| self.icons.lookup_app(icon, cats).is_none()
                && self.icons.app_icon_origin(icon).is_some())
            .map(|(_, _, name)| name).collect();
        if poisoned.is_empty() {
            return;
        }
        println!("MARKPAD_ICON_CACHE_RETRY poisoned={} {:?}", poisoned.len(), poisoned);
        self.icons = markhor_render::IconCache::new(&self.theme.theme.icon_theme.clone());
        self.icons.set_mac_remap(self.theme.metrics.mac_style_icons);
        self.lp_scene.invalidate_all();
        self.spot_scene.invalidate_all();
        self.prewarm_idx = 0;
    }

    /// S6-006: Markpad right-click — Open, Keep in Dock
    /// (the pin path while the veil covers the Dock), Reveal
    /// in Minder. All real; no jiggle/delete theatre.
    fn open_folder_menu(&mut self, fi: usize, x: i32, y: i32) {
        let Some(folder) = self.lp_folders.get(fi).cloned() else { return };
        self.menu_folder = Some(fi);
        self.menu_app = None;
        self.menu.open(&self.conn, x, y, vec![
            markhor_appkit::MenuItem::new("Open", "open-folder"),
            markhor_appkit::MenuItem::separator(),
            markhor_appkit::MenuItem::new("Rename Folder", "rename-folder"),
            markhor_appkit::MenuItem::new("Sort Alphabetically", "sort-alpha"),
        ]);
        self.epoch = markhor_x11::popup_epoch(&self.conn, self.root);
        println!("MARKPAD_FOLDER_MENU name={}", folder.name);
    }

    fn open_app_menu(&mut self, app_idx: usize, x: i32, y: i32) {
        let Some(app) = self.apps.get(app_idx).cloned() else { return };
        self.menu_app = Some(app_idx);
        self.menu_folder = None;
        let pinned = dock_pinned().iter().any(|p| p == &app.id);
        let keep = if pinned {
            markhor_appkit::MenuItem::checked("Keep in Dock", "unpin", true)
        } else {
            markhor_appkit::MenuItem::new("Keep in Dock", "pin")
        };
        self.menu.open(&self.conn, x, y, vec![
            markhor_appkit::MenuItem::new("Open", "open"),
            markhor_appkit::MenuItem::separator(),
            keep,
            markhor_appkit::MenuItem::new("Reveal in Minder", "reveal"),
            markhor_appkit::MenuItem::separator(),
            markhor_appkit::MenuItem::new("Sort Alphabetically", "sort-alpha"),
        ]);
        // The shared menu bumps the popup epoch on open; adopt
        // it or our own PropertyNotify handler closes Markpad
        // under its own menu (live-caught).
        self.epoch = markhor_x11::popup_epoch(&self.conn, self.root);
        println!("MARKPAD_MENU_OPEN app={} pinned={}", app.id, pinned);
    }

    fn app_menu_action(&mut self, action: &str) {
        if action == "sort-alpha" {
            // Alphabetical top grid; folders stay (sorted by
            // name among themselves at their positions' end).
            self.lp_order.clear();
            lp_save(&self.lp_order, &self.lp_folders);
            self.open_folder = None;
            self.refilter();
            self.draw();
            println!("MARKPAD_SORT_ALPHA");
            return;
        }
        if action == "open-folder" {
            if let Some(fi) = self.menu_folder { self.open_folder = Some(fi); self.refilter(); self.draw(); }
            return;
        }
        if action == "rename-folder" {
            if let Some(fi) = self.menu_folder {
                let name = self.lp_folders[fi].name.clone();
                self.lp_rename = Some((fi, name));
                self.draw();
            }
            return;
        }
        let Some(app) = self.menu_app.and_then(|i| self.apps.get(i).cloned()) else { return };
        match action {
            "open" => {
                self.hide();
                markhor_core::apps::record_recent(&app);
                let _ = markhor_core::apps::launch_entry(&app, &[], &[], "markhor-launcher");
            }
            "pin" | "unpin" => {
                let mut pinned = dock_pinned();
                if action == "pin" {
                    if !pinned.contains(&app.id) {
                        pinned.push(app.id.clone());
                    }
                } else {
                    pinned.retain(|p| p != &app.id);
                }
                set_dock_pinned(&pinned);
                println!("MARKPAD_DOCK_{} id={}", if action == "pin" { "PINNED" } else { "UNPINNED" }, app.id);
                self.draw();
            }
            "reveal" => {
                self.hide();
                let dir = std::path::Path::new(&app.desktop_file)
                    .parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                markhor_core::apps::launch(&["markhor-files".into(), dir.clone()]);
                println!("MARKPAD_REVEAL dir={}", dir);
            }
            _ => {}
        }
    }

    fn hide(&mut self) {
        if self.menu.is_open() {
            self.menu.close(&self.conn);
        }
        self.visible = false;
        self.entrance = None;
        self.veil_bg = None; // re-snapshot on the next open; never reuse stale blur
        let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
        let _ = self.conn.unmap_window(self.win);
        let _ = self.conn.flush();
        // v0.0.31: Dock remaps (see set_launchpad_open).
        set_launchpad_open(&self.conn, self.root, false);
    }

    // --- Moonlight ---

    fn spot_refilter(&mut self) {
        // v0.0.92: a new query starts at the first results
        // with the first row selected again.
        if self.spot_scroll != 0 || self.spot_sel != 0 {
            println!("SPOTLIGHT_RESET offset={} sel={}", self.spot_scroll, self.spot_sel);
        }
        self.spot_scroll = 0;
        self.spot_sel = 0;
        let key = spot_cache_key(&self.spot_query);
        if let Some((at, hit)) = self.spot_cache.get(&key) {
            if at.elapsed().as_millis() < SPOT_CACHE_TTL_MS {
                self.spot_results = hit.clone();
                return;
            }
        }
        // R86: search on a worker thread — the file walk
        // (deadline 45 ms) no longer blocks the UI thread
        // for up to 3 frames per keystroke. Previous
        // results stay until the worker lands; stale
        // results are dropped in poll_workers.
        let home = std::env::var("HOME").unwrap_or_default();
        let query = self.spot_query.clone();
        let apps = self.apps.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.spot_rx = Some(rx);
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let (results, truncated) = markhor_search::search_deadline(
                &query, &apps, std::path::Path::new(&home),
                Some(started + std::time::Duration::from_millis(45)));
            let _ = tx.send((key, results, truncated, started.elapsed().as_millis()));
        });
    }

    fn spot_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.spot_sb_drag.is_some()
                    || self.last_spot_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.92 results scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the row hits underneath.
    fn spot_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.spot_scrollbar_shown(&m) {
            return false;
        }
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        let pw = spot_width(m.spotlight_width, sw as i32);
        let Some(sb) = spot_scrollbar(pw, self.spot_results.len(), self.spot_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_spot_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.spot_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("SPOTLIGHT_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.spot_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.spot_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.spot_scroll = next;
            println!("SPOTLIGHT_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.spot_draw();
        true
    }

    /// v0.0.224: grab the keyboard and SAY whether it
    /// worked (was `let _ =`, so a failed grab looked
    /// exactly like dead arrow keys in the log). One
    /// retries while the popup epoch closes whoever
    /// held the grab (v0.0.224 proof: Control Hub
    /// still held it when Moonlight opened — grabbing
    /// before the epoch bump failed, and the old
    /// `let _ =` hid it: arrows dead, log silent);
    /// failure is logged SPOTLIGHT_GRAB_FAIL /
    /// LAUNCHPAD_GRAB_FAIL.
    fn grab_keys(&mut self, win: Window, tag: &str) {
        self.keymap = markhor_appkit::Keymap::load(&self.conn);
        for attempt in 0..10 {
            let ok = self.conn
                .grab_keyboard(false, win, Time::CURRENT_TIME,
                               GrabMode::ASYNC, GrabMode::ASYNC)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| r.status == GrabStatus::SUCCESS)
                .unwrap_or(false);
            if ok {
                println!("{}_GRAB_OK attempt={}", tag, attempt);
                return;
            }
            if attempt < 9 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        println!("{}_GRAB_FAIL", tag);
        markhor_core::log("markhor-launcher", &format!("{}_GRAB_FAIL", tag));
    }

    fn spot_show(&mut self) {
        self.spot_cache.clear(); // S6-015: every open searches the real disk
        self.spot_visible = true;
        self.spot_scene.invalidate_present();
        self.spot_exposes = 0;
        self.spot_self_expose = true;
        self.spot_query.clear();
        self.rescan_apps();
        self.spot_refilter();
        // Frosted backdrop: snapshot BEFORE mapping, like
        // Markpad, through the same chain (an overlay left
        // at the pre-resize size used to mean a flat card).
        // Comp-off the card is opaque and shaped, so the
        // snapshot would be taken and thrown away.
        self.spot_bg = if markhor_x11::comp_off(&self.conn, self.root) {
            None
        } else {
            self.veil_backdrop().0
        };
        self.spot_bg_gen = self.spot_bg_gen.wrapping_add(1);
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let pw = spot_width(self.theme.metrics.spotlight_width, sw as i32);
        self.spot_x = (sw as i32 - pw) / 2;
        self.spot_y = (sh as i32 - self.spot_h) / 3;
        // Item K1: spot_x/spot_y are the CARD's screen position;
        // the window sits one popup margin up-left of it.
        // Item P1: the margin is LIVE (0 under comp-off) and the
        // window is resized to match, not just repositioned.
        let mg = markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root));
        self.spot_mg = mg;
        let _ = self.conn.configure_window(
            self.spot_win,
            &ConfigureWindowAux::new()
                .x(self.spot_x - mg)
                .y(self.spot_y - mg)
                .width((pw + 2 * mg) as u32)
                .height((self.spot_h + 2 * mg) as u32),
        );
        // v0.0.151: comp-off shaped card fills with the theme
        // surface on map, never transparent-black.
        markhor_x11::set_background_pixel(
            &self.conn,
            self.spot_win,
            if mg == 0 { 0xff00_0000 | self.theme.theme.colors.surface_pixel() } else { 0 },
        );
        let _ = self.conn.map_window(self.spot_win);
        let _ = self.conn.configure_window(self.spot_win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        let _ = self.conn.set_input_focus(InputFocus::PARENT, self.spot_win, Time::CURRENT_TIME);
        // Item P8: epoch (closes other popups, releasing
        // any keyboard grab) BEFORE grabbing; pointer
        // grab makes outside clicks reach us.
        self.epoch = markhor_x11::bump_popup_epoch(&self.conn, self.root, &self.atoms);
        self.grab_keys(self.spot_win, "SPOTLIGHT");
        self.spot_grabbed = markhor_x11::grab_popup_pointer(&self.conn, self.spot_win);
        let entrance = Entrance::new_perf(&self.theme.metrics, markhor_theme::MotionKind::Moonlight, self.theme.metrics.reduced_performance(markhor_x11::comp_off(&self.conn, self.root)));
        println!("ENTRANCE kind=spotlight dur_ms={}", entrance.duration_ms());
        self.spot_entrance = Some(entrance);
        self.spot_h_cur = 0.0;
        self.spot_draw();
        let _ = self.conn.flush();
        println!("SPOTLIGHT_SHOWN");
    }

    fn spot_h_unsettled(&self) -> bool {
        self.spot_h_cur > 0.0
            && (self.spot_h_target as f64 - self.spot_h_cur).abs() >= 1.0
    }

    fn spot_hide(&mut self) {
        self.spot_visible = false;
        self.spot_sb_drag = None;
        self.spot_entrance = None;
        self.spot_bg = None; // re-snapshot on the next open
        if self.spot_grabbed {
            self.spot_grabbed = false;
            markhor_x11::ungrab_popup_pointer(&self.conn);
        }
        let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
        let _ = self.conn.unmap_window(self.spot_win);
        let _ = self.conn.flush();
    }

    /// Retained-mode Moonlight (v0.0.36): settled frames are a
    /// card/background node + header (query) node + one node
    /// per result row, so typing repaints only the header and
    /// the rows whose result changed, and a height change
    /// repaints only the card (rows keep cached rasters). The
    /// entrance fade rides the same nodes as opacity/offset
    /// with changed-block presents (v0.0.38; per-node alpha
    /// mid-fade is the named delta).
    fn spot_draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        if !self.spot_visible {
            return;
        }
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        let pw = spot_width(m.spotlight_width, sw as i32);
        // Content-sized height (v0.0.7): macOS Moonlight hugs its
        // results instead of leaving a mostly-empty 460px panel.
        // v0.0.92: clamp here so a shorter result list
        // cannot strand the offset/selection past the end.
        let total = self.spot_results.len();
        self.spot_scroll = self.spot_scroll.clamp(0, spot_max_off(total));
        self.spot_sel = self.spot_sel.clamp(0, (total as i32 - 1).max(0));
        let spot_scroll = self.spot_scroll;
        let spot_sel = self.spot_sel;
        let spot_sb_shown = self.spot_scrollbar_shown(&m);
        let n = total.min(SPOT_VISIBLE as usize) as i32;
        let empty_note = self.spot_results.is_empty() && !self.spot_query.is_empty();
        let preview_w0 = spot_preview_w(pw, sw as i32, total > 0);
        let ph_target = spot_panel_height(n, empty_note, &m)
            .max(if preview_w0 > 0 { 308 } else { 0 });
        // v0.1.4 stage 2: the panel grows/shrinks smoothly
        // as results change (Page settle, frame-rate
        // independent) instead of snapping per keystroke.
        // Open (cur 0) and motion-off snap.
        self.spot_h_target = ph_target;
        let ph = if self.spot_h_cur <= 0.0 || !m.animations_on() {
            self.spot_h_cur = ph_target as f64;
            self.spot_h_frames = 0;
            ph_target
        } else {
            let now = std::time::Instant::now();
            let dt = self.spot_h_at.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(16.0);
            self.spot_h_at = Some(now);
            let a = markhor_theme::smoothing_alpha(dt,
                m.motion_ms(markhor_theme::MotionKind::Page));
            self.spot_h_cur += (ph_target as f64 - self.spot_h_cur) * a;
            if (ph_target as f64 - self.spot_h_cur).abs() < 1.0 {
                if self.spot_h_frames > 0 {
                    println!("ANIM_DONE kind=moonlight-height frames={} dur_ms={} measured_ms={}",
                        self.spot_h_frames + 1,
                        m.motion_ms(markhor_theme::MotionKind::Page),
                        self.spot_h_start.map(|t| t.elapsed().as_millis()).unwrap_or(0));
                    self.spot_h_frames = 0;
                }
                self.spot_h_cur = ph_target as f64;
            } else {
                if self.spot_h_frames == 0 { self.spot_h_start = Some(now); }
                self.spot_h_frames += 1;
            }
            self.spot_h_cur.round() as i32
        };
        let mg = self.spot_mg;
        // Preview pane widens the card; window re-centres.
        let preview_w = preview_w0;
        let tw = pw + preview_w;
        let want_x = (sw as i32 - tw) / 2;
        if ph != self.spot_h || want_x != self.spot_x {
            self.spot_h = ph;
            self.spot_x = want_x;
            self.spot_self_expose = true;
            let _ = self.conn.configure_window(
                self.spot_win,
                &ConfigureWindowAux::new().x(want_x - mg).width((tw + 2 * mg) as u32).height((ph + 2 * mg) as u32),
            );
        }
        let row = spot_row_layout(pw, &m);
        self.spot_hits.clear();
        for slot in 0..n as usize {
            let y = spot_first_row_y(&m) + slot as i32 * spot_row_pitch(&m);
            // Absolute result index: a scrolled row
            // activates the correct result.
            self.spot_hits.push((row.bubble_x as i32, y, row.bubble_w as i32, row.row_h,
                spot_scroll as usize + slot));
        }
        // Resolve each row's icon once (also hashed into the row
        // version, so an app rescan that changes an icon
        // repaints that row).
        let results: Vec<markhor_search::ResultItem> = self.spot_results.iter().skip(spot_scroll as usize).take(SPOT_VISIBLE as usize).cloned().collect();
        let row_icons: Vec<SpotRowIcon> = results
            .iter()
            .map(|r| match r.kind.as_str() {
                "app" => {
                    let app = r.action.strip_prefix("appid:")
                        .and_then(|id| self.apps.iter().find(|a| a.id == id));
                    match app {
                        Some(a) => SpotRowIcon::App(a.icon.clone(), a.name.clone(), a.categories.clone()),
                        None => SpotRowIcon::Icon("markhor-spotlight-app".into(), r.title.clone()),
                    }
                }
                "file" => SpotRowIcon::Icon(
                    if std::path::Path::new(&r.action).is_dir() { "folder".into() } else { "text-x-generic".into() },
                    r.title.clone(),
                ),
                "calc" => SpotRowIcon::Icon("markhor-spotlight-calc".into(), "=".into()),
                "convert" => SpotRowIcon::Icon("markhor-spotlight-convert".into(), "⇄".into()),
                "define" => SpotRowIcon::Icon("markhor-spotlight-define".into(), "Aa".into()),
                "action" => SpotRowIcon::Icon("markhor-spotlight-action".into(), "⚡".into()),
                "clipboard" => SpotRowIcon::Icon("markhor-spotlight-result".into(), "⧉".into()),
                "web" => SpotRowIcon::Icon("markhor-spotlight-web".into(), "◎".into()),
                "settings" => SpotRowIcon::Icon("markhor-spotlight-action".into(), "⚙".into()),
                _ => SpotRowIcon::Icon("markhor-spotlight-result".into(), r.title.clone()),
            })
            .collect();
        let query = self.spot_query.clone();
        let (alpha, dy) = entrance_frame(self.spot_entrance.as_ref(), &m);
        // v0.1.4 stage 2: comp-off slide the opaque window
        // up into place instead of appearing instantly.
        let (alpha, dy) = if mg > 0 { (alpha, dy) } else {
            markhor_appkit::slide_window(&self.conn, self.spot_win,
                self.spot_x, self.spot_y + dy.round() as i32);
            (1.0, 0.0)
        };
        if mg == 0 {
            markhor_render::shape_window_rounded(&self.conn, self.spot_win, 0, 0, tw, ph, m.radius_xl);
        }
        let dy_i = dy.round() as i32;
        // v0.0.38 entrance: same band/header/row specs as
        // settled, carrying fade as opacity and rise as
        // bounds, presented via changed-block diff — the old
        // single full-window grouped node repainted and
        // re-presented the whole window (incl. shadow margin)
        // every entrance frame, the comp-on spotlight
        // presented-Mpx regression. Named delta: per-node
        // alpha instead of group alpha mid-fade.
        let grouped = alpha < 0.999;

        let common = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .i32(mg)
                .i32(tw)
                .i32(self.spot_x)
                .i32(self.spot_y)
                .bool(self.spot_bg.is_some())
                .u64(self.spot_bg_gen)
                .str(&t.icon_theme)
                .bool(m.mac_style_icons);
            v.finish()
        };
        let row_version = |slot: usize, r: &markhor_search::ResultItem, icon: &SpotRowIcon| {
            let mut v = VersionBuilder::new();
            // Offset/total/selection in the version: a
            // scroll must not leave a stale row ghost.
            v.u64(common).bool(spot_scroll as usize + slot == spot_sel as usize)
                .i32(spot_scroll).i32(spot_sel).u64(total as u64)
                .str(&r.kind).str(&r.title).str(&r.subtitle).str(&r.action);
            match icon {
                SpotRowIcon::App(a, b, c) => {
                    // Live Calendar date too (see Markpad cells).
                    v.str(a).str(b).str(c)
                        .str(&markhor_render::dynamic_icon_version(a, c));
                }
                SpotRowIcon::Icon(a, b) => {
                    v.str(a).str(b)
                        .str(&markhor_render::dynamic_icon_version(a, ""));
                }
            }
            v.finish()
        };

        let win_w = tw + 2 * mg;
        let win_h = ph + 2 * mg;
        let specs: Vec<NodeSpec> = {
            // Card background as fixed-height bands (ids 10+i,
            // v0.0.36 finisher fix): a single full-height card
            // node resized — and therefore repainted +
            // re-presented whole — on every keystroke that
            // changed the result count. Bands keep stable
            // bounds/version across height changes (the card
            // interior does not depend on ph except at the
            // bottom edge, which lives in the last band), so a
            // height change repaints only the bottom band(s).
            let mut specs: Vec<NodeSpec> = Vec::new();
            let mut band_y = 0;
            let mut band_i = 0u64;
            while band_y < win_h {
                let band_h = spot_row_pitch(&m).min(win_h - band_y);
                // Bands near the bottom edge paint the card's
                // rounded corner / border / shadow, whose
                // position depends on ph — hash ph into those
                // bands only, or a shrink leaves a stale
                // square-cornered card bottom (proof-caught).
                let version = if band_y + band_h > mg + ph - 64 {
                    VersionBuilder::new().u64(common).i32(ph).finish()
                } else {
                    common
                };
                specs.push(
                    NodeSpec::new(10 + band_i, Bounds::new(0, band_y + dy_i, win_w, band_h), version)
                        .with_opacity(alpha),
                );
                band_y += band_h;
                band_i += 1;
            }
            specs.push(
                NodeSpec::new(2, Bounds::new(mg, mg + dy_i, tw, spot_first_row_y(&m)), VersionBuilder::new().u64(common).str(&query).finish())
                    .with_opacity(alpha),
            );
            for (i, r) in results.iter().enumerate() {
                let y = spot_first_row_y(&m) + i as i32 * spot_row_pitch(&m);
                specs.push(
                    NodeSpec::new(100 + i as u64, Bounds::new(mg, mg + y + dy_i, pw, spot_row_h(&m)), row_version(i, r, &row_icons[i]))
                        .with_opacity(alpha),
                );
            }
            // v0.0.92: scrollbar thumb node (id 5), only
            // while shown per scrollbar_visibility and only
            // when results overflow the 8-row viewport.
            if spot_sb_shown {
                if let Some(sb) = spot_scrollbar(pw, total, spot_scroll, &m) {
                    let version = VersionBuilder::new().u64(common)
                        .i32(spot_scroll).u64(total as u64).i32(ph).finish();
                    specs.push(
                        NodeSpec::new(5, Bounds::new(mg + sb.track_x, mg + sb.track_y + dy_i, 6, sb.track_h), version)
                            .with_opacity(alpha),
                    );
                }
            }
            if empty_note {
                specs.push(
                    NodeSpec::new(3, Bounds::new(mg, mg + spot_first_row_y(&m) + dy_i, pw, 40), VersionBuilder::new().u64(common).str(&query).finish())
                        .with_opacity(alpha),
                );
            }
            if preview_w > 0 {
                if let Some(sel) = self.spot_results.get(spot_sel as usize) {
                    let version = VersionBuilder::new().u64(common)
                        .str(&sel.kind).str(&sel.title).str(&sel.subtitle).str(&sel.action)
                        .i32(ph).finish();
                    specs.push(
                        NodeSpec::new(6, Bounds::new(mg + pw, mg + dy_i, preview_w, ph), version)
                            .with_opacity(alpha),
                    );
                }
            }
            specs
        };

        let sel_result = self.spot_results.get(spot_sel as usize).cloned();
        let sel_lines = sel_result.as_ref().map(|r| spot_preview_lines(r, &self.apps)).unwrap_or_default();
        let sel_icon = sel_result.as_ref().map(|r| match r.kind.as_str() {
            "app" => r.action.strip_prefix("appid:")
                .and_then(|id| self.apps.iter().find(|a| a.id == id))
                .map(|a| SpotRowIcon::App(a.icon.clone(), a.name.clone(), a.categories.clone()))
                .unwrap_or_else(|| SpotRowIcon::Icon("markhor-spotlight-app".into(), r.title.clone())),
            "file" => SpotRowIcon::Icon(
                if std::path::Path::new(&r.action).is_dir() { "folder".into() } else { "text-x-generic".into() },
                r.title.clone()),
            "calc" => SpotRowIcon::Icon("markhor-spotlight-calc".into(), "=".into()),
            "convert" => SpotRowIcon::Icon("markhor-spotlight-convert".into(), "⇄".into()),
            "define" => SpotRowIcon::Icon("markhor-spotlight-define".into(), "Aa".into()),
            "web" => SpotRowIcon::Icon("markhor-spotlight-web".into(), "◎".into()),
            _ => SpotRowIcon::Icon("markhor-spotlight-result".into(), r.title.clone()),
        });
        let icons = &mut self.icons;
        let bg = &self.spot_bg;
        let conn = &self.conn;
        let (_screen, _root, spot_win) = (self.screen, self.root, self.spot_win);
        let (spot_x, spot_y) = (self.spot_x, self.spot_y);
        let painter = &mut |id, ctx: &cairo::Context, _w, _h| {
            // Item P1: comp-off corners show the wallpaper, not
            // black. Painted by the card node (full window).
            let paint_backdrop = |_ctx: &cairo::Context| {};
            match id {
                10..=99 => {
                    // Card band: paint the whole card shifted so
                    // this band's slice lands in the band raster
                    // (the raster clips to the band).
                    let band_y = (id - 10) as i32 * spot_row_pitch(&m);
                    ctx.translate(0.0, -(band_y as f64));
                    paint_backdrop(ctx);
                    ctx.translate(mg as f64, mg as f64);
                    spot_paint_card(ctx, &m, &t, tw, ph, mg, bg.as_ref(), spot_x, spot_y);
                }
                2 => {
                    // Bounds origin is the card origin.
                    spot_paint_header(ctx, &m, &t, tw, &query);
                }
                5 => {
                    // Node-local: track origin; thumb offset
                    // within the track.
                    if let Some(sb) = spot_scrollbar(pw, total, spot_scroll, &m) {
                        markhor_render::fill_rounded(ctx, 0.0, (sb.thumb_y - sb.track_y) as f64,
                            markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                            t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
                6 => {
                    // Preview pane, node-local = pane box.
                    if let (Some(r), Some(icon)) = (&sel_result, &sel_icon) {
                        let mut fo = cairo::FontOptions::new().unwrap();
                        fo.set_antialias(cairo::Antialias::Gray);
                        ctx.set_font_options(&fo);
                        markhor_render::fill_rounded(ctx, 0.0, 16.0, 1.0, (ph - 32).max(1) as f64,
                            m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.7));
                        let isz = 64.0;
                        let ix = (preview_w as f64 - isz) / 2.0;
                        match icon {
                            SpotRowIcon::App(icon, name, cats) =>
                                icons.draw_icon_app(ctx, icon, name, cats, ix, 24.0, isz),
                            SpotRowIcon::Icon(icon, label) =>
                                icons.draw_icon(ctx, icon, label, ix, 24.0, isz),
                        }
                        let mut y = 24.0 + isz + 12.0;
                        // Title (up to 2 lines), then detail lines.
                        markhor_render::draw_text_multiline(ctx, 16.0, y, (preview_w - 32) as f64,
                            &m.font_family, m.font_size + 2.0, markhor_render::Weight::Semibold,
                            t.colors.c(&t.colors.text), &r.title, 2, true);
                        y += 40.0;
                        for line in &sel_lines {
                            if y > ph as f64 - 28.0 { break; }
                            markhor_render::draw_text_multiline(ctx, 16.0, y, (preview_w - 32) as f64,
                                &m.font_family, m.small_font_size + 1.0, markhor_render::Weight::Normal,
                                t.colors.c(&t.colors.text_secondary), line, 3, true);
                            // Pitch by wrapped length so a
                            // two-line comment never overlaps
                            // the next detail line.
                            let lines = (line.chars().count() as f64 / 34.0).ceil().max(1.0);
                            y += 16.0 + lines * 15.0;
                        }
                    }
                }
                3 => {
                    // Node-local: card coords shifted by the
                    // empty-note band's top.
                    // S6-022: the old y subtracted spot_first_row_y
                    // TWICE (translate + arithmetic), clipping
                    // "No results" out of its 40 px node — a blank
                    // white card. Card coords: centred in the
                    // empty band under the header.
                    ctx.translate(0.0, -(spot_first_row_y(&m) as f64));
                    let note = format!("No results for \"{}\"", query.chars().take(40).collect::<String>());
                    markhor_render::draw_text_box_vcenter(ctx, 0.0, spot_first_row_y(&m) as f64, pw as f64, 40.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &note, true);
                }
                _ => {
                    let i = (id - 100) as usize;
                    if let (Some(r), Some(icon)) = (results.get(i), row_icons.get(i)) {
                        let y = spot_first_row_y(&m) + i as i32 * spot_row_pitch(&m);
                        // Bounds origin is card (0, y): shift
                        // so row paint uses card coords.
                        ctx.translate(0.0, -(y as f64));
                        spot_paint_row(ctx, icons, &m, &t, &row, y, spot_scroll as usize + i == spot_sel as usize, r, icon);
                    }
                }
            }
        };
        if grouped || self.spot_prev_alpha < 0.999 {
            self.spot_scene.frame_present_changed(conn, spot_win, win_w, win_h, &specs, painter, m.repaint_block_px);
        } else {
            self.spot_scene.frame(conn, spot_win, win_w, win_h, &specs, painter);
        }
        self.spot_prev_alpha = alpha;
    }

    fn spot_activate(&mut self, idx: usize) {
        let Some(r) = self.spot_results.get(idx).cloned() else { return };
        println!("SPOTLIGHT_ACTIVATE idx={} kind={} title={}", idx, r.kind, r.title);
        match r.kind.as_str() {
            "app" => {
                self.spot_hide();
                // v0.0.12 item N3: resolve the desktop id back to
                // its entry and launch it properly.
                if let Some(id) = r.action.strip_prefix("appid:") {
                    if let Some(app) = self.apps.iter().find(|a| a.id == id).cloned() {
                        markhor_core::apps::record_recent(&app);
                        let _ = markhor_core::apps::launch_entry(&app, &[], &[], "markhor-launcher");
                    }
                } else if !r.action.is_empty() {
                    // v0.0.98: a bare-command action (a Contacts
                    // result's "markhor-contacts") actually launches
                    // it — before, Enter on a contact hid
                    // Moonlight and opened nothing.
                    if let Err(e) = std::process::Command::new(&r.action).spawn() {
                        markhor_core::apps::report_launch_failure(
                            "markhor-launcher", &r.title, &e.to_string());
                    }
                }
            }
            "file" => {
                self.spot_hide();
                if let Err(e) = std::process::Command::new("xdg-open").arg(&r.action).spawn() {
                    markhor_core::apps::report_launch_failure(
                        "markhor-launcher", &r.title, &e.to_string());
                }
            }
            // Mac-resemblance batch 1: Enter on a calc/convert/
            // dictionary result copies it (Spotlight behaviour);
            // action results run the real mechanism named in
            // markhor_search::ACTIONS.
            "calc" | "convert" => {
                self.spot_hide();
                copy_to_clipboard(r.title.trim_start_matches("= ").trim());
            }
            "define" => {
                self.spot_hide();
                copy_to_clipboard(&format!("{} — {}", r.title, r.subtitle));
            }
            "action" => {
                self.spot_hide();
                run_moonlight_action(&r.action);
            }
            "clipboard" => {
                self.spot_hide();
                copy_to_clipboard(&r.action);
            }
            "settings" => {
                self.spot_hide();
                if let Some(page) = r.action.strip_prefix("settings:") {
                    let _ = std::process::Command::new("markhor-settings")
                        .arg("--page").arg(page).spawn();
                }
            }
            "web" => {
                self.spot_hide();
                if let Err(e) = std::process::Command::new("xdg-open").arg(&r.action).spawn() {
                    markhor_core::apps::report_launch_failure(
                        "markhor-launcher", &r.title, &e.to_string());
                }
            }
            _ => {}
        }
    }
}

impl Launcher {
    /// Ctrl+Enter: reveal the selected file/app in Minder
    /// instead of opening it (Spotlight Cmd+Enter peer).
    fn spot_reveal(&mut self, idx: usize) {
        let Some(r) = self.spot_results.get(idx).cloned() else { return };
        let dir = match r.kind.as_str() {
            "file" => std::path::Path::new(&r.action).parent()
                .map(|p| p.to_string_lossy().to_string()),
            "app" => r.action.strip_prefix("appid:")
                .and_then(|id| self.apps.iter().find(|a| a.id == id))
                .and_then(|a| std::path::Path::new(&a.desktop_file).parent()
                    .map(|p| p.to_string_lossy().to_string())),
            _ => None,
        };
        if let Some(dir) = dir {
            println!("SPOTLIGHT_REVEAL dir={}", dir);
            self.spot_hide();
            markhor_core::apps::launch(&["markhor-files".into(), dir]);
        }
    }
}

/// Copy text via xclip/xsel (the session clipboard owner must
/// outlive Moonlight hiding; xclip forks into background by
/// default). No-op with a log line when neither is installed.
fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    for (cmd, args) in [("xclip", vec!["-selection", "clipboard"]), ("xsel", vec!["--clipboard", "--input"])] {
        if let Ok(mut child) = std::process::Command::new(cmd)
            .args(&args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            println!("SPOTLIGHT_COPY via={} bytes={}", cmd, text.len());
            return;
        }
    }
    println!("SPOTLIGHT_COPY_FAIL no xclip/xsel");
}

/// Execute a Moonlight system action (markhor_search::ACTIONS).
/// Each arm is the same mechanism the panel/control/dock use.
fn run_moonlight_action(id: &str) {
    println!("SPOTLIGHT_ACTION id={}", id);
    match id {
        "lock" => { markhor_core::apps::launch(&["markhor-lock".into()]); }
        "sleep" => { markhor_core::apps::launch(&["systemctl".into(), "suspend".into()]); }
        "empty-trash" => {
            // Same store/semantics as the Dock's empty_trash().
            let base = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
                .join(".local/share/Trash");
            let mut n = 0usize;
            for sub in ["files", "info"] {
                if let Ok(entries) = std::fs::read_dir(base.join(sub)) {
                    for e in entries.flatten() {
                        let p = e.path();
                        let ok = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(&p).is_ok() } else { std::fs::remove_file(&p).is_ok() };
                        if ok { n += 1; }
                    }
                }
            }
            println!("SPOTLIGHT_ACTION empty-trash removed={}", n);
        }
        "dark-mode" => { let _ = markhor_theme::Theme::set_mode("dark"); }
        "light-mode" => { let _ = markhor_theme::Theme::set_mode("light"); }
        "dnd" => {
            let path = markhor_core::config_file("notify.toml");
            let mut v = markhor_core::read_toml_json(&path);
            let cur = v.get("focus_mode").and_then(|b| b.as_str()).unwrap_or("");
            let next = if cur.is_empty() { "dnd" } else { "" };
            if let Some(obj) = v.as_object_mut() {
                obj.insert("focus_mode".into(), serde_json::json!(next));
                obj.insert("dnd".into(), serde_json::json!(next == "dnd"));
            }
            let _ = markhor_core::write_toml_json(&path, &v);
        }
        "screenshot" => { markhor_core::apps::launch(&["markhor-screenshot".into()]); }
        "settings" => { markhor_core::apps::launch(&["markhor-settings".into()]); }
        "mission-deck" => {
            let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "mission-control"}));
        }
        _ => {}
    }
}

fn main() {
    // v0.0.19 idle-PSS pass: return startup-transient heap pages
    // (icon/font decoding arenas) to the OS once settled, as
    // markhor-wm already does. One-shot; malloc_trim is thread-safe.
    markhor_render::spawn_heap_trim();
    // Item P5a: `markhor-launcher create` is the standalone launcher
    // editor (its own window + loop); anything else is the
    // Markpad/Moonlight service.
    if std::env::args().nth(1).map(|a| a == "create").unwrap_or(false) {
        create_editor_main();
        return;
    }
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-launcher", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let _ = atoms;
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("ARGB visual");
    let theme = LiveTheme::new();
    let (sw, sh) = markhor_x11::screen_size(&conn, screen);
    let win = markhor_x11::create_argb_window(
        &conn,
        screen,
        root,
        0,
        0,
        sw,
        sh,
        visual,
        colormap,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::EXPOSURE,
        true,
    )
    .expect("launcher window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-launcher");
    // Markpad must stay above normal windows: the WM re-raises the
    // focused frame, so advertise _NET_WM_STATE_ABOVE and let the WM
    // re-raise us after every frame raise (see markhor-wm raise_above_windows).
    let _ = conn.change_property32(
        PropMode::REPLACE,
        win,
        atoms.net_wm_state,
        AtomEnum::ATOM,
        &[atoms.net_wm_state_above],
    );
    let spot_w = spot_width(theme.metrics.spotlight_width, sw as i32);
    let mg0 = markhor_render::popup_margin(&theme.metrics);
    let spot_win = markhor_x11::create_argb_window(
        &conn,
        screen,
        root,
        ((sw as i32 - spot_w) / 2 - mg0) as i16,
        ((sh as i32 - 460) / 3 - mg0) as i16,
        (spot_w + 2 * mg0) as u16,
        (460 + 2 * mg0) as u16,
        visual,
        colormap,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::EXPOSURE,
        true,
    )
    .expect("spotlight window");
    markhor_x11::set_str_property(&conn, spot_win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-spotlight");
    let _ = conn.change_property32(
        PropMode::REPLACE,
        spot_win,
        atoms.net_wm_state,
        AtomEnum::ATOM,
        &[atoms.net_wm_state_above],
    );
    conn.flush().unwrap();

    let cmd_queue: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // Wake pipe (perf 2026-12-23): Markpad/Moonlight open
    // commands cut the idle socket wait short.
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let q = cmd_queue.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("launcher", move |req| {
            let cmd = req.get("cmd").and_then(|c| c.as_str()).unwrap_or("").to_string();
            q.lock().unwrap().push(cmd);
            if let Some(w) = waker { w.wake(); }
            serde_json::json!({"ok": true})
        });
    }

    let epoch_atom = markhor_x11::popup_epoch_atom(&conn);
    let lp_menu = markhor_appkit::context_menu(&conn, screen);
    let mut launcher = Launcher {
        conn,
        screen,
        root,
        win,
        atoms: atoms.clone(),
        visual,
        colormap,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        theme,
        apps: markhor_core::apps::scan(),
        query: String::new(),
        visible: false,
        page: 0,
        dot_hits: Vec::new(),
        per_page: 1,
        press_x: None,
        slide: None,
        veil_bg: None,
        hits: Vec::new(),
        filtered: Vec::new(),
        spot_win,
        spot_visible: false,
        spot_query: String::new(),
        spot_results: Vec::new(),
        spot_hits: Vec::new(),
        spot_scroll: 0,
        spot_sel: 0,
        spot_sb_drag: None,
        last_spot_scroll: std::time::Instant::now(),
        spot_bg: None,
        spot_x: 0,
        spot_y: 0,
        spot_h: 460, spot_h_cur: 0.0, spot_h_target: 0, spot_h_at: None, spot_h_frames: 0, spot_h_start: None,
        spot_mg: 0,
        epoch: 0,
        epoch_atom,
        spot_grabbed: false,
        entrance: None,
        spot_entrance: None,
        apps_stamp: markhor_core::apps::scan_stamp(),
        lp_scene: markhor_render::scene::Scene::new(),
        veil_gen: 0,
        lp_prev_animating: false,
        spot_prev_alpha: 1.0,
        lp_exposes: 0,
        spot_scene: markhor_render::scene::Scene::new(),
        spot_bg_gen: 0,
        spot_exposes: 0,
        spot_self_expose: false,
        spot_cache: std::collections::HashMap::new(),
        spot_rx: None, apps_rx: None,
        keymap: None,
        lp_size: (sw as i32, sh as i32),
        wp_veil: None,
        prewarm_idx: 0,
        prewarm_sig: (String::new(), false),
        started: std::time::Instant::now(),
        menu: lp_menu,
        menu_app: None,
        lp_order: Vec::new(),
        lp_folders: Vec::new(),
        items: Vec::new(),
        lp_sel: 0,
        lp_cols: 7,
        open_folder: None,
        menu_folder: None,
        lp_rename: None,
        lp_press: None,
        lp_drag: None,
        lp_drop: None,
    };
    // Clear any stale Markpad-open flag from a crashed
    // previous launcher so the Dock is never stranded hidden.
    set_launchpad_open(&launcher.conn, launcher.root, false);
    let _ = launcher.conn.change_window_attributes(launcher.root, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
    launcher.icons.set_mac_remap(launcher.theme.metrics.mac_style_icons);
    launcher.refilter();
    // r100fix1: `markhor-launcher spotlight` starts with
    // Moonlight open (panel fallback when IPC is down).
    if std::env::args().nth(1).map(|a| a == "spotlight").unwrap_or(false) {
        launcher.spot_show();
    }
    println!("LAUNCHER_READY apps={}", launcher.apps.len());
    markhor_core::log("markhor-launcher", "LAUNCHER_READY");

    loop {
        let cmds: Vec<String> = {
            let mut q = cmd_queue.lock().unwrap();
            q.drain(..).collect()
        };
        for cmd in cmds {
            match cmd.as_str() {
                "launchpad" => {
                    if launcher.visible {
                        launcher.hide();
                    } else {
                        launcher.show();
                    }
                }
                "hide" => launcher.hide(),
                "spotlight" => {
                    if launcher.spot_visible {
                        launcher.spot_hide();
                    } else {
                        launcher.spot_show();
                    }
                }
                _ => {}
            }
        }
        if launcher.theme.poll() {
            launcher.icons.set_theme(&launcher.theme.theme.icon_theme.clone());
            launcher.icons.set_mac_remap(launcher.theme.metrics.mac_style_icons);
            launcher.draw();
            if launcher.spot_visible {
                launcher.spot_draw();
            }
        }
        // Display changed while Markpad is open: relayout
        // now. screen_size is cached for 200 ms, so this is
        // not a round-trip per tick, and no event has to
        // arrive for the veil to cover the new screen.
        if launcher.visible {
            let (sw, sh) = markhor_x11::screen_size(&launcher.conn, launcher.screen);
            if launcher.lp_size != (sw as i32, sh as i32) {
                launcher.draw();
            }
        }
        launcher.prewarm_one_icon();
        // Page-slide animation tick (smooth scrolling token).
        if launcher.visible && launcher.slide.is_some() {
            launcher.draw();
        }
        // v0.0.19 entrance ticks.
        let lp_animating = launcher.visible
            && entrance_active(launcher.entrance.as_ref(), &launcher.theme.metrics);
        if lp_animating && launcher.slide.is_none() {
            launcher.draw();
        }
        // v0.1.4 stage 2: comp-off Moonlight slides its
        // window; the results height eases too (spot_h_cur).
        let spot_animating = launcher.spot_visible
            && (entrance_active(launcher.spot_entrance.as_ref(), &launcher.theme.metrics)
                || launcher.spot_h_unsettled());
        if spot_animating {
            launcher.spot_draw();
        }
        launcher.poll_workers();
        let event = match launcher.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                // v0.0.28 frame pacing (30 fps reduced profile).
                let frame = launcher.theme.metrics.frame_interval_ms(
                    launcher.theme.metrics.reduced_performance(markhor_x11::comp_off(&launcher.conn, launcher.root)),
                );
                // Block on the X socket + IPC wake pipe
                // (perf 2026-12-23). Hidden and settled the
                // only periodic work is the 200 ms-gated
                // theme poll, so 250 ms; icon prewarm still
                // progressing keeps the old 25 ms tick.
                let prewarming = !launcher.visible && !launcher.spot_visible
                    && launcher.prewarm_idx < launcher.apps.len();
                let wait = if launcher.spot_rx.is_some() || launcher.apps_rx.is_some() {
                    8
                } else if launcher.slide.is_some() || lp_animating || spot_animating {
                    frame
                } else if prewarming {
                    25
                } else if !launcher.visible && !launcher.spot_visible {
                    250
                } else {
                    100
                };
                let extra: &[i32] = match &wake_pipe {
                    Some(p) => &[p.read_fd()],
                    None => &[],
                };
                markhor_x11::wait_readable_fds(&launcher.conn, extra, wait);
                if let Some(p) = &wake_pipe { p.drain(); }
                continue;
            }
            Err(_) => break,
        };
        if !launcher.visible && !launcher.spot_visible {
            continue;
        }
        // S6-006: an open Markpad context menu claims events.
        if launcher.menu.is_open() {
            match launcher.menu.handle_event(&launcher.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    launcher.app_menu_action(&a);
                    let _ = launcher.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    let _ = launcher.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        match event {
            Event::PropertyNotify(e) => {
                // Item P8: another shell popup opened — close ours.
                if e.atom == launcher.epoch_atom
                    && markhor_x11::popup_epoch(&launcher.conn, launcher.root) != launcher.epoch
                {
                    if launcher.visible {
                        launcher.hide();
                        println!("LAUNCHPAD_EPOCH_CLOSE");
                    }
                    if launcher.spot_visible {
                        launcher.spot_hide();
                        println!("SPOTLIGHT_EPOCH_CLOSE");
                    }
                }
            }
            Event::Expose(e) => {
                // v0.0.53: shape changes emit one Expose per
                // rounded-row rect (~20); drawing+invalidating
                // per rect full-presented Moonlight ~50x per
                // open (perf gate). Coalesce to the last rect.
                if e.count > 0 {
                    continue;
                }
                if e.window == launcher.win {
                    // First expose is the map expose (content
                    // already presented; diff sends nothing).
                    // Later exposes mean uncover: full repaint.
                    if launcher.lp_exposes > 0 {
                        launcher.lp_scene.invalidate_present();
                    }
                    launcher.lp_exposes += 1;
                    launcher.draw();
                } else if e.window == launcher.spot_win {
                    // Map expose: content already presented.
                    // Later exposes (uncover, resize strip the
                    // diff did not cover): full repaint.
                    if launcher.spot_exposes > 0 && !launcher.spot_self_expose {
                        launcher.spot_scene.invalidate_present();
                    }
                    launcher.spot_self_expose = false;
                    launcher.spot_exposes += 1;
                    launcher.spot_draw();
                }
            }
            Event::ButtonPress(e) if e.event == launcher.spot_win => {
                let mg = launcher.spot_mg;
                let (x, y) = (e.event_x as i32 - mg, e.event_y as i32 - mg);
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.92: wheel over the results area
                    // scrolls results only, 3 rows/notch via
                    // scroll_factor, clamped at both ends;
                    // wheel over the header/outside scrolls
                    // nothing (and never activates a row).
                    let (sw, _) = markhor_x11::screen_size(&launcher.conn, launcher.screen);
                    let pw = spot_width(launcher.theme.metrics.spotlight_width, sw as i32);
                    let track_h = (SPOT_VISIBLE - 1) * spot_row_pitch(&launcher.theme.metrics) + spot_row_h(&launcher.theme.metrics);
                    let over_results = x >= 0 && x < pw
                        && y >= spot_first_row_y(&launcher.theme.metrics)
                        && y < spot_first_row_y(&launcher.theme.metrics) + track_h
                        && !launcher.spot_results.is_empty();
                    if over_results {
                        let max_off = spot_max_off(launcher.spot_results.len());
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * launcher.theme.metrics.scroll_factor()) as i32;
                        launcher.spot_scroll = (launcher.spot_scroll + delta).clamp(0, max_off);
                        launcher.last_spot_scroll = std::time::Instant::now();
                        println!("SPOTLIGHT_SCROLL offset={} max={}", launcher.spot_scroll, max_off);
                        launcher.spot_draw();
                    }
                } else if e.detail == 1 && launcher.spot_scrollbar_press(x, y) {
                    // v0.0.92: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    if let Some(&(_, _, _, _, idx)) = launcher
                        .spot_hits
                        .iter()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
                    {
                        launcher.spot_activate(idx);
                    } else {
                        launcher.spot_hide();
                    }
                }
            }
            Event::ButtonRelease(e) if e.event == launcher.spot_win => {
                if e.detail == 1 && launcher.spot_sb_drag.is_some() {
                    // v0.0.92: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = launcher.spot_sb_drag.take().unwrap();
                    launcher.last_spot_scroll = std::time::Instant::now();
                    println!("SPOTLIGHT_SB_DRAG_END offset={} max={}", launcher.spot_scroll, max_off);
                    launcher.spot_draw();
                }
            }
            Event::MotionNotify(e) if e.event == launcher.spot_win => {
                // Hover selects the row under the pointer.
                if launcher.spot_sb_drag.is_none() {
                    let (hx, hy) = (e.event_x as i32 - launcher.spot_mg, e.event_y as i32 - launcher.spot_mg);
                    if let Some(&(_, _, _, _, idx)) = launcher.spot_hits.iter()
                        .find(|(x, y, w, h, _)| hx >= *x && hx < x + w && hy >= *y && hy < y + h)
                    {
                        if launcher.spot_sel != idx as i32 {
                            launcher.spot_sel = idx as i32;
                            launcher.spot_draw();
                        }
                    }
                }
                // v0.0.92: results thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = launcher.spot_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32 - launcher.spot_mg, grab, track_y, track_h, thumb_h, max_off);
                    launcher.last_spot_scroll = std::time::Instant::now();
                    if next != launcher.spot_scroll {
                        launcher.spot_scroll = next;
                        println!("SPOTLIGHT_SB_DRAG offset={} max={}", next, max_off);
                        launcher.spot_draw();
                    }
                }
            }
            Event::MotionNotify(e) if e.event == launcher.win && launcher.visible => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if launcher.lp_drag.is_none() {
                    if let Some((pos, sx, sy)) = launcher.lp_press {
                        if (x - sx).abs() + (y - sy).abs() > 8
                            && launcher.query.is_empty() {
                            launcher.lp_drag = Some((pos, x, y));
                            println!("MARKPAD_DRAG_BEGIN pos={}", pos);
                        }
                    }
                }
                if let Some((pos, _, _)) = launcher.lp_drag {
                    launcher.lp_drag = Some((pos, x, y));
                    // Drop target: cell under pointer; centre
                    // 50% = into-folder, edge = reorder slot.
                    launcher.lp_drop = launcher.hits.iter()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
                        .map(|(hx, hy, hw, hh, p)| {
                            let into = x > hx + hw / 4 && x < hx + 3 * hw / 4
                                && y > hy + hh / 4 && y < hy + 3 * hh / 4
                                && *p != pos && launcher.open_folder.is_none();
                            (*p, into)
                        });
                    launcher.draw();
                }
            }
            Event::KeyPress(e) if e.event == launcher.spot_win => {
                // v0.0.224: keysym decode via the server
                // keymap (refreshed on show). Hardcoded
                // evdev 111/116 was dead on the owner's
                // RDP keymap while typing worked.
                let key = match &launcher.keymap {
                    Some(km) => km.decode(e.detail, u16::from(e.state)),
                    None => markhor_appkit::decode_key(e.detail, u16::from(e.state)),
                };
                match key {
                    Some(markhor_appkit::Key::Escape) => launcher.spot_hide(),
                    Some(markhor_appkit::Key::Enter) => {
                        if u16::from(e.state) & 4 != 0 {
                            launcher.spot_reveal(launcher.spot_sel.max(0) as usize);
                        } else {
                            launcher.spot_activate(launcher.spot_sel.max(0) as usize);
                        }
                    }
                    Some(markhor_appkit::Key::Tab) => {
                        // Complete the query to the selected title.
                        if let Some(r) = launcher.spot_results.get(launcher.spot_sel.max(0) as usize).cloned() {
                            if matches!(r.kind.as_str(), "app" | "file") {
                                launcher.spot_query = r.title.clone();
                                launcher.spot_refilter();
                                launcher.spot_draw();
                            }
                        }
                    }
                    // Up/Down move the selection, clamped
                    // at both ends (no wrap past the list
                    // being read); scroll follows.
                    Some(markhor_appkit::Key::Up | markhor_appkit::Key::Down
                        | markhor_appkit::Key::PageUp | markhor_appkit::Key::PageDown
                        | markhor_appkit::Key::Home | markhor_appkit::Key::End) => {
                        let total = launcher.spot_results.len();
                        if total > 0 {
                            // R267: Page/Home/End jump too.
                            let step: i32 = match key {
                                Some(markhor_appkit::Key::Down) => 1,
                                Some(markhor_appkit::Key::Up) => -1,
                                Some(markhor_appkit::Key::PageDown) => SPOT_VISIBLE,
                                Some(markhor_appkit::Key::PageUp) => -SPOT_VISIBLE,
                                Some(markhor_appkit::Key::Home) => i32::MIN,
                                _ => i32::MAX,
                            };
                            launcher.spot_sel = markhor_appkit::list_jump(
                                launcher.spot_sel, total, step);
                            launcher.spot_scroll = spot_follow(
                                launcher.spot_sel, launcher.spot_scroll, total);
                            launcher.last_spot_scroll = std::time::Instant::now();
                            println!("SPOTLIGHT_SELECT sel={} offset={} max={} detail={}",
                                launcher.spot_sel, launcher.spot_scroll,
                                spot_max_off(total), e.detail);
                            launcher.spot_draw();
                        }
                    }
                    Some(markhor_appkit::Key::Backspace) => {
                        launcher.spot_query.pop();
                        launcher.spot_refilter();
                        launcher.spot_draw();
                    }
                    Some(markhor_appkit::Key::Char(ch)) => {
                        launcher.spot_query.push(ch);
                        launcher.spot_refilter();
                        launcher.spot_draw();
                    }
                    _ => {
                        // Unmatched: log the raw detail so
                        // an RDP log is decisive, then try
                        // the legacy rich char map.
                        if let Some(ch) = keycode_to_char_rich(e.detail, u16::from(e.state)) {
                            launcher.spot_query.push(ch);
                            launcher.spot_refilter();
                            launcher.spot_draw();
                        } else {
                            println!("SPOTLIGHT_KEY_UNMATCHED detail={} state={}",
                                e.detail, u16::from(e.state));
                        }
                    }
                }
            }
            Event::ButtonPress(e) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                // Wheel paging (v0.0.8): direction token flips the
                // step, exactly like every other scrolling surface.
                if e.detail == 4 || e.detail == 5 {
                    let raw: i32 = if e.detail == 5 { 1 } else { -1 };
                    let step = if launcher.theme.metrics.scroll_factor() >= 0.0 { raw } else { -raw };
                    let to = (launcher.page as i32 + step).max(0) as usize;
                    launcher.set_page(to);
                } else if e.detail == 3 {
                    // S6-006: right-click an app/folder = its menu.
                    if let Some(&(_, _, _, _, pos)) = launcher
                        .hits
                        .iter()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
                    {
                        launcher.lp_sel = pos;
                        match launcher.items.get(pos).copied() {
                            Some(LpItem::App(ai)) => launcher.open_app_menu(ai, e.root_x as i32, e.root_y as i32),
                            Some(LpItem::Folder(fi)) => launcher.open_folder_menu(fi, e.root_x as i32, e.root_y as i32),
                            None => {}
                        }
                    }
                } else if e.detail == 1 {
                    // Page dots jump directly.
                    if let Some(&(_, _, _, _, p)) = launcher
                        .dot_hits
                        .iter()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
                    {
                        launcher.set_page(p);
                    } else if let Some(&(_, _, _, _, pos)) = launcher
                        .hits
                        .iter()
                        .find(|(hx, hy, hw, hh, _)| x >= *hx && x < hx + hw && y >= *hy && y < hy + hh)
                    {
                        // Pending press: release decides click
                        // (launch/open) vs drag (reorder/folder).
                        launcher.lp_sel = pos;
                        launcher.lp_press = Some((pos, x, y));
                        launcher.draw();
                    } else {
                        // Press on empty veil: remember for a paging
                        // drag; a plain click (no drag) dismisses
                        // (or closes an open folder first).
                        launcher.press_x = Some(x);
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && launcher.visible {
                    if let Some((pos, _, _)) = launcher.lp_drag.take() {
                        launcher.lp_press = None;
                        let drop = launcher.lp_drop.take();
                        match drop {
                            Some((to, into)) => launcher.lp_drop_item(pos, to, into),
                            None => {
                                if launcher.open_folder.is_some() {
                                    launcher.lp_drop_item(pos, usize::MAX, false);
                                } else {
                                    launcher.draw();
                                }
                            }
                        }
                    } else if let Some((pos, _, _)) = launcher.lp_press.take() {
                        launcher.lp_activate(pos);
                    } else if let Some(px) = launcher.press_x.take() {
                        let dx = e.event_x as i32 - px;
                        if dx.abs() > 60 {
                            // Drag paging: dragging the content left
                            // brings the next page under Natural
                            // scrolling; Traditional inverts.
                            let mut step: i32 = if dx < 0 { 1 } else { -1 };
                            if launcher.theme.metrics.scroll_direction != "natural" {
                                step = -step;
                            }
                            let to = (launcher.page as i32 + step).max(0) as usize;
                            launcher.set_page(to);
                        } else if launcher.open_folder.is_some() {
                            launcher.open_folder = None;
                            launcher.refilter();
                            launcher.draw();
                        } else {
                            launcher.hide();
                        }
                    }
                }
            }
            Event::KeyPress(e) => {
                let key = match &launcher.keymap {
                    Some(km) => km.decode(e.detail, u16::from(e.state)),
                    None => markhor_appkit::decode_key(e.detail, u16::from(e.state)),
                };
                // Folder rename editing claims the keyboard.
                if launcher.lp_rename.is_some() {
                    match key {
                        Some(markhor_appkit::Key::Escape) => { launcher.lp_rename = None; launcher.draw(); }
                        Some(markhor_appkit::Key::Enter) => {
                            if let Some((fi, name)) = launcher.lp_rename.take() {
                                let name = name.trim().to_string();
                                if !name.is_empty() && fi < launcher.lp_folders.len() {
                                    let old = launcher.lp_folders[fi].name.clone();
                                    let name = if name == old { name } else {
                                        lp_unique_name(&name, &launcher.lp_folders)
                                    };
                                    launcher.lp_folders[fi].name = name.clone();
                                    for tok in launcher.lp_order.iter_mut() {
                                        if *tok == format!("folder:{}", old) {
                                            *tok = format!("folder:{}", name);
                                        }
                                    }
                                    lp_save(&launcher.lp_order, &launcher.lp_folders);
                                    println!("MARKPAD_FOLDER_RENAMED name={}", name);
                                }
                            }
                            launcher.refilter();
                            launcher.draw();
                        }
                        Some(markhor_appkit::Key::Backspace) => {
                            if let Some((_, name)) = &mut launcher.lp_rename { name.pop(); }
                            launcher.draw();
                        }
                        Some(markhor_appkit::Key::Char(ch)) => {
                            if let Some((_, name)) = &mut launcher.lp_rename {
                                if name.chars().count() < 32 { name.push(ch); }
                            }
                            launcher.draw();
                        }
                        _ => {}
                    }
                    let _ = launcher.conn.flush();
                    continue;
                }
                match key {
                    Some(markhor_appkit::Key::Escape) => {
                        if launcher.open_folder.is_some() {
                            launcher.open_folder = None;
                            launcher.refilter();
                            launcher.draw();
                        } else if !launcher.query.is_empty() {
                            launcher.query.clear();
                            launcher.refilter();
                            launcher.draw();
                        } else {
                            launcher.hide();
                        }
                    }
                    Some(markhor_appkit::Key::Enter) => {
                        launcher.lp_activate(launcher.lp_sel);
                    }
                    // Grid selection: arrows move the bubble,
                    // page follows; PageUp/PageDown still page.
                    Some(markhor_appkit::Key::Right | markhor_appkit::Key::Left
                        | markhor_appkit::Key::Up | markhor_appkit::Key::Down
                        | markhor_appkit::Key::Tab) => {
                        let n = launcher.items.len();
                        if n > 0 {
                            let cols = launcher.lp_cols.max(1) as i32;
                            let step = match key {
                                Some(markhor_appkit::Key::Right) => 1,
                                Some(markhor_appkit::Key::Left) => -1,
                                Some(markhor_appkit::Key::Down) => cols,
                                Some(markhor_appkit::Key::Up) => -cols,
                                _ => 1, // Tab
                            };
                            let cur = launcher.lp_sel as i32;
                            let next = if matches!(key, Some(markhor_appkit::Key::Tab)) {
                                (cur + 1).rem_euclid(n as i32)
                            } else {
                                (cur + step).clamp(0, n as i32 - 1)
                            };
                            launcher.lp_sel = next as usize;
                            let want_page = launcher.lp_sel / launcher.per_page.max(1);
                            if want_page != launcher.page {
                                launcher.set_page(want_page);
                            } else {
                                launcher.draw();
                            }
                            println!("MARKPAD_SELECT pos={} page={}", launcher.lp_sel, launcher.page);
                        }
                    }
                    Some(markhor_appkit::Key::PageDown) => {
                        launcher.set_page(launcher.page + 1);
                    }
                    Some(markhor_appkit::Key::PageUp) => {
                        launcher.set_page(launcher.page.saturating_sub(1));
                    }
                    Some(markhor_appkit::Key::Home) => {
                        launcher.lp_sel = 0;
                        launcher.set_page(0);
                        launcher.draw();
                    }
                    Some(markhor_appkit::Key::End) => {
                        launcher.lp_sel = launcher.items.len().saturating_sub(1);
                        let pages = launcher.items.len()
                            .div_ceil(launcher.per_page.max(1));
                        launcher.set_page(pages.saturating_sub(1));
                        launcher.draw();
                    }
                    Some(markhor_appkit::Key::Backspace) => {
                        launcher.query.pop();
                        launcher.refilter();
                        launcher.draw();
                    }
                    Some(markhor_appkit::Key::Char(ch)) => {
                        launcher.open_folder = None;
                        launcher.query.push(ch);
                        launcher.refilter();
                        launcher.draw();
                    }
                    _ => {
                        if let Some(ch) = keycode_to_char(e.detail, u16::from(e.state)) {
                            launcher.open_folder = None;
                            launcher.query.push(ch);
                            launcher.refilter();
                            launcher.draw();
                        }
                    }
                }
            }
            _ => {}
        }
        let _ = launcher.conn.flush();
    }
}

/// Richer map for Moonlight: shifted digit symbols for arithmetic.
fn keycode_to_char_rich(detail: u8, state: u16) -> Option<char> {
    let shift = state & 1 != 0;
    if shift {
        let sym = match detail {
            10 => '!',
            11 => '@',
            12 => '#',
            13 => '$',
            14 => '%',
            15 => '^',
            16 => '&',
            17 => '*',
            18 => '(',
            19 => ')',
            20 => '_',
            21 => '+',
            59 => '<',
            60 => '>',
            61 => '?',
            47 => ':',
            48 => '"',
            _ => return keycode_to_char(detail, state),
        };
        return Some(sym);
    }
    keycode_to_char(detail, state)
}

/// Minimal US-layout keycode -> char mapping (evdev keycodes as used by
/// Xvfb/Xorg with a pc105 us layout). Good enough for search filtering.
fn keycode_to_char(detail: u8, state: u16) -> Option<char> {
    let shift = state & 1 != 0;
    let base = match detail {
        24..=33 => "qwertyuiop".chars().nth((detail - 24) as usize),
        38..=46 => "asdfghjkl".chars().nth((detail - 38) as usize),
        52..=58 => "zxcvbnm".chars().nth((detail - 52) as usize),
        10..=19 => "1234567890".chars().nth((detail - 10) as usize),
        59 => Some(','),
        60 => Some('.'),
        61 => Some('/'),
        47 => Some(';'),
        48 => Some('\''),
        20 => Some('-'),
        21 => Some('='),
        // v0.0.12 item N3: the space key was missing, so every
        // multi-word query lost its spaces ("Broken App" became
        // "BrokenApp" and matched nothing) — multi-word app
        // names were unfindable in Moonlight.
        65 => Some(' '),
        _ => None,
    }?;
    Some(if shift { base.to_ascii_uppercase() } else { base })
}

/// v0.0.129 Create Launcher dialog status bound.
/// Audit: the status line painted unbounded via
/// draw_text at (24, 302*s), left of the Cancel
/// button (x=250). The longest status, "Name and
/// Command are both required" (34 chars) measures
/// line_w=246 even at the default text size, so
/// its ink ended at 270, under the Cancel button;
/// at larger customised sizes it ran further.
/// Now it
/// ellipsises into the width before Cancel after
/// the spacing_sm gap, ink at the same origin, so
/// a line that fits paints exactly as before.
fn editor_status_max_w(spacing_sm: i32) -> f64 {
    (250.0 - 24.0 - spacing_sm as f64).max(0.0)
}

/// Item P5a: the Create Launcher editor. A small form — name,
/// command, icon (cycle), category (cycle) — that writes a real
/// .desktop into ~/.local/share/applications, where the app
/// scanner (Markpad/Moonlight/Dock pinning) picks it up on
/// its next scan, like any installed application.
fn create_editor_main() {
    const ICONS: &[&str] = &[
        "utilities-terminal",
        "text-editor",
        "application-software",
        "utilities-system-monitor",
        "web-browser",
        "folder",
        "markhor-calculator",
        "markhor-music",
        "image-viewer",
        "preferences-system",
    ];
    const CATS: &[&str] = &["Utility", "System", "Development", "Graphics", "Network", "Office", "AudioVideo", "Game"];
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(_) => std::process::exit(1),
    };
    let root = markhor_x11::root(&conn, screen);
    let (visual, colormap) = match markhor_x11::argb_visual(&conn, screen) {
        Some(v) => v,
        None => std::process::exit(1),
    };
    let mut theme = LiveTheme::new();
    let (sw, sh) = markhor_x11::screen_size(&conn, screen);
    // The form's y layout was designed at the 13 pt default
    // (heading 17 pt). At larger text sizes every row scales by
    // the same factor and the window grows with it — otherwise
    // the heading collides with the Name field and the hint
    // line falls off the bottom (v0.0.14 screenshot audit).
    let s0 = ((theme.metrics.font_size + 4.0) / 17.0).max(1.0);
    let (w, h) = (470, (344.0 * s0) as i32 + 8);
    let win = match markhor_x11::create_argb_window(
        &conn,
        screen,
        root,
        ((sw as i32 - w) / 2) as i16,
        ((sh as i32 - h) / 3) as i16,
        w as u16,
        h as u16,
        visual,
        colormap,
        EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::EXPOSURE,
        false,
    ) {
        Ok(w_) => w_,
        Err(_) => std::process::exit(1),
    };
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "Create Launcher");
    let _ = conn.map_window(win);
    let _ = conn.set_input_focus(InputFocus::PARENT, win, Time::CURRENT_TIME);
    let _ = conn.flush();
    println!("LAUNCHER_EDITOR_READY");
    let mut name = String::new();
    let mut command = String::new();
    let mut focus = 0usize; // 0 name, 1 command
    let mut icon_idx = 0usize;
    let mut cat_idx = 0usize;
    let mut status = String::new();
    // v0.0.129 last logged status geometries.
    let status_log = std::cell::RefCell::new(Vec::<String>::new());
    let draw = |conn: &Conn, theme: &LiveTheme, name: &str, command: &str, focus: usize, icon_idx: usize, cat_idx: usize, status: &str| {
        let m = theme.metrics.clone();
        let t = theme.theme.clone();
        // Row positions scale with the text size (see s0 above);
        // the hit zones in the event loop use the same factor.
        let s = ((m.font_size + 4.0) / 17.0).max(1.0);
        let mut surface = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surface).unwrap();
            markhor_render::fill_rounded(&ctx, 0.0, 0.0, w as f64, h as f64, m.card_radius, t.colors.c(&t.colors.surface));
            markhor_render::draw_text(&ctx, 24.0, 40.0 * s, &m.font_family, m.font_size + 4.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Create Launcher");
            let field = |ctx: &cairo::Context, y: f64, label: &str, value: &str, focused: bool, m: &markhor_theme::Metrics, t: &markhor_theme::Theme| {
                markhor_render::draw_text(ctx, 24.0, y + 16.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), label);
                let border = if focused { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) };
                markhor_render::stroke_rounded(ctx, 110.0, y, 336.0, 26.0, m.control_radius, border, 1.5);
                let shown = if value.is_empty() && focused { "|" } else { value };
                markhor_render::draw_text_box_vcenter(ctx, 118.0, y, 320.0, 26.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), shown, false);
            };
            field(&ctx, 78.0 * s, "Name", name, focus == 0, &m, &t);
            field(&ctx, 122.0 * s, "Command", command, focus == 1, &m, &t);
            markhor_render::draw_text(&ctx, 24.0, 182.0 * s, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Icon");
            markhor_render::fill_rounded(&ctx, 110.0, 166.0 * s, 200.0, 26.0, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.6));
            markhor_render::stroke_rounded(&ctx, 110.0, 166.0 * s, 200.0, 26.0, m.control_radius, t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box_vcenter(&ctx, 118.0, 166.0 * s, 184.0, 26.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), ICONS[icon_idx], false);
            markhor_render::draw_text(&ctx, 24.0, 226.0 * s, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Category");
            markhor_render::fill_rounded(&ctx, 110.0, 210.0 * s, 200.0, 26.0, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.6));
            markhor_render::stroke_rounded(&ctx, 110.0, 210.0 * s, 200.0, 26.0, m.control_radius, t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box_vcenter(&ctx, 118.0, 210.0 * s, 184.0, 26.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), CATS[cat_idx], false);
            // Buttons: Cancel (x 250) / Create (x 350), y 282 * s.
            markhor_render::fill_rounded(&ctx, 250.0, 282.0 * s, 90.0, 30.0, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.7));
            markhor_render::stroke_rounded(&ctx, 250.0, 282.0 * s, 90.0, 30.0, m.control_radius, t.colors.c(&t.colors.border), 1.0);
            markhor_render::draw_text_box_vcenter(&ctx, 250.0, 282.0 * s, 90.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Cancel", true);
            // 2026-12-21: filled pair (hardcoded white on
            // the raw dark blue measured 3.65:1).
            let (create_fill, create_ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(&ctx, 350.0, 282.0 * s, 96.0, 30.0, m.control_radius, create_fill);
            markhor_render::draw_text_box_vcenter(&ctx, 350.0, 282.0 * s, 96.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, create_ink, "Create", true);
            if !status.is_empty() {
                // v0.0.129: boxed status line (was
                // unbounded draw_text; it ran under
                // the Cancel button).
                let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, status);
                let status_max = editor_status_max_w(m.spacing_sm);
                let log = format!("line_w={} max_w={} x=24 w={} chars={}",
                    line_w.round() as i32, status_max.round() as i32, w,
                    status.chars().count());
                if !status_log.borrow().contains(&log) {
                    println!("LAUNCHER_EDITOR_STATUS {}", log);
                    status_log.borrow_mut().push(log);
                }
                markhor_render::draw_text_box(&ctx, 24.0, 302.0 * s, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), status, false);
            }
            markhor_render::draw_text(&ctx, 24.0, 330.0 * s, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Tab switches fields · Enter creates · Esc cancels");
        }
        markhor_render::present(conn, win, &mut surface, 0, 0);
        let _ = conn.flush();
    };
    draw(&conn, &theme, &name, &command, focus, icon_idx, cat_idx, &status);
    let do_create = |name: &str, command: &str, icon_idx: usize, cat_idx: usize| -> Result<std::path::PathBuf, String> {
        let clean = |v: &str| v.replace(['\n', '\r'], " ");
        let (name, command) = (clean(name.trim()), clean(command.trim()));
        if name.is_empty() || command.is_empty() {
            return Err("Name and Command are both required".into());
        }
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        if slug.is_empty() {
            return Err("The name needs at least one letter or digit".into());
        }
        // S6-012: the command must name a program that exists
        // ("no-such-binary-xyz" was accepted and written, a
        // dead icon in Markpad forever).
        match command_program(&command) {
            Some(prog) if markhor_core::apps::exe_exists(&prog) => {}
            Some(_) => return Err("Command not found on this system".into()),
            None => return Err("Name and Command are both required".into()),
        }
        let home = std::env::var("HOME").map_err(|_| "no HOME".to_string())?;
        let dir = std::path::PathBuf::from(home).join(".local/share/applications");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}.desktop", slug));
        // S6-012: never silently overwrite an existing launcher.
        if path.exists() {
            return Err(format!("A launcher named \"{}\" already exists", name));
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec={}\nIcon={}\nCategories={};\nTerminal=false\n",
            name, command, ICONS[icon_idx], CATS[cat_idx]
        );
        std::fs::write(&path, body).map_err(|e| e.to_string())?;
        Ok(path)
    };
    loop {
        if theme.poll() {
            draw(&conn, &theme, &name, &command, focus, icon_idx, cat_idx, &status);
        }
        let event = match conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                std::thread::sleep(std::time::Duration::from_millis(30));
                continue;
            }
            Err(_) => break,
        };
        match event {
            Event::Expose(e) => {
                if e.window == win {
                    draw(&conn, &theme, &name, &command, focus, icon_idx, cat_idx, &status);
                }
            }
            Event::ButtonPress(e) => {
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                // Hit zones use the draw layout's scale factor.
                let s = ((theme.metrics.font_size + 4.0) / 17.0).max(1.0);
                let in_y = |lo: f64, hi: f64| (y as f64) >= lo * s && (y as f64) < hi * s;
                if in_y(78.0, 104.0) {
                    focus = 0;
                } else if in_y(122.0, 148.0) {
                    focus = 1;
                } else if in_y(166.0, 192.0) && x >= 110 && x < 310 {
                    icon_idx = (icon_idx + 1) % ICONS.len();
                } else if in_y(210.0, 236.0) && x >= 110 && x < 310 {
                    cat_idx = (cat_idx + 1) % CATS.len();
                } else if in_y(282.0, 312.0) && x >= 250 && x < 340 {
                    break; // Cancel
                } else if in_y(282.0, 312.0) && x >= 350 && x < 446 {
                    match do_create(&name, &command, icon_idx, cat_idx) {
                        Ok(path) => {
                            println!("LAUNCHER_CREATED {}", path.display());
                            break;
                        }
                        Err(msg) => status = msg,
                    }
                }
                draw(&conn, &theme, &name, &command, focus, icon_idx, cat_idx, &status);
            }
            Event::KeyPress(e) => {
                match e.detail {
                    9 => break, // Escape
                    23 => {
                        focus = (focus + 1) % 2;
                    }
                    36 => match do_create(&name, &command, icon_idx, cat_idx) {
                        Ok(path) => {
                            println!("LAUNCHER_CREATED {}", path.display());
                            break;
                        }
                        Err(msg) => status = msg,
                    },
                    22 => {
                        if focus == 0 {
                            name.pop();
                        } else {
                            command.pop();
                        }
                    }
                    _ => {
                        if let Some(ch) = keycode_to_char(e.detail, u16::from(e.state)) {
                            if focus == 0 {
                                name.push(ch);
                            } else {
                                command.push(ch);
                            }
                        }
                    }
                }
                draw(&conn, &theme, &name, &command, focus, icon_idx, cat_idx, &status);
            }
            _ => {}
        }
    }
    let _ = conn.destroy_window(win);
    let _ = conn.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner defect T7: bubble insets symmetric, icon padded,
    /// text inset from the bubble edge >= 8 px, title/subtitle
    /// one column, two-line block centred in the row.
    #[test]
    fn audit_20261220_command_program() {
        assert_eq!(command_program("no-such-binary-xyz --flag").as_deref(), Some("no-such-binary-xyz"));
        assert_eq!(command_program("markhor-clock").as_deref(), Some("markhor-clock"));
        assert_eq!(command_program("env FOO=1 BAR=x /usr/bin/foo -a").as_deref(), Some("/usr/bin/foo"));
        assert_eq!(command_program("\"/opt/my app/run\" x").as_deref(), Some("/opt/my app/run"));
        assert_eq!(command_program("  "), None);
        assert!(!markhor_core::apps::exe_exists("no-such-binary-xyz"));
        // S6-021: toggle contents are part of the cache key.
        assert!(spot_cache_key("zebra").ends_with("zebra"));
    }

    #[test]
    fn moonlight_header_metric_centred() {
        // Owner #13: band is card-top 6 .. separator 58+delta;
        // centre 32+delta/2 (old ink box centre was 30+delta/2,
        // 2 px high before ink-vs-metric error). Baseline from
        // font metrics, same for placeholder and typed text.
        let m = markhor_theme::Metrics::default();
        assert_eq!(spot_header_centre(&m), 32.0);
        // ascent 17, descent 4 (18px font approx): baseline
        // 32 + 6.5 = 38.5; cap ink (~13) spans 25.5..38.5,
        // ink centre 32 = band centre exactly.
        assert_eq!(spot_header_baseline(&m, 17.0, 4.0), 37.5);
        let mut big = markhor_theme::Metrics::default();
        big.font_size = 15.0;
        assert_eq!(spot_header_centre(&big), 34.0);
    }

    #[test]
    fn spotlight_row_geometry() {
        for &(pw, font) in &[(680, 11.0), (680, 13.0), (480, 15.0)] {
            let mut m = markhor_theme::Metrics::default();
            m.font_size = font;
            m.small_font_size = font - 2.0;
            let r = spot_row_layout(pw, &m);
            // Card is 6..pw-6; bubble inset equal both sides.
            assert!((r.bubble_x - 6.0 - ((pw as f64 - 6.0) - (r.bubble_x + r.bubble_w))).abs() < 0.01);
            // Icon inside bubble with padding, vertically centred
            // by construction in spot_draw ((row_h-icon)/2).
            assert!(r.icon_x - r.bubble_x >= 8.0);
            assert!((r.row_h as f64 - r.icon_size) / 2.0 >= 8.0);
            // Text column clear of the icon and >= 8 px from the
            // bubble's left edge (selection_padding_x token).
            assert!(r.text_x >= r.icon_x + r.icon_size + 8.0);
            assert!(r.text_x - r.bubble_x >= 8.0);
            assert!(r.bubble_x + r.bubble_w - (r.text_x + r.text_w) >= 8.0);
            // v0.0.215: balanced card padding — title offset
            // spacing_sm+2 (ink allowance), bottom line-box
            // pad exactly spacing_sm.
            let block_bottom = r.sub_y + r.sub_h;
            assert_eq!(r.title_y, 10);
            assert_eq!(r.row_h - block_bottom, 8);
            assert_eq!(r.sub_y - (r.title_y + r.title_h), SPOT_LINE_GAP);
        }
        // Panel height hugs the rows.
        let dm = markhor_theme::Metrics::default();
        assert_eq!((spot_row_h(&dm), spot_row_pitch(&dm), spot_first_row_y(&dm)), (53, 57, 66));
        assert_eq!(spot_panel_height(1, false, &dm), 66 + 53 + 12);
        assert_eq!(spot_panel_height(8, false, &dm), 66 + 7 * 57 + 53 + 12);
        // font17 (derived metrics): header +6, row from block.
        let mut m17 = markhor_theme::Metrics::default();
        m17.font_size = 17.0;
        markhor_theme::derive_text_roles(&mut m17, &[]);
        assert_eq!(spot_first_row_y(&m17), 72);
        assert_eq!(spot_row_h(&m17), 10 + 50 + 8);
        assert_eq!(spot_row_pitch(&m17), 72);
        assert_eq!(spot_panel_height(0, false, &m17), 82);
        assert_eq!(spot_panel_height(0, true, &m17), 136);
    }

    #[test]
    fn spot_scrollbar_geometry_and_drag_math() {
        // Default pw=680: 8 visible rows, track x=666
        // y=66 h=452 (pitch 57, row 53), page = 8 rows. 12
        // results -> max offset 4, thumb 452*8/12 = 301 px.
        assert!(spot_scrollbar(680, 8, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(spot_scrollbar(680, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = spot_scrollbar(680, 12, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (666, 66, 452));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (66, 301, 4, 8));
        // Thumb clear of the row bubble (ends pw-16=664)
        // and inside the card edge (pw-6=674).
        assert!(sb.track_x >= 664 && sb.track_x + 6 <= 674);
        // Grab at thumb centre (grab=150): no jump, half
        // travel (+76) lands at offset 2, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(216, 150, 66, 452, 301, 4), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(292, 150, 66, 452, 301, 4), 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(367, 150, 66, 452, 301, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 150, 66, 452, 301, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 150, 66, 452, 301, 4), 0);
        let end = spot_scrollbar(680, 12, 4, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 66 + 452);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(508, 66, 452, 2, 4, 8, false), 4);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(70, 66, 452, 4, 4, 8, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(292, 66, 452, 0, 4, 8, true), 2);
        // Selection follow: only moves when sel leaves the
        // viewport, clamped at both ends.
        assert_eq!(spot_follow(7, 0, 12), 0);
        assert_eq!(spot_follow(8, 0, 12), 1);
        assert_eq!(spot_follow(11, 1, 12), 4);
        assert_eq!(spot_follow(4, 4, 12), 4);
        assert_eq!(spot_follow(3, 4, 12), 3);
        assert_eq!(spot_follow(0, 4, 12), 0);
        assert_eq!(spot_follow(0, 0, 5), 0);
    }

    /// Owner defect T3: Markpad icon padded in its cell,
    /// label clear of the icon slot and the cell edges.
    #[test]
    fn editor_status_bound_geometry() {
        // Default spacing_sm=8: box is 218 wide from
        // x=24, ending at 242 — 8 before Cancel
        // (x=250) in the 470-wide dialog.
        assert_eq!(editor_status_max_w(8), 218.0);
        assert_eq!(24.0 + editor_status_max_w(8), 242.0);
        // Larger spacing shrinks the box; degenerate
        // spacing clamps at zero.
        assert_eq!(editor_status_max_w(16), 210.0);
        assert_eq!(editor_status_max_w(300), 0.0);
    }

    /// 2026-12-19 owner QEMU test. The grid must fit the
    /// screen it is on at every size he uses, clear of the
    /// search pill and the dot band, with pages only when
    /// the apps overflow.
    #[test]
    fn markpad_layout_fits_every_screen() {
        for &(sw, sh) in &[
            (800, 600), (1024, 600), (1024, 768), (1152, 648),
            (1280, 720), (1280, 800), (1366, 768), (1600, 900),
            (1920, 1080), (2560, 1440), (640, 480),
        ] {
            for count in [0usize, 1, 12, 32, 60, 200] {
                let l = lp_layout(sw, sh, 7, count);
                assert!(l.cols >= 1 && l.cols <= 7, "{}x{} cols {}", sw, sh, l.cols);
                assert!(l.gx >= 0 && l.gx + l.cols * l.cell_w <= sw,
                    "{}x{} grid {}..{} runs off the screen",
                    sw, sh, l.gx, l.gx + l.cols * l.cell_w);
                // Centred to within a pixel.
                assert!((l.gx - (sw - (l.gx + l.cols * l.cell_w))).abs() <= 1);
                assert!(l.gy >= LP_GRID_TOP, "{}x{} grid under the pill", sw, sh);
                assert!(l.gy + l.rows * LP_CELL_H <= sh - LP_GRID_BOTTOM + LP_CELL_H,
                    "{}x{} grid past the dot band", sw, sh);
                if sh >= 600 {
                    assert!(l.gy + l.rows * LP_CELL_H <= sh - 40,
                        "{}x{} cells cover the page dots", sw, sh);
                }
                assert!(l.cell_w >= LP_ICON + 16, "{}x{} cell {} too tight", sw, sh, l.cell_w);
                assert_eq!(l.per_page, (l.cols * l.rows) as usize);
                assert_eq!(l.pages, count.div_ceil(l.per_page));
                // Dots/paging only on overflow.
                assert_eq!(l.pages > 1, count > l.per_page);
            }
        }
        // The sizes in the report, spelled out.
        let l = lp_layout(1280, 720, 7, 60);
        assert_eq!((l.cols, l.rows, l.cell_w, l.per_page, l.pages), (7, 4, 146, 28, 3));
        let l = lp_layout(1024, 768, 7, 60);
        assert_eq!((l.cols, l.rows, l.per_page), (6, 4, 24));
        let l = lp_layout(1920, 1080, 7, 60);
        // §6.1 7x5 cap: 1080p is 5 rows now, not 7.
        assert_eq!((l.cols, l.rows, l.cell_w, l.per_page, l.pages), (7, 5, 192, 35, 2));
        // A small install is one page: no dots, no paging.
        assert_eq!(lp_layout(1280, 720, 7, 20).pages, 1);
        // The token is a ceiling, not a promise: a user who
        // asks for 10 columns on a 1024 screen gets what fits.
        assert!(lp_layout(1024, 768, 10, 60).cols < 10);
        assert_eq!(lp_layout(1920, 1080, 4, 60).cols, 4);
        // §6.1: 7x5 paged even on a tall screen.
        let tall = lp_layout(1920, 1440, 7, 100);
        assert_eq!((tall.cols, tall.rows, tall.per_page), (7, 5, 35));
    }

    #[test]
    fn launchpad_grid_padding() {
        assert!(LP_ICON < LP_ICON_SLOT);
        assert!((LP_CELL_W - LP_ICON) / 2 >= 24);
        assert!(LP_LABEL_GAP >= 8);
        assert!(LP_ICON_SLOT + LP_LABEL_GAP + 2 * 16 <= LP_CELL_H);
    }

    #[test]
    fn launchpad_folders_order_reorder() {
        let mk = |id: &str, name: &str, cats: &str| markhor_core::apps::AppEntry {
            id: id.into(), name: name.into(), comment: String::new(),
            exec: vec![id.into()], icon: id.into(), categories: cats.into(),
            terminal: false, try_exec: None, workdir: None,
            desktop_file: format!("/x/{}.desktop", id),
            startup_wm_class: None, mime_types: vec![], only_show_in: vec![], not_show_in: vec![], dbus_activatable: false,
        };
        let apps = vec![mk("a", "Alpha", "Utility;"), mk("b", "Beta", "Utility;"),
                        mk("c", "Gamma", "Game;"), mk("d", "Delta", "Game;")];
        // Default: alphabetical scan order, no folders.
        assert_eq!(lp_items(&apps, &[], &[]),
            vec![LpItem::App(0), LpItem::App(1), LpItem::App(2), LpItem::App(3)]);
        // Foldered apps leave the top grid; folder token places it.
        let folders = vec![LpFolder { name: "Utilities".into(), apps: vec!["a".into(), "b".into()] }];
        let items = lp_items(&apps, &["c".into(), "folder:Utilities".into()], &folders);
        assert_eq!(items, vec![LpItem::App(2), LpItem::Folder(0), LpItem::App(3)]);
        assert_eq!(lp_tokens(&items, &apps, &folders),
            vec!["c".to_string(), "folder:Utilities".to_string(), "d".to_string()]);
        // Vanished tokens drop, nothing hidden.
        assert_eq!(lp_items(&apps, &["gone".into(), "folder:Nope".into()], &[]).len(), 4);
        // Reorder clamps.
        let mut v = vec![LpItem::App(0), LpItem::App(1), LpItem::App(2)];
        lp_reorder(&mut v, 0, 99);
        assert_eq!(v, vec![LpItem::App(1), LpItem::App(2), LpItem::App(0)]);
        assert_eq!(lp_folder_name("Utility;", "Utility;"), "Utilities");
        assert_eq!(lp_folder_name("Utility;", "Game;"), "Folder");
        assert_eq!(lp_unique_name("Folder", &folders), "Folder");
        let f2 = vec![LpFolder { name: "Folder".into(), apps: vec![] }];
        assert_eq!(lp_unique_name("Folder", &f2), "Folder 2");
        // Preview only when it fits.
        assert_eq!(spot_preview_w(680, 1280, true), SPOT_PREVIEW_W);
        assert_eq!(spot_preview_w(680, 900, true), 0);
        assert_eq!(spot_preview_w(680, 1920, false), 0);
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(2048), "2.0 KB");
    }

    #[test]
    fn spot_width_fits_small_screen() {
        assert_eq!(super::spot_width(640, 1280), 640);
        assert_eq!(super::spot_width(1000, 800), 800);
        assert_eq!(super::spot_width(100, 800), 320);
        assert_eq!(super::spot_width(1000, 300), 320);
    }
}
