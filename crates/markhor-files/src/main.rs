// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-files — Minder-style file manager. Places sidebar (with a
//! draggable, persisted divider), clickable breadcrumbs, icon,
//! column and gallery views, persisted favourites and tags, real
//! image thumbnails (PNG/JPEG/WebP/GIF/BMP, contain-fit), double-click to open (images and PDFs in
//! markhor-preview, everything else through xdg-open), and a working
//! Trash: move-to-trash writes proper .trashinfo files, the Trash
//! view restores items to their original path or empties.
//!
//! Folder tabs: a tab bar under the toolbar (Cmd/Ctrl+T new,
//! Cmd/Ctrl+W close, Ctrl+Tab cycle, middle-click closes);
//! each tab keeps its folder, view, sort, search, selection,
//! scroll and back/forward history, and the open set persists
//! in files-ui.toml (tabs/tab_* arrays + active_tab).
//!
//! State lines on stdout (FILES_READY / FILES_NAV / FILES_TRASHED /
//! FILES_RESTORED) are the proof surface used by scripts/phase3-proof.sh.
//!
//! Cross-window drag-and-drop is real XDND v5 (v0.0.21, protocol
//! helpers in markhor-appkit::xdnd): this window is a drop target
//! (XdndAware, text/uri-list + x-special/gnome-copied-files) and
//! a drag source (pointer+keyboard grab, override-redirect ghost
//! window, XdndSelection ownership). Cross-window default is
//! COPY; Ctrl/Super (Cmd) held proposes MOVE, Alt proposes copy
//! explicitly. Intra-window drag keeps its old semantics (move,
//! Alt = copy). The desktop background is a drop target too
//! (v0.0.32: markhor-wm advertises XdndAware on the root window;
//! a plain drag onto it proposes MOVE into ~/Desktop and
//! Alt copies, Minder same-volume semantics).
//!
//! Smart folders (v0.0.26): saved searches (name, query, scope
//! folder or Everywhere, optional tag) persisted in
//! files-smart-folders.toml, listed in a sidebar section and
//! opened live through the same recursive-search machinery.
//! A tab can point at a smart folder (tab title = its name;
//! the reference persists in files-ui.toml and is dropped
//! gracefully if the definition is gone at launch). Tabs that
//! no longer fit at a readable minimum width overflow behind
//! a \u{00bb} menu, and intra-window drags can drop onto a tab
//! pill (move, Alt = copy; Trash tab trashes, smart-folder
//! tab refuses).

use std::path::{Path, PathBuf};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use markhor_appkit::xdnd::{self, Action as XAction};
use markhor_theme::{LiveTheme, Rgba};

type Conn = markhor_x11::Conn;

const TRASH_PLACE: &str = "Trash";

/// v0.0.97 Quick Peek text preview scroll. Audit: the
/// preview painted printable.lines().take(28) with each
/// line cut at 96 chars, read only the first 16 KiB of a
/// text file (PDF: first 2 pages), and re-read the file
/// on every draw — everything past the fold was
/// unreachable, and a wheel over the card scrolled the
/// grid behind it. Now the whole preview text is loaded
/// once (cached per path+mtime+size; a 4 MiB safety cap
/// appends an honest truncation line), long lines wrap
/// to the card width instead of being cut, and the
/// wrapped lines scroll in line units in the same
/// viewport: thumb painted per scrollbar_visibility in
/// the card gutter, shared appkit scrollbar math, one
/// ql_scrollbar geometry helper for paint + hit-test,
/// press-on-thumb drag (grab offset preserved, no
/// jump), track click pages/jumps per scrollbar_click
/// checked before the close hit, wheel over the preview
/// body scrolls the preview only, PageUp/PageDown/
/// Home/End scroll too (arrows keep browsing), clamped
/// at both ends. Layout is identical when the text fits
/// (no thumb).
const QL_LINE_H: i32 = 17;
const QL_TEXT_CAP: usize = 4 * 1024 * 1024;

/// v0.0.100 Get Info Open With chooser scroll. Audit:
/// the chooser filled from the mime handlers, topped
/// up from all installed apps, then truncate(4) — a
/// 5th handler for a kind could never be chosen as
/// its default, and no other installed app past the
/// fourth row was reachable either. Now every handler
/// (in sorted order) followed by every other
/// installed app (deduped by desktop id) is listed
/// in the same 4-row viewport, scrolling in row
/// units: thumb painted per scrollbar_visibility in
/// the window gutter right of the rows, shared
/// appkit scrollbar math, one geometry helper for
/// paint + hit-test, press-on-thumb drag (grab offset
/// preserved), track click pages/jumps per
/// scrollbar_click checked before the row hits,
/// wheel over the list scrolls the list only,
/// clamped at both ends. Layout is identical when
/// four or fewer apps exist (no thumb).
const INFO_OW_VISIBLE: i32 = 4;
fn info_ow_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height.min(30) }

fn info_ow_max(total: usize) -> i32 {
    (total as i32 - INFO_OW_VISIBLE).max(0)
}

struct InfoOwScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn info_ow_scrollbar(list_y: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<InfoOwScrollbar> {
    let max_off = info_ow_max(total);
    if max_off <= 0 {
        return None;
    }
    // Rows are x=120 w=300 (end 420) in the 440-wide
    // info window; the thumb is 6 px in the gutter.
    let track_h = INFO_OW_VISIBLE * info_ow_pitch(m) - 4;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, track_h, INFO_OW_VISIBLE, max_off, off.clamp(0, max_off));
    Some(InfoOwScrollbar {
        track_x: 426, track_y: list_y, track_h, thumb_y, thumb_h,
        max_off, page: INFO_OW_VISIBLE,
    })
}

/// v0.0.102 Get Info (multi) Selected list scroll.
/// Audit: draw_info_multi painted the first 6 names
/// plus "and N more", so names past the 6th were
/// unreachable in that window (Copy Paths still copied
/// every path). Now every selected name is listed in
/// the same 6-row viewport, scrolling in row units
/// exactly like the v0.0.100 Open With chooser: thumb
/// painted per scrollbar_visibility in the window
/// gutter right of the rows, shared appkit scrollbar
/// math, one geometry helper for paint + hit-test,
/// press-on-thumb drag (grab offset preserved), track
/// click pages/jumps per scrollbar_click checked
/// before the button hits, wheel over the list
/// scrolls the list only, clamped at both ends, each
/// Get Info (multi) starts at the top. Layout is
/// identical when six or fewer items are selected
/// (no thumb, Copy Paths keeps its place).
const INFO_SEL_VISIBLE: i32 = 6;
fn info_sel_pitch(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }

fn info_sel_max(total: usize) -> i32 {
    (total as i32 - INFO_SEL_VISIBLE).max(0)
}

struct InfoSelScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn info_sel_scrollbar(list_y: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<InfoSelScrollbar> {
    let max_off = info_sel_max(total);
    if max_off <= 0 {
        return None;
    }
    // Rows are x=128 w=292 (end 420) in the 440-wide
    // info window; the thumb is 6 px in the gutter,
    // same track x as the Open With chooser.
    let track_h = INFO_SEL_VISIBLE * info_sel_pitch(m) - 4;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, track_h, INFO_SEL_VISIBLE, max_off, off.clamp(0, max_off));
    Some(InfoSelScrollbar {
        track_x: 426, track_y: list_y, track_h, thumb_y, thumb_h,
        max_off, page: INFO_SEL_VISIBLE,
    })
}


/// v0.0.167 Files sidebar scroll. Audit: paint_sidebar
/// truncated Pinned / Smart Folders / removable mounts
/// at y > h-150 and Tags at y > h-40 while still
/// painting the Locations/Tags headers, so at client
/// h~572 about five pinned favourites exhausted the
/// sidebar: Smart Folders and Tags got zero rows, and
/// tag filtering (sidebar-only) was unreachable. A
/// wheel over the sidebar scrolled the main grid.
/// Now the Favourites section stays fixed and Pinned
/// -> Smart Folders -> Locations -> Tags scroll in px,
/// clipped to the viewport below it (the v0.0.166
/// Reminders sidebar_geom pattern): shared appkit
/// scrollbar math, gutter thumb per
/// scrollbar_visibility, thumb drag (grab offset
/// preserved), track click per scrollbar_click, wheel
/// over the sidebar scrolls the sidebar only,
/// PageUp/PageDown scroll it too (Up/Down/Home/End
/// keep their Minder grid-selection meaning),
/// pinning a favourite reveals its row, hits register
/// only the visible part of a row, clamped at both
/// ends, the retained-scene fingerprint carries the
/// offset + bar visibility. Default geometry is
/// unchanged when the content fits (no thumb).
/// Row pitch is the list_row_height token plus the
/// spacing_xs gap (30+4 at defaults, the old pitch);
/// tag pitch is the sidebar_row_height token (32).
fn sidebar_pitch(m: &markhor_theme::Metrics) -> i32 {
    m.list_row_height + m.spacing_xs.max(0)
}
fn sidebar_tag_pitch(m: &markhor_theme::Metrics) -> i32 {
    m.sidebar_row_height
}

/// Batch C file-row geometry — ONE definition for list,
/// column and legacy list painting, from the theme's
/// file_list_* family + spacing scale: 40 px pitch, 36 px
/// selection bubble (pitch - spacing_xs), 30 px icon
/// centred in the bubble at spacing_sm inset, name at
/// icon + spacing_sm in 13 px text. (Was: 34 pitch, 30
/// bubble, 22 icon, 11 text — icons starved beside text.)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct FileRowGeom {
    pitch: i32,
    bubble_h: i32,
    icon: i32,
    icon_dx: i32,
    icon_dy: i32,
    text_dx: i32,
}

fn file_row_geom(m: &markhor_theme::Metrics) -> FileRowGeom {
    let pitch = m.file_list_row_height.max(1);
    let bubble_h = (pitch - m.spacing_xs.max(0)).max(1);
    let icon = m.file_list_icon_size.clamp(1, bubble_h);
    let icon_dx = m.spacing_sm.max(0);
    FileRowGeom {
        pitch,
        bubble_h,
        icon,
        icon_dx,
        icon_dy: (bubble_h - icon) / 2,
        text_dx: icon_dx + icon + m.spacing_sm.max(0),
    }
}

/// Grid cell for a user icon size: spacing_lg of air each
/// side of the icon horizontally; spacing_md above it,
/// spacing_sm to the label, two label lines below. The
/// icon itself draws at the FULL chosen size (the old
/// 0.82 optical shrink made a "64 px" slider paint 52 px).
fn grid_cell(icon_size: i32, m: &markhor_theme::Metrics) -> (i32, i32) {
    grid_cell_script(icon_size, m, false)
}

/// R29: Nastaleeq two-line labels measure 82px at 12pt
/// (6.9x size) vs 46px Latin; the Latin 3.1x cell clipped
/// the entire second Urdu line. Folders containing
/// Arabic-script names reserve the real height; Latin
/// folders are unchanged.
fn grid_cell_script(icon_size: i32, m: &markhor_theme::Metrics, arabic: bool) -> (i32, i32) {
    let icon = icon_size.clamp(32, 96);
    // Two wrapped label lines + descender room, and room
    // for a 2-line wrapped rename field inside the cell
    // (3.1x clipped label line 2 and left the rename field
    // a single visible line).
    let label_h = (m.file_grid_label_size * if arabic { 7.0 } else { 4.0 }).ceil() as i32;
    // Cell width grows with the label size too (round-6
    // font_size 20: "Documents"/"Downloads"/"Pictures"
    // ellipsised to "Doc..."/"Dow..."/"Pictu..." in the
    // icon-derived 108px cell). Default unchanged.
    let label_grow = ((m.file_grid_label_size - 12.0).max(0.0) * 7.0) as i32;
    (
        icon + 2 * m.spacing_lg.max(0) + m.spacing_md.max(0) + label_grow,
        m.spacing_md.max(0) + icon + m.spacing_sm.max(0) + label_h,
    )
}

/// Contain-fit `iw`x`ih` into a `box_px` square: uniform
/// scale (aspect preserved, never stretched), never
/// upscaled past 1:1 so thumbnails stay crisp. Returns
/// (drawn_w, drawn_h, scale).
fn contain_size(iw: f64, ih: f64, box_px: f64) -> (f64, f64, f64) {
    contain_size_rect(iw, ih, box_px, box_px)
}

/// Rectangular contain-fit, same rules (uniform scale,
/// never past 1:1 — a small image stays its real size
/// instead of blurring up to fill the card).
fn contain_size_rect(iw: f64, ih: f64, bw: f64, bh: f64) -> (f64, f64, f64) {
    if iw <= 0.0 || ih <= 0.0 || bw <= 0.0 || bh <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let scale = (bw / iw).min(bh / ih).min(1.0);
    (iw * scale, ih * scale, scale)
}

/// Paint a thumbnail contain-fitted and centred in a
/// rectangle, best-quality filter.
fn draw_thumbnail_rect(ctx: &cairo::Context, img: &cairo::ImageSurface, x: f64, y: f64, bw: f64, bh: f64) {
    let (dw, dh, scale) = contain_size_rect(img.width() as f64, img.height() as f64, bw, bh);
    if scale <= 0.0 {
        return;
    }
    ctx.save().unwrap();
    ctx.translate(x + (bw - dw) / 2.0, y + (bh - dh) / 2.0);
    ctx.scale(scale, scale);
    let _ = ctx.set_source_surface(img, 0.0, 0.0);
    ctx.source().set_filter(cairo::Filter::Best);
    let _ = ctx.paint();
    ctx.restore().unwrap();
}

/// Paint a thumbnail contain-fitted and centred in the
/// box at (x, y, box_px, box_px), best-quality filter.
fn draw_thumbnail_contain(ctx: &cairo::Context, img: &cairo::ImageSurface, x: f64, y: f64, box_px: f64) {
    let (dw, dh, scale) = contain_size(img.width() as f64, img.height() as f64, box_px);
    if scale <= 0.0 {
        return;
    }
    ctx.save().unwrap();
    ctx.translate(x + (box_px - dw) / 2.0, y + (box_px - dh) / 2.0);
    ctx.scale(scale, scale);
    let _ = ctx.set_source_surface(img, 0.0, 0.0);
    ctx.source().set_filter(cairo::Filter::Best);
    let _ = ctx.paint();
    ctx.restore().unwrap();
}

/// Slot for a file-type (portrait page) icon inside the
/// square entry box: 90% size, centred horizontally,
/// bottom-aligned so its baseline matches folders.
/// Pure: (dx, dy, size), uniform — contain, never stretch.
fn file_icon_slot(box_px: f64) -> (f64, f64, f64) {
    let size = (box_px * 0.90).max(1.0);
    ((box_px - size) / 2.0, box_px - size, size)
}

/// Image extensions that get real thumbnails (decoded by
/// the shared loader: PNG/JPEG/WebP in-process, the rest
/// via its ImageMagick fallback — a missing decoder yields
/// the type icon, never a broken tile).
fn is_thumbnail_image(path: &Path) -> bool {
    path.extension()
        .map(|e| {
            matches!(
                e.to_string_lossy().to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"
            )
        })
        .unwrap_or(false)
}
/// Lead-in above each scrollable section header (the
/// painted 6 px before Pinned/Smart/Locations/Tags).
const SIDEBAR_SECTION_LEAD: i32 = 6;

#[derive(Clone, Copy)]
struct SidebarGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
}

/// Scrollable-section row counts (pinned favourites,
/// smart folders, removable mounts, tags). Smart
/// Folders always paints at least its empty row and
/// Locations always paints Trash, so those sections
/// count max(1, smart) / 1 + removable rows.
#[derive(Clone, Copy)]
struct SidebarCounts {
    places: usize,
    pinned: usize,
    smart: usize,
    removable: usize,
    tags: usize,
}

fn sidebar_geom(
    sw: i32,
    h: i32,
    counts: SidebarCounts,
    off: i32,
    m: &markhor_theme::Metrics,
) -> SidebarGeom {
    // Fixed Favourites: header at spacing_md, section
    // gap, then the place rows (236 at defaults).
    let top = m.spacing_md + m.section_gap
        + counts.places as i32 * sidebar_pitch(m);
    let view_h = (h - top - m.spacing_sm.max(0)).max(0);
    let header = SIDEBAR_SECTION_LEAD + m.section_gap;
    let content_h = if counts.pinned > 0 {
        header + counts.pinned as i32 * sidebar_pitch(m)
    } else {
        0
    } + header + counts.smart.max(1) as i32 * sidebar_pitch(m)
        + header + (1 + counts.removable) as i32 * sidebar_pitch(m)
        + header + counts.tags as i32 * sidebar_tag_pitch(m);
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (top, 0)
    };
    SidebarGeom {
        top,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's
        // right edge, like the other gutter thumbs;
        // the divider grab strip right of it keeps
        // working (sidebar_scrollbar_press).
        track_x: sw - 10,
        track_y: top,
        track_h: view_h,
        thumb_y,
        thumb_h,
        page: view_h,
    }
}

/// Offset that reveals pinned row `idx` (pinning a
/// favourite can append it past the fold): scrolls
/// the minimum amount, clamped.
fn sidebar_reveal_pinned(
    idx: usize,
    counts: SidebarCounts,
    h: i32,
    off: i32,
    m: &markhor_theme::Metrics,
) -> i32 {
    let g = sidebar_geom(0, h, counts, off, m);
    let row_top = SIDEBAR_SECTION_LEAD + m.section_gap
        + idx as i32 * sidebar_pitch(m);
    let row_bottom = row_top + m.list_row_height;
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

/// v0.0.110/v0.0.111/v0.0.112 Get Info line bound.
/// Audit: draw_info_multi painted its "size \u{00b7} kinds"
/// line unbounded via draw_text at x=100 in the
/// 440-wide window (v0.0.110), and draw_info painted
/// its single-item kind line unbounded at x=84
/// (v0.0.111), so a selection spanning many kinds,
/// or one long mime kind (e.g. an ODF presentation,
/// "vnd.oasis.opendocument.presentation
/// (application/vnd.oasis.opendocument.presentation)"),
/// ran past the window edge (the titles above and
/// the Kind rows below were already boxed). Now both
/// lines ellipsise into the width left after the
/// spacing_lg right margin, so neither crosses the
/// window edge at any length, and a short line
/// paints exactly as before. v0.0.112: the same
/// helper bounds the Open With app-name rows, with
/// the row's right edge (420) as `iw`, so a long
/// .desktop Name ellipsises inside its 300-wide row
/// (x=136, spacing_lg margin, max_w=268) instead of
/// running past the row and window edge unbounded
/// via draw_text_vcenter.
fn info_header_max_w(iw: i32, x: f64, margin: i32) -> f64 {
    (iw as f64 - x - margin as f64).max(0.0)
}

/// v0.0.149 Files text bounds. Audit: 40 unbounded
/// draw_text / draw_text_vcenter sites remained in
/// markhor-files. The visible defects: sidebar places /
/// Trash / tags painted past a narrow (140 px token
/// minimum) sidebar at font_size 17; list Size /
/// Kind / Date values and the Date Modified header
/// ran into the next column or past the right edge
/// in a narrow window (a long extension, the date
/// column starting only 50 px from the edge at
/// 640 wide); a long final breadcrumb ran under the
/// view switcher; search / rename / prompt text ran
/// past its field (caret included); the status line
/// was left whole when its ellipsising space fell
/// to 40 px or less; Get Info keys, dialog titles /
/// hints / field labels, the progress line and
/// Quick Peek lines painted unbounded in their
/// cards. Now every one ellipsises into a derived
/// bound (this geometry for the sidebar and list
/// columns, info_header_max_w-style right edges
/// elsewhere) and field carets clamp inside their
/// field. Canonical labels fit whole at the default
/// sidebar/window and at font_size 17; only a
/// degenerate narrow sidebar/window caps them.
/// Default geometry unchanged. No new tokens.
struct FilesText {
    sidebar_section_max_w: f64,
    sidebar_row_max_w: f64,
    size_max_w: f64,
    kind_max_w: f64,
    date_max_w: f64,
    content_max_w: f64,
}

fn list_name_w(content_w: i32, date_w: i32) -> i32 {
    // Reserve the Size/Kind columns (208) plus the
    // measured date value and a gap, never less
    // than the old 372 reserve: at font_size 17
    // the date value (171) outgrew the old 164 box,
    // so the Name column gives up the difference
    // instead of the date truncating.
    (content_w - 372.max(208 + date_w.max(0) + 8)).max(160)
}

fn files_text_geometry(
    w: i32, sw: i32, spacing_lg: i32, spacing_sm: i32,
    date_w: i32,
) -> FilesText {
    let gx0 = sw + spacing_lg;
    let content_w = w - gx0 - 16;
    let name_w = list_name_w(content_w, date_w);
    // List columns start at name_w+8 / +108 / +208
    // from gx0: Size and Kind box before the next
    // column less the spacing_sm gap, Date before
    // the 16 px right margin.
    FilesText {
        // Section labels start at 16 and box inside
        // the sidebar clear of the Smart Folders +
        // glyph ink (centred in its box at sw-34):
        // "Smart Folders" measures 137 at
        // font_size 17, so the box is sw-48=142 at
        // the default sidebar.
        sidebar_section_max_w: (sw - 48).max(0) as f64,
        // Place/Trash/tag labels start at 48 (16 inset +
        // 24 sidebar icon + spacing_sm) and box inside
        // the selection bubble (ends sw-8) less inset.
        sidebar_row_max_w: (sw - 48 - 12).max(0) as f64,
        size_max_w: (100 - spacing_sm.max(0)).max(0) as f64,
        kind_max_w: (100 - spacing_sm.max(0)).max(0) as f64,
        date_max_w:
            (w - 16 - (gx0 + name_w + 208)).max(0) as f64,
        content_max_w: content_w.max(0) as f64,
    }
}

/// v0.0.149 toolbar buttons sized to labels.
/// Measured (font_size 17, caption 15): Columns 86
/// and Gallery in 80 px view buttons, Move to
/// Trash 131 in 110, This Folder 101 in the 92
/// chip — all truncated. Now each button is the
/// larger of its old width and its widest
/// canonical label plus row_padding_x insets, the
/// view switcher grows leftwards (breadcrumbs box
/// before it), row-2 buttons shift right in
/// sequence, and the search field shrinks (chip
/// omitted only if it cannot fit beside a usable
/// field) instead of any label truncating.
/// Default geometry unchanged.
struct ToolbarText {
    view_ws: [i32; 4],
    view_x0: i32,
    crumb_avail_w: i32,
    new_folder_w: i32,
    favourite_w: i32,
    tag_w: i32,
    move_w: i32,
    row2_end: i32,
    chip_w: i32,
    search_w: i32,
    chip_shown: bool,
}

#[allow(clippy::too_many_arguments)]
fn toolbar_text_geometry(
    w: i32, tx: i32, view_label_ws: [i32; 4],
    new_folder_label_w: i32, favourite_label_w: i32,
    tag_label_w: i32, move_label_w: i32,
    chip_label_w: i32, has_selection: bool,
    m: &markhor_theme::Metrics,
) -> ToolbarText {
    let inset = m.row_padding_x;
    // v0.0.222: the documented toolbar_padding /
    // toolbar_gap tokens drive this toolbar (they
    // were consumed nowhere); defaults 16/12 match
    // the spacing_lg/spacing_md geometry painted
    // before, so defaults are exact. Hand-edited
    // negatives clamp to 0.
    let gap = m.toolbar_gap.max(0);
    let pad = m.toolbar_padding.max(0);
    let sized = |old: i32, label_w: i32| {
        old.max(label_w.max(0) + 2 * inset.max(0))
    };
    let natural_view = view_label_ws.map(|lw| sized(80, lw));
    let natural_row2 = [
        sized(104, new_folder_label_w),
        sized(104, favourite_label_w),
        sized(128, tag_label_w),
        sized(110, move_label_w),
    ];
    let chip_w = sized(92, chip_label_w);
    // v0.0.203 bounded toolbar: at narrow 480 the
    // right-aligned view switcher painted under the
    // sidebar (view_x0=108) and over back/forward/
    // breadcrumb (crumb width 0), row-2 Add Tag ran
    // 86 px past the edge and Move to Trash was not
    // painted at all. Reserve back/forward plus the
    // files_toolbar_crumb_min_width breadcrumb; the
    // view buttons shrink proportionally into the
    // remaining row-1 width, and row 2 shrinks into
    // w-tx-toolbar_padding so every action paints with a
    // hit. Exact wherever the natural row fits
    // (980: view_x0 608 default / 571 large).
    let crumb_x = tx + 76;
    // R169: crumb reserve grows with text size — at
    // font 20 the fixed 64px reserve ellipsised even
    // "Home" while view buttons kept full width.
    let crumb_min = m.files_toolbar_crumb_min_width.max(0)
        + ((m.font_size - 11.0).max(0.0) * 6.0) as i32;
    let min_view_x0 = crumb_x + crumb_min
        + m.spacing_sm.max(0);
    let view_total: i32 =
        natural_view.iter().sum::<i32>() + 3 * gap;
    let natural_x0 = w - pad - view_total;
    let (view_ws, view_x0) = if natural_x0 >= min_view_x0 {
        (natural_view, natural_x0)
    } else {
        let avail = (w - pad - min_view_x0).max(0);
        let bounded = markhor_appkit::bounded_button_row_gap(
            &natural_view, avail, gap, m);
        let total: i32 = bounded.iter().sum::<i32>() + 3 * gap;
        let mut ws = [0; 4];
        ws.copy_from_slice(&bounded);
        (ws, w - pad - total)
    };
    // Audit S13-014: the scope chip only appeared >=1024 and
    // the field vanished <900 (invisible Ctrl+F filtering).
    // From 820 px the chip + field are reserved FIRST and the
    // action buttons bound into what is left; below that the
    // painter shows a full-row search overlay while searching.
    let search_reserve = if w >= 820 {
        chip_w + gap + if w >= 1024 { 190 } else { 132 } + gap
    } else { 0 };
    let row2_avail = (w - tx - pad - search_reserve).max(0);
    let row2: Vec<i32> = if has_selection {
        markhor_appkit::bounded_button_row_gap(
            &natural_row2, row2_avail, gap, m)
    } else {
        markhor_appkit::bounded_button_row_gap(
            &natural_row2[..1], row2_avail, gap, m)
    };
    let (new_folder_w, favourite_w, tag_w, move_w) =
        if has_selection {
            (row2[0], row2[1], row2[2], row2[3])
        } else {
            (row2[0], natural_row2[1], natural_row2[2],
             natural_row2[3])
        };
    let buttons_end = if has_selection {
        tx + new_folder_w + gap + favourite_w + gap
            + tag_w + gap + move_w
    } else {
        tx + new_folder_w
    };
    let (search_w, chip_shown) = if w >= 820 {
        (if w >= 1024 { 190 } else { 132 }, true)
    } else { (0, false) };
    ToolbarText {
        view_ws,
        view_x0,
        crumb_avail_w:
            (view_x0 - m.spacing_sm.max(0) - crumb_x).max(0),
        new_folder_w,
        favourite_w,
        tag_w,
        move_w,
        row2_end: buttons_end,
        chip_w,
        search_w,
        chip_shown,
    }
}

/// v0.0.149 dialog sizing: the smart-folder hint
/// measures 481 at font_size 17 in the 384 box of
/// the fixed 440 dialog, and "Connect" outgrows
/// its 84 button. The dialog widens to its hint
/// (capped inside the window) and Cancel/confirm
/// size to their labels plus insets, right-aligned
/// with the old 28 margin and 12 gap.
fn dialog_width(w: i32, hint_w: i32) -> i32 {
    440.max(hint_w.max(0) + 56).min((w - 32).max(320))
}

fn dialog_buttons(
    bw: i32, inset: i32, cancel_label_w: i32,
    confirm_label_w: i32,
) -> (i32, i32, i32, i32) {
    let confirm_w = 84.max(confirm_label_w.max(0) + 2 * inset.max(0));
    let cancel_w = 96.max(cancel_label_w.max(0) + 2 * inset.max(0));
    let confirm_x = bw - 28 - confirm_w;
    (confirm_x - 12 - cancel_w, cancel_w, confirm_x, confirm_w)
}

/// v0.0.149 Get Info key column: "Permissions"
/// measures 135 at font_size 17, running under
/// the value column at 128. The value column
/// shifts right of the widest key instead of the
/// key truncating; 128 unchanged at default.
fn info_value_x(key_w: i32, label_gap: i32) -> i32 {
    // v0.0.227: gap is label_control_gap (12), the
    // same label->value family as Settings rows
    // (was spacing_sm 8; the 128 floor keeps the
    // default column exact, wide keys shift +4).
    128.max(20 + key_w.max(0) + label_gap.max(0))
}

fn ql_card(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (bw, bh) = ((w - 160).min(760), (h - 140).min(560));
    ((w - bw) / 2, (h - bh) / 2, bw, bh)
}

fn ql_visible_lines(h: i32) -> i32 {
    let (_, _, _, bh) = ql_card(0, h);
    ((bh - 110) / QL_LINE_H).max(1)
}

fn ql_max_off(h: i32, total: usize) -> i32 {
    (total as i32 - ql_visible_lines(h)).max(0)
}

struct QlScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn ql_scrollbar(w: i32, h: i32, total: usize, off: i32) -> Option<QlScrollbar> {
    let visible = ql_visible_lines(h);
    let max_off = ql_max_off(h, total);
    if max_off <= 0 {
        return None;
    }
    let (bx, by, bw, _bh) = ql_card(w, h);
    let track_y = by + 56;
    let track_h = visible * QL_LINE_H;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the card gutter right of
    // the text (text ends 16 px before the card edge).
    Some(QlScrollbar {
        track_x: bx + bw - 14, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// Wrap preview lines to `max_w` under `measure`: a line
/// that fits is kept verbatim (PDF -layout spacing
/// survives); a longer line breaks at the last space
/// that fits, or hard-breaks mid-word when no space
/// fits, so no character is ever dropped. Pure.
fn ql_wrap_lines(raw: &[String], max_w: f64, measure: &dyn Fn(&str) -> f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in raw {
        if measure(line) <= max_w {
            out.push(line.clone());
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut start = 0usize;
        while start < chars.len() {
            // Longest prefix from `start` that fits (at
            // least one char, so a narrow card still
            // makes progress).
            let mut lo = start + 1;
            let mut hi = chars.len();
            while lo < hi {
                let mid = (lo + hi + 1) / 2;
                let seg: String = chars[start..mid].iter().collect();
                if measure(&seg) <= max_w {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            if lo >= chars.len() {
                out.push(chars[start..].iter().collect());
                break;
            }
            // Prefer breaking at the last space inside the
            // fitting prefix (the space itself is dropped).
            match (start..lo).rev().find(|&i| chars[i] == ' ' && i > start) {
                Some(sp) => {
                    out.push(chars[start..sp].iter().collect());
                    start = sp + 1;
                }
                None => {
                    out.push(chars[start..lo].iter().collect());
                    start = lo;
                }
            }
        }
    }
    out
}


/// Audit 2026-12-20 D: a rename must never replace another
/// item. `fs::rename` on Unix silently unlinks an existing
/// destination, so existence (including a dangling symlink,
/// hence symlink_metadata) is checked here and every invalid
/// name gets a user-visible reason instead of silence.
fn rename_target(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let name = new_name.trim();
    if name.is_empty() { return Err("Name cannot be empty".into()); }
    if name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(format!("“{}” is not a valid file name", name));
    }
    let target = path.parent().map(|d| d.join(name))
        .ok_or_else(|| "This item cannot be renamed".to_string())?;
    if target != path && std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!("“{}” already exists — rename cancelled, nothing was replaced", name));
    }
    Ok(target)
}

/// Binary sniff for Quick Peek / content search: a NUL in the
/// first chunk, or a high share of control bytes, means the
/// bytes are not text worth painting as glyphs.
fn looks_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.is_empty() { return false; }
    if sample.contains(&0) { return true; }
    let ctrl = sample.iter().filter(|b| **b < 0x09 || (0x0e..0x20).contains(*b)).count();
    ctrl * 10 > sample.len()
}

/// Column view folders: every ancestor folder ITSELF (the old
/// code pushed each ancestor's parent, so the immediate parent
/// column was missing), each selecting the next folder down,
/// then the current folder selecting the current entry.
fn column_dirs(dir: &Path, selected: Option<PathBuf>) -> Vec<(PathBuf, Option<PathBuf>, bool)> {
    let mut cumulative: Vec<PathBuf> = Vec::new();
    let mut current = PathBuf::new();
    for c in dir.components() { current.push(c.as_os_str()); cumulative.push(current.clone()); }
    if cumulative.is_empty() { cumulative.push(dir.to_path_buf()); }
    let n = cumulative.len();
    cumulative.iter().enumerate().map(|(i, d)| {
        if i + 1 < n { (d.clone(), Some(cumulative[i + 1].clone()), false) }
        else { (d.clone(), selected.clone(), true) }
    }).collect()
}

/// Human kind for Get Info (was the raw mime subtype: "plain").
fn friendly_kind(mime: &str) -> String {
    let known = match mime {
        "text/plain" => "Plain text", "text/markdown" => "Markdown",
        "text/html" => "Web page", "application/pdf" => "PDF document",
        "image/png" => "PNG image", "image/jpeg" => "JPEG image",
        "image/gif" => "GIF image", "image/svg+xml" => "SVG image",
        "audio/mpeg" => "MP3 audio", "video/mp4" => "MP4 video",
        "application/zip" => "ZIP archive",
        "application/octet-stream" => "File",
        "inode/directory" => "Folder",
        _ => "",
    };
    if !known.is_empty() { return format!("{} ({})", known, mime); }
    let sub = mime.rsplit('/').next().unwrap_or(mime)
        .trim_start_matches("x-").replace(['-', '_', '+'], " ");
    let mut c = sub.chars();
    let title = match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => "File".into() };
    format!("{} ({})", title, mime)
}

/// Get Info height that fits the screen with the panel, title
/// bar and Dock (fixed 620 ran off a 720p screen: Close and
/// Open With were unreachable). Content is laid out to fit the
/// compact height; taller screens just get breathing room.
fn info_height(screen_h: i32) -> i32 { (screen_h - 200).clamp(500, 620) }

/// Sidebar minimum that keeps "Documents"/"Smart Folders"
/// whole at large text (190 px truncated them at font 20).
fn min_sidebar_w(font_size: f64, floor: i32) -> i32 {
    floor.max(190 + ((font_size - 11.0).max(0.0) * 8.0).round() as i32)
}

/// Char count of the rename stem: everything before the
/// final extension dot (Finder pre-selects the stem).
/// Dotfiles and extensionless names select whole; a
/// compound archive keeps ".tar" in the stem selection
/// boundary at the LAST dot, matching Finder. Pure.
fn rename_stem_chars(name: &str) -> usize {
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].chars().count(),
        _ => name.chars().count(),
    }
}

/// Horizontal scroll for the rename field: 0 while the
/// text fits; otherwise just enough to keep the caret
/// inside the field (never ellipsise). Pure.
fn rename_field_scroll(text_w: f64, cursor_w: f64, avail: f64) -> f64 {
    if text_w <= avail || avail <= 0.0 {
        return 0.0;
    }
    (cursor_w - avail + 8.0).clamp(0.0, text_w - avail)
}

/// Greedy char wrap for the grid rename field: char ranges
/// per line, each measured <= avail (a single char wider
/// than avail still gets its own line). No ellipsis, ever:
/// every char of the name is in exactly one line. Pure
/// given the measure closure.
fn rename_wrap_lines(text: &str, avail: f64, measure: &dyn Fn(&str) -> f64) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![(0, 0)];
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let seg: String = chars[start..=i].iter().collect();
        if i > start && measure(&seg) > avail {
            lines.push((start, i));
            start = i;
        } else {
            i += 1;
        }
    }
    lines.push((start, chars.len()));
    lines
}

/// Move a pinned favourite one step; order is the Vec order,
/// persisted as-is (was a HashSet re-sorted on every paint).
fn move_favourite(favs: &mut Vec<PathBuf>, path: &Path, delta: i32) -> bool {
    let Some(i) = favs.iter().position(|p| p == path) else { return false };
    let j = i as i32 + delta;
    if j < 0 || j as usize >= favs.len() { return false; }
    favs.swap(i, j as usize); true
}

/// Rubber-band rect (normalised) and hit intersection.
fn lasso_rect(a: (i32, i32), b: (i32, i32)) -> (i32, i32, i32, i32) {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}
fn rects_intersect(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Content search supplement: text files under `base` whose
/// contents contain the query (case-insensitive). Bounded —
/// depth, file size, scanned count and result limit — so a
/// keystroke in a big tree cannot hang the window; binary
/// files and (unless shown) dotfiles are skipped.
fn content_matches(base: &Path, query: &str, limit: usize, show_hidden: bool) -> Vec<PathBuf> {
    let q = query.to_lowercase();
    if q.chars().count() < 2 { return Vec::new(); }
    let mut out = Vec::new();
    let mut stack = vec![(base.to_path_buf(), 0u32)];
    let mut scanned = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= limit || scanned >= 4000 { break; }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            if out.len() >= limit || scanned >= 4000 { break; }
            let name = e.file_name().to_string_lossy().to_string();
            if !show_hidden && name.starts_with('.') { continue; }
            let path = e.path();
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
            if md.file_type().is_symlink() { continue; }
            if md.is_dir() {
                if depth < 6 { stack.push((path, depth + 1)); }
            } else if md.len() <= 1_048_576 {
                scanned += 1;
                if let Ok(bytes) = std::fs::read(&path) {
                    if !looks_binary(&bytes)
                        && String::from_utf8_lossy(&bytes).to_lowercase().contains(&q) {
                        out.push(path);
                    }
                }
            }
        }
    }
    out
}

/// Phase 4 (REDESIGN §5.3): run a subprocess with a hard
/// deadline. A wedged helper (pdftotext on a hostile PDF,
/// gio mount on a dead server, zip on a stalled FUSE mount)
/// is killed at the deadline instead of hanging Minder.
/// Returns None on spawn failure or timeout.
/// User-facing label for an unreadable folder (round-4).
/// Permission denied gets the plain-words treatment;
/// a vanished folder says so; anything else carries the
/// OS error verbatim rather than a guessed cause.
fn dir_error_label(dir: &Path, e: &std::io::Error) -> String {
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| dir.display().to_string());
    match e.kind() {
        std::io::ErrorKind::PermissionDenied =>
            format!("\u{201c}{}\u{201d} cannot be opened \u{2014} permission denied", name),
        std::io::ErrorKind::NotFound =>
            format!("\u{201c}{}\u{201d} no longer exists", name),
        _ => format!("\u{201c}{}\u{201d} cannot be opened: {}", name, e),
    }
}

fn run_timed(mut cmd: std::process::Command, secs: u64) -> Option<std::process::Output> {
    use std::io::Read as _;
    cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut o) = child.stdout.take() { let _ = o.read_to_end(&mut stdout); }
                if let Some(mut e) = child.stderr.take() { let _ = e.read_to_end(&mut stderr); }
                return Some(std::process::Output { status, stdout, stderr });
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return None,
        }
    }
}

/// Phase 4: completion of a background job (compress /
/// extract / eject / connect). The work runs on a worker
/// thread with a deadline; the UI thread only applies the
/// result (status, undo entry, refresh) in poll_jobs.
enum JobDone {
    Compress { out: PathBuf, ok: bool, count: usize },
    Extract { created: Vec<PathBuf> },
    Eject { mp: String, ok: bool, error: String },
    Connect { url: String, edit: markhor_appkit::TextEdit, result: Result<(), String> },
    /// Owner #16: recursive-search worker result. `gen`
    /// must still be the live generation or the result is
    /// stale (a newer keystroke superseded it) and dropped.
    Search { gen: u64, paths: Vec<PathBuf>, truncated: bool, ms: u128 },
}

/// Load the full Quick Peek preview text for `path`
/// (PDF via pdftotext, all pages), as raw lines. Capped
/// at QL_TEXT_CAP bytes with an honest truncation line
/// appended when the file is longer.
fn ql_load_text(path: &Path, ext: &str) -> Vec<String> {
    let text = if ext == "pdf" {
        let mut c = std::process::Command::new("pdftotext");
        c.arg("-layout").arg(path).arg("-");
        run_timed(c, 5)
            .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_else(|| "PDF document — press Ctrl+O to open.".into())
    } else {
        use std::io::Read as _;
        let mut buf = Vec::new();
        let read = std::fs::File::open(path)
            .and_then(|f| f.take((QL_TEXT_CAP + 1) as u64).read_to_end(&mut buf));
        match read {
            // Binary files get an honest no-preview state, not
            // a page of replacement glyphs (audit S13-022).
            Ok(_) if looks_binary(&buf) => return vec![
                "No preview available for this kind of file.".into(),
                String::new(),
                format!("{} · {} — press Ctrl+O to open it in its app.",
                    friendly_kind(&mime_of(path)),
                    fmt_bytes(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))),
            ],
            Ok(_) => String::from_utf8_lossy(&buf).to_string(),
            Err(_) => String::new(),
        }
    };
    let truncated = text.len() > QL_TEXT_CAP;
    let text = if truncated {
        let mut end = QL_TEXT_CAP;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        &text[..]
    };
    let printable: String = text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let mut lines: Vec<String> = printable.lines()
        .map(|l| l.replace('\t', "    "))
        .collect();
    if truncated {
        lines.push("… preview truncated at 4 MiB — press Ctrl+O to open the full file.".into());
    }
    lines
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilesView {
    Icon,
    List,
    Column,
    Gallery,
}

impl FilesView {
    fn name(self) -> &'static str {
        match self {
            FilesView::Icon => "icon",
            FilesView::List => "list",
            FilesView::Column => "column",
            FilesView::Gallery => "gallery",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "list" => FilesView::List,
            "column" => FilesView::Column,
            "gallery" => FilesView::Gallery,
            _ => FilesView::Icon,
        }
    }
}

const TAG_NAMES: [&str; 4] = ["Red", "Blue", "Green", "Work"];

fn tag_color(name: &str) -> Rgba {
    match name {
        "Red" => Rgba::rgb("#ff3b30"),
        "Blue" => Rgba::rgb("#0a84ff"),
        "Green" => Rgba::rgb("#30d158"),
        "Work" => Rgba::rgb("#ff9f0a"),
        // Custom tags (mac-resemblance batch 2): a stable
        // colour from the name hash, Finder-style palette.
        other => {
            const PALETTE: [&str; 7] = ["#bf5af2", "#ff375f", "#64d2ff", "#ffd60a", "#ac8e68", "#30d158", "#0a84ff"];
            let h = other.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
            Rgba::rgb(PALETTE[h % PALETTE.len()])
        }
    }
}

/// Every tag name in use: the built-ins first, then custom
/// names found in the persisted tag map (sorted). A custom tag
/// exists exactly while at least one item carries it.
fn all_tag_names(tags: &std::collections::BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut out: Vec<String> = TAG_NAMES.iter().map(|t| t.to_string()).collect();
    let mut custom: Vec<String> = Vec::new();
    for list in tags.values() {
        for t in list {
            if !out.contains(t) && !custom.contains(t) {
                custom.push(t.clone());
            }
        }
    }
    custom.sort();
    out.extend(custom);
    out
}

/// A valid new tag name: 1-24 chars, no comma/slash (the tag
/// list is comma-joined in scene versions and smart folders).
fn valid_tag_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n.chars().count() <= 24 && !n.contains([',', '/', '\\'])
}

/// R41: favourites/tags are keyed by path, so a rename or
/// move must rekey the item AND everything under it (a
/// renamed folder's tagged children), or the metadata is
/// orphaned at the old path — and a new file created there
/// would inherit the old file's tags. Merges on collision
/// (tag lists union, favourite duplicates dropped).
fn rekey_meta(
    favourites: &mut Vec<PathBuf>,
    tags: &mut std::collections::BTreeMap<String, Vec<String>>,
    from: &Path,
    to: &Path,
) -> bool {
    if from == to { return false; }
    let remap = |path: &Path| -> Option<PathBuf> {
        if path == from {
            Some(to.to_path_buf())
        } else {
            path.strip_prefix(from).ok().map(|rest| to.join(rest))
        }
    };
    let mut changed = false;
    let mut seen: Vec<PathBuf> = Vec::new();
    for f in favourites.iter_mut() {
        if let Some(n) = remap(f) { *f = n; changed = true; }
    }
    favourites.retain(|f| if seen.contains(f) { changed = true; false } else { seen.push(f.clone()); true });
    let keys: Vec<String> = tags.keys()
        .filter(|k| remap(Path::new(k)).is_some()).cloned().collect();
    for k in keys {
        if let Some(list) = tags.remove(&k) {
            let nk = remap(Path::new(&k)).unwrap().to_string_lossy().to_string();
            let entry = tags.entry(nk).or_default();
            for t in list { if !entry.contains(&t) { entry.push(t); } }
            changed = true;
        }
    }
    changed
}

fn meta_path() -> PathBuf {
    markhor_core::data_dir().join("files.json")
}

fn load_meta() -> (Vec<PathBuf>, std::collections::BTreeMap<String, Vec<String>>) {
    let mut favourites: Vec<PathBuf> = Vec::new(); // ordered: pin order / user reorder
    let mut tags = std::collections::BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(meta_path()) {
        // R43: corrupt meta preserved, not silently
        // dropped then wiped by the next save.
        let parsed = serde_json::from_str::<serde_json::Value>(&text);
        if parsed.is_err() {
            markhor_core::preserve_corrupt(&meta_path(), &text);
        }
        if let Ok(value) = parsed {
            if let Some(items) = value.get("favourites").and_then(|v| v.as_array()) {
                for item in items {
                    if let Some(path) = item.as_str() {
                        let p = PathBuf::from(path); if !favourites.contains(&p) { favourites.push(p); }
                    }
                }
            }
            if let Some(items) = value.get("tags").and_then(|v| v.as_object()) {
                for (path, values) in items {
                    let list: Vec<String> = values
                        .as_array()
                        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default();
                    if !list.is_empty() {
                        tags.insert(path.clone(), list);
                    }
                }
            }
        }
    }
    (favourites, tags)
}

/// R135: Finder-style natural name order — digit runs
/// compare numerically (file2 before file10), case
/// folded first by the caller keys. Inputs are already
/// lowercased.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() { i += 1; }
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            let na = std::str::from_utf8(&a[si..i]).unwrap_or("").trim_start_matches('0');
            let nb = std::str::from_utf8(&b[sj..j]).unwrap_or("").trim_start_matches('0');
            // Longer digit run (after zeros) is the bigger number.
            match na.len().cmp(&nb.len()).then_with(|| na.cmp(nb)) {
                Equal => continue,
                ord => return ord,
            }
        }
        match a[i].cmp(&b[j]) {
            Equal => { i += 1; j += 1; }
            ord => return ord,
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn read_entries_for(dir: &Path, show_hidden: bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            entries.push(Entry { is_dir: e.path().is_dir(), name, path: e.path(), size: 0, mtime: 0 });
        }
    }
    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => natural_cmp(&a.name.to_lowercase(), &b.name.to_lowercase()),
    });
    entries
}

/// v0.0.53: per-folder mac-style variants (WhiteSur/MacTahoe
/// ship them; Files always requested plain "folder", so every
/// folder — grid, sidebar, tabs — wore the identical flat
/// generic folder in the owner screenshot). Standard home
/// folders get their variant; everything else plain folder.
fn folder_icon_for_path(path: &std::path::Path) -> &'static str {
    let home = home();
    if path == home {
        return "user-home";
    }
    // r300fix batch3: standard folder names get their pack
    // variant wherever they live (a Downloads folder on a
    // mounted drive read as plain generic before), plus the
    // common project folders the packs ship variants for.
    match path.file_name().and_then(|n| n.to_str()) {
        Some("Desktop") => "user-desktop",
        Some("Documents") => "folder-documents",
        Some("Downloads") => "folder-download",
        Some("Music") => "folder-music",
        Some("Pictures") | Some("Photos") | Some("Screenshots") => "folder-images",
        Some("Videos") | Some("Movies") => "folder-videos",
        Some("Public") => "folder-public",
        Some("Templates") => "folder-templates",
        Some(".git") => "folder-git",
        Some("src") | Some("source") | Some("code") | Some("Code") => "folder-code",
        Some("Games") => "folder-games",
        _ => "folder",
    }
}

/// File-type icon name for an entry (r300fix batch3, owner:
/// ".deb generic white document, folders/files plain").
/// The old table covered six kinds and sent everything
/// else — .deb, .AppImage, .epub, .xlsx, .exe, code — to
/// the generic white document, even though the vendored
/// WhiteSur/MacTahoe packs ship a proper mimetype icon for
/// each. Every name below was verified present in the
/// packs; the resolver still prefers the user's icon pack
/// (pack icons win) and falls back gracefully. Compound
/// extensions (.tar.gz) match on the full suffix first.
fn icon_name_for(entry: &Entry) -> &'static str {
    icon_name_for_path(&entry.path, entry.is_dir)
}

/// Same mapping by path alone (sidebar pinned files used
/// to paint the generic "file" for everything).
fn icon_name_for_path(path: &Path, is_dir: bool) -> &'static str {
    if is_dir {
        return folder_icon_for_path(path);
    }
    let name_lc = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // Compound archive suffixes first.
    for (suffix, icon) in [
        (".tar.gz", "application-x-compressed-tar"),
        (".tar.bz2", "application-x-bzip-compressed-tar"),
        (".tar.xz", "application-x-xz-compressed-tar"),
        (".tar.lzma", "application-x-lzma-compressed-tar"),
        (".tar.zst", "application-x-compressed-tar"),
    ] {
        if name_lc.ends_with(suffix) {
            return icon;
        }
    }
    // Well-known extensionless files.
    match name_lc.as_str() {
        "makefile" | "cmakelists.txt" => return "text-x-makefile",
        "dockerfile" => return "text-dockerfile",
        "readme" | "license" | "licence" | "copying" | "authors" => {
            return "text-x-generic"
        }
        _ => {}
    }
    // Case-insensitive: "PHOTO.JPG" is an image too.
    let ext = path.extension()
        .map(|x| x.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        // Packages / installers — the owner's .deb.
        "deb" => "application-x-deb",
        "rpm" => "application-x-rpm",
        "appimage" => "application-vnd.appimage",
        "apk" => "android-package-archive",
        "snap" => "application-vnd.snap",
        "flatpak" | "flatpakref" => "application-vnd.flatpak",
        "pkg.tar.zst" | "pkg" => "application-x-alpm-package",
        "msi" | "exe" => "application-x-msdownload",
        "dmg" | "iso" | "img" => "application-x-cd-image",
        "desktop" => "application-x-desktop",
        // Archives.
        "zip" => "application-x-zip",
        "tar" => "application-x-tar",
        "gz" | "tgz" => "application-x-gzip",
        "bz2" => "application-x-bzip",
        "xz" | "lzma" | "zst" | "7z" | "rar" | "cab" | "arj" | "ace" => {
            "application-x-archive"
        }
        "jar" => "application-x-java-archive",
        "torrent" => "application-x-bittorrent",
        // Documents / office / books. ODF kinds get their
        // proper pack icons (verified in WhiteSur+MacTahoe):
        // .odg was unmapped and fell to the generic tall
        // "file" page, .odt/.ods/.odp wore the generic
        // office page instead of their own type icon.
        "pdf" => "application-pdf",
        "odt" | "ott" => "libreoffice-oasis-text",
        "ods" | "ots" => "libreoffice-oasis-spreadsheet",
        "odp" | "otp" => "libreoffice-oasis-presentation",
        "odg" | "otg" => "libreoffice-oasis-drawing",
        "odb" => "libreoffice-oasis-database",
        "odf" => "libreoffice-oasis-formula",
        "doc" | "docx" | "rtf" | "pages" => "x-office-document",
        "xls" | "xlsx" | "csv" | "tsv" | "numbers" => "x-office-spreadsheet",
        "ppt" | "pptx" | "key" => "x-office-presentation",
        "epub" => "application-epub+zip",
        "mobi" | "azw" | "azw3" => "application-x-mobipocket-ebook",
        // Media.
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff"
        | "ico" | "heic" | "heif" | "avif" => "image-x-generic",
        "svg" => "image-svg+xml",
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "m4a" | "aac" | "opus"
        | "wma" | "aiff" => "audio-x-generic",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "m4v" | "mpg"
        | "mpeg" | "3gp" => "video-x-generic",
        // Text / code / data.
        "txt" | "log" | "text" => "text-x-generic",
        "md" | "markdown" => "text-markdown",
        "rs" => "text-rust",
        "py" => "text-x-python",
        "c" | "h" => "text-x-c",
        "cpp" | "cxx" | "cc" | "hpp" | "hh" => "text-x-cpp",
        "java" => "text-x-java",
        "go" => "text-x-go",
        "js" | "mjs" | "ts" | "tsx" | "jsx" => "text-x-javascript",
        "css" | "scss" | "less" => "text-css",
        "html" | "htm" | "xhtml" => "text-html",
        "json" => "application-json",
        "xml" | "xaml" | "plist" => "text-xml",
        "sh" | "bash" | "zsh" | "fish" => "application-x-shellscript",
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" => "text-x-generic",
        "blend" => "application-x-blender",
        // Fonts.
        "ttf" | "otf" | "woff" | "woff2" | "eot" => "font-x-generic",
        // Executables / libraries.
        "bin" | "run" | "elf" | "so" | "dll" | "dylib" => {
            "application-x-executable"
        }
        _ => "file",
    }
}

#[derive(Clone)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    mtime: i64,
}

/// Sort keys for the item I2 Sort By menu; persisted in
/// files-ui.toml with the ascending flag.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SortKey {
    Name,
    Date,
    Size,
    Kind,
}

impl SortKey {
    fn name(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Date => "date",
            SortKey::Size => "size",
            SortKey::Kind => "kind",
        }
    }
    fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Date => "Date Modified",
            SortKey::Size => "Size",
            SortKey::Kind => "Kind",
        }
    }
    fn from_name(n: &str) -> Self {
        match n {
            "date" => SortKey::Date,
            "size" => SortKey::Size,
            "kind" => SortKey::Kind,
            _ => SortKey::Name,
        }
    }
}

/// The shared file clipboard (item I2): a JSON state file in
/// the runtime dir so every Files window sees the same
/// cut/copy set. `cut` pastes as a move; `copy` as a copy.
fn clip_path() -> PathBuf {
    markhor_core::runtime_dir().join("files-clipboard.json")
}

fn clip_read() -> Option<(bool, Vec<PathBuf>)> {
    let text = std::fs::read_to_string(clip_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let cut = v.get("cut").and_then(|c| c.as_bool()).unwrap_or(false);
    let paths: Vec<PathBuf> = v
        .get("paths")
        .and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(PathBuf::from)).collect())
        .unwrap_or_default();
    if paths.is_empty() {
        None
    } else {
        Some((cut, paths))
    }
}

fn clip_write(cut: bool, paths: &[PathBuf]) {
    let v = serde_json::json!({
        "cut": cut,
        "paths": paths.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(clip_path(), v.to_string());
}

/// A name that does not collide in `dir`: "x", "x copy",
/// "x copy 2", ... (Minder's duplicate naming).
/// R34: a connect-to-server URL may carry credentials
/// (smb://user:pass@host/share); logs and the status
/// line must never show the password. Pure.
fn redact_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return url.to_string();
    };
    let user = userinfo.split(':').next().unwrap_or("");
    let tail = &rest[authority.len()..];
    if userinfo.contains(':') {
        format!("{}://{}:***@{}{}", scheme, user, host, tail)
    } else {
        url.to_string()
    }
}

fn unique_name(dir: &Path, name: &str) -> String {
    // R14: symlink_metadata, not exists() — a dangling
    // symlink still owns its name; copying onto it would
    // follow the link and write through to its target.
    if std::fs::symlink_metadata(dir.join(name)).is_err() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.to_string(), String::new()),
    };
    let mut n = 1;
    loop {
        let cand = if n == 1 {
            format!("{} copy{}", stem, ext)
        } else {
            format!("{} copy {}{}", stem, n, ext)
        };
        if std::fs::symlink_metadata(dir.join(&cand)).is_err() {
            return cand;
        }
        n += 1;
    }
}

/// Recursive copy (files + directories), used by Paste/Duplicate.
fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    // Defence in depth: copying a folder into itself or a
    // descendant recurses creating sub/sub/sub/… until the
    // path overflows (round-2 E2E created ~500 levels).
    // Callers guard too; never trust them alone here.
    if src.is_dir() && dst.starts_with(src) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "cannot copy a folder into itself"));
    }
    // Symlinks are copied as links, never followed
    // (round-3 audit): following them recursed forever
    // on a link back to a parent folder, and silently
    // turned a link into a full content copy.
    let md = std::fs::symlink_metadata(src)?;
    if md.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, dst)?;
        #[cfg(not(unix))]
        std::fs::copy(src, dst).map(|_| ())?;
        return Ok(());
    }
    if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)?.flatten() {
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Recursive size + item count for Get Info.
fn dir_stats(path: &Path) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut count = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            count += 1;
            let p = e.path();
            // Never follow symlinks: a link to a parent
            // folder made Get Info / transfer sizing
            // recurse until the stack overflowed.
            if p.is_dir() && !p.is_symlink() {
                let (b, c) = dir_stats(&p);
                bytes += b;
                count += c;
            } else if let Ok(md) = e.metadata() {
                bytes += md.len();
            }
        }
    }
    (bytes, count)
}

/// One item's contribution to a multi-selection Get Info
/// (v0.0.31 T6). Pure data so the aggregation is unit-testable
/// without touching the filesystem.
#[derive(Clone, Debug, PartialEq)]
struct InfoItem {
    kind: String,
    size: u64,
    created: i64,
    modified: i64,
    parent: String,
}

/// Combined properties for N selected items (v0.0.31 T6: Get
/// Info used to show only the first item of a multi-selection).
#[derive(Clone, Debug, PartialEq)]
struct InfoAggregate {
    count: usize,
    total_size: u64,
    /// "3 PNG files" when every item shares a kind, else a
    /// counted summary like "2 Folders, 1 PNG file".
    kinds: String,
    /// The shared parent folder, or "Multiple locations".
    location: String,
    created: (i64, i64),
    modified: (i64, i64),
}

fn aggregate_info(items: &[InfoItem]) -> InfoAggregate {
    let mut by_kind: Vec<(String, usize)> = Vec::new();
    for it in items {
        if let Some(e) = by_kind.iter_mut().find(|(k, _)| *k == it.kind) {
            e.1 += 1;
        } else {
            by_kind.push((it.kind.clone(), 1));
        }
    }
    by_kind.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let kinds = by_kind
        .iter()
        .map(|(k, n)| {
            if *n == 1 {
                format!("1 {}", k)
            } else if k == "Folder" {
                format!("{} Folders", n)
            } else {
                format!("{} {}s", n, k)
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let location = match items.first() {
        Some(first) if items.iter().all(|i| i.parent == first.parent) => first.parent.clone(),
        _ => "Multiple locations".to_string(),
    };
    let range = |pick: fn(&InfoItem) -> i64| {
        let vals: Vec<i64> = items.iter().map(pick).filter(|v| *v > 0).collect();
        (
            vals.iter().min().copied().unwrap_or(0),
            vals.iter().max().copied().unwrap_or(0),
        )
    };
    InfoAggregate {
        count: items.len(),
        total_size: items.iter().map(|i| i.size).sum(),
        kinds,
        location,
        created: range(|i| i.created),
        modified: range(|i| i.modified),
    }
}

/// Short kind label for the multi-selection summary.
fn info_kind_label(path: &Path) -> String {
    if path.is_dir() {
        "Folder".into()
    } else {
        match path.extension().map(|x| x.to_string_lossy().to_uppercase()) {
            Some(ext) if !ext.is_empty() => format!("{} file", ext),
            _ => "File".into(),
        }
    }
}

/// Removable mounts from /proc/mounts (/media/… and
/// /run/media/… mount points). Empty on machines without any —
/// the sidebar then simply has no removable section (honest
/// absence, item I2).
fn scan_removable() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Ok(text) = std::fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let _dev = parts.next();
            if let Some(mp) = parts.next() {
                let mp = mp.replace("\\040", " ");
                if (mp.starts_with("/media/") || mp.starts_with("/run/media/")) && mp.matches('/').count() >= 3 {
                    let label = mp.rsplit('/').next().unwrap_or("Removable").to_string();
                    out.push((label, PathBuf::from(mp)));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// R252: one file-size format desktop-wide — core
/// fmt_storage_bytes (decimal, macOS Finder style), the
/// same string Settings and the open panel already show.
/// Files used to force one decimal + "bytes" and cap at GB.
fn fmt_bytes(n: u64) -> String {
    markhor_core::names::fmt_storage_bytes(n)
}

fn fmt_unix_time(secs: i64) -> String {
    if secs <= 0 {
        return "—".into();
    }
    // Local wall clock via libc localtime_r (honours TZ and
    // DST for the timestamp itself; the old civil-from-days
    // math showed UTC — 17:36 PKT read 12:36). Falls back to
    // UTC civil only if localtime_r refuses the value.
    #[repr(C)]
    struct Tm { tm_sec: i32, tm_min: i32, tm_hour: i32, tm_mday: i32, tm_mon: i32,
        tm_year: i32, tm_wday: i32, tm_yday: i32, tm_isdst: i32,
        tm_gmtoff: i64, tm_zone: *const std::ffi::c_char }
    extern "C" { fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm; }
    let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0,
        tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0, tm_gmtoff: 0,
        tm_zone: std::ptr::null() };
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if unsafe { !localtime_r(&secs, &mut tm).is_null() } {
        return format!("{} {} {}, {:02}:{:02}",
            months[(tm.tm_mon.clamp(0, 11)) as usize], tm.tm_mday, tm.tm_year + 1900,
            tm.tm_hour, tm.tm_min);
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);
    let d = markhor_appkit::civil_from_days(days);
    format!("{} {} {}, {:02}:{:02}", months[(d.m.clamp(1, 12) - 1) as usize], d.d, d.y, h, mi)
}

/// Apps that declare a mime type in their .desktop (Open With).
fn open_with_apps(mime: &str) -> Vec<(String, markhor_core::apps::AppEntry)> {
    let mut out = Vec::new();
    let dirs = markhor_core::apps::application_dirs();
    // The dev tree mirrors an install (proof sessions seed the
    // per-user dir from assets/applications).
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "desktop").unwrap_or(false) {
                    if let Ok(text) = std::fs::read_to_string(&p) {
                        let declares = text.lines().any(|l| l.starts_with("MimeType=") && l[9..].split(';').any(|m| m == mime));
                        if declares {
                            if let Some(app) = markhor_core::apps::parse_desktop_pub(&p) {
                                out.push((app.name.clone(), app));
                            }
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// Best-effort mime type for a path (the `file` tool when
/// present, extension map otherwise).
fn mime_of(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    // Owner 1/20 speed: known extensions resolve without
    // forking `file` on the click path (that fork+wait was
    // on every double-click). Only unknown extensions sniff.
    let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let known = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        "pdf" => Some("application/pdf"),
        "txt" | "md" | "log" => Some("text/plain"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/x-wav"),
        "ogg" => Some("audio/ogg"),
        "mp4" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "mov" => Some("video/quicktime"),
        "zip" => Some("application/zip"),
        "tar" => Some("application/x-tar"),
        "gz" => Some("application/gzip"),
        "html" | "htm" => Some("text/html"),
        "json" => Some("application/json"),
        _ => None,
    };
    if let Some(m) = known {
        return m.into();
    }
    let mut fc = std::process::Command::new("file");
    fc.args(["--mime-type", "-b", "--"]).arg(path);
    if let Some(out) = run_timed(fc, 2) {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if s.contains('/') {
                return s;
            }
        }
    }
    let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
    .into()
}


// ---- v0.0.17 F1 helpers ----

fn is_archive(path: &Path) -> bool {
    let n = path.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    [".zip", ".tar.gz", ".tgz", ".tar.xz", ".tar.bz2", ".tar"].iter().any(|e| n.ends_with(e))
}

fn archive_stem(name: &str) -> String {
    for e in [".tar.gz", ".tar.xz", ".tar.bz2", ".tgz", ".zip", ".tar"] {
        if name.to_lowercase().ends_with(e) {
            return name[..name.len() - e.len()].to_string();
        }
    }
    name.to_string()
}

fn mimeapps_path() -> PathBuf {
    home().join(".config/mimeapps.list")
}

/// Default app id for a mime type from ~/.config/mimeapps.list
/// [Default Applications].
fn default_app_id(mime: &str) -> Option<String> {
    let text = std::fs::read_to_string(mimeapps_path()).ok()?;
    let mut in_section = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_section = l == "[Default Applications]";
        } else if in_section {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == mime {
                    return v.trim().trim_end_matches(';').split(';').next().map(|s| s.to_string());
                }
            }
        }
    }
    None
}

/// Persist a default app, preserving other sections/keys.
fn set_default_app(mime: &str, desktop_id: &str) -> std::io::Result<()> {
    let path = mimeapps_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut wrote = false;
    let mut saw_section = false;
    for line in existing.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            if in_section && !wrote {
                out.push(format!("{}={};", mime, desktop_id));
                wrote = true;
            }
            in_section = l == "[Default Applications]";
            if in_section {
                saw_section = true;
            }
            out.push(line.to_string());
        } else if in_section && l.split('=').next().map(|k| k.trim()) == Some(mime) {
            if !wrote {
                out.push(format!("{}={};", mime, desktop_id));
                wrote = true;
            }
        } else {
            out.push(line.to_string());
        }
    }
    if !saw_section {
        out.push("[Default Applications]".into());
        out.push(format!("{}={};", mime, desktop_id));
    } else if !wrote {
        out.push(format!("{}={};", mime, desktop_id));
    }
    std::fs::write(&path, out.join("\n") + "\n")
}

/// Find a .desktop entry by id (stem) in the standard dirs.
fn app_by_id(id: &str) -> Option<markhor_core::apps::AppEntry> {
    let stem = id.strip_suffix(".desktop").unwrap_or(id);
    let dirs = markhor_core::apps::application_dirs();
    for dir in dirs {
        let p = dir.join(format!("{}.desktop", stem));
        if p.exists() {
            if let Some(app) = markhor_core::apps::parse_desktop_pub(&p) {
                return Some(app);
            }
        }
    }
    None
}

/// All installed apps (for Open With > Other… in Get Info).
fn all_apps() -> Vec<markhor_core::apps::AppEntry> {
    let mut out = Vec::new();
    let dirs = markhor_core::apps::application_dirs();
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.path().extension().map(|x| x == "desktop").unwrap_or(false) {
                    if let Some(app) = markhor_core::apps::parse_desktop_pub(&e.path()) {
                        if !out.iter().any(|a: &markhor_core::apps::AppEntry| a.id == app.id) {
                            out.push(app);
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// v0.0.100: the Get Info Open With list — every mime
/// handler first (sorted, as open_with_apps returns
/// them), then every other installed app, deduped by
/// desktop id. No cap: the chooser scrolls (the old
/// code truncated to 4, so a 5th handler could never
/// be chosen as the default). Pure.
fn merge_open_with(
    handlers: Vec<markhor_core::apps::AppEntry>,
    all: Vec<markhor_core::apps::AppEntry>,
) -> Vec<markhor_core::apps::AppEntry> {
    let mut out = handlers;
    for a in all {
        if !out.iter().any(|x| x.id == a.id) {
            out.push(a);
        }
    }
    out
}

fn user_name(uid: u32) -> String {
    if let Ok(text) = std::fs::read_to_string("/etc/passwd") {
        for line in text.lines() {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() > 2 && f[2].parse::<u32>() == Ok(uid) {
                return f[0].to_string();
            }
        }
    }
    uid.to_string()
}

fn group_name(gid: u32) -> String {
    if let Ok(text) = std::fs::read_to_string("/etc/group") {
        for line in text.lines() {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() > 2 && f[2].parse::<u32>() == Ok(gid) {
                return f[0].to_string();
            }
        }
    }
    gid.to_string()
}

fn total_size(path: &Path) -> u64 {
    if path.is_dir() {
        dir_stats(path).0
    } else {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    }
}

fn count_files(path: &Path) -> u64 {
    if path.is_dir() {
        dir_stats(path).1
    } else {
        1
    }
}

/// Chunked copy reporting bytes and honouring cancel.
fn copy_progress(
    src: &Path,
    dst: &Path,
    done: &std::sync::atomic::AtomicU64,
    cancel: &std::sync::atomic::AtomicBool,
) -> std::io::Result<()> {
    use std::io::{Read, Write};
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
    }
    if src.is_symlink() {
        let target = std::fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, dst)?;
        return Ok(());
    }
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)?.flatten() {
            copy_progress(&e.path(), &dst.join(e.file_name()), done, cancel)?;
        }
        Ok(())
    } else {
        let mut r = std::fs::File::open(src)?;
        let mut w = std::fs::File::create(dst)?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                drop(w);
                let _ = std::fs::remove_file(dst);
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            w.write_all(&buf[..n])?;
            done.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }
}

fn expand_home(s: &str) -> PathBuf {
    let s = s.trim();
    if s == "~" {
        home()
    } else if let Some(rest) = s.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(s)
    }
}

/// Owner #15: resolve typed path-bar input. `~`/`~/…`
/// expand to home, absolute paths stand, anything else is
/// relative to the current folder. `.`/`..` components are
/// folded lexically so the breadcrumb shows the real place.
fn resolve_path_input(input: &str, cwd: &Path) -> PathBuf {
    let s = input.trim();
    let raw = if s == "~" || s.starts_with("~/") {
        expand_home(s)
    } else if s.starts_with('/') {
        PathBuf::from(s)
    } else {
        cwd.join(s)
    };
    let mut out = PathBuf::new();
    for c in raw.components() {
        use std::path::Component::*;
        match c {
            RootDir => out.push("/"),
            CurDir => {}
            ParentDir => {
                out.pop();
            }
            Normal(part) => out.push(part),
            Prefix(p) => out.push(p.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push("/");
    }
    out
}

/// Owner #15 completion candidates for the path bar: entries
/// in the typed parent directory whose names start with the
/// typed final component (case-insensitive), as full typed
/// strings (preserving the `~/` or relative prefix the user
/// typed), directories suffixed with `/`. Hidden entries
/// only when the typed component starts with `.`.
fn path_completions(input: &str, cwd: &Path) -> Vec<String> {
    let s = input;
    let (typed_parent, frag) = match s.rfind('/') {
        Some(i) => (&s[..=i], &s[i + 1..]),
        None => ("", s),
    };
    let parent_dir = if typed_parent.is_empty() {
        cwd.to_path_buf()
    } else {
        resolve_path_input(typed_parent, cwd)
    };
    let frag_l = frag.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&parent_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && !frag.starts_with('.') {
                continue;
            }
            if name.to_lowercase().starts_with(&frag_l) {
                let mut cand = format!("{}{}", typed_parent, name);
                if e.path().is_dir() {
                    cand.push('/');
                }
                out.push(cand);
            }
        }
    }
    out.sort();
    out
}

/// Longest common prefix of completion candidates (char-safe).
fn common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else { return String::new() };
    let mut prefix: Vec<char> = first.chars().collect();
    for item in &items[1..] {
        let chars: Vec<char> = item.chars().collect();
        let mut n = 0;
        while n < prefix.len() && n < chars.len() && prefix[n] == chars[n] {
            n += 1;
        }
        prefix.truncate(n);
    }
    prefix.into_iter().collect()
}

/// Owner #15: inline path-bar editing state (replaces the
/// breadcrumb strip while active). Cursor is a byte offset.
#[derive(Clone)]
struct PathEdit {
    text: String,
    cursor: usize,
    /// Ctrl+L / click-to-edit starts with the whole path
    /// selected (browser-style): first typed char replaces.
    select_all: bool,
    error: Option<String>,
    /// Tab-completion candidates last computed (for the
    /// "N completions" hint); cleared on any edit.
    completions: usize,
}

/// A saved search (smart folder). `scope` is the folder the
/// recursive search runs in; `everywhere` searches the home
/// folder instead (scope then records home). `tag` optionally
/// restricts results to items carrying that tag.
#[derive(Clone, Debug, PartialEq)]
struct SmartFolder {
    name: String,
    query: String,
    scope: PathBuf,
    everywhere: bool,
    tag: Option<String>,
}

impl SmartFolder {
    fn base(&self) -> PathBuf {
        if self.everywhere { home() } else { self.scope.clone() }
    }
    /// Shared validation for the dialog and the CLI. Returns a
    /// human-readable refusal, or None when usable.
    fn validate(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give the smart folder a name".into());
        }
        if self.query.trim().is_empty() && self.tag.is_none() {
            return Some("Type a search query (or a tag)".into());
        }
        if !self.everywhere && !self.scope.is_dir() {
            return Some(format!("Scope folder does not exist: {}", self.scope.to_string_lossy()));
        }
        if let Some(tag) = &self.tag {
            if !valid_tag_name(tag) {
                return Some("Tag name must be 1-24 characters without commas or slashes".into());
            }
        }
        None
    }
}

/// The persisted smart-folder definitions: flat parallel
/// arrays in files-smart-folders.toml, the same schema style
/// as the tab set in files-ui.toml (markhor-core's write_toml_json
/// supports flat tables). A corrupt / missing file loads as
/// empty; malformed rows (blank name, no query and no tag,
/// mismatched array lengths) are skipped, never fatal.
#[derive(Clone, Debug, Default, PartialEq)]
struct SmartStore {
    folders: Vec<SmartFolder>,
}

impl SmartStore {
    fn path() -> PathBuf {
        markhor_core::config_file("files-smart-folders.toml")
    }
    fn load() -> SmartStore {
        SmartStore::load_from(&SmartStore::path())
    }
    fn load_from(path: &Path) -> SmartStore {
        SmartStore::from_json(&markhor_core::read_toml_json(path))
    }
    fn save(&self) -> std::io::Result<()> {
        self.save_to(&SmartStore::path())
    }
    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        markhor_core::write_toml_json(path, &self.to_json())
    }
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "smart_names": self.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>(),
            "smart_queries": self.folders.iter().map(|f| f.query.clone()).collect::<Vec<_>>(),
            "smart_scopes": self.folders.iter().map(|f| f.scope.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "smart_everywhere": self.folders.iter().map(|f| f.everywhere).collect::<Vec<_>>(),
            "smart_tags": self.folders.iter().map(|f| f.tag.clone().unwrap_or_default()).collect::<Vec<_>>(),
        })
    }
    fn from_json(v: &serde_json::Value) -> SmartStore {
        let strs = |key: &str| -> Vec<String> {
            v.get(key)
                .and_then(|a| a.as_array())
                .map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default()
        };
        let bools: Vec<bool> = v
            .get("smart_everywhere")
            .and_then(|a| a.as_array())
            .map(|a| a.iter().map(|x| x.as_bool().unwrap_or(false)).collect())
            .unwrap_or_default();
        let (names, queries, scopes, tags) = (
            strs("smart_names"),
            strs("smart_queries"),
            strs("smart_scopes"),
            strs("smart_tags"),
        );
        let mut folders = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let name = name.trim().to_string();
            let query = queries.get(i).cloned().unwrap_or_default();
            let tag = tags.get(i).map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
            if name.is_empty() || (query.trim().is_empty() && tag.is_none()) {
                continue;
            }
            if folders.iter().any(|f: &SmartFolder| f.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let everywhere = bools.get(i).copied().unwrap_or(false);
            let scope = scopes
                .get(i)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(home);
            folders.push(SmartFolder { name, query, scope, everywhere, tag });
        }
        SmartStore { folders }
    }
    fn find(&self, name: &str) -> Option<usize> {
        self.folders.iter().position(|f| f.name == name)
    }
    /// Insert or replace (edit) at `idx`; Err(message) on a
    /// validation failure or a name another folder already has.
    fn upsert(&mut self, idx: Option<usize>, folder: SmartFolder) -> Result<usize, String> {
        if let Some(err) = folder.validate() {
            return Err(err);
        }
        if self
            .folders
            .iter()
            .enumerate()
            .any(|(i, f)| Some(i) != idx && f.name.eq_ignore_ascii_case(&folder.name))
        {
            return Err(format!("A smart folder named \u{201c}{}\u{201d} already exists", folder.name));
        }
        match idx {
            Some(i) if i < self.folders.len() => {
                self.folders[i] = folder;
                Ok(i)
            }
            _ => {
                self.folders.push(folder);
                Ok(self.folders.len() - 1)
            }
        }
    }
    fn delete(&mut self, idx: usize) -> Option<SmartFolder> {
        if idx < self.folders.len() {
            Some(self.folders.remove(idx))
        } else {
            None
        }
    }
}

struct Files {
    conn: Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    // Navigation: either a real directory or the Trash place.
    dir: PathBuf,
    in_trash: bool,
    entries: Vec<Entry>,
    /// R9: bumped whenever entries are replaced
    /// (refresh / search results); keys the cached
    /// display order + group labels below.
    entries_gen: u64,
    order_cache: Option<(u64, Option<GroupKey>,
        std::rc::Rc<Vec<usize>>, std::rc::Rc<Vec<String>>)>,
    selected: Option<usize>,
    sidebar_w: i32,
    dragging_divider: bool,
    /// v0.0.19: ew-resize cursor over the sidebar divider
    /// (custom motion handling, no HoverTracker in Files).
    cursors: Option<markhor_x11::CursorTheme>,
    applied_cursor: String,
    /// v0.0.20 Tab-focused control (sidebar/toolbar/search;
    /// entries keep Minder arrow/Enter/Space semantics).
    focused: Option<String>,
    last_click: (u64, i32, i32),
    hits: Vec<Hit>,
    thumb_cache: std::collections::HashMap<(PathBuf, i32, u128, u64), Option<cairo::ImageSurface>>, // R113 key incl. mtime+size
    /// Icon-grid scroll state (v0.0.8 scroll tokens): current and
    /// target pixel offsets (smooth scrolling eases between them),
    /// when the last wheel step happened (for the "when-scrolling"
    /// scrollbar visibility), and the last drawn scrollbar track.
    scroll: i32,
    scroll_target: i32,
    last_scroll: std::time::Instant,
    /// v0.0.28 draw pacing (reduced profile): last present +
    /// a deferred-draw flag the loop flushes when due.
    last_draw: std::time::Instant,
    draw_pending: bool,
    /// v0.0.39: retained scene (band + row nodes); present
    /// is the changed-block diff over the composite.
    /// invalidate_present on expose (uncover = full present).
    scene: markhor_render::scene::Scene,
    /// Per-node hit rects, relative to node bounds.
    band_hits: std::collections::HashMap<u64, Vec<Hit>>,
    frame_order: Vec<u64>,
    frame_bounds: Vec<(u64, markhor_render::scene::Bounds)>,
    layout: FilesLayout,
    last_menu_publish: std::time::Instant,
    sb_track: Option<(i32, i32, i32, i32)>,
    sb_max: i32,
    /// v0.0.65 scrollbar thumb drag in progress:
    /// (grab offset within the thumb, track_y, track_h,
    /// thumb_h) captured at press, so the drag keeps its
    /// geometry even if the when-scrolling bar fades.
    sb_drag: Option<(i32, i32, i32, i32)>,
    /// v0.0.167 sidebar scroll (px offset into the
    /// Pinned..Tags sections), its thumb drag
    /// (grab, track_y, track_h, thumb_h, max_off),
    /// when it last scrolled (when-scrolling bar),
    /// and the last logged sidebar geometry.
    side_scroll: i32,
    side_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_side_scroll: std::time::Instant,
    side_log: String,
    view: FilesView,
    favourites: Vec<PathBuf>,
    tags: std::collections::BTreeMap<String, Vec<String>>,
    // Item I1/I2 state.
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    sort: SortKey,
    sort_asc: bool,
    icon_size: i32,
    search_text: String,
    search_cursor: usize,
    search_focus: bool,
    search_recursive: bool,
    show_hidden: bool,
    search_all_selected: bool,
    /// Owner #15: inline path-bar editor (None = breadcrumbs).
    path_edit: Option<PathEdit>,
    /// Owner #16: async recursive search. Generation bumps
    /// per scheduled query; `search_due` is the debounce
    /// deadline the loop tick spawns the worker at;
    /// `search_running` = a worker for the live gen is out;
    /// `search_truncated` = last applied result hit a cap.
    search_gen: u64,
    search_due: Option<std::time::Instant>,
    search_running: bool,
    search_truncated: bool,
    /// Paths of the last applied search (status count +
    /// "results" identity for the row path subtitle).
    search_result_count: usize,
    /// Round-4 audit: current folder could not be read
    /// (permission denied, deleted, unmounted). Shown as
    /// the empty-state label + status instead of the old
    /// indistinguishable "This folder is empty".
    dir_error: Option<String>,
    info_h: i32,
    lasso: Option<((i32, i32), (i32, i32), std::collections::BTreeSet<usize>)>,
    rename: Option<(usize, markhor_appkit::TextEdit)>,
    info_win: Option<x11rb::protocol::xproto::Window>,
    info_path: Option<PathBuf>,
    /// All paths the Get Info window describes (v0.0.31 T6:
    /// >1 for a multi-selection; info_path stays the first).
    info_paths: Vec<PathBuf>,
    status: String,
    dragging_iconsize: bool,
    removable: Vec<(String, PathBuf)>,
    /// Exec lines for the current Open With submenu, in menu
    /// order (item I2).
    open_with: Vec<markhor_core::apps::AppEntry>,
    // v0.0.17 F1 state.
    selection: std::collections::BTreeSet<usize>,
    anchor: Option<usize>,
    back_stack: Vec<(PathBuf, bool)>,
    fwd_stack: Vec<(PathBuf, bool)>,
    undo_stack: Vec<(String, Undo)>,
    dialog: Option<Dialog>,
    quicklook: Option<usize>,
    /// v0.0.97 Quick Peek text scroll (line units), its
    /// thumb drag, the last-painted max offset (event
    /// handlers clamp against it), and the cached preview
    /// lines: raw keyed by (path, mtime secs, size) and
    /// wrapped keyed by (path, card width).
    ql_scroll: i32,
    ql_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_ql_scroll: std::time::Instant,
    ql_max: i32,
    ql_cache: Option<(PathBuf, i64, u64, Vec<String>)>,
    ql_wrapped: Option<(PathBuf, i32, Vec<String>)>,
    tag_filter: Option<String>,
    search_everywhere: bool,
    group: Option<GroupKey>,
    drag: Option<Drag>,
    progress: Option<Progress>,
    progress_last_draw: std::time::Instant,
    /// Phase 4 background jobs (see JobDone).
    jobs_tx: std::sync::mpsc::Sender<JobDone>,
    jobs_rx: std::sync::mpsc::Receiver<JobDone>,
    info_hits: Vec<Hit>,
    info_apps: Vec<markhor_core::apps::AppEntry>,
    /// v0.0.100 Open With chooser scroll (row units),
    /// its thumb drag, the last-painted list top and
    /// max offset (event handlers clamp against them),
    /// and when it last scrolled (when-scrolling bar).
    info_ow_scroll: i32,
    info_ow_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    info_ow_list_y: i32,
    info_ow_max: i32,
    last_info_ow_scroll: std::time::Instant,
    /// v0.0.102 Get Info (multi) Selected list scroll
    /// (row units), its thumb drag, the last-painted
    /// list top and max offset, and when it last
    /// scrolled (when-scrolling bar).
    info_sel_scroll: i32,
    info_sel_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    info_sel_list_y: i32,
    info_sel_max: i32,
    last_info_sel_scroll: std::time::Instant,
    /// v0.0.110 last logged Get Info (multi) header
    /// geometry, so it logs once per change, not per
    /// repaint.
    info_header_log: String,
    /// v0.0.111 last logged Get Info (single) kind
    /// line geometry, once per change.
    info_kind_log: String,
    /// v0.0.112 last logged Get Info Open With
    /// app-name row geometries, once per change.
    info_ow_name_log: Vec<String>,
    /// v0.0.149 last logged Files text geometry.
    files_text_log: String,
    info_keys_log: String,
    dialog_log: String,
    tabset: TabSet,
    // v0.0.26 smart folders + tab overflow.
    smart: SmartStore,
    /// Name of the smart folder the active tab is showing.
    smart_active: Option<String>,
    /// v0.0.53: last WM_NAME published (title = current folder).
    last_title: String,
    /// Last FILES_TAB_OVERFLOW state printed (draw runs often;
    /// the marker only fires when the overflow shape changes).
    overflow_marker: String,
    menubar: markhor_appkit::appmenu::Menus,
    menubar_json: String,
    // v0.0.21 XDND cross-window drag-and-drop.
    root: Window,
    screen: usize,
    xdnd: xdnd::Atoms,
    /// Incoming drag hovering this window (target side).
    xdnd_hover: Option<XHover>,
    /// Drop received, waiting for the SelectionNotify that
    /// carries the payload (bounded by a deadline).
    xdnd_pending: Option<XPending>,
    /// Outgoing selection payload while we own XdndSelection
    /// (during a source drag and until Finished/timeout).
    xdnd_offer: Option<XOffer>,
    /// Drop sent to an external target, waiting for
    /// XdndFinished (bounded by a deadline).
    xdnd_await: Option<XAwait>,
    /// Override-redirect drag ghost window, while dragging.
    ghost: Option<GhostWin>,
    /// R7: the in-flight transfer is a clipboard paste (not
    /// an intra-window drag), so a completed cut consumes
    /// the clipboard. Set by paste_into, cleared by
    /// finish_transfer.
    paste_consumes_clip: bool,
    /// R7 paste-probe cache: (owner window, available,
    /// probed-at). publish_menus runs on selection change;
    /// a hung clipboard owner must not stall it 400 ms
    /// per click.
    paste_probe: std::cell::Cell<(u32, bool, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum GroupKey { Kind, Date }
impl GroupKey {
    fn name(self) -> &'static str { match self { GroupKey::Kind => "kind", GroupKey::Date => "date" } }
}

/// Folder tabs (Minder-style). Per-tab state: folder path (or
/// the Trash place), view mode, sort key + direction, grouping,
/// search text/scope, tag filter, selection (by path, so it
/// survives the refresh on switch), scroll offset and the
/// back/forward history stacks. NOT per-tab (shared, as in
/// Minder): sidebar width, icon size, favourites/tags, the file
/// clipboard and the undo stack. Rename/dialog/Quick Peek are
/// transient and never carried across a tab switch.
///
/// The live `Files` fields always mirror the ACTIVE tab;
/// inactive tabs are snapshots in the TabSet. capture/apply
/// (below) move state between the two, so every existing
/// navigation/view/search path automatically operates on the
/// active tab only.
#[derive(Clone, Debug, PartialEq)]
struct TabState {
    dir: PathBuf,
    in_trash: bool,
    view: FilesView,
    sort: SortKey,
    sort_asc: bool,
    group: Option<GroupKey>,
    search_text: String,
    search_recursive: bool,
    search_everywhere: bool,
    tag_filter: Option<String>,
    /// Smart folder this tab shows, by name (v0.0.26). The
    /// live search fields are re-derived from its definition
    /// whenever the tab is applied.
    smart: Option<String>,
    selected_paths: Vec<PathBuf>,
    primary_path: Option<PathBuf>,
    scroll: i32,
    scroll_target: i32,
    back_stack: Vec<(PathBuf, bool)>,
    fwd_stack: Vec<(PathBuf, bool)>,
}

impl TabState {
    fn new(dir: PathBuf, view: FilesView, sort: SortKey, sort_asc: bool, group: Option<GroupKey>) -> Self {
        TabState {
            dir,
            in_trash: false,
            view,
            sort,
            sort_asc,
            group,
            search_text: String::new(),
            search_recursive: true,
            search_everywhere: false,
            tag_filter: None,
            smart: None,
            selected_paths: Vec::new(),
            primary_path: None,
            scroll: 0,
            scroll_target: 0,
            back_stack: Vec::new(),
            fwd_stack: Vec::new(),
        }
    }
    /// Tab label: the folder name ("Trash" for the Trash tab,
    /// "/" for the filesystem root).
    fn label(&self) -> String {
        if let Some(name) = &self.smart {
            name.clone()
        } else if self.in_trash {
            TRASH_PLACE.to_string()
        } else {
            display_name(&self.dir)
        }
    }
    fn display_path(&self) -> String {
        if let Some(name) = &self.smart {
            format!("smart://{}", name)
        } else if self.in_trash {
            "trash://".to_string()
        } else {
            self.dir.to_string_lossy().to_string()
        }
    }
}

/// The ordered tab list + active index. Pure logic (no X), so
/// the open/close/switch/cycle and persistence round-trip are
/// unit-tested. Invariant: never empty, active always in range.
#[derive(Clone, Debug, PartialEq)]
struct TabSet {
    tabs: Vec<TabState>,
    active: usize,
}

impl TabSet {
    fn new(first: TabState) -> Self {
        TabSet { tabs: vec![first], active: 0 }
    }
    fn active_state(&self) -> &TabState {
        &self.tabs[self.active]
    }
    /// Insert after the active tab and make it active (Minder
    /// opens a new tab next to the current one).
    fn insert_after_active(&mut self, state: TabState) -> usize {
        let idx = self.active + 1;
        self.tabs.insert(idx, state);
        self.active = idx;
        idx
    }
    /// Close tab `idx`. Returns the new active index, or None
    /// for a no-op (out of range, or the last remaining tab --
    /// closing it keeps the window open with one tab rather
    /// than closing the window as Minder would).
    fn close(&mut self, idx: usize) -> Option<usize> {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return None;
        }
        self.tabs.remove(idx);
        if idx < self.active {
            self.active -= 1;
        } else if idx == self.active {
            self.active = idx.min(self.tabs.len() - 1);
        }
        Some(self.active)
    }
    /// Switch to `idx`; true only when the active tab changed.
    fn switch(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() || idx == self.active {
            return false;
        }
        self.active = idx;
        true
    }
    fn cycle_target(&self, delta: i32) -> usize {
        (self.active as i32 + delta).rem_euclid(self.tabs.len() as i32) as usize
    }
    /// Persisted form: flat parallel arrays in files-ui.toml
    /// (the schema markhor-core's write_toml_json supports), so the
    /// open tabs are assertable on disk. Search/tag/selection/
    /// scroll/history are session-only and not persisted.
    fn ui_json(&self) -> serde_json::Value {
        serde_json::json!({
            "tabs": self.tabs.iter().map(|t| t.dir.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "tab_trash": self.tabs.iter().map(|t| t.in_trash).collect::<Vec<_>>(),
            "tab_views": self.tabs.iter().map(|t| t.view.name()).collect::<Vec<_>>(),
            "tab_sorts": self.tabs.iter().map(|t| t.sort.name()).collect::<Vec<_>>(),
            "tab_sort_asc": self.tabs.iter().map(|t| t.sort_asc).collect::<Vec<_>>(),
            "tab_groups": self.tabs.iter().map(|t| t.group.map(|g| g.name()).unwrap_or("none")).collect::<Vec<_>>(),
            "tab_smart": self.tabs.iter().map(|t| t.smart.clone().unwrap_or_default()).collect::<Vec<_>>(),
            "active_tab": self.active,
        })
    }
    /// Restore from files-ui.toml. Tabs whose folder no longer
    /// exists (per `valid`) are dropped; None when nothing
    /// usable was persisted (caller falls back to one tab).
    fn from_ui(ui: &serde_json::Value, valid: &dyn Fn(&Path, bool) -> bool) -> Option<TabSet> {
        let paths = ui.get("tabs")?.as_array()?;
        let get_strs = |key: &str| -> Vec<String> {
            ui.get(key)
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default()
        };
        let get_bools = |key: &str| -> Vec<bool> {
            ui.get(key)
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|v| v.as_bool().unwrap_or(false)).collect())
                .unwrap_or_default()
        };
        let (trash, views, sorts, ascs, groups, smarts) = (
            get_bools("tab_trash"),
            get_strs("tab_views"),
            get_strs("tab_sorts"),
            get_bools("tab_sort_asc"),
            get_strs("tab_groups"),
            get_strs("tab_smart"),
        );
        let want_active = ui.get("active_tab").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let mut tabs = Vec::new();
        let mut active = 0usize;
        for (i, p) in paths.iter().enumerate() {
            let Some(path) = p.as_str() else { continue };
            let in_trash = trash.get(i).copied().unwrap_or(false);
            let dir = PathBuf::from(path);
            if !valid(&dir, in_trash) {
                continue;
            }
            if i <= want_active {
                // Land on the wanted tab, or the nearest kept
                // tab at/before its old position if it dropped.
                active = tabs.len();
            }
            let mut state = TabState::new(
                dir,
                FilesView::from_name(views.get(i).map(|s| s.as_str()).unwrap_or("icon")),
                SortKey::from_name(sorts.get(i).map(|s| s.as_str()).unwrap_or("name")),
                ascs.get(i).copied().unwrap_or(true),
                match groups.get(i).map(|s| s.as_str()) {
                    Some("kind") => Some(GroupKey::Kind),
                    Some("date") => Some(GroupKey::Date),
                    _ => None,
                },
            );
            state.in_trash = in_trash;
            state.smart = smarts.get(i).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            if state.smart.is_some() {
                state.in_trash = false;
            }
            tabs.push(state);
        }
        if tabs.is_empty() {
            None
        } else {
            let active = active.min(tabs.len() - 1);
            Some(TabSet { tabs, active })
        }
    }
}

/// Tab bar strip top edge. Fixed in both normal and Trash
/// modes (below the two toolbar rows, which end at y=74) so
/// tab click targets never move when switching tabs. Strip
/// height is spacing_xl + spacing_xs (28 at default metrics);
/// content starts one spacing_xs below it (y=112 default,
/// was 88 normal / 52 Trash before tabs).
const TAB_BAR_Y: i32 = 80;

/// Width of one tab pill: share the available width evenly,
/// capped like Minder's (labels truncate past the cap).
fn tab_width(avail: i32, count: usize) -> i32 {
    if count == 0 {
        0
    } else {
        (avail / count as i32).clamp(1, 220)
    }
}

/// Tab-bar layout with overflow (v0.0.26). `avail` is the full
/// strip width available for pills + the + button (+ the
/// overflow button when needed) and gaps. Pills share the
/// width evenly (capped at 220 as before) but never shrink
/// below `min_w` (the caller derives it from spacing tokens:
/// spacing_xl * 5 = 120 at default metrics); past that, only
/// a window of tabs containing the active one is shown and
/// the rest go behind the overflow (\u{00bb}) menu. Returns
/// (visible tab indices in order, pill width, hidden indices).
fn tab_layout(avail: i32, count: usize, active: usize, min_w: i32, gap: i32, plus_w: i32) -> (Vec<usize>, i32, Vec<usize>) {
    if count == 0 {
        return (Vec::new(), 0, Vec::new());
    }
    let active = active.min(count - 1);
    let gaps = gap * (count as i32 - 1).max(0);
    let all_w = tab_width(avail - plus_w - gap - gaps, count);
    if all_w >= min_w {
        return ((0..count).collect(), all_w, Vec::new());
    }
    // Overflow: reserve the overflow button (same width as +).
    let overflow_w = plus_w;
    let mut visible = 1usize;
    while visible < count {
        let next = visible + 1;
        let need = next as i32 * min_w + gap * (next as i32 - 1) + gap + plus_w + gap + overflow_w;
        if need > avail {
            break;
        }
        visible = next;
    }
    // Window containing the active tab, anchored so the active
    // tab is the last visible one when it sits past the first
    // window (switching via the overflow menu brings it in).
    let start = if active < visible {
        0
    } else {
        (active + 1 - visible).min(count - visible)
    };
    let vis: Vec<usize> = (start..start + visible).collect();
    let hidden: Vec<usize> = (0..count).filter(|i| !vis.contains(i)).collect();
    let pill_avail = avail - plus_w - gap - overflow_w - gap - gap * (visible as i32 - 1).max(0);
    let pill_w = tab_width(pill_avail, visible).max(1);
    (vis, pill_w, hidden)
}

/// Intra-window drag modifier semantics (unchanged since the
/// first drag implementation, and what drop-onto-tab uses):
/// plain drop MOVES, Alt/Option copies. Cross-window XDND is
/// the opposite default (copy; Ctrl/Super proposes move).
fn intra_drop_copy(state: u16) -> bool {
    state & 8 != 0
}

/// What dropping dragged items onto a tab pill should do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TabDrop {
    Transfer { copy: bool },
    Trash,
    RefuseSmart,
    RefuseMissing,
    RefuseTrashSource,
}

/// Hover-spring decision (v0.0.27), pure for tests: given
/// the armed tab + how long it has been hovered, the tab
/// under the pointer now, the active tab and the token
/// delay, decide to keep waiting, (re)arm, or switch.
/// Hovering the active tab or no tab disarms; moving to a
/// different inactive tab re-arms from zero.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spring {
    Wait,
    Arm(usize),
    Switch(usize),
    Disarm,
}

fn spring_step(armed: Option<usize>, elapsed_ms: u64, hovered: Option<usize>, active: usize, delay_ms: u64) -> Spring {
    match hovered {
        Some(idx) if idx != active => {
            if armed == Some(idx) {
                if elapsed_ms >= delay_ms {
                    Spring::Switch(idx)
                } else {
                    Spring::Wait
                }
            } else if delay_ms == 0 {
                Spring::Switch(idx)
            } else {
                Spring::Arm(idx)
            }
        }
        _ => {
            if armed.is_some() {
                Spring::Disarm
            } else {
                Spring::Wait
            }
        }
    }
}

/// Spring-loaded folder decision, pure for tests: same shape
/// as spring_step but keyed by folder path. Hovering the
/// folder you are already in, a dragged item itself, or
/// nothing disarms.
#[derive(Clone, Debug, PartialEq)]
enum FolderSpring {
    Wait,
    Arm(PathBuf),
    Open(PathBuf),
    Disarm,
}

fn folder_spring_step(
    armed: Option<&Path>,
    elapsed_ms: u64,
    hovered: Option<&Path>,
    current: &Path,
    dragged: &[PathBuf],
    delay_ms: u64,
) -> FolderSpring {
    match hovered {
        Some(path) if path != current && !dragged.iter().any(|d| d == path) => {
            if armed == Some(path) {
                if elapsed_ms >= delay_ms {
                    FolderSpring::Open(path.to_path_buf())
                } else {
                    FolderSpring::Wait
                }
            } else if delay_ms == 0 {
                FolderSpring::Open(path.to_path_buf())
            } else {
                FolderSpring::Arm(path.to_path_buf())
            }
        }
        _ => {
            if armed.is_some() {
                FolderSpring::Disarm
            } else {
                FolderSpring::Wait
            }
        }
    }
}

/// The folder a drag target action points at, for
/// spring-loading: entry rows, column entries and sidebar
/// favourites. Places (labelled) and Trash never spring.
fn spring_folder_target(action: &str, entries: &[Entry]) -> Option<PathBuf> {
    if let Some(idx) = action.strip_prefix("entry:").and_then(|v| v.parse::<usize>().ok()) {
        return entries.get(idx).filter(|e| e.is_dir).map(|e| e.path.clone());
    }
    if let Some(path) = action.strip_prefix("favgo:") {
        let path = PathBuf::from(path);
        if path.is_dir() {
            return Some(path);
        }
        return None;
    }
    column_folder_target(action, entries)
}

fn tab_drop_decision(tab: &TabState, copy: bool, source_in_trash: bool) -> TabDrop {
    if tab.smart.is_some() {
        TabDrop::RefuseSmart
    } else if tab.in_trash {
        if source_in_trash {
            TabDrop::RefuseTrashSource
        } else {
            TabDrop::Trash
        }
    } else if tab.dir.is_dir() {
        TabDrop::Transfer { copy }
    } else {
        TabDrop::RefuseMissing
    }
}

enum Undo {
    Rename { from: PathBuf, to: PathBuf },
    Trash { items: Vec<(String, PathBuf)> },
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    Created { paths: Vec<PathBuf> },
    Restore { items: Vec<(String, PathBuf)> },
}

#[derive(Clone, Copy, PartialEq)]
// GoTo kept for the dialog renderer; entry points now use
// the inline path bar (owner #15).
#[allow(dead_code)]
enum PromptKind { GoTo, Connect, NewTag }

enum Dialog {
    Confirm { title: String, body: String, action: String },
    Prompt { kind: PromptKind, edit: markhor_appkit::TextEdit, error: String },
    /// Create/edit a smart folder: name, query, scope folder
    /// (blank = Everywhere), tag (blank = none). Tab cycles
    /// the fields, Enter saves, Esc cancels.
    Smart { idx: Option<usize>, fields: Vec<markhor_appkit::TextEdit>, focus: usize, error: String },
    /// Read-only reference sheet (Keyboard Shortcuts): rows in
    /// two columns with one Done button — not a delete confirm.
    Info { title: String, rows: Vec<(String, String)> },
}

/// Column-view entry hit actions: `colentry:<idx>` for the
/// final column (indices into `entries`), `colpath:<path>`
/// for ancestor columns (their entries are not in `entries`).
fn is_column_entry_action(action: &str) -> bool {
    action.starts_with("colentry:") || action.starts_with("colpath:")
}

/// A plain column click (no Cmd/Ctrl/Super, no Shift) keeps
/// its old meaning — navigate into a folder, select a file in
/// its parent — but deferred to button release so a
/// press+move can become a drag instead. Modifier clicks are
/// selection-only and never navigate.
fn column_pending_click(action: &str, state: u16) -> Option<String> {
    let cmd = state & 4 != 0 || state & 64 != 0;
    let shift = state & 1 != 0;
    if cmd || shift {
        None
    } else {
        Some(action.to_string())
    }
}

/// The folder a column entry points at, when it is one:
/// the drop destination for that entry in either column kind.
fn column_folder_target(action: &str, entries: &[Entry]) -> Option<PathBuf> {
    if let Some(idx) = action.strip_prefix("colentry:").and_then(|v| v.parse::<usize>().ok()) {
        return entries.get(idx).filter(|e| e.is_dir).map(|e| e.path.clone());
    }
    if let Some(path) = action.strip_prefix("colpath:") {
        let path = PathBuf::from(path);
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

struct Drag {
    start: (i32, i32),
    cur: (i32, i32),
    active: bool,
    paths: Vec<PathBuf>,
    target: Option<(i32, i32, i32, i32, String)>,
    /// Press began on a column-view entry (marker + the
    /// column-specific drop-target rules).
    column: bool,
    /// Column click deferred to release: run this action on a
    /// plain click that never became an active drag.
    pending_click: Option<String>,
    /// Plain press inside a multi-selection: collapse to this
    /// item on release if the press never became a drag.
    pending_single: Option<usize>,
    /// Pointer position in root coordinates (XDND speaks root
    /// coords; `cur` stays window-local for intra-window hits).
    root_cur: (i32, i32),
    /// Pointer+keyboard grab held (taken when the drag goes
    /// active so motion/release/Esc are tracked anywhere).
    grabbed: bool,
    /// v0.0.27 hover-spring: inactive tab currently hovered
    /// and since when (spring_tab_delay_ms token), plus
    /// whether this drag has already sprung a tab switch
    /// (then the content area is a drop target for the
    /// now-active tab's folder, Minder-style).
    spring: Option<(usize, std::time::Instant)>,
    sprung: bool,
    /// Mac-resemblance batch 2: spring-loaded folder — the
    /// folder entry/sidebar place currently hovered during
    /// this drag and since when. After the spring delay the
    /// window navigates into it and the drag continues, so a
    /// file can be carried through nested folders (Finder).
    spring_folder: Option<(PathBuf, std::time::Instant)>,
    /// External XDND target currently hovered, if any. None
    /// means the pointer is over our own window (intra-window
    /// semantics) or over no aware window at all.
    source: Option<XSource>,
}

/// Source-side XDND state for the external window under the
/// pointer during a drag.
struct XSource {
    target: Window,
    version: u32,
    /// Last proposed action (from the modifier state).
    proposed: XAction,
    /// Action the target negotiated in its last XdndStatus
    /// (the proposal until a status arrives).
    negotiated: XAction,
    /// None = no XdndStatus received for this target yet.
    accepted: Option<bool>,
    last_sent: std::time::Instant,
    last_root: (i32, i32),
}

/// Target-side XDND hover state (an external drag over us).
struct XHover {
    source: Window,
    version: u32,
    types: Vec<Atom>,
    dest: Option<PathBuf>,
    rect: Option<(i32, i32, i32, i32)>,
    action: XAction,
    accept: bool,
    /// Why a drop would be refused, for the status line.
    reason: &'static str,
}

/// A drop whose payload conversion is in flight.
struct XPending {
    source: Window,
    version: u32,
    action: XAction,
    dest: PathBuf,
    /// The offered type we asked the source to convert to.
    chosen: Atom,
    deadline: std::time::Instant,
    /// v0.0.35 INCR receiver once the source answers with an
    /// INCR property instead of the whole payload at once.
    incr: Option<xdnd::IncrReceiver>,
    /// Property the payload/chunks arrive on.
    prop: Atom,
}

/// What we serve on XdndSelection while dragging.
struct XOffer {
    paths: Vec<PathBuf>,
    /// gnome-copied-files "cut" vs "copy" first line; tracks
    /// the currently proposed action.
    cut: bool,
    /// v0.0.35 in-flight INCR send: (requestor, property,
    /// target type, chunk sender). Advanced on each
    /// PropertyNotify delete of the requestor's property.
    incr_send: Option<(Window, Atom, Atom, xdnd::IncrSender)>,
}

/// A drop we sent, awaiting XdndFinished.
struct XAwait {
    target: Window,
    version: u32,
    negotiated: XAction,
    paths: Vec<PathBuf>,
    deadline: std::time::Instant,
}

struct GhostWin {
    win: Window,
    w: i32,
    h: i32,
    /// Copy badge currently painted (repaint on change).
    copy: bool,
}

struct Progress {
    label: String,
    done: std::sync::Arc<std::sync::atomic::AtomicU64>,
    total: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<(usize, Vec<(PathBuf, PathBuf)>, bool)>,
    cut: bool,
    dest: PathBuf,
}

#[derive(Clone)]
struct Hit {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    action: String,
}

/// v0.0.39 scene row bands: one node per visible icon-grid
/// row / list row / group header. `y_abs` is the unscrolled
/// window y; the node bounds move with scroll while the
/// cached raster (and its relative hits) stay valid.
#[derive(Clone)]
enum RowKind {
    Icon(Vec<(usize, i32)>),
    List(usize),
    Header(String, bool),
}

#[derive(Clone)]
struct RowBand {
    id: u64,
    y_abs: i32,
    h: i32,
    kind: RowKind,
}

/// v0.0.42 column/gallery content nodes: one node per
/// column, and gallery preview / metadata / one node per
/// filmstrip item, replacing the single content node those
/// views kept in v0.0.39. A selection change repaints the
/// affected column (or gallery preview+meta+the two
/// filmstrip items whose selection ring moved), not the
/// whole content area.
#[derive(Clone)]
enum ContentKind {
    Column {
        selected_in_column: Option<PathBuf>,
        is_final: bool,
        entries: Vec<Entry>,
        start: usize,
        visible_rows: usize,
        x: i32,
        top: i32,
        bottom: i32,
        col_w: i32,
        separator: bool,
    },
    GalleryPreview { selected: usize, x: i32, y: i32, w: i32, h: i32 },
    GalleryMeta { selected: usize, x: i32, y: i32, w: i32 },
    GalleryItem { entry_idx: usize, x: i32, y: i32, w: i32, h: i32 },
}

#[derive(Clone)]
struct ContentNode {
    id: u64,
    bounds: markhor_render::scene::Bounds,
    kind: ContentKind,
}

#[derive(Clone, Default)]
struct FilesLayout {
    rows: Vec<RowBand>,
    content_nodes: Vec<ContentNode>,
    cell_w: i32,
    cell_h: i32,
    gx0: i32,
    clip: (i32, i32, i32, i32),
    /// (track_x, track_y, track_h, thumb_y, thumb_h)
    sb: Option<(i32, i32, i32, i32, i32)>,
}

fn fill_rect(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64, c: Rgba) {
    markhor_render::set(ctx, c);
    ctx.rectangle(x, y, w, h);
    let _ = ctx.fill();
}

/// R67: human display name for a folder — the home
/// directory is "Home", never its raw basename
/// (screenshot: title/tab/breadcrumb/search all showed
/// the capture-home temp name; a real home showed the
/// bare username with no context).
fn display_name(path: &std::path::Path) -> String {
    if path == home() {
        return "Home".to_string();
    }
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn home() -> PathBuf {
    // R14: guarded home (absolute $HOME only) — the raw read
    // made Places point at "/" when HOME was unset and at a
    // cwd-relative path when it was relative.
    markhor_core::home_dir()
}

/// Terminal candidates for Files' open-terminal-here, in order:
/// markhor-terminal (split-capable, styled) with the folder as its
/// working directory, then plain emulators as fallback.
fn terminal_here_candidates(dir: &std::path::Path) -> Vec<(String, Vec<String>)> {
    let wd = format!("--working-directory={}", dir.to_string_lossy());
    vec![
        ("markhor-terminal".into(), vec![wd.clone()]),
        ("xfce4-terminal".into(), vec![wd]),
        ("xterm".into(), vec![]),
    ]
}

fn trash_dirs() -> (PathBuf, PathBuf) {
    // R14: shared freedesktop location (XDG_DATA_HOME honoured),
    // same one the Dock empties — Minder and Dock used to keep
    // separate Trash folders for XDG_DATA_HOME users.
    let base = markhor_core::trash_dir();
    (base.join("files"), base.join("info"))
}

fn now_stamp() -> String {
    // ISO-like local stamp for .trashinfo, in-process
    // (R14: was a `date` fork per trashed file).
    match markhor_core::local_time_parts() {
        Some(p) => format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
                           p.y, p.m, p.d, p.h, p.mi, p.s),
        None => "1970-01-01T00:00:00".into(),
    }
}

/// Freedesktop .trashinfo Path= encoding: percent-encode
/// everything except unreserved bytes and '/'. R14: only %
/// and newline were encoded, so a file with a space trashed
/// by another desktop (gio writes %20) restored to a literal
/// "%20" path here, and vice versa.
fn trash_path_encode(path: &Path) -> String {
    let mut out = String::new();
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9'
            | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn trash_path_decode(s: &str) -> PathBuf {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// Move src to dst, falling back to copy+delete across
/// filesystems (R14: rename-only trash/restore failed with
/// EXDEV for anything on a USB stick / second disk — the
/// file simply could not be trashed or put back). The
/// source is removed only after a complete copy; a failed
/// copy leaves no partial destination.
fn move_path(src: &Path, dst: &Path) -> Result<(), String> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_recursive(src, dst).map_err(|e| {
        if dst.is_dir() && !dst.is_symlink() {
            let _ = std::fs::remove_dir_all(dst);
        } else {
            let _ = std::fs::remove_file(dst);
        }
        e.to_string()
    })?;
    let removed = if src.is_dir() && !src.is_symlink() {
        std::fs::remove_dir_all(src)
    } else {
        std::fs::remove_file(src)
    };
    removed.map_err(|e| e.to_string())
}

fn trash_file(path: &Path) -> Result<String, String> {
    let (files, info) = trash_dirs();
    std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&info).map_err(|e| e.to_string())?;
    let name = path.file_name().ok_or("bad name")?.to_string_lossy().to_string();
    // Unique name inside Trash: free in BOTH files/ and
    // info/ (R14: an orphan .trashinfo from an earlier
    // failure was silently overwritten, and a dangling
    // symlink in files/ counted as free).
    let mut candidate = name.clone();
    let mut n = 1;
    while std::fs::symlink_metadata(files.join(&candidate)).is_ok()
        || std::fs::symlink_metadata(info.join(format!("{}.trashinfo", candidate))).is_ok()
    {
        n += 1;
        candidate = format!("{}.{}", name, n);
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let info_path = info.join(format!("{}.trashinfo", candidate));
    let info_text = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        trash_path_encode(&abs),
        now_stamp()
    );
    std::fs::write(&info_path, info_text).map_err(|e| e.to_string())?;
    // R14: a failed move must not leave an orphan
    // .trashinfo claiming a file that is not in Trash.
    if let Err(e) = move_path(path, &files.join(&candidate)) {
        let _ = std::fs::remove_file(&info_path);
        return Err(e);
    }
    Ok(candidate)
}

fn trash_original(trash_name: &str) -> Option<PathBuf> {
    let (_, info) = trash_dirs();
    let text = std::fs::read_to_string(info.join(format!("{}.trashinfo", trash_name))).ok()?;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            return Some(trash_path_decode(p));
        }
    }
    None
}

fn restore_file(trash_name: &str) -> Result<PathBuf, String> {
    let (files, info) = trash_dirs();
    let original = trash_original(trash_name).ok_or("no trashinfo")?;
    // R14: symlink_metadata — restoring onto a dangling
    // symlink at the original path silently replaced it.
    if std::fs::symlink_metadata(&original).is_ok() {
        return Err("original location already exists".into());
    }
    if let Some(parent) = original.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    move_path(&files.join(trash_name), &original)?;
    let _ = std::fs::remove_file(info.join(format!("{}.trashinfo", trash_name)));
    Ok(original)
}

impl Files {
    fn places(&self) -> Vec<(String, PathBuf)> {
        let h = home();
        let mut v = vec![
            ("Home".to_string(), h.clone()),
            ("Desktop".to_string(), h.join("Desktop")),
            ("Documents".to_string(), h.join("Documents")),
            ("Downloads".to_string(), h.join("Downloads")),
            ("Pictures".to_string(), h.join("Pictures")),
            ("Music".to_string(), h.join("Music")),
        ];
        v.push((TRASH_PLACE.to_string(), trash_dirs().0));
        v
    }

    fn navigate(&mut self, dir: PathBuf, in_trash: bool) {
        self.dir = dir;
        self.in_trash = in_trash;
        self.clear_selection();
        self.quicklook = None;
        self.refresh();
        println!(
            "FILES_NAV path={} items={}",
            if in_trash { "trash://".to_string() } else { self.dir.to_string_lossy().to_string() },
            self.entries.len()
        );
        // The active tab's folder changed: persist the tab set.
        self.save_ui();
        self.draw();
    }

    // ---- folder tabs ----

    /// Snapshot the live fields into the active tab.
    fn capture_active_tab(&mut self) {
        let idx = self.tabset.active;
        self.tabset.tabs[idx] = TabState {
            dir: self.dir.clone(),
            in_trash: self.in_trash,
            view: self.view,
            sort: self.sort,
            sort_asc: self.sort_asc,
            group: self.group,
            search_text: self.search_text.clone(),
            search_recursive: self.search_recursive,
            search_everywhere: self.search_everywhere,
            tag_filter: self.tag_filter.clone(),
            smart: self.smart_active.clone(),
            selected_paths: self.selected_paths(),
            primary_path: self.selected_path(),
            scroll: self.scroll,
            scroll_target: self.scroll_target,
            back_stack: self.back_stack.clone(),
            fwd_stack: self.fwd_stack.clone(),
        };
    }

    /// Make the live fields mirror the active tab snapshot and
    /// re-read its folder (selection restored by path, scroll
    /// restored after refresh resets it).
    fn apply_active_tab(&mut self) {
        let state = self.tabset.active_state().clone();
        self.dir = state.dir.clone();
        self.in_trash = state.in_trash;
        self.view = state.view;
        self.sort = state.sort;
        self.sort_asc = state.sort_asc;
        self.group = state.group;
        self.search_text = state.search_text.clone();
        self.search_cursor = self.search_text.len(); // R21: byte cursor (edit_line), not char count
        self.search_focus = false;
        self.search_recursive = state.search_recursive;
        self.search_everywhere = state.search_everywhere;
        self.tag_filter = state.tag_filter.clone();
        self.smart_active = state.smart.clone();
        // A smart tab re-derives its live search from the
        // definition, so edits (and a fresh launch, where the
        // search text is not persisted) always show current
        // results. A definition that vanished degrades to a
        // plain folder tab.
        if let Some(name) = &state.smart {
            match self.smart.find(name).map(|i| self.smart.folders[i].clone()) {
                Some(def) => {
                    self.dir = def.base();
                    self.in_trash = false;
                    self.search_text = def.query.clone();
                    self.search_recursive = true;
                    self.search_everywhere = def.everywhere;
                    self.tag_filter = def.tag.clone();
                }
                None => {
                    self.smart_active = None;
                }
            }
        }
        self.back_stack = state.back_stack.clone();
        self.fwd_stack = state.fwd_stack.clone();
        self.rename = None;
        self.quicklook = None;
        self.dialog = None;
        self.focused = None;
        self.clear_selection();
        self.refresh();
        self.selection = state
            .selected_paths
            .iter()
            .filter_map(|p| self.entries.iter().position(|e| &e.path == p))
            .collect();
        self.selected = state
            .primary_path
            .as_ref()
            .and_then(|p| self.entries.iter().position(|e| &e.path == p))
            .or_else(|| self.selection.iter().next().copied());
        self.anchor = self.selected;
        self.scroll = state.scroll;
        self.scroll_target = state.scroll_target;
        if !self.in_trash && !self.dir.is_dir() {
            self.set_status(format!("{} no longer exists", self.dir.to_string_lossy()));
        }
    }

    /// New tab next to the active one, showing the same folder
    /// with the same view/sort/group but fresh search, tag
    /// filter, selection, scroll and history.
    fn new_tab(&mut self) {
        if self.rename.is_some() {
            self.rename_commit();
        }
        self.capture_active_tab();
        let cur = self.tabset.active_state().clone();
        let mut state = TabState::new(cur.dir.clone(), cur.view, cur.sort, cur.sort_asc, cur.group);
        state.in_trash = cur.in_trash && cur.smart.is_none();
        let idx = self.tabset.insert_after_active(state);
        self.apply_active_tab();
        println!(
            "FILES_TAB_NEW count={} index={} path={}",
            self.tabset.tabs.len(),
            idx,
            self.tabset.active_state().display_path()
        );
        self.save_ui();
        self.draw();
    }

    fn switch_tab(&mut self, idx: usize) {
        if idx >= self.tabset.tabs.len() || idx == self.tabset.active {
            return;
        }
        if self.rename.is_some() {
            self.rename_commit();
        }
        self.capture_active_tab();
        self.tabset.switch(idx);
        self.apply_active_tab();
        println!(
            "FILES_TAB_SWITCH index={} count={} path={}",
            self.tabset.active,
            self.tabset.tabs.len(),
            self.tabset.active_state().display_path()
        );
        self.save_ui();
        self.draw();
    }

    fn cycle_tab(&mut self, delta: i32) {
        let target = self.tabset.cycle_target(delta);
        self.switch_tab(target);
    }

    /// Close tab `idx` (the active tab when None). Closing the
    /// last tab is a no-op: the window stays open with one tab.
    fn close_tab(&mut self, idx: Option<usize>) {
        let idx = idx.unwrap_or(self.tabset.active);
        if self.tabset.tabs.len() <= 1 || idx >= self.tabset.tabs.len() {
            println!(
                "FILES_TAB_CLOSE count={} index={} active={} path={} noop=1",
                self.tabset.tabs.len(),
                idx,
                self.tabset.active,
                self.tabset.active_state().display_path()
            );
            self.draw();
            return;
        }
        let was_active = idx == self.tabset.active;
        if was_active && self.rename.is_some() {
            self.rename_commit();
        }
        self.capture_active_tab();
        self.tabset.close(idx);
        if was_active {
            self.apply_active_tab();
        } else {
            self.focused = None;
        }
        println!(
            "FILES_TAB_CLOSE count={} index={} active={} path={}",
            self.tabset.tabs.len(),
            idx,
            self.tabset.active,
            self.tabset.active_state().display_path()
        );
        self.save_ui();
        self.draw();
    }

    // ---- smart folders (v0.0.26) ----

    /// Show smart folder `idx` in the active tab: the scope
    /// folder becomes the tab's folder and the saved query/tag
    /// run through the ordinary recursive-search refresh, so
    /// results are always live (recomputed on every refresh).
    fn open_smart(&mut self, idx: usize) {
        let Some(def) = self.smart.folders.get(idx).cloned() else { return };
        if self.smart_active.as_deref() != Some(def.name.as_str()) {
            self.back_stack.push((self.dir.clone(), self.in_trash));
            self.fwd_stack.clear();
        }
        self.dir = def.base();
        self.in_trash = false;
        self.search_text = def.query.clone();
        self.search_cursor = self.search_text.len(); // R21: byte cursor (edit_line), not char count
        self.search_focus = false;
        self.search_recursive = true;
        self.search_everywhere = def.everywhere;
        self.tag_filter = def.tag.clone();
        self.smart_active = Some(def.name.clone());
        self.clear_selection();
        self.quicklook = None;
        self.refresh();
        println!(
            "FILES_SMART_OPEN name={} q={} scope={} everywhere={} tag={} results={}",
            def.name,
            def.query,
            def.base().to_string_lossy(),
            def.everywhere,
            def.tag.as_deref().unwrap_or(""),
            self.entries.len()
        );
        self.set_status(format!("Smart folder \u{201c}{}\u{201d}", def.name));
        self.save_ui();
        self.draw();
    }

    /// Open smart folder `idx` in a new tab next to the active.
    fn open_smart_new_tab(&mut self, idx: usize) {
        let Some(def) = self.smart.folders.get(idx).cloned() else { return };
        if self.rename.is_some() {
            self.rename_commit();
        }
        self.capture_active_tab();
        let cur = self.tabset.active_state().clone();
        let mut state = TabState::new(def.base(), cur.view, cur.sort, cur.sort_asc, cur.group);
        state.smart = Some(def.name.clone());
        state.search_text = def.query.clone();
        state.search_recursive = true;
        state.search_everywhere = def.everywhere;
        state.tag_filter = def.tag.clone();
        self.tabset.insert_after_active(state);
        self.apply_active_tab();
        println!(
            "FILES_SMART_OPEN name={} q={} scope={} everywhere={} tag={} results={} new_tab=1 count={}",
            def.name,
            def.query,
            def.base().to_string_lossy(),
            def.everywhere,
            def.tag.as_deref().unwrap_or(""),
            self.entries.len(),
            self.tabset.tabs.len()
        );
        self.save_ui();
        self.draw();
    }

    fn smart_dialog(&mut self, idx: Option<usize>, name: &str, query: &str, scope: &str, tag: &str) {
        let mut name_edit = markhor_appkit::TextEdit::new(name);
        name_edit.select_all();
        self.dialog = Some(Dialog::Smart {
            idx,
            fields: vec![
                name_edit,
                markhor_appkit::TextEdit::new(query),
                markhor_appkit::TextEdit::new(scope),
                markhor_appkit::TextEdit::new(tag),
            ],
            focus: 0,
            error: String::new(),
        });
        println!(
            "FILES_SMART_DIALOG mode={} name={} q={}",
            if idx.is_some() { "edit" } else { "create" },
            name,
            query
        );
        self.draw();
    }

    /// Save the current search as a smart folder (File menu /
    /// context menu / Cmd+Shift+S). Prefills the dialog from
    /// the live search; the name starts selected so typing
    /// replaces the suggested name.
    fn smart_save_current(&mut self) {
        if self.search_text.trim().is_empty() && self.tag_filter.is_none() {
            self.set_status("Type a search first, then save it as a smart folder");
            println!("FILES_SMART_SAVE refused=no-search");
            self.draw();
            return;
        }
        let name = if !self.search_text.trim().is_empty() {
            self.search_text.trim().to_string()
        } else {
            format!("{} tag", self.tag_filter.clone().unwrap_or_default())
        };
        let scope = if self.search_everywhere {
            String::new()
        } else {
            self.dir.to_string_lossy().to_string()
        };
        let query = self.search_text.clone();
        let tag = self.tag_filter.clone().unwrap_or_default();
        self.smart_dialog(None, &name, &query, &scope, &tag);
    }

    /// The sidebar + button: a blank create dialog prefilled
    /// with the current folder as scope.
    fn smart_new(&mut self) {
        let scope = if self.in_trash {
            home().to_string_lossy().to_string()
        } else {
            self.dir.to_string_lossy().to_string()
        };
        self.smart_dialog(None, "", &self.search_text.clone(), &scope, "");
    }

    fn smart_edit(&mut self, idx: usize) {
        let Some(def) = self.smart.folders.get(idx).cloned() else { return };
        let scope = if def.everywhere {
            String::new()
        } else {
            def.scope.to_string_lossy().to_string()
        };
        self.smart_dialog(Some(idx), &def.name, &def.query, &scope, def.tag.as_deref().unwrap_or(""));
    }

    /// Dialog submit for create/edit. On success the definition
    /// persists immediately; a created folder opens at once,
    /// an edited folder re-opens when it is the one on show
    /// (renames follow into every tab that points at it).
    fn smart_dialog_submit(&mut self, idx: Option<usize>, fields: Vec<markhor_appkit::TextEdit>) {
        let text = |i: usize| fields.get(i).map(|f| f.text.trim().to_string()).unwrap_or_default();
        let scope_text = text(2);
        let everywhere = scope_text.is_empty() || scope_text.eq_ignore_ascii_case("everywhere");
        let def = SmartFolder {
            name: text(0),
            query: text(1),
            scope: if everywhere { home() } else { expand_home(&scope_text) },
            everywhere,
            tag: {
                let t = text(3);
                if t.is_empty() { None } else { Some(t) }
            },
        };
        let old_name = idx.and_then(|i| self.smart.folders.get(i)).map(|f| f.name.clone());
        match self.smart.upsert(idx, def.clone()) {
            Ok(saved_idx) => {
                let _ = self.smart.save();
                println!(
                    "FILES_SMART_{} name={} q={} scope={} everywhere={} tag={} count={}",
                    if idx.is_some() { "EDITED" } else { "CREATED" },
                    def.name,
                    def.query,
                    def.base().to_string_lossy(),
                    def.everywhere,
                    def.tag.as_deref().unwrap_or(""),
                    self.smart.folders.len()
                );
                if let Some(old) = &old_name {
                    if *old != def.name {
                        self.capture_active_tab();
                        for tab in self.tabset.tabs.iter_mut() {
                            if tab.smart.as_deref() == Some(old.as_str()) {
                                tab.smart = Some(def.name.clone());
                            }
                        }
                        if self.smart_active.as_deref() == Some(old.as_str()) {
                            self.smart_active = Some(def.name.clone());
                        }
                    }
                }
                let showing = self.smart_active.as_deref() == Some(def.name.as_str());
                if idx.is_none() || showing {
                    self.open_smart(saved_idx);
                } else {
                    self.set_status(format!("Smart folder \u{201c}{}\u{201d} saved", def.name));
                    self.save_ui();
                    self.draw();
                }
            }
            Err(err) => {
                println!("FILES_SMART_SAVE refused={}", err);
                self.dialog = Some(Dialog::Smart { idx, fields, focus: 0, error: err });
                self.draw();
            }
        }
    }

    fn smart_delete_confirmed(&mut self, idx: usize) {
        self.capture_active_tab();
        let Some(def) = self.smart.delete(idx) else { return };
        let _ = self.smart.save();
        for tab in self.tabset.tabs.iter_mut() {
            if tab.smart.as_deref() == Some(def.name.as_str()) {
                tab.smart = None;
            }
        }
        if self.smart_active.as_deref() == Some(def.name.as_str()) {
            // Keep the results on show as a plain search.
            self.smart_active = None;
        }
        println!("FILES_SMART_DELETED name={} count={}", def.name, self.smart.folders.len());
        self.set_status(format!("Smart folder \u{201c}{}\u{201d} deleted", def.name));
        self.refresh();
        self.save_ui();
        self.draw();
    }

    /// Right-click on a sidebar smart-folder row.
    fn open_smart_menu(&mut self, idx: usize, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        let Some(def) = self.smart.folders.get(idx).cloned() else { return };
        self.menu.open(
            &self.conn,
            rx,
            ry,
            vec![
                MenuItem::new("Open", &format!("ctx:smart-open:{}", idx)),
                MenuItem::new("Open in New Tab", &format!("ctx:smart-open-new:{}", idx)),
                MenuItem::separator(),
                MenuItem::new("Edit\u{2026}", &format!("ctx:smart-edit:{}", idx)),
                MenuItem::new("Delete\u{2026}", &format!("ctx:smart-delete:{}", idx)),
            ],
        );
        println!("FILES_MENU_SMART name={} index={}", def.name, idx);
    }

    /// Honest empty-state label for the current view.
    fn empty_label(&self) -> String {
        if let Some(err) = &self.dir_error {
            err.clone()
        } else if self.in_trash {
            "Trash is empty".into()
        } else if let Some(name) = &self.smart_active {
            if self.search_text.is_empty() {
                format!("No items match \u{201c}{}\u{201d}", name)
            } else {
                format!("No items match \u{201c}{}\u{201d} in \u{201c}{}\u{201d}", self.search_text, name)
            }
        } else if self.tag_filter.is_some() {
            "No items with this tag".into()
        } else if self.search_running {
            format!("Searching for \u{201c}{}\u{2026}", self.search_text.trim())
        } else if !self.search_text.is_empty() {
            format!("No items match \u{201c}{}\u{201d}", self.search_text)
        } else {
            "This folder is empty".into()
        }
    }

    /// Pointer-press dispatch (extracted in v0.0.8 so the wheel and
    /// scrollbar branches in the event handler can share it).
    fn act_at(&mut self, x: i32, y: i32) {
        if markhor_appkit::divider_grab(x, self.sidebar_w, &self.theme.metrics) {
            self.dragging_divider = true;
        } else if let Some(hit) = self.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).cloned() {
            self.act(&hit.action.clone());
        }
    }

    // ---- Item I1/I2: clipboard, context menus, Get Info ----

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
    }

    fn selected_path(&self) -> Option<PathBuf> {
        self.selected.and_then(|i| self.entries.get(i)).map(|e| e.path.clone())
    }

    fn paste_here(&mut self) {
        if self.smart_active.is_some() {
            self.set_status("Smart folders are saved searches \u{2014} paste into a folder instead");
            println!("FILES_SMART_REFUSED action=paste");
            self.draw();
            return;
        }
        let dest = self.dir.clone();
        self.paste_into(dest);
    }

    fn duplicate_selected(&mut self) {
        let mut created = Vec::new();
        for src in self.selected_paths() {
            let parent = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.dir.clone());
            let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let target = parent.join(unique_name(&parent, &name));
            if copy_recursive(&src, &target).is_ok() {
                println!("FILES_DUPLICATE {} -> {}", src.to_string_lossy(), target.to_string_lossy());
                created.push(target);
            }
        }
        if !created.is_empty() {
            self.set_status(format!("Duplicated {} item{}", created.len(), if created.len() == 1 { "" } else { "s" }));
            self.push_undo("duplicate", Undo::Created { paths: created });
            self.refresh();
        }
        self.draw();
    }

    fn alias_selected(&mut self) {
        let mut created = Vec::new();
        for src in self.selected_paths() {
            let parent = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.dir.clone());
            let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let target = parent.join(unique_name(&parent, &format!("{} alias", name)));
            if std::os::unix::fs::symlink(&src, &target).is_ok() {
                println!("FILES_ALIAS {} -> {}", target.to_string_lossy(), src.to_string_lossy());
                created.push(target);
            }
        }
        if !created.is_empty() {
            self.set_status("Alias created");
            self.push_undo("make alias", Undo::Created { paths: created });
            self.refresh();
        } else {
            self.set_status("Alias failed");
        }
        self.draw();
    }

    fn compress_selected(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let parent = paths[0].parent().map(|p| p.to_path_buf()).unwrap_or_else(|| self.dir.clone());
        let base = if paths.len() == 1 {
            paths[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Archive".into())
        } else {
            "Archive".to_string()
        };
        let has_zip = markhor_core::which("zip");
        let names: Vec<String> = paths.iter().map(|p| {
            if p.parent() == Some(parent.as_path()) {
                p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            } else {
                p.to_string_lossy().to_string()
            }
        }).collect();
        // Phase 4 §5.3: archive creation is a background job
        // with a deadline; the window stays responsive.
        let out = if has_zip {
            parent.join(unique_name(&parent, &format!("{}.zip", base)))
        } else {
            parent.join(unique_name(&parent, &format!("{}.tar.gz", base)))
        };
        let count = paths.len();
        self.set_status(format!("Compressing {} item{}…", count, if count == 1 { "" } else { "s" }));
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let mut cmd = if has_zip {
                let mut c = std::process::Command::new("zip");
                // R34: member names are bare filenames; one
                // named like an option (-d, --checkpoint-
                // action=exec=... for tar) was parsed as a
                // flag. ./ prefix makes every name a path.
                c.args(["-r", "-q"]).arg(&out)
                    .args(names.iter().map(|n| format!("./{}", n)));
                c
            } else {
                let mut c = std::process::Command::new("tar");
                c.arg("czf").arg(&out)
                    .args(names.iter().map(|n| format!("./{}", n)));
                c
            };
            cmd.current_dir(&parent);
            let ok = run_timed(cmd, 600).map(|o| o.status.success()).unwrap_or(false);
            let _ = tx.send(JobDone::Compress { out, ok, count });
        });
        self.draw();
    }

    fn rename_begin(&mut self, idx: usize) {
        let Some(e) = self.entries.get(idx) else { return };
        let mut edit = markhor_appkit::TextEdit::new(&e.name);
        // Pre-select the stem (macOS Finder selects the name,
        // not the extension). TextEdit indices are CHAR
        // indices — the old byte index overshot on
        // non-ASCII names (r300fix batch3).
        edit.cursor = rename_stem_chars(&e.name);
        edit.anchor = Some(0);
        self.rename = Some((idx, edit));
        println!("FILES_RENAME_BEGIN name={}", e.name);
    }

    fn rename_commit(&mut self) {
        let Some((idx, edit)) = self.rename.take() else { return };
        let Some(e) = self.entries.get(idx).cloned() else { return };
        let new_name = edit.text.trim().to_string();
        if new_name == e.name {
            return;
        }
        // Collision / invalid names are refused with a visible
        // reason — never a silent
        // overwrite (audit S13-017, live data loss) or a
        // silent no-op.
        let target = match rename_target(&e.path, &new_name) {
            Ok(t) => t,
            Err(why) => {
                println!("FILES_RENAME_REFUSED name={} why={}", new_name, why);
                self.set_status(why);
                let _ = edit;
                return;
            }
        };
        match std::fs::rename(&e.path, &target) {
            Ok(()) => {
                println!("FILES_RENAMED {} -> {}", e.name, new_name);
                self.rekey_meta(&e.path, &target);
                self.push_undo("rename", Undo::Rename { from: e.path.clone(), to: target.clone() });
                self.set_status(format!("Renamed to {}", new_name));
                self.refresh();
                if let Some(pos) = self.entries.iter().position(|x| x.path == target) {
                    self.set_single(pos);
                }
            }
            Err(err) => self.set_status(format!("Rename failed: {}", err)),
        }
    }

    fn quick_look(&mut self, idx: usize) {
        let Some(e) = self.entries.get(idx) else { return };
        println!("FILES_QUICKLOOK path={}", e.path.to_string_lossy());
        self.quicklook = Some(idx);
        // v0.0.97: each browsed file starts at the top of
        // its preview; the line cache is keyed by path, so
        // browsing back does not re-read the file.
        self.ql_scroll = 0;
        self.ql_max = 0;
        self.ql_sb_drag = None;
        self.set_single(idx);
        self.draw();
    }

    fn sidebar_counts(&self) -> SidebarCounts {
        SidebarCounts {
            places: self.places().len() - 1,
            pinned: self.favourites.len(),
            smart: self.smart.folders.len(),
            removable: self.removable.len(),
            tags: all_tag_names(&self.tags).len(),
        }
    }

    fn sidebar_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.side_sb_drag.is_some()
                    || self.last_side_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.167 sidebar scrollbar press: thumb drag
    /// with grab offset preserved, track click per
    /// scrollbar_click, only while shown, checked
    /// before the row hits, never under a modal
    /// dialog/progress. The divider grab strip
    /// (sidebar_w +- divider_grab_half_width) keeps
    /// its drag: the thumb's right sliver inside it
    /// does not steal the press.
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() || self.progress.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.sidebar_scrollbar_shown(&m) {
            return false;
        }
        let g = sidebar_geom(
            self.sidebar_w, self.h, self.sidebar_counts(), self.side_scroll, &m);
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= self.sidebar_w - m.divider_grab_half_width
            || y < g.track_y || y >= g.track_y + g.track_h {
            return false;
        }
        if self.rename.is_some() {
            self.rename_commit();
        }
        self.search_focus = false;
        self.last_side_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.side_sb_drag =
                Some((y - g.thumb_y, g.track_y, g.track_h, g.thumb_h, g.max_off));
            println!("FILES_SIDE_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.side_scroll.clamp(0, g.max_off), g.max_off, y - g.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, g.track_y, g.track_h,
                self.side_scroll.clamp(0, g.max_off), g.max_off, g.page,
                m.scrollbar_click == "position");
            self.side_scroll = next;
            println!("FILES_SIDE_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Scroll the sidebar by `delta` px, clamped; logs
    /// the offset so proofs can assert reachability.
    fn sidebar_scroll_by(&mut self, delta: i32) {
        let m = self.theme.metrics.clone();
        let g = sidebar_geom(
            self.sidebar_w, self.h, self.sidebar_counts(), self.side_scroll, &m);
        self.side_scroll = (self.side_scroll + delta).clamp(0, g.max_off);
        self.last_side_scroll = std::time::Instant::now();
        println!("FILES_SIDE_SCROLL offset={} max={}", self.side_scroll, g.max_off);
    }

    fn ql_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.ql_sb_drag.is_some()
                    || self.last_ql_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.97 Quick Peek scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only while
    /// shown, checked before the card's close hit so the
    /// gutter never closes the preview.
    fn ql_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.quicklook.is_none() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.ql_scrollbar_shown(&m) {
            return false;
        }
        let total = self.ql_wrapped.as_ref().map(|(_, _, l)| l.len()).unwrap_or(0);
        let Some(sb) = ql_scrollbar(self.w, self.h, total, self.ql_scroll) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_ql_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.ql_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("FILES_QL_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.ql_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.ql_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.ql_scroll = next;
            println!("FILES_QL_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn info_ow_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.info_ow_sb_drag.is_some()
                    || self.last_info_ow_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.100 Open With scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the row hits.
    fn info_ow_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.info_ow_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = info_ow_scrollbar(
            self.info_ow_list_y, self.info_apps.len(), self.info_ow_scroll, &m) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_info_ow_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.info_ow_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("FILES_INFO_OW_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.info_ow_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.info_ow_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.info_ow_scroll = next;
            println!("FILES_INFO_OW_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw_info();
        true
    }

    fn info_sel_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.info_sel_sb_drag.is_some()
                    || self.last_info_sel_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.102 Selected list scrollbar press: thumb
    /// press drags (grab offset preserved, no jump),
    /// track click pages/jumps per scrollbar_click,
    /// only while shown, checked before the button
    /// hits. Total is the live info_paths length, so
    /// it is inert in single-item Get Info.
    fn info_sel_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.info_sel_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = info_sel_scrollbar(
            self.info_sel_list_y, self.info_paths.len(), self.info_sel_scroll, &m) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_info_sel_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.info_sel_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("FILES_INFO_SEL_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.info_sel_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.info_sel_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.info_sel_scroll = next;
            println!("FILES_INFO_SEL_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw_info();
        true
    }

    fn open_info(&mut self, idx: usize) {
        let Some(e) = self.entries.get(idx) else { return };
        // v0.0.100: each Get Info starts at the top of
        // its Open With list. v0.0.102: same for the
        // multi Selected list, so a changed selection
        // never opens mid-scroll.
        self.info_ow_scroll = 0;
        self.info_ow_sb_drag = None;
        self.info_sel_scroll = 0;
        self.info_sel_sb_drag = None;
        self.info_path = Some(e.path.clone());
        // v0.0.31 T6: Get Info on a multi-selection describes
        // the whole selection, not just the clicked item.
        self.info_paths = if self.selection.len() > 1 && self.selection.contains(&idx) {
            self.selected_paths()
        } else {
            vec![e.path.clone()]
        };
        // Fit the screen (panel + title bar + Dock): fixed
        // 620 at y=140 ran off 720p and under the Dock.
        let (_, screen_h) = markhor_x11::screen_size(&self.conn, self.screen);
        self.info_h = info_height(screen_h as i32);
        if let Some(win) = self.info_win {
            let _ = self.conn.configure_window(win, &ConfigureWindowAux::new()
                .x(240).y(36).width(440u32).height(self.info_h as u32));
        }
        if self.info_win.is_none() {
            let root = markhor_x11::root(&self.conn, 0);
            // Screen index: the Files window lives on the
            // default screen (0 in every Markhor session).
            let win = markhor_x11::create_window_bg(
                &self.conn,
                root,
                240,
                36,
                440,
                self.info_h as u16,
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION | EventMask::KEY_PRESS
                    | EventMask::EXPOSURE,
                false,
                Some(self.theme.theme.colors.surface_pixel()),
            )
            .expect("info window");
            markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "Get Info");
            markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), "markhor-files-info\0Markhor-files-info\0");
            markhor_appkit::advertise_wm_delete(&self.conn, win);
            self.info_win = Some(win);
        }
        let win = self.info_win.unwrap();
        let _ = self.conn.map_window(win);
        let _ = self.conn.flush();
        println!("FILES_INFO path={} items={}", e.path.to_string_lossy(), self.info_paths.len());
        self.draw_info();
    }

    /// The inline rename editor over an entry's name.
    /// Owner (r300fix2): the batch3 field WIDENED to fit
    /// the name and overlapped neighbouring cells / the
    /// Size+Kind columns (later-painted cells and columns
    /// then painted back over it). Now the field never
    /// leaves its given box: grid view wraps the full
    /// name inside the cell (growing down only within
    /// `max_h`, the cell's reserved label space, then
    /// scrolling lines to the caret); list/column keep
    /// one line and scroll horizontally to the caret.
    /// No truncation dots in either mode; selection and
    /// cursor are char indices.
    #[allow(clippy::too_many_arguments)]
    fn draw_rename_field(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, x: i32, y: i32, w: i32, h: i32, wrap: bool, max_h: i32) {
        let Some((_, edit)) = &self.rename else { return };
        let size = m.small_font_size;
        let fw = w.min((self.w - 16).max(40)).max(40);
        let fx = x.clamp(8, (self.w - 8 - fw).max(8));
        let avail = (fw - 12).max(0) as f64;
        let measure = |seg: &str| {
            markhor_render::text_size(ctx, &m.font_family, size, markhor_render::Weight::Normal, seg).0
        };
        let (_, _, _, _, _, ascent, descent) = markhor_render::text_ink(ctx, &m.font_family, size, markhor_render::Weight::Normal, &edit.text);
        let ink_h = ascent + descent;
        if !wrap {
            let text_w = measure(&edit.text);
            let before: String = edit.text.chars().take(edit.cursor).collect();
            let cursor_w = measure(&before);
            let scroll = rename_field_scroll(text_w, cursor_w, avail);
            markhor_render::fill_rounded(ctx, fx as f64, y as f64, fw as f64, h as f64, m.control_radius, t.colors.c(&t.colors.surface));
            markhor_render::stroke_rounded(ctx, fx as f64, y as f64, fw as f64, h as f64, m.control_radius, t.colors.c(&t.colors.accent), 1.5);
            ctx.save().unwrap();
            ctx.rectangle((fx + 4) as f64, y as f64, (fw - 8).max(0) as f64, h as f64);
            ctx.clip();
            if let Some((lo, hi)) = edit.selection() {
                if hi > lo {
                    let pre: String = edit.text.chars().take(lo).collect();
                    let sel: String = edit.text.chars().skip(lo).take(hi - lo).collect();
                    fill_rect(ctx, (fx + 6) as f64 + measure(&pre) - scroll, (y + 3) as f64, measure(&sel), (h - 6) as f64, t.colors.c(&t.colors.selection).with_alpha(0.5));
                }
            }
            markhor_render::draw_text_vcenter(ctx, (fx + 6) as f64 - scroll, y as f64, h as f64, &m.font_family, size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &edit.text);
            fill_rect(ctx, (fx + 6) as f64 + cursor_w - scroll + 0.5, (y + h / 2) as f64 - ink_h / 2.0, 1.5, ink_h, t.colors.c(&t.colors.text));
            ctx.restore().unwrap();
            return;
        }
        // Grid: wrapped, centred lines inside the cell.
        let lines = rename_wrap_lines(&edit.text, avail, &measure);
        let line_h = 16i32;
        let visible = (((max_h.max(h) - 8) / line_h).max(1) as usize).min(lines.len());
        let fh = (8 + visible as i32 * line_h).max(h);
        let cursor = edit.cursor.min(edit.text.chars().count());
        let caret_line = lines.iter().rposition(|&(lo, _)| lo <= cursor).unwrap_or(0);
        let first = caret_line.saturating_sub(visible - 1).min(lines.len() - visible);
        markhor_render::fill_rounded(ctx, fx as f64, y as f64, fw as f64, fh as f64, m.control_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, fx as f64, y as f64, fw as f64, fh as f64, m.control_radius, t.colors.c(&t.colors.accent), 1.5);
        ctx.save().unwrap();
        ctx.rectangle((fx + 4) as f64, y as f64, (fw - 8).max(0) as f64, fh as f64);
        ctx.clip();
        let chars: Vec<char> = edit.text.chars().collect();
        for (row, &(lo, hi)) in lines.iter().skip(first).take(visible).enumerate() {
            let seg: String = chars[lo..hi].iter().collect();
            let seg_w = measure(&seg);
            let sx = fx as f64 + (fw as f64 - seg_w) / 2.0;
            let ly = y + 4 + row as i32 * line_h;
            if let Some((slo, shi)) = edit.selection() {
                let (a, b) = (slo.max(lo), shi.min(hi));
                if b > a {
                    let pre: String = chars[lo..a].iter().collect();
                    let sel: String = chars[a..b].iter().collect();
                    fill_rect(ctx, sx + measure(&pre), (ly + 1) as f64, measure(&sel), (line_h - 2) as f64, t.colors.c(&t.colors.selection).with_alpha(0.5));
                }
            }
            markhor_render::draw_text_vcenter(ctx, sx, ly as f64, line_h as f64, &m.font_family, size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &seg);
            if first + row == caret_line {
                let pre: String = chars[lo..cursor.min(hi)].iter().collect();
                fill_rect(ctx, sx + measure(&pre) + 0.5, ly as f64 + (line_h as f64 - ink_h) / 2.0, 1.5, ink_h, t.colors.c(&t.colors.text));
            }
        }
        ctx.restore().unwrap();
    }

    /// Bottom status bar (all views): item count / last action
    /// message on the left; the Sort control; in grid view the
    /// icon-size slider (item I2).
    fn status_bar(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32) {
        let base = if self.in_trash {
            format!("{} in Trash", markhor_core::count_noun(self.entries.len(), "item", "items"))
        } else if let Some(name) = &self.smart_active {
            format!(
                "{} in \u{201c}{}\u{201d} (smart folder{})",
                markhor_core::count_noun(self.entries.len(), "item", "items"),
                name,
                if self.search_text.is_empty() {
                    String::new()
                } else {
                    format!(": \u{201c}{}\u{201d}", self.search_text)
                }
            )
        } else if !self.search_text.is_empty() {
            // Owner #16: scope + async state in the status bar.
            let scope = if self.search_everywhere {
                "Everywhere".to_string()
            } else {
                self.dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| self.dir.to_string_lossy().to_string())
            };
            if self.search_running {
                format!("Searching \u{201c}{}\u{201d} in {}\u{2026}", self.search_text.trim(), scope)
            } else {
                format!(
                    "{} result{} for \u{201c}{}\u{201d} in {}{}",
                    self.entries.len(),
                    if self.entries.len() == 1 { "" } else { "s" },
                    self.search_text.trim(),
                    scope,
                    if self.search_truncated { " (first 500 shown)" } else { "" }
                )
            }
        } else {
            format!("{} — {}", markhor_core::count_noun(self.entries.len(), "item", "items"), markhor_core::display_path(&self.dir))
        };
        let base = if !self.selection.is_empty() {
            markhor_appkit::fmt_selected(self.selection.len(), self.entries.len())
        } else {
            base
        };
        let text = if self.status.is_empty() || self.search_active() { base } else { format!("{} · {}", base, self.status) };
        // Sort control (right side, before the slider zone).
        let sort_label = format!("Sort: {} {}", self.sort.label(), if self.sort_asc { "↑" } else { "↓" });
        let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &sort_label);
        let sx = if self.view == FilesView::Icon && !self.in_trash { w - 190 - tw as i32 - 16 } else { w - tw as i32 - 32 };
        // The left status text must never run under the Sort
        // control: ellipsize it to the space that is left.
        let left_x = (self.sidebar_w + m.spacing_lg) as f64;
        let max_w = (sx - 16) as f64 - left_x;
        // R251: draw_text_box ellipsises itself now; the
        // hand-rolled char-chop loop (O(n^2) re-measure)
        // is gone, same visual result.
        let shown = &text;
        markhor_render::draw_text_box(ctx, left_x, (h - 26) as f64, max_w.max(0.0), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), shown, false);
        markhor_render::draw_text_box_vcenter(ctx, sx as f64, (h - 32) as f64, info_header_max_w(w, sx as f64, m.spacing_lg), 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sort_label, false);
        self.hits.push(Hit { x: sx - 6, y: h - 34, w: tw as i32 + 12, h: 24, action: "sortmenu".into() });
        if self.view == FilesView::Icon && !self.in_trash {
            // Icon-size slider: 32..96 over a 90 px track.
            let tx = w - 150;
            let ty = h - 25;
            markhor_render::fill_rounded(ctx, tx as f64, ty as f64, 90.0, 5.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.8));
            let frac = (self.icon_size - 32) as f64 / 64.0;
            let kx = tx as f64 + frac * 90.0;
            markhor_render::set(ctx, t.colors.c(&t.colors.surface));
            ctx.arc(kx, ty as f64 + 2.5, 7.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            markhor_render::set(ctx, t.colors.c(&t.colors.border));
            ctx.arc(kx, ty as f64 + 2.5, 7.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            self.hits.push(Hit { x: tx - 10, y: h - 36, w: 110, h: 24, action: "iconsize-track".into() });
        }
    }


    /// Multi-selection Get Info (v0.0.31 T6): "N items", total
    /// size (folders recursive), kinds summary, shared location
    /// (or "Multiple locations"), created/modified ranges, and
    /// the item names. No Open With (that is per-kind).
    fn draw_info_multi(&mut self) {
        let Some(win) = self.info_win else { return };
        let paths = self.info_paths.clone();
        if paths.len() < 2 {
            return;
        }
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (iw, ih) = (440, self.info_h);
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, iw, ih).expect("info surface");
        self.info_hits.clear();
        let items: Vec<InfoItem> = paths
            .iter()
            .map(|p| {
                let md = std::fs::metadata(p).ok();
                let secs = |t: Option<std::time::SystemTime>| {
                    t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                };
                InfoItem {
                    kind: info_kind_label(p),
                    size: if p.is_dir() { dir_stats(p).0 } else { md.as_ref().map(|m| m.len()).unwrap_or(0) },
                    created: secs(md.as_ref().and_then(|m| m.created().ok())),
                    modified: secs(md.as_ref().and_then(|m| m.modified().ok())),
                    parent: p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                }
            })
            .collect();
        let agg = aggregate_info(&items);
        {
            let ctx = cairo::Context::new(&surface).expect("info ctx");
            fill_rect(&ctx, 0.0, 0.0, iw as f64, ih as f64, t.colors.c(&t.colors.background));
            // Stacked icons of the first items, optical size with
            // padding inside the header (never edge-to-edge).
            for (i, p) in paths.iter().take(3).enumerate() {
                let icon = icon_name_for_path(p, p.is_dir());
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                self.icons.draw_icon(&ctx, icon, &name, 20.0 + i as f64 * 16.0, 18.0 + i as f64 * 4.0, 44.0);
            }
            markhor_render::draw_text_box(&ctx, 100.0, 24.0, 320.0, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &markhor_core::count_noun(agg.count, "item", "items"), false);
            // v0.0.110: boxed header line (was unbounded
            // draw_text; many kinds ran past the edge).
            let header = format!("{} \u{00b7} {}", fmt_bytes(agg.total_size), agg.kinds);
            let (header_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &header);
            let header_max = info_header_max_w(iw, 100.0, m.spacing_lg);
            let header_log = format!("items={} line_w={} max_w={} x=100 iw={}",
                agg.count, header_w.round() as i32, header_max.round() as i32, iw);
            if header_log != self.info_header_log {
                println!("FILES_INFO_MULTI_HEADER {}", header_log);
                self.info_header_log = header_log;
            }
            markhor_render::draw_text_box(&ctx, 100.0, 56.0, header_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &header, false);
            let range = |r: (i64, i64)| {
                if r.0 <= 0 {
                    "\u{2014}".to_string()
                } else if r.0 == r.1 {
                    fmt_unix_time(r.0)
                } else {
                    format!("{} \u{2013} {}", fmt_unix_time(r.0), fmt_unix_time(r.1))
                }
            };
            let rows: Vec<(String, String)> = vec![
                ("Items".into(), agg.count.to_string()),
                ("Kind".into(), agg.kinds.clone()),
                ("Size".into(), format!("{} total", fmt_bytes(agg.total_size))),
                ("Created".into(), range(agg.created)),
                ("Modified".into(), range(agg.modified)),
                ("Location".into(), agg.location.clone()),
            ];
            let key_w = rows.iter().map(|(k, _)| markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, k).0.round() as i32).max().unwrap_or(0);
            let vx = info_value_x(key_w, m.label_control_gap);
            let log = format!("key_w={} value_x={} font_size_x10={}", key_w, vx, (m.font_size * 10.0).round() as i32);
            if log != self.info_keys_log { println!("FILES_INFO_KEYS {}", log); self.info_keys_log = log; }
            let mut y = 100.0;
            for (k, v) in rows {
                markhor_render::draw_text_box_vcenter(&ctx, 20.0, y - 14.0, info_header_max_w(vx, 20.0, m.spacing_sm), 28.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &k, false);
                markhor_render::draw_text_box(&ctx, vx as f64, y - 13.0, (420 - vx) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &v, false);
                y += (m.list_row_height.min(28)) as f64;
            }
            y += m.spacing_sm as f64;
            markhor_render::draw_text_box(&ctx, 20.0, y, info_header_max_w(iw, 20.0, m.spacing_lg), &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Selected", false);
            y += m.spacing_md as f64;
            // v0.0.102: every selected name in the same
            // 6-row viewport (was take(6) + "and N
            // more"), scrolling in row units with a
            // gutter thumb; Copy Paths keeps its place
            // under the viewport however far it is
            // scrolled (and when fewer rows exist).
            self.info_sel_list_y = y as i32;
            self.info_sel_max = info_sel_max(paths.len());
            self.info_sel_scroll = self.info_sel_scroll.clamp(0, self.info_sel_max);
            let off = self.info_sel_scroll as usize;
            for p in paths.iter().skip(off).take(INFO_SEL_VISIBLE as usize) {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string());
                markhor_render::draw_text_box_vcenter(&ctx, vx as f64, y, (420 - vx) as f64, 24.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &name, false);
                y += info_sel_pitch(&m) as f64;
            }
            if self.info_sel_scrollbar_shown(&m) {
                if let Some(sb) = info_sel_scrollbar(self.info_sel_list_y, paths.len(), self.info_sel_scroll, &self.theme.metrics) {
                    markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
            }
            y = self.info_sel_list_y as f64
                + (paths.len().min(INFO_SEL_VISIBLE as usize) as f64) * info_sel_pitch(&m) as f64;
            y += m.spacing_sm as f64;
            markhor_render::fill_rounded(&ctx, vx as f64, y, 130.0, 28.0, m.control_radius, t.colors.c(&t.colors.surface));
            markhor_render::draw_text_box_vcenter(&ctx, vx as f64, y, 130.0, 28.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Copy Paths", true);
            self.info_hits.push(Hit { x: vx, y: y as i32, w: 130, h: 28, action: "info:copy-path".into() });
            // accent_pair: white ink on a minimally
            // deepened accent (raw dark blue + white
            // was 3.65:1; 2026-12-21 owner screenshot).
            let (fill, ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(&ctx, 160.0, (ih - 48) as f64, 120.0, 30.0, m.control_radius, fill);
            markhor_render::draw_text_box_vcenter(&ctx, 160.0, (ih - 48) as f64, 120.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, "Close", true);
            self.info_hits.push(Hit { x: 160, y: ih - 48, w: 120, h: 30, action: "info:close".into() });
        }
        markhor_render::present(&self.conn, win, &mut surface, 0, 0);
        let _ = self.conn.flush();
    }

    fn draw_info(&mut self) {
        if self.info_paths.len() > 1 {
            self.draw_info_multi();
            return;
        }
        let Some(win) = self.info_win else { return };
        let Some(path) = self.info_path.clone() else { return };
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (iw, ih) = (440, self.info_h);
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, iw, ih).expect("info surface");
        self.info_hits.clear();
        {
            let ctx = cairo::Context::new(&surface).expect("info ctx");
            fill_rect(&ctx, 0.0, 0.0, iw as f64, ih as f64, t.colors.c(&t.colors.background));
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string());
            let is_dir = path.is_dir();
            let icon_name = if is_dir {
                "folder".to_string()
            } else {
                match path.extension().map(|x| x.to_string_lossy().to_lowercase()).as_deref() {
                    Some("png") | Some("jpg") | Some("jpeg") => "image".to_string(),
                    Some("txt") | Some("md") => "text".to_string(),
                    Some("pdf") => "application-pdf".to_string(),
                    _ => "file".to_string(),
                }
            };
            if let Some(s) = self.icons.lookup(&icon_name).cloned() {
                // R183: contain-fit both axes — width-only
                // scale let a tall document icon overflow
                // the 48px slot into the name/kind lines.
                let (ix, iy, iw2, _ih2) = markhor_render::contain_rect(
                    s.width() as f64, s.height() as f64, 20.0, 18.0, 48.0, 48.0);
                let scale = iw2 / s.width().max(1) as f64;
                ctx.save().unwrap();
                ctx.translate(ix, iy);
                ctx.scale(scale, scale);
                let _ = ctx.set_source_surface(&s, 0.0, 0.0);
                let _ = ctx.paint();
                ctx.restore().unwrap();
            }
            markhor_render::draw_text_box(&ctx, 84.0, 24.0, 336.0, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &name, false);
            let mime = mime_of(&path);
            let kind = if is_dir { "Folder".to_string() } else { friendly_kind(&mime) };
            // v0.0.111: boxed kind line (was unbounded
            // draw_text; a long mime kind ran past the
            // window edge).
            let (kind_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &kind);
            let kind_max = info_header_max_w(iw, 84.0, m.spacing_lg);
            let kind_log = format!("line_w={} max_w={} x=84 iw={}",
                kind_w.round() as i32, kind_max.round() as i32, iw);
            if kind_log != self.info_kind_log {
                println!("FILES_INFO_KIND {}", kind_log);
                self.info_kind_log = kind_log;
            }
            markhor_render::draw_text_box(&ctx, 84.0, 56.0, kind_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &kind, false);
            let (size, count) = if is_dir { dir_stats(&path) } else { (std::fs::metadata(&path).map(|md| md.len()).unwrap_or(0), 0) };
            let md = std::fs::metadata(&path).ok();
            let modified = md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            let created = md.as_ref().and_then(|m| m.created().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            let (perms, octal, owner, group) = {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                let mode = md.as_ref().map(|m| m.permissions().mode()).unwrap_or(0);
                let mut s = String::new();
                for (bit, ch) in [(0o400, 'r'), (0o200, 'w'), (0o100, 'x'), (0o040, 'r'), (0o020, 'w'), (0o010, 'x'), (0o004, 'r'), (0o002, 'w'), (0o001, 'x')] {
                    s.push(if mode & bit != 0 { ch } else { '-' });
                }
                (
                    s,
                    format!("{:o}", mode & 0o7777),
                    md.as_ref().map(|m| user_name(m.uid())).unwrap_or_default(),
                    md.as_ref().map(|m| group_name(m.gid())).unwrap_or_default(),
                )
            };
            let rows: Vec<(String, String)> = vec![
                ("Kind".into(), kind.clone()),
                ("Size".into(), if is_dir { format!("{} ({})", fmt_bytes(size), markhor_core::count_noun(count, "item", "items")) } else { fmt_bytes(size) }),
                ("Created".into(), fmt_unix_time(created)),
                ("Modified".into(), fmt_unix_time(modified)),
                ("Permissions".into(), format!("{} ({})", perms, octal)),
                ("Owner".into(), format!("{} : {}", owner, group)),
                ("Location".into(), path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()),
            ];
            let key_w = rows.iter().map(|(k, _)| markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, k).0.round() as i32)
                .chain(std::iter::once(markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Path").0.round() as i32))
                .max().unwrap_or(0);
            let vx = info_value_x(key_w, m.label_control_gap);
            let log = format!("key_w={} value_x={} font_size_x10={}", key_w, vx, (m.font_size * 10.0).round() as i32);
            if log != self.info_keys_log { println!("FILES_INFO_KEYS {}", log); self.info_keys_log = log; }
            let mut y = 92.0;
            let row_pitch = (m.list_row_height.min(27)) as f64;
            for (k, v) in rows {
                markhor_render::draw_text_box(&ctx, 20.0, y, info_header_max_w(vx, 20.0, m.spacing_sm), &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &k, false);
                markhor_render::draw_text_box(&ctx, vx as f64, y - 13.0, (420 - vx) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &v, false);
                y += row_pitch;
            }
            // Full path + Copy Path.
            markhor_render::draw_text_box(&ctx, 20.0, y, info_header_max_w(vx, 20.0, m.spacing_sm), &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Path", false);
            markhor_render::draw_text_box(&ctx, vx as f64, y - 13.0, (420 - vx) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &path.to_string_lossy(), false);
            y += (m.comfortable_row_height.min(30)) as f64;
            markhor_render::fill_rounded(&ctx, vx as f64, y - 16.0, 110.0, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
            markhor_render::draw_text_box_vcenter(&ctx, vx as f64, y - 16.0, 110.0, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Copy Path", true);
            self.info_hits.push(Hit { x: vx, y: (y - 16.0) as i32, w: 110, h: 26, action: "info:copy-path".into() });
            y += m.spacing_xl as f64;
            // Open With chooser: real apps for the mime type first,
            // then other installed apps; choosing persists the
            // default to mimeapps.list. v0.0.100: the full list
            // (no truncate(4)) in the same 4-row viewport,
            // scrolling in row units with a gutter thumb.
            if !is_dir {
                markhor_render::draw_text_box(&ctx, 20.0, y, info_header_max_w(iw, 20.0, m.spacing_lg), &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Open With", false);
                y += m.spacing_sm as f64;
                let apps = merge_open_with(
                    open_with_apps(&mime).into_iter().map(|(_, a)| a).collect(),
                    all_apps(),
                );
                let current = default_app_id(&mime);
                self.info_apps = apps.clone();
                self.info_ow_list_y = y as i32;
                self.info_ow_max = info_ow_max(apps.len());
                self.info_ow_scroll = self.info_ow_scroll.clamp(0, self.info_ow_max);
                if apps.is_empty() {
                    markhor_render::draw_text_box(&ctx, 128.0, y + 14.0, info_header_max_w(iw, 128.0, m.spacing_lg), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No applications found", false);
                    y += m.menu_item_height as f64;
                }
                let off = self.info_ow_scroll as usize;
                for (i, app) in apps.iter().enumerate().skip(off).take(INFO_OW_VISIBLE as usize) {
                    let is_default = current.as_deref().map(|c| c.trim_end_matches(".desktop")) == Some(app.id.trim_end_matches(".desktop"));
                    if is_default {
                        markhor_render::fill_rounded(&ctx, 120.0, y, 300.0, 28.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                    }
                    // v0.0.112: boxed app name (was unbounded
                    // draw_text_vcenter; a long .desktop Name
                    // ran past the 300-wide row ending at 420
                    // and the window edge). The \u{2713} default
                    // prefix is part of the measured label;
                    // draw_text_box_vcenter keeps the ink
                    // vertically centred, left-aligned, and a
                    // short name paints exactly as before.
                    let ow_label = format!("{}{}", if is_default { "\u{2713} " } else { "" }, app.name);
                    let (ow_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &ow_label);
                    let ow_max = info_header_max_w(420, 136.0, m.spacing_lg);
                    let ow_log = format!("line_w={} max_w={} x=136 iw={} row_end=420 chars={} default={}",
                        ow_w.round() as i32, ow_max.round() as i32, iw,
                        ow_label.chars().count(), is_default as i32);
                    if !self.info_ow_name_log.contains(&ow_log) {
                        println!("FILES_INFO_OW_NAME {}", ow_log);
                        self.info_ow_name_log.push(ow_log);
                    }
                    markhor_render::draw_text_box_vcenter(&ctx, 136.0, y, ow_max, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &ow_label, false);
                    self.info_hits.push(Hit { x: 120, y: y as i32, w: 300, h: 28, action: format!("info:default:{}", i) });
                    y += info_ow_pitch(&m) as f64;
                }
                if self.info_ow_scrollbar_shown(&m) {
                    if let Some(sb) = info_ow_scrollbar(self.info_ow_list_y, apps.len(), self.info_ow_scroll, &self.theme.metrics) {
                        markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
                // The note keeps its old place under the
                // 4-row viewport however far the list is
                // scrolled (and when fewer rows exist).
                let note_y = if apps.is_empty() {
                    y
                } else {
                    self.info_ow_list_y as f64
                        + (apps.len().min(INFO_OW_VISIBLE as usize) as f64) * info_ow_pitch(&m) as f64
                };
                markhor_render::draw_text_box(&ctx, 128.0, note_y + 6.0, info_header_max_w(iw, 128.0, m.spacing_lg), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Choosing sets the default for this kind.", false);
            }
            // Close button.
            // accent_pair: white ink on a minimally
            // deepened accent (raw dark blue + white
            // was 3.65:1; 2026-12-21 owner screenshot).
            let (fill, ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(&ctx, 160.0, (ih - 48) as f64, 120.0, 30.0, m.control_radius, fill);
            markhor_render::draw_text_box_vcenter(&ctx, 160.0, (ih - 48) as f64, 120.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, "Close", true);
            self.info_hits.push(Hit { x: 160, y: ih - 48, w: 120, h: 30, action: "info:close".into() });
        }
        markhor_render::present(&self.conn, win, &mut surface, 0, 0);
        let _ = self.conn.flush();
    }

    fn open_entry_menu(&mut self, idx: usize, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        // Right-clicking inside a multi-selection keeps it
        // (Minder); otherwise select just this item.
        if !self.selection.contains(&idx) {
            self.set_single(idx);
        } else {
            self.selected = Some(idx);
        }
        let Some(e) = self.entries.get(idx).cloned() else { return };
        if self.in_trash {
            self.menu.open(
                &self.conn,
                rx,
                ry,
                vec![
                    MenuItem::new("Put Back", "ctx:restore"),
                    MenuItem::new("Get Info", "ctx:info"),
                    MenuItem::new("Copy Path", "ctx:copy-path"),
                    MenuItem::separator(),
                    MenuItem::new("Delete Immediately…", "ctx:delete-now"),
                    MenuItem::new("Empty Trash…", "ctx:empty-trash"),
                ],
            );
            println!("FILES_MENU_ENTRY name={} trash=1", e.name);
            return;
        }
        let multi = self.selection.len() > 1;
        let mut items = vec![MenuItem::new("Open", "ctx:open")];
        if !e.is_dir {
            let with = open_with_apps(&mime_of(&e.path));
            let mut subs: Vec<MenuItem> = with
                .iter()
                .enumerate()
                .map(|(i, (name, _))| MenuItem::new(name, &format!("ctx:open-with:{}", i)))
                .collect();
            subs.push(MenuItem::separator());
            subs.push(MenuItem::new("Other…", "ctx:open-with-other"));
            items.push(MenuItem::submenu("Open With", subs));
            self.open_with = with.into_iter().map(|(_, exec)| exec).collect();
        }
        if e.is_dir {
            items.push(MenuItem::new("Open Terminal Here", "ctx:terminal"));
            if self.paste_available() {
                items.push(MenuItem::new("Paste into Folder", "ctx:paste-into"));
            }
        }
        if is_archive(&e.path) {
            items.push(MenuItem::new("Extract", "ctx:extract"));
        }
        items.push(MenuItem::new("Get Info", "ctx:info"));
        items.push(MenuItem::new("Quick Peek", "ctx:quicklook"));
        if !e.is_dir {
            // v0.0.233: own CUPS print sheet via
            // markhor-portal (shared markhor-appkit sheet).
            items.push(MenuItem::new("Print…", "ctx:print"));
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Cut", "ctx:cut"));
        items.push(MenuItem::new("Copy", "ctx:copy"));
        items.push(if self.paste_available() { MenuItem::new("Paste", "ctx:paste") } else { MenuItem::disabled("Paste", "ctx:paste") });
        items.push(MenuItem::new("Copy Path", "ctx:copy-path"));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Duplicate", "ctx:duplicate"));
        items.push(MenuItem::new("Make Alias", "ctx:alias"));
        if !multi {
            items.push(MenuItem::new("Rename", "ctx:rename"));
        }
        items.push(MenuItem::new("Compress…", "ctx:compress"));
        let current_tags = self.tags_for(&e.path);
        let mut tag_subs: Vec<MenuItem> = all_tag_names(&self.tags)
            .iter()
            .map(|c| MenuItem::checked(c, &format!("ctx:tag:{}", c), current_tags.iter().any(|t| t == c)))
            .collect();
        tag_subs.push(MenuItem::separator());
        tag_subs.push(MenuItem::new("New Tag…", "ctx:new-tag"));
        items.push(MenuItem::submenu("Tags", tag_subs));
        items.push(MenuItem::new("Pin to Dock", "ctx:pin-dock"));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Move to Trash", "ctx:trash"));
        self.menu.open(&self.conn, rx, ry, items);
        println!("FILES_MENU_ENTRY name={} selected={}", e.name, self.selection.len());
    }

    /// Right-click on a tab pill.
    fn open_tab_menu(&mut self, idx: usize, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        let close = if self.tabset.tabs.len() > 1 {
            MenuItem::new("Close Tab  Cmd+W", &format!("ctx:close-tab:{}", idx))
        } else {
            MenuItem::disabled("Close Tab  Cmd+W", &format!("ctx:close-tab:{}", idx))
        };
        self.menu.open(
            &self.conn,
            rx,
            ry,
            vec![MenuItem::new("New Tab  Cmd+T", "ctx:new-tab"), close],
        );
        println!("FILES_MENU_TAB index={}", idx);
    }

    /// Sidebar row menu (audit S13-038: Places used to get the
    /// empty-space file menu). Pinned rows also reorder/remove.
    fn open_sidebar_menu(&mut self, action: &str, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        let mut items = vec![MenuItem::new("Open", &format!("ctx:side-open:{}", action))];
        if let Some(path) = action.strip_prefix("favgo:") {
            let p = PathBuf::from(path);
            if self.favourites.contains(&p) {
                let i = self.favourites.iter().position(|x| x == &p).unwrap_or(0);
                items.push(MenuItem::separator());
                items.push(if i > 0 { MenuItem::new("Move Up", &format!("ctx:fav-up:{}", path)) } else { MenuItem::disabled("Move Up", "noop") });
                items.push(if i + 1 < self.favourites.len() { MenuItem::new("Move Down", &format!("ctx:fav-down:{}", path)) } else { MenuItem::disabled("Move Down", "noop") });
                items.push(MenuItem::new("Remove from Pinned", &format!("ctx:fav-remove:{}", path)));
            }
            if p.is_dir() {
                items.push(MenuItem::new("Open Terminal Here", &format!("ctx:side-terminal:{}", path)));
            }
        }
        if action == "place:Trash" {
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Empty Trash…", "ctx:empty-trash"));
        }
        self.menu.open(&self.conn, rx, ry, items);
        println!("FILES_MENU_SIDEBAR action={}", action);
    }

    fn open_space_menu(&mut self, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        if self.in_trash {
            self.menu.open(
                &self.conn,
                rx,
                ry,
                vec![
                    MenuItem::new("New Tab  Cmd+T", "ctx:new-tab"),
                    MenuItem::new("Close Tab  Cmd+W", "ctx:close-tab"),
                    MenuItem::separator(),
                    MenuItem::new("Empty Trash…", "ctx:empty-trash"),
                ],
            );
            return;
        }
        let mut new_file_subs = vec![MenuItem::new("Empty File", "ctx:new-file")];
        if let Ok(home) = std::env::var("HOME") {
            let tdir = std::path::PathBuf::from(home).join("Templates");
            if let Ok(rd) = std::fs::read_dir(&tdir) {
                let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
                names.sort();
                for n in names {
                    new_file_subs.push(MenuItem::new(&format!("From Template: {}", n), &format!("ctx:new-file-template:{}", n)));
                }
            }
        }
        let sizes: Vec<MenuItem> = [32, 48, 64, 96]
            .iter()
            .map(|s| MenuItem::checked(&format!("{} px", s), &format!("ctx:iconsize:{}", s), self.icon_size == *s))
            .collect();
        let views = vec![
            MenuItem::checked("as Icons", "view:icon", self.view == FilesView::Icon),
            MenuItem::checked("as List", "view:list", self.view == FilesView::List),
            MenuItem::checked("as Columns", "view:column", self.view == FilesView::Column),
            MenuItem::checked("as Gallery", "view:gallery", self.view == FilesView::Gallery),
        ];
        let items = vec![
            MenuItem::new("New Tab  Cmd+T", "ctx:new-tab"),
            MenuItem::new("Close Tab  Cmd+W", "ctx:close-tab"),
            MenuItem::separator(),
            if !self.search_text.trim().is_empty() || self.tag_filter.is_some() {
                MenuItem::new("Save Search as Smart Folder\u{2026}  Cmd+Shift+S", "ctx:smart-save")
            } else {
                MenuItem::disabled("Save Search as Smart Folder\u{2026}  Cmd+Shift+S", "ctx:smart-save")
            },
            MenuItem::new("New Smart Folder\u{2026}", "ctx:smart-new"),
            MenuItem::separator(),
            MenuItem::new("New Folder", "ctx:new-folder"),
            MenuItem::submenu("New File", new_file_subs),
            MenuItem::new("Create Launcher\u{2026}", "ctx:create-launcher"),
            MenuItem::separator(),
            if self.paste_available() { MenuItem::new("Paste", "ctx:paste") } else { MenuItem::disabled("Paste", "ctx:paste") },
            MenuItem::new("Select All", "ctx:select-all"),
            MenuItem::new("Open Terminal Here", "ctx:terminal"),
            MenuItem::new("Go to Folder…", "ctx:goto"),
            MenuItem::separator(),
            MenuItem::submenu("View", views),
            MenuItem::submenu("View Options", sizes),
            MenuItem::submenu("Sort By", self.sort_items()),
            MenuItem::submenu("Group By", self.group_items()),
            MenuItem::checked("Show Hidden Files", "toggle-hidden", self.show_hidden),
            MenuItem::new("Get Info", "ctx:info-dir"),
        ];
        self.menu.open(&self.conn, rx, ry, items);
        println!("FILES_MENU_SPACE");
    }

    fn group_items(&self) -> Vec<markhor_appkit::MenuItem> {
        use markhor_appkit::MenuItem;
        vec![
            MenuItem::checked("None", "ctx:group:none", self.group.is_none()),
            MenuItem::checked("Kind", "ctx:group:kind", self.group == Some(GroupKey::Kind)),
            MenuItem::checked("Date", "ctx:group:date", self.group == Some(GroupKey::Date)),
        ]
    }

    fn sort_items(&self) -> Vec<markhor_appkit::MenuItem> {
        use markhor_appkit::MenuItem;
        let mut v: Vec<MenuItem> = [SortKey::Name, SortKey::Date, SortKey::Size, SortKey::Kind]
            .iter()
            .map(|k| MenuItem::checked(k.label(), &format!("ctx:sort:{}", k.name()), self.sort == *k))
            .collect();
        v.push(MenuItem::separator());
        v.push(MenuItem::checked("Ascending", "ctx:sort-asc", self.sort_asc));
        v
    }

    fn open_sort_menu(&mut self, rx: i32, ry: i32) {
        let items = self.sort_items();
        self.menu.open(&self.conn, rx, ry, items);
        println!("FILES_MENU_SORT");
    }

    fn files_menu_action(&mut self, action: &str) {
        let Some(a) = action.strip_prefix("ctx:") else { return };
        if let Some(rest) = a.strip_prefix("side-open:") { self.act(&rest.to_string()); return; }
        if let Some(rest) = a.strip_prefix("side-terminal:") { self.open_terminal_here(PathBuf::from(rest)); return; }
        for (prefix, delta) in [("fav-up:", -1), ("fav-down:", 1)] {
            if let Some(rest) = a.strip_prefix(prefix) {
                if move_favourite(&mut self.favourites, &PathBuf::from(rest), delta) {
                    self.save_meta();
                    println!("FILES_FAVOURITE_ORDER {}", self.favourites.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join(","));
                }
                self.draw(); return;
            }
        }
        if let Some(rest) = a.strip_prefix("fav-remove:") {
            self.favourites.retain(|p| p != &PathBuf::from(rest));
            self.save_meta(); self.draw(); return;
        }
        if a == "new-tab" {
            self.new_tab();
            return;
        }
        if a == "close-tab" {
            self.close_tab(None);
            return;
        }
        if let Some(i) = a.strip_prefix("close-tab:") {
            if let Ok(i) = i.parse::<usize>() {
                self.close_tab(Some(i));
            }
            return;
        }
        if a == "smart-save" {
            self.smart_save_current();
            return;
        }
        if a == "smart-new" {
            self.smart_new();
            return;
        }
        if let Some(i) = a.strip_prefix("smart-open-new:") {
            if let Ok(i) = i.parse::<usize>() {
                self.open_smart_new_tab(i);
            }
            return;
        }
        if let Some(i) = a.strip_prefix("smart-open:") {
            if let Ok(i) = i.parse::<usize>() {
                self.open_smart(i);
            }
            return;
        }
        if let Some(i) = a.strip_prefix("smart-edit:") {
            if let Ok(i) = i.parse::<usize>() {
                self.smart_edit(i);
            }
            return;
        }
        if let Some(i) = a.strip_prefix("smart-delete:") {
            if let Ok(i) = i.parse::<usize>() {
                if let Some(def) = self.smart.folders.get(i).cloned() {
                    self.confirm(
                        "Delete smart folder?",
                        format!("\u{201c}{}\u{201d} will be removed. The files it finds are not touched.", def.name),
                        &format!("smart-delete-confirmed:{}", i),
                    );
                }
            }
            return;
        }
        match a {
            "open" => {
                if let Some(i) = self.selected {
                    self.open_entry(i);
                }
            }
            "info" => {
                if let Some(i) = self.selected {
                    self.open_info(i);
                }
            }
            "quicklook" => {
                if let Some(i) = self.selected {
                    self.quick_look(i);
                }
            }
            "new-tag" => self.prompt(PromptKind::NewTag, ""),
            "cut" | "copy" => self.clip_selection(a == "cut"),
            "paste" => self.paste_here(),
            "duplicate" => self.duplicate_selected(),
            "alias" => self.alias_selected(),
            "rename" => {
                if let Some(i) = self.selected {
                    self.rename_begin(i);
                }
            }
            "compress" => self.compress_selected(),
            "extract" => self.extract_selected(),
            "copy-path" => self.copy_path_selected(),
            "print" => {
                // v0.0.233: shared print sheet hosted by
                // markhor-portal; never blind lp from Files.
                if let Some(path) = self.selected_path()
                    .filter(|p| !p.is_dir())
                {
                    println!("FILES_PRINT_SHEET file={}", path.display());
                    let _ = std::process::Command::new("markhor-portal")
                        .args(["--print-sheet",
                               &path.to_string_lossy()])
                        .stdin(std::process::Stdio::null())
                        .spawn();
                }
            }
            "terminal" => {
                let dir = self.selected_path().filter(|p| p.is_dir()).unwrap_or_else(|| self.dir.clone());
                self.open_terminal_here(dir);
            }
            "paste-into" => {
                if let Some(p) = self.selected_path().filter(|p| p.is_dir()) {
                    self.paste_into(p);
                }
            }
            "select-all" => self.select_all(),
            "goto" => self.path_edit_begin(Some("~/".into())),
            "open-with-other" => {
                if let Some(i) = self.selected {
                    self.open_info(i);
                }
            }
            "info-dir" => {
                // Get Info for the current folder itself.
                let dir = self.dir.clone();
                self.info_path = Some(dir.clone());
                self.info_paths = vec![dir];
                if self.info_win.is_none() {
                    if let Some(i) = self.selected {
                        self.open_info(i);
                    }
                }
                if let Some(win) = self.info_win {
                    self.info_path = Some(self.dir.clone());
                    self.info_paths = vec![self.dir.clone()];
                    let _ = self.conn.map_window(win);
                    let _ = self.conn.flush();
                    self.draw_info();
                }
                println!("FILES_INFO path={}", self.dir.to_string_lossy());
            }
            "trash" => self.act("trash-selected"),
            "restore" => self.act("restore"),
            "delete-now" => {
                let n = self.selected_paths().len();
                self.confirm("Delete immediately?", format!("{} item{} will be permanently deleted. This cannot be undone.", n, if n == 1 { "" } else { "s" }), "delete-now-confirmed");
            }
            "empty-trash" => self.act("empty-trash"),
            "new-folder" => self.act("new-folder"),
            "new-file" => self.act("new-file"),
            "create-launcher" => {
                markhor_core::apps::launch(&["markhor-launcher".into(), "create".into()]);
                println!("FILES_CREATE_LAUNCHER");
            }
            "pin-dock" => {
                // Item P5b: append the file to the Dock's file
                // pins (dock.toml "files", merged — the Dock and
                // Settings own other keys in the same file).
                if let Some(i) = self.selected {
                    if let Some(e) = self.entries.get(i).cloned() {
                        let path = markhor_core::config_file("dock.toml");
                        let mut dv = markhor_core::read_toml_json(&path);
                        let pstr = e.path.to_string_lossy().to_string();
                        let mut arr: Vec<String> = dv.get("files").and_then(|v| v.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(|x| x.to_string())).collect())
                            .unwrap_or_default();
                        if !arr.contains(&pstr) {
                            arr.push(pstr.clone());
                        }
                        if let Some(obj) = dv.as_object_mut() {
                            obj.insert("files".into(), serde_json::json!(arr));
                        }
                        let _ = markhor_core::write_toml_json(&path, &dv);
                        println!("FILES_PIN_DOCK {}", pstr);
                    }
                }
            }
            "sort-asc" => {
                self.sort_asc = !self.sort_asc;
                self.save_ui();
                self.refresh();
                println!("FILES_SORT key={} asc={}", self.sort.name(), self.sort_asc);
            }
            _ => {
                if let Some(tname) = a.strip_prefix("new-file-template:") {
                    if let Ok(home) = std::env::var("HOME") {
                        let src = std::path::PathBuf::from(home).join("Templates").join(tname);
                        let mut name = tname.to_string();
                        let mut n = 1;
                        while self.dir.join(&name).exists() {
                            n += 1;
                            name = format!("{} {}", tname, n);
                        }
                        if std::fs::copy(&src, self.dir.join(&name)).is_ok() {
                            println!("FILES_NEW_FILE_TEMPLATE {}", self.dir.join(&name).display());
                            self.refresh();
                            self.draw();
                        }
                    }
                }
                if let Some(k) = a.strip_prefix("sort:") {
                    self.sort = SortKey::from_name(k);
                    self.save_ui();
                    self.refresh();
                    println!("FILES_SORT key={} asc={}", self.sort.name(), self.sort_asc);
                } else if let Some(s) = a.strip_prefix("iconsize:") {
                    if let Ok(v) = s.parse::<i32>() {
                        self.icon_size = v.clamp(32, 96);
                        self.save_ui();
                        println!("FILES_ICONSIZE {}", self.icon_size);
                    }
                } else if let Some(g) = a.strip_prefix("group:") {
                    self.group = match g { "kind" => Some(GroupKey::Kind), "date" => Some(GroupKey::Date), _ => None };
                    self.save_ui();
                    println!("FILES_GROUP {:?}", self.group.map(|g| g.name()));
                } else if let Some(t) = a.strip_prefix("tag:") {
                    for p in self.selected_paths() {
                        let key = p.to_string_lossy().to_string();
                        let entry = self.tags.entry(key).or_default();
                        if entry.iter().any(|x| x == t) {
                            entry.retain(|x| x != t);
                        } else {
                            entry.push(t.to_string());
                        }
                        self.save_meta();
                        println!("FILES_TAG {} {}", t, p.to_string_lossy());
                    }
                } else if let Some(i) = a.strip_prefix("open-with:") {
                    if let Ok(n) = i.parse::<usize>() {
                        if let (Some(entry), Some(p)) = (self.open_with.get(n).cloned(), self.selected_path()) {
                            // v0.0.12 item N3: the shared launcher
                            // expands field codes, honours
                            // Terminal=/TryExec= and reports
                            // failures — the hand-rolled expansion
                            // that lived here is gone.
                            let file = p.to_string_lossy().to_string();
                            if markhor_core::apps::launch_entry(&entry, &[file], &[], "markhor-files").is_ok() {
                                println!("FILES_OPEN_WITH app={} path={}", entry.name, p.to_string_lossy());
                            }
                        }
                    }
                }
            }
        }
        self.draw();
    }

    /// Owner #16: a recursive search is live (This Folder /
    /// Everywhere scope with a query, not Trash/tag filter).
    fn search_active(&self) -> bool {
        !self.in_trash
            && self.tag_filter.is_none()
            && !self.search_text.trim().is_empty()
            && (self.search_recursive || self.search_everywhere)
    }

    fn entry_for(path: PathBuf) -> Entry {
        let md = std::fs::metadata(&path).ok();
        Entry {
            name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            is_dir: path.is_dir(),
            size: md.as_ref().map(|m| m.len()).unwrap_or(0),
            mtime: md
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            path,
        }
    }

    fn sort_entries(&mut self) {
        // Item I2 sorting: folders first (Minder behaviour),
        // then the chosen key; ascending flips the key order.
        // R9: lowercase keys computed ONCE per entry — the
        // comparator allocated two Strings per comparison
        // (~120k allocations sorting 5,000 files).
        let (sort, asc) = (self.sort, self.sort_asc);
        let keys: Vec<(String, String)> = self.entries.iter().map(|e| {
            (e.name.to_lowercase(),
             e.path.extension().map(|x| x.to_string_lossy().to_lowercase())
                 .unwrap_or_default())
        }).collect();
        let mut idx: Vec<usize> = (0..self.entries.len()).collect();
        idx.sort_by(|&ai, &bi| {
            let (a, b) = (&self.entries[ai], &self.entries[bi]);
            match (a.is_dir, b.is_dir) {
                (true, false) => return std::cmp::Ordering::Less,
                (false, true) => return std::cmp::Ordering::Greater,
                _ => {}
            }
            let ord = match sort {
                SortKey::Name => natural_cmp(&keys[ai].0, &keys[bi].0),
                SortKey::Date => a.mtime.cmp(&b.mtime),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Kind => keys[ai].1.cmp(&keys[bi].1)
                    .then_with(|| natural_cmp(&keys[ai].0, &keys[bi].0)),
            };
            if asc { ord } else { ord.reverse() }
        });
        let old = std::mem::take(&mut self.entries);
        let mut slots: Vec<Option<Entry>> = old.into_iter().map(Some).collect();
        self.entries = idx.into_iter()
            .map(|i| slots[i].take().expect("permutation")).collect();
    }

    /// Owner #16: schedule the recursive search on a worker
    /// thread (debounced 120 ms so a burst of keystrokes
    /// spawns one walk, not one per character). The UI
    /// thread never walks the tree or reads file contents —
    /// that synchronous walk+content scan in refresh() was
    /// the freeze. Previous results stay on screen with a
    /// "Searching…" status until the worker lands.
    fn schedule_search(&mut self) {
        self.search_gen += 1;
        self.search_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(120));
        self.search_running = true;
        self.scroll = 0;
        self.scroll_target = 0;
        let scope = if self.search_everywhere { "Everywhere".to_string() } else { self.dir.to_string_lossy().to_string() };
        self.set_status(format!("Searching \u{201c}{}\u{201d} in {}\u{2026}", self.search_text.trim(), scope));
        println!("FILES_SEARCH_SCHEDULED gen={} q={} everywhere={}", self.search_gen, self.search_text, self.search_everywhere);
    }

    /// Loop-tick: spawn the debounced search worker when due.
    fn spawn_search_if_due(&mut self) {
        let Some(due) = self.search_due else { return };
        if std::time::Instant::now() < due {
            return;
        }
        self.search_due = None;
        if !self.search_active() {
            self.search_running = false;
            return;
        }
        let gen = self.search_gen;
        let base = if self.search_everywhere { home() } else { self.dir.clone() };
        let query = self.search_text.trim().to_string();
        let show_hidden = self.show_hidden;
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let deadline = started + std::time::Duration::from_secs(10);
            let (mut found, mut truncated) =
                markhor_search::search_tree(&base, &query, 500, show_hidden, Some(deadline));
            // Content matches too (filename-only search
            // missed the word inside the file), bounded —
            // on this worker, never the UI thread.
            for p in content_matches(&base, &query, 500, show_hidden) {
                if !found.contains(&p) {
                    found.push(p);
                }
            }
            if found.len() > 500 {
                found.truncate(500);
                truncated = true;
            }
            let _ = tx.send(JobDone::Search {
                gen,
                paths: found,
                truncated,
                ms: started.elapsed().as_millis(),
            });
        });
    }

    /// Owner #16: where a search result lives, relative to
    /// the search scope ("Projects/Deep/Nested", or "in this
    /// folder" for direct children) — shown under/beside the
    /// name so same-named results are distinguishable.
    fn search_parent_label(&self, e: &Entry) -> String {
        let base = if self.search_everywhere { home() } else { self.dir.clone() };
        let parent = e.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        if parent == base {
            return "in this folder".into();
        }
        match parent.strip_prefix(&base) {
            Ok(rel) if !rel.as_os_str().is_empty() => {
                // Last two components fit the name column;
                // deeper paths ellipsise from the left.
                let comps: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                if comps.len() > 2 {
                    format!("…/{}", comps[comps.len() - 2..].join("/"))
                } else {
                    comps.join("/")
                }
            }
            _ => parent.to_string_lossy().to_string(),
        }
    }

    fn refresh(&mut self) {
        if self.search_active() {
            // Async (owner #16): keep current entries visible,
            // worker replaces them via poll_jobs.
            self.schedule_search();
            self.removable = scan_removable();
            return;
        }
        self.search_gen += 1; // invalidate any in-flight search
        self.search_due = None;
        self.search_running = false;
        self.search_truncated = false;
        self.search_result_count = 0;
        self.scroll = 0;
        self.scroll_target = 0;
        // Preserve selection by path across refreshes (ops that
        // remove items simply drop them from the selection).
        let prev_selected: Vec<PathBuf> = self.selected_paths();
        let prev_primary = self.selected_path();
        self.entries.clear();
        self.dir_error = None;
        let mk = Self::entry_for;
        if self.in_trash {
            let (files, _) = trash_dirs();
            match std::fs::read_dir(&files) {
                Ok(rd) => {
                    for e in rd.flatten() {
                        self.entries.push(mk(e.path()));
                    }
                }
                // A missing trash dir is just an empty trash;
                // any other error (permission) is surfaced.
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    self.dir_error = Some(format!("Trash cannot be read: {}", e));
                }
                Err(_) => {}
            }
        } else if self.tag_filter.is_some() {
            let tag = self.tag_filter.clone().unwrap();
            let q = self.search_text.to_lowercase();
            let mut paths: Vec<PathBuf> = self.tags.iter()
                .filter(|(_, ts)| ts.iter().any(|t| t == &tag))
                .map(|(p, _)| PathBuf::from(p))
                .filter(|p| p.exists())
                .filter(|p| {
                    q.is_empty()
                        || p.file_name()
                            .map(|n| n.to_string_lossy().to_lowercase().contains(&q))
                            .unwrap_or(false)
                })
                .collect();
            paths.sort();
            for p in paths {
                self.entries.push(mk(p));
            }
            println!("FILES_TAG_FILTER tag={} results={}", tag, self.entries.len());
        } else {
            match std::fs::read_dir(&self.dir) {
                Ok(rd) => {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().to_string();
                        if !self.show_hidden && name.starts_with('.') {
                            continue;
                        }
                        if !self.search_text.is_empty() && !name.to_lowercase().contains(&self.search_text.to_lowercase()) {
                            continue;
                        }
                        self.entries.push(mk(e.path()));
                    }
                }
                Err(e) => {
                    // Permission denied / deleted / unmounted
                    // must not look like an empty folder
                    // (round-4): label + status name it, and
                    // the New Folder CTA is suppressed below.
                    let msg = dir_error_label(&self.dir, &e);
                    println!("FILES_DIR_ERROR dir={} err={}", self.dir.display(), e);
                    self.status = msg.clone();
                    self.dir_error = Some(msg);
                }
            }
        }
        self.sort_entries();
        if let Some(name) = &self.smart_active {
            println!("FILES_SMART_RESULTS name={} results={}", name, self.entries.len());
        }
        self.removable = scan_removable();
        self.selection = prev_selected.iter().filter_map(|p| self.entries.iter().position(|e| &e.path == p)).collect();
        self.selected = prev_primary.and_then(|p| self.entries.iter().position(|e| e.path == p))
            .or_else(|| self.selection.iter().next().copied());
        if self.selection.is_empty() {
            self.anchor = None;
        }
        self.entries_gen = self.entries_gen.wrapping_add(1);
    }

    /// R41: follow a rename/move in favourites+tags.
    fn rekey_meta(&mut self, from: &Path, to: &Path) {
        if rekey_meta(&mut self.favourites, &mut self.tags, from, to) {
            self.save_meta();
        }
    }
    fn save_meta(&self) {
        let favourites: Vec<String> = {
            self.favourites.iter().map(|p| p.to_string_lossy().to_string()).collect()
        };
        let value = serde_json::json!({
            "favourites": favourites,
            "tags": self.tags,
        });
        if let Ok(text) = serde_json::to_string_pretty(&value) {
            // R43: atomic — a crash mid-write tore the
            // whole favourites/tags store.
            let _ = markhor_core::write_atomic(&meta_path(), &text);
        }
    }

    fn save_ui(&mut self) {
        // Keep the active tab snapshot (and thus the persisted
        // tab set) in step with the live fields.
        self.capture_active_tab();
        let mut value = serde_json::json!({
            "sidebar_width": self.sidebar_w,
            "view": self.view.name(),
            "sort": self.sort.name(),
            "sort_asc": self.sort_asc,
            "icon_size": self.icon_size,
            "group": self.group.map(|g| g.name()).unwrap_or("none"),
            "show_hidden": self.show_hidden,
        });
        if let (Some(obj), Some(tabs)) = (value.as_object_mut(), self.tabset.ui_json().as_object()) {
            for (k, v) in tabs {
                obj.insert(k.clone(), v.clone());
            }
        }
        let path = markhor_core::config_file("files-ui.toml");
        let _ = markhor_core::write_toml_json(&path, &value);
    }

    fn tags_for(&self, path: &Path) -> Vec<String> {
        self.tags.get(&path.to_string_lossy().to_string()).cloned().unwrap_or_default()
    }

    fn content_top(&self) -> i32 {
        let m = &self.theme.metrics;
        TAB_BAR_Y + m.spacing_xl + m.spacing_xs + m.spacing_xs
    }

    /// The tab bar strip (always shown, so the + button is
    /// discoverable): one pill per tab -- folder icon, folder
    /// name, close x -- plus a + button after the last tab.
    /// Token colours only; the active pill is the surface fill
    /// with a border and semibold label, inactive pills are a
    /// translucent surface with secondary text (light + dark
    /// come from the theme). At the default 900px window /
    /// 190px sidebar: strip y=80..108, pills y=83 h=22 starting
    /// x=202, one tab is 220 wide (close x at x=398..418), the
    /// + button follows at x=426 w=28.
    fn draw_tab_bar(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32) {
        let sw = self.sidebar_w;
        let strip_h = m.spacing_xl + m.spacing_xs;
        fill_rect(ctx, sw as f64, TAB_BAR_Y as f64, (w - sw) as f64, strip_h as f64, t.colors.c(&t.colors.surface).with_alpha(0.5));
        fill_rect(ctx, sw as f64, (TAB_BAR_Y + strip_h - 1) as f64, (w - sw) as f64, 1.0, t.colors.c(&t.colors.border).with_alpha(0.6));
        let pill_y = TAB_BAR_Y + 3;
        let pill_h = strip_h - 6;
        let gap = m.spacing_xs;
        let plus_w = 28;
        let x0 = sw + m.spacing_md;
        let n = self.tabset.tabs.len();
        // Overflow (v0.0.26): pills never shrink below the
        // readable minimum (spacing_xl * 5 = 120 at default
        // metrics); extra tabs hide behind the \u{00bb} button
        // after the + button. At 900px/190px sidebar the strip
        // fits 5 pills (127 wide); a 6th tab overflows to 5
        // visible pills of 121 + plus (x=827) + \u{00bb} (x=859).
        let min_w = m.spacing_xl * 5;
        let avail = w - x0 - m.spacing_md;
        let (visible, tab_w, hidden) = tab_layout(avail, n, self.tabset.active, min_w, gap, plus_w);
        let marker = format!("visible={} hidden={} count={} active={}", visible.len(), hidden.len(), n, self.tabset.active);
        if !hidden.is_empty() && marker != self.overflow_marker {
            println!("FILES_TAB_OVERFLOW {}", marker);
        }
        self.overflow_marker = marker;
        // Snapshot labels first: draw_icon needs &mut self.
        let labels: Vec<(usize, String, bool, bool, &'static str)> = visible
            .iter()
            .map(|&i| {
                let tab = &self.tabset.tabs[i];
                (i, tab.label(), tab.in_trash, i == self.tabset.active, folder_icon_for_path(&tab.dir))
            })
            .collect();
        let drag_tab = self.drag.as_ref().and_then(|d| {
            if d.active {
                d.target.as_ref().and_then(|t| t.4.strip_prefix("tab:")).and_then(|v| v.parse::<usize>().ok())
            } else {
                None
            }
        });
        let mut x = x0;
        for (i, label, in_trash, active, tab_icon) in labels.iter() {
            markhor_render::fill_rounded(
                ctx,
                x as f64,
                pill_y as f64,
                tab_w as f64,
                pill_h as f64,
                m.control_radius,
                if drag_tab == Some(*i) {
                    t.colors.c(&t.colors.selection).with_alpha(0.55)
                } else if *active {
                    t.colors.c(&t.colors.surface)
                } else {
                    t.colors.c(&t.colors.surface).with_alpha(0.45)
                },
            );
            if *active || drag_tab == Some(*i) {
                markhor_render::stroke_rounded(
                    ctx,
                    x as f64,
                    pill_y as f64,
                    tab_w as f64,
                    pill_h as f64,
                    m.control_radius,
                    if drag_tab == Some(*i) { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) },
                    if drag_tab == Some(*i) { 2.0 } else { 1.0 },
                );
            }
            self.icons.draw_icon(ctx, if *in_trash { "trash" } else { tab_icon }, label, (x + 8) as f64, (pill_y + 3) as f64, 16.0);
            // R290: shared icon-label gap (was x+28, 4px)
            let label_x = markhor_appkit::icon_label_x((x + 8) as f64, 16.0, m);
            markhor_appkit::draw_tab_label(ctx, label_x, pill_y as f64,
                (tab_w as f64 - (label_x - x as f64) - 28.0).max(1.0), pill_h as f64, label, *active, m, t);
            markhor_appkit::draw_tab_close(ctx, (x + tab_w - 24) as f64,
                pill_y as f64, 20.0, pill_h as f64, *active, m, t);
            self.hits.push(Hit { x, y: pill_y, w: tab_w, h: pill_h, action: format!("tab:{}", i) });
            // Pushed after the tab hit so the rev() hit search
            // finds the close x first.
            self.hits.push(Hit { x: x + tab_w - 24, y: pill_y + 1, w: 20, h: pill_h - 2, action: format!("tab-close:{}", i) });
            x += tab_w + gap;
        }
        markhor_render::fill_rounded(ctx, x as f64, pill_y as f64, plus_w as f64, pill_h as f64, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.45));
        markhor_appkit::draw_tab_new_glyph(ctx, x as f64, pill_y as f64, plus_w as f64, pill_h as f64, "+", m, t);
        self.hits.push(Hit { x, y: pill_y, w: plus_w, h: pill_h, action: "tab-new".into() });
        x += plus_w + gap;
        if !hidden.is_empty() {
            markhor_render::fill_rounded(ctx, x as f64, pill_y as f64, plus_w as f64, pill_h as f64, m.control_radius, t.colors.c(&t.colors.surface).with_alpha(0.45));
            markhor_appkit::draw_tab_new_glyph(ctx, x as f64, pill_y as f64, plus_w as f64, pill_h as f64, "\u{00bb}", m, t);
            self.hits.push(Hit { x, y: pill_y, w: plus_w, h: pill_h, action: "tab-overflow".into() });
        }
    }

    /// The \u{00bb} overflow menu: the hidden tabs, by title;
    /// choosing one switches to it (and the visible window
    /// re-anchors to include it).
    fn open_overflow_menu(&mut self) {
        let m = self.theme.metrics.clone();
        let avail = self.w - (self.sidebar_w + m.spacing_md) - m.spacing_md;
        let (_, _, hidden) = tab_layout(avail, self.tabset.tabs.len(), self.tabset.active, m.spacing_xl * 5, m.spacing_xs, 28);
        if hidden.is_empty() {
            return;
        }
        let items: Vec<markhor_appkit::MenuItem> = hidden
            .iter()
            .map(|&i| markhor_appkit::MenuItem::new(&self.tabset.tabs[i].label(), &format!("tab:{}", i)))
            .collect();
        // Anchor under the overflow button hit, in root coords.
        let (hx, hy) = self
            .hits
            .iter()
            .rev()
            .find(|hh| hh.action == "tab-overflow")
            .map(|hh| (hh.x, hh.y + hh.h))
            .unwrap_or((self.w - 40, TAB_BAR_Y + m.spacing_xl + m.spacing_xs));
        let root = markhor_x11::root(&self.conn, self.screen);
        let (rx, ry) = self
            .conn
            .translate_coordinates(self.win, root, hx as i16, hy as i16)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (r.dst_x as i32, r.dst_y as i32))
            .unwrap_or((hx, hy));
        println!(
            "FILES_TAB_OVERFLOW_MENU hidden={} titles={}",
            hidden.len(),
            hidden.iter().map(|&i| self.tabset.tabs[i].label()).collect::<Vec<_>>().join(",")
        );
        self.menu.open(&self.conn, rx, ry, items);
    }

    /// Real thumbnail at up to `px` on the long edge, via
    /// the shared image loader (PNG/JPEG/WebP in-process,
    /// GIF/BMP via its fallback). Batch C: was PNG-only at
    /// full resolution — JPEGs showed a generic icon and a
    /// 12 MP PNG was decoded whole for a 52 px tile. 256 px
    /// covers grid (<=96) and gallery strip at 2x+ for
    /// crispness; Quick Peek/gallery preview ask for 1024.
    fn thumbnail_sized(&mut self, path: &Path, px: i32) -> Option<cairo::ImageSurface> {
        // R113: key includes mtime+size — an edited image
        // (rotate/crop changes aspect too) served the stale
        // thumbnail until restart. One stat per visible row
        // on draw; scene caching bounds redraws.
        let meta = std::fs::metadata(path).ok();
        let mtime = meta.as_ref().and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos()).unwrap_or(0);
        let size = meta.map(|m| m.len()).unwrap_or(0);
        let key = (path.to_path_buf(), px, mtime, size);
        if let Some(c) = self.thumb_cache.get(&key) {
            return c.clone();
        }
        let result = if is_thumbnail_image(path) {
            markhor_appkit::load_image_cached(path, px)
        } else {
            None
        };
        if self.thumb_cache.len() >= 200 {
            self.thumb_cache.clear();
        }
        self.thumb_cache.insert(key, result.clone());
        result
    }

    fn thumbnail(&mut self, path: &Path) -> Option<cairo::ImageSurface> {
        self.thumbnail_sized(path, 256)
    }

    /// One entry's visual in a square box: real thumbnail
    /// for images (contain-fit, centred), type/folder icon
    /// otherwise. Shared by list, column and grid rows so
    /// every view shows the same proportion.
    fn draw_entry_visual(&mut self, ctx: &cairo::Context, e: &Entry, x: f64, y: f64, box_px: f64) {
        let thumb = if e.is_dir { None } else { self.thumbnail(&e.path) };
        if let Some(img) = thumb {
            draw_thumbnail_contain(ctx, &img, x, y, box_px);
        } else if e.is_dir {
            self.icons.draw_icon(ctx, icon_name_for(e), &e.name, x, y, box_px);
        } else {
            // File-type icons are portrait pages; the shared
            // area-cap scale grows them to 98% of the slot
            // height, so PDF/ODG read tall beside folders.
            // Contain them in a 90% slot, bottom-aligned with
            // the folder baseline, uniform scale (no stretch).
            let (dx, dy, size) = file_icon_slot(box_px);
            self.icons.draw_icon(ctx, icon_name_for(e), &e.name, x + dx, y + dy, size);
        }
    }

    fn draw_tab_focus(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if let Some(fa) = &self.focused {
            if let Some(hit) = self.assemble_hits().iter().rev().find(|hh| &hh.action == fa) {
                let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom(hit.x as f64, hit.y as f64, hit.w as f64, hit.h as f64, m);
                markhor_appkit::stroke_focus_ring(ctx, rx, ry, rw, rh, rr, m, t);
            }
        }
    }

    /// v0.0.28 reduced profile: at most one full-window present
    /// per frame interval; extra draw requests coalesce into
    /// draw_pending, flushed by the event loop when due. Wheel
    /// bursts and hover motion were repainting 1100x700 per event.
    /// v0.0.53: Minder titlebar shows the current folder, not
    /// the binary name. WM_NAME was set once to "markhor-files" at
    /// startup and never updated (pre-scene-graph bug; the WM
    /// title node already invalidates on PropertyNotify).
    /// Synced from draw so navigation, tab switch, smart
    /// folders and Trash all publish through one path.
    fn sync_title(&mut self) {
        let title = if self.in_trash {
            "Trash".to_string()
        } else if let Some(name) = &self.smart_active {
            name.clone()
        } else {
            display_name(&self.dir)
        };
        if title != self.last_title {
            self.last_title = title.clone();
            markhor_x11::set_str_property(&self.conn, self.win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), &title);
            let _ = self.conn.flush();
            println!("FILES_TITLE {}", title);
        }
    }

    fn draw(&mut self) {
        let reduced = self
            .theme
            .metrics
            .reduced_performance(markhor_x11::comp_off(&self.conn, self.root));
        if reduced {
            let interval = self.theme.metrics.frame_interval_ms(true);
            if self.last_draw.elapsed() < std::time::Duration::from_millis(interval) {
                self.draw_pending = true;
                return;
            }
        }
        self.draw_now();
    }

    /// v0.0.39 retained scene: the window is described every
    /// frame as band nodes (sidebar / toolbar / tab bar /
    /// content background / status / overlay) plus, in icon
    /// and list views, one node per visible content row (and
    /// group header) and a scrollbar node. Unchanged bands
    /// neither repaint nor present; scrolling moves cached
    /// row rasters (only the clipped edge rows and newly
    /// entering rows repaint); a selection change repaints
    /// only the affected row(s) plus the toolbar/status
    /// bands whose contents actually depend on it. Present
    /// stays the changed-block diff (frame_present_changed),
    /// so presented pixels are never worse than the old
    /// full-repaint + block-diff path. Column view is one
    /// node per column and gallery is preview + metadata +
    /// one node per filmstrip item (v0.0.42); only the
    /// empty-list / empty-gallery states keep a single
    /// content node.
    ///
    /// Hit rects are stored per node, relative to the node
    /// bounds, so a moved-but-cached row keeps correct hits
    /// without repainting. Assembly order matches the old
    /// paint order (sidebar, toolbar, tab bar, content,
    /// scrollbar, status, overlay) so rev() hit search
    /// resolves overlaps exactly as before.
    fn draw_now(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        self.last_draw = std::time::Instant::now();
        self.sync_title();
        self.draw_pending = false;
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let sw = self.sidebar_w;
        let gy0 = self.content_top();
        let mut specs: Vec<NodeSpec> = Vec::new();
        // v0.0.167: clamp the sidebar offset so
        // unpinning / smart-folder deletion / a resize
        // cannot strand it past the end, and log its
        // geometry for the proof.
        {
            let counts = self.sidebar_counts();
            let g = sidebar_geom(sw, h, counts, self.side_scroll, &m);
            self.side_scroll = self.side_scroll.clamp(0, g.max_off);
            let g = sidebar_geom(sw, h, counts, self.side_scroll, &m);
            let log = format!(
                "pinned={} smart={} removable={} tags={} top={} view_h={} \
                 content_h={} max_off={} offset={} track_x={} thumb_y={} \
                 thumb_h={} pitch={} grid_scroll={}",
                counts.pinned, counts.smart, counts.removable, counts.tags,
                g.top, g.view_h, g.content_h, g.max_off, self.side_scroll,
                g.track_x, g.thumb_y, g.thumb_h, sidebar_pitch(&m), self.scroll);
            if log != self.side_log {
                println!("FILES_SIDEBAR {}", log);
                self.side_log = log;
            }
        }

        // Sidebar band.
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.i32(sw).i32(h).str(&self.dir.to_string_lossy()).bool(self.in_trash)
                .str(self.tag_filter.as_deref().unwrap_or(""))
                .str(self.smart_active.as_deref().unwrap_or(""));
            for (label, path) in self.places() {
                v.str(&label).str(&path.to_string_lossy());
            }
            for p in &self.favourites {
                v.str(&p.to_string_lossy()).bool(p.is_dir());
            }
            for def in &self.smart.folders {
                v.str(&def.name);
            }
            for (label, mp) in &self.removable {
                v.str(label).str(&mp.to_string_lossy());
            }
            v.str(&self.drag_target_action());
            // v0.0.167: offset + bar visibility repaint
            // the sidebar band (scrolling / fade).
            v.i32(self.side_scroll).bool(self.sidebar_scrollbar_shown(&m));
            specs.push(NodeSpec::new(1, Bounds::new(0, 0, sw, h), v.finish()));
        }
        // Toolbar band (back/forward, breadcrumbs, view
        // switcher, actions, search field).
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.i32(sw).i32(w).str(&self.dir.to_string_lossy()).bool(self.in_trash)
                .str(self.view.name())
                .str(&self.search_text).u64(self.search_cursor as u64)
                .bool(self.search_focus).bool(self.search_everywhere).bool(self.search_all_selected).bool(self.show_hidden);
            match &self.path_edit {
                Some(pe) => { v.str(&pe.text).u64(pe.cursor as u64).bool(pe.select_all).str(pe.error.as_deref().unwrap_or("")).u64(pe.completions as u64); }
                None => { v.str(""); }
            }
            match self.selected.and_then(|i| self.entries.get(i)) {
                Some(e) => {
                    v.str(&e.path.to_string_lossy())
                        .bool(self.favourites.contains(&e.path))
                        .str(&self.tags_for(&e.path).join(","));
                }
                None => {
                    v.str("");
                }
            }
            specs.push(NodeSpec::new(2, Bounds::new(sw, 0, w - sw, TAB_BAR_Y), v.finish()));
        }
        // Tab bar band.
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.i32(sw).i32(w).u64(self.tabset.active as u64);
            for tab in &self.tabset.tabs {
                v.str(&tab.label()).bool(tab.in_trash);
            }
            v.str(&self.drag_target_action());
            specs.push(NodeSpec::new(3, Bounds::new(sw, TAB_BAR_Y, w - sw, gy0 - TAB_BAR_Y), v.finish()));
        }

        // Content.
        let icon_mode = self.in_trash || self.view == FilesView::Icon;
        let list_mode = !self.in_trash && self.view == FilesView::List && !self.entries.is_empty();
        self.layout = FilesLayout::default();
        if icon_mode {
            self.build_icon_layout(&m, w, h, sw, gy0);
            specs.push(NodeSpec::new(4, Bounds::new(sw, gy0, w - sw, h - gy0 - 36), self.content_bg_version("icon")));
            self.push_row_specs(&mut specs);
            if let Some((tx, ty, th, _thumb_y, _thumb_h)) = self.layout.sb {
                let mut v = VersionBuilder::new();
                self.scene_common(&mut v);
                v.i32(self.scroll).i32(self.sb_max).i32(th);
                specs.push(NodeSpec::new(7, Bounds::new(tx, ty, 8, th), v.finish()));
            }
        } else if list_mode {
            self.build_list_layout(&m, w, h, sw, gy0);
            specs.push(NodeSpec::new(4, Bounds::new(sw, gy0, w - sw, h - gy0 - 36), self.content_bg_version("list")));
            {
                let mut v = VersionBuilder::new();
                self.scene_common(&mut v);
                v.i32(sw).i32(w).str(self.sort.name()).bool(self.sort_asc);
                specs.push(NodeSpec::new(8, Bounds::new(sw, gy0, w - sw, 25), v.finish()));
            }
            self.push_row_specs(&mut specs);
            if let Some((tx, ty, th, _thumb_y, _thumb_h)) = self.layout.sb {
                let mut v = VersionBuilder::new();
                self.scene_common(&mut v);
                v.i32(self.scroll).i32(self.sb_max).i32(th);
                specs.push(NodeSpec::new(7, Bounds::new(tx, ty, 8, th), v.finish()));
            }
        } else if self.view == FilesView::Column && !self.in_trash {
            self.sb_max = 0;
            self.sb_track = None;
            specs.push(NodeSpec::new(4, Bounds::new(sw, gy0, w - sw, h - gy0 - 36), self.content_bg_version("column")));
            self.build_column_nodes(&m, w, h, sw, gy0, &mut specs);
        } else if self.view == FilesView::Gallery && !self.in_trash && !self.entries.is_empty() {
            self.sb_max = 0;
            self.sb_track = None;
            specs.push(NodeSpec::new(4, Bounds::new(sw, gy0, w - sw, h - gy0 - 36), self.content_bg_version("gallery")));
            self.build_gallery_nodes(&m, w, h, sw, gy0, &mut specs);
        } else {
            // Empty list / empty gallery: one content node.
            self.sb_max = 0;
            self.sb_track = None;
            specs.push(NodeSpec::new(4, Bounds::new(sw, gy0, w - sw, h - gy0 - 36), self.content_single_version()));
        }

        // Status band.
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.i32(sw).i32(w).i32(h)
                .u64(self.entries.len() as u64)
                .u64(self.selection.len() as u64)
                .bool(self.in_trash)
                .str(self.smart_active.as_deref().unwrap_or(""))
                .str(&self.search_text).bool(self.search_recursive)
                .bool(self.search_running).bool(self.search_truncated)
                .u64(self.search_result_count as u64)
                .str(&self.dir.to_string_lossy())
                .str(&self.status)
                .str(self.sort.name()).bool(self.sort_asc)
                .str(self.view.name()).i32(self.icon_size);
            specs.push(NodeSpec::new(5, Bounds::new(sw, h - 36, w - sw, 36), v.finish()));
        }
        // Overlay band (focus ring, drag/XDND highlights,
        // progress, Quick Peek, dialogs): transparent raster
        // over everything; idle it is empty and cached.
        specs.push(NodeSpec::new(6, Bounds::new(0, 0, w, h), self.overlay_version()));

        self.frame_order = specs.iter().map(|s| s.id).collect();
        self.frame_bounds = specs.iter().map(|s| (s.id, s.bounds)).collect();
        let order = self.frame_order.clone();
        self.band_hits.retain(|id, _| order.contains(id));
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, &m, &t);
        });
        // Files content is a dense icon/text grid: comp-off
        // (the RDP path) diffing at half the repaint block
        // excludes the unchanged background between cells
        // (measured v0.0.39: files-scroll presented
        // 4.28 -> 3.47 Mpx, CPU unchanged; more, smaller
        // PutImage rects). Comp-on the extra damage rects
        // cost the compositor more than the pixels save
        // (38.73 vs 34.68 Mpx), so comp-on keeps the token.
        let block = if markhor_x11::comp_off(&self.conn, self.root) {
            (m.repaint_block_px / 2).max(8)
        } else {
            m.repaint_block_px
        };
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, block, &mut stats);
        self.scene = scene;
        self.hits = self.assemble_hits();
    }

    fn scene_common(&self, v: &mut markhor_render::scene::VersionBuilder) {
        v.u64(self.theme.generation)
            .str(&self.theme.theme.mode)
            .str(&self.theme.theme.icon_theme)
            .bool(self.theme.metrics.mac_style_icons);
    }

    fn drag_target_action(&self) -> String {
        self.drag
            .as_ref()
            .filter(|d| d.active)
            .and_then(|d| d.target.as_ref().map(|t| t.4.clone()))
            .unwrap_or_default()
    }

    fn hash_entry(v: &mut markhor_render::scene::VersionBuilder, e: &Entry) {
        v.str(&e.name)
            .str(&e.path.to_string_lossy())
            .bool(e.is_dir)
            .u64(e.size)
            .i64(e.mtime);
    }

    /// Entry pixels + every per-entry state the row painters
    /// read (selection, favourite star, tag dots, rename field).
    fn hash_entry_state(&self, v: &mut markhor_render::scene::VersionBuilder, i: usize) {
        v.bool(self.search_active());
        if let Some(e) = self.entries.get(i) {
            Self::hash_entry(v, e);
            v.bool(self.selection.contains(&i))
                .bool(self.favourites.contains(&e.path))
                .str(&self.tags_for(&e.path).join(","));
        }
        if let Some((ri, edit)) = &self.rename {
            if *ri == i {
                v.str(&edit.text).u64(edit.cursor as u64);
            }
        }
    }

    fn content_bg_version(&self, mode: &str) -> u64 {
        let mut v = markhor_render::scene::VersionBuilder::new();
        self.scene_common(&mut v);
        v.str(mode).bool(self.in_trash).bool(self.entries.is_empty());
        if self.entries.is_empty() {
            v.str(&self.empty_label());
        }
        v.finish()
    }

    /// Column/gallery/empty-list content: generous fingerprint
    /// of everything those painters read, including ancestor
    /// directory listings for column view (read from disk, as
    /// the painter does).
    fn content_single_version(&self) -> u64 {
        let mut v = markhor_render::scene::VersionBuilder::new();
        self.scene_common(&mut v);
        v.str(self.view.name())
            .bool(self.in_trash)
            .str(&self.dir.to_string_lossy())
            .i32(self.scroll)
            .i32(self.icon_size)
            .str(self.sort.name()).bool(self.sort_asc)
            .str(self.group.map(|g| g.name()).unwrap_or(""))
            .str(&self.search_text)
            .str(&self.empty_label());
        v.u64(self.selected.map(|i| i as u64 + 1).unwrap_or(0));
        for i in 0..self.entries.len() {
            self.hash_entry_state(&mut v, i);
        }
        if self.view == FilesView::Column && !self.in_trash {
            let mut current = PathBuf::new();
            for component in self.dir.components() {
                current.push(component.as_os_str());
                if current != self.dir {
                    if let Some(parent) = current.parent() {
                        for e in read_entries_for(parent, self.show_hidden) {
                            Self::hash_entry(&mut v, &e);
                        }
                    }
                }
            }
        }
        v.finish()
    }

    fn overlay_version(&self) -> u64 {
        let mut v = markhor_render::scene::VersionBuilder::new();
        self.scene_common(&mut v);
        // Window/sidebar size are NOT hashed: bounds resize
        // repaints on w/h change, and a sidebar-only resize
        // does not move overlay pixels (the focus-ring rect
        // below is hashed, dialogs centre on w/h).
        v.str(self.focused.as_deref().unwrap_or(""));
        if let Some(fa) = &self.focused {
            if let Some(hit) = self.assemble_hits().iter().rev().find(|hh| &hh.action == fa) {
                v.i32(hit.x).i32(hit.y).i32(hit.w).i32(hit.h);
            }
        }
        match &self.xdnd_hover {
            Some(hover) => {
                v.bool(true).bool(hover.accept);
                match hover.rect {
                    Some((x, y, w, h)) => { v.i32(x).i32(y).i32(w).i32(h); }
                    None => { v.i32(-1); }
                }
            }
            None => { v.bool(false); }
        }
        match &self.drag {
            Some(d) if d.active => {
                v.bool(true).i32(d.cur.0).i32(d.cur.1).bool(self.ghost.is_none())
                    .u64(d.paths.len() as u64);
                if let Some(p) = d.paths.first() {
                    v.str(&p.to_string_lossy());
                }
                match &d.target {
                    Some((x, y, w, h, a)) => { v.i32(*x).i32(*y).i32(*w).i32(*h).str(a); }
                    None => { v.str(""); }
                }
            }
            _ => { v.bool(false); }
        }
        match &self.progress {
            Some(p) => {
                v.str(&p.label)
                    .u64(p.done.load(std::sync::atomic::Ordering::Relaxed))
                    .u64(p.total);
            }
            None => { v.str(""); }
        }
        match self.quicklook.and_then(|qi| self.entries.get(qi)) {
            Some(e) => { Self::hash_entry(&mut v, e); v.i32(self.ql_scroll); }
            None => { v.str(""); }
        }
        match &self.dialog {
            Some(Dialog::Confirm { title, body, .. }) => {
                v.str("confirm").str(title).str(body);
            }
            Some(Dialog::Prompt { kind, edit, error }) => {
                v.str("prompt").u64(match kind { PromptKind::GoTo => 0, PromptKind::Connect => 1, PromptKind::NewTag => 2 })
                    .str(&edit.text).u64(edit.cursor as u64).str(error);
            }
            Some(Dialog::Smart { idx, fields, focus, error }) => {
                v.str("smart").u64(idx.map(|i| i as u64 + 1).unwrap_or(0))
                    .u64(*focus as u64).str(error);
                for f in fields {
                    v.str(&f.text).u64(f.cursor as u64);
                }
            }
            Some(Dialog::Info { title, rows }) => {
                v.str("info").str(title).u64(rows.len() as u64);
            }
            None => { v.str(""); }
        }
        // Lasso rect repaints the overlay as it moves.
        match &self.lasso {
            Some((a, b, _)) => { v.i32(a.0).i32(a.1).i32(b.0).i32(b.1); }
            None => { v.i32(-1); }
        }
        v.finish()
    }

    /// Icon-grid layout (geometry only; painting is per row
    /// node). Also clamps scroll and sets sb_max/sb_track,
    /// exactly as the old full repaint did.
    fn build_icon_layout(&mut self, m: &markhor_theme::Metrics, w: i32, h: i32, sw: i32, gy0: i32) {
        let gx0 = sw + m.spacing_lg;
        let arabic = self.entries.iter().any(|e| markhor_core::i18n::has_arabic_script(&e.name));
        let (cell_w, cell_h) = grid_cell_script(self.icon_size, m, arabic);
        let cols = ((w - gx0 - 8) / cell_w).max(1);
        let rows_total = (self.entries.len() as i32 + cols - 1) / cols;
        let content_h = rows_total * cell_h;
        let view_h = h - gy0 - 8;
        let max_scroll = (content_h - view_h).max(0);
        self.sb_max = max_scroll;
        self.scroll_target = self.scroll_target.clamp(0, max_scroll);
        self.scroll = self.scroll.clamp(0, max_scroll);
        // R9: bands only for rows near the viewport
        // (one row of margin). Building a band + cell Vec
        // for EVERY row of a 5,000-file folder on every
        // draw frame was the large-folder scroll cost;
        // push_row_specs/paint only ever use visible
        // bands. The walk itself is now allocation-free
        // (cached order/labels).
        let (order, labels) = self.display_order_cached();
        let vis_top = gy0 + self.scroll - cell_h;
        let vis_bottom = h - 36 + self.scroll + cell_h;
        let mut bands: Vec<RowBand> = Vec::new();
        let mut row_y = gy0;
        let mut col = 0i32;
        let mut last_group = "";
        let mut cells: Vec<(usize, i32)> = Vec::new();
        let mut cells_first_pos = 0usize;
        let mut cells_y = gy0;
        let mut row_open = false;
        for (pos, &i) in order.iter().enumerate() {
            if self.group.is_some() {
                let g = labels[i].as_str();
                if g != last_group {
                    if row_open {
                        if cells_y + cell_h > vis_top && cells_y < vis_bottom {
                            bands.push(RowBand { id: 1_000 + cells_first_pos as u64, y_abs: cells_y, h: cell_h, kind: RowKind::Icon(std::mem::take(&mut cells)) });
                        } else {
                            cells.clear();
                        }
                        row_y += cell_h;
                        col = 0;
                        row_open = false;
                    }
                    if row_y + m.menu_item_height > vis_top && row_y < vis_bottom {
                        bands.push(RowBand { id: 100_000 + pos as u64, y_abs: row_y, h: m.menu_item_height, kind: RowKind::Header(g.to_string(), false) });
                    }
                    row_y += m.menu_item_height;
                    last_group = g;
                }
            }
            if !row_open {
                row_open = true;
                cells_first_pos = pos;
                cells_y = row_y;
            }
            if cells_y + cell_h > vis_top && cells_y < vis_bottom {
                cells.push((i, gx0 + col * cell_w));
            }
            col += 1;
            if col >= cols {
                if cells_y + cell_h > vis_top && cells_y < vis_bottom {
                    bands.push(RowBand { id: 1_000 + cells_first_pos as u64, y_abs: cells_y, h: cell_h, kind: RowKind::Icon(std::mem::take(&mut cells)) });
                } else {
                    cells.clear();
                }
                col = 0;
                row_y += cell_h;
                row_open = false;
            }
        }
        if row_open && cells_y + cell_h > vis_top && cells_y < vis_bottom {
            bands.push(RowBand { id: 1_000 + cells_first_pos as u64, y_abs: cells_y, h: cell_h, kind: RowKind::Icon(cells) });
        }
        // Grouped content is taller than rows_total*cell_h
        // (headers); the old sb_max stranded the last
        // group below the scroll range.
        let total_h = if row_open { row_y + cell_h } else { row_y };
        if self.group.is_some() {
            self.sb_max = (total_h - gy0 - view_h).max(0);
            self.scroll_target = self.scroll_target.clamp(0, self.sb_max);
            self.scroll = self.scroll.clamp(0, self.sb_max);
        }
        // Scrollbar geometry (v0.0.8 tokens), as before.
        let show_sb = max_scroll > 0
            && match m.scrollbar_visibility.as_str() {
                "always" | "automatic" => true,
                "when-scrolling" => self.last_scroll.elapsed().as_millis() < 1200,
                _ => true,
            }
            ; // "always" = always while scrollable, never
              // a bar down a list that fits (2026-12-19)
        self.sb_track = None;
        let mut sb = None;
        if show_sb {
            let track_x = w - 12;
            let track_y = gy0;
            let track_h = view_h;
            // Shared thumb geometry (v0.0.65): the painted
            // thumb and the drag hit-test use one formula.
            let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(track_y, track_h, view_h, max_scroll, self.scroll);
            self.sb_track = Some((track_x, track_y, 8, track_h));
            sb = Some((track_x, track_y, track_h, thumb_y, thumb_h));
        }
        self.layout = FilesLayout {
            rows: bands,
            content_nodes: Vec::new(),
            cell_w,
            cell_h,
            gx0,
            clip: (sw, gy0, w - sw, (h - gy0 - 36).max(0)),
            sb,
        };
    }

    /// List-view layout: header band is a separate node; rows
    /// and group headers are row bands clipped under it.
    fn build_list_layout(&mut self, m: &markhor_theme::Metrics, w: i32, h: i32, sw: i32, gy0: i32) {
        let gx0 = sw + m.spacing_lg;
        // R9: cached order/labels + visible bands only
        // (see build_icon_layout).
        let (order, labels) = self.display_order_cached();
        let row_h = file_row_geom(m).pitch;
        let vis_top = gy0 + self.scroll - row_h;
        let vis_bottom = h - 36 + self.scroll + row_h;
        let mut bands: Vec<RowBand> = Vec::new();
        let mut y = gy0 + 30;
        let mut last_group = "";
        for (pos, &i) in order.iter().enumerate() {
            if self.group.is_some() {
                let g = labels[i].as_str();
                if g != last_group {
                    if y + 24 > vis_top && y < vis_bottom {
                        bands.push(RowBand { id: 200_000 + pos as u64, y_abs: y, h: 24, kind: RowKind::Header(g.to_string(), true) });
                    }
                    y += m.spacing_xl;
                    last_group = g;
                }
            }
            if y + row_h > vis_top && y < vis_bottom {
                bands.push(RowBand { id: 2_000 + pos as u64, y_abs: y, h: row_h, kind: RowKind::List(i) });
            }
            y += row_h;
        }
        self.sb_max = (y - (h - 36)).max(0);
        self.scroll_target = self.scroll_target.clamp(0, self.sb_max);
        self.scroll = self.scroll.clamp(0, self.sb_max);
        // v0.0.65: list view gets the scrollbar it never drew
        // (sb_max was computed but no track/thumb was painted
        // or clickable, unlike icon view and macOS). Same
        // tokens, geometry and drag as icon view; the track
        // spans the row clip under the header.
        self.sb_track = None;
        let mut sb = None;
        let show_sb = self.sb_max > 0
            && match m.scrollbar_visibility.as_str() {
                "always" | "automatic" => true,
                "when-scrolling" => self.last_scroll.elapsed().as_millis() < 1200,
                _ => true,
            }
            ;
        if show_sb {
            let track_x = w - 12;
            let track_y = gy0 + 25;
            let track_h = (h - gy0 - 61).max(0);
            let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(track_y, track_h, track_h, self.sb_max, self.scroll);
            self.sb_track = Some((track_x, track_y, 8, track_h));
            sb = Some((track_x, track_y, track_h, thumb_y, thumb_h));
        }
        self.layout = FilesLayout {
            rows: bands,
            content_nodes: Vec::new(),
            cell_w: 0,
            cell_h: row_h,
            gx0,
            clip: (sw, gy0 + 25, w - sw, (h - gy0 - 61).max(0)),
            sb,
        };
    }

    /// Row/header specs: bounds clipped to the content clip
    /// rect; fully clipped bands get no node (they enter as
    /// new nodes when scrolled in). The version hashes the
    /// band's own inputs plus the clip offset, so interior
    /// rows move without repainting and only the two clipped
    /// edge bands repaint during a scroll.
    fn push_row_specs(&self, specs: &mut Vec<markhor_render::scene::NodeSpec>) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let (cx, cy, cw, ch) = self.layout.clip;
        for band in &self.layout.rows {
            let y = band.y_abs - self.scroll;
            let by = y.max(cy);
            let bh = (y + band.h).min(cy + ch) - by;
            if bh <= 0 {
                continue;
            }
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.i32(by - y).i32(band.h);
            match &band.kind {
                RowKind::Icon(cells) => {
                    v.str("icon").i32(self.icon_size).i32(self.layout.cell_w);
                    for &(i, cell_x) in cells {
                        v.i32(cell_x - cx);
                        self.hash_entry_state(&mut v, i);
                    }
                }
                RowKind::List(i) => {
                    v.str("list").i32(self.w - self.sidebar_w);
                    self.hash_entry_state(&mut v, *i);
                }
                RowKind::Header(label, is_list) => {
                    v.str("header").str(label).bool(*is_list);
                }
            }
            specs.push(NodeSpec::new(band.id, Bounds::new(cx, by, cw, bh), v.finish()));
        }
    }

    fn assemble_hits(&self) -> Vec<Hit> {
        let mut out = Vec::new();
        for id in &self.frame_order {
            if let Some(hits) = self.band_hits.get(id) {
                let (ox, oy) = self
                    .frame_bounds
                    .iter()
                    .find(|(i, _)| i == id)
                    .map(|(_, b)| (b.x, b.y))
                    .unwrap_or((0, 0));
                for hit in hits {
                    let mut hit = hit.clone();
                    hit.x += ox;
                    hit.y += oy;
                    out.push(hit);
                }
            }
        }
        out
    }

    /// Scene painter dispatch. The context is translated so
    /// painters keep using window coordinates; hits pushed
    /// during painting are stored relative to the node bounds.
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let bounds = self
            .frame_bounds
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, b)| *b)
            .unwrap_or(markhor_render::scene::Bounds::new(0, 0, self.w, self.h));
        ctx.save().unwrap();
        ctx.translate(-bounds.x as f64, -bounds.y as f64);
        let saved_hits = std::mem::take(&mut self.hits);
        match id {
            1 => self.paint_sidebar(ctx, m, t),
            2 => self.paint_toolbar(ctx, m, t),
            3 => {
                fill_rect(ctx, self.sidebar_w as f64, TAB_BAR_Y as f64, (self.w - self.sidebar_w) as f64, (self.content_top() - TAB_BAR_Y) as f64, t.colors.c(&t.colors.background));
                self.draw_tab_bar(ctx, m, t, self.w);
            }
            4 => self.paint_content(ctx, m, t),
            5 => {
                fill_rect(ctx, self.sidebar_w as f64, (self.h - 36) as f64, (self.w - self.sidebar_w) as f64, 36.0, t.colors.c(&t.colors.background));
                self.status_bar(ctx, m, t, self.w, self.h);
            }
            6 => {
                self.draw_tab_focus(ctx, m, t);
                self.draw_overlay(ctx, m, t, self.w, self.h);
            }
            7 => self.paint_scrollbar(ctx, m, t),
            8 => self.paint_list_header(ctx, m, t),
            _ if id >= 300_000 => self.paint_content_node(id, ctx, m, t),
            _ => self.paint_row(id, ctx, m, t),
        }
        let mut hits = std::mem::take(&mut self.hits);
        self.hits = saved_hits;
        for hit in &mut hits {
            hit.x -= bounds.x;
            hit.y -= bounds.y;
        }
        self.band_hits.insert(id, hits);
        ctx.restore().unwrap();
    }

    /// Empty-state next step shared by every view
    /// (round-3: only icon view had it; list/gallery/
    /// column were a bare caption). Plain empty folder
    /// gets hint + New Folder; an empty search gets the
    /// clear-search hint. (cx, label_y) = centre x and
    /// the empty-label y; button clamped above status.
    fn paint_empty_cta(&mut self, ctx: &cairo::Context,
                       m: &markhor_theme::Metrics,
                       t: &markhor_theme::Theme,
                       cx: i32, label_y: i32, area_x: i32,
                       area_w: i32, bottom: i32) {
        let plain_empty = !self.in_trash
            && self.dir_error.is_none()
            && self.smart_active.is_none()
            && self.tag_filter.is_none()
            && self.search_text.is_empty();
        if plain_empty {
            markhor_render::draw_text_box(ctx, area_x as f64,
                (label_y + 26) as f64, area_w as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                if area_w < 300 {
                    "Drop files here to get started."
                } else {
                    "Drop files here, or create a folder to get started."
                }, true);
            let bw = 140.min((area_w - 16).max(0));
            if bw < 60 { return; }
            let bx = (cx - bw / 2).clamp(area_x + 8,
                (area_x + area_w - bw - 8).max(area_x + 8));
            let by = (label_y + 54).min(bottom - 36);
            if by < label_y + 40 { return; }
            let (fill, ink) = t.colors.accent_pair();
            markhor_render::fill_rounded(ctx, bx as f64, by as f64,
                bw as f64, 28.0, m.control_radius, fill);
            markhor_render::draw_text_box_vcenter(ctx, bx as f64,
                by as f64, bw as f64, 28.0, &m.font_family,
                m.font_size, markhor_render::Weight::Semibold,
                ink, "New Folder", true);
            self.hits.push(Hit { x: bx, y: by, w: bw, h: 28,
                action: "new-folder".into() });
        } else if !self.search_text.is_empty() && !self.search_running {
            markhor_render::draw_text_box(ctx, area_x as f64,
                (label_y + 26) as f64, area_w as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Try a different search, or clear it to see everything.", true);
        }
    }

    fn paint_content(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let sw = self.sidebar_w;
        let gy0 = self.content_top();
        fill_rect(ctx, sw as f64, gy0 as f64, (w - sw) as f64, (h - gy0 - 36) as f64, t.colors.c(&t.colors.background));
        let icon_mode = self.in_trash || self.view == FilesView::Icon;
        let list_mode = !self.in_trash && self.view == FilesView::List && !self.entries.is_empty();
        if icon_mode {
            if self.entries.is_empty() {
                // Designed empty state (broken-spaces rule):
                // centred glyph + caption, never a bare blank.
                let ccx = (sw + w) / 2;
                let ccy = (gy0 + h) / 2 - 40;
                self.icons.draw_icon(ctx, if self.in_trash { "trash" } else { folder_icon_for_path(&self.dir.clone()) }, "", (ccx - 32) as f64, ccy as f64, 64.0);
                markhor_render::draw_text_box(ctx, sw as f64, (ccy + 76) as f64, (w - sw) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &self.empty_label(), true);
                // The empty state carries its next step
                // (round-2 audit: a bare caption, next action
                // only in the toolbar/right-click menu).
                self.paint_empty_cta(ctx, m, t, ccx, ccy + 76,
                    sw, w - sw, h - 48);
            }
        } else if list_mode {
            // Background only; header + rows are their own nodes.
        } else if self.view == FilesView::Column && !self.in_trash {
            // Background only; columns are their own nodes.
        } else if self.view == FilesView::Gallery && !self.in_trash && !self.entries.is_empty() {
            // Background only; preview/meta/items are nodes.
        } else if self.view == FilesView::List {
            self.draw_list(ctx, m, t, w, h, gy0);
        } else {
            self.draw_gallery(ctx, m, t, w, h, gy0);
        }
    }


    /// Column-view nodes (v0.0.42): geometry + versions here,
    /// painting in paint_column. Column identity is its
    /// position; navigating changes the final column's
    /// list_dir/entries in the version, so it repaints.
    fn build_column_nodes(&mut self, m: &markhor_theme::Metrics, w: i32, h: i32, _sw: i32, top: i32, specs: &mut Vec<markhor_render::scene::NodeSpec>) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gx0 = self.sidebar_w + m.spacing_lg;
        let col_w = 216;
        let gap = 8;
        let max_cols = ((w - gx0 - 8) / (col_w + gap)).max(1) as usize;
        let selected_path = self.selected.and_then(|i| self.entries.get(i)).map(|e| e.path.clone());
        let mut cols = column_dirs(&self.dir, selected_path);
        if cols.len() > max_cols {
            cols.drain(0..(cols.len() - max_cols));
        }
        let bottom = h - 36;
        let visible_rows = ((bottom - top) / file_row_geom(m).pitch).max(1) as usize;
        for (col_idx, (list_dir, selected_in_column, is_final)) in cols.into_iter().enumerate() {
            let x = gx0 + col_idx as i32 * (col_w + gap);
            // R9: final column borrows self.entries (was a
            // full clone per frame); the node below stores
            // only the visible slice.
            let owned_entries;
            let entries: &[Entry] = if is_final {
                &self.entries
            } else {
                owned_entries = read_entries_for(&list_dir, self.show_hidden);
                &owned_entries
            };
            // entries is the visible slice; selected_row is
        // slice-relative, entry_idx adds start back.
        let selected_row = selected_in_column.as_ref().and_then(|path| entries.iter().position(|e| &e.path == path));
            let start = match selected_row {
                Some(row) if row >= visible_rows => row + 1 - visible_rows,
                _ => 0,
            };
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.str("column").str(&list_dir.to_string_lossy()).bool(is_final)
                .str(selected_in_column.as_ref().map(|p| p.to_string_lossy()).as_deref().unwrap_or(""))
                .u64(start as u64).u64(visible_rows as u64);
            if is_final && entries.is_empty() {
                v.str(&self.empty_label());
            }
            // R9: hash only the visible window (+count);
            // hashing every entry of a large folder per
            // frame defeated the retained column node.
            v.u64(entries.len() as u64);
            for (entry_idx, e) in entries.iter().enumerate()
                .skip(start).take(visible_rows + 1) {
                Self::hash_entry(&mut v, e);
                v.bool(self.favourites.contains(&e.path))
                    .str(&self.tags_for(&e.path).join(","));
                if is_final {
                    v.bool(self.selection.contains(&entry_idx));
                    if let Some((ri, edit)) = &self.rename {
                        if *ri == entry_idx {
                            v.str(&edit.text).u64(edit.cursor as u64);
                        }
                    }
                }
            }
            let bx = if col_idx > 0 { x - gap } else { x };
            let bounds = Bounds::new(bx, top, col_w + (x - bx), bottom - top);
            let id = 300_000 + col_idx as u64;
            self.layout.content_nodes.push(ContentNode {
                id,
                bounds,
                kind: ContentKind::Column {
                    selected_in_column,
                    is_final,
                    entries: entries[start
                        ..(start + visible_rows).min(entries.len())].to_vec(),
                    start,
                    visible_rows,
                    x,
                    top,
                    bottom,
                    col_w,
                    separator: col_idx > 0,
                },
            });
            specs.push(NodeSpec::new(id, bounds, v.finish()));
        }
    }

    /// Gallery nodes (v0.0.42): preview, metadata, and one
    /// node per visible filmstrip item (id by entry index,
    /// so a strip shift moves cached rasters).
    fn build_gallery_nodes(&mut self, m: &markhor_theme::Metrics, w: i32, h: i32, _sw: i32, top: i32, specs: &mut Vec<markhor_render::scene::NodeSpec>) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gx0 = self.sidebar_w + m.spacing_lg;
        let content_w = w - gx0 - 16;
        let selected = self.selected.filter(|i| *i < self.entries.len()).unwrap_or(0);
        let preview_x = gx0 + 8;
        let preview_y = top + 4;
        let preview_w = content_w - 16;
        // Meta block (68px) must clear the filmstrip at
        // h-144: with the old h-178 preview the detail/tag
        // lines ran under the strip (hidden while gallery
        // was one node; the opaque item nodes exposed it).
        let preview_h = (h - 224 - preview_y).max(120);
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.str("gallery-preview");
            if let Some(e) = self.entries.get(selected) {
                Self::hash_entry(&mut v, e);
            }
            let bounds = Bounds::new(preview_x, preview_y, preview_w, preview_h);
            self.layout.content_nodes.push(ContentNode {
                id: 500_001,
                bounds,
                kind: ContentKind::GalleryPreview { selected, x: preview_x, y: preview_y, w: preview_w, h: preview_h },
            });
            specs.push(NodeSpec::new(500_001, bounds, v.finish()));
        }
        let meta_y = preview_y + preview_h + 12;
        {
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.str("gallery-meta");
            if let Some(e) = self.entries.get(selected) {
                Self::hash_entry(&mut v, e);
                v.bool(self.favourites.contains(&e.path))
                    .str(&self.tags_for(&e.path).join(","));
            }
            let bounds = Bounds::new(gx0, meta_y, content_w, 68);
            self.layout.content_nodes.push(ContentNode {
                id: 500_002,
                bounds,
                kind: ContentKind::GalleryMeta { selected, x: gx0, y: meta_y, w: content_w },
            });
            specs.push(NodeSpec::new(500_002, bounds, v.finish()));
        }
        let strip_y = h - 144;
        let item_w = 104;
        let item_h = 116;
        let visible = (content_w / (item_w + 6)).max(1) as usize;
        let start = if self.entries.len() <= visible {
            0
        } else if selected <= visible / 2 {
            0
        } else if selected + visible / 2 >= self.entries.len() {
            self.entries.len() - visible
        } else {
            selected - visible / 2
        };
        for visible_idx in 0..visible {
            let entry_idx = start + visible_idx;
            if entry_idx >= self.entries.len() {
                break;
            }
            let x = gx0 + visible_idx as i32 * (item_w + 6);
            let mut v = VersionBuilder::new();
            self.scene_common(&mut v);
            v.str("gallery-item").bool(entry_idx == selected);
            self.hash_entry_state(&mut v, entry_idx);
            let bounds = Bounds::new(x, strip_y, item_w, item_h);
            let id = 400_000 + entry_idx as u64;
            self.layout.content_nodes.push(ContentNode {
                id,
                bounds,
                kind: ContentKind::GalleryItem { entry_idx, x, y: strip_y, w: item_w, h: item_h },
            });
            specs.push(NodeSpec::new(id, bounds, v.finish()));
        }
    }

    fn paint_content_node(&mut self, id: u64, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let Some(node) = self.layout.content_nodes.iter().find(|n| n.id == id).cloned() else { return };
        // Opaque node background, like the row bands.
        fill_rect(ctx, node.bounds.x as f64, node.bounds.y as f64, node.bounds.w as f64, node.bounds.h as f64, t.colors.c(&t.colors.background));
        match &node.kind {
            ContentKind::Column { selected_in_column, is_final, entries, start, visible_rows, x, top, bottom, col_w, separator, .. } => {
                self.paint_column(ctx, m, t, *x, *top, *bottom, *col_w, *separator, selected_in_column, *is_final, entries, *start, *visible_rows);
            }
            ContentKind::GalleryPreview { selected, x, y, w, h } => {
                self.paint_gallery_preview(ctx, m, t, *selected, *x, *y, *w, *h);
            }
            ContentKind::GalleryMeta { selected, x, y, w } => {
                self.paint_gallery_meta(ctx, m, t, *selected, *x, *y, *w);
            }
            ContentKind::GalleryItem { entry_idx, x, y, w, h } => {
                self.paint_gallery_item(ctx, m, t, *entry_idx, *x, *y, *w, *h);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_column(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, x: i32, top: i32, bottom: i32, col_w: i32, separator: bool, selected_in_column: &Option<PathBuf>, is_final: bool, entries: &[Entry], start: usize, visible_rows: usize) {
        if separator {
            fill_rect(ctx, (x - 5) as f64, top as f64, 1.0, (bottom - top) as f64, t.colors.c(&t.colors.border).with_alpha(0.55));
        }
        let selected_row = selected_in_column.as_ref().and_then(|path| entries.iter().position(|e| &e.path == path));
        if entries.is_empty() && is_final {
            markhor_render::draw_text_box(ctx, x as f64, (top + 18) as f64, col_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &self.empty_label(), true);
            self.paint_empty_cta(ctx, m, t, x + col_w / 2,
                top + 18, x, col_w, bottom);
            return;
        }
        let rg = file_row_geom(m);
        for (visible_idx, entry) in entries.iter().take(visible_rows).enumerate() {
            let entry_idx = start + visible_idx;
            let y = top + visible_idx as i32 * rg.pitch;
            let is_selected = selected_row == Some(visible_idx) || (is_final && self.selection.contains(&entry_idx));
            if is_selected {
                markhor_render::fill_rounded(ctx, x as f64, y as f64, col_w as f64, rg.bubble_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
            }
            let entry = entry.clone();
            self.draw_entry_visual(ctx, &entry, (x + rg.icon_dx) as f64, (y + rg.icon_dy) as f64, rg.icon as f64);
            if is_final && self.rename.as_ref().map(|(ri, _)| *ri) == Some(entry_idx) {
                self.draw_rename_field(ctx, m, t, x + rg.text_dx - 2, y + 2, col_w - rg.text_dx - 6, rg.bubble_h - 4, false, rg.bubble_h - 4);
            } else {
                markhor_render::draw_text_box_vcenter(ctx, (x + rg.text_dx) as f64, y as f64, (col_w - rg.text_dx - 36) as f64, rg.bubble_h as f64, &m.font_family, m.file_list_text_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &entry.name, false);
            }
            if self.favourites.contains(&entry.path) {
                markhor_appkit::draw_favourite_star(ctx, (x + col_w - 36) as f64, y as f64, 16.0, rg.bubble_h as f64, m);
            }
            if let Some(tag) = self.tags_for(&entry.path).first() {
                markhor_appkit::draw_dot_label(ctx, (x + col_w - 14) as f64,
                    (y + rg.bubble_h / 2) as f64,
                    markhor_appkit::DOT_R_LARGE, tag_color(tag), tag, m);
            }
            let action = if is_final {
                format!("colentry:{}", entry_idx)
            } else {
                format!("colpath:{}", entry.path.to_string_lossy())
            };
            self.hits.push(Hit { x, y, w: col_w, h: rg.bubble_h, action });
        }
    }

    fn paint_gallery_preview(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, selected: usize, preview_x: i32, preview_y: i32, preview_w: i32, preview_h: i32) {
        let Some(entry) = self.entries.get(selected).cloned() else { return };
        markhor_render::fill_rounded(ctx, preview_x as f64, preview_y as f64, preview_w as f64, preview_h as f64, m.card_radius, t.colors.c(&t.colors.surface).with_alpha(0.5));
        let thumb = if entry.is_dir { None } else { self.thumbnail_sized(&entry.path, 1024) };
        if let Some(img) = thumb {
            draw_thumbnail_rect(ctx, &img, (preview_x + m.spacing_lg) as f64, (preview_y + m.spacing_lg) as f64, (preview_w - 2 * m.spacing_lg) as f64, (preview_h - 2 * m.spacing_lg) as f64);
        } else {
            // Same contain slot as the grid: a portrait page
            // icon centred, never stretched to the card.
            let (dx, dy, size) = if entry.is_dir { (0.0, 0.0, 112.0) } else { file_icon_slot(112.0) };
            self.icons.draw_icon(ctx, icon_name_for(&entry), &entry.name, preview_x as f64 + preview_w as f64 / 2.0 - 56.0 + dx, preview_y as f64 + preview_h as f64 / 2.0 - 56.0 + dy, size);
        }
    }

    fn paint_gallery_meta(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, selected: usize, gx0: i32, meta_y: i32, content_w: i32) {
        let Some(entry) = self.entries.get(selected).cloned() else { return };
        markhor_render::draw_text_box(ctx, gx0 as f64, meta_y as f64, content_w as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &entry.name, true);
        let detail = if entry.is_dir {
            "Folder".to_string()
        } else {
            let size = std::fs::metadata(&entry.path).map(|md| md.len()).unwrap_or(0);
            let ext = entry.path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_else(|| "File".into());
            format!("{} · {}", ext, fmt_bytes(size))
        };
        markhor_render::draw_text_box(ctx, gx0 as f64, (meta_y + 24) as f64, content_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &detail, true);
        let tags = self.tags_for(&entry.path);
        let meta_line = match (self.favourites.contains(&entry.path), tags.is_empty()) {
            (true, false) => format!("Favourite · Tags: {}", tags.join(", ")),
            (true, true) => "Favourite".to_string(),
            (false, false) => format!("Tags: {}", tags.join(", ")),
            (false, true) => "No tags".to_string(),
        };
        markhor_render::draw_text_box(ctx, gx0 as f64, (meta_y + 44) as f64, content_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &meta_line, true);
    }

    fn paint_gallery_item(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, entry_idx: usize, x: i32, strip_y: i32, item_w: i32, item_h: i32) {
        let Some(entry) = self.entries.get(entry_idx).cloned() else { return };
        let selected = self.selected.filter(|i| *i < self.entries.len()).unwrap_or(0);
        if entry_idx == selected || self.selection.contains(&entry_idx) {
            markhor_render::fill_rounded(ctx, x as f64, strip_y as f64, item_w as f64, item_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
        }
        // 64 px visual (was 52 in a 104-wide item),
        // spacing_sm from the top, label spacing_sm below.
        self.draw_entry_visual(ctx, &entry, (x + item_w / 2 - 32) as f64, (strip_y + m.spacing_sm) as f64, 64.0);
        if self.favourites.contains(&entry.path) {
            markhor_appkit::draw_favourite_star(ctx, (x + 6) as f64, strip_y as f64, 20.0, 24.0, m);
        }
        markhor_render::draw_text_multiline(ctx, (x + m.spacing_sm) as f64, (strip_y + m.spacing_sm + 64 + m.spacing_sm) as f64, (item_w - 2 * m.spacing_sm) as f64, &m.font_family, m.file_grid_label_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &entry.name, 2, true);
        self.hits.push(Hit { x, y: strip_y, w: item_w, h: item_h, action: format!("entry:{}", entry_idx) });
    }

    fn paint_scrollbar(&mut self, ctx: &cairo::Context, _m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let Some((track_x, track_y, track_h, thumb_y, thumb_h)) = self.layout.sb else { return };
        let (cx, cy, cw, ch) = self.layout.clip;
        ctx.save().unwrap();
        ctx.rectangle(cx as f64, cy as f64, cw as f64, ch as f64);
        ctx.clip();
        markhor_render::fill_rounded(ctx, track_x as f64 + 1.0, track_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, track_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.border).with_alpha(0.35));
        markhor_appkit::draw_scrollbar_thumb(ctx, track_x as f64 + 1.0, thumb_y as f64, thumb_h as f64, t);
        ctx.restore().unwrap();
    }

    fn paint_list_header(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, sw) = (self.w, self.sidebar_w);
        let top = self.content_top();
        fill_rect(ctx, sw as f64, top as f64, (w - sw) as f64, 25.0, t.colors.c(&t.colors.background));
        let gx0 = sw + m.spacing_lg;
        let content_w = w - gx0 - 16;
        let date_w = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Dec 14 2026, 14:51").0.round() as i32;
        let name_w = list_name_w(content_w, date_w);
        let cols: [(i32, &str, &str); 4] = [
            (gx0, "Name", "name"),
            (gx0 + name_w + 8, "Size", "size"),
            (gx0 + name_w + 108, "Kind", "kind"),
            (gx0 + name_w + 208, "Date Modified", "date"),
        ];
        let ft = files_text_geometry(w, sw, m.spacing_lg, m.spacing_sm, date_w);
        for (x, label, key) in cols {
            let arrow = if self.sort.name() == key { if self.sort_asc { " \u{2191}" } else { " \u{2193}" } } else { "" };
            // v0.0.149: header boxes before the next
            // column / the right margin.
            let max_w = match key {
                "name" => (name_w - m.spacing_sm).max(0) as f64,
                "size" => ft.size_max_w,
                "kind" => ft.kind_max_w,
                _ => ft.date_max_w,
            };
            markhor_appkit::draw_column_header(ctx, x as f64, top as f64, max_w, label, if arrow.is_empty() { None } else { Some(self.sort_asc) }, m, t);
            self.hits.push(Hit { x: x - 4, y: top, w: 100, h: 22, action: format!("ctx:sort:{}", key) });
        }
        markhor_appkit::draw_hairline_h(ctx, gx0 as f64, (top + 24) as f64, content_w as f64, t);
    }

    fn paint_row(&mut self, id: u64, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let Some(band) = self.layout.rows.iter().find(|b| b.id == id).cloned() else { return };
        let bounds = self
            .frame_bounds
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, b)| *b)
            .unwrap_or(markhor_render::scene::Bounds::new(0, 0, self.w, self.h));
        let (cx, cy, cw, ch) = self.layout.clip;
        ctx.save().unwrap();
        ctx.rectangle(cx as f64, cy as f64, cw as f64, ch as f64);
        ctx.clip();
        // Opaque row background: text keeps the same AA it had
        // on the old full-window surface.
        fill_rect(ctx, bounds.x as f64, bounds.y as f64, bounds.w as f64, bounds.h as f64, t.colors.c(&t.colors.background));
        let y = band.y_abs - self.scroll;
        match &band.kind {
            RowKind::Header(label, is_list) => {
                let ft = files_text_geometry(self.w, self.sidebar_w, m.spacing_lg, m.spacing_sm, 0);
                if *is_list {
                    markhor_render::draw_text_box_vcenter(ctx, self.layout.gx0 as f64, y as f64, ft.content_max_w, 24.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), label, false);
                } else {
                    markhor_render::draw_text_box(ctx, self.layout.gx0 as f64, (y + 4) as f64, ft.content_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), label, false);
                }
            }
            RowKind::Icon(cells) => {
                let (cell_w, cell_h) = (self.layout.cell_w, self.layout.cell_h);
                let inset = m.spacing_xs.max(0);
                for &(i, cell_x) in cells {
                    let Some(e) = self.entries.get(i).cloned() else { continue };
                    if self.selection.contains(&i) {
                        markhor_render::fill_rounded(ctx, (cell_x + inset) as f64, (y + inset) as f64, (cell_w - 2 * inset) as f64, (cell_h - 2 * inset) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                    }
                    // Full chosen size, centred in the cell,
                    // spacing_md from the top (grid_cell).
                    let icon_px = self.icon_size.clamp(32, 96) as f64;
                    let icon_x = cell_x as f64 + (cell_w as f64 - icon_px) / 2.0;
                    let icon_y = y as f64 + m.spacing_md.max(0) as f64;
                    if self.favourites.contains(&e.path) {
                        markhor_render::draw_text_box(ctx, (cell_x + m.spacing_sm) as f64, (y + m.spacing_sm) as f64, (cell_w - 2 * m.spacing_sm).max(0) as f64, &m.font_family, 14.0, markhor_render::Weight::Bold, Rgba::rgb("#ff9f0a"), "\u{2605}", false);
                    }
                    for (tag_idx, tag) in self.tags_for(&e.path).iter().enumerate() {
                        let dot_x = cell_x + cell_w - m.spacing_md - tag_idx as i32 * 13;
                        markhor_appkit::draw_dot_label(ctx, dot_x as f64,
                            (y + m.spacing_md) as f64,
                            markhor_appkit::DOT_R_LARGE, tag_color(tag), tag, m);
                    }
                    self.draw_entry_visual(ctx, &e, icon_x, icon_y, icon_px);
                    let label_y = icon_y + icon_px + m.spacing_sm.max(0) as f64;
                    if self.rename.as_ref().map(|(ri, _)| *ri) == Some(i) {
                        self.draw_rename_field(ctx, m, t, cell_x + m.spacing_sm, label_y as i32 - 2, cell_w - 2 * m.spacing_sm, 24, true, (y + cell_h - inset) - (label_y as i32 - 2));
                    } else {
                        if self.search_active() {
                            markhor_render::draw_text_box(ctx, (cell_x + m.spacing_sm) as f64, label_y, (cell_w - 2 * m.spacing_sm) as f64, &m.font_family, m.file_grid_label_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &e.name, true);
                        } else {
                            // R10 Finder rule: icon labels wrap
                            // to two centred lines (cell already
                            // reserves 2.6x label height) instead
                            // of ellipsising to one ("file-0000...").
                            markhor_render::draw_text_multiline(ctx, (cell_x + m.spacing_sm) as f64, label_y, (cell_w - 2 * m.spacing_sm) as f64, &m.font_family, m.file_grid_label_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &e.name, 2, true);
                        }
                        if self.search_active() {
                            let label = self.search_parent_label(&e);
                            markhor_render::draw_text_box(ctx, (cell_x + m.spacing_sm) as f64, label_y + m.file_grid_label_size + 4.0, (cell_w - 2 * m.spacing_sm) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &label, true);
                        }
                    }
                    self.hits.push(Hit { x: cell_x + inset, y: y + inset, w: cell_w - 2 * inset, h: cell_h - 2 * inset, action: format!("entry:{}", i) });
                }
            }
            RowKind::List(i) => {
                let i = *i;
                if let Some(e) = self.entries.get(i).cloned() {
                    let gx0 = self.layout.gx0;
                    let content_w = self.w - gx0 - 16;
                    let date_w = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Dec 14 2026, 14:51").0.round() as i32;
                    let name_w = list_name_w(content_w, date_w);
                    let rg = file_row_geom(m);
                    if self.selection.contains(&i) {
                        markhor_render::fill_rounded(ctx, gx0 as f64, y as f64, content_w as f64, rg.bubble_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                    }
                    self.draw_entry_visual(ctx, &e, (gx0 + rg.icon_dx) as f64, (y + rg.icon_dy) as f64, rg.icon as f64);
                    if self.rename.as_ref().map(|(ri, _)| *ri) == Some(i) {
                        self.draw_rename_field(ctx, m, t, gx0 + rg.text_dx - 2, y + 2, name_w - rg.text_dx - 6, rg.bubble_h - 4, false, rg.bubble_h - 4);
                    } else {
                        markhor_render::draw_text_box_vcenter(ctx, (gx0 + rg.text_dx) as f64, y as f64, (name_w - rg.text_dx - 6) as f64, rg.bubble_h as f64, &m.font_family, m.file_list_text_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &e.name, false);
                        if self.search_active() {
                            // Owner #16: result's folder, muted,
                            // right after the name.
                            let (nw, _) = markhor_render::text_size(ctx, &m.font_family, m.file_list_text_size, markhor_render::Weight::Normal, &e.name);
                            let px = gx0 + rg.text_dx + nw as i32 + 10;
                            let avail = (gx0 + name_w - 6 - px).max(0);
                            if avail > 40 {
                                let label = self.search_parent_label(&e);
                                markhor_render::draw_text_box_vcenter(ctx, px as f64, y as f64, avail as f64, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &label, false);
                            }
                        }
                    }
                    let size = if e.is_dir { "\u{2014}".to_string() } else { fmt_bytes(e.size) };
                    let ft = files_text_geometry(self.w, self.sidebar_w, m.spacing_lg, m.spacing_sm, date_w);
                    markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 8) as f64, y as f64, ft.size_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &size, false);
                    let kind = if e.is_dir { "Folder".to_string() } else { e.path.extension().map(|x| x.to_string_lossy().to_uppercase()).unwrap_or_else(|| "File".into()) };
                    markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 108) as f64, y as f64, ft.kind_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &kind, false);
                    markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 208) as f64, y as f64, ft.date_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &fmt_unix_time(e.mtime), false);
                    for (tag_idx, tag) in self.tags_for(&e.path).iter().enumerate() {
                        markhor_appkit::draw_dot_label(ctx,
                            (gx0 + name_w - 14 - tag_idx as i32 * 13) as f64,
                            (y + rg.bubble_h / 2) as f64,
                            markhor_appkit::DOT_R_LARGE, tag_color(tag), tag, m);
                    }
                    self.hits.push(Hit { x: gx0, y, w: content_w, h: rg.bubble_h, action: format!("entry:{}", i) });
                }
            }
        }
        ctx.restore().unwrap();
    }

    fn paint_sidebar(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let sw = self.sidebar_w;
        fill_rect(ctx, 0.0, 0.0, sw as f64, h as f64, t.colors.c(&t.colors.background));
            // Sidebar: Favourites (fixed) / Pinned /
            // Smart Folders / Locations / Tags (scroll).
            fill_rect(&ctx, 0.0, 0.0, sw as f64, h as f64, t.colors.c(&t.colors.surface).with_alpha(0.65));
            let ft = files_text_geometry(w, sw, m.spacing_lg, m.spacing_sm, 0);
            let section = |ctx: &cairo::Context, y: i32, label: &str| {
                // v0.0.149: boxed inside the sidebar,
                // clear of the Smart Folders + button.
                markhor_appkit::draw_section_header(ctx, 16.0, y as f64, ft.sidebar_section_max_w, label, m, t);
            };
            let pitch = sidebar_pitch(m);
            let row_h = m.list_row_height;
            let mut y = m.spacing_md;
            section(&ctx, y, "Favourites");
            y += m.section_gap;
            for (label, path) in self.places() {
                if label == TRASH_PLACE {
                    continue;
                }
                let active = !self.in_trash && self.tag_filter.is_none() && self.smart_active.is_none() && path == self.dir;
                if active {
                    markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, row_h, m, t);
                }
                if self.drag.as_ref().map(|d| d.active && d.target.as_ref().map(|t| t.4 == format!("place:{}", label)).unwrap_or(false)).unwrap_or(false) {
                    markhor_appkit::draw_drop_ring(&ctx, 8.0, y as f64, (sw - 16) as f64, row_h as f64, m.selection_radius, t);
                }
                self.icons.draw_icon(&ctx, folder_icon_for_path(&path), &label, 16.0, (y + (row_h - m.file_sidebar_icon_size) / 2) as f64, m.file_sidebar_icon_size as f64);
                markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, ft.sidebar_row_max_w, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                self.hits.push(Hit { x: 8, y, w: sw - 16, h: row_h, action: format!("place:{}", label) });
                y += pitch;
            }
            // v0.0.167: Pinned -> Smart Folders ->
            // Locations -> Tags scroll in px, clipped
            // to the viewport below the fixed
            // Favourites (sidebar_geom). Rows outside
            // the viewport are skipped, partial rows
            // at the edges clip, and hits register
            // only the visible part so Tab/clicks/
            // drag targets never land on a row that
            // is not painted. At offset 0 with content
            // fitting, every row paints exactly where
            // it did before (no thumb).
            let sg = sidebar_geom(sw, h, self.sidebar_counts(), self.side_scroll, m);
            let side_off = self.side_scroll.clamp(0, sg.max_off);
            // Visible-part hit registration for a
            // scrolling row/header affordance.
            let side_hit = |hits: &mut Vec<Hit>, x: i32, y: i32, w: i32, hh: i32, action: String| {
                let hy = y.max(sg.top);
                let vh = (y + hh).min(sg.top + sg.view_h) - hy;
                if vh >= m.spacing_sm {
                    hits.push(Hit { x, y: hy, w, h: vh, action });
                }
            };
            ctx.save().unwrap();
            ctx.rectangle(0.0, sg.top as f64, sw as f64, sg.view_h as f64);
            ctx.clip();
            let mut y = sg.top - side_off;
            // Pinned user favourites (files.json), only when any.
            let favourite_paths: Vec<PathBuf> = self.favourites.clone();
            if !favourite_paths.is_empty() {
                y += SIDEBAR_SECTION_LEAD;
                section(&ctx, y, "Pinned");
                y += m.section_gap;
                for path in favourite_paths {
                    if y + pitch > sg.top && y < sg.top + sg.view_h {
                        let label = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string());
                        let active = !self.in_trash && path == self.dir;
                        if active {
                            markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, row_h, m, t);
                        }
                        if self.drag.as_ref().map(|d| d.active && d.target.as_ref().map(|t| t.4 == format!("favgo:{}", path.to_string_lossy())).unwrap_or(false)).unwrap_or(false) {
                            markhor_appkit::draw_drop_ring(&ctx, 8.0, y as f64, (sw - 16) as f64, row_h as f64, m.selection_radius, t);
                        }
                        self.icons.draw_icon(&ctx, icon_name_for_path(&path, path.is_dir()), &label, 16.0, (y + (row_h - m.file_sidebar_icon_size) / 2) as f64, m.file_sidebar_icon_size as f64);
                        markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, (sw - 60) as f64, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                        side_hit(&mut self.hits, 8, y, sw - 16, row_h, format!("favgo:{}", path.to_string_lossy()));
                    }
                    y += pitch;
                }
            }
            // Smart Folders (v0.0.26): always shown, with a +
            // affordance on the header and an honest empty row.
            y += SIDEBAR_SECTION_LEAD;
            section(&ctx, y, "Smart Folders");
            markhor_render::draw_text_box_vcenter(&ctx, (sw - 34) as f64, (y - 12) as f64, 22.0, 20.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "+", true);
            side_hit(&mut self.hits, sw - 36, y - 14, 26, 22, "smart-new".into());
            y += m.section_gap;
            if self.smart.folders.is_empty() {
                // v0.0.149: "No smart folders" measures
                // 180 at font_size 17 — wider than the
                // whole 190 sidebar less margins, so
                // it ellipsised ("No smart f..."). The
                // section header above already names
                // it; the empty row says "None yet"
                // and fits whole.
                if y + pitch > sg.top && y < sg.top + sg.view_h {
                    markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, ft.sidebar_row_max_w, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "None yet", false);
                    side_hit(&mut self.hits, 8, y, sw - 16, row_h, "smart-new".into());
                }
                y += pitch;
            } else {
                for (idx, def) in self.smart.folders.clone().iter().enumerate() {
                    if y + pitch > sg.top && y < sg.top + sg.view_h {
                        let active = self.smart_active.as_deref() == Some(def.name.as_str());
                        if active {
                            markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, row_h, m, t);
                        }
                        self.icons.draw_icon(&ctx, "folder", &def.name, 16.0, (y + (row_h - m.file_sidebar_icon_size) / 2) as f64, m.file_sidebar_icon_size as f64);
                        markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, (sw - 60) as f64, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &def.name, false);
                        side_hit(&mut self.hits, 8, y, sw - 16, row_h, format!("smart:{}", idx));
                    }
                    y += pitch;
                }
            }
            // Locations: Trash + removable mounts (eject).
            y += SIDEBAR_SECTION_LEAD;
            section(&ctx, y, "Locations");
            y += m.section_gap;
            {
                if y + pitch > sg.top && y < sg.top + sg.view_h {
                    if self.in_trash {
                        markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, row_h, m, t);
                    }
                    if self.drag.as_ref().map(|d| d.active && d.target.as_ref().map(|t| t.4 == format!("place:{}", TRASH_PLACE)).unwrap_or(false)).unwrap_or(false) {
                        markhor_appkit::draw_drop_ring(&ctx, 8.0, y as f64, (sw - 16) as f64, row_h as f64, m.selection_radius, t);
                    }
                    self.icons.draw_icon(&ctx, "trash", TRASH_PLACE, 16.0, (y + (row_h - m.file_sidebar_icon_size) / 2) as f64, m.file_sidebar_icon_size as f64);
                    markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, ft.sidebar_row_max_w, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), TRASH_PLACE, false);
                    side_hit(&mut self.hits, 8, y, sw - 16, row_h, format!("place:{}", TRASH_PLACE));
                }
                y += pitch;
            }
            for (label, mp) in self.removable.clone() {
                if y + pitch > sg.top && y < sg.top + sg.view_h {
                    let active = !self.in_trash && mp == self.dir;
                    if active {
                        markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, row_h, m, t);
                    }
                    if self.drag.as_ref().map(|d| d.active && d.target.as_ref().map(|t| t.4 == format!("favgo:{}", mp.to_string_lossy())).unwrap_or(false)).unwrap_or(false) {
                        markhor_appkit::draw_drop_ring(&ctx, 8.0, y as f64, (sw - 16) as f64, row_h as f64, m.selection_radius, t);
                    }
                    self.icons.draw_icon(&ctx, "drive-removable-media", &label, 16.0, (y + (row_h - m.file_sidebar_icon_size) / 2) as f64, m.file_sidebar_icon_size as f64);
                    markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, (sw - 86) as f64, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                    side_hit(&mut self.hits, 8, y, sw - 44, row_h, format!("favgo:{}", mp.to_string_lossy()));
                    markhor_render::draw_text_box_vcenter(&ctx, (sw - 34) as f64, y as f64, 22.0, row_h as f64, &m.font_family, 13.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "⏏", true);
                    side_hit(&mut self.hits, sw - 36, y, 26, row_h, format!("eject:{}", mp.to_string_lossy()));
                }
                y += pitch;
            }
            // Tags: click to filter, click again to clear.
            y += SIDEBAR_SECTION_LEAD;
            section(&ctx, y, "Tags");
            y += m.section_gap;
            for tag in all_tag_names(&self.tags) {
                let tag = tag.as_str();
                if y + sidebar_tag_pitch(m) > sg.top && y < sg.top + sg.view_h {
                    let active = self.tag_filter.as_deref() == Some(tag);
                    if active {
                        markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, 28, m, t);
                    }
                    markhor_render::set(&ctx, tag_color(tag));
                    ctx.arc(28.0, (y + 14) as f64, 6.0, 0.0, std::f64::consts::TAU);
                    let _ = ctx.fill();
                    markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_label_x(16.0, m.file_sidebar_icon_size as f64, m), y as f64, ft.sidebar_row_max_w, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), tag, false);
                    side_hit(&mut self.hits, 8, y, sw - 16, 28, format!("tagfilter:{}", tag));
                }
                y += sidebar_tag_pitch(m);
            }
            ctx.restore().unwrap();
            // v0.0.167 sidebar scrollbar thumb (shared
            // geometry with the press hit-test).
            if sg.max_off > 0 && self.sidebar_scrollbar_shown(m) {
                markhor_render::fill_rounded(
                    &ctx,
                    sg.track_x as f64,
                    sg.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W,
                    sg.thumb_h as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA),
                );
            }
    }
    fn paint_toolbar(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let sw = self.sidebar_w;
        // v0.0.222 toolbar tokens (see
        // toolbar_text_geometry); paint and hit
        // rects share these so they cannot drift.
        let tpad = m.toolbar_padding.max(0);
        let tgap = m.toolbar_gap.max(0);
        let _ = h;
        fill_rect(ctx, sw as f64, 0.0, (w - sw) as f64, TAB_BAR_Y as f64, t.colors.c(&t.colors.background));
            let tb;
            // v0.0.149 geometry log (once per change):
            // canonical label widths vs their bounds,
            // incl. the fixed toolbar/info buttons.
            {
                let date_w = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Dec 14 2026, 14:51").0.round() as i32;
                let ft = files_text_geometry(w, sw, m.spacing_lg, m.spacing_sm, date_w);
                let meas = |size: f64, weight: markhor_render::Weight, text: &str| {
                    markhor_render::text_size(ctx, &m.font_family, size, weight, text).0.round() as i32
                };
                tb = toolbar_text_geometry(
                    w, sw + tpad,
                    [meas(m.caption_font_size, markhor_render::Weight::Semibold, "Icons"),
                     meas(m.caption_font_size, markhor_render::Weight::Semibold, "List"),
                     meas(m.caption_font_size, markhor_render::Weight::Semibold, "Columns"),
                     meas(m.caption_font_size, markhor_render::Weight::Semibold, "Gallery")],
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "New Folder"),
                    meas(m.caption_font_size, markhor_render::Weight::Semibold, "Favourited"),
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "Add Tag"),
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "Move to Trash"),
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "This Folder")
                        .max(meas(m.caption_font_size, markhor_render::Weight::Normal, "Everywhere")),
                    self.selected.is_some(),
                    m,
                );
                let log = format!(
                    "font_size_x10={} w={} sw={} sidebar_section_max_w={} smart_folders_w={} sidebar_row_max_w={} documents_w={} size_max_w={} kind_max_w={} date_max_w={} date_header_w={} date_value_w={} move_trash_w={} move_btn_w={} this_folder_w={} chip_btn_w={} columns_w={} columns_btn_w={} gallery_w={} gallery_btn_w={} new_folder_w={} new_folder_btn_w={} favourited_w={} favourite_btn_w={} view_x0={} search_w={} empty_trash_w={} put_back_w={} connect_w={} no_smart_w={} permissions_w={} smart_hint_w={} crumb_min_w={} crumb_avail_w={} toolbar_pad={} toolbar_gap={} view_w0={} view_w1={} view_w2={} view_w3={} view_end={} tag_btn_w={} row2_end={}",
                    (m.font_size * 10.0).round() as i32, w, sw,
                    ft.sidebar_section_max_w.round() as i32,
                    meas(m.small_font_size, markhor_render::Weight::Semibold, "Smart Folders"),
                    ft.sidebar_row_max_w.round() as i32,
                    meas(m.font_size, markhor_render::Weight::Normal, "Documents"),
                    ft.size_max_w.round() as i32,
                    ft.kind_max_w.round() as i32,
                    ft.date_max_w.round() as i32,
                    meas(m.small_font_size, markhor_render::Weight::Semibold, "Date Modified \u{2191}"),
                    meas(m.small_font_size, markhor_render::Weight::Normal, "Dec 14 2026, 14:51"),
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "Move to Trash"),
                    tb.move_w,
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "This Folder"),
                    tb.chip_w,
                    meas(m.caption_font_size, markhor_render::Weight::Semibold, "Columns"),
                    tb.view_ws[2],
                    meas(m.caption_font_size, markhor_render::Weight::Semibold, "Gallery"),
                    tb.view_ws[3],
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "New Folder"),
                    tb.new_folder_w,
                    meas(m.caption_font_size, markhor_render::Weight::Semibold, "Favourited"),
                    tb.favourite_w,
                    tb.view_x0,
                    tb.search_w,
                    meas(m.caption_font_size, markhor_render::Weight::Normal, "Empty Trash"),
                    meas(m.caption_font_size, markhor_render::Weight::Semibold, "Put Back"),
                    meas(m.font_size, markhor_render::Weight::Semibold, "Connect"),
                    meas(m.font_size, markhor_render::Weight::Normal, "None yet"),
                    meas(m.font_size, markhor_render::Weight::Semibold, "Permissions"),
                    meas(m.small_font_size, markhor_render::Weight::Normal, "Tab moves between fields \u{00b7} Enter saves \u{00b7} Esc cancels"),
                    m.files_toolbar_crumb_min_width,
                    tb.crumb_avail_w, tpad, tgap,
                    tb.view_ws[0], tb.view_ws[1],
                    tb.view_ws[2], tb.view_ws[3],
                    tb.view_x0 + tb.view_ws.iter().sum::<i32>()
                        + 3 * tgap,
                    tb.tag_w,
                    tb.row2_end,
                );
                if log != self.files_text_log {
                    println!("FILES_TEXT {}", log);
                    self.files_text_log = log;
                }
            }
            // Toolbar: back + breadcrumbs + actions.
            let tx = sw + tpad;
            markhor_render::fill_rounded(&ctx, tx as f64, 10.0, 30.0, 24.0, m.control_radius, t.colors.c(&t.colors.surface));
            // Lucide chevron (v0.0.9 item C); text glyph as fallback.
            if !self.glyphs.draw(&ctx, "lucide:chevron-left", tx as f64 + 7.0, 14.0, 16.0, t.colors.c(&t.colors.text)) {
                markhor_render::draw_text_box_vcenter(&ctx, tx as f64, 10.0, 30.0, 24.0, &m.font_family, 13.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "‹", true);
            }
            self.hits.push(Hit { x: tx, y: 10, w: 30, h: 24, action: "back".into() });
            markhor_render::fill_rounded(&ctx, (tx + 34) as f64, 10.0, 30.0, 24.0, m.control_radius, t.colors.c(&t.colors.surface));
            if !self.glyphs.draw(&ctx, "lucide:chevron-right", (tx + 41) as f64, 14.0, 16.0, t.colors.c(&t.colors.text)) {
                markhor_render::draw_text_box_vcenter(&ctx, (tx + 34) as f64, 10.0, 30.0, 24.0, &m.font_family, 13.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "›", true);
            }
            self.hits.push(Hit { x: tx + 34, y: 10, w: 30, h: 24, action: "forward".into() });
            if self.in_trash {
                // v0.0.149: buttons sized to labels.
                let meas = |weight: markhor_render::Weight, text: &str| {
                    markhor_render::text_size(&ctx, &m.font_family, m.caption_font_size, weight, text).0.round() as i32
                };
                let empty_w = 118.max(meas(markhor_render::Weight::Normal, "Empty Trash") + 2 * m.row_padding_x);
                let put_w = 118.max(meas(markhor_render::Weight::Semibold, "Put Back") + 2 * m.row_padding_x);
                let bx = w - tpad - empty_w;
                let bx2 = bx - tgap - put_w;
                markhor_render::draw_text_box_vcenter(&ctx, (tx + 76) as f64, 10.0, info_header_max_w(if self.selected.is_some() { bx2 } else { bx }, (tx + 76) as f64, m.spacing_sm), 24.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Trash", false);
                markhor_render::fill_rounded(&ctx, bx as f64, 10.0, empty_w as f64, 24.0, m.control_radius, t.colors.c(&t.colors.surface));
                markhor_render::draw_text_box_vcenter(&ctx, bx as f64, 10.0, empty_w as f64, 24.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Empty Trash", true);
                self.hits.push(Hit { x: bx, y: 10, w: empty_w, h: 24, action: "empty-trash".into() });
                if self.selected.is_some() {
                    let (fill, ink) = t.colors.accent_pair();
                    markhor_render::fill_rounded(&ctx, bx2 as f64, 10.0, put_w as f64, 24.0, m.control_radius, fill);
                    markhor_render::draw_text_box_vcenter(&ctx, bx2 as f64, 10.0, put_w as f64, 24.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Semibold, ink, "Put Back", true);
                    self.hits.push(Hit { x: bx2, y: 10, w: put_w, h: 24, action: "restore".into() });
                }
            } else {
              if let Some(pe) = self.path_edit.clone() {
                // Owner #15: inline path field in place of the
                // breadcrumbs (Ctrl+L / click path area / '/').
                // Accent ring while editing, red on invalid;
                // text scrolls so the caret stays visible;
                // unique-completion ghost suffix in muted ink.
                let fx = tx + 76;
                let fw = (tb.view_x0 - m.spacing_sm - fx).max(80);
                markhor_render::fill_rounded(&ctx, fx as f64, 10.0, fw as f64, 24.0, m.control_radius, t.colors.c(&t.colors.surface));
                let ring = if pe.error.is_some() {
                    Rgba::rgb("#e5484d")
                } else {
                    t.colors.c(&t.colors.accent)
                };
                markhor_render::stroke_rounded(&ctx, fx as f64, 10.0, fw as f64, 24.0, m.control_radius, ring, 1.5);
                let inner_w = (fw - 20).max(10) as f64;
                let before: String = pe.text[..pe.cursor.min(pe.text.len())].to_string();
                let (bw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &before);
                let shift = if pe.select_all { 0.0 } else { (bw - inner_w + 12.0).max(0.0) };
                ctx.save().unwrap();
                ctx.rectangle((fx + 8) as f64, 10.0, (fw - 16).max(0) as f64, 24.0);
                ctx.clip();
                if pe.select_all {
                    let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &pe.text);
                    markhor_render::fill_rounded(&ctx, (fx + 8) as f64 - shift, 13.0, tw + 4.0, 18.0, 4.0, t.colors.c(&t.colors.selection).with_alpha(0.55));
                }
                markhor_render::draw_text_box_vcenter(&ctx, (fx + 10) as f64 - shift, 10.0, 4000.0, 24.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &pe.text, false);
                // Ghost completion (unique candidate suffix).
                if pe.cursor == pe.text.len() && pe.error.is_none() {
                    let cands = path_completions(&pe.text, &self.dir.clone());
                    if cands.len() == 1 && cands[0].len() > pe.text.len() {
                        let ghost = &cands[0][pe.text.len()..];
                        markhor_render::draw_text_box_vcenter(&ctx, (fx + 10) as f64 - shift + bw, 10.0, 2000.0, 24.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary).with_alpha(0.65), ghost, false);
                    }
                }
                let (_, _, _, _, _, ascent, descent) = markhor_render::text_ink(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Ag");
                fill_rect(&ctx, (fx + 10) as f64 - shift + bw + 0.5, 22.0 - (ascent + descent) / 2.0, 1.5, ascent + descent, t.colors.c(&t.colors.text));
                ctx.restore().unwrap();
                self.hits.push(Hit { x: fx, y: 10, w: fw, h: 24, action: "path-edit-field".into() });
              } else {
                // Breadcrumbs: one hit per path component.
                // Owner #15: the strip behind/around the crumbs
                // is click-to-edit (hit pushed first; crumb
                // hits pushed after win the rev() lookup), and
                // clicking the CURRENT folder crumb edits too
                // (navigating to itself was a no-op).
                self.hits.push(Hit { x: tx + 76, y: 10, w: (tb.view_x0 - m.spacing_sm - (tx + 76)).max(0), h: 24, action: "path-edit".into() });
                let mut bx = tx + 76;
                let comps: Vec<String> = self
                    .dir
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                // Long paths: drop leading components behind an
                // ellipsis so crumbs never run under the view
                // switcher (w-336). The last component always shows.
                let crumb_w = |c: &str| -> i32 {
                    let label = if c.is_empty() { "/" } else { c };
                    markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, label).0 as i32 + 14
                };
                let avail = (tb.view_x0 - m.spacing_sm) - bx;
                let mut start = 0usize;
                let mut total: i32 = comps.iter().map(|c| crumb_w(c)).sum();
                while start + 1 < comps.len() && total > avail {
                    total -= crumb_w(&comps[start]);
                    start += 1;
                }
                if start > 0 {
                    markhor_render::draw_text_box_vcenter(&ctx, bx as f64, 10.0, 22.0, 24.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "…", false);
                    bx += m.row_padding_x + m.spacing_md;
                }
                let mut acc = String::new();
                for (i, comp) in comps.iter().enumerate() {
                    if i < start {
                        acc.push_str(comp);
                        if i + 1 < comps.len() && !acc.ends_with('/') {
                            acc.push('/');
                        }
                        continue;
                    }
                    acc.push_str(comp);
                    if i + 1 < comps.len() && !acc.ends_with('/') {
                        acc.push('/');
                    }
                    let home_label;
                    let label = if comp.is_empty() { "/" }
                        else if std::path::Path::new(acc.trim_end_matches('/')) == home() {
                            home_label = "Home".to_string();
                            home_label.as_str()
                        } else { comp.as_str() };
                    let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, label);
                    // v0.0.149: a long final component
                    // ellipsises before the view
                    // switcher (w-336) instead of
                    // running under it; hit follows.
                    let crumb_max = info_header_max_w(tb.view_x0, bx as f64, m.spacing_sm);
                    let shown_w = (tw as i32).min(crumb_max.round() as i32).max(0);
                    let is_last = i + 1 == comps.len();
                    // Ancestor crumbs muted, current folder
                    // full ink (macOS path bar hierarchy).
                    markhor_appkit::draw_crumb_label(&ctx, bx as f64, 10.0,
                        crumb_max, 24.0, label, is_last, &m, &t);
                    self.hits.push(Hit { x: bx, y: 10, w: shown_w + 6, h: 24,
                        action: if is_last { "path-edit".into() } else { format!("crumb:{}", acc) } });
                    bx += shown_w + 4;
                    if !is_last {
                        markhor_appkit::draw_crumb_chevron(&ctx, bx as f64, 10.0, 24.0, &m, &t);
                        bx += m.spacing_md;
                    }
                }
              }
                // Minder-style view switcher. The selected mode is
                // persisted in files-ui.toml and restored at launch.
                let views = [
                    (FilesView::Icon, "Icons"),
                    (FilesView::List, "List"),
                    (FilesView::Column, "Columns"),
                    (FilesView::Gallery, "Gallery"),
                ];
                // R213: joined segmented track (short
                // labels when narrow, as before).
                let seg_labels: Vec<&str> = views.iter().enumerate()
                    .map(|(vi, (_, label))| {
                        if tb.view_ws[vi] < 76 {
                            match *label { "Columns" => "Cols", "Gallery" => "Gal.", _ => label }
                        } else { label }
                    }).collect();
                let seg_sel = views.iter().position(|(v, _)| self.view == *v).unwrap_or(0);
                let rects = markhor_appkit::draw_segmented(&ctx, tb.view_x0, 10,
                    24, &tb.view_ws, &seg_labels, seg_sel,
                    m.caption_font_size, None, &m, &t);
                for (vi, r) in rects.iter().enumerate() {
                    self.hits.push(Hit { x: r.0, y: r.1, w: r.2, h: r.3,
                        action: format!("view:{}", views[vi].0.name()) });
                }
                // Second toolbar row: file actions. Favourite and
                // Tag write through to ~/.local/share/markhor/files.json.
                let ay = 48;
                // Button widths tightened in v0.0.11: the row-2
                // search field (item I2) shares this row, and the
                // original 118/150 widths ran the Move to Trash
                // button underneath the search chip at 900–1100 px
                // window widths (phase3-proof caught the overlap:
                // clicks landed on the chip instead of Trash).
                markhor_render::fill_rounded(&ctx, tx as f64, ay as f64, tb.new_folder_w as f64, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
                markhor_render::draw_text_box_vcenter(&ctx, tx as f64, ay as f64, tb.new_folder_w as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "New Folder", true);
                self.hits.push(Hit { x: tx, y: ay, w: tb.new_folder_w, h: 26, action: "new-folder".into() });
                if let Some(i) = self.selected {
                    if let Some(entry) = self.entries.get(i).cloned() {
                        let is_favourite = self.favourites.contains(&entry.path);
                        let bx = tx + tb.new_folder_w + tgap;
                        markhor_render::fill_rounded(&ctx, bx as f64, ay as f64, tb.favourite_w as f64, 26.0, m.control_radius, if is_favourite { t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA) } else { t.colors.c(&t.colors.surface) });
                        markhor_render::draw_text_box_vcenter(&ctx, bx as f64, ay as f64, tb.favourite_w as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), if is_favourite { "Favourited" } else { "Favourite" }, true);
                        self.hits.push(Hit { x: bx, y: ay, w: tb.favourite_w, h: 26, action: "fav-selected".into() });

                        let entry_tags = self.tags_for(&entry.path);
                        let tag_label = if entry_tags.is_empty() {
                            "Add Tag".to_string()
                        } else {
                            format!("Tags: {}", entry_tags.join(", "))
                        };
                        let bx2 = bx + tb.favourite_w + tgap;
                        markhor_render::fill_rounded(&ctx, bx2 as f64, ay as f64, tb.tag_w as f64, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
                        markhor_render::draw_text_box_vcenter(&ctx, bx2 as f64, ay as f64, tb.tag_w as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &tag_label, true);
                        self.hits.push(Hit { x: bx2, y: ay, w: tb.tag_w, h: 26, action: "tag-selected".into() });

                        // v0.0.203: bounded row 2 always
                        // fits, so Move to Trash always
                        // paints with a hit (it used to
                        // vanish past the right edge).
                        let bx3 = bx2 + tb.tag_w + tgap;
                        markhor_render::fill_rounded(&ctx, bx3 as f64, ay as f64, tb.move_w as f64, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
                        markhor_render::draw_text_box_vcenter(&ctx, bx3 as f64, ay as f64, tb.move_w as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Move to Trash", true);
                        self.hits.push(Hit { x: bx3, y: ay, w: tb.move_w, h: 26, action: "trash-selected".into() });
                    }
                }
                // Item I2 search field (row 2, right side) +
                // the "This Folder" recursive-scope chip. The
                // scope is labelled in the status bar while a
                // search runs.
                if tb.chip_shown || self.search_focus || !self.search_text.is_empty() {
                    // Wide windows get the full field + the
                    // "This Folder" scope chip; at 900–1023 px the
                    // field narrows and the chip is omitted so
                    // nothing overlaps the action buttons (the
                    // scope still shows in the status bar).
                    // Narrow overlay: search owns row 2 while
                    // active, so filtering is never invisible.
                    let overlay = !tb.chip_shown;
                    if overlay {
                        fill_rect(&ctx, tx as f64, ay as f64, (w - tx - tpad).max(0) as f64, 26.0, t.colors.c(&t.colors.background));
                    }
                    let fw = if overlay { (w - tx - tpad - tb.chip_w - tgap).max(80) } else { tb.search_w };
                    let fx = w - tpad - fw;
                    if tb.chip_shown || overlay {
                        let chip_w = tb.chip_w;
                        let chip_x = fx - chip_w - tgap;
                        markhor_render::fill_rounded(&ctx, chip_x as f64, ay as f64, chip_w as f64, 26.0, m.control_radius, if self.search_everywhere { t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA) } else { t.colors.c(&t.colors.surface) });
                        markhor_render::draw_text_box_vcenter(&ctx, chip_x as f64, ay as f64, chip_w as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), if self.search_everywhere { "Everywhere" } else { "This Folder" }, true);
                        self.hits.push(Hit { x: chip_x, y: ay, w: chip_w, h: 26, action: "search-scope".into() });
                    }
                    markhor_render::fill_rounded(&ctx, fx as f64, ay as f64, fw as f64, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(&ctx, fx as f64, ay as f64, fw as f64, 26.0, m.control_radius, if self.search_focus { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) }, 1.0);
                    // Plain magnifier in the Minder search
                    // field (the Spotlight/Moonlight icon is
                    // panel-only; app search bars wear the
                    // plain glyph); text insets
                    // past it, placeholder shortens instead
                    // of ellipsising ("Search Downlo...").
                    markhor_appkit::draw_search_magnifier(&ctx, (fx + 14) as f64, (ay + 12) as f64, 5.0, t.colors.c(&t.colors.text_secondary));
                    if self.search_text.is_empty() && !self.search_focus {
                        let folder = display_name(&self.dir);
                        let full = if self.search_everywhere { "Search Everywhere".to_string() } else { format!("Search {}", folder) };
                        let (pw2, _) = markhor_render::text_size(&ctx, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, &full);
                        let placeholder = if pw2 > (fw - 40).max(0) as f64 { "Search".to_string() } else { full };
                        markhor_render::draw_text_box_vcenter(&ctx, (fx + 28) as f64, ay as f64, (fw - 38).max(0) as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &placeholder, false);
                    } else {
                        if self.search_all_selected && !self.search_text.is_empty() {
                            let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, &self.search_text);
                            markhor_render::fill_rounded(&ctx, (fx + 26) as f64, (ay + 4) as f64, (tw + 4.0).min((fw - 34).max(0) as f64), 18.0, 4.0, t.colors.c(&t.colors.selection).with_alpha(0.55));
                        }
                        markhor_render::draw_text_box_vcenter(&ctx, (fx + 28) as f64, ay as f64, (fw - 38).max(0) as f64, 26.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &self.search_text, false);
                        if self.search_focus {
                            let cur = { let mut c = self.search_cursor.min(self.search_text.len()); while c > 0 && !self.search_text.is_char_boundary(c) { c -= 1; } c };
                            let before: &str = &self.search_text[..cur];
                            let (bw, _) = markhor_render::text_size(&ctx, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, before);
                            let (_, _, _, _, _, ascent, descent) = markhor_render::text_ink(&ctx, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, &self.search_text);
                            fill_rect(&ctx, ((fx + 28) as f64 + bw + 0.5).min((fx + fw - 8) as f64), ay as f64 + 13.0 - (ascent + descent) / 2.0, 1.5, ascent + descent, t.colors.c(&t.colors.text));
                        }
                    }
                    self.hits.push(Hit { x: fx, y: ay, w: fw, h: 26, action: "search".into() });
                    // Owner #16: clear button while a query is
                    // live (Esc also clears). Pushed after the
                    // field hit so it wins the rev() lookup.
                    if !self.search_text.is_empty() {
                        let cx = fx + fw - 22;
                        markhor_render::fill_rounded(&ctx, cx as f64, (ay + 5) as f64, 16.0, 16.0, 8.0, t.colors.c(&t.colors.text_secondary).with_alpha(0.35));
                        markhor_render::draw_text_box_vcenter(&ctx, cx as f64, (ay + 5) as f64, 16.0, 16.0, &m.font_family, m.caption_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.surface), "\u{00d7}", true);
                        self.hits.push(Hit { x: cx - 2, y: ay + 3, w: 20, h: 20, action: "search-clear".into() });
                    }
                }
            }
    }


    /// Empty-gallery designed state (the non-empty gallery
    /// paints through its scene nodes, v0.0.42).
    fn draw_gallery(
        &mut self,
        ctx: &cairo::Context,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
        w: i32,
        h: i32,
        top: i32,
    ) {
        if self.entries.is_empty() {
            let ccx = (self.sidebar_w + w) / 2;
            let ccy = (top + h) / 2 - 40;
            self.icons.draw_icon(ctx, folder_icon_for_path(&self.dir.clone()), "", (ccx - 32) as f64, ccy as f64, 64.0);
            markhor_render::draw_text_box(ctx, self.sidebar_w as f64, (ccy + 76) as f64, (w - self.sidebar_w) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &self.empty_label(), true);
            self.paint_empty_cta(ctx, m, t, ccx, ccy + 76,
                self.sidebar_w, w - self.sidebar_w, h - 48);
        }
    }

    fn open_entry(&mut self, idx: usize) {
        let started = std::time::Instant::now();
        let Some(e) = self.entries.get(idx).cloned() else { return };
        if self.in_trash {
            return; // double-click in Trash does nothing; use Restore.
        }
        if e.is_dir {
            let dir = e.path.clone();
            self.navigate_push(dir, false);
            println!("FILES_OPEN_MS ms={} dir=1", started.elapsed().as_millis());
            return;
        }
        // Owner 1/20: spawn is non-blocking and a failed
        // launch says so in the status bar instead of
        // silent nothing.
        let mut launched = false;
        let mime = mime_of(&e.path);
        if let Some(id) = default_app_id(&mime) {
            if let Some(app) = app_by_id(&id) {
                let file = e.path.to_string_lossy().to_string();
                match markhor_core::apps::launch_entry(&app, &[file], &[], "markhor-files") {
                    Ok(_) => {
                        println!("FILES_OPEN_DEFAULT app={} path={}", app.name, e.path.to_string_lossy());
                        launched = true;
                    }
                    Err(err) => {
                        println!("FILES_OPEN_DEFAULT_ERROR app={} err={}", app.name, err);
                    }
                }
            }
        }
        if !launched {
            let ext = e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            let preview_exts = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "pdf"];
            let video_exts = ["mp4", "mkv", "webm", "mov", "avi", "mpg", "mpeg", "ogv"];
            let sibling = |name: &str| {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
                    .filter(|p| p.exists())
                    .unwrap_or_else(|| PathBuf::from(name))
            };
            // R58: Markhor handlers first — an x86_64 binary /
            // AppImage / .deb must never fall through to
            // xdg-open (owner: it opened a Chrome search).
            let audio_exts = ["mp3","flac","ogg","wav","m4a","opus","aac"];
            let is_elf = std::fs::File::open(&e.path)
                .and_then(|mut f| { use std::io::Read; let mut b=[0u8;4];
                    f.read_exact(&mut b).map(|_| b) })
                .map(|b| &b == b"\x7fELF").unwrap_or(false);
            let (program, tag) = if video_exts.contains(&ext.as_str()) {
                (sibling("markhor-player"), "FILES_PLAYER")
            } else if audio_exts.contains(&ext.as_str()) {
                (sibling("markhor-music"), "FILES_MUSIC")
            } else if preview_exts.contains(&ext.as_str()) {
                (sibling("markhor-preview"), "FILES_PREVIEW")
            } else if ["txt","md","log","json","toml","rs","py","sh","c","h","css","js","ts","xml","csv","ini","cfg"].contains(&ext.as_str()) {
                // R188: own TextEdit before xdg-open (text
                // fell through to whatever xdg chose,
                // browser included — owner xdg class).
                (sibling("markhor-textedit"), "FILES_TEXTEDIT")
            } else if ext == "deb" {
                (sibling("markhor-store"), "FILES_STORE_DEB")
            } else if ext == "appimage" || is_elf {
                // Run it (double-click intent); add +x if missing.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(md) = std::fs::metadata(&e.path) {
                        let mut perm = md.permissions();
                        if perm.mode() & 0o111 == 0 {
                            perm.set_mode(perm.mode() | 0o755);
                            let _ = std::fs::set_permissions(&e.path, perm);
                        }
                    }
                }
                (e.path.clone(), "FILES_EXEC")
            } else {
                (PathBuf::from("xdg-open"), "FILES_XDG_OPEN")
            };
            match std::process::Command::new(&program).arg(&e.path).spawn() {
                Ok(_) => {
                    println!("{} path={}", tag, e.path.to_string_lossy());
                    launched = true;
                }
                Err(err) => {
                    println!("FILES_OPEN_ERROR program={} path={} err={}",
                        program.to_string_lossy(), e.path.to_string_lossy(), err);
                    if program != PathBuf::from("xdg-open") {
                        match std::process::Command::new("xdg-open").arg(&e.path).spawn() {
                            Ok(_) => launched = true,
                            Err(err2) => println!("FILES_OPEN_ERROR program=xdg-open err={}", err2),
                        }
                    }
                }
            }
        }
        if launched {
            self.set_status(format!("Opening {}\u{2026}", e.name));
            println!("FILES_OPEN path={}", e.path.to_string_lossy());
        } else {
            self.set_status(format!("Could not open {} — no working app found", e.name));
        }
        println!("FILES_OPEN_MS ms={} dir=0 ok={}", started.elapsed().as_millis(), launched);
        self.draw();
    }
    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-files".into()]);
            return;
        }
        match action {
            "new-tab" | "tab-new" => { self.new_tab(); return; }
            "close-tab" => { self.close_tab(None); return; }
            "undo" => { self.do_undo(); return; }
            "select-all" => { self.select_all(); return; }
            "forward" => { self.go_forward(); return; }
            "parent" => {
                if let Some(parent) = self.dir.parent().map(|p| p.to_path_buf()) {
                    self.navigate_push(parent, false);
                }
                return;
            }
            "goto" => { self.path_edit_begin(Some("~/".into())); return; }
            "connect" => { self.prompt(PromptKind::Connect, "smb://"); return; }
            "shortcuts" => {
                let rows: Vec<(String, String)> = [
                    ("Ctrl+A", "Select all"), ("Ctrl+C / X / V", "Copy / cut / paste"),
                    ("Ctrl+D", "Duplicate"), ("Ctrl+I", "Get Info"),
                    ("Ctrl+O", "Open"), ("Enter", "Rename"),
                    ("Space", "Quick Peek"), ("Delete", "Move to Trash"),
                    ("Ctrl+Shift+Delete", "Empty Trash"), ("Ctrl+Shift+N", "New folder"),
                    ("Ctrl+L / Ctrl+Shift+G", "Edit path / go to folder"), ("Ctrl+K", "Connect to server"),
                    ("Ctrl+F", "Search"), ("Ctrl+Z", "Undo"),
                    ("Ctrl+1–4", "Icons / List / Columns / Gallery"),
                    ("Ctrl+T / Ctrl+W", "New / close tab"), ("Ctrl+Tab", "Next tab"),
                    ("Ctrl+Up", "Enclosing folder"), ("Ctrl+[ / Ctrl+]", "Back / forward"),
                    ("Ctrl+Shift+.", "Show / hide hidden files"),
                    ("Ctrl+H", "Show / hide hidden files"),
                    ("Ctrl+Shift+S", "Save search as smart folder"),
                    ("Ctrl+Alt+C", "Copy path"), ("Esc", "Clear search / selection"),
                ].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                self.dialog = Some(Dialog::Info { title: "Keyboard Shortcuts".into(), rows });
                println!("FILES_SHORTCUTS");
                self.draw();
                return;
            }
            "toggle-hidden" => {
                self.show_hidden = !self.show_hidden;
                self.save_ui();
                self.refresh();
                self.set_status(if self.show_hidden { "Hidden files shown" } else { "Hidden files hidden" });
                println!("FILES_HIDDEN shown={}", self.show_hidden);
                self.draw();
                return;
            }
            "noop" => { self.draw(); return; }
            "dialog-cancel" => {
                self.dialog = None;
                println!("FILES_CONFIRM_NO");
                self.draw();
                return;
            }
            "dialog-confirm" => { self.dialog_submit(); return; }
            "progress-cancel" => {
                if let Some(p) = &self.progress {
                    p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    println!("FILES_PROGRESS_CANCEL");
                }
                return;
            }
            "quicklook-close" => {
                self.quicklook = None;
                self.draw();
                return;
            }
            "menu:open" => {
                let idxs: Vec<usize> = self.selection.iter().copied().collect();
                if idxs.is_empty() {
                    if let Some(i) = self.selected { self.open_entry(i); }
                } else {
                    for i in idxs { self.open_entry(i); }
                }
                return;
            }
            "menu:info" | "menu:open-with-other" => {
                if let Some(i) = self.selected { self.open_info(i); }
                return;
            }
            "menu:quicklook" => {
                if let Some(i) = self.selected { self.quick_look(i); }
                return;
            }
            "menu:rename" => {
                if let Some(i) = self.selected { self.rename_begin(i); self.draw(); }
                return;
            }
            _ => {}
        }
        if let Some(i) = action.strip_prefix("tab-close:") {
            if let Ok(i) = i.parse::<usize>() {
                self.close_tab(Some(i));
            }
            return;
        }
        if let Some(i) = action.strip_prefix("tab:") {
            if let Ok(i) = i.parse::<usize>() {
                self.switch_tab(i);
            }
            return;
        }
        if action == "tab-overflow" {
            self.open_overflow_menu();
            return;
        }
        if action == "smart-save" {
            self.smart_save_current();
            return;
        }
        if action == "smart-new" {
            self.smart_new();
            return;
        }
        if let Some(i) = action.strip_prefix("smart-delete-confirmed:") {
            if let Ok(i) = i.parse::<usize>() {
                self.smart_delete_confirmed(i);
            }
            return;
        }
        if let Some(i) = action.strip_prefix("smart-field:") {
            if let Ok(i) = i.parse::<usize>() {
                if let Some(Dialog::Smart { focus, .. }) = &mut self.dialog {
                    *focus = i;
                }
                self.draw();
            }
            return;
        }
        if let Some(i) = action.strip_prefix("smart:") {
            if let Ok(i) = i.parse::<usize>() {
                self.open_smart(i);
            }
            return;
        }
        if let Some(g) = action.strip_prefix("group:") {
            self.group = match g { "kind" => Some(GroupKey::Kind), "date" => Some(GroupKey::Date), _ => None };
            self.save_ui();
            println!("FILES_GROUP {:?}", self.group.map(|g| g.name()));
            self.draw();
            return;
        }
        if let Some(tag) = action.strip_prefix("tagfilter:") {
            self.smart_active = None;
            if self.tag_filter.as_deref() == Some(tag) {
                self.tag_filter = None;
                self.refresh();
            } else {
                self.tag_filter = Some(tag.to_string());
                self.in_trash = false;
                self.clear_selection();
                self.refresh();
            }
            println!("FILES_TAG_FILTER tag={:?}", self.tag_filter);
            self.draw();
            return;
        }
        if action.starts_with("ctx:") {
            self.files_menu_action(action);
            return;
        }

        if let Some(name) = action.strip_prefix("view:") {
            if !self.in_trash {
                self.view = FilesView::from_name(name);
                self.scroll = 0;
                self.scroll_target = 0;
                self.save_ui();
                println!("FILES_VIEW mode={}", self.view.name());
                self.draw();
            }
        } else if action == "search" {
            // Focus was set by the ButtonPress pre-handling; the
            // field is drawn focused on the next frame.
            self.draw();
        } else if action == "path-edit" {
            // Owner #15: click on the path strip / current crumb.
            self.path_edit_begin(None);
        } else if action == "path-edit-field" {
            self.draw();
        } else if action == "search-clear" {
            // Owner #16: × clears the query, keeps focus.
            self.clear_search();
            self.search_focus = true;
            println!("FILES_SEARCH_CLEAR");
            self.refresh();
            self.draw();
        } else if action == "search-scope" {
            self.smart_active = None;
            self.search_everywhere = !self.search_everywhere;
            self.search_recursive = true;
            println!("FILES_SEARCH_SCOPE everywhere={}", self.search_everywhere);
            if !self.search_text.is_empty() {
                self.refresh();
            }
            self.draw();
        } else if action == "sortmenu" {
            // Open the Sort By menu under the status-bar control:
            // translate the window point to root coordinates.
            let root = markhor_x11::root(&self.conn, 0);
            let (rx, ry) = self
                .conn
                .translate_coordinates(self.win, root, (self.w - 190) as i16, (self.h - 40) as i16)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| (r.dst_x as i32, r.dst_y as i32 - 240))
                .unwrap_or((100, 100));
            self.open_sort_menu(rx, ry);
        } else if let Some(mp) = action.strip_prefix("eject:") {
            // Phase 4 §5.3: eject can block on a busy mount;
            // run it on a worker with a deadline.
            let mp = mp.to_string();
            self.set_status(format!("Ejecting {}…", mp));
            let tx = self.jobs_tx.clone();
            std::thread::spawn(move || {
                // Round-4: keep the backend's own reason
                // (busy / not mounted by this user / gio
                // missing) instead of guessing in the status.
                let reason = |o: &Option<std::process::Output>| -> String {
                    match o {
                        Some(out) => {
                            let text = String::from_utf8_lossy(&out.stderr);
                            let line = text.lines().rev()
                                .find(|l| !l.trim().is_empty())
                                .unwrap_or("").trim().to_string();
                            if line.is_empty() {
                                format!("exit {}", out.status)
                            } else { line.chars().take(160).collect() }
                        }
                        None => "timed out or helper not installed".into(),
                    }
                };
                let mut c = std::process::Command::new("gio");
                c.args(["mount", "-e", &mp]);
                let out = run_timed(c, 15);
                let mut ok = out.as_ref().map(|o| o.status.success()).unwrap_or(false);
                let mut error = if ok { String::new() } else { reason(&out) };
                if !ok {
                    let mut c = std::process::Command::new("umount");
                    c.arg(&mp);
                    let out = run_timed(c, 15);
                    ok = out.as_ref().map(|o| o.status.success()).unwrap_or(false);
                    if ok { error.clear(); }
                    else if error.is_empty() { error = reason(&out); }
                }
                let _ = tx.send(JobDone::Eject { mp, ok, error });
            });
            self.draw();
        } else if let Some(raw_path) = action.strip_prefix("favgo:") {
            let path = PathBuf::from(raw_path);
            if path.is_dir() {
                self.navigate_push(path, false);
            } else if let Some(parent) = path.parent() {
                let parent = parent.to_path_buf();
                self.navigate_push(parent, false);
                if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
                    self.set_single(idx);
                    self.draw();
                }
            }
        } else if action == "fav-selected" {
            if let Some(entry) = self.selected.and_then(|i| self.entries.get(i)).cloned() {
                let now_favourite = if self.favourites.contains(&entry.path) {
                    self.favourites.retain(|p| p != &entry.path);
                    false
                } else {
                    self.favourites.push(entry.path.clone());
                    true
                };
                self.save_meta();
                println!(
                    "FILES_FAVOURITE path={} state={}",
                    entry.path.to_string_lossy(),
                    if now_favourite { "on" } else { "off" }
                );
                if now_favourite {
                    // v0.0.167: pinning reveals the new
                    // Pinned row (it can sort past the
                    // sidebar fold).
                    let sorted: Vec<PathBuf> = self.favourites.clone();
                    if let Some(idx) = sorted.iter().position(|p| p == &entry.path) {
                        let m = self.theme.metrics.clone();
                        self.side_scroll = sidebar_reveal_pinned(
                            idx, self.sidebar_counts(), self.h,
                            self.side_scroll, &m);
                        self.last_side_scroll = std::time::Instant::now();
                        let g = sidebar_geom(
                            self.sidebar_w, self.h,
                            self.sidebar_counts(), self.side_scroll, &m);
                        println!("FILES_SIDE_REVEAL index={} offset={} max={}",
                            idx, self.side_scroll, g.max_off);
                    }
                }
                self.draw();
            }
        } else if action == "tag-selected" {
            if let Some(entry) = self.selected.and_then(|i| self.entries.get(i)).cloned() {
                let key = entry.path.to_string_lossy().to_string();
                let mut list = self.tags.get(&key).cloned().unwrap_or_default();
                if let Some(next) = TAG_NAMES.iter().find(|tag| !list.iter().any(|existing| existing == *tag)) {
                    list.push((*next).to_string());
                } else {
                    list.clear();
                }
                if list.is_empty() {
                    self.tags.remove(&key);
                } else {
                    self.tags.insert(key, list.clone());
                }
                self.save_meta();
                println!(
                    "FILES_TAG path={} tags={}",
                    entry.path.to_string_lossy(),
                    if list.is_empty() { "none".to_string() } else { list.join(",") }
                );
                self.draw();
            }
        } else if let Some(idx) = action.strip_prefix("colentry:") {
            if let Ok(i) = idx.parse::<usize>() {
                if let Some(entry) = self.entries.get(i).cloned() {
                    if entry.is_dir {
                        self.navigate_push(entry.path.clone(), false);
                    } else {
                        self.set_single(i);
                        self.draw();
                    }
                }
            }
        } else if let Some(label) = action.strip_prefix("place:") {
            if label == TRASH_PLACE {
                let d = trash_dirs().0;
                self.navigate_push(d, true);
            } else if let Some((_, p)) = self.places().into_iter().find(|(l, _)| l == label) {
                if p.exists() {
                    self.navigate_push(p, false);
                } else {
                    self.set_status(format!("{} does not exist yet", p.to_string_lossy()));
                    self.draw();
                }
            }
        } else if action == "back" {
            self.go_back();
        } else if let Some(p) = action.strip_prefix("crumb:") {
            let path = PathBuf::from(p);
            if path.is_dir() {
                self.navigate_push(path, false);
            }
        } else if let Some(p) = action.strip_prefix("colpath:") {
            // Plain click on an ancestor-column entry (deferred
            // to release by the press handler): a folder becomes
            // the current folder, a file is selected in its
            // parent folder.
            let path = PathBuf::from(p);
            if path.is_dir() {
                self.navigate_push(path, false);
            } else if let Some(parent) = path.parent().map(|p| p.to_path_buf()) {
                self.navigate_push(parent, false);
                if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
                    self.set_single(idx);
                    self.draw();
                }
            }
        } else if (action == "new-file" || action == "new-folder") && self.smart_active.is_some() {
            self.set_status("Smart folders are saved searches \u{2014} open the scope folder to create items");
            println!("FILES_SMART_REFUSED action={}", action);
            self.draw();
        } else if action == "new-file" && !self.in_trash {
            let name = unique_name(&self.dir, "Untitled");
            let target = self.dir.join(&name);
            match std::fs::File::create_new(&target) { Ok(_) => {
                println!("FILES_NEW_FILE {}", target.display());
                self.push_undo("new file", Undo::Created { paths: vec![target.clone()] });
                self.refresh();
                if let Some(pos) = self.entries.iter().position(|e| e.path == target) {
                    self.set_single(pos);
                    self.rename_begin(pos);
                }
            } Err(err) => {
                println!("FILES_NEW_FILE_ERROR {}", err);
                self.set_status(format!("Could not create file here: {}", err));
            } }
            self.draw();
        } else if action == "new-folder" && !self.in_trash {
            let name = unique_name(&self.dir, "Untitled Folder");
            let target = self.dir.join(&name);
            match std::fs::create_dir(&target) { Ok(()) => {
                println!("FILES_NEW_FOLDER {}", target.display());
                self.push_undo("new folder", Undo::Created { paths: vec![target.clone()] });
                self.refresh();
                if let Some(pos) = self.entries.iter().position(|e| e.path == target) {
                    self.set_single(pos);
                    self.rename_begin(pos);
                }
            } Err(err) => {
                println!("FILES_NEW_FOLDER_ERROR {}", err);
                self.set_status(format!("Could not create folder here: {}", err));
            } }
            self.draw();
        } else if action == "trash-selected" && !self.in_trash {
            let paths = self.selected_paths();
            self.trash_paths(paths);
        } else if action == "restore" && self.in_trash {
            let mut restored: Vec<(String, PathBuf)> = Vec::new();
            for path in self.selected_paths() {
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                match restore_file(&name) {
                    Ok(orig) => {
                        println!("FILES_RESTORED name={} to={}", name, orig.to_string_lossy());
                        restored.push((name, orig));
                    }
                    Err(err) => {
                        println!("FILES_RESTORE_ERROR {}", err);
                        self.set_status(format!("Put Back failed: {}", err));
                    }
                }
            }
            if !restored.is_empty() {
                self.set_status(format!("Put back {} item{}", restored.len(), if restored.len() == 1 { "" } else { "s" }));
                self.push_undo("put back", Undo::Restore { items: restored });
            }
            self.clear_selection();
            self.refresh();
            self.draw();
        } else if action == "empty-trash" {
            let (files, _) = trash_dirs();
            let count = std::fs::read_dir(&files).map(|rd| rd.count()).unwrap_or(0);
            if count == 0 {
                self.set_status("Trash is already empty");
                self.draw();
            } else {
                self.confirm("Empty Trash?", format!("{} item{} in the Trash will be permanently deleted. This cannot be undone.", count, if count == 1 { "" } else { "s" }), "empty-trash-confirmed");
            }
        } else if action == "empty-trash-confirmed" {
            let (files, info) = trash_dirs();
            // R14: report what actually happened — a read-only
            // item used to survive while the status claimed
            // "Trash emptied".
            let mut failed = 0usize;
            for dir in [&files, &info] {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for e in rd.flatten() {
                        let p = e.path();
                        let ok = if p.is_dir() && !p.is_symlink() {
                            std::fs::remove_dir_all(&p).is_ok()
                        } else {
                            std::fs::remove_file(&p).is_ok()
                        };
                        if !ok { failed += 1; }
                    }
                }
            }
            println!("FILES_TRASH_EMPTIED failed={}", failed);
            self.set_status(if failed == 0 {
                "Trash emptied".to_string()
            } else {
                format!("Trash emptied except {} item{} that could not be deleted",
                        failed, if failed == 1 { "" } else { "s" })
            });
            self.clear_selection();
            self.refresh();
            self.draw();
        } else if action == "delete-now-confirmed" && self.in_trash {
            let (_, info_dir) = trash_dirs();
            let mut failed = 0usize;
            let mut done = 0usize;
            for path in self.selected_paths() {
                let ok = if path.is_dir() && !path.is_symlink() { std::fs::remove_dir_all(&path).is_ok() } else { std::fs::remove_file(&path).is_ok() };
                if ok {
                    done += 1;
                    if let Some(name) = path.file_name() {
                        let _ = std::fs::remove_file(info_dir.join(format!("{}.trashinfo", name.to_string_lossy())));
                    }
                } else {
                    failed += 1;
                }
                println!("FILES_DELETE_NOW ok={} path={}", ok, path.to_string_lossy());
            }
            // R14: permanent delete said nothing either way.
            self.set_status(if failed == 0 {
                format!("Permanently deleted {} item{}", done, if done == 1 { "" } else { "s" })
            } else {
                format!("Could not delete {} item{}", failed, if failed == 1 { "" } else { "s" })
            });
            self.clear_selection();
            self.refresh();
            self.draw();
        } else if let Some(idx) = action.strip_prefix("entry:") {
            if let Ok(i) = idx.parse::<usize>() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let double = now - self.last_click.0 < self.theme.metrics.double_click_ms as u64 && self.selected == Some(i);
                self.last_click = (now, 0, 0);
                self.set_single(i);
                if double {
                    self.open_entry(i);
                } else {
                    self.draw();
                }
            }
        }
    }
}


impl Files {
    // ---- selection ----
    fn set_single(&mut self, i: usize) {
        self.selected = Some(i);
        self.selection.clear();
        self.selection.insert(i);
        self.anchor = Some(i);
    }
    fn clear_selection(&mut self) {
        self.selected = None;
        self.selection.clear();
        self.anchor = None;
    }
    fn selected_paths(&self) -> Vec<PathBuf> {
        if self.selection.is_empty() {
            return self.selected_path().into_iter().collect();
        }
        self.selection.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.path.clone()).collect()
    }
    /// Move explicit paths to Trash (the selection, or a drag's
    /// paths — an ancestor-column drag is not in the selection).
    fn trash_paths(&mut self, paths: Vec<PathBuf>) {
        let mut trashed: Vec<(String, PathBuf)> = Vec::new();
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            match trash_file(&path) {
                Ok(stored) => {
                    println!("FILES_TRASHED name={} stored={}", name, stored);
                    trashed.push((stored, path));
                }
                Err(err) => println!("FILES_TRASH_ERROR {}", err),
            }
        }
        if !trashed.is_empty() {
            self.set_status(format!("Moved {} item{} to Trash", trashed.len(), if trashed.len() == 1 { "" } else { "s" }));
            self.push_undo("move to Trash", Undo::Trash { items: trashed });
        }
        self.clear_selection();
        self.refresh();
        self.draw();
    }
    fn select_all(&mut self) {
        self.selection = (0..self.entries.len()).collect();
        if self.selected.is_none() && !self.entries.is_empty() {
            self.selected = Some(0);
        }
        println!("FILES_SELECT_ALL count={}", self.selection.len());
        self.set_status(markhor_appkit::fmt_selected(self.selection.len(), self.entries.len()));
        self.draw();
    }
    /// Click selection with modifiers (state mask bits:
    /// Shift=1, Control=4, Mod4/Super=64).
    fn click_select(&mut self, i: usize, state: u16) {
        let cmd = state & 4 != 0 || state & 64 != 0;
        let shift = state & 1 != 0;
        if shift {
            let a = self.anchor.unwrap_or(i);
            let (lo, hi) = if a <= i { (a, i) } else { (i, a) };
            if !cmd {
                self.selection.clear();
            }
            for j in lo..=hi {
                self.selection.insert(j);
            }
            self.selected = Some(i);
        } else if cmd {
            if self.selection.contains(&i) {
                self.selection.remove(&i);
                if self.selected == Some(i) {
                    self.selected = self.selection.iter().next().copied();
                }
            } else {
                self.selection.insert(i);
                self.selected = Some(i);
            }
            self.anchor = Some(i);
        } else {
            self.set_single(i);
        }
        println!("FILES_SELECT count={} primary={:?}", self.selection.len(), self.selected);
    }
    fn move_selection(&mut self, delta: i32) {
        if self.entries.is_empty() {
            return;
        }
        let cur = self.selected.unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, self.entries.len() as i32 - 1) as usize;
        self.set_single(next);
        println!("FILES_SELECT count=1 primary={}", next);
        self.draw();
    }
    fn grid_cols(&self) -> i32 {
        let gx0 = self.sidebar_w + self.theme.metrics.spacing_lg;
        let cell_w = grid_cell(self.icon_size, &self.theme.metrics).0;
        ((self.w - gx0 - 8) / cell_w).max(1)
    }

    // ---- navigation history ----
    /// Owner #16: leaving a search by navigating (opening a
    /// folder result, breadcrumb, sidebar) clears the query —
    /// the old code kept it, so the new folder instantly
    /// re-searched the same text and looked broken.
    fn clear_search(&mut self) {
        self.search_text.clear();
        self.search_cursor = 0;
        self.search_focus = false;
        self.search_all_selected = false;
        self.smart_active = None;
    }

    fn navigate_push(&mut self, dir: PathBuf, in_trash: bool) {
        if dir != self.dir || in_trash != self.in_trash || self.smart_active.is_some() {
            self.back_stack.push((self.dir.clone(), self.in_trash));
            self.fwd_stack.clear();
        }
        self.tag_filter = None;
        self.clear_search();
        self.path_edit = None;
        self.status.clear();
        self.navigate(dir, in_trash);
    }

    // ---- Owner #15: inline path bar ----
    fn path_edit_begin(&mut self, initial: Option<String>) {
        if self.in_trash {
            return;
        }
        let select_all = initial.is_none();
        let text = initial.unwrap_or_else(|| self.dir.to_string_lossy().to_string());
        let cursor = text.len();
        self.path_edit = Some(PathEdit { text, cursor, select_all, error: None, completions: 0 });
        self.search_focus = false;
        println!("FILES_PATH_EDIT_BEGIN text={}", self.path_edit.as_ref().map(|p| p.text.clone()).unwrap_or_default());
        self.draw();
    }

    fn path_edit_cancel(&mut self) {
        if self.path_edit.take().is_some() {
            println!("FILES_PATH_EDIT_CANCEL");
            self.draw();
        }
    }

    fn path_edit_commit(&mut self) {
        let Some(pe) = self.path_edit.clone() else { return };
        let input = pe.text.trim().to_string();
        if input.is_empty() {
            self.path_edit_cancel();
            return;
        }
        let path = resolve_path_input(&input, &self.dir.clone());
        if path.is_dir() {
            println!("FILES_PATH_EDIT_GO path={}", path.to_string_lossy());
            self.path_edit = None;
            self.navigate_push(path, false);
        } else if path.exists() {
            // A file: show it in its folder, selected.
            let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("/"));
            println!("FILES_PATH_EDIT_GO path={} file=1", path.to_string_lossy());
            self.path_edit = None;
            self.navigate_push(parent, false);
            if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
                self.set_single(idx);
                self.draw();
            }
        } else {
            // Invalid: stay editing, red field + status, no
            // silent nothing.
            let msg = format!("No such folder: {}", input);
            if let Some(pe) = &mut self.path_edit {
                pe.error = Some(msg.clone());
            }
            self.set_status(msg);
            println!("FILES_PATH_EDIT_INVALID input={}", input);
            self.draw();
        }
    }

    /// Tab completion: extend to the common prefix; a unique
    /// candidate completes fully (dirs get their `/`).
    fn path_edit_complete(&mut self) {
        let Some(pe) = self.path_edit.clone() else { return };
        if pe.cursor != pe.text.len() {
            return;
        }
        let cands = path_completions(&pe.text, &self.dir.clone());
        if cands.is_empty() {
            self.set_status("No completions");
            self.draw();
            return;
        }
        let completed = if cands.len() == 1 {
            cands[0].clone()
        } else {
            common_prefix(&cands)
        };
        if let Some(pe) = &mut self.path_edit {
            if completed.len() > pe.text.len() {
                pe.text = completed;
                pe.cursor = pe.text.len();
                pe.error = None;
            }
            pe.completions = cands.len();
        }
        if cands.len() > 1 {
            let names: Vec<String> = cands.iter().take(6)
                .map(|c| c.trim_end_matches('/').rsplit('/').next().unwrap_or(c).to_string())
                .collect();
            self.set_status(format!("{} completions: {}{}", cands.len(), names.join("  "), if cands.len() > 6 { " …" } else { "" }));
        }
        println!("FILES_PATH_EDIT_COMPLETE candidates={} text={}", cands.len(),
            self.path_edit.as_ref().map(|p| p.text.clone()).unwrap_or_default());
        self.draw();
    }
    fn go_back(&mut self) {
        if let Some((dir, trash)) = self.back_stack.pop() {
            self.fwd_stack.push((self.dir.clone(), self.in_trash));
            self.tag_filter = None;
            self.clear_search();
            self.path_edit = None;
            self.navigate(dir, trash);
            println!("FILES_BACK path={}", self.dir.to_string_lossy());
        } else if self.in_trash {
            self.navigate_push(home(), false);
        } else if let Some(parent) = self.dir.parent().map(|p| p.to_path_buf()) {
            self.navigate_push(parent, false);
        }
    }
    fn go_forward(&mut self) {
        if let Some((dir, trash)) = self.fwd_stack.pop() {
            self.back_stack.push((self.dir.clone(), self.in_trash));
            self.tag_filter = None;
            self.clear_search();
            self.path_edit = None;
            self.navigate(dir, trash);
            println!("FILES_FORWARD path={}", self.dir.to_string_lossy());
        } else {
            self.set_status("Nothing to go forward to");
            self.draw();
        }
    }

    // ---- undo ----
    fn push_undo(&mut self, label: &str, undo: Undo) {
        self.undo_stack.push((label.to_string(), undo));
        if self.undo_stack.len() > 50 {
            self.undo_stack.remove(0);
        }
    }
    fn do_undo(&mut self) {
        let Some((label, undo)) = self.undo_stack.pop() else {
            self.set_status("Nothing to undo");
            self.draw();
            return;
        };
        let mut ok = 0usize;
        let mut rekeys: Vec<(PathBuf, PathBuf)> = Vec::new();
        match &undo {
            Undo::Rename { from, to } => {
                if std::fs::rename(to, from).is_ok() {
                    ok += 1;
                    rekeys.push((to.clone(), from.clone()));
                }
            }
            Undo::Trash { items } => {
                for (stored, _orig) in items {
                    if restore_file(stored).is_ok() {
                        ok += 1;
                    }
                }
            }
            Undo::Restore { items } => {
                for (_stored, orig) in items {
                    if trash_file(orig).is_ok() {
                        ok += 1;
                    }
                }
            }
            Undo::Move { pairs } => {
                for (src, dst) in pairs {
                    if std::fs::rename(dst, src).is_ok()
                        || (copy_recursive(dst, src).is_ok()
                            && if dst.is_dir() { std::fs::remove_dir_all(dst).is_ok() } else { std::fs::remove_file(dst).is_ok() })
                    {
                        ok += 1;
                        rekeys.push((dst.clone(), src.clone()));
                    }
                }
            }
            Undo::Created { paths } => {
                for p in paths {
                    let r = if p.is_dir() && !p.is_symlink() {
                        std::fs::remove_dir_all(p)
                    } else {
                        std::fs::remove_file(p)
                    };
                    if r.is_ok() {
                        ok += 1;
                    }
                }
            }
        }
        for (a, b) in &rekeys { self.rekey_meta(a, b); }
        println!("FILES_UNDO label={} ok={}", label, ok);
        self.set_status(format!("Undid {}", label));
        self.refresh();
        self.draw();
    }

    // ---- paste with progress / keep-both ----
    /// R7: Paste is offered for a foreign file/image copy
    /// too, not only Minder's own JSON clipboard (Ctrl+V
    /// worked, the menu greyed it out).
    fn paste_available(&self) -> bool {
        if clip_read().is_some() { return true; }
        let owner = self.clip.owner(&self.conn);
        if owner == 0 { return false; }
        let now = markhor_appkit::monotonic_ms();
        let (cached_owner, cached, at) = self.paste_probe.get();
        if cached_owner == owner && now.saturating_sub(at) < 2000 {
            return cached;
        }
        let available = self.clip.has_files_or_image(&self.conn);
        self.paste_probe.set((owner, available, now));
        available
    }

    fn paste_into(&mut self, dest_dir: PathBuf) {
        // S12-003: the X selection first (a copy in Thunar/
        // Nautilus/GTK, or another Minder window, which also
        // sets it); the JSON clipboard is the fallback for
        // when the copying window has since closed.
        self.paste_consumes_clip = true;
        if let Some((cut, paths)) = self.clip.get_files(&self.conn) {
            self.transfer_into(cut, paths, dest_dir);
            return;
        }
        // S12-003 image leg: a picture copied in a foreign
        // app (image/png, no file list) pastes as a new PNG
        // file here, before the stale-JSON fallback.
        if let Some(bytes) = self.clip.get_image_png(&self.conn) {
            let target = dest_dir.join(unique_name(&dest_dir, "Pasted Image.png"));
            match std::fs::write(&target, &bytes) {
                Ok(()) => {
                    println!("FILES_PASTE_IMAGE {} bytes={}",
                        target.to_string_lossy(), bytes.len());
                    self.push_undo("paste image",
                        Undo::Created { paths: vec![target] });
                    self.set_status("Pasted image");
                    self.refresh();
                }
                Err(e) => self.set_status(format!("Could not paste image: {}", e)),
            }
            self.paste_consumes_clip = false;
            self.draw();
            return;
        }
        // R7 stale-paste guard: if a live owner holds the
        // clipboard but it is not files/image (the user
        // copied TEXT in another app after copying files
        // here), the JSON fallback must not resurrect the
        // old file copy. JSON is only for ownerless
        // clipboard (copying window closed).
        if self.clip.owner(&self.conn) != 0 {
            self.paste_consumes_clip = false;
            self.set_status("Nothing to paste \u{2014} the clipboard holds no files");
            self.draw();
            return;
        }
        let Some((cut, paths)) = clip_read() else {
            self.paste_consumes_clip = false;
            self.set_status("Nothing to paste — the clipboard is empty");
            self.draw();
            return;
        };
        self.transfer_into(cut, paths, dest_dir);
    }
    fn transfer_into(&mut self, cut: bool, paths: Vec<PathBuf>, dest_dir: PathBuf) {
        // symlink_metadata, not exists(): a dangling
        // symlink is still a real item to paste.
        let paths: Vec<PathBuf> = xdnd::dedupe_paths(paths.into_iter()
            .filter(|p| std::fs::symlink_metadata(p).is_ok()).collect());
        if !dest_dir.is_dir() {
            self.paste_consumes_clip = false;
            self.set_status("That destination folder no longer exists");
            self.draw();
            return;
        }
        if paths.is_empty() {
            self.paste_consumes_clip = false;
            self.set_status("Nothing to paste");
            self.draw();
            return;
        }
        // Refuse dropping a folder into itself/descendant
        // (including dest == src: copy-into-itself).
        for src in &paths {
            if src.is_dir() && !src.is_symlink() && xdnd::is_within(src, &dest_dir) {
                self.paste_consumes_clip = false;
            self.set_status("Cannot move a folder into itself");
                self.draw();
                return;
            }
        }
        let total: u64 = paths.iter().map(|p| total_size(p)).sum();
        let files: u64 = paths.iter().map(|p| count_files(p)).sum();
        if total > 20_000_000 || files > 50 {
            // Large transfer: worker thread + progress overlay + cancel.
            let done = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (tx, rx) = std::sync::mpsc::channel();
            let (d2, c2) = (done.clone(), cancel.clone());
            let n_paths = paths.len();
            let dest2 = dest_dir.clone();
            std::thread::spawn(move || {
                let mut pairs = Vec::new();
                let mut n = 0usize;
                for src in &paths {
                    if c2.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    let name = src.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                    if cut && src.parent() == Some(dest2.as_path()) {
                        n += 1;
                        continue;
                    }
                    let target = dest2.join(unique_name(&dest2, &name));
                    let ok = if cut && std::fs::rename(src, &target).is_ok() {
                        d2.fetch_add(total_size(&target), std::sync::atomic::Ordering::Relaxed);
                        true
                    } else if copy_progress(src, &target, &d2, &c2).is_ok() {
                        if cut {
                            // A move whose source could not be
                            // removed is a copy, not a move:
                            // report it as not transferred
                            // instead of claiming success.
                            if src.is_dir() && !src.is_symlink() {
                                std::fs::remove_dir_all(src).is_ok()
                            } else {
                                std::fs::remove_file(src).is_ok()
                            }
                        } else {
                            true
                        }
                    } else {
                        if target.is_dir() && !target.is_symlink() {
                            let _ = std::fs::remove_dir_all(&target);
                        } else {
                            let _ = std::fs::remove_file(&target);
                        }
                        false
                    };
                    if ok {
                        n += 1;
                        pairs.push((src.clone(), target));
                    }
                }
                let cancelled = c2.load(std::sync::atomic::Ordering::Relaxed);
                let _ = tx.send((n, pairs, cancelled));
            });
            self.progress = Some(Progress {
                label: format!("{} {} item{} to {}", if cut { "Moving" } else { "Copying" }, n_paths, if n_paths == 1 { "" } else { "s" }, dest_dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dest_dir.to_string_lossy().to_string())),
                done,
                total: total.max(1),
                cancel,
                rx,
                cut,
                dest: dest_dir,
            });
            println!("FILES_PROGRESS_START total={} files={}", total, files);
            self.draw();
            return;
        }
        let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut kept_both = 0usize;
        for src in &paths {
            let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if cut && src.parent() == Some(dest_dir.as_path()) {
                pairs.push((src.clone(), src.clone()));
                continue;
            }
            if dest_dir.join(&name).exists() {
                kept_both += 1;
            }
            let target = dest_dir.join(unique_name(&dest_dir, &name));
            let ok = if cut {
                std::fs::rename(src, &target).is_ok()
                    || (copy_recursive(src, &target).is_ok()
                        && if src.is_dir() && !src.is_symlink() { std::fs::remove_dir_all(src).is_ok() } else { std::fs::remove_file(src).is_ok() })
            } else {
                copy_recursive(src, &target).is_ok()
            };
            if !ok {
                // No partial debris: a failed copy used to
                // leave a half-written target behind that
                // looked like a successful paste.
                if target.is_dir() && !target.is_symlink() {
                    let _ = std::fs::remove_dir_all(&target);
                } else {
                    let _ = std::fs::remove_file(&target);
                }
            }
            if ok {
                pairs.push((src.clone(), target));
            }
        }
        self.finish_transfer(cut, pairs, &dest_dir, kept_both, false);
    }
    fn finish_transfer(&mut self, cut: bool, pairs: Vec<(PathBuf, PathBuf)>, dest_dir: &Path, kept_both: usize, cancelled: bool) {
        let done = pairs.len();
        let consumes = std::mem::take(&mut self.paste_consumes_clip);
        if cut && !cancelled && done > 0 {
            let _ = std::fs::remove_file(clip_path());
            // R7: a completed cut-paste consumes the X
            // clipboard too, or the next paste (here or in a
            // foreign app) retries the moved-away paths.
            // Only for clipboard pastes: an intra-window
            // drag-move must not eat a pending cut copy.
            if consumes {
                self.clip.consume(&self.conn);
            }
        }
        if cut {
            for (a, b) in &pairs { self.rekey_meta(a, b); }
            let real: Vec<_> = pairs.iter().filter(|(a, b)| a != b).cloned().collect();
            if !real.is_empty() {
                self.push_undo("move", Undo::Move { pairs: real });
            }
        } else if !pairs.is_empty() {
            self.push_undo("copy", Undo::Created { paths: pairs.iter().map(|(_, b)| b.clone()).collect() });
        }
        println!("FILES_PASTE cut={} done={} into={} kept_both={} cancelled={}", cut, done, dest_dir.to_string_lossy(), kept_both, cancelled);
        self.set_status(if done == 0 && !cancelled {
            // Never report a silent no-op as success
            // ("Pasted 0 items", round-2 E2E).
            "Nothing was pasted \u{2014} the items could not be copied here".to_string()
        } else if cancelled {
            format!("Cancelled — {} item{} transferred", done, if done == 1 { "" } else { "s" })
        } else if kept_both > 0 {
            format!("Pasted {} item{} (kept both where names clashed)", done, if done == 1 { "" } else { "s" })
        } else {
            format!("Pasted {} item{}", done, if done == 1 { "" } else { "s" })
        });
        self.refresh();
        self.draw();
    }
    /// Phase 4: apply finished background jobs on the UI
    /// thread (status / undo / refresh / error prompt).
    fn poll_jobs(&mut self) {
        while let Ok(job) = self.jobs_rx.try_recv() {
            match job {
                JobDone::Compress { out, ok, count } => {
                    if ok {
                        println!("FILES_COMPRESS -> {} items={}", out.to_string_lossy(), count);
                        self.set_status(format!("Compressed to {}", out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                        self.push_undo("compress", Undo::Created { paths: vec![out] });
                    } else {
                        self.set_status("Compress failed");
                    }
                }
                JobDone::Extract { created } => {
                    if !created.is_empty() {
                        self.set_status(format!("Extracted to {}", created[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                        self.push_undo("extract", Undo::Created { paths: created });
                    } else {
                        self.set_status("Extract failed");
                    }
                }
                JobDone::Eject { mp, ok, error } => {
                    println!("FILES_EJECT path={} ok={} error={}", mp, ok, error);
                    self.set_status(if ok { format!("Ejected {}", mp) }
                        else if error.is_empty() { format!("Could not eject {}", mp) }
                        else { format!("Could not eject {}: {}", mp, error) });
                    if ok && self.dir.to_string_lossy() == mp {
                        self.navigate(home(), false);
                    }
                }
                JobDone::Connect { url, edit, result } => match result {
                    Ok(_) => {
                        self.set_status(format!("Connected to {} — see Locations", url));
                        println!("FILES_CONNECT_OK url={}", redact_url(&url));
                    }
                    Err(error) => {
                        println!("FILES_CONNECT_ERROR url={}", redact_url(&url));
                        self.dialog = Some(Dialog::Prompt { kind: PromptKind::Connect, edit, error });
                    }
                },
                JobDone::Search { gen, paths, truncated, ms } => {
                    // Owner #16: apply only the live generation;
                    // a stale worker (superseded keystroke) is
                    // dropped. No refresh() here — that would
                    // reschedule the search forever.
                    if gen == self.search_gen && self.search_active() {
                        let prev_selected: Vec<PathBuf> = self.selected_paths();
                        self.entries = paths.into_iter().map(Self::entry_for).collect();
                        self.sort_entries();
                        self.entries_gen = self.entries_gen.wrapping_add(1);
                        self.selection = prev_selected.iter()
                            .filter_map(|p| self.entries.iter().position(|e| &e.path == p))
                            .collect();
                        self.selected = self.selection.iter().next().copied();
                        self.search_running = false;
                        self.search_truncated = truncated;
                        self.search_result_count = self.entries.len();
                        let scope = if self.search_everywhere { "Everywhere".to_string() } else { self.dir.to_string_lossy().to_string() };
                        self.set_status(format!(
                            "{} result{} for \u{201c}{}\u{201d} in {}{}",
                            self.entries.len(),
                            if self.entries.len() == 1 { "" } else { "s" },
                            self.search_text.trim(),
                            scope,
                            if truncated { " (first 500 shown)" } else { "" },
                        ));
                        println!("FILES_SEARCH_RECURSIVE dir={} q={} results={} everywhere={} ms={} truncated={}",
                            scope, self.search_text, self.entries.len(), self.search_everywhere, ms, truncated);
                        if let Some(name) = &self.smart_active {
                            println!("FILES_SMART_RESULTS name={} results={}", name, self.entries.len());
                        }
                    } else {
                        println!("FILES_SEARCH_STALE gen={} live={}", gen, self.search_gen);
                    }
                    self.draw();
                    continue;
                }
            }
            self.refresh();
            self.draw();
        }
    }
    fn poll_progress(&mut self) {
        let Some(p) = &self.progress else { return };
        match p.rx.try_recv() {
            Ok((n, pairs, cancelled)) => {
                let (cut, dest) = (p.cut, p.dest.clone());
                self.progress = None;
                println!("FILES_PROGRESS_DONE done={} cancelled={}", n, cancelled);
                self.finish_transfer(cut, pairs, &dest, 0, cancelled);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.progress = None;
                self.set_status("Transfer failed");
                self.refresh();
                self.draw();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if self.progress_last_draw.elapsed().as_millis() >= 120 {
                    self.progress_last_draw = std::time::Instant::now();
                    self.draw();
                }
            }
        }
    }

    // ---- XDND cross-window drag-and-drop (v0.0.21) ----
    //
    // Target side: XdndAware on the main window; Enter records
    // the source + offered types, Position negotiates (copy by
    // default, move when the source proposes move) and
    // highlights the destination, Drop converts XdndSelection
    // to text/uri-list (or x-special/gnome-copied-files) and
    // Finished reports what was actually performed. For MOVE
    // the target copies and the source deletes the originals
    // after Finished success (XDND convention) — so a no-op
    // drop (items already in the destination) reports COPY,
    // never move, or the source would delete the only copy.
    //
    // Source side: an active drag grabs pointer+keyboard,
    // owns XdndSelection, tracks the XdndAware window under
    // the pointer through WM frames, and shows an
    // override-redirect ghost. Cross-window default COPY;
    // Ctrl/Super (Cmd) proposes MOVE; Alt proposes copy.

    /// Where would a drop at window-local (x, y) land?
    /// (destination, highlight rect, refusal reason). A folder
    /// entry / sidebar place / pinned favourite under the
    /// pointer wins; anywhere else in the window means the
    /// current folder. The Trash view and the Trash place
    /// refuse drops outright.
    fn xdnd_resolve_dest(&self, x: i32, y: i32) -> (Option<PathBuf>, Option<(i32, i32, i32, i32)>, &'static str) {
        let m = &self.theme.metrics;
        let content = (
            self.sidebar_w + m.spacing_sm,
            self.content_top(),
            (self.w - self.sidebar_w - 2 * m.spacing_sm).max(1),
            (self.h - self.content_top() - m.spacing_xl).max(1),
        );
        if let Some(hit) = self.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h) {
            // Drop onto a tab pill from another window too.
            if let Some(idx) = hit
                .action
                .strip_prefix("tab:")
                .or_else(|| hit.action.strip_prefix("tab-close:"))
                .and_then(|v| v.parse::<usize>().ok())
            {
                let rect = Some((hit.x, hit.y, hit.w, hit.h));
                return match self.tabset.tabs.get(idx) {
                    Some(tab) if tab.smart.is_some() => (None, rect, "Smart folders are saved searches"),
                    Some(tab) if tab.in_trash => (None, rect, "Cannot drop into Trash"),
                    Some(tab) if tab.dir.is_dir() => (Some(tab.dir.clone()), rect, ""),
                    _ => (None, rect, "That folder does not exist yet"),
                };
            }
        }
        if self.in_trash {
            return (None, Some(content), "Cannot drop into Trash");
        }
        if let Some(hit) = self.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h) {
            let rect = Some((hit.x, hit.y, hit.w, hit.h));
            if let Some(idx) = hit.action.strip_prefix("entry:").and_then(|v| v.parse::<usize>().ok()) {
                if let Some(entry) = self.entries.get(idx) {
                    if entry.is_dir {
                        return (Some(entry.path.clone()), rect, "");
                    }
                }
            } else if is_column_entry_action(&hit.action) {
                // A folder entry in any column is the
                // destination; a file entry falls through to
                // the current folder below.
                if let Some(path) = column_folder_target(&hit.action, &self.entries) {
                    return (Some(path), rect, "");
                }
            } else if let Some(label) = hit.action.strip_prefix("place:") {
                if label == TRASH_PLACE {
                    return (None, rect, "Cannot drop into Trash");
                }
                if let Some((_, path)) = self.places().into_iter().find(|(l, _)| l == label) {
                    if path.is_dir() {
                        return (Some(path), rect, "");
                    }
                    return (None, rect, "That folder does not exist yet");
                }
            } else if let Some(path) = hit.action.strip_prefix("favgo:") {
                let path = PathBuf::from(path);
                if path.is_dir() {
                    return (Some(path), rect, "");
                }
                if let Some(parent) = path.parent() {
                    if parent.is_dir() {
                        return (Some(parent.to_path_buf()), rect, "");
                    }
                }
                return (None, rect, "That folder does not exist yet");
            }
        }
        if self.dir.is_dir() {
            (Some(self.dir.clone()), Some(content), "")
        } else {
            (None, Some(content), "That folder does not exist yet")
        }
    }

    fn xdnd_hover_status(hover: &XHover) -> String {
        if hover.accept {
            let dest = hover.dest.as_ref().map(|d| {
                d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| d.to_string_lossy().to_string())
            }).unwrap_or_default();
            format!("Drop to {} into {}", hover.action.name(), dest)
        } else if hover.reason.is_empty() {
            "Cannot drop here".to_string()
        } else {
            hover.reason.to_string()
        }
    }

    /// Perform a received drop: copy `paths` into `dest`
    /// (synchronously — Finished must not be sent until the
    /// data is really there, so the large-transfer progress
    /// path is deliberately not used here). Returns
    /// (success, action performed, items transferred).
    fn xdnd_drop_transfer(&mut self, paths: Vec<PathBuf>, dest: &Path, action: XAction) -> (bool, XAction, usize) {
        // symlink_metadata, not exists(): a dangling
        // symlink is still a real item to paste.
        let paths: Vec<PathBuf> = xdnd::dedupe_paths(paths.into_iter()
            .filter(|p| std::fs::symlink_metadata(p).is_ok()).collect());
        if paths.is_empty() {
            self.set_status("Drop contained no local files");
            return (false, XAction::Copy, 0);
        }
        if !dest.is_dir() {
            self.set_status("Drop folder no longer exists");
            return (false, XAction::Copy, 0);
        }
        // Refuse dropping a folder into itself/descendant, or
        // an item onto itself as the destination folder.
        for src in &paths {
            if dest == src || (src.is_dir() && !src.is_symlink() && xdnd::is_within(src, dest)) {
                self.set_status("Cannot drop a folder into itself");
                return (false, XAction::Copy, 0);
            }
        }
        let already: Vec<bool> = paths.iter().map(|p| p.parent() == Some(dest)).collect();
        if action == XAction::Move && already.iter().all(|a| *a) {
            // No-op move: report COPY so a move source does
            // not delete the items that are already here.
            // (R7: a COPY drop of already-here items instead
            // duplicates them keep-both, like Alt-drag
            // within the window; it used to no-op.)
            self.set_status(format!("Already in {} — nothing to {}", dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dest.to_string_lossy().to_string()), action.name()));
            return (true, XAction::Copy, paths.len());
        }
        let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut failed = false;
        for (src, is_already) in paths.iter().zip(already.iter()) {
            if *is_already && action == XAction::Move {
                continue;
            }
            let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.is_empty() {
                failed = true;
                continue;
            }
            let target = dest.join(unique_name(dest, &name));
            if copy_recursive(src, &target).is_ok() {
                pairs.push((src.clone(), target));
            } else {
                // No partial debris that looks like success.
                if target.is_dir() && !target.is_symlink() {
                    let _ = std::fs::remove_dir_all(&target);
                } else {
                    let _ = std::fs::remove_file(&target);
                }
                failed = true;
            }
        }
        if pairs.is_empty() {
            self.set_status("Drop failed — nothing could be copied");
            return (false, XAction::Copy, 0);
        }
        // If some items were already here (move) or any item
        // FAILED, the performed action is copy: reporting
        // move would make the source delete originals whose
        // copy never landed (R7 data-loss fix).
        let performed = if failed
            || (action == XAction::Move && already.iter().any(|a| *a))
        { XAction::Copy } else { action };
        if performed == XAction::Move {
            // Source deletes originals next: metadata follows.
            for (a, b) in &pairs { self.rekey_meta(a, b); }
        }
        if performed == XAction::Copy {
            // Undoable: the originals still exist. A performed
            // MOVE gets no undo entry here — the source is
            // about to delete the originals, and renaming the
            // copies back in that window could destroy data.
            self.push_undo("copy", Undo::Created { paths: pairs.iter().map(|(_, b)| b.clone()).collect() });
        }
        let n = pairs.len();
        self.set_status(format!(
            "{} {} item{} into {}",
            if performed == XAction::Move { "Moved" } else { "Copied" },
            n,
            if n == 1 { "" } else { "s" },
            dest.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| dest.to_string_lossy().to_string())
        ));
        self.refresh();
        (!failed, performed, n)
    }

    fn xdnd_release_selection(&mut self) {
        if let Ok(cookie) = self.conn.get_selection_owner(self.xdnd.selection) {
            if let Ok(reply) = cookie.reply() {
                if reply.owner == self.win {
                    let _ = self.conn.set_selection_owner(0u32, self.xdnd.selection, Time::CURRENT_TIME);
                    let _ = self.conn.flush();
                }
            }
        }
    }

    /// Bounded waits: a pending drop conversion or an awaited
    /// Finished that never arrives must not wedge the drag
    /// state (or, worse, delete originals on a guess).
    fn xdnd_tick(&mut self) {
        let now = std::time::Instant::now();
        if self.xdnd_pending.as_ref().map(|p| now >= p.deadline).unwrap_or(false) {
            if let Some(p) = self.xdnd_pending.take() {
                xdnd::send_finished(&self.conn, &self.xdnd, self.win, p.source, p.version, false, XAction::Copy);
                println!("FILES_XDND_FINISHED success=false action=copy items=0 timeout=1 dest={}", p.dest.to_string_lossy());
                self.set_status("Drop timed out — the source sent no data");
                self.draw();
            }
        }
        if self.xdnd_await.as_ref().map(|a| now >= a.deadline).unwrap_or(false) {
            if let Some(a) = self.xdnd_await.take() {
                self.xdnd_offer = None;
                self.xdnd_release_selection();
                println!("FILES_XDND_SOURCE_TIMEOUT target={:#x} items={}", a.target, a.paths.len());
                self.set_status("Drop timed out — originals kept");
                self.draw();
            }
        }
    }

    /// Route XDND protocol events. Returns true when consumed.
    fn handle_xdnd_event(&mut self, event: &Event) -> bool {
        let atoms = self.xdnd;
        match event {
            Event::ClientMessage(e) if e.type_ == atoms.enter => {
                let data = e.data.as_data32();
                let source = data[0];
                let version = match data[1] >> 24 {
                    0 => 1,
                    v => v.min(xdnd::XDND_VERSION),
                };
                let types = xdnd::enter_types(&self.conn, &atoms, source, &data);
                let supported = atoms.choose_type(&types).is_some();
                println!(
                    "FILES_XDND_ENTER source={:#x} version={} types={} supported={}",
                    source,
                    version,
                    types.iter().map(|t| atoms.type_name(*t)).collect::<Vec<_>>().join(","),
                    supported
                );
                self.xdnd_hover = Some(XHover {
                    source,
                    version,
                    types,
                    dest: None,
                    rect: None,
                    action: XAction::Copy,
                    accept: false,
                    reason: "",
                });
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.position => {
                let data = e.data.as_data32();
                let source = data[0];
                let (root_x, root_y) = ((data[2] >> 16) as u16 as i16 as i32, data[2] as u16 as i16 as i32);
                let proposed = atoms.action_of(data[4]);
                let action = xdnd::negotiate(proposed);
                let Some(hover) = self.xdnd_hover.as_ref().filter(|h| h.source == source) else {
                    // Position without Enter: refuse honestly.
                    xdnd::send_status(&self.conn, &atoms, self.win, source, false, XAction::Copy);
                    return true;
                };
                let supported = atoms.choose_type(&hover.types).is_some();
                // Root -> window-local for hit resolution.
                let (lx, ly) = self.conn
                    .translate_coordinates(self.root, self.win, root_x as i16, root_y as i16)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|r| (r.dst_x as i32, r.dst_y as i32))
                    .unwrap_or((root_x, root_y));
                let (mut dest, rect, mut reason) = self.xdnd_resolve_dest(lx, ly);
                if !supported {
                    dest = None;
                    reason = "Unsupported drop type";
                }
                let accept = dest.is_some();
                let changed = {
                    let h = self.xdnd_hover.as_ref().unwrap();
                    h.dest != dest || h.rect != rect || h.action != action || h.accept != accept
                };
                if let Some(h) = &mut self.xdnd_hover {
                    h.dest = dest;
                    h.rect = rect;
                    h.action = action;
                    h.accept = accept;
                    h.reason = reason;
                }
                xdnd::send_status(&self.conn, &atoms, self.win, source, accept, action);
                if changed {
                    let h = self.xdnd_hover.as_ref().unwrap();
                    println!(
                        "FILES_XDND_POSITION accept={} action={} dest={}",
                        accept,
                        action.name(),
                        h.dest.as_ref().map(|d| d.to_string_lossy().to_string()).unwrap_or_default()
                    );
                    let status = Self::xdnd_hover_status(h);
                    self.set_status(status);
                    self.draw();
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.leave => {
                let source = e.data.as_data32()[0];
                if self.xdnd_hover.as_ref().map(|h| h.source == source).unwrap_or(false) {
                    self.xdnd_hover = None;
                    println!("FILES_XDND_LEAVE source={:#x}", source);
                    self.set_status("");
                    self.draw();
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.drop => {
                let data = e.data.as_data32();
                let (source, time) = (data[0], data[2]);
                let hover = if self.xdnd_hover.as_ref().map(|h| h.source == source).unwrap_or(false) {
                    self.xdnd_hover.take()
                } else {
                    None
                };
                match hover {
                    Some(h) if h.accept && h.dest.is_some() && atoms.choose_type(&h.types).is_some() => {
                        let dest = h.dest.clone().unwrap();
                        let chosen = atoms.choose_type(&h.types).unwrap();
                        println!(
                            "FILES_XDND_DROP source={:#x} action={} dest={} type={}",
                            source,
                            h.action.name(),
                            dest.to_string_lossy(),
                            atoms.type_name(chosen)
                        );
                        self.xdnd_pending = Some(XPending {
                            source,
                            version: h.version,
                            action: h.action,
                            dest,
                            chosen,
                            deadline: std::time::Instant::now() + std::time::Duration::from_secs(15),
                            incr: None,
                            prop: 0,
                        });
                        // Convert XdndSelection onto our window;
                        // the payload arrives as SelectionNotify.
                        let _ = self.conn.convert_selection(
                            self.win,
                            atoms.selection,
                            chosen,
                            atoms.selection,
                            // 0 is CurrentTime in X11 timestamps.
                            time,
                        );
                        let _ = self.conn.flush();
                        self.set_status("Receiving drop…");
                        self.draw();
                    }
                    other => {
                        let (version, reason) = match &other {
                            Some(h) => (h.version, if h.reason.is_empty() { "Cannot drop here" } else { h.reason }),
                            None => (xdnd::XDND_VERSION, "Cannot drop here"),
                        };
                        println!("FILES_XDND_DROP source={:#x} rejected=1 reason={}", source, reason);
                        xdnd::send_finished(&self.conn, &atoms, self.win, source, version, false, XAction::Copy);
                        println!("FILES_XDND_FINISHED success=false action=copy items=0");
                        self.set_status(reason);
                        self.draw();
                    }
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.status => {
                let data = e.data.as_data32();
                let (target, accept) = (data[0], data[1] & 1 != 0);
                let action = atoms.action_of(data[4]);
                let mut changed = false;
                if let Some(d) = &mut self.drag {
                    if let Some(s) = &mut d.source {
                        if s.target == target {
                            let negotiated = if accept { action.unwrap_or(s.proposed) } else { s.negotiated };
                            changed = s.accepted != Some(accept) || s.negotiated != negotiated;
                            s.accepted = Some(accept);
                            s.negotiated = negotiated;
                        }
                    }
                }
                if changed {
                    let negotiated = self.drag.as_ref().and_then(|d| d.source.as_ref()).map(|s| s.negotiated).unwrap_or(XAction::Copy);
                    println!("FILES_XDND_SOURCE_STATUS target={:#x} accept={} action={}", target, accept, negotiated.name());
                    self.set_status(if accept {
                        format!("Release to {} here", negotiated.name())
                    } else {
                        "Cannot drop there".to_string()
                    });
                    self.ghost_sync_badge();
                    self.draw();
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.finished => {
                let data = e.data.as_data32();
                let (target, success) = (data[0], data[1] & 1 != 0);
                let performed = atoms.action_of(data[2]);
                if let Some(a) = self.xdnd_await.take() {
                    self.xdnd_offer = None;
                    self.xdnd_release_selection();
                    // Delete originals only on a reported move
                    // (pre-v5 sources report no action: assume
                    // the negotiated one). A target that moved
                    // the files itself leaves nothing to delete;
                    // missing originals are skipped, never an
                    // error, so there is no double-delete harm.
                    let is_move = success
                        && match performed {
                            Some(XAction::Move) => true,
                            Some(_) => false,
                            None => a.version < 5 && a.negotiated == XAction::Move,
                        };
                    let mut deleted = 0usize;
                    if is_move {
                        for p in &a.paths {
                            let r = if p.is_dir() && !p.is_symlink() {
                                std::fs::remove_dir_all(p)
                            } else {
                                std::fs::remove_file(p)
                            };
                            if r.is_ok() {
                                deleted += 1;
                                // Dragged out of the Trash view:
                                // do not orphan its .trashinfo.
                                let (trash_files, trash_info) = trash_dirs();
                                if p.parent() == Some(trash_files.as_path()) {
                                    if let Some(name) = p.file_name() {
                                        let _ = std::fs::remove_file(
                                            trash_info.join(format!("{}.trashinfo", name.to_string_lossy())),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    let action_name = performed.map(|p| p.name()).unwrap_or_else(|| a.negotiated.name());
                    println!(
                        "FILES_XDND_SOURCE_FINISHED target={:#x} success={} action={} items={} deleted={}",
                        target,
                        success,
                        action_name,
                        a.paths.len(),
                        deleted
                    );
                    self.set_status(if !success {
                        "Drop was rejected — originals kept".to_string()
                    } else if is_move {
                        format!("Moved {} item{}", a.paths.len(), if a.paths.len() == 1 { "" } else { "s" })
                    } else {
                        format!("Copied {} item{}", a.paths.len(), if a.paths.len() == 1 { "" } else { "s" })
                    });
                    self.refresh();
                    self.draw();
                } else {
                    println!("FILES_XDND_SOURCE_FINISHED target={:#x} success={} stray=1", target, success);
                }
                true
            }
            Event::SelectionNotify(e) if e.selection == atoms.selection && e.requestor == self.win => {
                if self.xdnd_pending.is_none() { return true }
                if e.property == 0 {
                    let p = self.xdnd_pending.take().unwrap();
                    xdnd::send_finished(&self.conn, &atoms, self.win, p.source, p.version, false, XAction::Copy);
                    println!("FILES_XDND_FINISHED success=false action=copy items=0 refused=1 dest={}", p.dest.to_string_lossy());
                    self.set_status("Drop failed — the source refused the data");
                    self.draw();
                    return true;
                }
                let reply = self.conn
                    .get_property(false, self.win, e.property, AtomEnum::ANY, 0, 4_000_000)
                    .ok()
                    .and_then(|c| c.reply().ok());
                let Some(reply) = reply else {
                    let _ = self.conn.delete_property(self.win, e.property);
                    let _ = self.conn.flush();
                    let p = self.xdnd_pending.take().unwrap();
                    xdnd::send_finished(&self.conn, &atoms, self.win, p.source, p.version, false, XAction::Copy);
                    println!("FILES_XDND_FINISHED success=false action=copy items=0 dest={}", p.dest.to_string_lossy());
                    self.set_status("Drop failed — could not read the data");
                    self.draw();
                    return true;
                };
                if reply.type_ == atoms.incr {
                    // v0.0.35 INCR: value is the lower-bound size.
                    // Deleting the property signals readiness; the
                    // owner then sets chunk after chunk on it, each
                    // read+deleted by the PropertyNotify arm below,
                    // ending with a zero-length chunk.
                    let lower = reply.value32().and_then(|mut v| v.next()).unwrap_or(0);
                    if let Some(p) = &mut self.xdnd_pending {
                        p.incr = Some(xdnd::IncrReceiver::new());
                        p.prop = e.property;
                        p.deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    }
                    println!("FILES_XDND_INCR_BEGIN lower={} dest={}", lower,
                        self.xdnd_pending.as_ref().map(|p| p.dest.to_string_lossy().to_string()).unwrap_or_default());
                    let _ = self.conn.delete_property(self.win, e.property);
                    let _ = self.conn.flush();
                    self.set_status("Receiving large drop…");
                    self.draw();
                    return true;
                }
                let _ = self.conn.delete_property(self.win, e.property);
                let _ = self.conn.flush();
                let p = self.xdnd_pending.take().unwrap();
                let text = String::from_utf8_lossy(&reply.value).to_string();
                let paths = if p.chosen == atoms.gnome_copied_files {
                    xdnd::parse_gnome(&text).map(|(_, ps)| ps).unwrap_or_default()
                } else {
                    xdnd::parse_uri_list(&text)
                };
                let (success, performed, items) = self.xdnd_drop_transfer(paths, &p.dest.clone(), p.action);
                xdnd::send_finished(&self.conn, &atoms, self.win, p.source, p.version, success, performed);
                println!(
                    "FILES_XDND_FINISHED success={} action={} items={} dest={}",
                    success,
                    performed.name(),
                    items,
                    p.dest.to_string_lossy()
                );
                self.draw();
                true
            }
            Event::PropertyNotify(e) => {
                // Target side: an INCR chunk landed on our window.
                let is_chunk = e.window == self.win
                    && e.state == Property::NEW_VALUE
                    && self.xdnd_pending.as_ref().map(|p| p.incr.is_some() && p.prop == e.atom).unwrap_or(false);
                if is_chunk {
                    // Read AND delete: the delete is the owner's
                    // signal to send the next chunk.
                    let reply = self.conn
                        .get_property(true, self.win, e.atom, AtomEnum::ANY, 0, 4_000_000)
                        .ok()
                        .and_then(|c| c.reply().ok());
                    let _ = self.conn.flush();
                    let chunk = reply.map(|r| r.value).unwrap_or_default();
                    let result = match &mut self.xdnd_pending {
                        Some(p) => {
                            p.deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                            p.incr.as_mut().map(|r| r.push(&chunk))
                        }
                        None => None,
                    };
                    match result {
                        Some(Ok(Some(bytes))) => {
                            let p = self.xdnd_pending.take().unwrap();
                            let chunks = p.incr.as_ref().map(|r| r.chunks).unwrap_or(0);
                            println!("FILES_XDND_INCR_DONE bytes={} chunks={}", bytes.len(), chunks);
                            let text = String::from_utf8_lossy(&bytes).to_string();
                            let paths = if p.chosen == atoms.gnome_copied_files {
                                xdnd::parse_gnome(&text).map(|(_, ps)| ps).unwrap_or_default()
                            } else {
                                xdnd::parse_uri_list(&text)
                            };
                            let (success, performed, items) = self.xdnd_drop_transfer(paths, &p.dest.clone(), p.action);
                            xdnd::send_finished(&self.conn, &atoms, self.win, p.source, p.version, success, performed);
                            println!("FILES_XDND_FINISHED success={} action={} items={} incr=1 dest={}",
                                success, performed.name(), items, p.dest.to_string_lossy());
                            self.draw();
                        }
                        Some(Ok(None)) => {}
                        Some(Err(err)) => {
                            let p = self.xdnd_pending.take().unwrap();
                            xdnd::send_finished(&self.conn, &atoms, self.win, p.source, p.version, false, XAction::Copy);
                            println!("FILES_XDND_FINISHED success=false action=copy items=0 incr=1 error={} dest={}", err, p.dest.to_string_lossy());
                            self.set_status("Drop failed — transfer too large");
                            self.draw();
                        }
                        None => {}
                    }
                    return true;
                }
                // Source side: the INCR requestor deleted our last
                // chunk (or the INCR header) — send the next one.
                let is_delete = e.state == Property::DELETE
                    && self.xdnd_offer.as_ref()
                        .and_then(|o| o.incr_send.as_ref())
                        .map(|(req, prop, _, _)| *req == e.window && *prop == e.atom)
                        .unwrap_or(false);
                if is_delete {
                    let mut finished = false;
                    if let Some(offer) = &mut self.xdnd_offer {
                        if let Some((req, prop, target, sender)) = &mut offer.incr_send {
                            if let Some(chunk) = sender.next_chunk() {
                                let _ = self.conn.change_property(PropMode::REPLACE, *req, *prop, *target, 8, chunk.len() as u32, &chunk);
                                let _ = self.conn.flush();
                                if chunk.is_empty() {
                                    println!("FILES_XDND_SOURCE_INCR_DONE bytes={} chunks={}", sender.total(), sender.chunks);
                                    finished = true;
                                }
                            } else {
                                finished = true;
                            }
                        }
                        if finished {
                            offer.incr_send = None;
                        }
                    }
                    return true;
                }
                false
            }
            Event::SelectionRequest(e) if e.selection == atoms.selection => {
                // We are the drag source: serve the payload.
                let mut prop = e.property;
                // Build the payload first (immutable borrow), then
                // serve it in one property or via INCR (v0.0.35)
                // when it exceeds the single-property threshold.
                enum Serve { Targets, Bytes(Vec<u8>), Refuse }
                let serve = match &self.xdnd_offer {
                    Some(offer) if e.owner == self.win => {
                        if e.target == atoms.targets {
                            Serve::Targets
                        } else if e.target == atoms.uri_list {
                            Serve::Bytes(xdnd::format_uri_list(&offer.paths).into_bytes())
                        } else if e.target == atoms.gnome_copied_files {
                            Serve::Bytes(xdnd::format_gnome(offer.cut, &offer.paths).into_bytes())
                        } else if e.target == atoms.text_plain_utf8 || e.target == atoms.text_plain || e.target == atoms.utf8_string {
                            Serve::Bytes(xdnd::format_plain(&offer.paths).into_bytes())
                        } else {
                            Serve::Refuse
                        }
                    }
                    _ => Serve::Refuse,
                };
                match serve {
                    Serve::Targets => {
                        let list = [
                            atoms.targets,
                            atoms.uri_list,
                            atoms.gnome_copied_files,
                            atoms.text_plain_utf8,
                            atoms.text_plain,
                            atoms.utf8_string,
                        ];
                        let _ = self.conn.change_property32(PropMode::REPLACE, e.requestor, e.property, AtomEnum::ATOM, &list);
                    }
                    Serve::Bytes(bytes) if xdnd::needs_incr(bytes.len()) => {
                        // INCR header: type INCR, format 32, value =
                        // lower-bound size. Watch the requestor's
                        // property for the delete that starts chunks.
                        let _ = self.conn.change_window_attributes(
                            e.requestor,
                            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
                        );
                        let _ = self.conn.change_property32(PropMode::REPLACE, e.requestor, e.property, atoms.incr, &[bytes.len() as u32]);
                        if let Some(offer) = &mut self.xdnd_offer {
                            println!("FILES_XDND_SOURCE_INCR_BEGIN bytes={} items={} type={}", bytes.len(), offer.paths.len(), atoms.type_name(e.target));
                            offer.incr_send = Some((e.requestor, e.property, e.target, xdnd::IncrSender::new(bytes)));
                        }
                    }
                    Serve::Bytes(bytes) => {
                        let _ = self.conn.change_property(PropMode::REPLACE, e.requestor, e.property, e.target, 8, bytes.len() as u32, &bytes);
                    }
                    Serve::Refuse => prop = 0,
                }
                if prop != 0 {
                    if let Some(offer) = &self.xdnd_offer {
                        println!("FILES_XDND_SOURCE_SERVE type={} items={}", atoms.type_name(e.target), offer.paths.len());
                    }
                }
                let notify = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: e.time,
                    requestor: e.requestor,
                    selection: e.selection,
                    target: e.target,
                    property: prop,
                };
                let _ = self.conn.send_event(false, e.requestor, EventMask::NO_EVENT, notify);
                let _ = self.conn.flush();
                true
            }
            Event::SelectionClear(e) if e.selection == atoms.selection => {
                // Another drag took XdndSelection ownership.
                // (Our own release at drag end also lands here;
                // the offer is already gone by then, so only a
                // live offer counts as a real loss.)
                if self.xdnd_offer.is_some() && self.xdnd_await.is_none() {
                    self.xdnd_offer = None;
                    println!("FILES_XDND_SOURCE_SELECTION_LOST");
                }
                true
            }
            _ => false,
        }
    }

    // ---- source drag lifecycle ----

    /// Drop dragged items onto tab `idx` (intra-window
    /// semantics: move, Alt = copy). A Trash tab trashes the
    /// items; a smart-folder tab refuses honestly (it is a
    /// saved search, not a place); a vanished folder refuses.
    fn drop_on_tab(&mut self, idx: usize, paths: Vec<PathBuf>, copy: bool) {
        // The live fields may be ahead of the active snapshot.
        self.capture_active_tab();
        let Some(tab) = self.tabset.tabs.get(idx).cloned() else { return };
        match tab_drop_decision(&tab, copy, self.in_trash) {
            TabDrop::Transfer { copy } => {
                println!(
                    "FILES_DROP_TAB index={} copy={} into={} items={}",
                    idx,
                    copy,
                    tab.dir.to_string_lossy(),
                    paths.len()
                );
                self.transfer_into(!copy, paths, tab.dir.clone());
            }
            TabDrop::Trash => {
                println!("FILES_DROP_TAB index={} trash=1 items={}", idx, paths.len());
                self.trash_paths(paths);
            }
            TabDrop::RefuseSmart => {
                println!("FILES_DROP_TAB index={} refused=smart items={}", idx, paths.len());
                self.set_status("Smart folders are saved searches \u{2014} drop onto a folder tab instead");
                self.draw();
            }
            TabDrop::RefuseMissing => {
                println!("FILES_DROP_TAB index={} refused=missing into={} items={}", idx, tab.dir.to_string_lossy(), paths.len());
                self.set_status(format!("{} no longer exists", tab.dir.to_string_lossy()));
                self.draw();
            }
            TabDrop::RefuseTrashSource => {
                println!("FILES_DROP_TAB index={} refused=already-trash items={}", idx, paths.len());
                self.set_status("Those items are already in the Trash");
                self.draw();
            }
        }
    }

    /// Intra-window drop target under the pointer for the
    /// active drag: (rect, action) for the highlight + release
    /// handling. Sidebar places / pinned favourites always
    /// count. Icon/list/gallery drags keep their old rule (any
    /// entry hit). Column drags target folder entries in any
    /// column (never the dragged folder itself), and anywhere
    /// else in the content area means the current folder when
    /// some dragged item is not already in it (an ancestor-
    /// column item dropped on the final column) — the same
    /// fallback incoming XDND drops use.
    fn drag_target_at(
        &self,
        x: i32,
        y: i32,
        hit: Option<(i32, i32, i32, i32, String)>,
    ) -> Option<(i32, i32, i32, i32, String)> {
        let drag = self.drag.as_ref()?;
        if !drag.active {
            return None;
        }
        if let Some(hit) = hit {
            let action = &hit.4;
            if action.starts_with("place:") || action.starts_with("favgo:") {
                return Some(hit);
            }
            // Drop onto a tab pill (v0.0.26); the close x counts
            // as the pill. Overflow/+ buttons are not targets.
            if let Some(idx) = action
                .strip_prefix("tab:")
                .or_else(|| action.strip_prefix("tab-close:"))
                .and_then(|v| v.parse::<usize>().ok())
            {
                if idx < self.tabset.tabs.len() {
                    let pill = self
                        .hits
                        .iter()
                        .find(|hh| hh.action == format!("tab:{}", idx))
                        .map(|hh| (hh.x, hh.y, hh.w, hh.h))
                        .unwrap_or((hit.0, hit.1, hit.2, hit.3));
                    return Some((pill.0, pill.1, pill.2, pill.3, format!("tab:{}", idx)));
                }
            }
            if !drag.column {
                if action.starts_with("entry:") {
                    return Some(hit);
                }
            } else if is_column_entry_action(action) {
                return match column_folder_target(action, &self.entries) {
                    Some(path) if !drag.paths.contains(&path) => Some(hit),
                    // The dragged folder itself, or a file
                    // entry: no entry target (the current-
                    // folder fallback below may still apply
                    // for a file entry).
                    Some(_) => None,
                    None => self.column_current_folder_target(x, y),
                };
            }
        }
        if drag.column || drag.sprung {
            // Column drags, and drags that spring-switched
            // tabs (v0.0.27): the content area drops into
            // the now-active folder.
            return self.column_current_folder_target(x, y);
        }
        None
    }

    /// Synthetic `colcurrent:` target covering the content
    /// area, when a column drag carries an item from outside
    /// the current folder over that area.
    fn column_current_folder_target(
        &self,
        x: i32,
        y: i32,
    ) -> Option<(i32, i32, i32, i32, String)> {
        let drag = self.drag.as_ref()?;
        if self.in_trash || !self.dir.is_dir() || drag.paths.contains(&self.dir) {
            return None;
        }
        if !drag.paths.iter().any(|p| p.parent() != Some(self.dir.as_path())) {
            return None;
        }
        let m = &self.theme.metrics;
        let content = (
            self.sidebar_w + m.spacing_sm,
            self.content_top(),
            (self.w - self.sidebar_w - 2 * m.spacing_sm).max(1),
            (self.h - self.content_top() - m.spacing_xl).max(1),
        );
        if x >= content.0 && x < content.0 + content.2 && y >= content.1 && y < content.1 + content.3 {
            Some((content.0, content.1, content.2, content.3, "colcurrent:".to_string()))
        } else {
            None
        }
    }

    /// The drag just went active: grab pointer+keyboard (so
    /// motion, release and Esc are tracked over any window),
    /// own XdndSelection, and raise the ghost.
    fn drag_begin_active(&mut self, root_pos: (i32, i32), state: u16) {
        let proposed = xdnd::action_from_modifiers(state);
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let pointer_ok = self.conn
            .grab_pointer(false, self.win, mask, GrabMode::ASYNC, GrabMode::ASYNC, 0u32, 0u32, Time::CURRENT_TIME)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.status == GrabStatus::SUCCESS)
            .unwrap_or(false);
        let _ = self.conn.grab_keyboard(false, self.win, Time::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
        let paths = self.drag.as_ref().map(|d| d.paths.clone()).unwrap_or_default();
        if let Some(d) = &mut self.drag {
            d.grabbed = pointer_ok;
        }
        self.xdnd_offer = Some(XOffer { paths: paths.clone(), cut: proposed == XAction::Move, incr_send: None });
        let _ = self.conn.set_selection_owner(self.win, self.xdnd.selection, Time::CURRENT_TIME);
        let _ = self.conn.flush();
        if self.drag.as_ref().map(|d| d.column).unwrap_or(false) {
            println!("FILES_COLUMN_DRAG_START items={}", paths.len());
        }
        println!("FILES_XDND_SOURCE_BEGIN items={} grabbed={} proposed={}", paths.len(), pointer_ok, proposed.name());
        self.ghost_create(root_pos, state & 8 != 0);
    }

    /// Track the external target under the pointer: Enter on
    /// arrival, Leave on departure, Position (throttled, and
    /// immediately on a modifier/action change) while over it.
    fn drag_source_motion(&mut self, root_pos: (i32, i32), state: u16, time: u32) {
        self.ghost_move(root_pos);
        let ghost_win = self.ghost.as_ref().map(|g| g.win);
        let found = xdnd::find_target(&self.conn, self.root, self.win, ghost_win, &self.xdnd);
        // v0.0.32: over the desktop background (root window
        // target) a plain drag proposes MOVE into ~/Desktop
        // and Alt copies; other windows keep cross-window
        // semantics. The proposal is recomputed per motion so
        // crossing between a window and the desktop (or
        // toggling Alt) re-proposes live.
        let over_desktop = found
            .map(|(t, _)| t == self.root || xdnd::is_desktop_window(&self.conn, t, &self.xdnd))
            .unwrap_or(false);
        let proposed = if over_desktop {
            xdnd::action_for_desktop(state)
        } else {
            xdnd::action_from_modifiers(state)
        };
        if let Some(offer) = &mut self.xdnd_offer {
            offer.cut = proposed == XAction::Move;
        }
        let current = self.drag.as_ref().and_then(|d| d.source.as_ref()).map(|s| s.target);
        match (current, found) {
            (Some(cur), Some((target, _))) if cur == target => {
                let send = self.drag.as_ref().and_then(|d| d.source.as_ref()).map(|s| {
                    s.proposed != proposed
                        || (s.last_root != root_pos && s.last_sent.elapsed().as_millis() >= 30)
                }).unwrap_or(false);
                if send {
                    xdnd::send_position(&self.conn, &self.xdnd, self.win, target, root_pos.0, root_pos.1, time, proposed);
                    if let Some(s) = self.drag.as_mut().and_then(|d| d.source.as_mut()) {
                        s.proposed = proposed;
                        s.last_sent = std::time::Instant::now();
                        s.last_root = root_pos;
                    }
                }
            }
            (cur, found) => {
                if let Some(cur) = cur {
                    xdnd::send_leave(&self.conn, &self.xdnd, self.win, cur);
                    println!("FILES_XDND_SOURCE_LEAVE target={:#x}", cur);
                    if let Some(d) = &mut self.drag {
                        d.source = None;
                    }
                }
                if let Some((target, version)) = found {
                    xdnd::send_enter(&self.conn, &self.xdnd, self.win, target, version);
                    xdnd::send_position(&self.conn, &self.xdnd, self.win, target, root_pos.0, root_pos.1, time, proposed);
                    println!(
                        "FILES_XDND_SOURCE_ENTER target={:#x} version={} proposed={}",
                        target,
                        version,
                        proposed.name()
                    );
                    if let Some(d) = &mut self.drag {
                        d.source = Some(XSource {
                            target,
                            version,
                            proposed,
                            negotiated: proposed,
                            accepted: None,
                            last_sent: std::time::Instant::now(),
                            last_root: root_pos,
                        });
                    }
                }
            }
        }
        self.ghost_sync_badge();
    }

    fn drag_ungrab(&mut self, grabbed: bool) {
        if grabbed {
            let _ = self.conn.ungrab_pointer(Time::CURRENT_TIME);
            let _ = self.conn.ungrab_keyboard(Time::CURRENT_TIME);
            let _ = self.conn.flush();
        }
    }

    /// Shared teardown for intra-window drops and cancels:
    /// ghost down, grabs released, selection ownership given
    /// up. (An external drop keeps the offer until Finished.)
    fn drag_end_common(&mut self, grabbed: bool) {
        self.ghost_destroy();
        self.drag_ungrab(grabbed);
        self.xdnd_offer = None;
        self.xdnd_release_selection();
    }

    /// Release over an external target: final Position, then
    /// Drop, then wait (bounded) for Finished. Returns false
    /// when there is no external target and the caller should
    /// run the intra-window drop instead.
    fn drag_drop_external(&mut self, root_pos: (i32, i32), state: u16, time: u32) -> bool {
        // Sync target/proposal with the release point first.
        self.drag_source_motion(root_pos, state, time);
        let Some(source) = self.drag.as_ref().and_then(|d| d.source.as_ref()).map(|s| (s.target, s.version, s.proposed, s.negotiated, s.accepted)) else {
            return false;
        };
        let (target, version, proposed, negotiated, accepted) = source;
        let Some(drag) = self.drag.take() else { return true };
        if accepted == Some(false) {
            // The target explicitly refused: no Drop message.
            xdnd::send_leave(&self.conn, &self.xdnd, self.win, target);
            println!("FILES_XDND_SOURCE_DROP_REJECTED target={:#x} items={}", target, drag.paths.len());
            self.drag_end_common(drag.grabbed);
            self.set_status("Cannot drop there");
            self.draw();
            return true;
        }
        // Final position so the target resolves the destination
        // at the release point, then the drop itself. (If no
        // Status has arrived yet for this target we still
        // drop: the target processes Position before Drop and
        // answers Finished success/failure honestly.)
        xdnd::send_position(&self.conn, &self.xdnd, self.win, target, root_pos.0, root_pos.1, time, proposed);
        xdnd::send_drop(&self.conn, &self.xdnd, self.win, target, time);
        println!(
            "FILES_XDND_SOURCE_DROP target={:#x} action={} proposed={} items={}",
            target,
            negotiated.name(),
            proposed.name(),
            drag.paths.len()
        );
        self.xdnd_await = Some(XAwait {
            target,
            version,
            negotiated,
            paths: drag.paths.clone(),
            // Generous but bounded: a target copying a large
            // tree synchronously before Finished is legitimate;
            // a hung target must not wedge us forever. On
            // timeout originals are kept (copy, never loss).
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(15),
        });
        self.ghost_destroy();
        self.drag_ungrab(drag.grabbed);
        self.set_status(format!("Dropping {} item{}…", drag.paths.len(), if drag.paths.len() == 1 { "" } else { "s" }));
        self.draw();
        true
    }

    /// Esc during a drag: Leave any external target, drop the
    /// ghost/grabs/selection, keep everything where it was.
    fn drag_cancel(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        if let Some(s) = &drag.source {
            xdnd::send_leave(&self.conn, &self.xdnd, self.win, s.target);
        }
        println!("FILES_XDND_SOURCE_CANCEL items={}", drag.paths.len());
        self.drag_end_common(drag.grabbed);
        self.set_status("Drag cancelled");
        self.draw();
    }

    /// Modifier keys changed mid-drag (Minder updates the copy
    /// badge live): re-propose from the live pointer mask.
    fn drag_modifier_update(&mut self, time: u32) {
        if !self.drag.as_ref().map(|d| d.active).unwrap_or(false) {
            return;
        }
        let pointer = self.conn
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| ((r.root_x as i32, r.root_y as i32), u16::from(r.mask)));
        if let Some((root_pos, state)) = pointer {
            self.drag_source_motion(root_pos, state, time);
            self.draw();
        }
    }

    // ---- drag ghost window ----

    fn ghost_label(&self) -> String {
        let paths = self.drag.as_ref().map(|d| &d.paths).or_else(|| self.xdnd_offer.as_ref().map(|o| &o.paths));
        match paths {
            Some(paths) if paths.len() == 1 => paths[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            Some(paths) => markhor_core::count_noun(paths.len(), "item", "items"),
            None => String::new(),
        }
    }

    /// Effective copy-ness for the '+' badge: the negotiated
    /// action over an accepting external target, the proposal
    /// over a pending one, Alt-copy for intra-window drags.
    fn ghost_copy_effective(&self) -> bool {
        match self.drag.as_ref().and_then(|d| d.source.as_ref()) {
            Some(s) if s.accepted == Some(true) => s.negotiated.is_copy(),
            Some(s) => s.proposed.is_copy(),
            None => self.ghost.as_ref().map(|g| g.copy).unwrap_or(false),
        }
    }

    fn ghost_sync_badge(&mut self) {
        let copy = self.ghost_copy_effective();
        if self.ghost.as_ref().map(|g| g.copy != copy).unwrap_or(false) {
            if let Some(g) = &mut self.ghost {
                g.copy = copy;
            }
            self.ghost_paint();
        }
    }

    fn ghost_create(&mut self, root_pos: (i32, i32), intra_copy: bool) {
        self.ghost_destroy();
        let m = self.theme.metrics.clone();
        let label = self.ghost_label();
        let count = self.drag.as_ref().map(|d| d.paths.len()).unwrap_or(0);
        let text_w = {
            let surf = markhor_render::new_surface(4, 4);
            let ctx = cairo::Context::new(&surf).unwrap();
            markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, &label).0 as i32
        };
        // R263: shared ghost geometry (badge slots for
        // copy '+' + count reserved inside).
        let (w, h, _off) = markhor_appkit::drag_ghost_geom(text_w, count, &m);
        // ARGB when composited (rounded corners over anything);
        // depth-24 opaque when the compositor is off, where an
        // ARGB window's transparent corners render black.
        // create_argb_window enforces border_pixel(0), required
        // for depth-32 visuals.
        let (gx, gy) = (root_pos.0 + m.spacing_md, root_pos.1 + m.spacing_md);
        let win = if markhor_x11::comp_off(&self.conn, self.root) {
            markhor_x11::create_window(&self.conn, self.root, gx as i16, gy as i16, w as u16, h as u16, EventMask::EXPOSURE, true).ok()
        } else {
            match markhor_x11::argb_visual(&self.conn, self.screen) {
                Some((visual, colormap)) => markhor_x11::create_argb_window(
                    &self.conn, self.screen, self.root, gx as i16, gy as i16, w as u16, h as u16,
                    visual, colormap, EventMask::EXPOSURE, true,
                ).ok(),
                None => markhor_x11::create_window(&self.conn, self.root, gx as i16, gy as i16, w as u16, h as u16, EventMask::EXPOSURE, true).ok(),
            }
        };
        let Some(win) = win else {
            // No ghost window: draw_overlay falls back to the
            // in-window ghost.
            println!("FILES_XDND_GHOST failed=1 items={}", count);
            return;
        };
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-files drag ghost");
        markhor_x11::set_str_property(&self.conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), "markhor-files-ghost\0Markhor-files-ghost\0");
        if let (Ok(type_atom), Ok(dnd_atom)) = (
            self.conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE"),
            self.conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE_DND"),
        ) {
            if let (Ok(t), Ok(d)) = (type_atom.reply(), dnd_atom.reply()) {
                let _ = self.conn.change_property32(PropMode::REPLACE, win, t.atom, AtomEnum::ATOM, &[d.atom]);
            }
        }
        // Empty input shape: the ghost must never be the window
        // under the pointer for target discovery or clicks.
        {
            use x11rb::protocol::shape::{self, SK, SO};
            let none: [Rectangle; 0] = [];
            let _ = shape::rectangles(&self.conn, SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &none);
        }
        let _ = self.conn.map_window(win);
        let _ = self.conn.flush();
        self.ghost = Some(GhostWin { win, w, h, copy: intra_copy });
        println!("FILES_XDND_GHOST win={:#x} w={} h={} copy={} items={}", win, w, h, intra_copy, count);
        self.ghost_paint();
        self.ghost_move(root_pos);
    }

    fn ghost_paint(&mut self) {
        let Some((win, w, h, copy)) = self.ghost.as_ref().map(|g| (g.win, g.w, g.h, g.copy)) else { return };
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let label = self.ghost_label();
        let paths = self.drag.as_ref().map(|d| d.paths.clone()).unwrap_or_default();
        let count = paths.len();
        let mut surface = markhor_render::new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surface).unwrap();
            // 2026-12-21 grey-slab audit: comp-off this used
            // to flood the full rect with the background
            // colour under the rounded card — square opaque
            // corners. The window is shaped to the card
            // instead (bounding only; INPUT stays empty) and
            // the card goes opaque, like every other popup.
            let comp_off = markhor_x11::comp_off(&self.conn, self.root);
            if comp_off {
                markhor_render::shape_window_rounded_bounding(&self.conn, win, 0, 0, w, h, m.radius_md);
            }
            markhor_render::fill_rounded(&ctx, 0.0, 0.0, w as f64, h as f64, m.radius_md,
                if comp_off { t.colors.c(&t.colors.surface).with_alpha(1.0) } else { t.colors.surface_rgba() });
            markhor_render::stroke_rounded(&ctx, 0.0, 0.0, w as f64, h as f64, m.radius_md, t.colors.c(&t.colors.accent), 1.0);
            let icon = m.spacing_xl as f64;
            let icon_name = if count == 1 {
                let p = &paths[0];
                icon_name_for(&Entry {
                    name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    path: p.clone(),
                    is_dir: p.is_dir(),
                    size: 0,
                    mtime: 0,
                })
            } else {
                "folder"
            };
            self.icons.draw_icon(&ctx, icon_name, &label, m.spacing_sm as f64, (h as f64 - icon) / 2.0, icon);
            let badge = m.spacing_lg as f64;
            let badge_slots = 1 + if count > 1 { 1 } else { 0 };
            let label_x = m.spacing_sm as f64 + icon + m.spacing_sm as f64;
            let label_w = (w as f64 - label_x - badge_slots as f64 * (badge + m.spacing_xs as f64) - m.spacing_sm as f64).max(1.0);
            markhor_render::draw_text_box_vcenter(&ctx, label_x, 0.0, label_w, h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &label, false);
            // Badges at the right edge: count (multi-drag) and
            // the copy '+', accent discs carrying a glyph, so
            // the filled pair (not raw accent + white).
            let mut bx = w as f64 - m.spacing_sm as f64 - badge;
            let (badge_fill, badge_ink) = t.colors.accent_pair();
            let draw_badge = |ctx: &cairo::Context, bx: f64, text: &str| {
                markhor_render::set(ctx, badge_fill);
                ctx.arc(bx + badge / 2.0, h as f64 / 2.0, badge / 2.0, 0.0, std::f64::consts::TAU);
                let _ = ctx.fill();
                markhor_render::draw_text_box_vcenter(ctx, bx, 0.0, badge, h as f64, &m.font_family, m.caption_font_size, markhor_render::Weight::Semibold, badge_ink, text, true);
            };
            if copy {
                draw_badge(&ctx, bx, "+");
                bx -= badge + m.spacing_xs as f64;
            }
            if count > 1 {
                draw_badge(&ctx, bx, &markhor_appkit::drag_badge_label(count));
            }
        }
        markhor_render::present(&self.conn, win, &mut surface, 0, 0);
        let _ = self.conn.flush();
    }

    fn ghost_move(&mut self, root_pos: (i32, i32)) {
        if let Some(g) = &self.ghost {
            let off = self.theme.metrics.spacing_md;
            let _ = self.conn.configure_window(
                g.win,
                &ConfigureWindowAux::new().x(root_pos.0 + off).y(root_pos.1 + off),
            );
            let _ = self.conn.flush();
        }
    }

    fn ghost_destroy(&mut self) {
        if let Some(g) = self.ghost.take() {
            let _ = self.conn.destroy_window(g.win);
            let _ = self.conn.flush();
        }
    }

    // ---- terminal / extract / copy path ----
    fn open_terminal_here(&mut self, dir: PathBuf) {
        let dir = if dir.is_dir() { dir } else { dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(home) };
        // MARKHOR_TERMINAL_CMD: documented test hook — run via sh -c
        // with cwd = the folder (proof's fake terminal writes pwd).
        let spawned = if let Ok(cmd) = std::env::var("MARKHOR_TERMINAL_CMD") {
            if !cmd.trim().is_empty() {
                std::process::Command::new("sh").arg("-c").arg(&cmd).current_dir(&dir).spawn().is_ok()
            } else {
                false
            }
        } else if let Ok(term) = std::env::var("TERMINAL") {
            if !term.trim().is_empty() {
                std::process::Command::new(&term).current_dir(&dir).spawn().is_ok()
            } else {
                false
            }
        } else {
            // markhor-terminal first (v0.0.52): the open-here window
            // is the same split-capable Terminal as the Dock's,
            // starting in this folder. Plain emulators are the
            // fallback when markhor-terminal is not installed.
            terminal_here_candidates(&dir).iter().any(|(prog, args)| {
                std::process::Command::new(prog).args(args).current_dir(&dir).spawn().is_ok()
            })
        };
        println!("FILES_TERMINAL cwd={} ok={}", dir.to_string_lossy(), spawned);
        self.set_status(if spawned { format!("Terminal opened in {}", dir.to_string_lossy()) } else { "No terminal emulator found".into() });
        self.draw();
    }
    fn extract_selected(&mut self) {
        // Phase 4 §5.3: extraction runs on a worker thread
        // with a deadline per archive.
        let srcs: Vec<PathBuf> = self.selected_paths().into_iter().filter(|p| is_archive(p)).collect();
        if srcs.is_empty() {
            self.set_status("Extract failed");
            self.refresh();
            self.draw();
            return;
        }
        self.set_status(format!("Extracting {} archive{}…", srcs.len(), if srcs.len() == 1 { "" } else { "s" }));
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let mut created = Vec::new();
            for src in &srcs {
                let parent = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
                let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let dest = parent.join(unique_name(&parent, &archive_stem(&name)));
                if std::fs::create_dir_all(&dest).is_err() {
                    continue;
                }
                let lower = name.to_lowercase();
                let cmd = if lower.ends_with(".zip") {
                    let mut c = std::process::Command::new("unzip");
                    c.args(["-q", "-o"]).arg(src).arg("-d").arg(&dest);
                    c
                } else {
                    let mut c = std::process::Command::new("tar");
                    c.arg("xf").arg(src).arg("-C").arg(&dest);
                    c
                };
                let ok = run_timed(cmd, 600).map(|o| o.status.success()).unwrap_or(false);
                println!("FILES_EXTRACT src={} dest={} ok={}", src.to_string_lossy(), dest.to_string_lossy(), ok);
                if ok {
                    created.push(dest);
                } else {
                    let _ = std::fs::remove_dir_all(&dest);
                }
            }
            let _ = tx.send(JobDone::Extract { created });
        });
        self.draw();
    }
    fn copy_path_selected(&mut self) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let text = paths.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>().join("\n");
        self.clip.set_text(&self.conn, &text);
        println!("FILES_COPY_PATH {}", text.replace('\n', " | "));
        self.set_status(if paths.len() == 1 { "Path copied".into() } else { format!("{} paths copied", paths.len()) });
        self.draw();
    }
    fn clip_selection(&mut self, cut: bool) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        clip_write(cut, &paths);
        // S12-003/S16-021: also own the real X CLIPBOARD as
        // text/uri-list + x-special/gnome-copied-files, so a
        // foreign file manager (or GTK app) can paste what
        // Minder copied, cut flag included.
        self.clip.set_files(&self.conn, cut, &paths);
        for p in &paths {
            println!("FILES_CLIP {} {}", if cut { "cut" } else { "copy" }, p.to_string_lossy());
        }
        self.set_status(if cut {
            format!("Cut {} item{} — paste to move", paths.len(), if paths.len() == 1 { "" } else { "s" })
        } else {
            format!("Copied {} item{}", paths.len(), if paths.len() == 1 { "" } else { "s" })
        });
        self.draw();
    }

    // ---- dialogs ----
    fn confirm(&mut self, title: &str, body: String, action: &str) {
        self.dialog = Some(Dialog::Confirm { title: title.into(), body, action: action.into() });
        println!("FILES_CONFIRM action={}", action);
        self.draw();
    }
    fn prompt(&mut self, kind: PromptKind, initial: &str) {
        self.dialog = Some(Dialog::Prompt { kind, edit: markhor_appkit::TextEdit::new(initial), error: String::new() });
        println!("FILES_PROMPT kind={}", match kind { PromptKind::GoTo => "goto", PromptKind::Connect => "connect", PromptKind::NewTag => "new-tag" });
        self.draw();
    }
    fn dialog_submit(&mut self) {
        let Some(dialog) = self.dialog.take() else { return };
        match dialog {
            Dialog::Confirm { action, .. } => {
                println!("FILES_CONFIRM_YES action={}", action);
                self.act(&action);
            }
            Dialog::Info { .. } => { self.draw(); }
            Dialog::Smart { idx, fields, .. } => {
                self.smart_dialog_submit(idx, fields);
            }
            Dialog::Prompt { kind, edit, .. } => {
                let text = edit.text.trim().to_string();
                match kind {
                    PromptKind::GoTo => {
                        let path = expand_home(&text);
                        let target = if path.is_dir() {
                            Some(path.clone())
                        } else if path.exists() {
                            path.parent().map(|p| p.to_path_buf())
                        } else {
                            None
                        };
                        match target {
                            Some(dir) => {
                                println!("FILES_GOTO path={}", dir.to_string_lossy());
                                self.navigate_push(dir, false);
                                if path.exists() && !path.is_dir() {
                                    if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
                                        self.set_single(idx);
                                        self.draw();
                                    }
                                }
                            }
                            None => {
                                self.dialog = Some(Dialog::Prompt { kind, edit, error: format!("No such folder: {}", text) });
                                println!("FILES_GOTO_ERROR path={}", text);
                                self.draw();
                            }
                        }
                    }
                    PromptKind::NewTag => {
                        if !valid_tag_name(&text) {
                            self.dialog = Some(Dialog::Prompt { kind, edit, error: "Tag name must be 1-24 characters without commas or slashes".into() });
                            self.draw();
                            return;
                        }
                        let name = text.trim().to_string();
                        let targets: Vec<PathBuf> = self.selection.iter()
                            .filter_map(|i| self.entries.get(*i)).map(|e| e.path.clone()).collect();
                        for path in &targets {
                            let key = path.to_string_lossy().to_string();
                            let list = self.tags.entry(key).or_default();
                            if !list.contains(&name) {
                                list.push(name.clone());
                            }
                        }
                        self.save_meta();
                        println!("FILES_NEW_TAG name={} applied={}", name, targets.len());
                        self.set_status(format!("Tagged {} item(s) as {}", targets.len(), name));
                        self.draw();
                    }
                    PromptKind::Connect => {
                        let url = text.clone();
                        let valid = ["smb://", "sftp://", "ftp://", "ssh://", "dav://", "davs://"].iter().any(|p| url.starts_with(p));
                        if !valid {
                            self.dialog = Some(Dialog::Prompt { kind, edit, error: "Use smb://, sftp:// or ftp://".into() });
                            self.draw();
                            return;
                        }
                        // gio mount is the real route. Phase 4
                        // §5.3: it runs on a worker with a 30 s
                        // deadline — a dead server used to hang
                        // the whole window. The prompt reopens
                        // with the error on failure (poll_jobs).
                        println!("FILES_CONNECT url={}", redact_url(&url));
                        self.set_status(format!("Connecting to {}…", redact_url(&url)));
                        let tx = self.jobs_tx.clone();
                        std::thread::spawn(move || {
                            let mut c = std::process::Command::new("gio");
                            c.args(["mount", "--", &url]);
                            let result = match run_timed(c, 30) {
                                Some(o) if o.status.success() => Ok(()),
                                Some(o) => {
                                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                                    Err(if err.is_empty() { "gio mount failed".into() } else { err.chars().take(110).collect() })
                                }
                                None => Err("Timed out after 30 s — check the server is reachable, then try again.".into()),
                            };
                            let _ = tx.send(JobDone::Connect { url, edit, result });
                        });
                        self.draw();
                    }
                }
            }
        }
    }

    // ---- group label ----
    fn group_label(&self, e: &Entry) -> String {
        match self.group {
            Some(GroupKey::Kind) => {
                if e.is_dir {
                    "Folders".into()
                } else {
                    match e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).as_deref() {
                        Some("png") | Some("jpg") | Some("jpeg") | Some("gif") => "Images".into(),
                        Some("txt") | Some("md") | Some("pdf") | Some("doc") | Some("docx") => "Documents".into(),
                        Some("zip") | Some("tar") | Some("gz") | Some("xz") => "Archives".into(),
                        Some("mp3") | Some("wav") | Some("flac") => "Audio".into(),
                        Some("mp4") | Some("mkv") | Some("mov") => "Video".into(),
                        _ => "Other".into(),
                    }
                }
            }
            Some(GroupKey::Date) => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                markhor_appkit::relative_age_group(now - e.mtime).into()
            }
            None => String::new(),
        }
    }
    /// Entry indices in display order (grouped when grouping on).
    fn display_order(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.entries.len()).collect();
        if self.group.is_some() {
            let labels: Vec<String> = self.entries.iter().map(|e| self.group_label(e)).collect();
            idx.sort_by(|a, b| labels[*a].cmp(&labels[*b]));
        }
        idx
    }

    /// R9: cached display order + group labels. Layout
    /// runs every draw frame; rebuilding the order (and,
    /// grouped, a label String per entry + a sort) per
    /// frame made a 5,000-file folder pay O(n log n)
    /// allocations to scroll one notch.
    fn display_order_cached(&mut self)
        -> (std::rc::Rc<Vec<usize>>, std::rc::Rc<Vec<String>>)
    {
        if let Some((gen, group, order, labels)) = &self.order_cache {
            if *gen == self.entries_gen && *group == self.group {
                return (order.clone(), labels.clone());
            }
        }
        let labels: Vec<String> = if self.group.is_some() {
            self.entries.iter().map(|e| self.group_label(e)).collect()
        } else {
            Vec::new()
        };
        let mut idx: Vec<usize> = (0..self.entries.len()).collect();
        if self.group.is_some() {
            idx.sort_by(|a, b| labels[*a].cmp(&labels[*b]));
        }
        let order = std::rc::Rc::new(idx);
        let labels = std::rc::Rc::new(labels);
        self.order_cache = Some((self.entries_gen, self.group,
            order.clone(), labels.clone()));
        (order, labels)
    }

    // ---- menu bar publish ----
    fn build_menus(&self) -> markhor_appkit::appmenu::Menus {
        // The panel owns the app menu (About/Hide/Quit) and the
        // Window menu (Close/Minimise/Zoom, wired to markhor-wm) and
        // de-duplicates published menus with those titles, so we
        // publish File/Edit/View/Go/Help. The appmenu transport is
        // flat (no submenus), so Sort By / Open With / icon size
        // are flat item groups here; context menus have submenus.
        let sel = !self.selected_paths().is_empty();
        let mut file: Vec<(String, String)> = vec![
            ("New Tab  Cmd+T".into(), "new-tab".into()),
            ("Close Tab  Cmd+W".into(), "close-tab".into()),
            ("-".into(), "".into()),
            ("New Folder".into(), "new-folder".into()),
            ("New File".into(), "new-file".into()),
            ("Save Search as Smart Folder\u{2026}  Cmd+Shift+S".into(), "smart-save".into()),
            ("New Smart Folder\u{2026}".into(), "smart-new".into()),
            ("-".into(), "".into()),
            ("Open".into(), "menu:open".into()),
        ];
        if sel {
            if let Some(p) = self.selected_path() {
                if !p.is_dir() {
                    for (i, (name, _)) in open_with_apps(&mime_of(&p)).iter().enumerate() {
                        file.push((format!("Open With {}", name), format!("ctx:open-with:{}", i)));
                    }
                    file.push(("Open With Other…".into(), "menu:open-with-other".into()));
                }
            }
        }
        file.extend([
            ("Get Info".into(), "menu:info".into()),
            ("Quick Peek".into(), "menu:quicklook".into()),
            ("-".into(), "".into()),
            ("Duplicate".into(), "ctx:duplicate".into()),
            ("Make Alias".into(), "ctx:alias".into()),
            ("Rename".into(), "menu:rename".into()),
            ("Compress".into(), "ctx:compress".into()),
            ("Extract".into(), "ctx:extract".into()),
            ("Copy Path".into(), "ctx:copy-path".into()),
            ("Print…".into(), "ctx:print".into()),
            ("Open Terminal Here".into(), "ctx:terminal".into()),
            ("-".into(), "".into()),
            ("Move to Trash".into(), "trash-selected".into()),
            ("Put Back".into(), "restore".into()),
            ("Empty Trash…".into(), "empty-trash".into()),
        ]);
        let edit: Vec<(String, String)> = vec![
            ("Undo".into(), "undo".into()),
            ("-".into(), "".into()),
            ("Cut".into(), "ctx:cut".into()),
            ("Copy".into(), "ctx:copy".into()),
            ("Paste".into(), "ctx:paste".into()),
            ("Select All".into(), "select-all".into()),
        ];
        let chk = markhor_appkit::checked_label;
        let mut view: Vec<(String, String)> = vec![
            (chk("as Icons", self.view == FilesView::Icon), "view:icon".into()),
            (chk("as List", self.view == FilesView::List), "view:list".into()),
            (chk("as Columns", self.view == FilesView::Column), "view:column".into()),
            (chk("as Gallery", self.view == FilesView::Gallery), "view:gallery".into()),
            ("-".into(), "".into()),
        ];
        for k in [SortKey::Name, SortKey::Date, SortKey::Size, SortKey::Kind] {
            view.push((chk(&format!("Sort by {}", k.label()), self.sort == k), format!("ctx:sort:{}", k.name())));
        }
        view.push((chk("Ascending", self.sort_asc), "ctx:sort-asc".into()));
        view.push(("-".into(), "".into()));
        view.push((chk("Group by Kind", self.group == Some(GroupKey::Kind)), "group:kind".into()));
        view.push((chk("Group by Date", self.group == Some(GroupKey::Date)), "group:date".into()));
        view.push((chk("No Grouping", self.group.is_none()), "group:none".into()));
        view.push(("-".into(), "".into()));
        for s in [32, 48, 64, 96] {
            view.push((chk(&format!("Icon Size {} px", s), self.icon_size == s), format!("ctx:iconsize:{}", s)));
        }
        view.push(("-".into(), "".into()));
        view.push((chk("Show Hidden Files", self.show_hidden), "toggle-hidden".into()));
        let mut go: Vec<(String, String)> = vec![
            ("Back".into(), "back".into()),
            ("Forward".into(), "forward".into()),
            ("Enclosing Folder".into(), "parent".into()),
            ("-".into(), "".into()),
            ("Home".into(), "place:Home".into()),
            ("Desktop".into(), "place:Desktop".into()),
            ("Documents".into(), "place:Documents".into()),
            ("Downloads".into(), "place:Downloads".into()),
            ("Pictures".into(), "place:Pictures".into()),
            ("Music".into(), "place:Music".into()),
            ("Trash".into(), "place:Trash".into()),
            ("-".into(), "".into()),
            ("Go to Folder…".into(), "goto".into()),
            ("Connect to Server…".into(), "connect".into()),
        ];
        if !self.smart.folders.is_empty() {
            go.push(("-".into(), "".into()));
            for (i, def) in self.smart.folders.iter().enumerate() {
                go.push((format!("Smart: {}", def.name), format!("smart:{}", i)));
            }
        }
        let help: Vec<(String, String)> = vec![
            ("About Minder".into(), "about".into()),
            ("Keyboard Shortcuts".into(), "shortcuts".into()),
        ];
        vec![
            ("File".into(), file),
            ("Edit".into(), edit),
            ("View".into(), view),
            ("Go".into(), go),
            ("Help".into(), help),
        ]
    }
    /// S5-011 real menu-bar enabled state: selection, Trash,
    /// undo/history stacks, the file clipboard and archive
    /// kind decide, never "always on". Paste here reads the
    /// shared JSON clipboard only — asking the X selection
    /// every 500 ms would pump (and swallow) events; a
    /// foreign copy still pastes with Ctrl+V / context menu.
    fn menu_enabled(&self, action: &str) -> bool {
        let paths = self.selected_paths();
        let sel = !paths.is_empty();
        let archive = paths.iter().any(|p| {
            let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            [".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.bz2",
             ".gz", ".xz", ".bz2", ".7z", ".rar"]
                .iter().any(|e| n.ends_with(e))
        });
        match action {
            "close-tab" => self.tabset.tabs.len() > 1,
            "new-folder" | "new-file" => !self.in_trash,
            "smart-save" => !self.search_text.trim().is_empty(),
            "menu:open" | "menu:open-with-other" | "menu:info"
            | "menu:quicklook" | "menu:rename" | "ctx:copy-path"
            | "ctx:cut" | "ctx:copy" => sel,
            "ctx:duplicate" | "ctx:alias" | "ctx:compress"
            | "trash-selected" => sel && !self.in_trash,
            "ctx:extract" => archive && !self.in_trash,
            "ctx:print" => paths.iter().any(|p| p.is_file()),
            "restore" => sel && self.in_trash,
            "empty-trash" => !self.in_trash || !self.entries.is_empty(),
            "undo" => !self.undo_stack.is_empty(),
            "ctx:paste" => !self.in_trash && self.paste_available(),
            "select-all" => !self.entries.is_empty(),
            "back" => !self.back_stack.is_empty(),
            "forward" => !self.fwd_stack.is_empty(),
            "parent" => self.dir.parent().is_some(),
            a if a.starts_with("ctx:open-with:") => sel,
            _ => true,
        }
    }
    fn publish_menus(&mut self) {
        // Keep the Open With stash in sync for menu dispatch.
        if let Some(p) = self.selected_path() {
            if !p.is_dir() {
                self.open_with = open_with_apps(&mime_of(&p)).into_iter().map(|(_, a)| a).collect();
            }
        }
        let menus = self.build_menus();
        // S5-011: enabled state is part of the freshness key,
        // so selecting a file republishes even when the
        // labels did not change.
        let disabled: Vec<&str> = menus.iter()
            .flat_map(|(_, items)| items.iter().map(|(_, a)| a.as_str()))
            .filter(|a| !a.is_empty() && !self.menu_enabled(a)).collect();
        let json = format!("{:?}|{:?}", menus, disabled);
        if json != self.menubar_json {
            self.menubar_json = json;
            let disabled: Vec<String> = disabled.iter().map(|s| s.to_string()).collect();
            self.menubar = menus;
            markhor_appkit::appmenu::publish_state(&self.conn, self.win,
                &self.menubar, &|a| !disabled.iter().any(|d| d == a));
            println!("FILES_MENUBAR menus={}", self.menubar.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(","));
        }
    }

    // ---- overlays: dialog / quick look / progress / drag ghost ----
    fn draw_overlay(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32) {
        if let Some((a, b, _)) = &self.lasso {
            let (rx, ry, rw, rh) = lasso_rect(*a, *b);
            if rw > 2 && rh > 2 {
                markhor_render::fill_rounded(ctx, rx as f64, ry as f64, rw as f64, rh as f64, 4.0, t.colors.c(&t.colors.selection).with_alpha(0.25));
                markhor_render::stroke_rounded(ctx, rx as f64, ry as f64, rw as f64, rh as f64, 4.0, t.colors.c(&t.colors.accent), 1.5);
            }
        }
        // Incoming XDND drag: highlight the destination (folder
        // entry / place / whole content area) in the accent
        // when accepting, the traffic-close colour when not.
        if let Some(hover) = &self.xdnd_hover {
            if let Some((tx, ty, tw, th)) = hover.rect {
                if hover.accept {
                    markhor_render::fill_rounded(ctx, tx as f64, ty as f64, tw as f64, th as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.25));
                    markhor_appkit::draw_drop_ring(ctx, tx as f64, ty as f64, tw as f64, th as f64, m.selection_radius, t);
                } else {
                    markhor_render::stroke_rounded(ctx, tx as f64, ty as f64, tw as f64, th as f64, m.selection_radius, t.colors.c(&t.colors.traffic_close), 2.0);
                }
            }
        }
        // Drag ghost + drop-target highlight. The ghost is an
        // override-redirect window that follows the pointer
        // across windows; this in-window rendering is only the
        // fallback when that window could not be created.
        if let Some(d) = &self.drag {
            if d.active {
                if let Some((tx, ty, tw, th, _)) = &d.target {
                    markhor_appkit::draw_drop_ring(ctx, *tx as f64, *ty as f64, *tw as f64, *th as f64, m.selection_radius, t);
                }
                if self.ghost.is_none() {
                    let label = if d.paths.len() == 1 {
                        d.paths[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                    } else {
                        markhor_core::count_noun(d.paths.len(), "item", "items")
                    };
                    let label_w = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, &label).0 as i32;
                    let (gw, gh, goff) = markhor_appkit::drag_ghost_geom(label_w, d.paths.len(), m);
                    let (gx, gy) = ((d.cur.0 + goff) as f64, (d.cur.1 + goff) as f64);
                    markhor_render::fill_rounded(ctx, gx, gy, gw as f64, gh as f64, m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.92));
                    markhor_render::stroke_rounded(ctx, gx, gy, gw as f64, gh as f64, m.radius_md, t.colors.c(&t.colors.accent), 1.0);
                    markhor_render::draw_text_box_vcenter(ctx, gx + (m.spacing_sm + m.spacing_xl + m.spacing_sm) as f64, gy, (gw - m.spacing_sm - m.spacing_xl - m.spacing_sm - m.spacing_sm) as f64, gh as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &label, false);
                }
            }
        }
        if let Some(p) = &self.progress {
            let (bw, bh) = (420, 130);
            let (bx, by) = ((w - bw) / 2, (h - bh) / 2);
            markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
            markhor_render::fill_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.background));
            markhor_render::draw_text_box(ctx, (bx + 24) as f64, (by + 20) as f64, (bw - 48) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &p.label, false);
            let done = p.done.load(std::sync::atomic::Ordering::Relaxed);
            let frac = (done as f64 / p.total as f64).clamp(0.0, 1.0);
            markhor_appkit::draw_progress_bar(ctx, (bx + 24) as f64, (by + 57) as f64, (bw - 48) as f64, frac, t);
            let cancel_w = 86.max(markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Cancel").0.round() as i32 + 2 * m.row_padding_x);
            let cancel_x = bx + bw - 24 - cancel_w;
            markhor_render::draw_text_box(ctx, (bx + 24) as f64, (by + 84) as f64, info_header_max_w(cancel_x, (bx + 24) as f64, m.spacing_sm), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} of {}", fmt_bytes(done), fmt_bytes(p.total)), false);
            markhor_render::fill_rounded(ctx, cancel_x as f64, (by + bh - 44) as f64, cancel_w as f64, 28.0, m.control_radius, t.colors.c(&t.colors.surface));
            markhor_render::draw_text_box_vcenter(ctx, cancel_x as f64, (by + bh - 44) as f64, cancel_w as f64, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Cancel", true);
            self.hits.push(Hit { x: cancel_x, y: by + bh - 44, w: cancel_w, h: 28, action: "progress-cancel".into() });
        }
        if let Some(qi) = self.quicklook {
            if let Some(e) = self.entries.get(qi).cloned() {
                let (bx, by, bw, bh) = ql_card(w, h);
                fill_rect(ctx, 0.0, 0.0, w as f64, h as f64, Rgba(0.0, 0.0, 0.0, 0.45));
                markhor_render::fill_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.background));
                markhor_render::draw_text_box(ctx, (bx + 24) as f64, (by + 18) as f64, (bw - 48) as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &e.name, true);
                let ext = e.path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                let body_y = by + 56;
                let body_h = bh - 110;
                if e.is_dir {
                    let (size, count) = dir_stats(&e.path);
                    markhor_render::draw_text_box(ctx, (bx + 24) as f64, (body_y + 30) as f64, (bw - 48) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("Folder — {}, {}", markhor_core::count_noun(count, "item", "items"), fmt_bytes(size)), true);
                } else if ["png", "jpg", "jpeg", "gif", "bmp", "webp"].contains(&ext.as_str()) {
                    let thumb = self.thumbnail_sized(&e.path, 1024);
                    if let Some(img) = thumb {
                        draw_thumbnail_rect(ctx, &img, (bx + 32) as f64, body_y as f64, (bw - 64) as f64, body_h as f64);
                    } else {
                        self.icons.draw_icon(ctx, "image", &e.name, (bx + bw / 2 - 64) as f64, (body_y + body_h / 2 - 64) as f64, 128.0);
                    }
                } else {
                    // Text (and PDF via pdftotext when
                    // present), v0.0.97: full text loaded
                    // once and cached, long lines wrapped
                    // to the card, wrapped lines scrolled
                    // in line units (see ql_wrap_lines).
                    let meta = std::fs::metadata(&e.path).ok();
                    let mtime = meta.as_ref()
                        .and_then(|md| md.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64).unwrap_or(0);
                    let size = meta.map(|md| md.len()).unwrap_or(0);
                    let cache_hit = matches!(&self.ql_cache,
                        Some((p, mt, sz, _)) if *p == e.path && *mt == mtime && *sz == size);
                    if !cache_hit {
                        let lines = ql_load_text(&e.path, &ext);
                        self.ql_cache = Some((e.path.clone(), mtime, size, lines));
                        self.ql_wrapped = None;
                    }
                    // Text column leaves a 16 px gutter at
                    // the card's right edge for the thumb.
                    let text_w = (bw - 28 - 16) as f64;
                    let wrap_hit = matches!(&self.ql_wrapped,
                        Some((p, wd, _)) if *p == e.path && *wd == bw);
                    if !wrap_hit {
                        let raw = self.ql_cache.as_ref().map(|(_, _, _, l)| l.clone()).unwrap_or_default();
                        let wrapped = ql_wrap_lines(&raw, text_w, &|seg| {
                            markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, seg).0
                        });
                        self.ql_wrapped = Some((e.path.clone(), bw, wrapped));
                    }
                    let lines = self.ql_wrapped.as_ref().map(|(_, _, l)| l.clone()).unwrap_or_default();
                    let visible = ql_visible_lines(h);
                    self.ql_max = ql_max_off(h, lines.len());
                    self.ql_scroll = self.ql_scroll.clamp(0, self.ql_max);
                    let off = self.ql_scroll as usize;
                    if lines.iter().all(|l| l.trim().is_empty()) {
                        markhor_render::draw_text_box(ctx, (bx + 24) as f64, (body_y + 30) as f64, (bw - 48) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} — {}", mime_of(&e.path), fmt_bytes(total_size(&e.path))), true);
                    } else {
                        let mut ly = body_y as f64 + 6.0;
                        for line in lines.iter().skip(off).take(visible as usize) {
                            markhor_render::draw_text_box(ctx, (bx + 28) as f64, ly, text_w, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), line, false);
                            ly += QL_LINE_H as f64;
                        }
                        if self.ql_scrollbar_shown(m) {
                            if let Some(sb) = ql_scrollbar(w, h, lines.len(), self.ql_scroll) {
                                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                            }
                        }
                    }
                }
                let ql_hint = if self.ql_max > 0 {
                    "Space or Esc to close · ← → to browse · scroll for more"
                } else {
                    "Space or Esc to close · ← → to browse"
                };
                markhor_render::draw_text_box(ctx, (bx + 24) as f64, (by + bh - 36) as f64, (bw - 48) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), ql_hint, true);
                self.hits.push(Hit { x: bx, y: by, w: bw, h: bh, action: "quicklook-close".into() });
            }
        }
        if let Some(dialog) = &self.dialog {
            let smart_dialog = matches!(dialog, Dialog::Smart { .. });
            // v0.0.149: widen to the hint (smart hint
            // 481 at font_size 17 in the old 384 box).
            let hint_w = match dialog {
                Dialog::Smart { .. } => markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Tab moves between fields \u{00b7} Enter saves \u{00b7} Esc cancels").0.round() as i32,
                Dialog::Prompt { kind, .. } => markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, match kind { PromptKind::GoTo => "Type a path, e.g. ~/Documents", PromptKind::Connect => "smb://server/share, sftp://host, ftp://host", PromptKind::NewTag => "Name the new tag; it is applied to the selection" }).0.round() as i32,
                Dialog::Confirm { .. } | Dialog::Info { .. } => 0,
            };
            let info_dialog = matches!(dialog, Dialog::Info { .. });
            let bw = if info_dialog { 760.min((w - 32).max(320)) } else { dialog_width(w, hint_w) };
            let bh = if smart_dialog { 372 } else if info_dialog { 460.min((h - 24).max(300)) } else { 190 };
            let log = format!("bw={} hint_w={} font_size_x10={}", bw, hint_w, (m.font_size * 10.0).round() as i32);
            if log != self.dialog_log { println!("FILES_DIALOG {}", log); self.dialog_log = log; }
            let (bx, by) = ((w - bw) / 2, if smart_dialog || info_dialog { ((h - bh) / 2).max(8) } else { (h - bh) / 2 - 30 });
            markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
            markhor_render::fill_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.background));
            markhor_render::stroke_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.border).with_alpha(0.7), 1.0);
            match dialog {
                Dialog::Confirm { title, body, .. } => {
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 26) as f64, (bw - 56) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
                    markhor_render::draw_text_multiline(ctx, (bx + 28) as f64, (by + 62) as f64, (bw - 56) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), body, 3, true);
                    let confirm_label = "Delete";
                    let (cancel_off, cancel_w, confirm_off, confirm_w) = dialog_buttons(bw, m.row_padding_x,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Cancel").0.round() as i32,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, confirm_label).0.round() as i32);
                    markhor_render::fill_rounded(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::draw_text_box_vcenter(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Cancel", true);
                    self.hits.push(Hit { x: bx + cancel_off, y: by + bh - 52, w: cancel_w, h: 32, action: "dialog-cancel".into() });
                    // Destructive red through the same pair:
                    // white on raw #ff3b30 fails WCAG too.
                    let (fill, ink) = markhor_theme::filled_pair("#ff3b30");
                    markhor_render::fill_rounded(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, m.control_radius, fill);
                    markhor_render::draw_text_box_vcenter(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, confirm_label, true);
                    self.hits.push(Hit { x: bx + confirm_off, y: by + bh - 52, w: confirm_w, h: 32, action: "dialog-confirm".into() });
                }
                Dialog::Info { title, rows } => {
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 24) as f64, (bw - 56) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, false);
                    // Two columns of whole rows; pitch from the
                    // sheet height so every row fits (was one
                    // truncated paragraph in a delete confirm).
                    let per_col = (rows.len() + 1) / 2;
                    let pitch = ((bh - 130) as f64 / per_col.max(1) as f64).clamp(18.0, 30.0);
                    let col_w = (bw - 72) / 2;
                    for (i, (keys, what)) in rows.iter().enumerate() {
                        let cx = bx + 28 + (i / per_col) as i32 * (col_w + 16);
                        let ry = by as f64 + 62.0 + (i % per_col) as f64 * pitch;
                        markhor_render::draw_text_box_vcenter(ctx, cx as f64, ry, (col_w * 45 / 100) as f64, pitch, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), keys, false);
                        markhor_render::draw_text_box_vcenter(ctx, (cx + col_w * 47 / 100) as f64, ry, (col_w * 53 / 100) as f64, pitch, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), what, false);
                    }
                    let (fill, ink) = t.colors.accent_pair();
                    markhor_render::fill_rounded(ctx, (bx + bw - 128) as f64, (by + bh - 52) as f64, 100.0, 32.0, m.control_radius, fill);
                    markhor_render::draw_text_box_vcenter(ctx, (bx + bw - 128) as f64, (by + bh - 52) as f64, 100.0, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, "Done", true);
                    self.hits.push(Hit { x: bx + bw - 128, y: by + bh - 52, w: 100, h: 32, action: "dialog-cancel".into() });
                }
                Dialog::Smart { idx, fields, focus, error } => {
                    let title = if idx.is_some() { "Edit Smart Folder" } else { "New Smart Folder" };
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 34) as f64, (bw - 56) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, false);
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 56) as f64, (bw - 56) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Tab moves between fields \u{00b7} Enter saves \u{00b7} Esc cancels", false);
                    let labels = ["Name", "Search query", "Scope folder (blank = Everywhere)", "Tag (blank = none; built-in or custom name)"];
                    for (i, field) in fields.iter().enumerate() {
                        let row_y = by + 76 + i as i32 * 56;
                        markhor_render::draw_text_box(ctx, (bx + 28) as f64, row_y as f64, (bw - 56) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), labels[i], false);
                        let fy = row_y + 18;
                        markhor_render::fill_rounded(ctx, (bx + 28) as f64, fy as f64, (bw - 56) as f64, 30.0, m.control_radius, t.colors.c(&t.colors.surface));
                        markhor_render::stroke_rounded(ctx, (bx + 28) as f64, fy as f64, (bw - 56) as f64, 30.0, m.control_radius, if *focus == i { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.border) }, if *focus == i { 1.5 } else { 1.0 });
                        // Ellipsise inside the field: a long scope path
                        // must never paint past the field border
                        // (found in v0.0.26 screenshot inspection).
                        markhor_render::draw_text_box_vcenter(ctx, (bx + 38) as f64, fy as f64, (bw - 76) as f64, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &field.text, false);
                        if *focus == i {
                            let before: String = field.text.chars().take(field.cursor).collect();
                            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &before);
                            let cx = ((bx + 38) as f64 + tw + 0.5).min((bx + bw - 40) as f64);
                            fill_rect(ctx, cx, (fy + 6) as f64, 1.5, 18.0, t.colors.c(&t.colors.text));
                        }
                        self.hits.push(Hit { x: bx + 28, y: fy, w: bw - 56, h: 30, action: format!("smart-field:{}", i) });
                    }
                    if !error.is_empty() {
                        markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + bh - 72) as f64, (bw - 56) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.traffic_close), error, false);
                    }
                    let confirm_label = "Save";
                    let (cancel_off, cancel_w, confirm_off, confirm_w) = dialog_buttons(bw, m.row_padding_x,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Cancel").0.round() as i32,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, confirm_label).0.round() as i32);
                    markhor_render::fill_rounded(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::draw_text_box_vcenter(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Cancel", true);
                    self.hits.push(Hit { x: bx + cancel_off, y: by + bh - 52, w: cancel_w, h: 32, action: "dialog-cancel".into() });
                    let (fill, ink) = t.colors.accent_pair();
                    markhor_render::fill_rounded(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, m.control_radius, fill);
                    markhor_render::draw_text_box_vcenter(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, confirm_label, true);
                    self.hits.push(Hit { x: bx + confirm_off, y: by + bh - 52, w: confirm_w, h: 32, action: "dialog-confirm".into() });
                }
                Dialog::Prompt { kind, edit, error } => {
                    let (title, hint) = match kind {
                        PromptKind::GoTo => ("Go to Folder", "Type a path, e.g. ~/Documents"),
                        PromptKind::Connect => ("Connect to Server", "smb://server/share, sftp://host, ftp://host"),
                        PromptKind::NewTag => ("New Tag", "Name the new tag; it is applied to the selection"),
                    };
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 34) as f64, (bw - 56) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, false);
                    markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 58) as f64, (bw - 56) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, false);
                    markhor_render::fill_rounded(ctx, (bx + 28) as f64, (by + 72) as f64, (bw - 56) as f64, 32.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(ctx, (bx + 28) as f64, (by + 72) as f64, (bw - 56) as f64, 32.0, m.control_radius, if error.is_empty() { t.colors.c(&t.colors.accent) } else { markhor_appkit::error_ink(t) }, 1.5);
                    markhor_render::draw_text_box_vcenter(ctx, (bx + 38) as f64, (by + 72) as f64, (bw - 76) as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &edit.text, false);
                    let before: String = edit.text.chars().take(edit.cursor).collect();
                    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &before);
                    fill_rect(ctx, ((bx + 38) as f64 + tw + 0.5).min((bx + bw - 40) as f64), (by + 79) as f64, 1.5, 18.0, t.colors.c(&t.colors.text));
                    if !error.is_empty() {
                        markhor_render::draw_text_box(ctx, (bx + 28) as f64, (by + 112) as f64, (bw - 56) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, markhor_appkit::error_ink(t), error, false);
                    }
                    let confirm_label = match kind { PromptKind::GoTo => "Go", PromptKind::Connect => "Connect", PromptKind::NewTag => "Add Tag" };
                    let (cancel_off, cancel_w, confirm_off, confirm_w) = dialog_buttons(bw, m.row_padding_x,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Cancel").0.round() as i32,
                        markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, confirm_label).0.round() as i32);
                    markhor_render::fill_rounded(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::draw_text_box_vcenter(ctx, (bx + cancel_off) as f64, (by + bh - 52) as f64, cancel_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Cancel", true);
                    self.hits.push(Hit { x: bx + cancel_off, y: by + bh - 52, w: cancel_w, h: 32, action: "dialog-cancel".into() });
                    let (fill, ink) = t.colors.accent_pair();
                    markhor_render::fill_rounded(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, m.control_radius, fill);
                    markhor_render::draw_text_box_vcenter(ctx, (bx + confirm_off) as f64, (by + bh - 52) as f64, confirm_w as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, confirm_label, true);
                    self.hits.push(Hit { x: bx + confirm_off, y: by + bh - 52, w: confirm_w, h: 32, action: "dialog-confirm".into() });
                }
            }
        }
    }

    // ---- list view ----
    fn draw_list(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32, top: i32) {
        let gx0 = self.sidebar_w + m.spacing_lg;
        let content_w = w - gx0 - 16;
        let date_w = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, "Dec 14 2026, 14:51").0.round() as i32;
        let name_w = list_name_w(content_w, date_w);
        let cols: [(i32, &str, &str); 4] = [
            (gx0, "Name", "name"),
            (gx0 + name_w + 8, "Size", "size"),
            (gx0 + name_w + 108, "Kind", "kind"),
            (gx0 + name_w + 208, "Date Modified", "date"),
        ];
        let ft = files_text_geometry(w, self.sidebar_w, m.spacing_lg, m.spacing_sm, date_w);
        for (x, label, key) in cols {
            let arrow = if self.sort.name() == key { if self.sort_asc { " ↑" } else { " ↓" } } else { "" };
            // v0.0.149: header boxes before the next
            // column / the right margin.
            let max_w = match key {
                "name" => (name_w - m.spacing_sm).max(0) as f64,
                "size" => ft.size_max_w,
                "kind" => ft.kind_max_w,
                _ => ft.date_max_w,
            };
            markhor_appkit::draw_column_header(ctx, x as f64, top as f64, max_w, label, if arrow.is_empty() { None } else { Some(self.sort_asc) }, m, t);
            self.hits.push(Hit { x: x - 4, y: top, w: 100, h: 22, action: format!("ctx:sort:{}", key) });
        }
        markhor_appkit::draw_hairline_h(ctx, gx0 as f64, (top + 24) as f64, content_w as f64, t);
        if self.entries.is_empty() {
            let ccx = (self.sidebar_w + w) / 2;
            let ccy = (top + h) / 2 - 40;
            self.icons.draw_icon(ctx, folder_icon_for_path(&self.dir.clone()), "", (ccx - 32) as f64, ccy as f64, 64.0);
            markhor_render::draw_text_box(ctx, self.sidebar_w as f64, (ccy + 76) as f64, (w - self.sidebar_w) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &self.empty_label(), true);
            self.paint_empty_cta(ctx, m, t, ccx, ccy + 76,
                self.sidebar_w, w - self.sidebar_w, h - 48);
            return;
        }
        // v0.0.29: same content clip as the icon grid (a
        // partially scrolled row painted over the column header).
        ctx.save().unwrap();
        ctx.rectangle(self.sidebar_w as f64, (top + 25) as f64, (w - self.sidebar_w) as f64, (h - top - 61).max(0) as f64);
        ctx.clip();
        let order = self.display_order();
        // Batch C: same file_row_geom as the scene list
        // painter (40 pitch, 36 bubble, 30 icon, 13 text).
        let rg = file_row_geom(m);
        let row_h = rg.pitch;
        let mut y = top + 30 - self.scroll;
        let mut last_group = String::new();
        for &i in &order {
            let e = self.entries[i].clone();
            if self.group.is_some() {
                let g = self.group_label(&e);
                if g != last_group {
                    if y + 24 > top + 24 && y < h - 36 {
                        markhor_render::draw_text_box_vcenter(ctx, gx0 as f64, y as f64, ft.content_max_w, 24.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &g, false);
                    }
                    y += m.spacing_xl;
                    last_group = g;
                }
            }
            if y + row_h > top + 24 && y < h - 36 {
                if self.selection.contains(&i) {
                    markhor_render::fill_rounded(ctx, gx0 as f64, y as f64, content_w as f64, rg.bubble_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                }
                self.draw_entry_visual(ctx, &e, (gx0 + rg.icon_dx) as f64, (y + rg.icon_dy) as f64, rg.icon as f64);
                if self.rename.as_ref().map(|(ri, _)| *ri) == Some(i) {
                    self.draw_rename_field(ctx, m, t, gx0 + rg.text_dx - 2, y + 2, name_w - rg.text_dx - 6, rg.bubble_h - 4, false, rg.bubble_h - 4);
                } else {
                    markhor_render::draw_text_box_vcenter(ctx, (gx0 + rg.text_dx) as f64, y as f64, (name_w - rg.text_dx - 6) as f64, rg.bubble_h as f64, &m.font_family, m.file_list_text_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &e.name, false);
                }
                let size = if e.is_dir { "—".to_string() } else { fmt_bytes(e.size) };
                markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 8) as f64, y as f64, ft.size_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &size, false);
                let kind = if e.is_dir { "Folder".to_string() } else { e.path.extension().map(|x| x.to_string_lossy().to_uppercase()).unwrap_or_else(|| "File".into()) };
                markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 108) as f64, y as f64, ft.kind_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &kind, false);
                markhor_render::draw_text_box_vcenter(ctx, (gx0 + name_w + 208) as f64, y as f64, ft.date_max_w, rg.bubble_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &fmt_unix_time(e.mtime), false);
                for (tag_idx, tag) in self.tags_for(&e.path).iter().enumerate() {
                    markhor_appkit::draw_dot_label(ctx,
                        (gx0 + name_w - 14 - tag_idx as i32 * 13) as f64,
                        (y + rg.bubble_h / 2) as f64,
                        markhor_appkit::DOT_R_LARGE, tag_color(tag), tag, m);
                }
                self.hits.push(Hit { x: gx0, y, w: content_w, h: rg.bubble_h, action: format!("entry:{}", i) });
            }
            y += row_h;
        }
        ctx.restore().unwrap();
        self.sb_max = (y + self.scroll - (h - 36)).max(0);
    }
}

/// Headless smart-folder CLI (proof + scripting surface; the
/// GUI remains the primary route). Returns Some(exit code)
/// when a --smart-* flag was given:
///   --smart-list
///   --smart-create NAME QUERY SCOPE [--tag TAG]
///       SCOPE is a folder path, or "everywhere" / "-"
///   --smart-delete NAME
///   --smart-show NAME   (definition + live result paths)
fn smart_cli(args: &[String]) -> Option<i32> {
    let flag = args.get(1).map(|s| s.as_str())?;
    if !flag.starts_with("--smart-") {
        return None;
    }
    let mut store = SmartStore::load();
    match flag {
        "--smart-list" => {
            for def in &store.folders {
                println!(
                    "FILES_SMART_LIST name={} q={} scope={} everywhere={} tag={}",
                    def.name,
                    def.query,
                    def.base().to_string_lossy(),
                    def.everywhere,
                    def.tag.as_deref().unwrap_or("")
                );
            }
            println!("FILES_SMART_COUNT count={}", store.folders.len());
            Some(0)
        }
        "--smart-create" => {
            let (Some(name), Some(query), Some(scope)) = (args.get(2), args.get(3), args.get(4)) else {
                eprintln!("usage: markhor-files --smart-create NAME QUERY SCOPE [--tag TAG]");
                return Some(2);
            };
            let tag = args
                .iter()
                .position(|a| a == "--tag")
                .and_then(|i| args.get(i + 1))
                .cloned();
            let everywhere = scope == "everywhere" || scope == "-";
            let def = SmartFolder {
                name: name.clone(),
                query: query.clone(),
                scope: if everywhere { home() } else { expand_home(scope) },
                everywhere,
                tag,
            };
            match store.upsert(None, def.clone()) {
                Ok(_) => match store.save() {
                    Ok(_) => {
                        println!(
                            "FILES_SMART_CREATED name={} q={} scope={} everywhere={} tag={} count={}",
                            def.name,
                            def.query,
                            def.base().to_string_lossy(),
                            def.everywhere,
                            def.tag.as_deref().unwrap_or(""),
                            store.folders.len()
                        );
                        Some(0)
                    }
                    Err(e) => {
                        println!("FILES_SMART_SAVE refused={}", e);
                        Some(1)
                    }
                },
                Err(e) => {
                    println!("FILES_SMART_SAVE refused={}", e);
                    Some(1)
                }
            }
        }
        "--smart-delete" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: markhor-files --smart-delete NAME");
                return Some(2);
            };
            match store.find(name) {
                Some(idx) => {
                    let def = store.delete(idx).unwrap();
                    let _ = store.save();
                    println!("FILES_SMART_DELETED name={} count={}", def.name, store.folders.len());
                    Some(0)
                }
                None => {
                    println!("FILES_SMART_DELETE refused=no-such name={}", name);
                    Some(1)
                }
            }
        }
        "--smart-show" => {
            let Some(name) = args.get(2) else {
                eprintln!("usage: markhor-files --smart-show NAME");
                return Some(2);
            };
            match store.find(name).map(|i| store.folders[i].clone()) {
                Some(def) => {
                    let mut results: Vec<PathBuf> = if def.query.is_empty() {
                        Vec::new()
                    } else {
                        markhor_search::search_files(&def.base(), &def.query, 200)
                    };
                    if let Some(tag) = &def.tag {
                        let (_, tags) = load_meta();
                        let q = def.query.to_lowercase();
                        results = tags
                            .iter()
                            .filter(|(_, ts)| ts.iter().any(|t| t == tag))
                            .map(|(p, _)| PathBuf::from(p))
                            .filter(|p| p.exists())
                            .filter(|p| {
                                q.is_empty()
                                    || p.file_name()
                                        .map(|n| n.to_string_lossy().to_lowercase().contains(&q))
                                        .unwrap_or(false)
                            })
                            .collect();
                        results.sort();
                    }
                    for path in &results {
                        println!("FILES_SMART_RESULT path={}", path.to_string_lossy());
                    }
                    println!(
                        "FILES_SMART_SHOW name={} q={} scope={} everywhere={} tag={} results={}",
                        def.name,
                        def.query,
                        def.base().to_string_lossy(),
                        def.everywhere,
                        def.tag.as_deref().unwrap_or(""),
                        results.len()
                    );
                    Some(0)
                }
                None => {
                    println!("FILES_SMART_SHOW refused=no-such name={}", name);
                    Some(1)
                }
            }
        }
        _ => {
            eprintln!("unknown flag {} (try --smart-list / --smart-create / --smart-delete / --smart-show)", flag);
            Some(2)
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = smart_cli(&args) {
        std::process::exit(code);
    }
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-files", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let want_trash = args.iter().any(|a| a == "--trash" || a == "trash://" || a == "--place=trash");
    // Round-4: an explicit path that no longer exists (or
    // is unreadable) used to be filtered out and Minder
    // silently opened Home — the user could not tell the
    // folder was gone. Keep it: refresh() surfaces the
    // dir_error label. A file argument reveals its parent.
    let arg_dir = args.iter().skip(1).find(|a| !a.starts_with('-') && !a.contains("://"))
        .map(PathBuf::from)
        .map(|p| if p.is_file() {
            p.parent().map(|d| d.to_path_buf()).unwrap_or(p)
        } else { p });
    // Default fitted to the usable screen (appkit);
    // explicit proof geometry honoured exactly.
    let fitted = {
        let m = markhor_theme::Theme::load().metrics();
        let (sw, sh) = markhor_x11::screen_size(&conn, screen);
        markhor_appkit::default_geometry(
            (sw as i32, sh as i32), (120, 80, 900, 560), &m)
    };
    let (gx, gy, gw, gh) = match std::env::var("MARKHOR_FILES_GEOMETRY") {
        Ok(g) => {
            let parts: Vec<i32> = g.split(',').filter_map(|s| s.parse().ok()).collect();
            if parts.len() == 4 {
                (parts[0], parts[1], parts[2], parts[3])
            } else {
                fitted
            }
        }
        Err(_) => fitted,
    };
    // v0.0.151: theme-surface background pixel (no expose flash).
    let win = markhor_x11::create_window_bg(
        &conn,
        root,
        gx as i16,
        gy as i16,
        gw as u16,
        gh as u16,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY,
        false,
        Some(markhor_theme::Theme::load().colors.surface_pixel()),
    )
    .expect("files window");
    // XDND v5 drop target (set before mapping so sources
    // probing the window always see it).
    let xdnd_atoms = xdnd::Atoms::load(&conn);
    xdnd::set_aware(&conn, win, &xdnd_atoms);
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "markhor-files");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), "markhor-files\0Markhor-files\0");
    markhor_appkit::set_size_hints(&conn, win, markhor_appkit::WindowSize::new(520, 360));
    if std::env::var("MARKHOR_FILES_GEOMETRY").is_ok() {
        // Proof geometry is exact: WM saved-size restore must
        // not replace it (measured S12-001 re-proof: a low
        // window for the Dock-menu capture came back at the
        // previous session's rect).
        markhor_appkit::mark_explicit_geometry(&conn, win);
    }
    markhor_appkit::advertise_wm_delete(&conn, win);
    let theme = LiveTheme::new();
    let ui = markhor_core::read_toml_json(&markhor_core::config_file("files-ui.toml"));
    let sidebar_w = (ui.get("sidebar_width").and_then(|v| v.as_i64()).unwrap_or(theme.metrics.files_sidebar_width as i64) as i32)
        .clamp(min_sidebar_w(theme.metrics.font_size, theme.metrics.sidebar_min_width), theme.metrics.sidebar_max_width);
    let initial_view = FilesView::from_name(ui.get("view").and_then(|v| v.as_str()).unwrap_or("icon"));
    let initial_sort = SortKey::from_name(ui.get("sort").and_then(|v| v.as_str()).unwrap_or("name"));
    let initial_sort_asc = ui.get("sort_asc").and_then(|v| v.as_bool()).unwrap_or(true);
    let initial_group = match ui.get("group").and_then(|v| v.as_str()) {
        Some("kind") => Some(GroupKey::Kind),
        Some("date") => Some(GroupKey::Date),
        _ => None,
    };
    // Restore the persisted tab set (folders that no longer
    // exist are dropped; the Trash tab always restores). With
    // no usable persisted tabs, start with one tab at home.
    // An explicit folder argument becomes the active tab --
    // switching to it if already open, appended otherwise --
    // so `markhor-files <dir>` still opens showing <dir>.
    let mut tabset = match (TabSet::from_ui(&ui, &|path, in_trash| in_trash || path.is_dir()), &arg_dir) {
        (Some(mut restored), Some(arg)) => {
            if let Some(i) = restored.tabs.iter().position(|t| !t.in_trash && &t.dir == arg) {
                restored.active = i;
            } else {
                restored.tabs.push(TabState::new(arg.clone(), initial_view, initial_sort, initial_sort_asc, initial_group));
                restored.active = restored.tabs.len() - 1;
            }
            restored
        }
        (Some(restored), None) => restored,
        // First launch (nothing persisted): one tab, at the
        // argument folder or home -- no phantom home tab.
        (None, Some(arg)) => TabSet::new(TabState::new(arg.clone(), initial_view, initial_sort, initial_sort_asc, initial_group)),
        (None, None) => TabSet::new(TabState::new(home(), initial_view, initial_sort, initial_sort_asc, initial_group)),
    };
    let smart_store = SmartStore::load();
    for tab in tabset.tabs.iter_mut() {
        if tab.in_trash {
            tab.dir = trash_dirs().0;
        }
        // A persisted smart tab whose definition is gone
        // degrades to a plain tab at its scope folder.
        if let Some(name) = &tab.smart {
            match smart_store.find(name) {
                Some(i) => {
                    tab.dir = smart_store.folders[i].base();
                    tab.in_trash = false;
                }
                None => tab.smart = None,
            }
        }
    }
    if want_trash {
        // Dock Trash execs `markhor-files --trash` (audit B:
        // it was never parsed, so Trash opened Documents).
        if let Some(i) = tabset.tabs.iter().position(|t| t.in_trash) {
            tabset.active = i;
        } else {
            let mut t = TabState::new(trash_dirs().0, initial_view, initial_sort, initial_sort_asc, initial_group);
            t.in_trash = true;
            tabset.tabs.push(t);
            tabset.active = tabset.tabs.len() - 1;
        }
        println!("FILES_TRASH_ARG");
    }
    let active_tab = tabset.active_state().clone();
    let (initial_favourites, initial_tags) = load_meta();
    let menu = markhor_appkit::context_menu(&conn, screen);
    let clip = markhor_appkit::Clipboard::new(&conn, screen, root).expect("clipboard helper");
    let (jobs_tx, jobs_rx) = std::sync::mpsc::channel::<JobDone>();
    let mut files = Files {
        conn,
        win,
        w: gw,
        h: gh,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        glyphs: markhor_render::GlyphCache::new(),
        theme,
        dir: active_tab.dir.clone(),
        in_trash: active_tab.in_trash,
        entries: Vec::new(),
        entries_gen: 0,
        order_cache: None,
        selected: None,
        sidebar_w,
        dragging_divider: false,
        cursors: None,
        applied_cursor: String::new(),
        focused: None,
        last_click: (0, 0, 0),
        scroll: 0,
        scroll_target: 0,
        last_scroll: std::time::Instant::now(),
        last_draw: std::time::Instant::now() - std::time::Duration::from_secs(1),
        draw_pending: false,
        scene: markhor_render::scene::Scene::new(),
        band_hits: std::collections::HashMap::new(),
        frame_order: Vec::new(),
        frame_bounds: Vec::new(),
        layout: FilesLayout::default(),
        last_menu_publish: std::time::Instant::now() - std::time::Duration::from_secs(1),
        sb_track: None,
        sb_max: 0,
        sb_drag: None,
        side_scroll: 0,
        side_sb_drag: None,
        last_side_scroll: std::time::Instant::now()
            - std::time::Duration::from_secs(2),
        side_log: String::new(),
        hits: Vec::new(),
        thumb_cache: std::collections::HashMap::new(),
        view: active_tab.view,
        favourites: initial_favourites,
        tags: initial_tags,
        menu,
        clip,
        sort: active_tab.sort,
        sort_asc: active_tab.sort_asc,
        icon_size: ui.get("icon_size").and_then(|v| v.as_i64()).unwrap_or(64).clamp(32, 96) as i32,
        search_text: String::new(),
        search_cursor: 0,
        search_focus: false,
        search_recursive: true,
        show_hidden: ui.get("show_hidden").and_then(|v| v.as_bool()).unwrap_or(false),
        search_all_selected: false,
        path_edit: None,
        search_gen: 0,
        search_due: None,
        search_running: false,
        search_truncated: false,
        search_result_count: 0,
        dir_error: None,
        info_h: 520,
        lasso: None,
        rename: None,
        info_win: None,
        info_path: None,
        info_paths: Vec::new(),
        status: String::new(),
        dragging_iconsize: false,
        removable: Vec::new(),
        open_with: Vec::new(),
        selection: std::collections::BTreeSet::new(),
        anchor: None,
        back_stack: Vec::new(),
        fwd_stack: Vec::new(),
        undo_stack: Vec::new(),
        dialog: None,
        quicklook: None,
        ql_scroll: 0,
        ql_sb_drag: None,
        last_ql_scroll: std::time::Instant::now(),
        ql_max: 0,
        ql_cache: None,
        ql_wrapped: None,
        tag_filter: None,
        search_everywhere: false,
        group: active_tab.group,
        drag: None,
        progress: None,
        paste_consumes_clip: false,
        paste_probe: std::cell::Cell::new((0, false, 0)),
        progress_last_draw: std::time::Instant::now(),
        jobs_tx: jobs_tx.clone(),
        jobs_rx,
        info_hits: Vec::new(),
        info_apps: Vec::new(),
        info_ow_scroll: 0,
        info_ow_sb_drag: None,
        info_ow_list_y: 0,
        info_ow_max: 0,
        last_info_ow_scroll: std::time::Instant::now(),
        info_sel_scroll: 0,
        info_sel_sb_drag: None,
        info_sel_list_y: 0,
        info_sel_max: 0,
        last_info_sel_scroll: std::time::Instant::now(),
        info_header_log: String::new(),
        info_kind_log: String::new(),
        info_ow_name_log: Vec::new(),
        files_text_log: String::new(),
        info_keys_log: String::new(),
        dialog_log: String::new(),
        tabset,
        smart: smart_store,
        smart_active: None,
        last_title: String::new(),
        overflow_marker: String::new(),
        menubar: Vec::new(),
        menubar_json: String::new(),
        root,
        screen,
        xdnd: xdnd_atoms,
        xdnd_hover: None,
        xdnd_pending: None,
        xdnd_offer: None,
        xdnd_await: None,
        ghost: None,
    };
    // Publish the full menu tree (File/Edit/View/Go/Help; the
    // panel adds the app menu and Window menu). Republished by
    // publish_menus() whenever selection/view/sort changes.
    // If the restored active tab is a smart folder, seed the
    // live search from its definition before the first refresh.
    if let Some(name) = files.tabset.active_state().smart.clone() {
        if let Some(i) = files.smart.find(&name) {
            let def = files.smart.folders[i].clone();
            files.dir = def.base();
            files.in_trash = false;
            files.search_text = def.query.clone();
            files.search_cursor = files.search_text.len();
            files.search_recursive = true;
            files.search_everywhere = def.everywhere;
            files.tag_filter = def.tag.clone();
            files.smart_active = Some(def.name.clone());
        }
    }
    files.publish_menus();
    files.icons.set_mac_remap(files.theme.metrics.mac_style_icons);
    files.refresh();
    println!("FILES_SMART_LOADED count={}", files.smart.folders.len());
    // Persist the restored tab set immediately so it is
    // assertable on disk even before the first navigation.
    files.save_ui();
    let _ = files.conn.map_window(win);
    let _ = files.conn.flush();
    println!(
        "FILES_TABS_RESTORED count={} active={}",
        files.tabset.tabs.len(),
        files.tabset.active
    );
    println!(
        "FILES_READY dir={} items={}",
        files.tabset.active_state().display_path(),
        files.entries.len()
    );
    markhor_core::log("markhor-files", "FILES_READY");

    loop {
        if files.draw_pending
            && files.last_draw.elapsed()
                >= std::time::Duration::from_millis(files.theme.metrics.frame_interval_ms(true))
        {
            files.draw_now();
        }
        if files.progress.is_some() {
            files.poll_progress();
        }
        files.spawn_search_if_due();
        files.poll_jobs();
        files.xdnd_tick();
        // v0.0.28: menu rebuild+serialise was per-loop (25 ms);
        // 500 ms is invisible for menu freshness.
        if files.last_menu_publish.elapsed() >= std::time::Duration::from_millis(500) {
            files.last_menu_publish = std::time::Instant::now();
            files.publish_menus();
        }
        if files.theme.poll() {
            files.icons.set_theme(&files.theme.theme.icon_theme.clone());
            files.icons.set_mac_remap(files.theme.metrics.mac_style_icons);
            files.draw();
        }
        // Hover-spring tick (v0.0.27): while dragging files
        // over an inactive tab for spring_tab_delay_ms,
        // switch to it so the drop can land in its folder.
        // Runs on the poll loop, so no pointer motion is
        // needed once armed. Never while an external XDND
        // target is hovered (that window owns the drag).
        {
            let hovered = files.drag.as_ref().and_then(|d| {
                if d.active && d.source.is_none() {
                    d.target.as_ref().and_then(|t| t.4.strip_prefix("tab:")).and_then(|v| v.parse::<usize>().ok())
                } else {
                    None
                }
            });
            let (armed, elapsed) = match files.drag.as_ref().and_then(|d| d.spring) {
                Some((idx, since)) => (Some(idx), since.elapsed().as_millis() as u64),
                None => (None, 0),
            };
            let delay = files.theme.metrics.spring_tab_delay_ms;
            match spring_step(armed, elapsed, hovered, files.tabset.active, delay) {
                Spring::Arm(idx) => {
                    if let Some(d) = &mut files.drag {
                        d.spring = Some((idx, std::time::Instant::now()));
                    }
                    println!("FILES_TAB_SPRING_ARM index={} delay_ms={}", idx, delay);
                }
                Spring::Disarm => {
                    if let Some(d) = &mut files.drag {
                        d.spring = None;
                    }
                }
                Spring::Switch(idx) => {
                    if let Some(d) = &mut files.drag {
                        d.spring = None;
                        d.sprung = true;
                    }
                    files.switch_tab(idx);
                    // Retarget the drag at the now-active pill
                    // (hits were rebuilt by the switch draw)
                    // so a release right here drops into it.
                    let pill = files.hits.iter().find(|hh| hh.action == format!("tab:{}", idx)).map(|hh| (hh.x, hh.y, hh.w, hh.h));
                    if let (Some(d), Some(p)) = (&mut files.drag, pill) {
                        d.target = Some((p.0, p.1, p.2, p.3, format!("tab:{}", idx)));
                    }
                    println!("FILES_TAB_SPRING index={} delay_ms={}", idx, delay);
                    files.draw();
                }
                Spring::Wait => {}
            }
        }
        // Spring-loaded folders tick (batch 2): dragging over
        // a folder for the spring delay opens it; the drag
        // (grab, ghost, payload) continues into the new
        // folder. Same delay token as spring tabs.
        {
            let hovered = files.drag.as_ref().and_then(|d| {
                if d.active && d.source.is_none() {
                    d.target.as_ref().and_then(|t| spring_folder_target(&t.4, &files.entries))
                } else {
                    None
                }
            });
            let (armed, elapsed) = match files.drag.as_ref().and_then(|d| d.spring_folder.as_ref()) {
                Some((path, since)) => (Some(path.clone()), since.elapsed().as_millis() as u64),
                None => (None, 0),
            };
            let delay = files.theme.metrics.spring_tab_delay_ms;
            let dragged = files.drag.as_ref().map(|d| d.paths.clone()).unwrap_or_default();
            match folder_spring_step(armed.as_deref(), elapsed, hovered.as_deref(), &files.dir.clone(), &dragged, delay) {
                FolderSpring::Arm(path) => {
                    if let Some(d) = &mut files.drag {
                        d.spring_folder = Some((path.clone(), std::time::Instant::now()));
                    }
                    println!("FILES_FOLDER_SPRING_ARM path={} delay_ms={}", path.to_string_lossy(), delay);
                }
                FolderSpring::Disarm => {
                    if let Some(d) = &mut files.drag {
                        d.spring_folder = None;
                    }
                }
                FolderSpring::Open(path) => {
                    if let Some(d) = &mut files.drag {
                        d.spring_folder = None;
                        d.sprung = true;
                        d.target = None;
                    }
                    println!("FILES_FOLDER_SPRING path={} delay_ms={}", path.to_string_lossy(), delay);
                    files.navigate_push(path, false);
                    files.draw();
                }
                FolderSpring::Wait => {}
            }
        }
        // Smooth-scroll easing tick (scroll tokens): ease the
        // current offset towards the wheel target.
        if files.scroll != files.scroll_target {
            if files.theme.metrics.smooth_scrolling
                && !files.theme.metrics.reduce_motion
                && !files.theme.metrics.reduced_performance(markhor_x11::comp_off(&files.conn, files.root))
            {
                let diff = files.scroll_target - files.scroll;
                let step = (diff / 3).max(diff.signum());
                files.scroll += step;
                if (files.scroll_target - files.scroll).abs() < 2 {
                    files.scroll = files.scroll_target;
                }
            } else {
                files.scroll = files.scroll_target;
            }
            files.draw();
        } else if files.theme.metrics.scrollbar_visibility == "when-scrolling"
            && ((files.sb_max > 0
                && files.last_scroll.elapsed().as_millis() >= 1200
                && files.last_scroll.elapsed().as_millis() < 1500)
                || (files.quicklook.is_some() && files.ql_max > 0
                    && files.last_ql_scroll.elapsed().as_millis() >= 1200
                    && files.last_ql_scroll.elapsed().as_millis() < 1500)
                || (files.side_sb_drag.is_none()
                    && files.last_side_scroll.elapsed().as_millis() >= 1200
                    && files.last_side_scroll.elapsed().as_millis() < 1500))
        {
            files.draw(); // let the when-scrolling bar fade out
        } else if files.theme.metrics.scrollbar_visibility == "when-scrolling"
            && files.info_win.is_some()
            && ((files.info_ow_max > 0
                    && files.info_ow_sb_drag.is_none()
                    && files.last_info_ow_scroll.elapsed().as_millis() >= 1200
                    && files.last_info_ow_scroll.elapsed().as_millis() < 1500)
                || (files.info_sel_max > 0
                    && files.info_sel_sb_drag.is_none()
                    && files.last_info_sel_scroll.elapsed().as_millis() >= 1200
                    && files.last_info_sel_scroll.elapsed().as_millis() < 1500))
        {
            files.draw_info(); // info list bars fade out
        }
        let event = match files.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                // Socket wait, not sleep (perf 2026-12-23):
                // scroll-easing cadence kept, input instant.
                markhor_x11::wait_readable(&files.conn, 25);
                continue;
            }
            Err(_) => break,
        };
        // Item I1/I2 services: the shared clipboard answers
        // selection requests; an open context menu claims
        // events first; the Get Info window routes its own.
        // WM_DELETE: Get Info closes alone (it used to take the
        // whole app down via kill_client); the main window quits.
        if let Some(target) = markhor_appkit::wm_delete_window_of(&files.conn, &event) {
            if files.info_win == Some(target) {
                let _ = files.conn.unmap_window(target);
                let _ = files.conn.flush();
                println!("WM_DELETE_CLOSE app=files window=info");
                continue;
            }
            println!("WM_DELETE_CLOSE app=files");
            break;
        }
        files.clip.handle_event(&files.conn, &event);
        // XDND protocol events (Enter/Position/Drop/Status/
        // Finished + XdndSelection conversion) are consumed
        // here, before menus: a SelectionRequest from a drop
        // target must be answered even mid-interaction.
        if files.handle_xdnd_event(&event) {
            let _ = files.conn.flush();
            continue;
        }
        if files.menu.is_open() {
            match files.menu.handle_event(&files.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    if a.starts_with("ctx:") {
                        files.files_menu_action(&a);
                    } else {
                        files.act(&a);
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    files.draw();
                    let _ = files.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if let Some(iw) = files.info_win {
            let targets_info = match &event {
                Event::Expose(e) => e.window == iw,
                Event::ButtonPress(e) => e.event == iw,
                Event::ButtonRelease(e) => e.event == iw,
                Event::MotionNotify(e) => e.event == iw,
                Event::KeyPress(e) => e.event == iw,
                _ => false,
            };
            if targets_info {
                match &event {
                    Event::Expose(_) => files.draw_info(),
                    Event::MotionNotify(e) => {
                        // v0.0.102 Selected list thumb drag:
                        // 1:1 along the travel, grab kept.
                        if let Some((grab, ty, th, thumb_h, max_off)) = files.info_sel_sb_drag {
                            let next = markhor_appkit::scrollbar_drag_scroll(
                                e.event_y as i32, grab, ty, th, thumb_h, max_off,
                            );
                            if next != files.info_sel_scroll {
                                files.info_sel_scroll = next;
                                files.last_info_sel_scroll = std::time::Instant::now();
                                println!("FILES_INFO_SEL_SB_DRAG offset={} max={}", next, max_off);
                                files.draw_info();
                            }
                        }
                        // v0.0.100 Open With thumb drag: 1:1
                        // along the travel, grab preserved.
                        if let Some((grab, ty, th, thumb_h, max_off)) = files.info_ow_sb_drag {
                            let next = markhor_appkit::scrollbar_drag_scroll(
                                e.event_y as i32, grab, ty, th, thumb_h, max_off,
                            );
                            if next != files.info_ow_scroll {
                                files.info_ow_scroll = next;
                                files.last_info_ow_scroll = std::time::Instant::now();
                                println!("FILES_INFO_OW_SB_DRAG offset={} max={}", next, max_off);
                                files.draw_info();
                            }
                        }
                    }
                    Event::ButtonRelease(e) => {
                        if e.detail == 1 && files.info_sel_sb_drag.take().is_some() {
                            println!("FILES_INFO_SEL_SB_DRAG_END offset={} max={}",
                                files.info_sel_scroll, files.info_sel_max);
                            files.draw_info();
                        }
                        if e.detail == 1 && files.info_ow_sb_drag.take().is_some() {
                            println!("FILES_INFO_OW_SB_DRAG_END offset={} max={}",
                                files.info_ow_scroll, files.info_ow_max);
                            files.draw_info();
                        }
                    }
                    Event::ButtonPress(e) => {
                        let (x, y) = (e.event_x as i32, e.event_y as i32);
                        // v0.0.100: wheel over the Open With
                        // list scrolls the list only, 3
                        // rows/notch via scroll_factor,
                        // clamped at both ends; the gutter
                        // scrollbar is checked before the
                        // row hits so it never picks an app.
                        if e.detail == 4 || e.detail == 5 {
                            // v0.0.102: in multi Get Info the
                            // wheel over the Selected list
                            // scrolls that list only.
                            if files.info_paths.len() > 1 {
                                let list_h = INFO_SEL_VISIBLE * info_sel_pitch(&files.theme.metrics);
                                if x >= 120 && x < 440
                                    && y >= files.info_sel_list_y
                                    && y < files.info_sel_list_y + list_h
                                    && files.info_sel_max > 0 {
                                    let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                                    let delta = (raw * files.theme.metrics.scroll_factor()) as i32;
                                    files.info_sel_scroll = (files.info_sel_scroll + delta)
                                        .clamp(0, files.info_sel_max);
                                    files.last_info_sel_scroll = std::time::Instant::now();
                                    println!("FILES_INFO_SEL_SCROLL offset={} max={} items={}",
                                        files.info_sel_scroll, files.info_sel_max,
                                        files.info_paths.len());
                                    files.draw_info();
                                }
                            } else {
                            let list_h = INFO_OW_VISIBLE * info_ow_pitch(&files.theme.metrics);
                            if x >= 120 && x < 440
                                && y >= files.info_ow_list_y
                                && y < files.info_ow_list_y + list_h
                                && files.info_ow_max > 0 {
                                let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                                let delta = (raw * files.theme.metrics.scroll_factor()) as i32;
                                files.info_ow_scroll = (files.info_ow_scroll + delta)
                                    .clamp(0, files.info_ow_max);
                                files.last_info_ow_scroll = std::time::Instant::now();
                                println!("FILES_INFO_OW_SCROLL offset={} max={} apps={}",
                                    files.info_ow_scroll, files.info_ow_max,
                                    files.info_apps.len());
                                files.draw_info();
                            }
                            }
                        } else if e.detail == 1
                            && ((files.info_paths.len() > 1
                                    && files.info_sel_scrollbar_press(x, y))
                                || (files.info_paths.len() <= 1
                                    && files.info_ow_scrollbar_press(x, y))) {
                            // consumed by the scrollbar
                        } else {
                        let hit = files.info_hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).map(|h| h.action.clone());
                        match hit.as_deref() {
                            Some("info:close") => {
                                let _ = files.conn.unmap_window(iw);
                                let _ = files.conn.flush();
                                println!("FILES_INFO_CLOSED");
                            }
                            Some("info:copy-path") => {
                                let paths: Vec<String> = if files.info_paths.is_empty() {
                                    files.info_path.iter().map(|p| p.to_string_lossy().to_string()).collect()
                                } else {
                                    files.info_paths.iter().map(|p| p.to_string_lossy().to_string()).collect()
                                };
                                if !paths.is_empty() {
                                    files.clip.set_text(&files.conn, &paths.join("\n"));
                                    println!("FILES_COPY_PATH {}", paths.join(" "));
                                    files.set_status(if paths.len() > 1 { "Paths copied" } else { "Path copied" });
                                }
                            }
                            Some(a) if a.starts_with("info:default:") => {
                                if let Ok(n) = a[13..].parse::<usize>() {
                                    if let (Some(app), Some(path)) = (files.info_apps.get(n).cloned(), files.info_path.clone()) {
                                        let mime = mime_of(&path);
                                        let id = if app.id.ends_with(".desktop") { app.id.clone() } else { format!("{}.desktop", app.id) };
                                        match set_default_app(&mime, &id) {
                                            Ok(_) => {
                                                println!("FILES_DEFAULT_APP mime={} app={} id={}", mime, app.name, id);
                                                files.set_status(format!("{} is now the default for {}", app.name, mime));
                                            }
                                            Err(err) => files.set_status(format!("Could not save default: {}", err)),
                                        }
                                        files.draw_info();
                                    }
                                }
                            }
                            _ => {}
                        }
                        }
                    }
                    Event::KeyPress(e) => {
                        if e.detail == 9 {
                            let _ = files.conn.unmap_window(iw);
                            let _ = files.conn.flush();
                            println!("FILES_INFO_CLOSED");
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }
        // Item N5: panel global-menu activation.
        if let Some(action) = markhor_appkit::appmenu::action_for(&files.conn, &files.menubar.clone(), &event) {
            println!("FILES_MENUBAR_ACTION {}", action);
            files.act(&action);
            let _ = files.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == files.win {
                    files.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        files.draw();
                    }
                } else if files.ghost.as_ref().map(|g| g.win == e.window).unwrap_or(false) && e.count == 0 {
                    files.ghost_paint();
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == files.win {
                    // v0.0.59: NW bit-gravity means a shrink sends no
                    // expose; redraw on the size change itself (the
                    // block diff presents only what moved).
                    let resized = files.w != e.width as i32 || files.h != e.height as i32;
                    files.w = e.width as i32;
                    files.h = e.height as i32;
                    if resized {
                        files.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                files.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                // Item I1: right-click context menus.
                if e.detail == 3 {
                    if files.rename.is_some() {
                        files.rename_commit();
                    }
                    files.search_focus = false;
                    let hit = files.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).map(|h| h.action.clone());
                    match hit.as_deref() {
                        Some(a) if a.starts_with("tab:") || a.starts_with("tab-close:") => {
                            let idx: usize = a.rsplit(':').next().and_then(|v| v.parse().ok()).unwrap_or(0);
                            files.open_tab_menu(idx, e.root_x as i32, e.root_y as i32);
                        }
                        Some(a) if a.starts_with("smart:") => {
                            let idx: usize = a[6..].parse().unwrap_or(0);
                            files.open_smart_menu(idx, e.root_x as i32, e.root_y as i32);
                        }
                        Some(a) if a.starts_with("entry:") => {
                            let idx: usize = a[6..].parse().unwrap_or(0);
                            files.open_entry_menu(idx, e.root_x as i32, e.root_y as i32);
                        }
                        Some(a) if a.starts_with("colentry:") => {
                            let idx: usize = a[9..].parse().unwrap_or(0);
                            files.open_entry_menu(idx, e.root_x as i32, e.root_y as i32);
                        }
                        Some(a) if a.starts_with("place:") || a.starts_with("favgo:") || a.starts_with("tagfilter:") => {
                            let a = a.to_string();
                            files.open_sidebar_menu(&a, e.root_x as i32, e.root_y as i32);
                        }
                        _ => files.open_space_menu(e.root_x as i32, e.root_y as i32),
                    }
                    files.draw();
                    let _ = files.conn.flush();
                    continue;
                }
                if e.detail == 2 {
                    // Middle-click: close the tab under the
                    // pointer; anything else is ignored (it
                    // used to fall through to act_at).
                    let hit = files.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).map(|h| h.action.clone());
                    if let Some(a) = hit.as_deref() {
                        if a.starts_with("tab:") || a.starts_with("tab-close:") {
                            let idx: usize = a.rsplit(':').next().and_then(|v| v.parse().ok()).unwrap_or(0);
                            files.close_tab(Some(idx));
                        }
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                if e.detail == 1 {
                    let hit = files.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).map(|h| h.action.clone());
                    // Owner #15: clicking away from the path
                    // field cancels the edit (the click itself
                    // still lands where it was aimed).
                    if files.path_edit.is_some() && hit.as_deref() != Some("path-edit-field") {
                        files.path_edit = None;
                    }
                    // v0.0.97: the Quick Peek scrollbar owns
                    // its gutter before the card's close hit.
                    if files.quicklook.is_some() && files.ql_scrollbar_press(x, y) {
                        let _ = files.conn.flush();
                        continue;
                    }
                    // Overlays (dialog / quick look / progress) own clicks.
                    if files.dialog.is_some() || files.quicklook.is_some() || files.progress.is_some() {
                        if let Some(a) = hit.clone() {
                            files.act(&a);
                        } else if files.quicklook.is_some() {
                            files.quicklook = None;
                            files.draw();
                        }
                        let _ = files.conn.flush();
                        continue;
                    }
                    // v0.0.167: the sidebar scrollbar owns
                    // its gutter before the row hits.
                    if files.sidebar_scrollbar_press(x, y) {
                        let _ = files.conn.flush();
                        continue;
                    }
                    // Scrollbar (v0.0.65): a press on the thumb
                    // starts a drag (grab offset preserved, no
                    // jump; a plain click changes nothing); a
                    // press elsewhere in the track keeps the
                    // scrollbar_click page/position behaviour.
                    // Checked before entry hits: icon cells can
                    // underlap the 8 px strip, and on macOS the
                    // bar owns its strip.
                    if let Some((tx, ty, th, thumb_y, thumb_h)) = files.layout.sb {
                        if files.sb_max > 0 && x >= tx - 4 && x < tx + 12 && y >= ty && y < ty + th {
                            if y >= thumb_y && y < thumb_y + thumb_h {
                                files.sb_drag = Some((y - thumb_y, ty, th, thumb_h));
                                files.last_scroll = std::time::Instant::now();
                                println!("FILES_SB_DRAG_BEGIN scroll={} max={} grab={}", files.scroll, files.sb_max, y - thumb_y);
                            } else {
                                let page = (files.h - 60).max(60);
                                files.scroll_target = markhor_appkit::scrollbar_click_scroll(
                                    y, ty, th, files.scroll_target, files.sb_max, page,
                                    files.theme.metrics.scrollbar_click == "position",
                                );
                                files.last_scroll = std::time::Instant::now();
                                if !files.theme.metrics.smooth_scrolling {
                                    files.scroll = files.scroll_target;
                                }
                                println!("FILES_SB_TRACK scroll_target={} max={}", files.scroll_target, files.sb_max);
                                files.draw();
                            }
                            let _ = files.conn.flush();
                            continue;
                        }
                    }
                    // Entry press: modifier selection + drag
                    // start. Column entries (final column by
                    // index, ancestor columns by path) press
                    // exactly like icon/list entries; only the
                    // plain-click navigation is deferred to
                    // release (pending_click) so press+move can
                    // drag instead of navigating away first.
                    if let Some(a) = hit.clone() {
                        let column = is_column_entry_action(&a);
                        let idx_opt = a.strip_prefix("entry:")
                            .or_else(|| a.strip_prefix("colentry:"))
                            .and_then(|v| v.parse::<usize>().ok());
                        let ancestor_path = a.strip_prefix("colpath:").map(PathBuf::from);
                        if idx_opt.is_some() || ancestor_path.is_some() {
                            if files.rename.is_some() {
                                files.rename_commit();
                            }
                            files.search_focus = false;
                            let state = u16::from(e.state);
                            let cmd = state & 4 != 0 || state & 64 != 0;
                            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
                            let prev_click = files.last_click.0;
                            let prev_pos = (files.last_click.1, files.last_click.2);
                            files.last_click = (now, x, y);
                            let mut pending_single: Option<usize> = None;
                            let paths = if let Some(idx) = idx_opt {
                                if idx >= files.entries.len() {
                                    let _ = files.conn.flush();
                                    continue;
                                }
                                // Owner 1/20: double-click must
                                // ALWAYS open. The old
                                // selection.len()==1 condition
                                // dropped the second click
                                // whenever the item was part of
                                // a multi-selection (first click
                                // keeps the selection for drag,
                                // so the second never opened).
                                // Same item + within the
                                // double-click window + near the
                                // first click position is enough.
                                let (px, py) = prev_pos;
                                let double = !cmd && state & 1 == 0
                                    && prev_click != 0
                                    && now - prev_click < files.theme.metrics.double_click_ms as u64
                                    && files.selected == Some(idx)
                                    && (x - px).abs() <= 24 && (y - py).abs() <= 24;
                                if double {
                                    // Double-click opens (a column
                                    // folder normally navigates on
                                    // the first click's release, so
                                    // this is the file case, plus a
                                    // folder whose first click was
                                    // released outside).
                                    files.last_click = (0, 0, 0);
                                    files.open_entry(idx);
                                    let _ = files.conn.flush();
                                    continue;
                                }
                                // Pressing inside an existing multi-
                                // selection keeps it (for dragging).
                                if !(files.selection.contains(&idx) && files.selection.len() > 1 && !cmd && state & 1 == 0) {
                                    files.click_select(idx, state);
                                } else {
                                    files.selected = Some(idx);
                                    pending_single = Some(idx);
                                }
                                files.selected_paths()
                            } else if let Some(path) = ancestor_path {
                                // Ancestor-column entry: not part
                                // of the current selection (its
                                // indices belong to another
                                // folder), so it drags alone and
                                // modifier presses do not touch
                                // the current selection.
                                if path.exists() { vec![path] } else { Vec::new() }
                            } else {
                                Vec::new()
                            };
                            let pending_click = if column {
                                column_pending_click(&a, state)
                            } else {
                                None
                            };
                            // No new drag while a drop awaits
                            // XdndFinished: the selection payload
                            // still belongs to that drop. Selection
                            // itself works, and a plain column
                            // click still navigates immediately.
                            if files.xdnd_await.is_none() && !paths.is_empty() {
                                files.drag = Some(Drag {
                                    start: (x, y),
                                    cur: (x, y),
                                    active: false,
                                    paths,
                                    target: None,
                                    column,
                                    pending_click,
                                    pending_single,
                                    root_cur: (e.root_x as i32, e.root_y as i32),
                                    grabbed: false,
                                    spring: None,
                                    spring_folder: None,
                                    sprung: false,
                                    source: None,
                                });
                                files.draw();
                            } else if let Some(pending) = pending_click {
                                files.act(&pending);
                            } else {
                                files.draw();
                            }
                            let _ = files.conn.flush();
                            continue;
                        }
                    }
                    if files.rename.is_some() {
                        files.rename_commit();
                        files.draw();
                    }
                    files.search_focus = hit.as_deref() == Some("search");
                    if hit.as_deref() == Some("iconsize-track") {
                        files.dragging_iconsize = true;
                        let track_x = files.w - 150;
                        files.icon_size = (32 + (x - track_x) * 64 / 90).clamp(32, 96);
                        files.draw();
                        let _ = files.conn.flush();
                        continue;
                    }
                    // Rubber band: plain press on empty content.
                    // Ctrl keeps the existing selection as the base.
                    if hit.is_none() && x >= files.sidebar_w + 4
                        && y >= files.content_top() && y < files.h - 36 {
                        let state = u16::from(e.state);
                        let base = if state & (4 | 64) != 0 { files.selection.clone() } else { Default::default() };
                        if state & (4 | 64) == 0 { files.clear_selection(); }
                        files.lasso = Some(((x, y), (x, y), base));
                        files.draw();
                        let _ = files.conn.flush();
                        continue;
                    }
                }
                // Wheel (v0.0.8 scroll tokens): 3 lines per notch,
                // scaled and signed by scroll_speed/direction.
                if e.detail == 4 || e.detail == 5 {
                    if files.quicklook.is_some() {
                        // v0.0.97: wheel over the preview body
                        // scrolls the preview only, 3 lines/
                        // notch via scroll_factor, clamped at
                        // both ends; wheel over the title,
                        // footer or outside the card scrolls
                        // nothing (it used to scroll the grid
                        // behind the card).
                        let (bx, by, bw, _bh) = ql_card(files.w, files.h);
                        let track_h = ql_visible_lines(files.h) * QL_LINE_H;
                        if x >= bx && x < bx + bw && y >= by + 56 && y < by + 56 + track_h {
                            let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                            let delta = (raw * files.theme.metrics.scroll_factor()) as i32;
                            files.ql_scroll = (files.ql_scroll + delta).clamp(0, files.ql_max);
                            files.last_ql_scroll = std::time::Instant::now();
                            println!("FILES_QL_SCROLL offset={} max={}", files.ql_scroll, files.ql_max);
                            files.draw();
                        }
                        let _ = files.conn.flush();
                        continue;
                    }
                    if x < files.sidebar_w {
                        // v0.0.167: wheel over the sidebar
                        // scrolls Pinned..Tags only (3 row
                        // pitches per notch via
                        // scroll_factor, clamped); it used
                        // to scroll the grid behind it. A
                        // modal dialog/progress owns the
                        // window, so nothing scrolls then.
                        if files.dialog.is_none() && files.progress.is_none() {
                            let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                            let pitch = sidebar_pitch(&files.theme.metrics);
                            let delta = (raw * pitch as f64
                                * files.theme.metrics.scroll_factor()) as i32;
                            files.sidebar_scroll_by(delta);
                            files.draw();
                        }
                        let _ = files.conn.flush();
                        continue;
                    }
                    if !files.in_trash && files.view == FilesView::Gallery {
                        if !files.entries.is_empty() {
                            let current = files.selected.filter(|i| *i < files.entries.len()).unwrap_or(0) as i32;
                            // R44: honour scroll direction like
                            // every other surface (Markpad paging
                            // flips; gallery used to go the
                            // opposite way under Natural).
                            let raw_step = if e.detail == 5 { 1 } else { -1 };
                            let step = if files.theme.metrics.scroll_factor() >= 0.0 { raw_step } else { -raw_step };
                            let next = (current + step).clamp(0, files.entries.len() as i32 - 1);
                            // R41: keep selection in step, or
                            // copy/trash acted on the item the
                            // wheel had already moved away from.
                            files.set_single(next as usize);
                            println!("FILES_GALLERY index={}", next);
                        }
                        files.draw();
                        let _ = files.conn.flush();
                        continue;
                    }
                    let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                    let delta = (raw * 26.0 * files.theme.metrics.scroll_factor()) as i32;
                    files.scroll_target = (files.scroll_target + delta).clamp(0, files.sb_max);
                    files.last_scroll = std::time::Instant::now();
                    if !files.theme.metrics.smooth_scrolling {
                        files.scroll = files.scroll_target;
                    }
                    files.draw();
                } else {
                    // Scrollbar presses are handled above
                    // (thumb drag / track click, v0.0.65).
                    files.act_at(x, y);
                }
                if std::env::var("MARKHOR_FILES_DEBUG").is_ok() {
                    let found = files.hits.iter().rev().find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h).map(|h| h.action.clone());
                    eprintln!("[markhor-files] press win={:#x} mine={:#x} at ({}, {}) hit={:?} hits={}", e.event, files.win, x, y, found, files.hits.len());
                }
            }
            Event::MotionNotify(e) => {
                // Round-1: motion with button 1 up means
                // the release landed elsewhere; cancel
                // any armed drag/lasso instead of
                // painting a stuck drag ghost that
                // follows the pointer (screenshot 61).
                if u16::from(e.state) & 256 == 0
                    && (files.drag.is_some() || files.lasso.is_some()
                        || files.dragging_divider || files.dragging_iconsize)
                {
                    files.drag = None;
                    files.lasso = None;
                    files.dragging_divider = false;
                    files.dragging_iconsize = false;
                    files.draw();
                }
                // v0.0.20 cursors (cursor_* tokens): busy while a
                // transfer progress runs, move while dragging
                // files, ew-resize over/while dragging the divider
                // or icon-size slider, I-beam over search/rename.
                {
                    let (mx, my) = (e.event_x as i32, e.event_y as i32);
                    let m = files.theme.metrics.clone();
                    let over_search = files.hits.iter().any(|hh| hh.action == "search" && mx >= hh.x && mx < hh.x + hh.w && my >= hh.y && my < hh.y + hh.h);
                    let name = if files.progress.is_some() {
                        m.cursor_busy.clone()
                    } else if files.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                        m.cursor_drag.clone()
                    } else if files.dragging_divider || files.dragging_iconsize
                        || markhor_appkit::divider_grab(mx, files.sidebar_w, &m)
                    {
                        m.cursor_divider_v.clone()
                    } else if over_search || files.rename.is_some() {
                        m.cursor_text.clone()
                    } else {
                        m.cursor_default.clone()
                    };
                    let theme = files.theme.theme.clone();
                    markhor_appkit::apply_cursor_name(&files.conn, files.win, &name, &theme, &mut files.cursors, &mut files.applied_cursor);
                }
                if files.lasso.is_some() {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let (start, base) = files.lasso.as_ref().map(|(a, _, b)| (*a, b.clone())).unwrap();
                    if let Some((_, cur, _)) = &mut files.lasso { *cur = (x, y); }
                    let rect = lasso_rect(start, (x, y));
                    let mut sel = base;
                    for hh in &files.hits {
                        let idx = hh.action.strip_prefix("entry:")
                            .or_else(|| hh.action.strip_prefix("colentry:"))
                            .and_then(|v| v.parse::<usize>().ok());
                        if let Some(i) = idx {
                            if rects_intersect(rect, (hh.x, hh.y, hh.w, hh.h)) { sel.insert(i); }
                        }
                    }
                    files.selection = sel;
                    files.selected = files.selection.iter().next().copied();
                    files.anchor = files.selected;
                    files.draw();
                } else if files.drag.is_some() {
                    let root_pos = (e.root_x as i32, e.root_y as i32);
                    // Window-local coords from root coords: with
                    // the pointer grabbed, motion is reported
                    // over any window, and the intra-window hit
                    // logic needs true local coordinates (which
                    // may be outside our bounds — then no hit).
                    let (x, y) = files.conn
                        .translate_coordinates(files.root, files.win, root_pos.0 as i16, root_pos.1 as i16)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .map(|r| (r.dst_x as i32, r.dst_y as i32))
                        .unwrap_or((e.event_x as i32, e.event_y as i32));
                    let hit = files.hits.iter().rev()
                        .find(|hh| x >= hh.x && x < hh.x + hh.w && y >= hh.y && y < hh.y + hh.h)
                        .map(|h| (h.x, h.y, h.w, h.h, h.action.clone()));
                    let was_active = files.drag.as_ref().map(|d| d.active).unwrap_or(false);
                    if let Some(d) = &mut files.drag {
                        d.cur = (x, y);
                        d.root_cur = root_pos;
                        if (x - d.start.0).abs() > 6 || (y - d.start.1).abs() > 6 {
                            d.active = true;
                        }
                    }
                    let active = files.drag.as_ref().map(|d| d.active).unwrap_or(false);
                    if active {
                        // Same threshold as icon/list drags: a
                        // column press only becomes a drag after
                        // it, so a plain click still navigates.
                        let target = files.drag_target_at(x, y, hit);
                        if let Some(d) = &mut files.drag {
                            d.target = target;
                        }
                    }
                    if active {
                        let state = u16::from(e.state);
                        if !was_active {
                            files.drag_begin_active(root_pos, state);
                        }
                        files.drag_source_motion(root_pos, state, e.time);
                        if files.drag.as_ref().map(|d| d.source.is_some()).unwrap_or(false) {
                            // Over an external window: no stale
                            // intra-window drop target.
                            if let Some(d) = &mut files.drag {
                                d.target = None;
                            }
                        }
                        // Intra-window copy badge follows Alt.
                        if files.drag.as_ref().map(|d| d.source.is_none()).unwrap_or(false) {
                            let copy = state & 8 != 0;
                            if files.ghost.as_ref().map(|g| g.copy != copy).unwrap_or(false) {
                                if let Some(g) = &mut files.ghost {
                                    g.copy = copy;
                                }
                                files.ghost_paint();
                            }
                        }
                        files.draw();
                    }
                } else if let Some((grab, ty, th, thumb_h, max_off)) = files.ql_sb_drag {
                    // v0.0.97 Quick Peek thumb drag: 1:1
                    // along the travel, grab offset preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != files.ql_scroll {
                        files.ql_scroll = next;
                        files.last_ql_scroll = std::time::Instant::now();
                        println!("FILES_QL_SB_DRAG offset={} max={}", next, max_off);
                        files.draw();
                    }
                } else if let Some((grab, ty, th, thumb_h, max_off)) = files.side_sb_drag {
                    // v0.0.167 sidebar thumb drag: 1:1
                    // along the travel, grab offset preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != files.side_scroll {
                        files.side_scroll = next;
                        files.last_side_scroll = std::time::Instant::now();
                        println!("FILES_SIDE_SB_DRAG offset={} max={}", next, max_off);
                        files.draw();
                    }
                } else if let Some((grab, ty, th, thumb_h)) = files.sb_drag {
                    // Scrollbar thumb drag (v0.0.65): scroll and
                    // target move together so the thumb tracks
                    // the pointer 1:1 — smooth-scrolling easing
                    // is for wheel steps, not a held thumb.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, files.sb_max,
                    );
                    if next != files.scroll {
                        files.scroll = next;
                        files.scroll_target = next;
                        files.last_scroll = std::time::Instant::now();
                        println!("FILES_SB_DRAG scroll={} max={}", next, files.sb_max);
                        files.draw();
                    }
                } else if files.dragging_iconsize {
                    let track_x = files.w - 150;
                    files.icon_size = (32 + (e.event_x as i32 - track_x) * 64 / 90).clamp(32, 96);
                    files.draw();
                } else if files.dragging_divider {
                    files.sidebar_w = (e.event_x as i32).clamp(files.theme.metrics.sidebar_min_width, files.theme.metrics.sidebar_max_width);
                    files.draw();
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && files.lasso.take().is_some() {
                    println!("FILES_LASSO selected={}", files.selection.len());
                    files.draw();
                    let _ = files.conn.flush();
                    continue;
                }
                // Cross-window release: an external XDND target
                // under the pointer owns the drop; only when
                // there is none does the intra-window logic run.
                let external = e.detail == 1
                    && files.drag.as_ref().map(|d| d.active).unwrap_or(false)
                    && files.drag_drop_external(
                        (e.root_x as i32, e.root_y as i32),
                        u16::from(e.state),
                        e.time,
                    );
                if !external {
                    if let Some(d) = files.drag.take() {
                    if d.active {
                        files.drag_end_common(d.grabbed);
                        let copy = intra_drop_copy(u16::from(e.state)); // Alt/Option = copy
                        // Released outside our window (over a
                        // non-aware window): never act on a
                        // stale intra-window target.
                        let (lx, ly) = files.conn
                            .translate_coordinates(files.root, files.win, e.root_x, e.root_y)
                            .ok()
                            .and_then(|c| c.reply().ok())
                            .map(|r| (r.dst_x as i32, r.dst_y as i32))
                            .unwrap_or((e.event_x as i32, e.event_y as i32));
                        let inside = lx >= 0 && ly >= 0 && lx < files.w && ly < files.h;
                        let target_action = if inside { d.target.map(|t| t.4) } else { None };
                        match target_action.as_deref() {
                            Some(a) if a.starts_with("tab:") => {
                                if let Some(idx) = a[4..].parse::<usize>().ok() {
                                    files.drop_on_tab(idx, d.paths.clone(), copy);
                                }
                            }
                            Some(a) if a.starts_with("entry:") => {
                                if let Some(idx) = a[6..].parse::<usize>().ok() {
                                    if let Some(entry) = files.entries.get(idx).cloned() {
                                        if entry.is_dir && !d.paths.contains(&entry.path) {
                                            println!("FILES_DROP copy={} into={} items={}", copy, entry.path.to_string_lossy(), d.paths.len());
                                            files.transfer_into(!copy, d.paths.clone(), entry.path.clone());
                                        }
                                    }
                                }
                            }
                            Some(a) if is_column_entry_action(a) => {
                                // Folder entry in any column.
                                if let Some(path) = column_folder_target(a, &files.entries) {
                                    if !d.paths.contains(&path) {
                                        println!("FILES_DROP copy={} into={} items={}", copy, path.to_string_lossy(), d.paths.len());
                                        files.transfer_into(!copy, d.paths.clone(), path);
                                    }
                                }
                            }
                            Some(a) if a.starts_with("colcurrent:") => {
                                // Content area of a column drag
                                // from outside the current folder.
                                let path = files.dir.clone();
                                if path.is_dir() && !d.paths.contains(&path) {
                                    println!("FILES_DROP copy={} into={} items={}", copy, path.to_string_lossy(), d.paths.len());
                                    files.transfer_into(!copy, d.paths.clone(), path);
                                }
                            }
                            Some(a) if a.starts_with("place:") => {
                                let label = &a[6..];
                                if label == TRASH_PLACE {
                                    if !files.in_trash {
                                        // The drag's own paths: an
                                        // ancestor-column drag is
                                        // not the current selection.
                                        files.trash_paths(d.paths.clone());
                                    }
                                } else if let Some((_, path)) = files.places().into_iter().find(|(l, _)| l == label) {
                                    if path.is_dir() {
                                        println!("FILES_DROP copy={} into={} items={}", copy, path.to_string_lossy(), d.paths.len());
                                        files.transfer_into(!copy, d.paths.clone(), path);
                                    }
                                }
                            }
                            Some(a) if a.starts_with("favgo:") => {
                                let path = PathBuf::from(&a[6..]);
                                if path.is_dir() {
                                    println!("FILES_DROP copy={} into={} items={}", copy, path.to_string_lossy(), d.paths.len());
                                    files.transfer_into(!copy, d.paths.clone(), path);
                                }
                            }
                            _ => {}
                        }
                        files.draw();
                    } else if e.detail == 1 {
                        // Plain column click: the press never
                        // became a drag, so run the deferred
                        // click (navigate into a folder, select
                        // a file) — only if released inside.
                        if d.pending_click.is_none() {
                            if let Some(idx) = d.pending_single {
                                files.set_single(idx);
                                files.draw();
                            }
                        }
                        if let Some(pending) = d.pending_click {
                            let (lx, ly) = files.conn
                                .translate_coordinates(files.root, files.win, e.root_x, e.root_y)
                                .ok()
                                .and_then(|c| c.reply().ok())
                                .map(|r| (r.dst_x as i32, r.dst_y as i32))
                                .unwrap_or((e.event_x as i32, e.event_y as i32));
                            if lx >= 0 && ly >= 0 && lx < files.w && ly < files.h {
                                // Stamp from release so a fast
                                // second press still counts as a
                                // double-click on the file this
                                // click just selected.
                                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
                                files.last_click = (now, lx, ly);
                                files.act(&pending);
                            }
                        }
                    }
                    }
                }
                if e.detail == 1 && files.sb_drag.take().is_some() {
                    println!("FILES_SB_DRAG_END scroll={} max={}", files.scroll, files.sb_max);
                    files.draw();
                }
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = files.side_sb_drag.take() {
                        files.last_side_scroll = std::time::Instant::now();
                        println!("FILES_SIDE_SB_DRAG_END offset={} max={}", files.side_scroll, max_off);
                        files.draw();
                    }
                }
                if e.detail == 1 && files.ql_sb_drag.take().is_some() {
                    println!("FILES_QL_SB_DRAG_END offset={} max={}", files.ql_scroll, files.ql_max);
                    files.draw();
                }
                if files.dragging_iconsize {
                    files.dragging_iconsize = false;
                    files.save_ui();
                    println!("FILES_ICONSIZE {}", files.icon_size);
                }
                if files.dragging_divider {
                    files.dragging_divider = false;
                    files.save_ui();
                    println!("FILES_DIVIDER width={}", files.sidebar_w);
                }
            }
            Event::KeyPress(e) => {
                let state = u16::from(e.state);
                let cmd = state & 4 != 0 || state & 64 != 0; // Ctrl or Super (Cmd)
                let shift = state & 1 != 0;
                let alt = state & 8 != 0;
                // Mid-drag keys own the keyboard (grabbed):
                // Esc cancels the drag, modifier presses
                // re-propose copy/move live.
                if files.drag.as_ref().map(|d| d.active).unwrap_or(false) {
                    if e.detail == 9 {
                        files.drag_cancel();
                    } else if matches!(e.detail, 37 | 64 | 105 | 108 | 133 | 134) {
                        files.drag_modifier_update(e.time);
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                // Dialog prompt editing owns keys.
                if files.dialog.is_some() {
                    match &mut files.dialog {
                        Some(Dialog::Prompt { edit, .. }) => {
                            match markhor_appkit::decode_key(e.detail, state) {
                                Some(markhor_appkit::Key::Escape) => {
                                    files.dialog = None;
                                    println!("FILES_CONFIRM_NO");
                                }
                                Some(markhor_appkit::Key::Enter) => files.dialog_submit(),
                                Some(k) => {
                                    if cmd {
                                        if let markhor_appkit::Key::Char(c) = k {
                                            match c.to_ascii_lowercase() {
                                                'a' => edit.select_all(),
                                                'v' => {
                                                    if let Some(text) = files.clip.get_text(&files.conn) {
                                                        edit.insert_text(&text);
                                                    }
                                                }
                                                _ => {}
                                            }
                                        }
                                    } else {
                                        edit.handle_key(&k);
                                    }
                                }
                                None => {}
                            }
                        }
                        Some(Dialog::Smart { fields, focus, .. }) => {
                            match markhor_appkit::decode_key(e.detail, state) {
                                Some(markhor_appkit::Key::Escape) => {
                                    files.dialog = None;
                                    println!("FILES_CONFIRM_NO");
                                }
                                Some(markhor_appkit::Key::Enter) => files.dialog_submit(),
                                Some(markhor_appkit::Key::Tab) => {
                                    let n = fields.len();
                                    *focus = if shift { (*focus + n - 1) % n } else { (*focus + 1) % n };
                                    if let Some(f) = fields.get_mut(*focus) {
                                        f.select_all();
                                    }
                                }
                                Some(k) => {
                                    if cmd {
                                        if let markhor_appkit::Key::Char(c) = k {
                                            match c.to_ascii_lowercase() {
                                                'a' => {
                                                    if let Some(f) = fields.get_mut(*focus) {
                                                        f.select_all();
                                                    }
                                                }
                                                'v' => {
                                                    if let Some(text) = files.clip.get_text(&files.conn) {
                                                        if let Some(f) = fields.get_mut(*focus) {
                                                            f.insert_text(&text);
                                                        }
                                                    }
                                                }
                                                _ => {}
                                            }
                                        }
                                    } else if let Some(f) = fields.get_mut(*focus) {
                                        f.handle_key(&k);
                                    }
                                }
                                None => {}
                            }
                        }
                        Some(Dialog::Confirm { .. }) | Some(Dialog::Info { .. }) => match e.detail {
                            9 => {
                                files.dialog = None;
                                println!("FILES_CONFIRM_NO");
                            }
                            36 => files.dialog_submit(),
                            _ => {}
                        },
                        None => {}
                    }
                    files.draw();
                    let _ = files.conn.flush();
                    continue;
                }
                // Owner #15: path-bar editing owns keys.
                if files.path_edit.is_some() {
                    match markhor_appkit::decode_key(e.detail, state) {
                        Some(markhor_appkit::Key::Escape) => files.path_edit_cancel(),
                        Some(markhor_appkit::Key::Enter) => files.path_edit_commit(),
                        Some(markhor_appkit::Key::Tab) => files.path_edit_complete(),
                        Some(k) => {
                            if cmd {
                                if let markhor_appkit::Key::Char(c) = k {
                                    match c.to_ascii_lowercase() {
                                        'a' => {
                                            if let Some(pe) = &mut files.path_edit {
                                                pe.cursor = pe.text.len();
                                                pe.select_all = true;
                                            }
                                        }
                                        'u' => {
                                            if let Some(pe) = &mut files.path_edit {
                                                pe.text.clear();
                                                pe.cursor = 0;
                                                pe.error = None;
                                                pe.completions = 0;
                                            }
                                        }
                                        'w' => {
                                            if let Some(pe) = &mut files.path_edit {
                                                // Delete last path component.
                                                let upto = pe.text[..pe.cursor].trim_end_matches('/');
                                                let cut = upto.rfind('/').map(|i| i + 1).unwrap_or(0);
                                                pe.text.replace_range(cut..pe.cursor, "");
                                                pe.cursor = cut;
                                                pe.error = None;
                                                pe.completions = 0;
                                            }
                                        }
                                        'v' => {
                                            if let Some(text) = files.clip.get_text(&files.conn) {
                                                if let Some(pe) = &mut files.path_edit {
                                                    let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
                                                    pe.text.insert_str(pe.cursor, &clean);
                                                    pe.cursor += clean.len();
                                                    pe.error = None;
                                                    pe.completions = 0;
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            } else if let Some(pe) = &mut files.path_edit {
                                if pe.select_all {
                                    pe.select_all = false;
                                    match &k {
                                        markhor_appkit::Key::Char(c) => {
                                            pe.text = c.to_string();
                                            pe.cursor = pe.text.len();
                                            pe.error = None;
                                            pe.completions = 0;
                                            files.draw();
                                            let _ = files.conn.flush();
                                            continue;
                                        }
                                        markhor_appkit::Key::Backspace | markhor_appkit::Key::Delete => {
                                            pe.text.clear();
                                            pe.cursor = 0;
                                            pe.error = None;
                                            files.draw();
                                            let _ = files.conn.flush();
                                            continue;
                                        }
                                        markhor_appkit::Key::Left | markhor_appkit::Key::Home => {
                                            pe.cursor = 0;
                                            files.draw();
                                            let _ = files.conn.flush();
                                            continue;
                                        }
                                        _ => {}
                                    }
                                }
                                let mut text = std::mem::take(&mut pe.text);
                                let mut cursor = pe.cursor;
                                let changed = markhor_appkit::edit_line(&mut text, &mut cursor, &k);
                                pe.text = text;
                                pe.cursor = cursor;
                                if changed {
                                    pe.error = None;
                                    pe.completions = 0;
                                }
                            }
                            files.draw();
                        }
                        None => {}
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                // Quick Peek browsing.
                if files.quicklook.is_some() {
                    match e.detail {
                        9 | 65 => {
                            files.quicklook = None;
                            files.draw();
                        }
                        113 | 111 => {
                            if let Some(q) = files.quicklook {
                                if q > 0 {
                                    files.quick_look(q - 1);
                                }
                            }
                        }
                        114 | 116 => {
                            if let Some(q) = files.quicklook {
                                if q + 1 < files.entries.len() {
                                    files.quick_look(q + 1);
                                }
                            }
                        }
                        // v0.0.97: PageUp/PageDown/Home/End
                        // scroll the preview (arrows keep
                        // browsing files).
                        112 | 117 | 110 | 115 => {
                            let page = ql_visible_lines(files.h);
                            files.ql_scroll = match e.detail {
                                112 => (files.ql_scroll - page).max(0),
                                117 => (files.ql_scroll + page).min(files.ql_max),
                                110 => 0,
                                _ => files.ql_max,
                            };
                            files.last_ql_scroll = std::time::Instant::now();
                            println!("FILES_QL_SCROLL offset={} max={}", files.ql_scroll, files.ql_max);
                            files.draw();
                        }
                        _ => {}
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                if files.rename.is_some() {
                    match markhor_appkit::decode_key(e.detail, state) {
                        Some(markhor_appkit::Key::Escape) => {
                            files.rename = None;
                            files.draw();
                        }
                        Some(markhor_appkit::Key::Enter) => {
                            files.rename_commit();
                            files.draw();
                        }
                        Some(k) => {
                            if cmd {
                                if let markhor_appkit::Key::Char(c) = k {
                                    match c.to_ascii_lowercase() {
                                        'a' => {
                                            if let Some((_, edit)) = &mut files.rename {
                                                edit.select_all();
                                            }
                                        }
                                        'c' => {
                                            if let Some((_, edit)) = &files.rename {
                                                let text = edit.selected_text();
                                                if !text.is_empty() {
                                                    files.clip.set_text(&files.conn, &text);
                                                }
                                            }
                                        }
                                        'v' => {
                                            if let Some(text) = files.clip.get_text(&files.conn) {
                                                if let Some((_, edit)) = &mut files.rename {
                                                    edit.insert_text(&text);
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            } else if let Some((_, edit)) = &mut files.rename {
                                edit.handle_key(&k);
                            }
                            files.draw();
                        }
                        None => {}
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                // Ctrl+Tab / Ctrl+Shift+Tab: cycle folder tabs.
                // Plain Tab (no Ctrl) keeps the v0.0.20 control
                // traversal below; Super+Tab is left alone.
                if e.detail == 23 && state & 4 != 0 {
                    files.cycle_tab(if shift { -1 } else { 1 });
                    let _ = files.conn.flush();
                    continue;
                }
                // v0.0.20 Tab traversal over sidebar/toolbar/search
                // controls (entries excluded: Minder arrows +
                // Enter-rename + Space-QuickPeek stay as they are).
                if e.detail == 23 && !cmd {
                    let mut order: Vec<String> = Vec::new();
                    for hh in &files.hits {
                        if !hh.action.starts_with("entry:") && !order.contains(&hh.action) {
                            order.push(hh.action.clone());
                        }
                    }
                    if !order.is_empty() {
                        let cur = files.focused.as_ref().and_then(|f| order.iter().position(|a| a == f));
                        let next = match cur {
                            None => if shift { order.len() - 1 } else { 0 },
                            Some(i) => if shift { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() },
                        };
                        let action = order[next].clone();
                        println!("FOCUS app=files action={}", action);
                        files.focused = Some(action.clone());
                        files.search_focus = action == "search";
                        files.draw();
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                if (e.detail == 36 || e.detail == 65) && !cmd
                    && files.focused.as_deref().map(|a| a != "search").unwrap_or(false)
                    && !files.search_focus
                {
                    let action = files.focused.clone().unwrap();
                    println!("CONTROL_ACTIVATE app=files action={}", action);
                    files.act(&action);
                    let _ = files.conn.flush();
                    continue;
                }
                if files.search_focus && cmd {
                    // Ctrl+A selects the SEARCH text (was: entries,
                    // then Backspace deleted one char).
                    if let Some(markhor_appkit::Key::Char(c)) = markhor_appkit::decode_key(e.detail, state) {
                        if c.to_ascii_lowercase() == 'a' {
                            files.search_all_selected = true;
                            files.search_cursor = files.search_text.len();
                            files.draw();
                            let _ = files.conn.flush();
                            continue;
                        }
                    }
                }
                if files.search_focus && !cmd {
                    if files.search_all_selected {
                        files.search_all_selected = false;
                        match markhor_appkit::decode_key(e.detail, state) {
                            Some(markhor_appkit::Key::Backspace) | Some(markhor_appkit::Key::Delete) => {
                                files.search_text.clear(); files.search_cursor = 0;
                                files.smart_active = None; files.refresh(); files.draw();
                                let _ = files.conn.flush(); continue;
                            }
                            Some(markhor_appkit::Key::Char(_)) => {
                                files.search_text.clear(); files.search_cursor = 0;
                            }
                            _ => {}
                        }
                    }
                    match markhor_appkit::decode_key(e.detail, state) {
                        Some(markhor_appkit::Key::Escape) => {
                            files.search_focus = false;
                            files.search_text.clear();
                            files.search_cursor = 0;
                            files.smart_active = None;
                            files.refresh();
                            files.draw();
                        }
                        Some(markhor_appkit::Key::Enter) => {
                            files.search_focus = false;
                            files.draw();
                        }
                        Some(k) => {
                            let mut text = std::mem::take(&mut files.search_text);
                            let mut cursor = files.search_cursor;
                            let changed = markhor_appkit::edit_line(&mut text, &mut cursor, &k);
                            files.search_text = text;
                            files.search_cursor = cursor;
                            if changed {
                                files.smart_active = None;
                                files.refresh();
                            }
                            files.draw();
                        }
                        None => {}
                    }
                    let _ = files.conn.flush();
                    continue;
                }
                // Cmd/Ctrl shortcuts (macOS Cmd = Super, Ctrl also accepted).
                if cmd {
                    if e.detail == 111 { // Ctrl+Up: enclosing folder
                        files.act("parent");
                        let _ = files.conn.flush(); continue;
                    }
                    if e.detail == 60 && shift { // Ctrl+Shift+.
                        files.act("toggle-hidden");
                        let _ = files.conn.flush(); continue;
                    }
                    if let Some(markhor_appkit::Key::Char(c)) = markhor_appkit::decode_key(e.detail, state) {
                        let c = c.to_ascii_lowercase();
                        match c {
                            't' if !shift => files.new_tab(),
                            'w' if !shift => files.close_tab(None),
                            'a' => files.select_all(),
                            'h' => files.act("toggle-hidden"),
                            'c' if alt => files.copy_path_selected(),
                            'c' => files.clip_selection(false),
                            'x' => files.clip_selection(true),
                            'v' => {
                                if !files.in_trash {
                                    // Ctrl+V pastes into the folder
                                    // being viewed (Finder/Xfce
                                    // semantics). The old "into the
                                    // selected folder" rule made
                                    // copy-then-paste of a folder
                                    // paste it into itself and
                                    // silently do nothing (round-2
                                    // E2E); explicit Paste Into
                                    // stays on the context menu.
                                    files.paste_here();
                                }
                            }
                            'i' => {
                                if let Some(i) = files.selected {
                                    files.open_info(i);
                                }
                            }
                            'd' => files.duplicate_selected(),
                            'o' => files.act("menu:open"),
                            'z' => files.do_undo(),
                            's' if shift => files.smart_save_current(),
                            'l' if !shift => files.path_edit_begin(None),
                            'f' => {
                                files.search_focus = true;
                                println!("FILES_SEARCH_FOCUS");
                                files.draw();
                            }
                            'n' if shift => files.act("new-folder"),
                            'g' if shift => files.path_edit_begin(Some("~/".into())),
                            'k' => files.prompt(PromptKind::Connect, "smb://"),
                            '1' => files.act("view:icon"),
                            '2' => files.act("view:list"),
                            '3' => files.act("view:column"),
                            '4' => files.act("view:gallery"),
                            '[' => files.go_back(),
                            ']' => files.go_forward(),
                            _ => {}
                        }
                        let _ = files.conn.flush();
                        continue;
                    }
                    // Shift+Cmd+Delete: empty trash (with confirm).
                    if e.detail == 119 && shift {
                        files.act("empty-trash");
                        let _ = files.conn.flush();
                        continue;
                    }
                    if e.detail == 22 && shift {
                        files.act("empty-trash");
                        let _ = files.conn.flush();
                        continue;
                    }
                }
                // Owner #15: typing '/' (or '~') starts path
                // editing, GTK-style.
                if !cmd && !files.search_focus {
                    if let Some(markhor_appkit::Key::Char(c @ ('/' | '~'))) =
                        markhor_appkit::decode_key(e.detail, state)
                    {
                        files.path_edit_begin(Some(c.to_string()));
                        let _ = files.conn.flush();
                        continue;
                    }
                }
                match e.detail {
                    112 | 117 => {
                        // v0.0.167: PageUp/PageDown scroll
                        // the sidebar by one viewport.
                        // Up/Down/Home/End keep their
                        // Minder grid-selection meaning;
                        // dialog/Quick Peek/rename/search
                        // own keys before this match.
                        let m = files.theme.metrics.clone();
                        let g = sidebar_geom(
                            files.sidebar_w, files.h,
                            files.sidebar_counts(), files.side_scroll, &m);
                        files.sidebar_scroll_by(
                            if e.detail == 117 { g.page } else { -g.page });
                        files.draw();
                    }
                    68 => {
                        // F2 rename
                        if let Some(i) = files.selected {
                            if !files.in_trash {
                                files.rename_begin(i);
                                files.draw();
                            }
                        }
                    }
                    65 => {
                        // Space Quick Peek
                        if let Some(i) = files.selected {
                            files.quick_look(i);
                        }
                    }
                    36 => {
                        // Enter = rename (macOS); Cmd+O opens.
                        if let Some(i) = files.selected {
                            if !files.in_trash {
                                files.rename_begin(i);
                                files.draw();
                            }
                        }
                    }
                    9 => {
                        // Esc clears search, then tag filter, then selection.
                        if !files.search_text.is_empty() {
                            files.search_text.clear();
                            files.search_cursor = 0;
                            files.search_focus = false;
                            files.smart_active = None;
                            files.refresh();
                        } else if files.tag_filter.is_some() {
                            files.tag_filter = None;
                            files.refresh();
                        } else {
                            files.clear_selection();
                        }
                        files.draw();
                    }
                    119 | 22 => {
                        // Delete / Backspace: trash (or Put Back undo in Trash via Cmd+Z)
                        if files.in_trash {
                            // Delete in Trash deletes (with confirm);
                            // Put Back is its own button/menu item.
                            if !files.selected_paths().is_empty() {
                                files.files_menu_action("ctx:delete-now");
                            }
                        } else {
                            files.act("trash-selected");
                        }
                    }
                    113 => {
                        // Left
                        if files.view == FilesView::Column && !files.in_trash {
                            files.act("parent");
                        } else {
                            files.move_selection(-1);
                        }
                    }
                    114 => {
                        // Right
                        if files.view == FilesView::Column && !files.in_trash {
                            if let Some(i) = files.selected {
                                if files.entries.get(i).map(|en| en.is_dir).unwrap_or(false) {
                                    files.open_entry(i);
                                }
                            } else if !files.entries.is_empty() {
                                files.set_single(0);
                                files.draw();
                            }
                        } else {
                            files.move_selection(1);
                        }
                    }
                    111 => {
                        // Up
                        let delta = if files.view == FilesView::Icon { -files.grid_cols() } else { -1 };
                        files.move_selection(delta);
                    }
                    116 => {
                        // Down
                        let delta = if files.view == FilesView::Icon { files.grid_cols() } else { 1 };
                        files.move_selection(delta);
                    }
                    110 => {
                        if !files.entries.is_empty() {
                            files.set_single(0);
                            files.draw();
                        }
                    }
                    115 => {
                        if !files.entries.is_empty() {
                            files.set_single(files.entries.len() - 1);
                            files.draw();
                        }
                    }
                    _ => {}
                }
            }
            Event::KeyRelease(e) => {
                // Modifier released mid-drag: re-propose.
                if files.drag.as_ref().map(|d| d.active).unwrap_or(false)
                    && matches!(e.detail, 37 | 64 | 105 | 108 | 133 | 134)
                {
                    files.drag_modifier_update(e.time);
                }
            }
            _ => {}
        }
        let _ = files.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r135_natural_name_sort() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("file2", "file10"), Less);
        assert_eq!(natural_cmp("file10", "file2"), Greater);
        assert_eq!(natural_cmp("a01b2", "a1b10"), Less);
        assert_eq!(natural_cmp("img_2026_9", "img_2026_10"), Less);
        assert_eq!(natural_cmp("same", "same"), Equal);
        let mut names = vec!["file10", "file1", "file2", "file20"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["file1", "file2", "file10", "file20"]);
    }

    #[test]
    fn r14_trash_codec_unique_and_move() {
        // Percent codec round-trips spaces/%/newline and
        // decodes other desktops' %20 form.
        let p = PathBuf::from("/home/alex/My Docs/100% sure\n.txt");
        let enc = trash_path_encode(&p);
        assert_eq!(enc, "/home/alex/My%20Docs/100%25%20sure%0A.txt");
        assert_eq!(trash_path_decode(&enc), p);
        assert_eq!(trash_path_decode("/home/alex/a%20b.txt"),
                   PathBuf::from("/home/alex/a b.txt"));
        // A dangling symlink owns its name for unique_name.
        let dir = std::env::temp_dir().join(format!("markhor-r14-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/nonexistent-target", dir.join("x.txt")).unwrap();
        assert_eq!(unique_name(&dir, "x.txt"), "x copy.txt");
        assert_eq!(unique_name(&dir, "y.txt"), "y.txt");
        // move_path: plain move, and copy-fallback shape
        // (dst parent on another fs is exercised live; here
        // the rename path + source removal).
        std::fs::write(dir.join("a.txt"), b"hello").unwrap();
        move_path(&dir.join("a.txt"), &dir.join("b.txt")).unwrap();
        assert!(!dir.join("a.txt").exists());
        assert_eq!(std::fs::read(dir.join("b.txt")).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn info_header_never_exceeds_window() {
        // 440-wide info window, multi line at x=100,
        // spacing_lg=16 right margin.
        let max_w = info_header_max_w(440, 100.0, 16);
        assert_eq!(max_w, 324.0);
        // Short line (few kinds): paints unchanged.
        assert_eq!(120.0f64.min(max_w), 120.0);
        // Any kinds-list length: the shown width is
        // clamped inside the window, margin intact.
        for kinds in 1..=200usize {
            let line_w = kinds as f64 * 90.0;
            let shown = line_w.min(max_w);
            assert!(100.0 + shown <= 440.0 - 16.0, "kinds={kinds}");
        }
        // Degenerate margins never go negative.
        assert_eq!(info_header_max_w(440, 100.0, 9999), 0.0);
        // v0.0.111 single-item kind line at x=84: the
        // long ODF-presentation kind ellipsises inside
        // the same margin; a short kind is unchanged.
        let kind_max = info_header_max_w(440, 84.0, 16);
        assert_eq!(kind_max, 340.0);
        assert_eq!(90.0f64.min(kind_max), 90.0);
        for chars in 1..=300usize {
            let line_w = chars as f64 * 6.0;
            assert!(84.0 + line_w.min(kind_max) <= 440.0 - 16.0, "chars={chars}");
        }
        // v0.0.112 Open With app-name row at x=136 in
        // the 300-wide row ending at 420: a long
        // .desktop Name (\u{2713} prefix included in the
        // measured label) ellipsises inside the row
        // with the spacing_lg margin; a short name is
        // unchanged.
        let ow_max = info_header_max_w(420, 136.0, 16);
        assert_eq!(ow_max, 268.0);
        assert_eq!(24.0f64.min(ow_max), 24.0);
        for chars in 1..=300usize {
            let line_w = chars as f64 * 6.0;
            assert!(136.0 + line_w.min(ow_max) <= 420.0 - 16.0, "chars={chars}");
            assert!(136.0 + line_w.min(ow_max) <= 440.0 - 16.0, "chars={chars}");
        }
    }

    #[test]
    fn aggregate_info_multi_selection() {
        let item = |kind: &str, size: u64, created: i64, modified: i64, parent: &str| InfoItem {
            kind: kind.into(),
            size,
            created,
            modified,
            parent: parent.into(),
        };
        // Mixed kinds, shared parent: counted summary, total
        // size, date ranges.
        let agg = aggregate_info(&[
            item("Folder", 1000, 100, 300, "/home/u/Docs"),
            item("Folder", 2000, 50, 400, "/home/u/Docs"),
            item("PNG file", 500, 200, 250, "/home/u/Docs"),
        ]);
        assert_eq!(agg.count, 3);
        assert_eq!(agg.total_size, 3500);
        assert_eq!(agg.kinds, "2 Folders, 1 PNG file");
        assert_eq!(agg.location, "/home/u/Docs");
        assert_eq!(agg.created, (50, 200));
        assert_eq!(agg.modified, (250, 400));
        // Common kind + differing parents.
        let agg = aggregate_info(&[
            item("TXT file", 10, 0, 10, "/a"),
            item("TXT file", 20, 0, 20, "/b"),
        ]);
        assert_eq!(agg.kinds, "2 TXT files");
        assert_eq!(agg.location, "Multiple locations");
        assert_eq!(agg.created, (0, 0));
        assert_eq!(agg.total_size, 30);
    }

    #[test]
    fn archive_detection_and_stem() {
        assert!(is_archive(Path::new("x.zip")));
        assert!(is_archive(Path::new("x.tar.gz")));
        assert!(is_archive(Path::new("x.tar.xz")));
        assert!(!is_archive(Path::new("x.txt")));
        assert_eq!(archive_stem("a.b.tar.gz"), "a.b");
        assert_eq!(archive_stem("a.zip"), "a");
    }

    #[test]
    fn expand_home_tilde() {
        assert_eq!(expand_home("~/Documents"), home().join("Documents"));
        assert_eq!(expand_home("/etc"), PathBuf::from("/etc"));
    }

    #[test]
    fn column_click_pending_only_for_plain_clicks() {
        // Plain (and Alt, the copy-drag modifier) clicks keep
        // their deferred navigation; Cmd/Ctrl/Super and Shift
        // are selection-only.
        assert_eq!(column_pending_click("colentry:2", 0).as_deref(), Some("colentry:2"));
        assert_eq!(column_pending_click("colpath:/tmp", 8).as_deref(), Some("colpath:/tmp"));
        assert_eq!(column_pending_click("colentry:2", 4), None);
        assert_eq!(column_pending_click("colentry:2", 64), None);
        assert_eq!(column_pending_click("colentry:2", 1), None);
        assert!(is_column_entry_action("colentry:0"));
        assert!(is_column_entry_action("colpath:/tmp"));
        assert!(!is_column_entry_action("entry:0"));
        assert!(!is_column_entry_action("crumb:/tmp"));
    }

    #[test]
    fn column_folder_target_resolves_both_column_kinds() {
        let dir = std::env::temp_dir().join(format!("markhor-files-col-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let entries = vec![
            Entry { name: "sub".into(), path: dir.clone(), is_dir: true, size: 0, mtime: 0 },
            Entry { name: "a.txt".into(), path: file.clone(), is_dir: false, size: 0, mtime: 0 },
        ];
        assert_eq!(column_folder_target("colentry:0", &entries), Some(dir.clone()));
        assert_eq!(column_folder_target("colentry:1", &entries), None);
        assert_eq!(column_folder_target("colentry:9", &entries), None);
        assert_eq!(
            column_folder_target(&format!("colpath:{}", dir.to_string_lossy()), &entries),
            Some(dir.clone())
        );
        assert_eq!(
            column_folder_target(&format!("colpath:{}", file.to_string_lossy()), &entries),
            None
        );
        assert_eq!(column_folder_target("entry:0", &entries), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tab(dir: &str) -> TabState {
        TabState::new(PathBuf::from(dir), FilesView::Icon, SortKey::Name, true, None)
    }

    #[test]
    fn tabset_insert_switch_cycle() {
        let mut ts = TabSet::new(tab("/a"));
        assert_eq!(ts.insert_after_active(tab("/b")), 1);
        assert_eq!(ts.active, 1);
        assert_eq!(ts.insert_after_active(tab("/c")), 2);
        // Inserting from the middle goes after the active tab.
        assert!(ts.switch(0));
        assert_eq!(ts.insert_after_active(tab("/d")), 1);
        let dirs: Vec<String> = ts.tabs.iter().map(|t| t.dir.to_string_lossy().to_string()).collect();
        assert_eq!(dirs, vec!["/a", "/d", "/b", "/c"]);
        // Switch is a no-op on the active / out-of-range tab.
        assert!(!ts.switch(1));
        assert!(!ts.switch(99));
        // Cycle wraps both ways.
        assert_eq!(ts.cycle_target(1), 2);
        assert_eq!(ts.cycle_target(-1), 0);
        assert!(ts.switch(3));
        assert_eq!(ts.cycle_target(1), 0);
        assert!(ts.switch(0));
        assert_eq!(ts.cycle_target(-1), 3);
    }

    #[test]
    fn tabset_close_keeps_active_sane() {
        let mut ts = TabSet::new(tab("/a"));
        // Last tab never closes.
        assert_eq!(ts.close(0), None);
        assert_eq!(ts.tabs.len(), 1);
        ts.insert_after_active(tab("/b"));
        ts.insert_after_active(tab("/c"));
        // Closing an inactive tab before the active one shifts it.
        assert_eq!(ts.close(0), Some(1));
        assert_eq!(ts.active_state().dir, PathBuf::from("/c"));
        // Closing the active (last) tab lands on the new last.
        assert_eq!(ts.close(1), Some(0));
        assert_eq!(ts.active_state().dir, PathBuf::from("/b"));
        assert_eq!(ts.close(0), None);
        // Closing the active middle tab lands on its successor.
        let mut ts = TabSet::new(tab("/a"));
        ts.insert_after_active(tab("/b"));
        ts.insert_after_active(tab("/c"));
        assert!(ts.switch(1));
        assert_eq!(ts.close(1), Some(1));
        assert_eq!(ts.active_state().dir, PathBuf::from("/c"));
        assert_eq!(ts.close(99), None);
    }

    #[test]
    fn tab_label_and_display_path() {
        assert_eq!(tab("/home/u/Documents").label(), "Documents");
        assert_eq!(tab("/").label(), "/");
        let mut trash = tab("/home/u/.local/share/Trash/files");
        trash.in_trash = true;
        assert_eq!(trash.label(), "Trash");
        assert_eq!(trash.display_path(), "trash://");
        assert_eq!(tab("/a/b").display_path(), "/a/b");
    }

    #[test]
    fn tab_persistence_round_trip_and_validation() {
        let mut ts = TabSet::new(tab("/a"));
        let mut second = TabState::new(PathBuf::from("/b"), FilesView::List, SortKey::Size, false, Some(GroupKey::Kind));
        second.search_text = "session-only".into();
        ts.insert_after_active(second);
        let mut trash = tab("/trash/files");
        trash.in_trash = true;
        ts.insert_after_active(trash);
        assert!(ts.switch(1));
        let ui = ts.ui_json();
        let restored = TabSet::from_ui(&ui, &|_, _| true).unwrap();
        assert_eq!(restored.tabs.len(), 3);
        assert_eq!(restored.active, 1);
        assert_eq!(restored.tabs[1].view, FilesView::List);
        assert_eq!(restored.tabs[1].sort, SortKey::Size);
        assert!(!restored.tabs[1].sort_asc);
        assert_eq!(restored.tabs[1].group, Some(GroupKey::Kind));
        assert!(restored.tabs[2].in_trash);
        // Session-only state is not persisted.
        assert_eq!(restored.tabs[1].search_text, "");
        // A vanished folder drops its tab; the Trash tab and the
        // active remap survive.
        let restored = TabSet::from_ui(&ui, &|path, in_trash| in_trash || path != Path::new("/b")).unwrap();
        assert_eq!(restored.tabs.len(), 2);
        assert_eq!(restored.active_state().dir, PathBuf::from("/a"));
        // Nothing usable persisted -> None (caller makes one tab).
        assert!(TabSet::from_ui(&serde_json::json!({}), &|_, _| true).is_none());
        assert!(TabSet::from_ui(&ui, &|_, _| false).is_none());
    }

    #[test]
    fn tab_width_shares_and_caps() {
        assert_eq!(tab_width(654, 1), 220);
        assert_eq!(tab_width(646, 3), 215);
        assert_eq!(tab_width(100, 4), 25);
        assert_eq!(tab_width(654, 0), 0);
    }

    fn smart(name: &str, query: &str) -> SmartFolder {
        SmartFolder {
            name: name.into(),
            query: query.into(),
            scope: std::env::temp_dir(),
            everywhere: false,
            tag: None,
        }
    }

    #[test]
    fn smart_store_persist_load_edit_delete() {
        let dir = std::env::temp_dir().join(format!("markhor-files-smart-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("files-smart-folders.toml");
        let mut store = SmartStore::default();
        let mut tagged = smart("Work docs", "report");
        tagged.tag = Some("Work".into());
        tagged.everywhere = true;
        assert_eq!(store.upsert(None, smart("Reports", "report")).unwrap(), 0);
        assert_eq!(store.upsert(None, tagged).unwrap(), 1);
        store.save_to(&path).unwrap();
        let loaded = SmartStore::load_from(&path);
        assert_eq!(loaded, store);
        assert_eq!(loaded.folders[1].tag.as_deref(), Some("Work"));
        assert!(loaded.folders[1].everywhere);
        // Edit in place (rename + new query), then re-persist.
        let mut store = loaded;
        assert_eq!(store.upsert(Some(0), smart("Invoices", "invoice")).unwrap(), 0);
        store.save_to(&path).unwrap();
        let loaded = SmartStore::load_from(&path);
        assert_eq!(loaded.folders[0].name, "Invoices");
        assert_eq!(loaded.folders[0].query, "invoice");
        assert_eq!(loaded.find("Work docs"), Some(1));
        // Delete, then the file reflects it.
        let mut store = loaded;
        assert_eq!(store.delete(0).unwrap().name, "Invoices");
        assert_eq!(store.delete(9), None);
        store.save_to(&path).unwrap();
        assert_eq!(SmartStore::load_from(&path).folders.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn smart_store_corrupt_and_validation() {
        let dir = std::env::temp_dir().join(format!("markhor-files-smart-corrupt-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("files-smart-folders.toml");
        // Missing file and garbage both load as empty.
        assert!(SmartStore::load_from(&path).folders.is_empty());
        std::fs::write(&path, "this is [not toml").unwrap();
        assert!(SmartStore::load_from(&path).folders.is_empty());
        // Malformed rows are skipped, good rows survive.
        let v = serde_json::json!({
            "smart_names": ["", "Good", "good", "NoQuery"],
            "smart_queries": ["x", "y", "z", ""],
            "smart_scopes": ["/tmp", "/tmp"],
            "smart_everywhere": [false, true],
            "smart_tags": ["", "", "", ""],
        });
        let store = SmartStore::from_json(&v);
        assert_eq!(store.folders.len(), 1);
        assert_eq!(store.folders[0].name, "Good");
        // Validation: duplicate name, blank query, bad scope, bad tag.
        let mut store = SmartStore::default();
        store.upsert(None, smart("A", "q")).unwrap();
        assert!(store.upsert(None, smart("a", "q2")).is_err());
        assert!(store.upsert(None, smart("B", "  ")).is_err());
        let mut bad_scope = smart("B", "q");
        bad_scope.scope = PathBuf::from("/definitely/not/a/folder-xyz");
        assert!(store.upsert(None, bad_scope).is_err());
        // Batch 2: custom tag names are valid; malformed
        // ones (comma) are not.
        let mut custom_tag = smart("B", "q");
        custom_tag.tag = Some("Purple".into());
        assert!(custom_tag.validate().is_none());
        let mut bad_tag = smart("B", "q");
        bad_tag.tag = Some("a,b".into());
        assert!(bad_tag.validate().is_some());
        // Tag-only (empty query) is allowed.
        let mut tag_only = smart("B", "");
        tag_only.tag = Some("Red".into());
        assert!(store.upsert(None, tag_only).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn smart_tab_label_and_persistence() {
        let mut ts = TabSet::new(tab("/a"));
        let mut smart_tab = tab("/scope");
        smart_tab.smart = Some("Reports".into());
        ts.insert_after_active(smart_tab);
        assert_eq!(ts.tabs[1].label(), "Reports");
        assert_eq!(ts.tabs[1].display_path(), "smart://Reports");
        let ui = ts.ui_json();
        let restored = TabSet::from_ui(&ui, &|_, _| true).unwrap();
        assert_eq!(restored.tabs[1].smart.as_deref(), Some("Reports"));
        assert_eq!(restored.tabs[0].smart, None);
    }

    #[test]
    fn quicklook_wrap_and_scroll_geometry() {
        // Fake measure: 10 px per char, card text 100 px.
        let measure = |seg: &str| seg.chars().count() as f64 * 10.0;
        let raw = vec![
            "short".to_string(),
            "alpha bravo charlie delta".to_string(),
            "0123456789ABCDEFGHIJ".to_string(),
            "".to_string(),
        ];
        let wrapped = ql_wrap_lines(&raw, 100.0, &measure);
        assert_eq!(wrapped, vec![
            "short", "alpha", "bravo", "charlie", "delta",
            "0123456789", "ABCDEFGHIJ", "",
        ]);
        // No character is dropped by wrapping.
        let joined: String = wrapped.join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(joined, "short alpha bravo charlie delta 0123456789 ABCDEFGHIJ");
        // Geometry: 980x680 window -> card 760x540 at
        // (110,70), body y=126, 25 visible lines, track
        // x=856 h=425; 60 lines -> max 35.
        assert_eq!(ql_card(980, 680), (110, 70, 760, 540));
        assert_eq!(ql_visible_lines(680), 25);
        assert_eq!(ql_max_off(680, 60), 35);
        assert_eq!(ql_max_off(680, 25), 0);
        let sb = ql_scrollbar(980, 680, 60, 0).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (856, 126, 425, 35, 25));
        assert_eq!(sb.thumb_y, 126);
        let sb_end = ql_scrollbar(980, 680, 60, 35).expect("scrollbar");
        assert_eq!(sb_end.thumb_y + sb_end.thumb_h, 126 + 425);
        assert!(ql_scrollbar(980, 680, 25, 0).is_none());
        // Drag round-trip: end offset reachable, clamped.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            sb_end.thumb_y + 10, 10, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 35);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 10, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 35);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 10, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn info_open_with_uncapped_and_scrolls() {
        // v0.0.100: every handler retained past the old
        // truncate(4), then other apps deduped by id.
        let app = |id: &str| markhor_core::apps::AppEntry::simple(
            id, id, vec![id.to_string()], "", "");
        let handlers: Vec<_> = (1..=9)
            .map(|i| app(&format!("ow{:02}", i))).collect();
        let mut all = handlers.clone();
        all.push(app("other-a"));
        all.push(app("other-b"));
        let merged = merge_open_with(handlers, all);
        let ids: Vec<&str> = merged.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, vec![
            "ow01", "ow02", "ow03", "ow04", "ow05", "ow06",
            "ow07", "ow08", "ow09", "other-a", "other-b",
        ]);
        // Geometry: 4-row viewport, list top 388, track
        // x=426 h=124; 11 apps -> max 7, last row (index
        // 10) visible at the end offset; fits -> none.
        assert_eq!(info_ow_max(11), 7);
        assert_eq!(info_ow_max(4), 0);
        assert!(info_ow_scrollbar(388, 4, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = info_ow_scrollbar(388, 11, 0, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (426, 388, 116, 7, 4)); // pitch capped 30 (compact Get Info)
        assert_eq!(sb.thumb_y, 388);
        let end = info_ow_scrollbar(388, 11, 7, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 388 + 116);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 7);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn info_selected_uncapped_and_scrolls() {
        // v0.0.102: names past the old take(6) cap are
        // reachable — 11 selected, 6-row viewport, max
        // offset 5 puts the last name (index 10) in the
        // bottom row; fits -> no scrollbar.
        assert_eq!(info_sel_max(11), 5);
        assert_eq!(info_sel_max(7), 1);
        assert_eq!(info_sel_max(6), 0);
        assert_eq!(info_sel_max(2), 0);
        assert_eq!(info_sel_max(11) as usize + INFO_SEL_VISIBLE as usize - 1, 10);
        assert!(info_sel_scrollbar(308, 6, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = info_sel_scrollbar(308, 11, 0, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (426, 308, 140, 5, 6));
        assert_eq!(sb.thumb_y, 308);
        let end = info_sel_scrollbar(308, 11, 5, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 308 + 140);
        // Offsets clamp at both ends in the geometry.
        let over = info_sel_scrollbar(308, 11, 99, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = info_sel_scrollbar(308, 11, -3, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(under.thumb_y, 308);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn tab_overflow_layout() {
        // Default 900px window / 190px sidebar: avail 686,
        // min pill 120, gap 4, plus 28.
        let (vis, w, hidden) = tab_layout(686, 1, 0, 120, 4, 28);
        assert_eq!((vis, w, hidden), (vec![0], 220, vec![]));
        let (vis, w, hidden) = tab_layout(686, 5, 0, 120, 4, 28);
        assert_eq!(vis.len(), 5);
        assert_eq!(w, 127);
        assert!(hidden.is_empty());
        // The 6th tab overflows: 5 visible at 121 (>= min), 1 hidden.
        let (vis, w, hidden) = tab_layout(686, 6, 0, 120, 4, 28);
        assert_eq!(vis, vec![0, 1, 2, 3, 4]);
        assert_eq!(w, 121);
        assert_eq!(hidden, vec![5]);
        // Active tab is always visible: window re-anchors.
        let (vis, _, hidden) = tab_layout(686, 8, 7, 120, 4, 28);
        assert_eq!(vis, vec![3, 4, 5, 6, 7]);
        assert_eq!(hidden, vec![0, 1, 2]);
        let (vis, _, hidden) = tab_layout(686, 8, 5, 120, 4, 28);
        assert_eq!(vis, vec![1, 2, 3, 4, 5]);
        assert_eq!(hidden, vec![0, 6, 7]);
        // Very narrow strip: still one visible pill.
        let (vis, _, hidden) = tab_layout(200, 4, 2, 120, 4, 28);
        assert_eq!(vis, vec![2]);
        assert_eq!(hidden, vec![0, 1, 3]);
        assert_eq!(tab_layout(686, 0, 0, 120, 4, 28), (vec![], 0, vec![]));
    }

    #[test]
    fn drop_onto_tab_modifier_semantics() {
        // Intra-window: plain = move, Alt (bit 8) = copy.
        assert!(!intra_drop_copy(0));
        assert!(intra_drop_copy(8));
        assert!(!intra_drop_copy(4)); // Ctrl alone stays move
        assert!(!intra_drop_copy(64)); // Super alone stays move
        let dir = std::env::temp_dir();
        let folder_tab = TabState::new(dir.clone(), FilesView::Icon, SortKey::Name, true, None);
        assert_eq!(tab_drop_decision(&folder_tab, false, false), TabDrop::Transfer { copy: false });
        assert_eq!(tab_drop_decision(&folder_tab, true, false), TabDrop::Transfer { copy: true });
        let mut trash_tab = folder_tab.clone();
        trash_tab.in_trash = true;
        assert_eq!(tab_drop_decision(&trash_tab, false, false), TabDrop::Trash);
        assert_eq!(tab_drop_decision(&trash_tab, false, true), TabDrop::RefuseTrashSource);
        let mut smart_tab = folder_tab.clone();
        smart_tab.smart = Some("Reports".into());
        assert_eq!(tab_drop_decision(&smart_tab, false, false), TabDrop::RefuseSmart);
        assert_eq!(tab_drop_decision(&smart_tab, true, false), TabDrop::RefuseSmart);
        let missing = TabState::new(PathBuf::from("/definitely/not/a/folder-xyz"), FilesView::Icon, SortKey::Name, true, None);
        assert_eq!(tab_drop_decision(&missing, false, false), TabDrop::RefuseMissing);
    }

    #[test]
    fn r41_rekey_meta_follows_rename_and_descendants() {
        let mut favs = vec![PathBuf::from("/home/alex/Docs"), PathBuf::from("/home/alex/Docs/a.txt"), PathBuf::from("/home/alex/Other")];
        let mut tags = std::collections::BTreeMap::new();
        tags.insert("/home/alex/Docs".to_string(), vec!["Work".to_string()]);
        tags.insert("/home/alex/Docs/sub/b.txt".to_string(), vec!["Red".to_string()]);
        tags.insert("/home/alex/Docs2/c.txt".to_string(), vec!["Blue".to_string()]);
        // Prefix trap: Docs2 must not follow Docs.
        assert!(rekey_meta(&mut favs, &mut tags, Path::new("/home/alex/Docs"), Path::new("/home/alex/Papers")));
        assert_eq!(favs, vec![PathBuf::from("/home/alex/Papers"), PathBuf::from("/home/alex/Papers/a.txt"), PathBuf::from("/home/alex/Other")]);
        assert_eq!(tags.get("/home/alex/Papers").unwrap(), &vec!["Work".to_string()]);
        assert_eq!(tags.get("/home/alex/Papers/sub/b.txt").unwrap(), &vec!["Red".to_string()]);
        assert!(tags.contains_key("/home/alex/Docs2/c.txt"));
        assert!(!tags.keys().any(|k| k.starts_with("/home/alex/Docs/")));
        // No-op and merge-on-collision.
        assert!(!rekey_meta(&mut favs, &mut tags, Path::new("/x"), Path::new("/x")));
        tags.insert("/home/alex/Papers".to_string(), vec!["Work".to_string(), "Green".to_string()]);
        tags.insert("/home/alex/incoming".to_string(), vec!["Work".to_string(), "Red".to_string()]);
        assert!(rekey_meta(&mut favs, &mut tags, Path::new("/home/alex/incoming"), Path::new("/home/alex/Papers")));
        let merged = tags.get("/home/alex/Papers").unwrap();
        assert_eq!(merged.len(), 3);
    }

    #[test]
    fn custom_tags_names_colour_validation() {
        let mut tags = std::collections::BTreeMap::new();
        tags.insert("/a".to_string(), vec!["Red".to_string(), "Urgent".to_string()]);
        tags.insert("/b".to_string(), vec!["Archive 2026".to_string(), "Urgent".to_string()]);
        assert_eq!(all_tag_names(&tags), vec!["Red", "Blue", "Green", "Work", "Archive 2026", "Urgent"]);
        assert!(valid_tag_name("Urgent"));
        assert!(!valid_tag_name(""));
        assert!(!valid_tag_name("a,b"));
        assert!(!valid_tag_name("a/b"));
        assert!(!valid_tag_name(&"x".repeat(25)));
        // Stable colour for a custom name.
        assert_eq!(tag_color("Urgent"), tag_color("Urgent"));
    }

    #[test]
    fn spring_loaded_folder_decision() {
        let cur = Path::new("/home/alex");
        let folder = Path::new("/home/alex/Documents");
        let dragged = vec![PathBuf::from("/home/alex/a.txt")];
        assert_eq!(folder_spring_step(None, 0, Some(folder), cur, &dragged, 600),
                   FolderSpring::Arm(folder.to_path_buf()));
        assert_eq!(folder_spring_step(Some(folder), 599, Some(folder), cur, &dragged, 600),
                   FolderSpring::Wait);
        assert_eq!(folder_spring_step(Some(folder), 600, Some(folder), cur, &dragged, 600),
                   FolderSpring::Open(folder.to_path_buf()));
        // Current folder / dragged folder / nothing never spring.
        assert_eq!(folder_spring_step(Some(folder), 900, Some(cur), cur, &dragged, 600),
                   FolderSpring::Disarm);
        let dragged_dir = vec![folder.to_path_buf()];
        assert_eq!(folder_spring_step(None, 900, Some(folder), cur, &dragged_dir, 600),
                   FolderSpring::Wait);
        assert_eq!(folder_spring_step(None, 0, None, cur, &dragged, 600), FolderSpring::Wait);
    }

    #[test]
    fn hover_spring_tab_switching() {
        // Hovering an inactive tab arms; switching only
        // after the full token delay on that same tab.
        assert_eq!(spring_step(None, 0, Some(1), 0, 600), Spring::Arm(1));
        assert_eq!(spring_step(Some(1), 599, Some(1), 0, 600), Spring::Wait);
        assert_eq!(spring_step(Some(1), 600, Some(1), 0, 600), Spring::Switch(1));
        // Moving to another inactive tab re-arms from zero,
        // however long the first was hovered.
        assert_eq!(spring_step(Some(1), 5000, Some(2), 0, 600), Spring::Arm(2));
        // Active tab / no tab disarms; nothing armed waits.
        assert_eq!(spring_step(Some(1), 5000, Some(0), 0, 600), Spring::Disarm);
        assert_eq!(spring_step(Some(1), 5000, None, 0, 600), Spring::Disarm);
        assert_eq!(spring_step(None, 0, Some(0), 0, 600), Spring::Wait);
        assert_eq!(spring_step(None, 0, None, 0, 600), Spring::Wait);
        // Zero delay switches immediately.
        assert_eq!(spring_step(None, 0, Some(1), 0, 0), Spring::Switch(1));
    }

    #[test]
    fn terminal_here_prefers_split_capable_markhor_terminal() {
        // v0.0.52: open-here must land in the same live-split
        // Terminal as the Dock, starting in the folder; plain
        // emulators only as fallback, in order.
        let c = terminal_here_candidates(std::path::Path::new("/home/u/My Docs"));
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].0, "markhor-terminal");
        assert_eq!(c[0].1, vec!["--working-directory=/home/u/My Docs".to_string()]);
        assert_eq!(c[1].0, "xfce4-terminal");
        assert_eq!(c[1].1, c[0].1);
        assert_eq!(c[2].0, "xterm");
        assert!(c[2].1.is_empty());
    }

    #[test]
    fn files_text_bound_geometry() {
        // Default 980x680, sidebar 190: canonical
        // labels fit whole (Documents ~95 at
        // font_size 17 in the 130 row box, Smart
        // Folders in the 132 section box, Date
        // Modified + arrow in the 164 date box).
        let ft = files_text_geometry(980, 190, 16, 8, 121);
        assert_eq!(ft.sidebar_section_max_w, 142.0);
        assert_eq!(ft.sidebar_row_max_w, 130.0);
        assert_eq!(ft.size_max_w, 92.0);
        assert_eq!(ft.kind_max_w, 92.0);
        assert_eq!(ft.date_max_w, 164.0);
        assert_eq!(ft.content_max_w, 758.0);
        // Narrow sidebar token minimum (140) and a
        // 640-wide window: bounds cap inside the
        // sidebar / window instead of painting past.
        // font_size 17 date value (171): Name column
        // gives up 15 px, date box grows to 179.
        let ft = files_text_geometry(980, 190, 16, 8, 171);
        assert_eq!(ft.date_max_w, 179.0);
        assert_eq!(list_name_w(758, 171), 371);
        assert_eq!(list_name_w(758, 121), 386);
        let ft = files_text_geometry(640, 140, 16, 8, 171);
        assert_eq!(ft.sidebar_section_max_w, 92.0);
        assert_eq!(ft.sidebar_row_max_w, 80.0);
        assert_eq!(ft.date_max_w, 100.0);
        assert!(140.0 - 48.0 - ft.sidebar_row_max_w >= 12.0);
        // Degenerate sizes never go negative.
        let ft = files_text_geometry(320, 140, 16, 8, 171);
        assert!(ft.date_max_w >= 0.0 && ft.content_max_w >= 0.0);
        // Toolbar buttons sized to labels: default
        // widths unchanged, font_size 17 labels
        // (Columns 86, Move to Trash 131, This
        // Folder 101) grow their buttons.
        let m = markhor_theme::Metrics::default();
        let tb = toolbar_text_geometry(
            980, 202, [40, 30, 58, 58], 70, 72, 50, 87, 67, true, &m);
        assert_eq!(tb.view_ws, [80, 80, 80, 80]);
        // v0.0.153: segmented gap spacing_md + right
        // padding spacing_lg: 980-16-(320+36)=608.
        assert_eq!(tb.view_x0, 608);
        assert_eq!((tb.new_folder_w, tb.move_w, tb.chip_w), (104, 110, 92));
        // Audit D: chip+field reserved from 820px (field 132).
        assert_eq!(tb.search_w, 132);
        assert!(tb.chip_shown);
        let tb = toolbar_text_geometry(
            1100, 202, [62, 46, 86, 86], 105, 108, 75, 131, 101, true, &m);
        assert_eq!(tb.view_ws, [82, 80, 106, 106]);
        assert!(tb.move_w >= 131, "label fits: {}", tb.move_w);
        assert_eq!(tb.chip_w, 121);
        assert!(tb.chip_shown && tb.search_w >= 96);
        // Dialog widens to its hint, buttons size;
        // info value column shifts past Permissions.
        assert_eq!(dialog_width(980, 316), 440);
        assert_eq!(dialog_width(980, 481), 537);
        assert_eq!(dialog_width(500, 481), 468);
        let (cx, cw, kx, kw) = dialog_buttons(537, 10, 74, 86);
        assert_eq!((cw, kw), (96, 106));
        assert_eq!(kx + kw, 537 - 28);
        assert_eq!(cx + cw + 12, kx);
        assert_eq!(info_value_x(85, 8), 128);
        assert_eq!(info_value_x(135, 8), 163);
    }


    #[test]
    fn files_toolbar_bounded_geometry() {
        // v0.0.203: narrow 480 used to paint the
        // view switcher under the sidebar/over
        // back/forward/breadcrumb and drop Move
        // to Trash off the edge. tx=206 (sidebar
        // 190 + spacing_lg), crumbs start 282.
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.files_toolbar_crumb_min_width, 64);
        // Wide 980 exact, default labels.
        let tb = toolbar_text_geometry(
            980, 206, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            true, &m);
        assert_eq!(tb.view_ws, [80, 80, 80, 80]);
        assert_eq!(tb.view_x0, 608);
        assert_eq!(tb.crumb_avail_w, 318);
        assert_eq!(
            (tb.new_folder_w, tb.favourite_w, tb.tag_w,
             tb.move_w, tb.row2_end, tb.search_w),
            (104, 104, 128, 110, 688, 132));
        // Narrow 480 bounded, default labels: view
        // buttons shrink right of the reserved
        // 64 px breadcrumb, row 2 fills to w-16.
        let tb = toolbar_text_geometry(
            480, 206, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            true, &m);
        assert_eq!(tb.view_ws, [19, 19, 18, 18]);
        assert_eq!(tb.view_x0, 354);
        assert_eq!(tb.crumb_avail_w, 64);
        assert_eq!(
            (tb.new_folder_w, tb.favourite_w, tb.tag_w,
             tb.move_w, tb.row2_end),
            (52, 51, 64, 55, 464));
        // Wide 980 exact, font_size 17 labels
        // (natural view 82/80/106/106, row 2
        // 125/128/128/151, nothing shrunk).
        let tb = toolbar_text_geometry(
            980, 206, [62, 46, 86, 86], 105, 108, 75, 131,
            101, true, &m);
        assert_eq!(tb.view_ws, [82, 80, 106, 106]);
        assert_eq!(tb.view_x0, 554);
        // Audit D: chip+search reserved first, so large-text
        // action buttons bound into the rest instead of the
        // chip disappearing; nothing overlaps the chip.
        assert!(tb.chip_shown && tb.search_w == 132);
        assert!(tb.row2_end <= 980 - 16 - 132 - 12 - tb.chip_w - 12);
        assert!(tb.new_folder_w > 80 && tb.move_w > 100);
        // Narrow 480 bounded, font_size 17 labels:
        // same reserve, every control present,
        // nothing past w-16, no overlap with
        // back/forward (end 270) or crumbs.
        let tb = toolbar_text_geometry(
            480, 206, [62, 46, 86, 86], 105, 108, 75, 131,
            101, true, &m);
        assert_eq!(tb.view_ws, [17, 15, 21, 21]);
        assert_eq!(tb.view_x0, 354);
        assert_eq!(tb.crumb_avail_w, 64);
        assert_eq!(
            (tb.new_folder_w, tb.favourite_w, tb.tag_w,
             tb.move_w, tb.row2_end),
            (52, 53, 53, 64, 464));
        assert!(tb.view_ws.iter().all(|&v| v > 0));
        assert!(tb.view_x0 > 282);
        assert_eq!(
            tb.view_x0 + tb.view_ws.iter().sum::<i32>()
                + 3 * m.spacing_md,
            480 - 16);
        // No selection at narrow: New Folder alone
        // keeps its natural width inside the row.
        let tb = toolbar_text_geometry(
            480, 206, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            false, &m);
        assert_eq!((tb.new_folder_w, tb.row2_end), (104, 310));
    }

    #[test]
    fn files_toolbar_tokens_drive_geometry() {
        // v0.0.222: toolbar_padding/toolbar_gap were
        // documented + shipped in every theme but
        // consumed nowhere. Defaults match the old
        // spacing_lg/spacing_md geometry exactly;
        // custom values move the toolbar.
        let m = markhor_theme::Metrics::default();
        assert_eq!((m.toolbar_padding, m.toolbar_gap), (16, 12));
        let mut m = m;
        m.toolbar_padding = 28;
        m.toolbar_gap = 20;
        // tx = sidebar 190 + padding 28.
        let tb = toolbar_text_geometry(
            980, 218, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            true, &m);
        // Right edge at w-28, gaps 20: view row
        // 320+60 wide ending at 952.
        assert_eq!(tb.view_x0, 572);
        assert_eq!(
            tb.view_x0 + tb.view_ws.iter().sum::<i32>() + 3 * 20,
            980 - 28);
        // Bounded before the reserved chip+search (audit D).
        assert!(tb.row2_end <= 980 - 28 - 132 - 20 - tb.chip_w - 20);
        // Narrow 480 with the custom tokens still
        // bounds inside w-padding, crumbs reserved.
        let tb = toolbar_text_geometry(
            480, 218, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            true, &m);
        assert!(tb.crumb_avail_w >= 64);
        assert!(tb.view_ws.iter().all(|&v| v > 0));
        assert_eq!(
            tb.view_x0 + tb.view_ws.iter().sum::<i32>() + 3 * 20,
            480 - 28);
        assert_eq!(tb.row2_end, 480 - 28);
        // Hand-edited negatives clamp to 0, never
        // paint past the edge.
        m.toolbar_padding = -8;
        m.toolbar_gap = -4;
        let tb = toolbar_text_geometry(
            980, 190, [40, 30, 58, 58], 70, 72, 50, 87, 67,
            true, &m);
        assert_eq!(
            tb.view_x0 + tb.view_ws.iter().sum::<i32>(), 980);
        assert_eq!(tb.row2_end, 190 + 446);
    }

    #[test]
    fn copy_and_stats_never_follow_symlink_cycles() {
        let base = std::env::temp_dir().join(format!(
            "markhor-files-link-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("sub/file.txt"), "hello").unwrap();
        // Link back to the parent: following it recurses
        // forever in copy and in dir_stats.
        std::os::unix::fs::symlink(&src, src.join("sub/loop")).unwrap();
        std::os::unix::fs::symlink("sub/file.txt",
            src.join("file-link")).unwrap();
        let dst = base.join("dst");
        copy_recursive(&src, &dst).unwrap();
        assert!(dst.join("sub/loop").is_symlink(),
            "link copied as a link");
        assert_eq!(std::fs::read_link(dst.join("sub/loop")).unwrap(), src);
        assert!(dst.join("file-link").is_symlink());
        assert_eq!(std::fs::read_to_string(
            dst.join("sub/file.txt")).unwrap(), "hello");
        let (bytes, count) = dir_stats(&src);
        assert!(bytes < 1024 && count < 10,
            "stats bounded: {} bytes {} items", bytes, count);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sidebar_scroll_geometry_overflow() {
        let m = markhor_theme::Metrics::default();
        // Pitch = list_row_height + spacing_xs (34,
        // the old row advance); tag pitch is the
        // sidebar_row_height token (32).
        assert_eq!(sidebar_pitch(&m), 34);
        assert_eq!(sidebar_tag_pitch(&m), 32);
        let counts = |pinned, smart, removable| SidebarCounts {
            places: 6, pinned, smart, removable, tags: 4,
        };
        // Nothing pinned/smart/removable fits whole at
        // h=572: fixed Favourites end at 236, content
        // 274 in a 328 viewport, no scroll, no thumb
        // (default geometry unchanged).
        let g = sidebar_geom(190, 572, counts(0, 0, 0), 0, &m);
        assert_eq!((g.top, g.view_h, g.content_h, g.max_off, g.thumb_h),
                   (236, 328, 274, 0, 0));
        // 8 pinned + 4 smart folders overflow (the
        // audit case: Smart/Tags used to get zero
        // rows): content 674, max offset 346, thumb
        // is the visible fraction in the gutter.
        let g = sidebar_geom(190, 572, counts(8, 4, 0), 0, &m);
        assert_eq!((g.content_h, g.max_off, g.track_x, g.thumb_y, g.thumb_h, g.page),
                   (674, 346, 180, 236, 159, 328));
        // Bottom: thumb ends exactly at the viewport
        // bottom and the last tag row is inside it.
        let end = sidebar_geom(190, 572, counts(8, 4, 0), 346, &m);
        assert_eq!(end.thumb_y + end.thumb_h, g.top + g.view_h);
        assert!(g.content_h - 346 <= g.view_h);
        // Offset clamps in the geometry (past-end and
        // negative offsets paint the end/start thumb).
        assert_eq!(sidebar_geom(190, 572, counts(8, 4, 0), 9999, &m).thumb_y,
                   end.thumb_y);
        assert_eq!(sidebar_geom(190, 572, counts(8, 4, 0), -50, &m).thumb_y, 236);
        // Removable mounts count as Locations rows.
        assert_eq!(sidebar_geom(190, 572, counts(8, 4, 2), 0, &m).content_h,
                   674 + 2 * 34);
        // Drag: grab at thumb centre, no jump; ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(315, 79, 236, 328, 159, 346), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 79, 236, 328, 159, 346), 346);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 79, 236, 328, 159, 346), 0);
        // Track click pages one viewport or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(560, 236, 328, 0, 346, 328, false), 328);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(240, 236, 328, 346, 346, 328, false), 18);
    }

    #[test]
    fn sidebar_reveal_pinned_and_clamp() {
        let m = markhor_theme::Metrics::default();
        let counts = |pinned| SidebarCounts {
            places: 6, pinned, smart: 4, removable: 0, tags: 4,
        };
        // 13th pinned row sorts past the fold (row
        // 434..464 into the 328 viewport): pinning it
        // reveals it with the minimum scroll.
        assert_eq!(sidebar_reveal_pinned(12, counts(13), 572, 0, &m), 136);
        // Already visible: offset unchanged.
        assert_eq!(sidebar_reveal_pinned(7, counts(8), 572, 0, &m), 0);
        assert_eq!(sidebar_reveal_pinned(8, counts(13), 572, 136, &m), 136);
        // Revealing the first pinned row from the
        // bottom scrolls back up to it; everything
        // fitting stays 0.
        assert_eq!(sidebar_reveal_pinned(0, counts(8), 572, 346, &m), 26);
        assert_eq!(sidebar_reveal_pinned(0, counts(1), 572, 0, &m), 0);
        // Shorter window: max offset grows, reveal
        // still lands the row inside the viewport.
        let off = sidebar_reveal_pinned(12, counts(13), 440, 0, &m);
        let g = sidebar_geom(190, 440, counts(13), off, &m);
        let row_top = SIDEBAR_SECTION_LEAD + m.section_gap + 12 * sidebar_pitch(&m);
        assert!(row_top >= off && row_top + m.list_row_height <= off + g.view_h);
    }

    #[test]
    #[test]
    fn r34_redact_url_hides_password() {
        assert_eq!(redact_url("smb://alex:hunter2@nas/share"),
                   "smb://alex:***@nas/share");
        assert_eq!(redact_url("smb://nas/share"), "smb://nas/share");
        assert_eq!(redact_url("ftp://alex@host/x"),
                   "ftp://alex@host/x");
    }
    #[test]
    fn unique_name_keeps_both() {
        let dir = std::env::temp_dir().join(format!("markhor-files-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(unique_name(&dir, "a.txt"), "a copy.txt");
        std::fs::write(dir.join("a copy.txt"), "x").unwrap();
        assert_eq!(unique_name(&dir, "a.txt"), "a copy 2.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn audit_d_rename_never_replaces_and_hidden_content() {
        let dir = std::env::temp_dir().join(format!("markhor-files-d-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("one.txt"), "ONE").unwrap();
        std::fs::write(dir.join("two.txt"), "TWO-ORIGINAL").unwrap();
        std::fs::write(dir.join(".secret"), "x").unwrap();
        std::fs::write(dir.join("sub/note.txt"), "a zebra here").unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 1, 2, 0, 9]).unwrap();
        assert!(rename_target(&dir.join("one.txt"), "two.txt").is_err());
        assert!(rename_target(&dir.join("one.txt"), "  ").is_err());
        assert!(rename_target(&dir.join("one.txt"), "bad/name").is_err());
        assert!(rename_target(&dir.join("one.txt"), "..").is_err());
        assert_eq!(rename_target(&dir.join("one.txt"), "three.txt").unwrap(), dir.join("three.txt"));
        assert_eq!(std::fs::read_to_string(dir.join("two.txt")).unwrap(), "TWO-ORIGINAL");
        assert!(!read_entries_for(&dir, false).iter().any(|e| e.name == ".secret"));
        assert!(read_entries_for(&dir, true).iter().any(|e| e.name == ".secret"));
        assert_eq!(content_matches(&dir, "zebra", 10, false), vec![dir.join("sub/note.txt")]);
        // Owner #15 path bar: ~ expansion, relative, .. folding.
        assert_eq!(resolve_path_input("~/Documents", &dir), home().join("Documents"));
        assert_eq!(resolve_path_input("~", &dir), home());
        assert_eq!(resolve_path_input("sub", &dir), dir.join("sub"));
        assert_eq!(resolve_path_input("../elsewhere", &dir.join("sub")),
            dir.join("elsewhere"));
        assert_eq!(resolve_path_input("/a/b/../c", &dir), PathBuf::from("/a/c"));
        // Completion: prefix match, dirs get /, hidden gated.
        let cands = path_completions(&format!("{}/o", dir.to_string_lossy()), &dir);
        assert_eq!(cands, vec![format!("{}/one.txt", dir.to_string_lossy())]);
        let cands = path_completions(&format!("{}/s", dir.to_string_lossy()), &dir);
        assert_eq!(cands, vec![format!("{}/sub/", dir.to_string_lossy())]);
        assert!(path_completions(&format!("{}/.", dir.to_string_lossy()), &dir)
            .iter().any(|c| c.ends_with(".secret")));
        assert_eq!(common_prefix(&["/a/bc".into(), "/a/bd".into()]), "/a/b");
        assert!(looks_binary(&[0, 1, 2]));
        assert!(!looks_binary(b"plain text\n"));
        assert!(ql_load_text(&dir.join("bin.dat"), "dat")[0].contains("No preview"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_d_columns_info_favourites_lasso_time() {
        let cols = column_dirs(Path::new("/home/alex/Documents/Many"), None);
        let dirs: Vec<String> = cols.iter().map(|c| c.0.to_string_lossy().to_string()).collect();
        assert!(dirs.contains(&"/home/alex/Documents".to_string()), "{:?}", dirs);
        assert_eq!(dirs.last().unwrap(), "/home/alex/Documents/Many");
        assert_eq!(cols[cols.len() - 2].1.as_deref(), Some(Path::new("/home/alex/Documents/Many")));
        assert!(info_height(720) <= 520 && 36 + info_height(720) < 720 - 80);
        assert_eq!(friendly_kind("text/plain"), "Plain text (text/plain)");
        let mut favs = vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")];
        assert!(move_favourite(&mut favs, Path::new("/c"), -1));
        assert_eq!(favs[1], PathBuf::from("/c"));
        assert!(!move_favourite(&mut favs, Path::new("/a"), -1));
        assert_eq!(lasso_rect((100, 80), (20, 10)), (20, 10, 80, 70));
        assert!(rects_intersect((0, 0, 50, 50), (49, 49, 10, 10)));
        assert!(!rects_intersect((0, 0, 50, 50), (50, 0, 10, 10)));
        assert!(min_sidebar_w(20.0, 140) >= 250);
        assert_eq!(min_sidebar_w(11.0, 140), 190);
        // Local time: whatever TZ the test host has, it must
        // agree with `date -d @secs` (UTC math would not, in PKT).
        let secs = 1_766_000_000i64;
        if let Ok(o) = std::process::Command::new("date")
            .args(["-d", &format!("@{}", secs), "+%b %-d %Y, %H:%M"]).output() {
            if o.status.success() {
                assert_eq!(fmt_unix_time(secs), String::from_utf8_lossy(&o.stdout).trim());
            }
        }
    }

    #[test]
    fn batch_c_file_row_grid_and_contain_geometry() {
        let m = markhor_theme::Metrics::default();
        // List/column row: 40 pitch, 36 bubble, 30 icon
        // centred (dy 3) at spacing_sm, text at 46.
        let rg = file_row_geom(&m);
        assert_eq!((rg.pitch, rg.bubble_h, rg.icon), (40, 36, 30));
        assert_eq!((rg.icon_dx, rg.icon_dy, rg.text_dx), (8, 3, 46));
        assert!(rg.icon as f64 >= 2.0 * m.file_list_text_size);
        // Grid: full icon size in the cell (64 -> 108x122),
        // label space below, cell grows with the slider.
        assert_eq!(grid_cell(64, &m), (108, 126));
        assert_eq!(grid_cell(32, &m).0, 76);
        assert_eq!(grid_cell(96, &m).0, 140);
        assert!(grid_cell(96, &m).1 > grid_cell(32, &m).1);
        // Round-6: cell widens with label size so
        // "Documents" fits at font_size 20.
        let mut big = m.clone();
        big.file_grid_label_size = 21.0;
        assert!(grid_cell(64, &big).0 >= 160,
            "cell {}", grid_cell(64, &big).0);
        // Contain: aspect preserved, never stretched,
        // never upscaled (crisp).
        assert_eq!(contain_size(400.0, 200.0, 100.0), (100.0, 50.0, 0.25));
        assert_eq!(contain_size(200.0, 400.0, 100.0), (50.0, 100.0, 0.25));
        assert_eq!(contain_size(40.0, 20.0, 100.0), (40.0, 20.0, 1.0));
        assert_eq!(contain_size(0.0, 20.0, 100.0), (0.0, 0.0, 0.0));
        assert_eq!(contain_size_rect(800.0, 600.0, 400.0, 400.0), (400.0, 300.0, 0.5));
        // Thumbnail types + case-insensitive icon names.
        assert!(is_thumbnail_image(Path::new("/a/PHOTO.JPG")));
        assert!(is_thumbnail_image(Path::new("/a/x.webp")));
        assert!(!is_thumbnail_image(Path::new("/a/x.pdf")));
        let e = Entry { name: "PHOTO.JPG".into(), path: PathBuf::from("/a/PHOTO.JPG"), is_dir: false, size: 1, mtime: 0 };
        assert_eq!(icon_name_for(&e), "image-x-generic");
        let e = Entry { name: "song.MP3".into(), path: PathBuf::from("/a/song.MP3"), is_dir: false, size: 1, mtime: 0 };
        assert_eq!(icon_name_for(&e), "audio-x-generic");
        // r300fix batch3: proper pack mimetype icons, never
        // the generic white document for known kinds.
        for (name, want) in [
            ("markhor_0.1.4.1_amd64.deb", "application-x-deb"),
            ("photos.zip", "application-x-zip"),
            ("archive.tar.gz", "application-x-compressed-tar"),
            ("report.pdf", "application-pdf"),
            ("drawing.odg", "libreoffice-oasis-drawing"),
            ("letter.odt", "libreoffice-oasis-text"),
            ("budget.ods", "libreoffice-oasis-spreadsheet"),
            ("deck.odp", "libreoffice-oasis-presentation"),
            ("data.odb", "libreoffice-oasis-database"),
            ("installer.AppImage", "application-vnd.appimage"),
            ("book.epub", "application-epub+zip"),
            ("sheet.xlsx", "x-office-spreadsheet"),
            ("doc.docx", "x-office-document"),
            ("slides.pptx", "x-office-presentation"),
            ("setup.exe", "application-x-msdownload"),
            ("main.rs", "text-rust"),
            ("clip.mp4", "video-x-generic"),
            ("font.ttf", "font-x-generic"),
            ("image.iso", "application-x-cd-image"),
            ("notes.txt", "text-x-generic"),
            ("mystery.qqq", "file"),
        ] {
            let e = Entry { name: name.into(), path: PathBuf::from(format!("/a/{name}")), is_dir: false, size: 1, mtime: 0 };
            assert_eq!(icon_name_for(&e), want, "{name}");
        }
        // Folder variants by name, anywhere.
        let e = Entry { name: "Downloads".into(), path: PathBuf::from("/mnt/data/Downloads"), is_dir: true, size: 0, mtime: 0 };
        assert_eq!(icon_name_for(&e), "folder-download");
    }

    #[test]
    fn rename_stem_and_scroll() {
        // Stem selection in CHAR indices (Finder-like).
        assert_eq!(rename_stem_chars("markhor_0.1.4.1_amd64.deb"), 21);
        assert_eq!(rename_stem_chars("notes.txt"), 5);
        assert_eq!(rename_stem_chars("README"), 6);
        assert_eq!(rename_stem_chars(".bashrc"), 7);
        assert_eq!(rename_stem_chars("archive.tar.gz"), 11);
        assert_eq!(rename_stem_chars("caf\u{e9}.txt"), 4);
        // Scroll: fits = 0; caret at end scrolls just enough.
        assert_eq!(rename_field_scroll(80.0, 80.0, 100.0), 0.0);
        assert_eq!(rename_field_scroll(200.0, 200.0, 100.0), 100.0);
        assert_eq!(rename_field_scroll(200.0, 50.0, 100.0), 0.0);
        // Wrapped rename: every char in exactly one line,
        // each line within avail, no ellipsis.
        let measure = |seg: &str| seg.chars().count() as f64 * 6.0;
        let name = "markhor_0.1.4.1+dev20270101r300fix2_amd64.deb";
        let lines = rename_wrap_lines(name, 72.0, &measure);
        assert!(lines.len() >= 3, "{lines:?}");
        assert_eq!(lines.first().unwrap().0, 0);
        assert_eq!(lines.last().unwrap().1, name.chars().count());
        for pair in lines.windows(2) {
            assert_eq!(pair[0].1, pair[1].0, "gap/overlap in wrap");
        }
        for &(lo, hi) in &lines {
            assert!((hi - lo) as f64 * 6.0 <= 72.0);
        }
        assert_eq!(rename_wrap_lines("", 72.0, &measure), vec![(0, 0)]);
        assert_eq!(rename_wrap_lines("a.pdf", 72.0, &measure), vec![(0, 5)]);
        // File icon slot: 90%, centred, bottom-aligned.
        let (dx, dy, size) = file_icon_slot(64.0);
        assert!((dx - 3.2).abs() < 0.01 && (dy - 6.4).abs() < 0.01 && (size - 57.6).abs() < 0.01);
    }

    #[test]
    fn dir_error_label_names_the_cause() {
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let l = dir_error_label(Path::new("/home/alex/Private"), &denied);
        assert!(l.contains("Private") && l.contains("permission denied"), "{}", l);
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(dir_error_label(Path::new("/media/usb"), &gone).contains("no longer exists"));
        let other = std::io::Error::new(std::io::ErrorKind::Other, "input/output error");
        assert!(dir_error_label(Path::new("/mnt/x"), &other).contains("input/output error"));
    }

    #[test]
    fn run_timed_kills_wedged_helper() {
        // Phase 4 §5.3: a helper that never exits is killed
        // at the deadline (None), a fast one returns output.
        let mut c = std::process::Command::new("sleep");
        c.arg("30");
        let t0 = std::time::Instant::now();
        assert!(run_timed(c, 1).is_none());
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        let mut c = std::process::Command::new("printf");
        c.arg("ok");
        let out = run_timed(c, 5).expect("fast helper");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ok");
        let c = std::process::Command::new("markhor-no-such-helper-xyz");
        assert!(run_timed(c, 5).is_none());
    }
}
