// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-render: cairo/pango drawing helpers, icon resolution and presenting
//! rendered surfaces to X windows. All colours/sizes come from markhor-theme
//! tokens at the call sites; this crate only provides the mechanics.

pub mod scene;

use cairo::{Context, ImageSurface, Format};
use markhor_theme::{Metrics, Rgba};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

pub fn new_surface(w: i32, h: i32) -> ImageSurface {
    ImageSurface::create(Format::ARgb32, w.max(1), h.max(1)).expect("image surface")
}

pub fn set(ctx: &Context, c: Rgba) {
    ctx.set_source_rgba(c.0, c.1, c.2, c.3);
}

pub fn rounded_rect(ctx: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    ctx.new_sub_path();
    ctx.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    ctx.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    ctx.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    ctx.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
    ctx.close_path();
}

pub fn fill_rounded(ctx: &Context, x: f64, y: f64, w: f64, h: f64, r: f64, c: Rgba) {
    rounded_rect(ctx, x, y, w, h, r);
    set(ctx, c);
    let _ = ctx.fill();
}

/// Integer-aligned stroke geometry (2026-12-28 real-HW defect:
/// "pixelated window borders"). Callers pass the OUTER rect of
/// the border; the path is inset by half the line width so the
/// stroke spans exactly [x, x+width] on each edge. The old code
/// honoured fractional caller offsets verbatim (the WM passed
/// 0.5,0.5,w-1,h-1, double-insetting to a path at 1.0 whose 1 px
/// stroke covered 0.5..1.5), so cairo AA smeared every hairline
/// across two pixel columns — grey, uneven, "pixelated" edges.
/// Snapping the outer rect and the width to whole pixels makes
/// a 1 px border land on exactly one pixel column/row in every
/// caller (window frame, Dock card, popups) with no fractional
/// upscale/AA blur; frame callers pass the true outer rect.
/// Returns (path_x, path_y, path_w, path_h, line_width).
pub fn crisp_stroke_geometry(x: f64, y: f64, w: f64, h: f64, width: f64) -> (f64, f64, f64, f64, f64) {
    let width = width.round().max(1.0);
    let (x, y) = (x.round(), y.round());
    let (w, h) = (w.round().max(width), h.round().max(width));
    (x + width / 2.0, y + width / 2.0, (w - width).max(0.0), (h - width).max(0.0), width)
}
pub fn stroke_rounded(ctx: &Context, x: f64, y: f64, w: f64, h: f64, r: f64, c: Rgba, width: f64) {
    let (px, py, pw, ph, width) = crisp_stroke_geometry(x, y, w, h, width);
    // Radius shrinks with the inset so the outer corner arc
    // keeps the caller's radius instead of bulging past it.
    let r = (r - width / 2.0).max(0.0);
    rounded_rect(ctx, px, py, pw, ph, r);
    set(ctx, c);
    ctx.set_line_width(width);
    let _ = ctx.stroke();
}

/// Aspect-preserving "contain" fit (2026-12-28 real-HW defect:
/// "icons stretched/cluttered"). Scales (src_w, src_h) by ONE
/// uniform factor to fit inside the destination box, centred,
/// never stretching one axis independently. Returns the
/// destination rect (x, y, w, h) the source content occupies.
/// Degenerate inputs yield the destination box itself.
pub fn contain_rect(src_w: f64, src_h: f64, dst_x: f64, dst_y: f64, dst_w: f64, dst_h: f64) -> (f64, f64, f64, f64) {
    if src_w <= 0.0 || src_h <= 0.0 || dst_w <= 0.0 || dst_h <= 0.0 {
        return (dst_x, dst_y, dst_w.max(0.0), dst_h.max(0.0));
    }
    let s = (dst_w / src_w).min(dst_h / src_h);
    let (w, h) = (src_w * s, src_h * s);
    (dst_x + (dst_w - w) / 2.0, dst_y + (dst_h - h) / 2.0, w, h)
}

/// Fraction of an icon slot the visible (alpha-trimmed) content
/// may occupy. Trim normalisation used to scale content to
/// 100% of the slot, so padded pack icons touched their
/// neighbours and the Dock read cluttered; 0.92 keeps a
/// consistent breathing margin while staying optically even.
pub const ICON_CONTENT_FRACTION: f64 = 0.92;

/// r100fix1 (owner: "Chrome open, its icons far too big"):
/// fraction of the slot an icon's SOLID body (alpha > 160)
/// may occupy. Measured through IconCache at a 200 px slot
/// (examples/icon_optical_measure): pack tiles (WhiteSur
/// google-chrome/firefox/settings/terminal) paint a solid
/// body of 160 px = 80% of slot, because their canvas
/// carries padding + soft shadow that the alpha>8 trim
/// counts as content. A full-bleed foreign icon (Chrome's
/// product-logo PNG, PWA icons, hicolor art) has no such
/// padding, so trim normalisation alone painted its solid
/// body at 92% of slot — 15% wider, ~32% more area than
/// every neighbour. Cap the solid body at 80% (the pack's own
/// painted size): full-bleed icons shrink to match.
pub const ICON_SOLID_FRACTION: f64 = 0.80;

/// Icon draw scale for a slot: trim-box contain scale,
/// capped so the solid body never exceeds
/// ICON_SOLID_FRACTION of the slot. Returns (scale,
/// centre_on_solid): when the cap bites, centring must
/// follow the solid box, not the shadow-inclusive trim.
/// Pure.
///
/// r300fix batch1 (owner: Dock icons uneven sizes):
/// the solid cap is AREA-based — sqrt(solid_w*solid_h)
/// against the fraction — not per-dimension, so a wide
/// folder / tall Trash is not shrunk by its long axis
/// alone. r300fix3 (owner: Minder fallback icons
/// stretched): growth past the trim contain is capped
/// at ICON_CONTENT_FRACTION of the slot on BOTH axes —
/// the old 98% bound let portrait mimetype pages paint
/// 95-97% of the slot height (measured 94x122 in a
/// 128 slot) and tower over folders, reading as
/// stretched. Contain-fit square slot, uniform scale,
/// never past 92% on either axis.
pub fn icon_draw_scale(
    size: f64,
    trim: (f64, f64),
    solid: (f64, f64),
) -> (f64, bool) {
    let (_, _, dw, _) = contain_rect(
        trim.0.max(1.0), trim.1.max(1.0), 0.0, 0.0,
        size * ICON_CONTENT_FRACTION, size * ICON_CONTENT_FRACTION);
    let s_trim = dw / trim.0.max(1.0);
    // Hard bound: trim box never exceeds the contain
    // fraction of the slot on either axis.
    let s_max = (size * ICON_CONTENT_FRACTION / trim.0.max(1.0))
        .min(size * ICON_CONTENT_FRACTION / trim.1.max(1.0));
    if solid.0 <= 0.0 || solid.1 <= 0.0 {
        return (s_trim.min(s_max), false);
    }
    let s_cap = size * ICON_SOLID_FRACTION / (solid.0 * solid.1).sqrt();
    if s_cap < s_trim {
        (s_cap.min(s_max), true)
    } else {
        // Non-square trim reaches the contain bound on
        // its long axis; the area cap only shrinks
        // full-bleed icons, it never grows past contain.
        (s_cap.min(s_max).max(s_trim), s_cap > s_trim)
    }
}

/// The one modal scrim for the whole shell: BLACK at 0.32,
/// never a theme colour. 2026-12-21 owner screenshot (dark,
/// RDP/comp-off): the Log Out dialog sat in a thick opaque
/// grey slab, because four call sites scrimmed with
/// `colors.text` at 0.32 — near-white (#f5f5f7) in dark
/// mode, so "dimming" washed everything grey instead, and
/// in the panel's own override-redirect window that wash
/// was the only thing in the 16 px around the card. A scrim
/// dims what is under it in BOTH modes, so its colour is
/// not a token and not per-caller. In-window overlays only:
/// a dialog in its OWN window has nothing painted under a
/// scrim (comp-off there is no blending at all), so it must
/// be sized to its card and paint no scrim — see the panel
/// Log Out confirm and appkit's standalone sheets.
pub const SCRIM: Rgba = Rgba(0.0, 0.0, 0.0, 0.32);

/// Paint [`SCRIM`] over a rect of already-painted content.
pub fn paint_scrim(ctx: &Context, x: f64, y: f64, w: f64, h: f64) {
    set(ctx, SCRIM);
    ctx.rectangle(x, y, w, h);
    let _ = ctx.fill();
}

/// Soft drop shadow, drawn the way every macOS surface gets one:
/// the surface's silhouette is rendered once, blurred with a REAL
/// blur (the shared downscale blur, radius = the shadow_radius
/// token), and painted under the surface at shadow_alpha with the
/// shadow_offset_y token. One implementation for the whole shell —
/// Dock, menus, Control Hub, notifications, widgets, Mission
/// Control tiles — so direction, softness and strength can never
/// drift apart per component. (v0.0.9: replaces the layered-rects
/// approximation whose visible banding and per-caller radii the
/// owner flagged as "improper box shadowing"; all geometry comes
/// from the Metrics tokens, never from call sites.)
/// The margin every popup window must add around its visual
/// card so the token shadow renders IN FULL (v0.0.10, item K1 —
/// the owner's "cropped shadow everywhere": popup windows were
/// sized exactly to their content, so the shadow's blur, which
/// extends 2 × shadow_radius beyond the card plus the Y offset,
/// was clipped at the window edge on every popup in the shell).
///
/// The shared popup pattern, used by markhor-panel menus, Control
/// Center, Moonlight, notification banners, the Dock and the
/// desktop widgets:
///   * window size = card size + 2 × popup_margin on each axis,
///     window position shifted by −margin so the CARD lands
///     exactly where it did before;
///   * drawing happens translated by (margin, margin), so all
///     card-relative drawing code is unchanged;
///   * pointer coordinates are translated by −margin before
///     hit-testing; a click inside the margin is a click
///     OUTSIDE the card.
pub fn popup_margin(m: &markhor_theme::Metrics) -> i32 {
    // R186: shadow size 0 (slider minimum = off) or
    // alpha 0 means NO shadow and no margin — the old
    // formula kept a 7px transparent margin and
    // draw_shadow forced radius>=1, so the shadow
    // could never actually be turned off.
    if m.shadow_radius <= 0 || m.shadow_alpha <= 0.0 {
        return 0;
    }
    m.shadow_radius * 2 + m.shadow_offset_y.abs() + 2
}

/// The margin a popup should use RIGHT NOW (v0.0.14, item P1):
/// the full token margin while a compositor is active, and ZERO
/// when it is not. Without a compositor, an ARGB window's
/// transparent margin renders as an opaque BLACK box on the raw
/// framebuffer (the owner's v0.0.13 playtest: black boxes at menu
/// corners and around popups on his comp-off RDP session). With
/// margin 0 the card hugs the window and the border stroke every
/// popup already draws carries the edge instead of the shadow —
/// the draw_shadow call must be skipped too (guarded by
/// `mg > 0` at every call site). Item I5 fixed this for context
/// menus, the Dock and the widgets; P1 closes it for the panel
/// menus, Control Hub, Moonlight and notification banners.
pub fn popup_margin_live(m: &markhor_theme::Metrics, comp_off: bool) -> i32 {
    if comp_off {
        0
    } else {
        popup_margin(m)
    }
}

/// Rectangles approximating a rounded rect, for X Shape regions
/// (v0.0.53: the one shared construction; markhor-dock/markhor-wm carried
/// private copies).
pub fn rounded_shape_rects(x0: i32, y0: i32, w: i32, h: i32, r: i32) -> Vec<Rectangle> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let r = r.max(0).min(w / 2).min(h / 2);
    if r == 0 {
        return vec![Rectangle { x: x0 as i16, y: y0 as i16, width: w as u16, height: h as u16 }];
    }
    let inset = |dy: i32| -> i32 {
        let d = (r - dy) as f64;
        let v = r as f64 - (r as f64 * r as f64 - d * d).max(0.0).sqrt();
        v.ceil() as i32
    };
    let insets = |y: i32| -> (i32, i32) {
        let mut l = 0;
        if y < r {
            l = l.max(inset(y));
        }
        if y >= h - r {
            let dy = y - (h - r);
            l = l.max(inset(r - 1 - dy));
        }
        (l, l)
    };
    let mut out: Vec<Rectangle> = Vec::new();
    let mut y = 0;
    while y < h {
        let (l, rr) = insets(y);
        let mut y2 = y + 1;
        while y2 < h && insets(y2) == (l, rr) {
            y2 += 1;
        }
        out.push(Rectangle {
            x: (x0 + l) as i16,
            y: (y0 + y) as i16,
            width: (w - l - rr).max(0) as u16,
            height: (y2 - y) as u16,
        });
        y = y2;
    }
    out
}

// v0.0.53 (owner stale-partial-render defect): shape a popup
// window to its card's rounded rect — BOUNDING and INPUT — so
// the area outside the card (rounded corners, and comp-off the
// whole shadow margin, which no longer exists: mg == 0) shows
// whatever is ACTUALLY beneath the window. This replaces the
// comp-off wallpaper-backdrop painting (item P1/I5): painting
// the wallpaper slice behind a card was only correct over the
// desktop itself; over a window it painted a stale-looking
// wallpaper strip/slab where the semi-transparent shadow
// should have blended (owner screenshots 2026-12-12: Dock slab
// over Files, Control Hub strip). A bare server cannot
// blend, so comp-off the honest rendering is an opaque card
// with shaped corners and no shadow. Comp-on callers keep the
// full margin + shadow and do not shape (or shape to the
// margin-inclusive bounds, which is a no-op visually).
thread_local! {
    static SHAPED_CACHE: std::cell::RefCell<std::collections::HashMap<Window, (i32, i32, i32, i32, i32)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Bounding-shape rectangles last applied per window, so
    /// present_region can GC-clip drawing to them (0.1.1).
    static SHAPE_RECTS: std::cell::RefCell<std::collections::HashMap<Window, Vec<Rectangle>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Record a manually-applied bounding shape (Dock XFixes
/// path) so presents GC-clip to it too. Empty clears.
pub fn note_shape_rects(win: Window, rects: &[Rectangle]) {
    SHAPE_RECTS.with(|c| {
        let mut c = c.borrow_mut();
        if rects.is_empty() { c.remove(&win); } else { c.insert(win, rects.to_vec()); }
    });
}

/// 0.1.1 (real-server black Dock corners, root cause proven
/// on the failing host 2026-12-17): on Ubuntu 22.04's Xorg
/// 21.1.4 (Xvfb/xrdp path) a depth-32 shaped window's
/// DRAWING is not clipped by its bounding shape. The shape
/// rectangles were verifiably correct (XShapeGetRectangles:
/// rounded, corners excluded) yet every present repainted
/// the transparent corners pure black — through remap,
/// desktop clears, dropping backing store, and direct
/// PutImage alike. Newer Xorg (21.1.12, the local proof
/// host) clips correctly, which is exactly why local proofs
/// never saw it. Defence in depth, correct on every server:
/// (1) present_region GC-clips drawing to the recorded
/// shape rectangles, so no present can write outside the
/// shape whatever the server does; (2) shaped windows get
/// background None + no backing store here, so the server
/// never fills exposed corners black either.
pub fn drop_backing_store(conn: &markhor_x11::Conn, win: Window) {
    let _ = conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new()
            .backing_store(BackingStore::NOT_USEFUL)
            .background_pixmap(0u32), // None: never fill corners
    );
}

pub fn shape_window_rounded(conn: &markhor_x11::Conn, win: Window, x: i32, y: i32, w: i32, h: i32, radius: f64) {
    use x11rb::protocol::shape::{self, SK, SO};
    use x11rb::protocol::xproto::ClipOrdering;
    // Cache: re-issuing an identical shape generates Expose
    // events and full repaints (Moonlight typing repaint
    // regression, v0.0.53 perf gate). Same geometry = no-op.
    let key = (x, y, w, h, radius.round() as i32);
    let unchanged = SHAPED_CACHE.with(|c| c.borrow().get(&win) == Some(&key));
    if unchanged {
        return;
    }
    SHAPED_CACHE.with(|c| { c.borrow_mut().insert(win, key); });
    drop_backing_store(conn, win);
    let rects = rounded_shape_rects(x, y, w, h, radius.round() as i32);
    if rects.is_empty() {
        return;
    }
    note_shape_rects(win, &rects);
    for kind in [SK::BOUNDING, SK::INPUT] {
        let _ = shape::rectangles(conn, SO::SET, kind, ClipOrdering::UNSORTED, win, 0, 0, &rects);
    }
}

/// v0.0.211 (owner black Dock corners): forget the shaped
/// cache entry without touching the server shape. Callers
/// that clear a shape by hand (Dock auto-hide mask) MUST
/// call this, or the next shape_window_rounded with the
/// same geometry is a cache-hit no-op and the window keeps
/// square black corners comp-off.
pub fn forget_shaped_cache(win: Window) {
    SHAPED_CACHE.with(|c| { c.borrow_mut().remove(&win); });
}

/// Shape only BOUNDING to the rounded rect, leaving INPUT
/// to the caller (Dock owns a wider input shape).
pub fn shape_window_rounded_bounding(conn: &markhor_x11::Conn, win: Window, x: i32, y: i32, w: i32, h: i32, radius: f64) {
    use x11rb::protocol::shape::{self, SK, SO};
    use x11rb::protocol::xproto::ClipOrdering;
    let key = (x, y, w, h, radius.round() as i32);
    let unchanged = SHAPED_CACHE.with(|c| c.borrow().get(&win) == Some(&key));
    if unchanged { return; }
    SHAPED_CACHE.with(|c| { c.borrow_mut().insert(win, key); });
    drop_backing_store(conn, win);
    let rects = rounded_shape_rects(x, y, w, h, radius.round() as i32);
    if rects.is_empty() { return; }
    note_shape_rects(win, &rects);
    let _ = shape::rectangles(conn, SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects);
}

/// Shape a window to an explicit rect list (r300fix
/// batch3: genie snapshot overlay comp-off — the funnel
/// silhouette, so transparent corners never render as
/// black triangles without a compositor).
pub fn shape_window_rects(conn: &markhor_x11::Conn, win: Window, rects: &[(i32, i32, i32, i32)]) {
    use x11rb::protocol::shape::{self, SK, SO};
    use x11rb::protocol::xproto::ClipOrdering;
    let rects: Vec<Rectangle> = rects.iter()
        .filter(|(_, _, w, h)| *w > 0 && *h > 0)
        .map(|(x, y, w, h)| Rectangle {
            x: *x as i16, y: *y as i16,
            width: (*w).min(32767) as u16, height: (*h).min(32767) as u16,
        })
        .collect();
    if rects.is_empty() {
        return;
    }
    drop_backing_store(conn, win);
    note_shape_rects(win, &rects);
    for kind in [SK::BOUNDING, SK::INPUT] {
        let _ = shape::rectangles(conn, SO::SET, kind, ClipOrdering::UNSORTED, win, 0, 0, &rects);
    }
}

/// Remove any BOUNDING/INPUT shape (back to the full rectangle).
pub fn clear_window_shape(conn: &markhor_x11::Conn, win: Window) {
    use x11rb::protocol::shape::{self, SK, SO};
    SHAPED_CACHE.with(|c| { c.borrow_mut().remove(&win); });
    note_shape_rects(win, &[]);
    for kind in [SK::BOUNDING, SK::INPUT] {
        let _ = shape::mask(conn, SO::SET, kind, win, 0, 0, 0u32);
    }
}

pub fn draw_shadow(ctx: &Context, m: &markhor_theme::Metrics, x: f64, y: f64, w: f64, h: f64, r: f64) {
    if m.shadow_radius <= 0 || m.shadow_alpha <= 0.0 {
        return; // R186 shadow off means off
    }
    let radius = m.shadow_radius.max(1);
    let pad = (radius as f64 * 2.0).ceil();
    // R83: the blurred silhouette depends only on geometry +
    // radius, yet every magnification frame repainted the
    // Dock card node and re-blurred the whole bar (draw p99
    // 21 ms debug). Single-entry cache; a size change during
    // glide re-blurs once per distinct size, settled frames
    // and every other shadow caller hit the cache.
    thread_local! {
        // r300fix batch3: small multi-entry cache — a process
        // painting two shadow sizes alternately (panel menu +
        // confirm card, widgets stack) thrashed the single
        // entry and re-blurred every frame.
        static SHADOW_CACHE: std::cell::RefCell<Vec<((i32, i32, i32, i32), ImageSurface)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = (w.round() as i32, h.round() as i32, r.round() as i32, radius);
    let blurred = SHADOW_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((_, surf)) = c.iter().find(|(k, _)| *k == key) {
            return surf.clone();
        }
        let sw = (w + pad * 2.0).max(1.0) as i32;
        let sh = (h + pad * 2.0).max(1.0) as i32;
        let sil = new_surface(sw, sh);
        {
            let sctx = Context::new(&sil).unwrap();
            fill_rounded(&sctx, pad, pad, w, h, r, Rgba(0.0, 0.0, 0.0, 1.0));
        }
        sil.flush();
        // r300fix batch3: real gaussian blur, not the frost
        // downscale (black-band root cause, see
        // blur_surface_gauss).
        let blurred = blur_surface_gauss(&sil, radius);
        if c.len() >= 8 { c.remove(0); }
        c.push((key, blurred.clone()));
        blurred
    });
    ctx.save().unwrap();
    ctx.translate(x - pad, y - pad + m.shadow_offset_y as f64);
    let _ = ctx.set_source_surface(&blurred, 0.0, 0.0);
    let _ = ctx.paint_with_alpha(m.shadow_alpha.clamp(0.0, 1.0));
    ctx.restore().unwrap();
}

pub fn vertical_gradient(ctx: &Context, x: f64, y: f64, w: f64, h: f64, top: Rgba, bottom: Rgba) {
    let g = cairo::LinearGradient::new(0.0, y, 0.0, y + h);
    g.add_color_stop_rgba(0.0, top.0, top.1, top.2, top.3);
    g.add_color_stop_rgba(1.0, bottom.0, bottom.1, bottom.2, bottom.3);
    ctx.rectangle(x, y, w, h);
    let _ = ctx.set_source(&g);
    let _ = ctx.fill();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Weight {
    Normal,
    Medium,
    Semibold,
    Bold,
}

/// Typography smoothing (mac-resemblance batch 8).
///
/// markhor-render's text entry points deliberately do not
/// take Metrics (hundreds of call sites), so the effective
/// smoothing tokens are cached here and refreshed from the
/// same theme/metrics files LiveTheme watches. The check is
/// throttled to 200 ms and keyed by mtime; ordinary text
/// layout does no file I/O. `system` maps to Cairo's
/// Default options, preserving the pre-batch-8
/// fontconfig/Pango behaviour exactly.
#[derive(Clone, PartialEq)]
struct TextSmoothing {
    antialias: String,
    hinting: String,
    subpixel_order: String,
}

impl Default for TextSmoothing {
    fn default() -> Self {
        Self {
            antialias: "system".into(),
            hinting: "system".into(),
            subpixel_order: "rgb".into(),
        }
    }
}

impl From<&Metrics> for TextSmoothing {
    fn from(m: &Metrics) -> Self {
        let mut m = m.clone();
        m.normalize_text_smoothing();
        Self {
            antialias: m.text_antialias,
            hinting: m.text_hinting,
            subpixel_order: m.text_subpixel_order,
        }
    }
}

fn cairo_antialias(v: &str) -> cairo::Antialias {
    match v {
        "gray" => cairo::Antialias::Gray,
        "subpixel" => cairo::Antialias::Subpixel,
        "none" => cairo::Antialias::None,
        _ => cairo::Antialias::Default,
    }
}

fn cairo_hint_style(v: &str) -> cairo::HintStyle {
    match v {
        "none" => cairo::HintStyle::None,
        "slight" => cairo::HintStyle::Slight,
        "medium" => cairo::HintStyle::Medium,
        "full" => cairo::HintStyle::Full,
        _ => cairo::HintStyle::Default,
    }
}

fn cairo_subpixel_order(v: &str) -> cairo::SubpixelOrder {
    match v {
        "bgr" => cairo::SubpixelOrder::Bgr,
        "vrgb" => cairo::SubpixelOrder::Vrgb,
        "vbgr" => cairo::SubpixelOrder::Vbgr,
        _ => cairo::SubpixelOrder::Rgb,
    }
}

fn apply_smoothing(ctx: &Context, smoothing: &TextSmoothing) {
    if let Ok(mut fo) = cairo::FontOptions::new() {
        fo.set_antialias(cairo_antialias(&smoothing.antialias));
        fo.set_hint_style(cairo_hint_style(&smoothing.hinting));
        fo.set_subpixel_order(cairo_subpixel_order(&smoothing.subpixel_order));
        ctx.set_font_options(&fo);
    }
}

/// Public seam for tests/proofs and any caller that already
/// has Metrics: apply exactly the options make_layout uses.
pub fn apply_text_smoothing(ctx: &Context, metrics: &Metrics) {
    apply_smoothing(ctx, &TextSmoothing::from(metrics));
}

struct SmoothingCache {
    value: TextSmoothing,
    theme_mtime: Option<std::time::SystemTime>,
    metrics_mtime: Option<std::time::SystemTime>,
    last_check: Option<std::time::Instant>,
}

fn smoothing_mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

fn current_text_smoothing() -> TextSmoothing {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<SmoothingCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(SmoothingCache {
        value: TextSmoothing::default(),
        theme_mtime: None,
        metrics_mtime: None,
        last_check: None,
    }));
    let Ok(mut cache) = cache.lock() else {
        return TextSmoothing::default();
    };
    let now = std::time::Instant::now();
    let due = cache.last_check
        .map(|t| now.duration_since(t) >= std::time::Duration::from_millis(200))
        .unwrap_or(true);
    if due {
        cache.last_check = Some(now);
        let theme_path = markhor_core::config_file("theme.toml");
        let metrics_path = markhor_core::config_file("metrics.toml");
        let theme_mtime = smoothing_mtime(&theme_path);
        let metrics_mtime = smoothing_mtime(&metrics_path);
        if cache.theme_mtime != theme_mtime || cache.metrics_mtime != metrics_mtime {
            cache.theme_mtime = theme_mtime;
            cache.metrics_mtime = metrics_mtime;
            cache.value = TextSmoothing::from(&markhor_theme::Theme::load().metrics());
        }
    }
    cache.value.clone()
}

thread_local! {
    /// Calendar-tile text is painted into a transparent
    /// raster where subpixel fringes show; that one surface
    /// keeps grayscale AA regardless of the global choice.
    static FORCE_GRAY_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn with_gray_text<T>(f: impl FnOnce() -> T) -> T {
    FORCE_GRAY_TEXT.with(|flag| {
        let old = flag.replace(true);
        let out = f();
        flag.set(old);
        out
    })
}

fn apply_current_text_smoothing(ctx: &Context) {
    let mut smoothing = current_text_smoothing();
    if FORCE_GRAY_TEXT.with(|flag| flag.get()) {
        smoothing.antialias = "gray".into();
    }
    apply_smoothing(ctx, &smoothing);
}

fn pango_weight(w: Weight) -> pango::Weight {
    match w {
        Weight::Normal => pango::Weight::Normal,
        Weight::Medium => pango::Weight::Medium,
        Weight::Semibold => pango::Weight::Semibold,
        Weight::Bold => pango::Weight::Bold,
    }
}

/// Phase 6 i18n: family with the locale script fallback
/// chain appended (Nastaleeq first for Urdu — core::i18n).
/// Locale is read once per process; LTR locales return the
/// family untouched, so the common path allocates nothing.
fn resolved_family<'a>(family: &'a str, text: &str) -> std::borrow::Cow<'a, str> {
    use std::sync::OnceLock;
    static LOCALE: OnceLock<Option<markhor_core::i18n::Locale>> = OnceLock::new();
    let locale = LOCALE.get_or_init(markhor_core::i18n::current_locale);
    match locale {
        Some(l) if l.is_rtl() => std::borrow::Cow::Owned(
            markhor_core::i18n::font_fallback_chain(Some(l), family)),
        // R29: script chain by content too — Urdu text
        // under an English locale still gets Nastaleeq.
        _ if text.is_ascii() => std::borrow::Cow::Borrowed(family),
        _ => {
            let chain = markhor_core::i18n::font_chain_for_text(text, family);
            if chain == family {
                std::borrow::Cow::Borrowed(family)
            } else {
                std::borrow::Cow::Owned(chain)
            }
        }
    }
}

/// Flatten text to ONE display line: explicit newlines and
/// other control characters become spaces, runs of blanks
/// collapse. r300fix5 (owner Console photo): pango's
/// set_height(-1) ellipsize does NOT cap explicit '\n'
/// paragraphs — a multiline journal message (systemd-coredump
/// stack trace) laid out 5 lines / 105 px of ink inside a
/// 24 px row, centred over its neighbours, garbled stacking.
/// Every single-line box below runs its text through this, so
/// no caller can reintroduce the overlap class.
pub fn single_line(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut last_space = true; // also trims the head
    for ch in text.chars() {
        if ch.is_control() || ch == ' ' {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    std::borrow::Cow::Owned(out)
}

pub fn make_layout(ctx: &Context, family: &str, size: f64, weight: Weight, text: &str) -> pango::Layout {
    apply_current_text_smoothing(ctx);
    let layout = pangocairo::functions::create_layout(ctx);
    let mut desc = pango::FontDescription::new();
    desc.set_family(&resolved_family(family, text));
    desc.set_size((size * pango::SCALE as f64) as i32);
    desc.set_weight(pango_weight(weight));
    layout.set_font_description(Some(&desc));
    layout.set_text(text);
    // R29: paragraph direction from the first strong
    // character (UAX#9 P2/P3). Without it an Urdu sentence
    // was laid out as an LTR paragraph: trailing
    // punctuation/numbers landed on the wrong side and
    // ellipsize cut the visual head instead of the tail.
    layout.set_auto_dir(true);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}

/// R29: visual caret x for a byte index in `text`, from
/// Pango's bidi-aware cursor position. The old
/// prefix-width measure puts the caret at the wrong end
/// of RTL text (typing Urdu appends at the visual left,
/// caret painted at the visual right).
pub fn caret_x(ctx: &Context, family: &str, size: f64, weight: Weight, text: &str, byte_index: usize) -> f64 {
    let layout = make_layout(ctx, family, size, weight, text);
    let idx = byte_index.min(text.len()) as i32;
    let (strong, _weak) = layout.cursor_pos(idx);
    strong.x() as f64 / pango::SCALE as f64
}

pub fn text_size(ctx: &Context, family: &str, size: f64, weight: Weight, text: &str) -> (f64, f64) {
    let layout = make_layout(ctx, family, size, weight, text);
    let (w, h) = layout.pixel_size();
    (w as f64, h as f64)
}

/// Draw text with its top-left at (x, y). Returns the pixel width used.
pub fn draw_text(ctx: &Context, x: f64, y: f64, family: &str, size: f64, weight: Weight, color: Rgba, text: &str) -> f64 {
    let layout = make_layout(ctx, family, size, weight, text);
    set(ctx, color);
    ctx.move_to(x, y);
    pangocairo::functions::show_layout(ctx, &layout);
    layout.pixel_size().0 as f64
}

/// Measured text geometry (item M1, v0.0.10): the INK extents of
/// a single-line string plus its baseline and the font's
/// ascent/descent, all relative to the layout origin draw_text
/// uses. Control text must be placed from THESE numbers, never
/// from hand-tuned offsets — that class of offset is why labels
/// sat visibly off-centre in buttons, inputs, rows and menus
/// across every app (they all share this drawing code).
/// Returns (ink_x, ink_y, ink_w, ink_h, baseline, ascent, descent).
pub fn text_ink(ctx: &Context, family: &str, size: f64, weight: Weight, text: &str) -> (f64, f64, f64, f64, f64, f64, f64) {
    let layout = make_layout(ctx, family, size, weight, text);
    let (ink, _) = layout.pixel_extents();
    let baseline = layout.baseline() as f64 / pango::SCALE as f64;
    let mt = layout.context().metrics(layout.font_description().as_ref(), None);
    let (ascent, descent) = (
        mt.ascent() as f64 / pango::SCALE as f64,
        mt.descent() as f64 / pango::SCALE as f64,
    );
    (ink.x() as f64, ink.y() as f64, ink.width() as f64, ink.height() as f64, baseline, ascent, descent)
}

/// The layout-origin Y that centres the text's INK vertically in
/// the box (box_y, box_y + box_h).
pub fn vcenter_origin_y(ctx: &Context, family: &str, size: f64, weight: Weight, text: &str, box_y: f64, box_h: f64) -> f64 {
    let (_, ink_y, _, ink_h, _, _, _) = text_ink(ctx, family, size, weight, text);
    box_y + (box_h - ink_h) / 2.0 - ink_y
}

/// Draw single-line text with its ink vertically centred in the
/// box span (box_y, box_h), left edge at x. Returns the text
/// BASELINE in surface coordinates (for caret alignment).
pub fn draw_text_vcenter(ctx: &Context, x: f64, box_y: f64, box_h: f64, family: &str, size: f64, weight: Weight, color: Rgba, text: &str) -> f64 {
    let text = &single_line(text);
    let (_, _, _, _, baseline, _, _) = text_ink(ctx, family, size, weight, text);
    let oy = vcenter_origin_y(ctx, family, size, weight, text, box_y, box_h);
    draw_text(ctx, x, oy, family, size, weight, color, text);
    oy + baseline
}

/// draw_text_box with ink-centred vertical placement: the text
/// (ellipsised to w, optionally horizontally centred) has its
/// ink vertically centred in (box_y, box_y + box_h).
pub fn draw_text_box_vcenter(ctx: &Context, x: f64, box_y: f64, w: f64, box_h: f64, family: &str, size: f64, weight: Weight, color: Rgba, text: &str, center: bool) {
    let layout = make_layout(ctx, family, size, weight, &single_line(text));
    layout.set_width((w * pango::SCALE as f64) as i32);
    // v0.0.227 (owner Language screenshot): this is a
    // SINGLE-line box. Without a line cap pango wrapped
    // long/multi-line text (raw pkexec stderr in the
    // Settings status band) into 3 lines and the whole
    // ink block was centred in the 24 px box, clipping
    // above and below. Cap at one line and ellipsise
    // the end so ink can never overflow the box
    // vertically; wrapped text belongs in
    // draw_text_multiline.
    layout.set_height(-1);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    if center {
        layout.set_alignment(pango::Alignment::Center);
    }
    let (ink, _) = layout.pixel_extents();
    let oy = box_y + (box_h - ink.height() as f64) / 2.0 - ink.y() as f64;
    set(ctx, color);
    ctx.move_to(x, oy);
    pangocairo::functions::show_layout(ctx, &layout);
}

/// R256 global search highlighting: byte range of the
/// first case-insensitive `query` match in `text`, or
/// None. Filtered lists (Notes, Contacts, Fonts) showed
/// matches with no mark of WHY they matched — Spotlight/
/// Finder highlight the matched run. Pure.
pub fn search_match_range(text: &str, query: &str) -> Option<(usize, usize)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let lower = text.to_lowercase();
    let start = lower.find(&q)?;
    // Byte offsets in the lowercased string match the
    // original for the scripts these lists carry; guard
    // char boundaries so a fold-expanding char (İ) can
    // never slice mid-char.
    let end = start + q.len();
    if text.is_char_boundary(start) && text.is_char_boundary(end.min(text.len())) {
        Some((start, end.min(text.len())))
    } else {
        None
    }
}

/// draw_text_box_vcenter with the search-match run
/// highlighted behind the ink (accent wash). No match,
/// empty query, or text that would ellipsise (match may
/// be cut) paints exactly as draw_text_box_vcenter.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_box_vcenter_highlighted(ctx: &Context, x: f64, box_y: f64, w: f64, box_h: f64, family: &str, size: f64, weight: Weight, color: Rgba, highlight: Rgba, text: &str, query: &str) {
    if let Some((a, b)) = search_match_range(text, query) {
        let (full_w, _) = text_size(ctx, family, size, weight, text);
        if (full_w as f64) <= w {
            let (pre_w, _) = text_size(ctx, family, size, weight, &text[..a]);
            let (match_w, _) = text_size(ctx, family, size, weight, &text[a..b]);
            let pad = 2.0;
            fill_rounded(ctx, x + pre_w as f64 - pad, box_y + 2.0,
                match_w as f64 + pad * 2.0, (box_h - 4.0).max(4.0), 3.0, highlight);
        }
    }
    draw_text_box_vcenter(ctx, x, box_y, w, box_h, family, size, weight, color, text, false);
}

/// v0.0.31 shared text/row geometry. Every list, sidebar, menu
/// and control row in the shell lays out through these helpers
/// (tokens in markhor-theme Metrics) instead of per-app constants —
/// the owner defect class was text touching the selection
/// bubble's border and uneven vertical centring, re-invented
/// slightly differently in every app.
///
/// Line height for `size` text: size x line_height_factor.
/// Use for stacked-label advances and multi-line row sizing;
/// add paragraph_spacing between paragraphs.
pub fn line_height(m: &markhor_theme::Metrics, size: f64) -> f64 {
    size * m.line_height_factor.max(1.0)
}

/// Minimum height of a single-line row holding `size` text:
/// one line plus row_padding_y above and below. A selection
/// bubble inside such a row keeps at least selection_padding_y
/// of clearance around ink-centred text.
pub fn min_list_row_height(m: &markhor_theme::Metrics, size: f64) -> f64 {
    line_height(m, size) + 2.0 * m.row_padding_y.max(0) as f64
}

/// Minimum inset of text ink from a selection bubble's edge
/// (the selection_padding_x token, as f64).
pub fn text_inset_x(m: &markhor_theme::Metrics) -> f64 {
    m.selection_padding_x.max(0) as f64
}

/// Geometry of one list/sidebar/menu row, computed from the
/// metrics tokens by [`list_row_layout`]. All coordinates are
/// in the caller's surface space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowLayout {
    /// Selection/hover bubble rect: inset from the row rect so
    /// row content keeps row_padding_x from the row edge and
    /// selection_padding_x from the bubble edge.
    pub bubble_x: f64,
    pub bubble_y: f64,
    pub bubble_w: f64,
    pub bubble_h: f64,
    /// Icon/tile rect (square, icon_size px), vertically centred
    /// in the row; meaningful only when has_icon was true.
    pub icon_x: f64,
    pub icon_y: f64,
    pub icon_size: f64,
    /// Left edge for the title text. Guaranteed
    /// text_x - bubble_x >= selection_padding_x (8 by default),
    /// with or without an icon.
    pub text_x: f64,
    /// Width available to title/subtitle text before the right
    /// selection_padding_x inset of the bubble — ellipsise to
    /// this (draw_text_box_vcenter) so text never touches the
    /// bubble's right border either.
    pub text_max_w: f64,
    /// Row vertical centre: centre icon and text ink on this
    /// (draw_text_vcenter with box (bubble_y, bubble_h) does).
    pub center_y: f64,
}

/// Lay out a list/sidebar/menu row from the metrics tokens.
///
/// (x, y, w, h) is the full row/hit rect. The bubble insets by
/// max(row_padding_x - selection_padding_x, 4) horizontally and
/// max(row_padding_y - selection_padding_y, 1) vertically, so
/// with the defaults (row 10/5, selection 8/4) the bubble sits
/// 4px / 1px inside the row and content starts 12px from the
/// row edge, 8px from the bubble edge. An icon sits at that
/// content inset, vertically centred; text follows it after a
/// spacing_sm gap. Subtitle text uses the same text_x /
/// text_max_w as the title (even left edge, owner defect).
/// Draw the bubble with [`draw_selection_bubble`], the title
/// with draw_text_box_vcenter(ctx, text_x, bubble_y,
/// text_max_w, bubble_h, ...) for ink-centred text.
pub fn list_row_layout(
    m: &markhor_theme::Metrics,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    has_icon: bool,
    icon_size: f64,
) -> RowLayout {
    let sel_x = text_inset_x(m);
    let inset_x = (m.row_padding_x as f64 - sel_x).max(4.0);
    let inset_y = (m.row_padding_y as f64 - m.selection_padding_y.max(0) as f64).max(1.0);
    let bubble_x = x + inset_x;
    let bubble_y = y + inset_y;
    let bubble_w = (w - 2.0 * inset_x).max(0.0);
    let bubble_h = (h - 2.0 * inset_y).max(0.0);
    let icon_size = if has_icon { icon_size.max(0.0) } else { 0.0 };
    let icon_x = bubble_x + sel_x;
    let icon_y = y + (h - icon_size) / 2.0;
    let text_x = if has_icon {
        icon_x + icon_size + m.spacing_sm.max(0) as f64
    } else {
        bubble_x + sel_x
    };
    let text_max_w = (bubble_x + bubble_w - sel_x - text_x).max(0.0);
    RowLayout {
        bubble_x,
        bubble_y,
        bubble_w,
        bubble_h,
        icon_x,
        icon_y,
        icon_size,
        text_x,
        text_max_w,
        center_y: y + h / 2.0,
    }
}

/// Draw a selection/hover bubble (rounded rect at the
/// selection_radius token unless the caller passes its own
/// radius). Pair with [`list_row_layout`] so the text inset
/// guarantee holds.
pub fn draw_selection_bubble(ctx: &Context, x: f64, y: f64, w: f64, h: f64, radius: f64, color: Rgba) {
    fill_rounded(ctx, x, y, w, h, radius, color);
}

/// Draw text clipped/ellipsised to max_w, optionally centred in the box.
pub fn draw_text_box(
    ctx: &Context,
    x: f64,
    y: f64,
    max_w: f64,
    family: &str,
    size: f64,
    weight: Weight,
    color: Rgba,
    text: &str,
    center: bool,
) -> f64 {
    let layout = make_layout(ctx, family, size, weight, &single_line(text));
    layout.set_width((max_w * pango::SCALE as f64) as i32);
    // R251: single-line box — cap at one line and ellipsise
    // the end, as draw_text_box_vcenter already did. Without
    // this pango hard-clipped at max_w with no ellipsis, so
    // truncated labels read as cut-off text, not truncation.
    layout.set_height(-1);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    if center {
        layout.set_alignment(pango::Alignment::Center);
    }
    set(ctx, color);
    ctx.move_to(x, y);
    pangocairo::functions::show_layout(ctx, &layout);
    layout.pixel_size().0 as f64
}

/// Draw text wrapped into at most `max_lines` lines inside `max_w`
/// (`max_lines <= 0` wraps without a line cap and never
/// ellipsises — v0.0.161, for full-width note lines whose
/// neighbours shift by the wrapped height),
/// ellipsising the final line — the macOS Markpad label rule,
/// enforced by pango itself (wrap WordChar + line-count height +
/// End ellipsis), so a label can NEVER overflow its box or overlap
/// a neighbour at any size (v0.0.9, item E; replaces the hand-rolled
/// word wrapper in markhor-launcher, whose char-chop loop produced
/// mid-word cuts like "ImageMagick (color depth=q…"). Returns the
/// pixel height used.
pub fn draw_text_multiline(
    ctx: &Context,
    x: f64,
    y: f64,
    max_w: f64,
    family: &str,
    size: f64,
    weight: Weight,
    color: Rgba,
    text: &str,
    max_lines: i32,
    center: bool,
) -> f64 {
    let layout = make_layout(ctx, family, size, weight, text);
    layout.set_width((max_w * pango::SCALE as f64) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    if max_lines > 0 {
        layout.set_height(-max_lines);
        layout.set_ellipsize(pango::EllipsizeMode::End);
    } else {
        layout.set_ellipsize(pango::EllipsizeMode::None);
    }
    if center {
        layout.set_alignment(pango::Alignment::Center);
    }
    set(ctx, color);
    ctx.move_to(x, y);
    pangocairo::functions::show_layout(ctx, &layout);
    layout.pixel_size().1 as f64
}

/// Measured height of `text` wrapped into `max_w` at most
/// `max_lines` lines (v0.0.16): the sizing half of
/// draw_text_multiline, so auto-height surfaces (notification
/// banners) can size their window to the wrapped body instead
/// of ellipsising it into a fixed-height card. Returns
/// (height_px, line_count, truncated) — truncated is true when
/// the text needs more than max_lines.
pub fn wrapped_text_height(
    ctx: &Context,
    max_w: f64,
    family: &str,
    size: f64,
    weight: Weight,
    text: &str,
    max_lines: i32,
) -> (f64, i32, bool) {
    let layout = make_layout(ctx, family, size, weight, text);
    layout.set_width((max_w * pango::SCALE as f64) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_ellipsize(pango::EllipsizeMode::None);
    let lines = layout.line_count();
    if max_lines > 0 {
        layout.set_height(-max_lines);
        layout.set_ellipsize(pango::EllipsizeMode::End);
    }
    (
        layout.pixel_size().1 as f64,
        if max_lines > 0 { lines.min(max_lines) } else { lines },
        max_lines > 0 && lines > max_lines,
    )
}

/// Measured wrapped-text geometry (v0.0.138): the
/// sizing half of draw_text_multiline including the
/// wrapped layout's INK extents, so an auto-height
/// card can place the wrapped block below its title
/// and grow to keep a bottom margin under the ink
/// (wrapped_text_height reports only the layout
/// height). Returns (height_px, line_count,
/// truncated, ink_top, ink_bottom) with the ink
/// extents relative to the layout origin
/// draw_text_multiline uses.
pub fn wrapped_text_geometry(
    ctx: &Context,
    max_w: f64,
    family: &str,
    size: f64,
    weight: Weight,
    text: &str,
    max_lines: i32,
) -> (f64, i32, bool, f64, f64) {
    let layout = make_layout(ctx, family, size, weight, text);
    layout.set_width((max_w * pango::SCALE as f64) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_ellipsize(pango::EllipsizeMode::None);
    let lines = layout.line_count();
    if max_lines > 0 {
        layout.set_height(-max_lines);
        layout.set_ellipsize(pango::EllipsizeMode::End);
    }
    let (ink, _) = layout.pixel_extents();
    (
        layout.pixel_size().1 as f64,
        if max_lines > 0 { lines.min(max_lines) } else { lines },
        max_lines > 0 && lines > max_lines,
        ink.y() as f64,
        (ink.y() + ink.height()) as f64,
    )
}

/// Present a rendered ARGB surface onto an X drawable with PutImage,
/// converting to BGRx when the drawable is depth 24. Sent in row strips so
/// fullscreen surfaces stay under the max request length.
///
/// v0.0.28 hot-path: depth + GC are cached per drawable (a drawable's
/// depth never changes; the old code paid a GetGeometry round-trip
/// plus create/free GC on EVERY present — every animation frame of
/// every surface). Depth-32 strips go out zero-copy from the cairo
/// buffer; depth-24 conversion writes into one reused buffer.
pub fn present(conn: &markhor_x11::Conn, drawable: u32, surface: &mut ImageSurface, dx: i16, dy: i16) {
    let (w, h) = (surface.width(), surface.height());
    present_region(conn, drawable, surface, dx, dy, 0, 0, w, h);
}

/// Present only a sub-rectangle of the surface (v0.0.28: the WM
/// titlebar strip instead of the whole frame surface on every
/// drag motion). (sx, sy, w, h) is the source rect; (dx, dy) where
/// it lands on the drawable.
#[allow(clippy::too_many_arguments)]
pub fn present_region(
    conn: &markhor_x11::Conn,
    drawable: u32,
    surface: &mut ImageSurface,
    dx: i16,
    dy: i16,
    sx: i32,
    sy: i32,
    w: i32,
    h: i32,
) {
    let _ = surface.flush();
    let (sw, sh) = (surface.width(), surface.height());
    let sx = sx.clamp(0, sw.max(1) - 1);
    let sy = sy.clamp(0, sh.max(1) - 1);
    let w = w.min(sw - sx).max(0);
    let h = h.min(sh - sy).max(0);
    if w == 0 || h == 0 {
        return;
    }
    // Perf instrumentation: MARKHOR_PERF_STATS=<file> appends one line
    // per present (unix_ms pid drawable w h) for scripts/perf-suite.py.
    // Env lookup is cached; zero cost when unset.
    {
        // Cached append handle: opening the stats file per
        // present distorted the very frame times it measures
        // (perf 2026-12-23, 1225 presents in one Files scroll).
        use std::sync::{Mutex, OnceLock};
        static STATS: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
        if let Some(f) = STATS.get_or_init(|| {
            std::env::var("MARKHOR_PERF_STATS").ok().and_then(|path| {
                std::fs::OpenOptions::new().create(true).append(true).open(path)
                    .ok().map(Mutex::new)
            })
        }) {
            use std::io::Write;
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            if let Ok(mut f) = f.lock() {
                let line = format!("{} {} {:#x} {} {}\n", ms, std::process::id(), drawable, w, h);
                let _ = f.write_all(line.as_bytes());
            }
        }
    }
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<u32, (u8, u32, u32, bool)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
        static BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(Vec::new());
    }
    let (depth, gc, root, is_window) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(&v) = c.get(&drawable) {
            return v;
        }
        let geo = markhor_x11::geometry(conn, drawable);
        let depth = geo.as_ref().map(|g| g.depth).unwrap_or(24);
        let root = geo.as_ref().map(|g| g.root).unwrap_or(0);
        // Pixmap drawables (shadow/mask construction) fail
        // GetWindowAttributes; real windows answer it.
        let is_window = conn
            .get_window_attributes(drawable)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some();
        let gc = conn.generate_id().unwrap_or(0);
        if gc != 0 {
            let _ = conn.create_gc(gc, drawable, &CreateGCAux::new().graphics_exposures(0));
        }
        c.insert(drawable, (depth, gc, root, is_window));
        (depth, gc, root, is_window)
    });
    if gc == 0 {
        return;
    }
    // v0.0.151 atomic present (comp-off only): PutImage strips
    // land in an offscreen pixmap first, then ONE CopyArea
    // moves the whole region onto the visible window. Direct
    // strip presents let RDP/capture sample a half-updated
    // window (top strips new, bottom strips old/exposed) —
    // part of the movement strobe on the owner's path.
    // Comp-on presents go to redirected backing pixmaps that
    // nobody sees until the compositor's back-buffered paint,
    // so they keep the direct path. Presented area (the perf
    // metric) is unchanged; the copy is server-side.
    let shape_rects = SHAPE_RECTS.with(|c| c.borrow().get(&drawable).cloned());
    // Shaped: direct present under a GC clip (staging pixmap
    // coordinates would not match the window-space clip).
    let atomic = shape_rects.is_none() && is_window && root != 0 && markhor_x11::comp_off(conn, root);
    if let Some(rects) = &shape_rects {
        let _ = conn.set_clip_rectangles(ClipOrdering::UNSORTED, gc, 0, 0, rects);
    }
    // Staging pixmap cached per drawable (perf 2026-12-23):
    // create+free per present region was two extra X requests
    // on every frame of every comp-off surface (1225 in one
    // Files scroll). Reused while it covers the region at the
    // same depth; grown on demand. The pixmap is a server
    // resource owned by this connection, so it stays valid
    // even if the drawable is recreated; depth is rechecked.
    thread_local! {
        static STAGING: std::cell::RefCell<std::collections::HashMap<u32, (u32, i32, i32, u8)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let staging: u32 = if atomic {
        STAGING.with(|c| {
            let mut c = c.borrow_mut();
            if let Some(&(pix, pw, ph, pd)) = c.get(&drawable) {
                if pd == depth && pw >= w && ph >= h {
                    return pix;
                }
                let _ = conn.free_pixmap(pix);
                c.remove(&drawable);
            }
            match conn.generate_id() {
                Ok(pix) if conn.create_pixmap(depth, pix, drawable, w as u16, h as u16).is_ok() => {
                    c.insert(drawable, (pix, w, h, depth));
                    pix
                }
                _ => 0,
            }
        })
    } else {
        0
    };
    let dest = if staging != 0 { staging } else { drawable };
    let (dest_x, dest_y) = if staging != 0 { (0i16, 0i16) } else { (dx, dy) };
    let stride = surface.stride() as usize;
    let Ok(data) = surface.data() else { return };
    let strip_rows: i32 = 96;
    let mut row = 0;
    while row < h {
        let rows = strip_rows.min(h - row);
        if depth == 32 && sx == 0 && stride == (sw as usize) * 4 && w == sw {
            // Zero-copy: the cairo buffer IS the wire format.
            let start = ((sy + row) as usize) * stride;
            let end = start + (rows as usize) * stride;
            let _ = conn.put_image(
                ImageFormat::Z_PIXMAP, dest, gc,
                w as u16, rows as u16, dest_x, dest_y + row as i16, 0, depth,
                &data[start..end],
            );
        } else {
            BUF.with(|b| {
                let mut bytes = b.borrow_mut();
                bytes.clear();
                bytes.resize((w * rows * 4) as usize, 0);
                for r in 0..rows {
                    let src = ((sy + row + r) as usize) * stride + (sx as usize) * 4;
                    let line = &data[src..src + (w as usize) * 4];
                    let dst = &mut bytes[(r as usize) * (w as usize) * 4..];
                    if depth == 32 {
                        dst[..line.len()].copy_from_slice(line);
                    } else {
                        for (d, px) in dst.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                            d[0] = px[0]; d[1] = px[1]; d[2] = px[2]; d[3] = 0xff;
                        }
                    }
                }
                let _ = conn.put_image(
                    ImageFormat::Z_PIXMAP, dest, gc,
                    w as u16, rows as u16, dest_x, dest_y + row as i16, 0, depth,
                    &bytes,
                );
            });
        }
        row += rows;
    }
    if staging != 0 {
        // The single visible update for this region. The
        // staging pixmap itself is cached (above), not freed.
        let _ = conn.copy_area(staging, drawable, gc, 0, 0, dx, dy, w as u16, h as u16);
    }
    if shape_rects.is_some() {
        let _ = conn.change_gc(gc, &ChangeGCAux::new().clip_mask(0u32));
    }
    let _ = conn.flush();
}

/// v0.0.29 region-limited repaint: the rectangles of `cur` whose
/// pixels differ from `prev`, on a `block`-px grid (the
/// repaint_block_px token), horizontally contiguous blocks merged
/// per block row and identical spans merged vertically. Empty when
/// the surfaces are pixel-identical. This is what lets Markpad
/// search typing, Mission Deck hover/expose redraws and Files
/// scrolling present only what actually changed instead of the
/// whole surface — over RDP every presented pixel is re-encoded.
pub fn changed_rects(
    cur: &mut ImageSurface,
    prev: &mut ImageSurface,
    block: i32,
) -> Vec<(i32, i32, i32, i32)> {
    let (w, h) = (cur.width(), cur.height());
    // v0.0.30: a size change (Moonlight's content-height window
    // growing/shrinking per keystroke) diffs the overlap and
    // presents only the strips beyond the old size — X keeps the
    // top-left content across a resize, so the overlap is still
    // on screen. Callers whose drawable moved as well as resized
    // must clear `prev` (present_changed's contract).
    let (ow, oh) = (w.min(prev.width()), h.min(prev.height()));
    let block = block.clamp(8, 512);
    let _ = cur.flush();
    let _ = prev.flush();
    let (cs, ps) = (cur.stride() as usize, prev.stride() as usize);
    let (Ok(cd), Ok(pd)) = (cur.data(), prev.data()) else {
        return vec![(0, 0, w, h)];
    };
    // Per block row: merged (x, w) spans of changed blocks.
    let mut rows: Vec<(i32, i32, Vec<(i32, i32)>)> = Vec::new();
    let mut y = 0;
    while y < oh {
        let bh = block.min(oh - y);
        let mut spans: Vec<(i32, i32)> = Vec::new();
        let mut x = 0;
        while x < ow {
            let bw = block.min(ow - x);
            let mut changed = false;
            for r in 0..bh {
                let co = ((y + r) as usize) * cs + (x as usize) * 4;
                let po = ((y + r) as usize) * ps + (x as usize) * 4;
                let n = (bw as usize) * 4;
                if cd[co..co + n] != pd[po..po + n] {
                    changed = true;
                    break;
                }
            }
            if changed {
                if let Some(last) = spans.last_mut() {
                    if last.0 + last.1 == x {
                        last.1 += bw;
                        x += bw;
                        continue;
                    }
                }
                spans.push((x, bw));
            }
            x += bw;
        }
        rows.push((y, bh, spans));
        y += bh;
    }
    drop(cd);
    drop(pd);
    // Vertical merge: a span identical to one in the rect row
    // above extends it instead of starting a new rect.
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (ry, rh, spans) in rows {
        for (sx, sw) in spans {
            if let Some(r) = rects
                .iter_mut()
                .rev()
                .find(|r| r.0 == sx && r.2 == sw && r.1 + r.3 == ry)
            {
                r.3 += rh;
            } else {
                rects.push((sx, ry, sw, rh));
            }
        }
    }
    // Strips beyond the old size have no on-screen content yet.
    if w > prev.width() {
        rects.push((prev.width(), 0, w - prev.width(), h));
    }
    if h > prev.height() {
        rects.push((0, prev.height(), ow, h - prev.height()));
    }
    rects
}

/// Present `surface` onto `drawable`, sending only the blocks
/// that changed since the last surface presented through this
/// `prev` slot (v0.0.29; v0.0.30 diffs the overlap across a
/// resize, Moonlight's per-keystroke height change). First
/// present / a caller clearing `prev` (expose after uncover,
/// reopen, move+resize) sends the full
/// surface. Consumes the surface and keeps it as the new `prev`
/// (no copy). Returns presented pixels. Pixel-identical redraws
/// present nothing — the Mission Deck map-expose duplicate
/// full-screen repaint is exactly that case.
pub fn present_changed(
    conn: &markhor_x11::Conn,
    drawable: u32,
    mut surface: ImageSurface,
    prev: &mut Option<ImageSurface>,
    block: i32,
) -> i64 {
    let (w, h) = (surface.width(), surface.height());
    let rects = match prev.as_mut() {
        Some(p) => changed_rects(&mut surface, p, block),
        None => vec![(0, 0, w, h)],
    };
    let area: i64 = rects.iter().map(|r| r.2 as i64 * r.3 as i64).sum();
    if area * 10 >= w as i64 * h as i64 * 9 && rects.len() > 1 {
        // Nearly everything changed: one full present is fewer
        // requests than a rect per block row.
        present(conn, drawable, &mut surface, 0, 0);
        *prev = Some(surface);
        return w as i64 * h as i64;
    }
    for (x, y, rw, rh) in rects {
        present_region(conn, drawable, &mut surface, x as i16, y as i16, x, y, rw, rh);
    }
    *prev = Some(surface);
    area
}

// ---------------------------------------------------------------------------
// Frosted glass (shared by Markpad, Moonlight, Control Hub,
// Notice Center, Mission Deck and the lock screen)
// ---------------------------------------------------------------------------

/// True gaussian-approximation blur (r300fix batch3, owner
/// "black shadow box everywhere"): three box-blur passes
/// (horizontal + vertical each) over the premultiplied
/// pixels. The old shadow path reused the frost
/// downscale-by-radius blur: at radius 16 the silhouette was
/// shrunk 16x and bilinear-upscaled, which does not produce
/// a gaussian falloff — measured on white, darkness above a
/// card was 8/255 at the edge and 0 by -16px while below it
/// was 44 at the edge, 26 at +4, 14 at +8, 5 at +12: a
/// hard dark BAND under every surface with square-ish
/// corners (the 16px sampling grid), i.e. the black box.
/// A real blur spreads symmetrically (plus the Y offset),
/// corners follow the rounded silhouette, and the profile
/// is smooth at every distance. `radius` is the blur
/// extent token; sigma ~= radius/2. Box width per pass is
/// radius (3 passes => variance 3*(r^2)/12 = r^2/4).
pub fn blur_surface_gauss(src: &ImageSurface, radius: i32) -> ImageSurface {
    let (w, h) = (src.width().max(1), src.height().max(1));
    let radius = radius.max(1);
    // Work on a copy: src may be shared/cached.
    let mut cur = new_surface(w, h);
    {
        let ctx = Context::new(&cur).unwrap();
        ctx.set_operator(cairo::Operator::Source);
        let _ = ctx.set_source_surface(src, 0.0, 0.0);
        let _ = ctx.paint();
    }
    cur.flush();
    let stride = cur.stride() as usize;
    let (wu, hu) = (w as usize, h as usize);
    let half = (radius / 2).max(1) as usize;
    let box_w = 2 * half + 1;
    for _ in 0..3 {
        for horizontal in [true, false] {
            let Ok(mut data) = cur.data() else { return cur };
            let src_px: Vec<u8> = data.to_vec();
            // Sliding-window box blur per line/channel.
            let (lines, len) = if horizontal { (hu, wu) } else { (wu, hu) };
            let idx = |line: usize, i: usize| -> usize {
                if horizontal { line * stride + i * 4 } else { i * stride + line * 4 }
            };
            for line in 0..lines {
                for ch in 0..4 {
                    let mut acc: u32 = 0;
                    // Prime with clamped edge replication.
                    for k in 0..=half {
                        acc += src_px[idx(line, k.min(len - 1)) + ch] as u32;
                    }
                    acc += src_px[idx(line, 0) + ch] as u32 * half as u32;
                    for i in 0..len {
                        data[idx(line, i) + ch] =
                            ((acc + (box_w / 2) as u32) / box_w as u32) as u8;
                        let out_i = i.saturating_sub(half);
                        let in_i = (i + half + 1).min(len - 1);
                        acc = acc - src_px[idx(line, out_i) + ch] as u32
                            + src_px[idx(line, in_i) + ch] as u32;
                    }
                }
            }
            drop(data);
            cur.mark_dirty();
            cur.flush();
        }
    }
    cur
}

/// Heavy frosted blur by downscale/upscale: shrink by `divisor`, then
/// scale back up with a bilinear filter. No external blur library; at
/// shell scales the result reads as frosted glass (no legible text
/// survives). Moved here from markhor-launcher in v0.0.7 so every frosted
/// surface uses the same implementation.
pub fn blur_surface(src: &ImageSurface, sw: i32, sh: i32, divisor: i32) -> ImageSurface {
    let divisor = divisor.max(1);
    let dw = (sw / divisor).max(1);
    let dh = (sh / divisor).max(1);
    let small = ImageSurface::create(Format::ARgb32, dw, dh).expect("small blur surface");
    {
        let ctx = Context::new(&small).unwrap();
        ctx.scale(dw as f64 / sw as f64, dh as f64 / sh as f64);
        let _ = ctx.set_source_surface(src, 0.0, 0.0);
        let _ = ctx.paint();
    }
    let out = ImageSurface::create(Format::ARgb32, sw, sh).expect("blur surface");
    {
        let ctx = Context::new(&out).unwrap();
        let pat = cairo::SurfacePattern::create(&small);
        pat.set_filter(cairo::Filter::Bilinear);
        ctx.scale(sw as f64 / dw as f64, sh as f64 / dh as f64);
        let _ = ctx.set_source(&pat);
        let _ = ctx.paint();
    }
    out
}

/// Downscale-only blur intermediate (r300fix batch3):
/// the blurred backdrop at 1/divisor resolution, for
/// callers that paint it scaled up (Mission Control).
/// blur_surface then upscaled it back to full screen on
/// the UI thread before the surface could map.
pub fn blur_surface_small(src: &ImageSurface, sw: i32, sh: i32, divisor: i32) -> ImageSurface {
    let divisor = divisor.max(1);
    let dw = (sw / divisor).max(1);
    let dh = (sh / divisor).max(1);
    // Iterative halving: a single 16x bilinear downscale
    // aliases (blocky MC backdrop in proof); halving steps
    // approximate a proper area filter.
    let mut cur = src.clone();
    let (mut cw, mut ch) = (sw, sh);
    while cw > dw * 2 || ch > dh * 2 {
        let nw = (cw / 2).max(dw);
        let nh = (ch / 2).max(dh);
        let next = ImageSurface::create(Format::ARgb32, nw, nh).expect("small blur surface");
        {
            let ctx = Context::new(&next).unwrap();
            ctx.scale(nw as f64 / cw as f64, nh as f64 / ch as f64);
            let pat = cairo::SurfacePattern::create(&cur);
            pat.set_filter(cairo::Filter::Bilinear);
            let _ = ctx.set_source(&pat);
            let _ = ctx.paint();
        }
        cur = next;
        cw = nw;
        ch = nh;
    }
    if cw == dw && ch == dh {
        return cur;
    }
    let small = ImageSurface::create(Format::ARgb32, dw, dh).expect("small blur surface");
    {
        let ctx = Context::new(&small).unwrap();
        ctx.scale(dw as f64 / cw as f64, dh as f64 / ch as f64);
        let pat = cairo::SurfacePattern::create(&cur);
        pat.set_filter(cairo::Filter::Bilinear);
        let _ = ctx.set_source(&pat);
        let _ = ctx.paint();
    }
    small
}

/// Snapshot the compositor's already-painted overlay with GetImage
/// (the same read ovdump.rs uses for screenshots). Returns None when
/// there is no compositor overlay or the read fails — callers fall
/// back to flat translucent fills, so a missing snapshot never breaks
/// a component.
pub fn snapshot_overlay(conn: &markhor_x11::Conn, screen: usize, overlay: Window) -> Option<ImageSurface> {
    if overlay == 0 {
        return None;
    }
    let (sw, sh) = markhor_x11::screen_size(conn, screen);
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, overlay, 0, 0, sw, sh, u32::MAX)
        .ok()?
        .reply()
        .ok()?;
    if img.data.len() < (sw as usize) * (sh as usize) * 4 {
        return None;
    }
    let mut surf = ImageSurface::create(Format::ARgb32, sw as i32, sh as i32).ok()?;
    {
        // GetImage ZPixmap on the 24-bit overlay returns B,G,R,X per
        // pixel; cairo ARgb32 in memory is B,G,R,A — copy through and
        // force alpha opaque.
        let mut data = surf.data().ok()?;
        for (i, px) in img.data.chunks_exact(4).enumerate() {
            let o = i * 4;
            data[o] = px[0];
            data[o + 1] = px[1];
            data[o + 2] = px[2];
            data[o + 3] = 0xff;
        }
    }
    surf.mark_dirty();
    Some(surf)
}

/// The compositor overlay window id published on the root window
/// (0 when the compositor is off).
pub fn overlay_window(conn: &markhor_x11::Conn, root: Window, atoms: &markhor_x11::Atoms) -> Window {
    markhor_x11::get_cardinals(conn, root, atoms.markhor_compositor_overlay)
        .into_iter()
        .next()
        .unwrap_or(0)
}

/// Blurred snapshot of the composited desktop, ready to paint as a
/// frosted background. Take it BEFORE the caller's own window maps so
/// the caller is never in its own backdrop.
pub fn frosted_background(
    conn: &markhor_x11::Conn,
    screen: usize,
    root: Window,
    atoms: &markhor_x11::Atoms,
    divisor: i32,
) -> Option<ImageSurface> {
    let ov = overlay_window(conn, root, atoms);
    let snap = snapshot_overlay(conn, screen, ov)?;
    let (sw, sh) = markhor_x11::screen_size(conn, screen);
    Some(blur_surface(&snap, sw as i32, sh as i32, divisor))
}

/// Frosted backdrop for ONE popup region (r300fix batch3,
/// owner: Control Center / Mission Control stick/hang).
/// frosted_background captured + blurred the FULL screen
/// synchronously on the UI thread before every popup open
/// (8MB GetImage + full-screen blur at 1080p, worse on
/// RDP) — the popup could not map until it finished. This
/// captures only the popup's own rect (plus a blur margin,
/// cropped back), so open cost scales with the popup, not
/// the display. Returned surface is exactly w x h aligned
/// to desktop (x, y): paint it at (0,0) in popup coords.
#[allow(clippy::too_many_arguments)]
pub fn frosted_background_region(
    conn: &markhor_x11::Conn,
    screen: usize,
    root: Window,
    atoms: &markhor_x11::Atoms,
    divisor: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> Option<ImageSurface> {
    let ov = overlay_window(conn, root, atoms);
    if ov == 0 || w <= 0 || h <= 0 {
        return None;
    }
    let (sw, sh) = markhor_x11::screen_size(conn, screen);
    let margin = divisor.max(1) * 2;
    let cx = (x - margin).max(0);
    let cy = (y - margin).max(0);
    let cw = (w + (x - cx) + margin).min(sw as i32 - cx).max(1);
    let ch = (h + (y - cy) + margin).min(sh as i32 - cy).max(1);
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, ov, cx as i16, cy as i16,
            cw as u16, ch as u16, u32::MAX)
        .ok()?
        .reply()
        .ok()?;
    if img.data.len() < (cw as usize) * (ch as usize) * 4 {
        return None;
    }
    let mut snap = ImageSurface::create(Format::ARgb32, cw, ch).ok()?;
    {
        let mut data = snap.data().ok()?;
        for (i, px) in img.data.chunks_exact(4).enumerate() {
            let o = i * 4;
            data[o] = px[0];
            data[o + 1] = px[1];
            data[o + 2] = px[2];
            data[o + 3] = 0xff;
        }
    }
    snap.mark_dirty();
    let blurred = blur_surface(&snap, cw, ch, divisor);
    let out = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    {
        let ctx = Context::new(&out).unwrap();
        let _ = ctx.set_source_surface(&blurred, (cx - x) as f64, (cy - y) as f64);
        let _ = ctx.paint();
    }
    Some(out)
}

/// Capture ONE window's own pixels via GetImage (v0.0.7 fix).
/// With Composite redirection a window's GetImage reads its backing
/// pixmap, so the capture shows the window itself even where other
/// windows overlap it — a crop of the composited desktop snapshot
/// cannot (overlapped regions show the covering window, which made
/// every Mission Deck thumbnail show the topmost window).
pub fn capture_window(
    conn: &markhor_x11::Conn,
    win: x11rb::protocol::xproto::Window,
    w: u32,
    h: u32,
) -> Option<cairo::ImageSurface> {
    
    use x11rb::protocol::xproto::ConnectionExt as _;
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let img = conn
        .get_image(
            x11rb::protocol::xproto::ImageFormat::Z_PIXMAP,
            win,
            0,
            0,
            w as u16,
            h as u16,
            u32::MAX,
        )
        .ok()?
        .reply()
        .ok()?;
    let stride = cairo::Format::ARgb32.stride_for_width(w).ok()?;
    if (img.data.len() as i32) < stride * h as i32 {
        return None;
    }
    let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, w as i32, h as i32).ok()?;
    {
        let mut data = surf.data().ok()?;
        data[..img.data.len()].copy_from_slice(&img.data);
    }
    Some(surf)
}

/// Crop a (x, y, w, h) region out of a full-screen surface into its
/// own surface (used for Mission Deck's live window thumbnails).
pub fn crop_surface(src: &ImageSurface, x: i32, y: i32, w: i32, h: i32) -> Option<ImageSurface> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let out = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    {
        let ctx = Context::new(&out).unwrap();
        let _ = ctx.set_source_surface(src, -(x as f64), -(y as f64));
        let _ = ctx.paint();
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

/// Load a PNG file into a cairo surface (premultiplied BGRA).
pub fn load_png_surface(path: &std::path::Path) -> Option<ImageSurface> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(file);
    // Normalise to 8-bit colour: without this a 16-bit RGBA
    // icon (some system icon themes ship them) decodes with
    // line_size = width*8 and the per-pixel loop below walked
    // off the destination row — launcher panic in Markpad
    // (v0.0.32 daily-driver gate).
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as i32, info.height as i32);
    let mut surface = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        for y in 0..info.height as usize {
            let src_row = &buf[y * info.line_size..(y + 1) * info.line_size];
            let dst_row = &mut data[y * stride..y * stride + (info.width as usize) * 4];
            match info.color_type {
                png::ColorType::Rgba => {
                    for (i, px) in src_row.chunks_exact(4).enumerate() {
                        let (r, g, b, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
                        let out = ((a << 24)
                            | ((r * a / 255) << 16)
                            | ((g * a / 255) << 8)
                            | (b * a / 255))
                            .to_le_bytes();
                        dst_row[i * 4..i * 4 + 4].copy_from_slice(&out);
                    }
                }
                png::ColorType::Rgb => {
                    for (i, px) in src_row.chunks_exact(3).enumerate() {
                        let out = (0xff00_0000u32 | ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32).to_le_bytes();
                        dst_row[i * 4..i * 4 + 4].copy_from_slice(&out);
                    }
                }
                png::ColorType::Grayscale => {
                    for (i, v) in src_row.iter().take(info.width as usize).enumerate() {
                        let g = *v as u32;
                        let out = (0xff00_0000u32 | (g << 16) | (g << 8) | g).to_le_bytes();
                        dst_row[i * 4..i * 4 + 4].copy_from_slice(&out);
                    }
                }
                png::ColorType::GrayscaleAlpha => {
                    for (i, px) in src_row.chunks_exact(2).enumerate() {
                        let (g, a) = (px[0] as u32, px[1] as u32);
                        let v = g * a / 255;
                        let out = ((a << 24) | (v << 16) | (v << 8) | v).to_le_bytes();
                        dst_row[i * 4..i * 4 + 4].copy_from_slice(&out);
                    }
                }
                _ => return None,
            }
        }
    }
    surface.mark_dirty();
    Some(surface)
}

/// The Markhor logo (v0.0.247): original NXTSDEV artwork, a
/// leaping markhor as transparent negative space in a circle
/// (assets/logo/, GPL-3.0-or-later with the project; see
/// THIRD_PARTY.md). `white` picks the white-circle cut for dark
/// backgrounds, the black circle otherwise. Returns false when
/// the asset cannot be found so callers keep a drawn fallback.
pub fn draw_logo(ctx: &Context, x: f64, y: f64, size: f64, white: bool) -> bool {
    let name = if white { "markhor-circle-white-512.png" } else { "markhor-circle-512.png" };
    draw_logo_file(ctx, x, y, size, name, None)
}

/// Mono markhor head for tiny slots (menu bar), painted in the
/// caller's colour through the PNG's alpha mask so it follows
/// the theme text token exactly.
pub fn draw_logo_mono(ctx: &Context, x: f64, y: f64, size: f64, color: Rgba) -> bool {
    draw_logo_file(ctx, x, y, size, "markhor-mono-512.png", Some(color))
}

/// v0.0.249 login screen shared paint: lock and the
/// Settings preview call these, so a style can never
/// render one way in the preview and another for real.
pub fn login_weight(name: &str) -> Weight {
    match name { "normal" => Weight::Normal,
        "semibold" => Weight::Semibold, _ => Weight::Bold }
}
/// Password field: pill | rounded | underline. `on_card`
/// picks ink that reads on a theme card vs the wallpaper.
pub fn paint_login_field(ctx: &Context, x: f64, y: f64, w: f64, h: f64,
                         style: &str, accent: Rgba, on_card: bool,
                         card_ink: Rgba) {
    match style {
        // 0.1.2: frosted glass, the minimal presets' field.
        // A translucent fill the wallpaper shows through, one
        // thin accent focus hairline — the old solid white pill
        // with a 2 px saturated ring was the loudest thing on
        // a screen that claimed to be minimal.
        "glass" => {
            let fill = if on_card { card_ink.with_alpha(0.07) }
                else { Rgba(1.0, 1.0, 1.0, 0.16) };
            fill_rounded(ctx, x, y, w, h, h / 2.0, fill);
            stroke_rounded(ctx, x, y, w, h, h / 2.0,
                Rgba(1.0, 1.0, 1.0, if on_card { 0.0 } else { 0.34 }), 1.0);
            stroke_rounded(ctx, x + 0.75, y + 0.75, w - 1.5, h - 1.5,
                h / 2.0, accent.with_alpha(0.45), 1.5);
        }
        "underline" => {
            // One full hairline. The old centred accent segment
            // read as a progress bar, and 1 px at 0.55 vanished.
            let line = if on_card { card_ink.with_alpha(0.30) }
                else { Rgba(1.0, 1.0, 1.0, 0.38) };
            set(ctx, line); ctx.set_line_width(1.0);
            ctx.move_to(x, y + h - 1.0); ctx.line_to(x + w, y + h - 1.0);
            let _ = ctx.stroke();
            set(ctx, accent.with_alpha(0.9)); ctx.set_line_width(2.0);
            ctx.move_to(x, y + h - 1.0);
            ctx.line_to(x + w, y + h - 1.0);
            let _ = ctx.stroke();
        }
        "rounded" => {
            fill_rounded(ctx, x, y, w, h, 10.0, Rgba(1.0, 1.0, 1.0, 0.94));
            stroke_rounded(ctx, x, y, w, h, 10.0, accent, 2.0);
        }
        _ => {
            fill_rounded(ctx, x, y, w, h, h / 2.0, Rgba(1.0, 1.0, 1.0, 0.94));
            stroke_rounded(ctx, x, y, w, h, h / 2.0, accent, 2.0);
        }
    }
}
/// Logo variant: auto (white on dark ground, black on
/// light) | white | black | accent (mono head tinted).
pub fn paint_login_logo(ctx: &Context, x: f64, y: f64, size: f64,
                        variant: &str, dark_ground: bool, accent: Rgba) {
    match variant {
        "white" => { draw_logo(ctx, x, y, size, true); }
        "black" => { draw_logo(ctx, x, y, size, false); }
        "accent" => { draw_logo_mono(ctx, x, y, size, accent); }
        // 0.1.2: just the mark, in the ground's own ink, quiet.
        // The white circle badge was a sticker on the wallpaper.
        "mono" => { draw_logo_mono(ctx, x, y, size,
            if dark_ground { Rgba(1.0, 1.0, 1.0, 0.85) }
            else { Rgba(0.08, 0.08, 0.10, 0.75) }); }
        _ => { draw_logo(ctx, x, y, size, dark_ground); }
    }
}
/// Gradient / solid login background (wallpaper is the
/// caller's image). Gradient runs accent-deep to near
/// black so white clock ink always reads.
pub fn paint_login_ground(ctx: &Context, w: f64, h: f64, kind: &str,
                          accent: Rgba, solid: Rgba) {
    if kind == "solid" {
        set(ctx, solid); ctx.rectangle(0.0, 0.0, w, h);
        let _ = ctx.fill();
    } else {
        let top = Rgba(accent.0 * 0.55, accent.1 * 0.55, accent.2 * 0.70, 1.0);
        vertical_gradient(ctx, 0.0, 0.0, w, h, top, Rgba(0.04, 0.05, 0.09, 1.0));
    }
}
/// Bottom-left information chip (keyboard layout /
/// session). Returns the width used.
pub fn paint_login_chip(ctx: &Context, x: f64, y: f64, h: f64,
                        family: &str, size: f64, text: &str) -> f64 {
    let (tw, _) = text_size(ctx, family, size, Weight::Semibold, text);
    let w = tw + 28.0;
    fill_rounded(ctx, x, y, w, h, h / 2.0, Rgba(0.0, 0.0, 0.0, 0.22));
    stroke_rounded(ctx, x, y, w, h, h / 2.0, Rgba(1.0, 1.0, 1.0, 0.24), 1.0);
    draw_text_box_vcenter(ctx, x, y, w, h, family, size,
        Weight::Semibold, Rgba(1.0, 1.0, 1.0, 0.92), text, true);
    w
}

/// 0.1.2 minimal style: no box, a soft scrim instead. The
/// darkening follows the composition — a page gradient behind
/// a left/right column, a gentle vignette behind a centred
/// one — so white type reads on any wallpaper without a slab
/// with edges. `strength` is the user's box_opacity, so that
/// stepper still does real work in this style. Light grounds
/// (solid light theme, dark ink) get nothing.
pub fn paint_login_scrim(ctx: &Context, w: f64, h: f64, position: &str,
                         dark_ground: bool, strength: f64) {
    if !dark_ground { return; }
    let k = (strength / 0.72).clamp(0.2, 1.4);
    let ink = |a: f64| (0.03, 0.04, 0.08, (a * k).min(0.85));
    match position {
        "left" | "right" => {
            let (x0, x1) = if position == "left" { (0.0, w) } else { (w, 0.0) };
            let g = cairo::LinearGradient::new(x0, 0.0, x1, 0.0);
            for (t, a) in [(0.0, 0.55), (0.36, 0.36), (0.66, 0.10), (1.0, 0.0)] {
                let c = ink(a); g.add_color_stop_rgba(t, c.0, c.1, c.2, c.3);
            }
            ctx.rectangle(0.0, 0.0, w, h);
            let _ = ctx.set_source(&g);
            let _ = ctx.fill();
        }
        _ => {
            let r = w.max(h) * 0.68;
            let g = cairo::RadialGradient::new(w / 2.0, h * 0.47, 0.0,
                                               w / 2.0, h * 0.47, r);
            for (t, a) in [(0.0, 0.44), (0.5, 0.28), (0.82, 0.10), (1.0, 0.0)] {
                let c = ink(a); g.add_color_stop_rgba(t, c.0, c.1, c.2, c.3);
            }
            ctx.rectangle(0.0, 0.0, w, h);
            let _ = ctx.set_source(&g);
            let _ = ctx.fill();
        }
    }
    // A whisper at the very bottom so power/chips sit on
    // something, whatever the wallpaper does down there.
    let g = cairo::LinearGradient::new(0.0, h * 0.82, 0.0, h);
    let c = ink(0.0); g.add_color_stop_rgba(0.0, c.0, c.1, c.2, 0.0);
    let c = ink(0.22); g.add_color_stop_rgba(1.0, c.0, c.1, c.2, c.3);
    ctx.rectangle(0.0, h * 0.82, w, h * 0.18);
    let _ = ctx.set_source(&g);
    let _ = ctx.fill();
}

/// 0.1.2 initial avatar, shared by lock and preview: frosted
/// glass disc with a hairline and the initial in ground ink
/// (was a flat theme-surface disc — light grey on a dark
/// wallpaper, near-black in dark mode). On a card it keeps a
/// quiet tinted fill in the card's ink.
pub fn paint_login_initial(ctx: &Context, x: f64, y: f64, size: f64,
                           radius: f64, initial: &str, family: &str,
                           ink: Rgba, on_card: bool) {
    let (fill, line) = if on_card {
        (ink.with_alpha(0.09), ink.with_alpha(0.16))
    } else {
        (Rgba(0.0, 0.0, 0.0, 0.22), Rgba(1.0, 1.0, 1.0, 0.45))
    };
    fill_rounded(ctx, x, y, size, size, radius, fill);
    stroke_rounded(ctx, x, y, size, size, radius, line, 1.0);
    draw_text_box_vcenter(ctx, x, y, size, size, family, size * 0.40,
        Weight::Semibold, ink, initial, true);
}

fn draw_logo_file(ctx: &Context, x: f64, y: f64, size: f64, name: &str, tint: Option<Rgba>) -> bool {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<std::collections::HashMap<String, Option<ImageSurface>>> =
            RefCell::new(std::collections::HashMap::new());
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let surf = c.entry(name.to_string()).or_insert_with(|| {
            let dir = markhor_core::asset_dir("logo")?;
            load_png_surface(&dir.join(name))
        });
        let Some(surf) = surf.as_ref() else { return false };
        let w = surf.width() as f64;
        if w <= 0.0 || size <= 0.0 { return false; }
        let _ = ctx.save();
        ctx.translate(x, y);
        ctx.scale(size / w, size / w);
        if let Some(col) = tint {
            set(ctx, col);
            let _ = ctx.mask_surface(surf, 0.0, 0.0);
        } else {
            let _ = ctx.set_source_surface(surf, 0.0, 0.0);
            let _ = ctx.paint();
        }
        let _ = ctx.restore();
        true
    })
}


/// v0.0.229: decode an image file in-process — PNG via
/// the png crate, JPEG/WebP via the image crate
/// (zune-jpeg / image-webp, pure Rust). Before this the
/// wallpaper renderer was PNG-only and a phone-photo
/// JPEG needed ImageMagick `convert` on Apply (and a
/// Photos-set JPEG never rendered at all). Returns a
/// premultiplied ARgb32 surface like load_png_surface.
/// R136: EXIF orientation (JPEG APP1) — phone portrait
/// photos store landscape pixels + orientation 6/8 and
/// displayed sideways everywhere (Photos, Preview,
/// wallpaper, thumbnails). Parse tag 0x0112 from IFD0.
/// Pure over the file head for tests.
pub fn exif_orientation(bytes: &[u8]) -> Option<u16> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            return None; // SOS/EOI: metadata is over
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            return None;
        }
        let seg = &bytes[i + 4..i + 2 + len];
        if marker == 0xE1 && seg.starts_with(b"Exif\0\0") {
            return tiff_orientation(&seg[6..]);
        }
        i += 2 + len;
    }
    None
}

fn tiff_orientation(t: &[u8]) -> Option<u16> {
    if t.len() < 8 {
        return None;
    }
    let le = match &t[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16at = |o: usize| -> Option<u16> {
        let b = t.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32at = |o: usize| -> Option<u32> {
        let b = t.get(o..o + 4)?;
        Some(if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    };
    if u16at(2)? != 42 {
        return None;
    }
    let ifd = u32at(4)? as usize;
    let count = u16at(ifd)? as usize;
    for n in 0..count.min(512) {
        let e = ifd + 2 + n * 12;
        if u16at(e)? == 0x0112 {
            // SHORT, count 1: value sits in the first
            // two bytes of the 4-byte value field.
            let v = u16at(e + 8)?;
            return (1..=8).contains(&v).then_some(v);
        }
    }
    None
}

fn exif_orientation_of(path: &std::path::Path) -> Option<u16> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 262_144];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    exif_orientation(&buf)
}

pub fn load_image_surface(path: &std::path::Path) -> Option<ImageSurface> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // PNG by extension OR magic (v0.0.232: ~/.face has
    // no extension; the image crate here has no PNG).
    let is_png = ext == "png" || std::fs::read(path)
        .map(|b| b.len() >= 8
            && &b[0..8] == b"\x89PNG\r\n\x1a\n")
        .unwrap_or(false);
    if is_png {
        if let Some(s) = load_png_surface(path) {
            return Some(s);
        }
    }
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    // R136: apply EXIF orientation so the surface is
    // the photo as taken, not as stored.
    let img = match exif_orientation_of(path) {
        Some(2) => img.fliph(),
        Some(3) => img.rotate180(),
        Some(4) => img.flipv(),
        Some(5) => img.rotate90().fliph(),
        Some(6) => img.rotate90(),
        Some(7) => img.rotate270().fliph(),
        Some(8) => img.rotate270(),
        _ => img,
    };
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as i32, rgba.height() as i32);
    if w < 1 || h < 1 || w > 16384 || h > 16384 {
        return None;
    }
    let mut surface = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        for (y, row) in rgba.rows().enumerate() {
            let dst = &mut data[y * stride..y * stride + w as usize * 4];
            for (i, px) in row.enumerate() {
                let (r, g, b, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
                let out = ((a << 24)
                    | ((r * a / 255) << 16)
                    | ((g * a / 255) << 8)
                    | (b * a / 255))
                    .to_le_bytes();
                dst[i * 4..i * 4 + 4].copy_from_slice(&out);
            }
        }
    }
    surface.mark_dirty();
    Some(surface)
}

/// Image pixel dimensions without a full decode where
/// the format allows (image crate header read; PNG
/// falls back to the same path). For preview captions
/// and the open panel's preview pane.
pub fn image_dimensions(path: &std::path::Path) -> Option<(u32, u32)> {
    let dims = image_dimensions_stored(path)?;
    // R136: report displayed dimensions (EXIF 5-8 transpose).
    Some(match exif_orientation_of(path) {
        Some(5..=8) => (dims.1, dims.0),
        _ => dims,
    })
}

fn image_dimensions_stored(path: &std::path::Path) -> Option<(u32, u32)> {
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
        .or_else(|| {
            // PNG is not enabled in the image crate here
            // (the png crate owns it); read its IHDR.
            let bytes = std::fs::read(path).ok()?;
            if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
                let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
                let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
                Some((w, h))
            } else {
                None
            }
        })
}

/// v0.0.229: paint a wallpaper spec into (x, y, w, h),
/// clipped to that rect — THE shared renderer for the
/// WM root, lock, saver and Settings preview, laying
/// out through markhor_theme::wallpaper::layout so every
/// surface agrees on crop/bars/seams. Fit/Center
/// surround is the spec's bg, else the theme's
/// wallpaper_fallback token (dead before this slice);
/// a missing/undecodable image paints that same
/// fallback colour, never black/white broken space.
/// Returns false when the image could not be decoded
/// (fallback painted), true otherwise.
pub fn paint_wallpaper(
    ctx: &Context,
    spec: &markhor_theme::wallpaper::Spec,
    theme: &markhor_theme::Theme,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> bool {
    use markhor_theme::wallpaper::Source;
    if w < 1.0 || h < 1.0 {
        return false;
    }
    let fallback = spec
        .bg
        .as_deref()
        .unwrap_or(&theme.colors.wallpaper_fallback);
    let _ = ctx.save();
    ctx.rectangle(x, y, w, h);
    ctx.clip();
    let ok = match &spec.source {
        Source::Solid { color } => {
            set(ctx, Rgba::rgb(color));
            ctx.rectangle(x, y, w, h);
            let _ = ctx.fill();
            true
        }
        Source::Gradient { from, to, angle } => {
            let (a, b) = (Rgba::rgb(from), Rgba::rgb(to));
            let rad = angle.to_radians();
            let (dx, dy) = (rad.cos(), rad.sin());
            // Project the rect corners onto the axis so
            // the gradient spans the whole rect at any
            // angle.
            let cx = x + w / 2.0;
            let cy = y + h / 2.0;
            let half = ((w * dx).abs() + (h * dy).abs()) / 2.0;
            let g = cairo::LinearGradient::new(
                cx - dx * half,
                cy - dy * half,
                cx + dx * half,
                cy + dy * half,
            );
            g.add_color_stop_rgba(0.0, a.0, a.1, a.2, 1.0);
            g.add_color_stop_rgba(1.0, b.0, b.1, b.2, 1.0);
            ctx.rectangle(x, y, w, h);
            let _ = ctx.set_source(&g);
            let _ = ctx.fill();
            true
        }
        Source::Image { file } => {
            // Surround first (Fit/Center bars; also the
            // fallback under a transparent image).
            set(ctx, Rgba::rgb(fallback));
            ctx.rectangle(x, y, w, h);
            let _ = ctx.fill();
            let path = markhor_theme::wallpaper_path(file);
            match path.as_deref().and_then(load_image_surface) {
                Some(source) => {
                    let (iw, ih) = (source.width() as f64, source.height() as f64);
                    // Fractions from layout() are exact
                    // at this rect for Fill/Fit/Stretch,
                    // and for Center/Tile when the rect
                    // is root-sized (WM/lock/saver).
                    // Preview callers use
                    // paint_wallpaper_preview, which
                    // lays out against the root size.
                    let l = markhor_theme::wallpaper::layout(spec.mode, iw, ih, w, h);
                    paint_laid_out(ctx, &source, x, y, w, h, &l);
                    true
                }
                None => false,
            }
        }
    };
    let _ = ctx.restore();
    ok
}

/// Paint `spec` into a preview rect of root aspect,
/// exact for Center/Tile too: layout is computed
/// against the ROOT size (where 1:1 means 1:1) and the
/// resulting fractions applied to the preview rect, so
/// the preview shows precisely the desktop's crop,
/// bars and tile phase, scaled.
pub fn paint_wallpaper_preview(
    ctx: &Context,
    spec: &markhor_theme::wallpaper::Spec,
    theme: &markhor_theme::Theme,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    root_w: f64,
    root_h: f64,
) -> bool {
    use markhor_theme::wallpaper::Source;
    if w < 1.0 || h < 1.0 {
        return false;
    }
    if !matches!(spec.source, Source::Image { .. })
        || matches!(spec.mode, markhor_theme::wallpaper::Mode::Fill | markhor_theme::wallpaper::Mode::Fit | markhor_theme::wallpaper::Mode::Stretch)
    {
        return paint_wallpaper(ctx, spec, theme, x, y, w, h);
    }
    let fallback = spec
        .bg
        .as_deref()
        .unwrap_or(&theme.colors.wallpaper_fallback);
    let _ = ctx.save();
    ctx.rectangle(x, y, w, h);
    ctx.clip();
    set(ctx, Rgba::rgb(fallback));
    ctx.rectangle(x, y, w, h);
    let _ = ctx.fill();
    let Source::Image { file } = &spec.source else {
        let _ = ctx.restore();
        return true;
    };
    let ok = match markhor_theme::wallpaper_path(file).as_deref().and_then(load_image_surface) {
        Some(source) => {
            let (iw, ih) = (source.width() as f64, source.height() as f64);
            let l = markhor_theme::wallpaper::layout(spec.mode, iw, ih, root_w.max(1.0), root_h.max(1.0));
            paint_laid_out(ctx, &source, x, y, w, h, &l);
            true
        }
        None => false,
    };
    let _ = ctx.restore();
    ok
}

fn paint_laid_out(
    ctx: &Context,
    source: &ImageSurface,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    l: &markhor_theme::wallpaper::Layout,
) {
    let (iw, ih) = (source.width() as f64, source.height() as f64);
    if iw < 1.0 || ih < 1.0 {
        return;
    }
    let (dw, dh) = (l.w * w, l.h * h);
    if dw < 0.5 || dh < 0.5 {
        return;
    }
    let _ = ctx.save();
    ctx.translate(x + l.x * w, y + l.y * h);
    ctx.scale(dw / iw, dh / ih);
    if l.tile {
        {
            let pattern = cairo::SurfacePattern::create(source);
            pattern.set_extend(cairo::Extend::Repeat);
            pattern.set_filter(cairo::Filter::Good);
            let _ = ctx.set_source(&pattern);
            // Fill the whole target in tile space: the
            // clip already bounds it to the rect, and
            // the pattern repeats from the top-left.
            ctx.rectangle(-l.x * w * iw / dw, -l.y * h * ih / dh, w * iw / dw, h * ih / dh);
            let _ = ctx.fill();
        }
    } else {
        let _ = ctx.set_source_surface(source, 0.0, 0.0);
        ctx.source().set_filter(cairo::Filter::Good);
        let _ = ctx.paint();
    }
    let _ = ctx.restore();
}

/// Return freed heap pages to the OS (v0.0.15 memory pass).
/// Decoding a 1920x1080 wallpaper or a batch of icons leaves
/// multi-MB arenas resident in long-lived shell components
/// although the surfaces were dropped; glibc keeps them for
/// reuse. Idle PSS is a release gate, so components trim after
/// such transients. No-op cost when nothing is free.
pub fn trim_heap() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    unsafe {
        let _ = malloc_trim(0);
    }
}

/// v0.0.20: repeated heap trim for long-lived shell components.
/// Icon/font decoding arenas keep growing past the one-shot 4 s
/// trim as caches warm (dock idle PSS crept 8.8 -> 13 MB); trim
/// at 4 s and 9 s after start, then every 30 s. malloc_trim on
/// a settled heap is a quick arena walk.
pub fn spawn_heap_trim() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(4));
        trim_heap();
        std::thread::sleep(std::time::Duration::from_secs(5));
        trim_heap();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            trim_heap();
        }
    });
}

thread_local! {
    /// Comp-off wallpaper backdrop cache (item I5), v0.0.15
    /// memory pass: the wallpaper pre-rendered at SCREEN cover
    /// size, keyed by (path, screen w, screen h). It used to
    /// retain the full source image (1920x1080x4 = 8.3 MB) in
    /// every component that paints a backdrop (dock, widgets,
    /// panel, notify, launcher, control, menus) although only
    /// the screen-sized cover crop is ever sampled. The cache
    /// holds the cover at HALF screen resolution (1280x800 ->
    /// 640x400, 1.0 MB): it is only ever shown in card margins
    /// and rounded corners behind a translucent surface, where
    /// a 2x upscale of a photographic backdrop is not
    /// distinguishable, and it is never the desktop wallpaper
    /// itself (markhor-wm renders that at full resolution).
    /// Draws happen on the main thread of each component, so a
    /// thread-local is safe.
    static WALLPAPER_CACHE: std::cell::RefCell<Option<(std::path::PathBuf, i32, i32, ImageSurface)>> = const { std::cell::RefCell::new(None) };
}

/// Paint the screen-cover wallpaper region that lies behind a
/// window at root position (win_x, win_y) into `ctx`, clipped to
/// (0, 0, w, h) in surface coordinates. Used by shell surfaces
/// (Dock, widgets) when the compositor is OFF: without a
/// compositor an ARGB window's transparent regions render black
/// on the raw framebuffer, so the card's margin must be opaque
/// wallpaper instead. Same cover-crop maths as markhor-wm's
/// render_wallpaper.
/// Item P1 (v0.0.14): the comp-off window backdrop. A popup
/// whose margin is 0 still has ROUNDED CORNERS, and a corner's
/// transparent pixels render black on the raw framebuffer —
/// the owner's "black box at the menu corner" was exactly one
/// of these. Painting the wallpaper region over the whole
/// window surface before the card makes every transparent
/// pixel show the desktop instead. No-op while compositing.
#[allow(clippy::too_many_arguments)]
pub fn paint_window_backdrop(
    _ctx: &Context,
    _conn: &markhor_x11::Conn,
    _screen: usize,
    _root: x11rb::protocol::xproto::Window,
    _theme: &markhor_theme::Theme,
    _win_x: i32,
    _win_y: i32,
    _w: i32,
    _h: i32,
) {
    // v0.0.53: deliberately a no-op. Painting the wallpaper
    // slice behind a comp-off card (item P1) is the owner's
    // stale-partial-render defect: over any window the margin/
    // corners showed wallpaper instead of the window beneath,
    // reading as a leftover strip of a previous frame where the
    // shadow should blend. Comp-off surfaces now shape their
    // window to the card (shape_window_rounded) and fill the
    // card opaque, so nothing outside the card is ever painted.
    // Kept as a shared-layer guard so no caller can reintroduce
    // backdrop painting by accident.
}

/// v0.1.4: average RGB (0..1) of an image, cached per path —
/// the comp-off Dock opacity blend target (X11 without a
/// compositor has 1-bit Shape, no alpha; blending the card
/// toward the wallpaper's average is the clean honest
/// approximation, never a wallpaper slice over windows).
/// Sampled on a coarse grid; decoded once per wallpaper.
pub fn image_average_rgb(path: &std::path::Path) -> Option<(f64, f64, f64)> {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(std::path::PathBuf, Option<(f64,f64,f64)>)>> =
            const { std::cell::RefCell::new(None) };
    }
    CACHE.with(|c| {
        let mut slot = c.borrow_mut();
        if let Some((p, v)) = slot.as_ref() {
            if p == path { return *v; }
        }
        let v = (|| {
            let mut surf = load_image_surface(path)?;
            let (w, h) = (surf.width(), surf.height());
            if w <= 0 || h <= 0 { return None; }
            let stride = surf.stride() as usize;
            let data = surf.data().ok()?;
            let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
            let step = ((w.min(h)) / 48).max(1);
            for sy in (0..h).step_by(step as usize) {
                for sx in (0..w).step_by(step as usize) {
                    let o = sy as usize * stride + sx as usize * 4;
                    if o + 3 < data.len() {
                        b += data[o] as u64; g += data[o+1] as u64; r += data[o+2] as u64; n += 1;
                    }
                }
            }
            (n > 0).then(|| (r as f64 / n as f64 / 255.0, g as f64 / n as f64 / 255.0, b as f64 / n as f64 / 255.0))
        })();
        *slot = Some((path.to_path_buf(), v));
        v
    })
}

pub fn paint_wallpaper_region(ctx: &Context, path: &std::path::Path, sw: i32, sh: i32, win_x: i32, win_y: i32, w: i32, h: i32) {
    if sw <= 0 || sh <= 0 {
        return;
    }
    let drawn = WALLPAPER_CACHE.with(|c| {
        let mut slot = c.borrow_mut();
        let stale = slot
            .as_ref()
            .map(|(p, cw, ch, _)| p != path || *cw != sw || *ch != sh)
            .unwrap_or(true);
        if stale {
            // Decode the source, cover-crop it onto a screen-size
            // surface, then DROP the source (v0.0.15: retaining it
            // cost 8.3 MB per backdrop-painting component).
            let Some(source) = load_image_surface(path) else {
                return false;
            };
            let (iw, ih) = (source.width() as f64, source.height() as f64);
            if iw < 1.0 || ih < 1.0 {
                return false;
            }
            let (cw, ch) = ((sw / 2).max(1), (sh / 2).max(1));
            let cover = new_surface(cw, ch);
            {
                let cctx = match Context::new(&cover) {
                    Ok(c) => c,
                    Err(_) => return false,
                };
                // Shared Fill layout (v0.0.229): the
                // backdrop crop is the desktop crop.
                let l = markhor_theme::wallpaper::layout(
                    markhor_theme::wallpaper::Mode::Fill, iw, ih, cw as f64, ch as f64);
                paint_laid_out(&cctx, &source, 0.0, 0.0, cw as f64, ch as f64, &l);
            }
            cover.flush();
            *slot = Some((path.to_path_buf(), sw, sh, cover));
            drop(source);
            trim_heap();
        }
        let cover = &slot.as_ref().unwrap().3;
        let _ = ctx.save();
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.clip();
        // Half-resolution cover: upscale 2x into screen coords.
        ctx.translate(-win_x as f64, -win_y as f64);
        ctx.scale(2.0, 2.0);
        let _ = ctx.set_source_surface(cover, 0.0, 0.0);
        let _ = ctx.paint();
        let _ = ctx.restore();
        true
    });
    if !drawn {
        // No wallpaper file: fall back to an opaque dark fill —
        // still better than the framebuffer's black-with-alpha-0
        // garbage, and visibly a backdrop, not a glitch.
        set(ctx, Rgba(0.12, 0.12, 0.14, 1.0));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
    }
}

// --- Dynamic Calendar icon -------------------------------------
//
// Owner report 2026-12-18: the Dock Calendar icon showed "26" on
// 18 December. That number is baked into the vendored pack art
// (WhiteSur calendar.svg paints a red 26; MacTahoe paints
// "Tue 1"), so no file the resolver can pick is ever right for
// more than a day. macOS solves this by drawing the Calendar
// icon live, and so does Markhor: IconCache paints a white
// squircle with the red weekday over the real day number, in
// this crate so every surface that draws app icons through the
// cache (Dock, Markpad, Moonlight search, notifications,
// Mission Deck) agrees. Rasters are cached per date + pixel
// size in the scaled-variant cache; retained-mode callers put
// dynamic_icon_version() in their node version, and the Dock
// polls calendar_icon_date() in its housekeeping so the icon
// flips at local midnight without a restart.
//
// Pack policy: the live icon replaces the BUNDLED mac packs
// (WhiteSur / MacTahoe and their variants — the art known to
// bake a wrong date) and the no-pack-equivalent fallback (our
// neutral hicolor dots). An explicitly chosen third-party pack
// that ships its own calendar keeps it, per the owner's
// v0.0.212 "pack icon wins over custom renders" rule — we do
// not second-guess a pack the user picked, and a neutral
// third-party calendar is not wrong the way a baked 26 is.
//
// Colours are icon ART, not UI chrome: like the letter tile
// below (and the SVG tiles beside it) they do not follow theme
// tokens — a Calendar that turned blue with the accent, or
// dark with the mode, would stop looking like the macOS icon.
// The red is our own calendar SVG's #fc3c44; IconCache carries
// no Theme, so tokens are not reachable here in any case.
//
// Test/proof hook: MARKHOR_CALENDAR_ICON_DATE=YYYY-MM-DD forces
// the painted date for the whole process (invalid values are
// ignored). Used by scripts/calendar-icon-proof.sh to prove a
// second date without moving the system clock; never set in a
// real session.

/// Days since 1970-01-01 for a civil date (Howard Hinnant).
/// Duplicated in miniature from markhor-appkit, which depends
/// on this crate and so cannot be called from here.
fn calendar_days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as i64;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146097 + doe - 719468
}

fn calendar_civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((if m <= 2 { y + 1 } else { y }) as i32, m as u32, d as u32)
}

fn calendar_days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (calendar_days_from_civil(ny, nm, 1) - calendar_days_from_civil(y, m, 1)) as u32
}

/// "Fri" for a civil date. 1970-01-01 was a Thursday.
fn calendar_weekday_abbrev(y: i32, m: u32, d: u32) -> &'static str {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let days = calendar_days_from_civil(y, m, d);
    DAYS[(((days + 3) % 7 + 7) % 7) as usize]
}

/// Strict YYYY-MM-DD (the proof hook); a date that does not
/// exist (2026-02-30) is rejected, never painted.
fn parse_calendar_icon_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut it = s.trim().split('-');
    let (y, m, d) = (
        it.next()?.parse::<i32>().ok()?,
        it.next()?.parse::<u32>().ok()?,
        it.next()?.parse::<u32>().ok()?,
    );
    if it.next().is_some()
        || !(1900..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || d < 1
        || d > calendar_days_in_month(y, m)
    {
        return None;
    }
    Some((y, m, d))
}

/// Seconds until the cached date must be re-read: just past
/// local midnight, but never more than a minute away, so a
/// clock / timezone change (or a DST day, where wall-clock
/// arithmetic to midnight is an hour off) is picked up within
/// the minute. Pure.
fn calendar_recheck_secs(h: u32, mi: u32, s: u32) -> u64 {
    let to_midnight = 86_400u64.saturating_sub(h as u64 * 3600 + mi as u64 * 60 + s as u64);
    (to_midnight + 1).min(60)
}

/// The local date the Calendar icon paints, (year, month, day).
/// In-process local time (honours TZ; no chrono in the
/// tree), UTC civil as the fallback — and CACHED, because
/// the Dock asks in its housekeeping and magnification
/// repaints ask per frame: recomputed at most once a minute
/// and once just past midnight (calendar_recheck_secs).
pub fn calendar_icon_date() -> (i32, u32, u32) {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Option<((i32, u32, u32), std::time::Instant)>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    if let Some((date, recheck)) = *guard {
        if now < recheck {
            return date;
        }
    }
    if let Ok(forced) = std::env::var("MARKHOR_CALENDAR_ICON_DATE") {
        if let Some(date) = parse_calendar_icon_date(&forced) {
            // Proof hook: fixed for the process.
            *guard = Some((date, now + std::time::Duration::from_secs(86_400)));
            return date;
        }
    }
    // In-process local time (perf 2026-12-23; was a `date`
    // subprocess, cached but still a fork a minute per shell
    // component).
    let found = markhor_core::local_time_parts().map(|p| {
        ((p.y, p.m, p.d), calendar_recheck_secs(p.h, p.mi, p.s))
    });
    let (date, secs) = found.unwrap_or_else(|| {
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (calendar_civil_from_days(unix.div_euclid(86_400)), 60)
    });
    *guard = Some((date, now + std::time::Duration::from_secs(secs)));
    date
}

fn is_calendar_icon_name(name: &str) -> bool {
    matches!(name, "markhor-calendar" | "calendar")
}

/// Node-version fragment for retained-mode surfaces: the
/// painted date when this app can draw the live Calendar icon
/// (by name, by the gnome-calendar remap, or by its Calendar
/// category), "" otherwise. Without it a scene node keeps its
/// cached raster across midnight — the same stale date, one
/// layer down. Including it for an app that ends up keeping
/// pack art costs one repaint a day.
pub fn dynamic_icon_version(name: &str, categories: &str) -> String {
    let live = is_calendar_icon_name(name)
        || matches!(name, "org.gnome.Calendar" | "gnome-calendar")
        || IconCache::category_icon(categories) == Some("calendar");
    if !live {
        return String::new();
    }
    let (y, m, d) = calendar_icon_date();
    format!("{y:04}-{m:02}-{d:02}")
}

/// Text whose INK is `ink_h` tall (capped at `max_w` wide),
/// centred on `cx` with its ink top at `ink_top`. Measured at
/// a large size, then re-measured at the real one so pango
/// hints the glyphs that actually land — "1", "18" and "31"
/// all paint the same height on the same line.
fn paint_icon_text(
    ctx: &Context,
    cx: f64,
    ink_top: f64,
    ink_h: f64,
    max_w: f64,
    weight: Weight,
    color: Rgba,
    text: &str,
) {
    let (_, _, iw, ih, _, _, _) = text_ink(ctx, "Inter", 100.0, weight, text);
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    let size = 100.0 * (ink_h / ih).min(max_w / iw);
    let (ix, iy, iw, _, _, _, _) = text_ink(ctx, "Inter", size, weight, text);
    draw_text(ctx, cx - ix - iw / 2.0, ink_top - iy, "Inter", size, weight, color, text);
}

/// The live Calendar tile in a `size` box at the origin.
/// Geometry is measured against the neighbours it sits beside:
/// r100fix1 measurement (icon_optical_measure) puts pack
/// tiles' solid body at 80% of slot (85% with shadow), not
/// the 94-96% once assumed — the live tile at 94% stood out
/// oversized exactly like a full-bleed foreign icon. Tile
/// is 82% / 22.5% corner, inside the solid cap.
fn paint_calendar_icon(ctx: &Context, size: f64, (y, m, d): (i32, u32, u32)) {
    // Grayscale AA: subpixel fringes show on a transparent
    // raster. with_gray_text below enforces this even when
    // the global smoothing choice is subpixel/none.
    let tile = size * 0.82;
    // Bottom on the shared 96% icon baseline.
    let (tx, ty) = ((size - tile) / 2.0, size * 0.96 - tile);
    let radius = tile * 0.225;
    // Soft ground shadow, kept inside the slot (a Dock node
    // clips at its slot edge) and subtle enough that the
    // clip never reads as a line.
    {
        let px = size.round().max(1.0) as i32;
        let sil = new_surface(px, px);
        if let Ok(sctx) = Context::new(&sil) {
            fill_rounded(&sctx, tx, ty, tile, tile, radius, Rgba(0.0, 0.0, 0.0, 1.0));
        }
        sil.flush();
        let blurred = blur_surface(&sil, px, px, ((size / 12.0) as i32).clamp(2, 8));
        let _ = ctx.save();
        ctx.translate(0.0, size * 0.02);
        let _ = ctx.set_source_surface(&blurred, 0.0, 0.0);
        let _ = ctx.paint_with_alpha(0.20);
        let _ = ctx.restore();
    }
    // White page, light grey toward the foot, hairline edge so
    // it keeps its shape on the light Dock card.
    let _ = ctx.save();
    rounded_rect(ctx, tx, ty, tile, tile, radius);
    ctx.clip();
    vertical_gradient(
        ctx,
        tx,
        ty,
        tile,
        tile,
        Rgba(1.0, 1.0, 1.0, 1.0),
        Rgba(0.925, 0.925, 0.945, 1.0),
    );
    let _ = ctx.restore();
    stroke_rounded(
        ctx,
        tx,
        ty,
        tile,
        tile,
        radius,
        Rgba(0.0, 0.0, 0.0, 0.13),
        (size / 64.0).clamp(0.75, 2.0),
    );
    // Current-macOS layout: red weekday over the day number.
    // No month — macOS does not show one, and at Dock size a
    // third line would shrink the number that matters.
    with_gray_text(|| {
    paint_icon_text(
        ctx,
        size / 2.0,
        ty + tile * 0.125,
        tile * 0.165,
        tile * 0.72,
        Weight::Semibold,
        Rgba(0.988, 0.235, 0.267, 1.0),
        calendar_weekday_abbrev(y, m, d),
    );
    paint_icon_text(
        ctx,
        size / 2.0,
        ty + tile * 0.375,
        tile * 0.42,
        tile * 0.78,
        Weight::Medium,
        Rgba(0.11, 0.11, 0.12, 1.0),
        &d.to_string(),
    );
    });
}

pub struct IconCache {
    theme: String,
    /// v0.0.226: freedesktop roots + parsed Inherits chain for
    /// the selected theme, rebuilt on set_theme.
    roots: IconRoots,
    /// Built on first lookup, not in new(): every app
    /// constructs an IconCache at startup, several
    /// (Calculator, Clock…) draw no theme icon at all, and
    /// parsing index.theme across every base + Inherits
    /// chain was paid before their first paint
    /// (2026-12-19 low-spec launch audit).
    chain: std::cell::OnceCell<Vec<ChainTheme>>,
    /// Directory -> file names present, listed once per
    /// directory. Candidate resolution used to exists()-
    /// stat every (theme dir x extension x name alternate)
    /// path per icon — ~1,200 statx, 894 of them misses, in
    /// one Calculator startup (strace). One read_dir per
    /// directory answers every later icon. A name was
    /// already negative-cached per process, so an icon
    /// installed mid-run behaved the same before.
    dir_index: std::cell::RefCell<
        std::collections::HashMap<std::path::PathBuf, std::collections::HashSet<String>>>,
    cache: std::collections::HashMap<String, Option<ImageSurface>>,
    /// Alpha-trim boxes (item N2): icon name -> ((left, top,
    /// width, height) of any paint, same for the solid body
    /// alpha > 160) inside the rasterised surface, so grid
    /// surfaces (Dock, Markpad) can normalise every icon to
    /// the same optical box (r100fix1 solid cap).
    trims: std::collections::HashMap<String, ((f64, f64, f64, f64), (f64, f64, f64, f64))>,
    /// Item P6: mac-style remap layer — the curated override map
    /// (data file when installed, compiled-in fallback otherwise)
    /// and the owner's preference flag (default ON).
    mac_remap_on: bool,
    remap: std::collections::HashMap<String, String>,
    /// v0.1.4 scaled variants: "key@size" -> icon pre-rendered
    /// at exactly that pixel size (optical trim applied), so
    /// Dock magnification frames paint 1:1 instead of
    /// cairo-scaling the 128 px source on every repaint.
    /// Bounded: cleared whole past 384 entries (a magnification
    /// sweep visits ~25 sizes x ~12 icons; weak hardware keeps
    /// at most a few MB here).
    scaled: std::collections::HashMap<String, ImageSurface>,
    /// Live-Calendar decision for the selected pack (see the
    /// dynamic Calendar icon note above), resolved once —
    /// resolve_origin stats the filesystem and must never run
    /// per magnification frame. Dropped on set_theme.
    dynamic_calendar: Option<bool>,
    /// S6-002 root: a file that EXISTS but failed to decode
    /// (transient rsvg failure, half-written cache) is not
    /// negative-cached for the process lifetime — retried
    /// after a cooldown, so a poisoned first lookup cannot
    /// blank an icon until restart, and a truly corrupt
    /// icon cannot spawn rsvg every frame either.
    decode_failed: std::collections::HashMap<String, std::time::Instant>,
}

/// Item P6: the compiled-in copy of assets/icon-remap.json. The
/// data file is authoritative when installed; this fallback keeps
/// dev runs (no /usr/share/markhor) behaving identically. The unit
/// test `remap_data_matches_builtin` fails if the two drift.
const BUILTIN_REMAP: &[(&str, &str)] = &[
    ("htop", "utilities-system-monitor"),
    ("org.gnome.SystemMonitor", "utilities-system-monitor"),
    ("gnome-system-monitor", "utilities-system-monitor"),
    ("ksysguard", "utilities-system-monitor"),
    ("stacer", "utilities-system-monitor"),
    ("org.gnome.Software", "softwarecenter"),
    ("gnome-software", "softwarecenter"),
    ("org.kde.discover", "softwarecenter"),
    ("pamac-manager", "softwarecenter"),
    ("pamac", "softwarecenter"),
    ("synaptic", "softwarecenter"),
    ("mintinstall", "softwarecenter"),
    ("snap-store", "softwarecenter"),
    ("ubuntu-software", "softwarecenter"),
    ("org.gnome.Terminal", "utilities-terminal"),
    ("gnome-terminal", "utilities-terminal"),
    ("org.xfce.terminal", "utilities-terminal"),
    ("xfce4-terminal", "utilities-terminal"),
    ("konsole", "utilities-terminal"),
    ("org.kde.konsole", "utilities-terminal"),
    ("terminator", "utilities-terminal"),
    ("tilix", "utilities-terminal"),
    ("com.gexperts.Tilix", "utilities-terminal"),
    ("alacritty", "utilities-terminal"),
    ("kitty", "utilities-terminal"),
    ("xterm", "utilities-terminal"),
    ("org.gnome.Console", "utilities-terminal"),
    ("kgx", "utilities-terminal"),
    ("gedit", "text-editor"),
    ("org.gnome.gedit", "text-editor"),
    ("org.gnome.TextEditor", "text-editor"),
    ("gnome-text-editor", "text-editor"),
    ("mousepad", "text-editor"),
    ("org.xfce.mousepad", "text-editor"),
    ("kate", "text-editor"),
    ("org.kde.kate", "text-editor"),
    ("pluma", "text-editor"),
    ("xed", "text-editor"),
    ("eog", "image-viewer"),
    ("org.gnome.eog", "image-viewer"),
    ("org.gnome.Loupe", "image-viewer"),
    ("loupe", "image-viewer"),
    ("gwenview", "image-viewer"),
    ("org.kde.gwenview", "image-viewer"),
    ("ristretto", "image-viewer"),
    ("org.xfce.ristretto", "image-viewer"),
    ("shotwell", "image-viewer"),
    ("org.gnome.Nautilus", "file-manager"),
    ("nautilus", "file-manager"),
    ("org.xfce.thunar", "file-manager"),
    ("thunar", "file-manager"),
    ("nemo", "file-manager"),
    ("caja", "file-manager"),
    ("org.kde.dolphin", "file-manager"),
    ("dolphin", "file-manager"),
    ("pcmanfm", "file-manager"),
    ("org.gnome.Calculator", "markhor-calculator"),
    ("gnome-calculator", "markhor-calculator"),
    ("org.gnome.Calendar", "markhor-calendar"),
    ("gnome-calendar", "markhor-calendar"),
    ("org.gnome.clocks", "markhor-clock"),
    ("gnome-clocks", "markhor-clock"),
    ("org.gnome.Contacts", "markhor-contacts"),
    ("gnome-contacts", "markhor-contacts"),
    ("org.gnome.Maps", "markhor-maps"),
    ("gnome-maps", "markhor-maps"),
    ("org.gnome.Weather", "markhor-weather"),
    ("gnome-weather", "markhor-weather"),
    ("org.gnome.Podcasts", "markhor-podcasts"),
    ("org.gnome.FontViewer", "markhor-fonts"),
    ("gnome-font-viewer", "markhor-fonts"),
    ("org.gnome.Screenshot", "markhor-screenshot"),
    ("gnome-screenshot", "markhor-screenshot"),
    ("libreoffice-startcenter", "libreoffice"),
    ("gvim", "vim"),
    ("display-im6.q16", "display-im6.q16"),
    ("obconf", "preferences-system"),
    ("org.xfce.terminal-settings", "preferences-system"),
    ("org.gimp.GIMP", "gimp"),
    ("org.inkscape.Inkscape", "inkscape"),
    ("org.blender.Blender", "blender"),
    ("org.kde.krita", "krita"),
    ("org.kde.digikam", "digikam"),
    ("org.darktable.Darktable", "darktable"),
    ("com.visualstudio.code", "visual-studio-code"),
    ("org.mozilla.firefox", "firefox"),
    ("org.mozilla.thunderbird", "thunderbird"),
    ("org.chromium.Chromium", "chromium"),
    ("com.google.Chrome", "google-chrome"),
    ("org.brave.Browser", "brave"),
    ("com.brave.Browser", "brave"),
    ("org.telegram.desktop", "telegram"),
    ("com.discordapp.Discord", "discord"),
    ("org.videolan.VLC", "vlc"),
    ("io.mpv.Mpv", "mpv"),
    ("org.gnome.Totem", "org.gnome.Totem"),
    ("org.gnome.Rhythmbox3", "rhythmbox"),
    ("org.audacityteam.Audacity", "audacity"),
    ("org.kde.kdenlive", "kdenlive"),
    ("org.shotcut.Shotcut", "shotcut"),
    ("org.obsproject.Studio", "obs"),
    ("org.gnome.FileRoller", "file-roller"),
    ("org.kde.ark", "file-roller"),
    ("org.gnome.DiskUtility", "gnome-disks"),
    ("org.gnome.baobab", "baobab"),
    ("ca.desrt.dconf-editor", "dconf-editor"),
    ("org.gnome.tweaks", "preferences-system"),
    ("org.gnome.Extensions", "extensions"),
    ("com.github.tchx84.Flatseal", "flatseal"),
    ("org.transmissionbt.Transmission", "transmission"),
    ("org.qbittorrent.qBittorrent", "qbittorrent"),
    ("org.filezillaproject.Filezilla", "filezilla"),
    ("org.remmina.Remmina", "remmina"),
    ("org.gnome.Boxes", "gnome-boxes"),
    ("org.wireshark.Wireshark", "wireshark"),
    ("com.bitwarden.desktop", "bitwarden"),
    ("com.slack.Slack", "slack"),
    ("us.zoom.Zoom", "Zoom"),
    ("com.skype.Client", "skype"),
    ("org.kde.okular", "okular"),
    ("org.gnome.Evince", "image-viewer"),
    ("com.calibre_ebook.calibre", "calibre"),
    ("org.gnome.SimpleScan", "scanner"),
    ("org.gnome.Cheese", "cheese"),
    ("org.gnome.Snapshot", "camera-photo"),
    ("org.pitivi.Pitivi", "pitivi"),
    ("org.openshot.OpenShot", "openshot"),
    ("fr.handbrake.ghb", "multimedia-player"),
    ("org.kde.k3b", "brasero"),
    ("org.gnome.DejaDup", "deja-dup"),
    ("org.gnome.Epiphany", "web-browser"),
    ("org.kde.konqueror", "konqueror"),
    ("org.kde.kdevelop", "applications-development"),
    ("org.qt-project.qtcreator", "qtcreator"),
    ("org.geany.Geany", "geany"),
    ("org.eclipse.Java", "eclipse"),
    ("com.jetbrains.IntelliJ-IDEA-Community", "idea"),
    ("dev.zed.Zed", "zed"),
    ("com.sublimehq.SublimeText", "sublime-text"),
    ("org.freecad.FreeCAD", "freecad"),
    ("org.librecad.LibreCAD", "librecad"),
    ("org.scribus.Scribus", "scribus"),
    ("org.godotengine.Godot", "godot"),
    ("com.google.AndroidStudio", "android-studio"),
    ("org.kde.plasma-systemmonitor", "utilities-system-monitor"),
    ("io.missioncenter.MissionCenter", "io.missioncenter.MissionCenter"),
    ("net.nokyan.Resources", "net.nokyan.Resources"),
    ("org.gnome.seahorse.Application", "preferences-system"),
    ("org.keepassxc.KeePassXC", "preferences-system"),
    ("org.signal.Signal", "signal-desktop"),
    ("io.elementary.files", "file-manager"),
    ("pcmanfm-qt", "file-manager"),
    ("org.xfce.xfce4-taskmanager", "utilities-system-monitor"),
    ("xfce4-taskmanager", "utilities-system-monitor"),
    ("btop", "btop"),
    ("featherpad", "featherpad"),
    ("org.featherpad.FeatherPad", "featherpad"),
    ("com.github.maoschanz.drawing", "com.github.maoschanz.drawing"),
    ("com.github.xournalpp.xournalpp", "com.github.xournalpp.xournalpp"),
    ("com.github.johnfactotum.Foliate", "foliate"),
    ("org.yorba.shotwell", "shotwell"),
    ("org.shotwell.Shotwell", "shotwell"),
    ("org.nomacs.ImageLounge", "nomacs"),
    ("com.github.rafostar.Clapper", "multimedia-player"),
    ("io.github.celluloid_player.Celluloid", "multimedia-player"),
    ("org.strawberrymusicplayer.strawberry", "strawberry"),
    ("com.github.neithern.g4music", "g4music"),
    // Icon-coverage round (2026-12-11): name variants of the
    // owner's dock set + flatpak ids that fell to category glyphs;
    // claude-desktop is drawn in assets/icons/markhor-extra.
    ("/usr/share/pixmaps/python3.12.xpm", "python"),
    ("/usr/share/snapd/snapcraft-logo-bird.svg", "softwarecenter"),
    ("chromium-browser", "chromium"),
    ("claude", "claude-desktop"),
    ("claude-desktop", "claude-desktop"),
    ("code", "visual-studio-code"),
    ("code-oss", "visual-studio-code"),
    ("codium", "vscodium"),
    ("com.anthropic.Claude", "claude-desktop"),
    ("com.axosoft.GitKraken", "gitkraken"),
    ("com.docker.Docker", "docker"),
    ("com.getpostman.Postman", "postman"),
    ("com.github.eneshecan.WhatsAppForLinux", "whatsapp"),
    ("com.spotify.Client", "spotify-client"),
    ("com.valvesoftware.Steam", "steam"),
    ("com.vscodium.codium", "vscodium"),
    ("dev.warp.Warp", "utilities-terminal"),
    ("docker-desktop", "docker"),
    ("element", "element-desktop"),
    ("firefox-developer-edition", "firefox-developer-icon"),
    ("firefox-esr", "firefox"),
    ("foot", "utilities-terminal"),
    ("gnome-control-center", "preferences-system"),
    ("google-chrome-beta", "google-chrome"),
    ("google-chrome-stable", "google-chrome"),
    ("guvcview", "camera-photo"),
    ("im.riot.Riot", "element-desktop"),
    ("io.element.Element", "element-desktop"),
    ("io.github.mimbrero.WhatsAppDesktop", "whatsapp"),
    ("md.obsidian.Obsidian", "obsidian"),
    ("mozilla-firefox", "firefox"),
    ("mozilla-thunderbird", "thunderbird"),
    ("net.thunderbird.Thunderbird", "thunderbird"),
    ("obs-studio", "obs"),
    ("org.gnome.Settings", "preferences-system"),
    ("org.kde.systemsettings", "preferences-system"),
    ("org.libreoffice.LibreOffice", "libreoffice"),
    ("org.libreoffice.LibreOffice.base", "libreoffice-base"),
    ("org.libreoffice.LibreOffice.calc", "libreoffice-calc"),
    ("org.libreoffice.LibreOffice.draw", "libreoffice-draw"),
    ("org.libreoffice.LibreOffice.impress", "libreoffice-impress"),
    ("org.libreoffice.LibreOffice.math", "libreoffice-math"),
    ("org.libreoffice.LibreOffice.writer", "libreoffice-writer"),
    ("org.wezfurlong.wezterm", "utilities-terminal"),
    ("python3", "python"),
    ("signal", "signal-desktop"),
    ("spotify", "spotify-client"),
    ("systemsettings", "preferences-system"),
    ("telegram-desktop", "telegram"),
    ("webcamoid", "camera-photo"),
    ("wezterm", "utilities-terminal"),
    ("xfce4-settings-manager", "preferences-system"),
    ("zoom", "Zoom"),
];

/// Item P6: load the remap data file from the first location
/// that has it (clean-root gate root, system install, dev tree),
/// else the compiled-in copy.
fn load_remap() -> std::collections::HashMap<String, String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(root) = IconCache::icon_root() {
        candidates.push(root.join("usr/share/markhor/icon-remap.json"));
    }
    candidates.push(std::path::PathBuf::from("/usr/share/markhor/icon-remap.json"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            candidates.push(dir.join("assets/icon-remap.json"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets/icon-remap.json"));
    }
    for path in &candidates {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(obj) = v.as_object() {
                    let map: std::collections::HashMap<String, String> = obj
                        .iter()
                        .filter(|(k, _)| !k.starts_with('_'))
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect();
                    if !map.is_empty() {
                        return map;
                    }
                }
            }
        }
    }
    BUILTIN_REMAP.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Raster size for on-demand SVG rasterisation (v0.0.15 memory
/// pass: 192 -> 128). The largest resident draws are Markpad
/// cells (72 px) and the magnified Dock (72 px at the default
/// 48 px icon token x 1.5 magnification), so 128 keeps ~1.8x
/// headroom over every default draw while each cached surface
/// drops from 147 KB to 65 KB. Only a user who raises the Dock
/// icon token towards its 96 px maximum AND magnifies past
/// 128 px sees a slight upscale — the same trade every icon
/// theme makes with its largest shipped size.
const ICON_RASTER_PX: u32 = 128;

/// In-process SVG rasterisation through librsvg, dlopen'd at
/// runtime (no link dependency: the .so ships with the
/// librsvg2-bin Depends, and a system without it falls back
/// to the rsvg-convert subprocess path below).
///
/// Perf round 2026-12-24 (owner: "desktop still feels slow
/// and takes too much time to open apps"): every glyph and
/// SVG icon used to fork rsvg-convert before first paint —
/// strace counted ~8 spawns in Settings, ~6 in Files, ~4 in
/// the panel, each paying process start + librsvg/cairo
/// init + a full PATH search, sequentially, on the weak
/// RDP box. Worse, when rsvg-convert was missing/failing
/// the disk cache never filled, so every app paid the
/// failed-fork storm on every launch forever. Rendering
/// in-process costs ~1-3 ms per glyph/icon and cannot
/// fork-storm.
mod rsvg {
    use std::ffi::{c_char, c_int, c_void};
    use std::sync::OnceLock;

    #[repr(C)]
    struct RsvgRectangle {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }
    type HandleNew = unsafe extern "C" fn(*const u8, usize, *mut *mut c_void) -> *mut c_void;
    type RenderDoc =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const RsvgRectangle, *mut *mut c_void) -> c_int;
    type Unref = unsafe extern "C" fn(*mut c_void);
    type ErrorFree = unsafe extern "C" fn(*mut c_void);

    pub struct Lib {
        new_from_data: HandleNew,
        render_document: RenderDoc,
        unref: Unref,
        error_free: Option<ErrorFree>,
    }
    // Function pointers into a dlopen'd library that is never
    // unloaded; safe to share.
    unsafe impl Sync for Lib {}
    unsafe impl Send for Lib {}

    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    pub fn lib() -> Option<&'static Lib> {
        static LIB: OnceLock<Option<Lib>> = OnceLock::new();
        LIB.get_or_init(|| unsafe {
            const RTLD_NOW: c_int = 2;
            let mut handle = std::ptr::null_mut();
            for name in ["librsvg-2.so.2\0", "librsvg-2.so\0"] {
                handle = dlopen(name.as_ptr() as *const c_char, RTLD_NOW);
                if !handle.is_null() {
                    break;
                }
            }
            if handle.is_null() {
                return None;
            }
            let sym = |s: &str| dlsym(handle, s.as_ptr() as *const c_char);
            let new_from_data = sym("rsvg_handle_new_from_data\0");
            let render_document = sym("rsvg_handle_render_document\0");
            let unref = sym("g_object_unref\0");
            if new_from_data.is_null() || render_document.is_null() || unref.is_null() {
                return None;
            }
            let error_free = sym("g_error_free\0");
            Some(Lib {
                new_from_data: std::mem::transmute::<*mut c_void, HandleNew>(new_from_data),
                render_document: std::mem::transmute::<*mut c_void, RenderDoc>(render_document),
                unref: std::mem::transmute::<*mut c_void, Unref>(unref),
                error_free: if error_free.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, ErrorFree>(error_free))
                },
            })
        })
        .as_ref()
    }

    /// Render SVG bytes into a fresh ARgb32 surface of w x h.
    pub fn render(data: &[u8], w: i32, h: i32) -> Option<super::ImageSurface> {
        let lib = lib()?;
        unsafe {
            let mut err: *mut c_void = std::ptr::null_mut();
            let handle = (lib.new_from_data)(data.as_ptr(), data.len(), &mut err);
            if handle.is_null() {
                if !err.is_null() {
                    if let Some(free) = lib.error_free {
                        free(err);
                    }
                }
                return None;
            }
            let surf = super::new_surface(w, h);
            let ok = {
                let ctx = super::Context::new(&surf).ok()?;
                let viewport = RsvgRectangle {
                    x: 0.0,
                    y: 0.0,
                    width: w as f64,
                    height: h as f64,
                };
                let mut err: *mut c_void = std::ptr::null_mut();
                let ok = (lib.render_document)(
                    handle,
                    ctx.to_raw_none() as *mut c_void,
                    &viewport,
                    &mut err,
                );
                if !err.is_null() {
                    if let Some(free) = lib.error_free {
                        free(err);
                    }
                }
                ok != 0
            };
            (lib.unref)(handle);
            if ok {
                surf.flush();
                Some(surf)
            } else {
                None
            }
        }
    }
}

/// Rasterise SVG bytes in-process when librsvg is present.
fn rasterize_svg_bytes(data: &[u8], px: u32) -> Option<ImageSurface> {
    rsvg::render(data, px as i32, px as i32)
}

/// rsvg-convert resolved ONCE per process (absolute path, or
/// None). Command::new("rsvg-convert") re-searches PATH on
/// every spawn (~16 execve attempts in strace), and when the
/// tool is missing every glyph/icon retried that storm on
/// every launch because the disk cache never filled
/// (2026-12-24 perf round).
fn rsvg_convert_path() -> Option<&'static std::path::Path> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).find_map(|dir| {
            let p = dir.join("rsvg-convert");
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&p)
                .ok()
                .filter(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .map(|_| p)
        })
    })
    .as_deref()
}

/// Directory holding rasterised SVG icons for one theme:
/// ~/.cache/markhor/icons/<theme>/ (XDG_CACHE_HOME honoured).
fn icon_raster_cache_dir(theme: &str) -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            let mut h = std::path::PathBuf::from(
                std::env::var("HOME").unwrap_or_else(|_| "/root".into()),
            );
            h.push(".cache");
            h
        });
    base.join("markhor").join("icons").join(theme)
}

/// Rasterise an SVG file to a PNG in the disk cache with
/// rsvg-convert (the same tool tools/build-assets.sh uses at
/// package time) and return the PNG path. A cached raster is reused
/// while it is at least as new as the SVG. Returns None when
/// rsvg-convert is unavailable or fails — callers fall back to PNG
/// icons, so a missing converter never breaks the shell.
fn rasterize_svg(svg: &std::path::Path, theme: &str, name: &str) -> Option<std::path::PathBuf> {
    let dir = icon_raster_cache_dir(theme);
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    let out = dir.join(format!("{}@{}.png", safe, ICON_RASTER_PX));
    let fresh = match (std::fs::metadata(&out), std::fs::metadata(svg)) {
        (Ok(o), Ok(s)) => match (o.modified(), s.modified()) {
            (Ok(om), Ok(sm)) => om >= sm,
            _ => false,
        },
        _ => false,
    };
    if fresh {
        return Some(out);
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let tmp = dir.join(format!(".tmp-{}-{}.png", safe, std::process::id()));
    // Phase 6 hang audit: bounded — a wedged rsvg-convert
    // on the paint path must not stall the app forever.
    let status = markhor_core::run_command_timeout(
        std::process::Command::new(rsvg_convert_path()?)
            .args(["-w", &ICON_RASTER_PX.to_string(), "-h", &ICON_RASTER_PX.to_string()])
            .arg(svg)
            .args(["-o"])
            .arg(&tmp),
        markhor_core::COMMAND_TIMEOUT,
    )
    .map(|o| o.status);
    match status {
        Ok(s) if s.success() => {
            if std::fs::rename(&tmp, &out).is_ok() {
                Some(out)
            } else {
                let _ = std::fs::remove_file(&tmp);
                None
            }
        }
        _ => {
            let _ = std::fs::remove_file(&tmp);
            None
        }
    }
}

/// v0.0.226 (owner round 2 slice 3, audit B): where a resolved
/// icon actually came from. The Settings pack list and the
/// per-pack audit gate classify with this so a pack is only
/// credited for icons it (or its Inherits chain) really ships —
/// never for the custom markhor-* hicolor art or a symbolic glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconOrigin {
    /// Selected pack, its Inherits chain, or the vendored
    /// WhiteSur/MacTahoe sibling cross-fill.
    Pack,
    /// markhor-extra internal supplement (always searched).
    Supplement,
    /// hicolor fallback (first-party markhor-* custom art lives here).
    Custom,
    /// /usr/share/pixmaps.
    Pixmaps,
    /// Symbolic (monochrome) glyph — last resort before the
    /// generic artwork, never ahead of a colour icon or custom art.
    Symbolic,
}

/// One row of the honest icon-pack list (Settings modal).
#[derive(Debug, Clone)]
pub struct IconThemeInfo {
    pub name: String,
    pub detail: String,
    /// Preview samples resolving from the pack itself (+Inherits).
    pub preview_from_pack: usize,
    pub preview_total: usize,
}

/// Preview samples shown in the Settings icon-theme modal; the
/// scan-time gate resolves exactly these through the real
/// resolver, so a listed pack is one that actually renders.
pub const ICON_PREVIEW_SAMPLES: &[(&str, &str)] = &[
    ("markhor-files", "Minder"),
    ("markhor-settings", "Settings"),
    ("terminal", "Terminal"),
    ("firefox", "Browser"),
    ("trash", "Trash"),
];

/// One declared icon directory from index.theme (or discovered
/// by scanning a theme without one).
#[derive(Debug, Clone)]
struct ThemeDirSpec {
    rel: String,
    size: i32,
    scale: i32,
    max_size: i32,
    context: String,
    scalable: bool,
    symbolic: bool,
}

impl ThemeDirSpec {
    /// Preference order inside one theme: colour before symbolic,
    /// scalable before fixed, larger effective size first (the
    /// raster is 128px; downscaling beats upscaling), then
    /// context (apps before places before devices ...).
    fn rank(&self) -> (u8, u8, i64, u8) {
        let ctx = match self.context.to_ascii_lowercase().as_str() {
            "applications" | "apps" => 0,
            "places" => 1,
            "devices" => 2,
            "categories" => 3,
            "mimetypes" | "mimes" => 4,
            "status" => 5,
            "actions" => 6,
            "emblems" => 7,
            _ => 8,
        };
        let effective = if self.scalable {
            self.max_size.max(512)
        } else if self.size > 0 {
            self.size * self.scale.max(1)
        } else {
            48
        };
        (
            self.symbolic as u8,
            if self.scalable { 0 } else { 1 },
            -(effective as i64),
            ctx,
        )
    }
}

/// A theme in the resolution chain: one on-disk root plus its
/// declared directories, best first.
#[derive(Debug, Clone)]
struct ChainTheme {
    root: std::path::PathBuf,
    dirs: Vec<ThemeDirSpec>,
    hicolor: bool,
}

/// Where icon themes live. `bases` are freedesktop base dirs in
/// precedence order (user, system, dev tree); `flat_bases` hold
/// the vendored flat packs (/usr/share/markhor/icons). MARKHOR_ICON_ROOT
/// (clean-root gate) confines both under the unpacked .deb root.
#[derive(Debug, Clone)]
struct IconRoots {
    bases: Vec<std::path::PathBuf>,
    flat_bases: Vec<std::path::PathBuf>,
    pixmaps: std::path::PathBuf,
}

impl IconRoots {
    fn discover() -> IconRoots {
        if let Some(root) = IconCache::icon_root() {
            return IconRoots {
                bases: vec![root.join("usr/share/icons")],
                flat_bases: vec![root.join("usr/share/markhor/icons")],
                pixmaps: root.join("usr/share/pixmaps"),
            };
        }
        let mut bases = Vec::new();
        let mut flat_bases = vec![std::path::PathBuf::from("/usr/share/markhor/icons")];
        if let Ok(home) = std::env::var("HOME") {
            bases.push(std::path::PathBuf::from(format!("{home}/.local/share/icons")));
            bases.push(std::path::PathBuf::from(format!("{home}/.icons")));
            flat_bases.push(std::path::PathBuf::from(format!("{home}/.local/share/icons")));
        }
        bases.push(std::path::PathBuf::from("/usr/share/icons"));
        // Dev tree: assets/icons is itself a base dir (WhiteSur/,
        // MacTahoe/, markhor-extra/ flat packs + hicolor/).
        for dev in IconCache::dev_icon_roots("") {
            if !bases.contains(&dev) {
                bases.push(dev.clone());
            }
            if !flat_bases.contains(&dev) {
                flat_bases.push(dev);
            }
        }
        IconRoots {
            bases,
            flat_bases,
            pixmaps: std::path::PathBuf::from("/usr/share/pixmaps"),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ParsedIndex {
    inherits: Vec<String>,
    hidden: bool,
    directories: Vec<String>,
    /// rel dir -> (Size, Scale, MaxSize, Context, Type)
    sections: std::collections::HashMap<String, (i32, i32, i32, String, String)>,
}

/// Parse one index.theme. Cached per path+mtime: IconCache is
/// constructed per surface and per modal highlight, and a big
/// pack's index is tens of KB.
fn parse_index_theme(path: &std::path::Path) -> Option<ParsedIndex> {
    use std::sync::Mutex;
    static CACHE: Mutex<Option<std::collections::HashMap<
        std::path::PathBuf,
        (std::time::SystemTime, ParsedIndex),
    >>> = Mutex::new(None);
    let mtime = std::fs::metadata(path).ok()?.modified().ok()?;
    if let Ok(mut guard) = CACHE.lock() {
        let map = guard.get_or_insert_with(Default::default);
        if let Some((t, parsed)) = map.get(path) {
            if *t == mtime {
                return Some(parsed.clone());
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    let mut parsed = ParsedIndex::default();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        if section == "Icon Theme" {
            match key {
                "Inherits" => {
                    parsed.inherits = value
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "Hidden" => parsed.hidden = value.eq_ignore_ascii_case("true"),
                "Directories" | "ScaledDirectories" => {
                    for d in value.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                        if !parsed.directories.iter().any(|x| x == d) {
                            parsed.directories.push(d.to_string());
                        }
                    }
                }
                _ => {}
            }
        } else if !section.is_empty() {
            let e = parsed.sections.entry(section.clone()).or_default();
            match key {
                "Size" => e.0 = value.parse().unwrap_or(0),
                "Scale" => e.1 = value.parse().unwrap_or(1),
                "MaxSize" => e.2 = value.parse().unwrap_or(0),
                "Context" => e.3 = value.to_string(),
                "Type" => e.4 = value.to_string(),
                _ => {}
            }
        }
    }
    if let Ok(mut guard) = CACHE.lock() {
        guard
            .get_or_insert_with(Default::default)
            .insert(path.to_path_buf(), (mtime, parsed.clone()));
    }
    Some(parsed)
}

fn dir_spec(rel: &str, meta: Option<&(i32, i32, i32, String, String)>) -> ThemeDirSpec {
    let (mut size, mut scale, mut max_size, mut context, mut ty) =
        (0, 1, 0, String::new(), String::new());
    if let Some(m) = meta {
        size = m.0;
        scale = if m.1 > 0 { m.1 } else { 1 };
        max_size = m.2;
        context = m.3.clone();
        ty = m.4.clone();
    }
    // Infer what index.theme did not declare from the path:
    // both size/context (48x48/apps, scalable/places) and
    // context/size (apps/48, places/64) layouts, @2 scales.
    let mut scalable = ty.eq_ignore_ascii_case("scalable");
    let mut symbolic = false;
    for comp in rel.split('/') {
        let lower = comp.to_ascii_lowercase();
        if lower == "scalable" {
            scalable = true;
        } else if lower.starts_with("symbolic") {
            symbolic = true;
        } else if let Some((a, b)) = lower.split_once('x') {
            if size == 0 {
                if let Ok(n) = a.parse::<i32>() {
                    size = n;
                    if let Some((_, s)) = b.split_once('@') {
                        scale = s.parse().unwrap_or(scale);
                    }
                }
            }
        } else if let Some((a, s)) = lower.split_once('@') {
            if size == 0 {
                if let Ok(n) = a.parse::<i32>() {
                    size = n;
                    scale = s.parse().unwrap_or(scale);
                }
            }
        } else if size == 0 {
            if let Ok(n) = lower.parse::<i32>() {
                size = n;
            }
        }
        if context.is_empty()
            && matches!(
                lower.as_str(),
                "apps" | "places" | "devices" | "categories" | "mimetypes"
                    | "mimes" | "status" | "actions" | "emblems" | "emotes"
                    | "legacy" | "ui" | "animations" | "stock"
            )
        {
            context = lower;
        }
    }
    if scalable && max_size == 0 {
        max_size = 512;
    }
    ThemeDirSpec {
        rel: rel.to_string(),
        size,
        scale,
        max_size,
        context,
        scalable,
        symbolic,
    }
}

fn has_icon_file(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                n.ends_with(".svg") || n.ends_with(".png") || n.ends_with(".xpm")
            })
        })
        .unwrap_or(false)
}

/// Declared directories for one theme root. With an index.theme,
/// Directories= is authoritative (an index with no Directories —
/// the empty `default` alias, the WhiteSur cursor theme — ships
/// no icons and contributes none). Without one, scan: flat files
/// at the root (vendored packs), else subdirs to depth 2
/// (legacy layouts like locolor).
fn theme_dir_specs(root: &std::path::Path) -> Vec<ThemeDirSpec> {
    let index = root.join("index.theme");
    if index.exists() {
        if let Some(parsed) = parse_index_theme(&index) {
            let mut specs: Vec<ThemeDirSpec> = parsed
                .directories
                .iter()
                .map(|d| dir_spec(d, parsed.sections.get(d)))
                .collect();
            specs.sort_by_key(|s| s.rank());
            return specs;
        }
    }
    if has_icon_file(root) {
        return vec![dir_spec(".", None)];
    }
    fn walk(
        root: &std::path::Path,
        rel: &str,
        depth: usize,
        out: &mut Vec<ThemeDirSpec>,
    ) {
        if depth > 2 || out.len() > 512 {
            return;
        }
        let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if !e.path().is_dir() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if name == "cursors" {
                    continue;
                }
                let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                if has_icon_file(&e.path()) {
                    out.push(dir_spec(&child, None));
                }
                walk(root, &child, depth + 1, out);
            }
        }
    }
    let mut specs = Vec::new();
    walk(root, "", 1, &mut specs);
    specs.sort_by_key(|s| s.rank());
    specs
}

/// Build the freedesktop resolution chain for a theme: the theme
/// in every base dir (user first), then Inherits= recursively
/// (cycle-safe), hicolor always last.
fn build_icon_chain(theme: &str, roots: &IconRoots) -> Vec<ChainTheme> {
    fn visit(
        name: &str,
        roots: &IconRoots,
        visited: &mut std::collections::HashSet<String>,
        out: &mut Vec<ChainTheme>,
        force: bool,
    ) {
        // hicolor is deferred so it lands last even when a pack
        // lists it mid-Inherits.
        if name == "hicolor" && !force {
            return;
        }
        if !visited.insert(name.to_string()) {
            return;
        }
        let mut inherits: Vec<String> = Vec::new();
        for base in &roots.bases {
            let root = base.join(name);
            if !root.is_dir() {
                continue;
            }
            if inherits.is_empty() {
                if let Some(parsed) = parse_index_theme(&root.join("index.theme")) {
                    inherits = parsed.inherits;
                }
            }
            let dirs = theme_dir_specs(&root);
            if !dirs.is_empty() {
                out.push(ChainTheme {
                    root,
                    dirs,
                    hicolor: name == "hicolor",
                });
            }
        }
        for parent in &inherits {
            visit(parent, roots, visited, out, false);
        }
    }
    let mut visited = std::collections::HashSet::new();
    let mut out = Vec::new();
    visit(theme, roots, &mut visited, &mut out, theme == "hicolor");
    visit("hicolor", roots, &mut visited, &mut out, true);
    out
}

/// The honest pack list for Settings (audit B item 3): every
/// installed theme that actually renders the preview samples
/// from itself + Inherits, minus supplements and aliases that
/// are not packs — `markhor-extra` (internal, always searched),
/// `default` (empty alias), `LoginIcons` (19-icon login
/// supplement), `hicolor` (fallback), Hidden=true themes, and
/// cursor-only dirs. Adwaita stays, labelled for what it is:
/// it ships places/status glyphs, not colour app icons.
pub fn list_icon_themes() -> Vec<IconThemeInfo> {
    let roots = IconRoots::discover();
    let mut names: Vec<String> = Vec::new();
    for base in roots.flat_bases.iter().chain(roots.bases.iter()) {
        if let Ok(rd) = std::fs::read_dir(base) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
    }
    let mut out: Vec<IconThemeInfo> = Vec::new();
    for name in names {
        if matches!(name.as_str(), "hicolor" | "markhor-extra" | "default" | "LoginIcons") {
            continue;
        }
        let hidden = roots.bases.iter().any(|base| {
            parse_index_theme(&base.join(&name).join("index.theme"))
                .map(|p| p.hidden)
                .unwrap_or(false)
        });
        if hidden {
            continue;
        }
        let cache = IconCache::with_roots(&name, roots.clone());
        let from_pack = ICON_PREVIEW_SAMPLES
            .iter()
            .filter(|(sample, _)| {
                cache
                    .app_icon_origin(sample)
                    .map(|(_, origin)| origin == IconOrigin::Pack)
                    .unwrap_or(false)
            })
            .count();
        // Preview-resolution gate at scan time: a listed pack
        // must render at least one preview icon from itself;
        // anything else is a supplement wearing a pack's name.
        if from_pack == 0 {
            continue;
        }
        let total = ICON_PREVIEW_SAMPLES.len();
        let detail = match name.as_str() {
            "WhiteSur" | "MacTahoe" => "Bundled mac-style pack".to_string(),
            "Adwaita" => {
                "Places/status only — apps keep their own icons".to_string()
            }
            "ubuntu-mono-dark" | "ubuntu-mono-light" => {
                "Mono panel/status glyphs — app icons from Humanity".to_string()
            }
            _ if from_pack < total => format!(
                "Partial pack — {from_pack} of {total} preview icons from this pack"
            ),
            _ => "Full icon pack".to_string(),
        };
        out.push(IconThemeInfo {
            name,
            detail,
            preview_from_pack: from_pack,
            preview_total: total,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Minimal XPM (XPM3) decoder: freedesktop themes and pixmaps
/// still ship .xpm icons, and the resolver probes them after
/// svg/png. Supports `c #rgb/#rrggbb/#rrrrggggbbbb`, `c None`
/// and a few named colours; anything else is a miss, not a crash.
pub fn load_xpm_surface(path: &std::path::Path) -> Option<ImageSurface> {
    let text = std::fs::read_to_string(path).ok()?;
    let strings: Vec<&str> = text
        .split('"')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, s)| s)
        .collect();
    let header: Vec<i64> = strings
        .first()?
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    if header.len() < 4 {
        return None;
    }
    let (w, h, ncolors, cpp) = (header[0], header[1], header[2], header[3]);
    if w <= 0 || h <= 0 || w > 1024 || h > 1024 || ncolors <= 0 || cpp <= 0 || cpp > 4 {
        return None;
    }
    if strings.len() < 1 + ncolors as usize + h as usize {
        return None;
    }
    let mut palette: std::collections::HashMap<String, Option<(u32, u32, u32)>> =
        std::collections::HashMap::new();
    for line in &strings[1..1 + ncolors as usize] {
        if line.len() < cpp as usize {
            return None;
        }
        let key = line[..cpp as usize].to_string();
        let rest = line[cpp as usize..].trim();
        // Colour spec is the token after the `c` key.
        let mut tokens = rest.split_whitespace();
        let mut colour = None;
        let mut found = false;
        while let Some(tok) = tokens.next() {
            if tok == "c" {
                colour = tokens.next().map(|s| s.to_string());
                found = true;
                break;
            }
        }
        if !found {
            continue;
        }
        let value = match colour.as_deref() {
            None | Some("None") | Some("none") | Some("transparent") => None,
            Some(hex) if hex.starts_with('#') => {
                let hex = &hex[1..];
                let parse = |s: &str| u32::from_str_radix(s, 16).ok();
                match hex.len() {
                    3 => {
                        let r = parse(&hex[0..1])? * 17;
                        let g = parse(&hex[1..2])? * 17;
                        let b = parse(&hex[2..3])? * 17;
                        Some((r, g, b))
                    }
                    6 => Some((
                        parse(&hex[0..2])?,
                        parse(&hex[2..4])?,
                        parse(&hex[4..6])?,
                    )),
                    12 => Some((
                        parse(&hex[0..4])? >> 8,
                        parse(&hex[4..8])? >> 8,
                        parse(&hex[8..12])? >> 8,
                    )),
                    _ => None,
                }
            }
            Some(name) => match name.to_ascii_lowercase().as_str() {
                "black" => Some((0, 0, 0)),
                "white" => Some((255, 255, 255)),
                "red" => Some((255, 0, 0)),
                "green" => Some((0, 128, 0)),
                "blue" => Some((0, 0, 255)),
                "yellow" => Some((255, 255, 0)),
                "gray" | "grey" => Some((128, 128, 128)),
                _ => None,
            },
        };
        palette.insert(key, value);
    }
    let mut surface = ImageSurface::create(Format::ARgb32, w as i32, h as i32).ok()?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().ok()?;
        for y in 0..h as usize {
            let row = strings[1 + ncolors as usize + y];
            if row.len() < (w * cpp) as usize {
                return None;
            }
            for x in 0..w as usize {
                let key = &row[x * cpp as usize..(x + 1) * cpp as usize];
                let px = match palette.get(key) {
                    Some(Some((r, g, b))) => {
                        0xff00_0000u32 | (r << 16) | (g << 8) | b
                    }
                    _ => 0,
                };
                let dst = y * stride + x * 4;
                data[dst..dst + 4].copy_from_slice(&px.to_le_bytes());
            }
        }
    }
    surface.mark_dirty();
    Some(surface)
}


/// Decode one icon file; free function so prewarm threads can
/// run it without sharing the cache (R101).
fn load_icon_file_free(path: &std::path::Path, theme: &str, name: &str) -> Option<ImageSurface> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("svg") => {
            // In-process first (2026-12-24 perf round): no
            // rsvg-convert fork per icon before first paint.
            if let Ok(data) = std::fs::read(path) {
                if let Some(s) = rasterize_svg_bytes(&data, ICON_RASTER_PX) {
                    return Some(s);
                }
            }
            let png = rasterize_svg(path, theme, name)?;
            load_png_surface(&png)
        }
        Some("xpm") => load_xpm_surface(path),
        _ => load_png_surface(path),
    }
}


/// Alpha-trim boxes from raw ARGB32 pixels (any paint alpha>8,
/// solid body alpha>160). Free fn so prewarm workers compute
/// it off the draw path (R101: trim scan was in first draw).
fn trim_from_pixels(w: i32, h: i32, stride: usize, data: &[u8])
    -> ((f64, f64, f64, f64), (f64, f64, f64, f64))
{
    let mut any = (w, h, -1i32, -1i32);
    let mut solid = (w, h, -1i32, -1i32);
    for y in 0..h {
        for x in 0..w {
            // ARGB32 in memory is BGRA on little-endian.
            let a = data[y as usize * stride + x as usize * 4 + 3];
            if a > 8 {
                any.0 = any.0.min(x); any.1 = any.1.min(y);
                any.2 = any.2.max(x); any.3 = any.3.max(y);
            }
            if a > 160 {
                solid.0 = solid.0.min(x); solid.1 = solid.1.min(y);
                solid.2 = solid.2.max(x); solid.3 = solid.3.max(y);
            }
        }
    }
    let full = (0.0, 0.0, w as f64, h as f64);
    let boxed = |b: (i32, i32, i32, i32)| {
        if b.2 < 0 { full }
        else { (b.0 as f64, b.1 as f64,
                (b.2 - b.0 + 1) as f64, (b.3 - b.1 + 1) as f64) }
    };
    (boxed(any), boxed(solid))
}

impl IconCache {
    pub fn new(theme: &str) -> IconCache {
        Self::with_roots(theme, IconRoots::discover())
    }

    fn with_roots(theme: &str, roots: IconRoots) -> IconCache {
        IconCache {
            theme: theme.to_string(),
            roots,
            chain: std::cell::OnceCell::new(),
            dir_index: std::cell::RefCell::new(Default::default()),
            cache: std::collections::HashMap::new(),
            trims: std::collections::HashMap::new(),
            mac_remap_on: true,
            remap: load_remap(),
            scaled: std::collections::HashMap::new(),
            dynamic_calendar: None,
            decode_failed: std::collections::HashMap::new(),
        }
    }

    /// Item P6: set the mac-style remap preference (Settings →
    /// Appearance, metrics token mac_style_icons). Changing it
    /// drops cached app surfaces: lookup_app caches by target
    /// name, but draw paths keyed on the app name must re-resolve.
    pub fn set_mac_remap(&mut self, on: bool) {
        if self.mac_remap_on != on {
            self.mac_remap_on = on;
            self.cache.clear();
            self.trims.clear();
            self.scaled.clear();
        }
    }

    /// Item P6: the mac-style override for an app icon name, when
    /// the preference is on. Consulted BEFORE the app's own icon.
    pub fn mac_remap(&self, name: &str) -> Option<&str> {
        if !self.mac_remap_on {
            return None;
        }
        self.remap.get(name).map(|s| s.as_str())
    }

    pub fn set_theme(&mut self, theme: &str) {
        if self.theme != theme {
            self.theme = theme.to_string();
            self.chain = std::cell::OnceCell::new();
            self.cache.clear();
            self.trims.clear();
            self.scaled.clear();
            self.dynamic_calendar = None;
        }
    }

    /// Opaque-content trim box of a cached icon, in surface
    /// pixels: (left, top, width, height). Computed once per
    /// icon. Fully transparent icons fall back to the full box.
    fn trim_of(&mut self, name: &str)
        -> Option<((f64, f64, f64, f64), (f64, f64, f64, f64))>
    {
        if let Some(t) = self.trims.get(name) {
            return Some(*t);
        }
        let src = self.cache.get(name).and_then(|o| o.as_ref())?.clone();
        let (w, h) = (src.width(), src.height());
        if w <= 0 || h <= 0 {
            return None;
        }
        // r100fix1 root cause: data() on the shared cached
        // surface always failed (other references exist), so
        // trim silently fell back to the full canvas and
        // optical normalisation never ran. Copy 1:1 first.
        let mut surf = new_surface(w, h);
        {
            let cctx = Context::new(&surf).ok()?;
            cctx.set_operator(cairo::Operator::Source);
            let _ = cctx.set_source_surface(&src, 0.0, 0.0);
            let _ = cctx.paint();
        }
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().ok()?;
        let t = trim_from_pixels(w, h, stride, &data);
        self.trims.insert(name.to_string(), t);
        Some(t)
    }

    /// `.desktop` Icon= names with no file in the vendored mac-style
    /// themes, mapped to the closest glyph those themes DO ship
    /// (v0.0.8: the full WhiteSur/MacTahoe SVG sets are vendored —
    /// see THIRD_PARTY.md — so this table only covers dotted
    /// freedesktop ids and vendor renames). Every target was checked
    /// against the vendored sets. Names with no sensible match
    /// (e.g. `qemu`, `applications-system-symbolic`) deliberately
    /// have no alias and keep the generic-artwork fallback.
    fn icon_alias(name: &str) -> Option<&'static str> {
        match name {
            // Xfce Terminal's freedesktop name; same glyph the Dock pin
            // uses (utilities-terminal).
            "org.xfce.terminal" => Some("utilities-terminal"),
            // A settings app, not a terminal: generic settings gear.
            "org.xfce.terminal-settings" => Some("preferences-system"),
            // gVim: the vendored sets ship a Vim glyph.
            "gvim" => Some("vim"),
            // ImageMagick's display viewer.
            "display-im6.q16" => Some("image-viewer"),
            // Dotted freedesktop ids -> the themes' flat names.
            "org.mozilla.firefox" => Some("firefox"),
            "org.mozilla.thunderbird" => Some("thunderbird"),
            "com.visualstudio.code" => Some("visual-studio-code"),
            "org.telegram.desktop" => Some("telegram"),
            "org.videolan.VLC" => Some("vlc"),
            "org.gimp.GIMP" => Some("gimp"),
            "org.inkscape.Inkscape" => Some("inkscape"),
            "org.chromium.Chromium" => Some("chromium"),
            "com.google.Chrome" => Some("google-chrome"),
            "org.gnome.TextEditor" => Some("text-editor"),
            "org.gnome.Terminal" => Some("utilities-terminal"),
            "org.gnome.Console" => Some("utilities-terminal"),
            "org.gnome.Nautilus" => Some("file-manager"),
            "org.gnome.Software" => Some("application-software"),
            "org.pulseaudio.pavucontrol" => Some("multimedia-volume-control"),
            "pavucontrol" => Some("multimedia-volume-control"),
            // LibreOffice launcher: the suite glyph (the individual
            // apps — libreoffice-writer/-calc/-impress — ship their
            // own files and need no alias).
            "libreoffice-startcenter" => Some("libreoffice"),
            "libreoffice" => Some("libreoffice"),
            // v0.0.16: a custom icon theme without the dark trash
            // variant degrades to the standard glyph, not a tile.
            "user-trash-dark" => Some("user-trash"),
            "user-trash-full-dark" => Some("user-trash-full"),
            // Empty-state glyphs (v0.0.16): these names have no
            // file in the vendored themes and rendered as a "?"
            // tile; the first-party app icons are the macOS-like
            // choice for an app's own empty state.
            // Icon-coverage round (2026-12-11): Icon= name variants
            // of common third-party apps that resolved only to a
            // category glyph (scripts/icon-audit.py). Targets are
            // vendored WhiteSur/MacTahoe names, except claude-desktop
            // / byobu / qemu, drawn in assets/icons/markhor-extra.
            "code" | "code-oss" => Some("visual-studio-code"),
            "codium" | "com.vscodium.codium" => Some("vscodium"),
            "spotify" | "com.spotify.Client" => Some("spotify-client"),
            "signal" | "org.signal.Signal" => Some("signal-desktop"),
            "element" | "im.riot.Riot" | "io.element.Element" => {
                Some("element-desktop")
            }
            "telegram-desktop" => Some("telegram"),
            "firefox-esr" | "mozilla-firefox" => Some("firefox"),
            "google-chrome-stable" | "google-chrome-beta" => {
                Some("google-chrome")
            }
            "chromium-browser" => Some("chromium"),
            "mozilla-thunderbird" | "net.thunderbird.Thunderbird" => {
                Some("thunderbird")
            }
            "org.libreoffice.LibreOffice" => Some("libreoffice"),
            "org.libreoffice.LibreOffice.writer" => Some("libreoffice-writer"),
            "org.libreoffice.LibreOffice.calc" => Some("libreoffice-calc"),
            "org.libreoffice.LibreOffice.impress" => Some("libreoffice-impress"),
            "org.libreoffice.LibreOffice.draw" => Some("libreoffice-draw"),
            "org.libreoffice.LibreOffice.base" => Some("libreoffice-base"),
            "org.libreoffice.LibreOffice.math" => Some("libreoffice-math"),
            "org.gnome.Settings" | "gnome-control-center"
            | "xfce4-settings-manager" | "systemsettings"
            | "org.kde.systemsettings" => Some("preferences-system"),
            // WhiteSur/MacTahoe zoom.svg is a 32px action glyph; the
            // brand tile is Zoom.svg (the remap layer wins for app
            // lookup; this covers the bare resolver path).
            "us.zoom.Zoom" => Some("Zoom"),
            "obs-studio" | "org.obsproject.Studio" => Some("obs"),
            "com.valvesoftware.Steam" => Some("steam"),
            "md.obsidian.Obsidian" => Some("obsidian"),
            "com.getpostman.Postman" => Some("postman"),
            "com.docker.Docker" | "docker-desktop" => Some("docker"),
            "com.axosoft.GitKraken" => Some("gitkraken"),
            "com.slack.Slack" => Some("slack"),
            "com.discordapp.Discord" => Some("discord"),
            "claude" | "com.anthropic.Claude" => Some("claude-desktop"),
            "org.gnome.Cheese" => Some("cheese"),
            "org.gnome.Snapshot" => Some("camera-photo"),
            "guvcview" | "webcamoid" => Some("camera-photo"),
            "python3" => Some("python"),
            "address-book" => Some("markhor-contacts"),
            "multimedia-video-player" => Some("markhor-player"),
            "podcasts" => Some("markhor-podcasts"),
            // r300fix3: freedesktop generic names the
            // vendored WhiteSur/MacTahoe packs do not ship
            // (verified: no inode-directory/text-plain in
            // either pack) redirect to the pack's own
            // generic instead of falling through to the
            // application gear / custom tile. A system
            // theme that ships the real name still wins:
            // aliases are tried after the name itself.
            "inode-directory" => Some("folder"),
            "text-plain" => Some("text-x-generic"),
            "application-x-generic" => Some("text-x-generic"),
            _ => None,
        }
    }

    /// The bundled mac-style themes: each inherits the other (the
    /// freedesktop `Inherits=` idea) because their glyph naming
    /// differs slightly — WhiteSur has "utilities-terminal" where
    /// MacTahoe has "terminal", and each ships a few glyphs the
    /// other lacks (Xfce app icons, the Markpad grid).
    fn sibling_theme(theme: &str) -> Option<&'static str> {
        match theme {
            "WhiteSur" => Some("MacTahoe"),
            "MacTahoe" => Some("WhiteSur"),
            _ => None,
        }
    }

    /// Clean-root override (v0.0.12 item N4 gate): when
    /// MARKHOR_ICON_ROOT is set, the resolver searches ONLY under
    /// that root — the clean-root gate unpacks the built .deb
    /// into a temp root and proves every shipped .desktop
    /// resolves there, with the dev tree and the host's icon
    /// dirs unable to leak in and hide a packaging miss.
    fn icon_root() -> Option<std::path::PathBuf> {
        std::env::var_os("MARKHOR_ICON_ROOT")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    }

    /// Development asset roots: ancestors of the executable and
    /// of the cwd that contain assets/icons/<sub>. A fixed
    /// parent-count only worked for target/debug/<bin>; test
    /// binaries sit one level deeper (target/debug/deps/) and
    /// cargo test runs with cwd = the crate dir.
    fn dev_icon_roots(sub: &str) -> Vec<std::path::PathBuf> {
        let mut out: Vec<std::path::PathBuf> = Vec::new();
        let mut starts: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                starts.push(dir.to_path_buf());
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            starts.push(cwd);
        }
        for start in starts {
            let mut cur: Option<&std::path::Path> = Some(&start);
            for _ in 0..6 {
                let Some(dir) = cur else { break };
                let cand = dir.join("assets/icons").join(sub);
                if cand.is_dir() && !out.contains(&cand) {
                    out.push(cand);
                }
                cur = dir.parent();
            }
        }
        out
    }

    /// Flat directories for one theme in priority order: installed
    /// package data, user icons, then the repo assets (development).
    /// The vendored WhiteSur/MacTahoe packs are flat; system packs
    /// resolve through the freedesktop chain instead.
    fn chain(&self) -> &[ChainTheme] {
        self.chain.get_or_init(|| build_icon_chain(&self.theme, &self.roots))
    }

    /// Existence through the per-directory listing index
    /// (see dir_index): misses — nearly every probe in a
    /// theme walk — cost no syscall at all. A hit is
    /// confirmed with one stat so a broken symlink the
    /// listing still names is not reported as an icon.
    fn icon_exists(&self, p: &std::path::Path) -> bool {
        let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else {
            return p.exists();
        };
        let name = name.to_string_lossy();
        let mut index = self.dir_index.borrow_mut();
        let files = index.entry(dir.to_path_buf()).or_insert_with(|| {
            std::fs::read_dir(dir)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default()
        });
        files.contains(name.as_ref()) && p.is_file()
    }

    fn flat_dirs_for(&self, theme: &str) -> Vec<std::path::PathBuf> {
        self.roots.flat_bases.iter().map(|b| b.join(theme)).collect()
    }

    /// Same glyph, different name across packs (vendored renames
    /// and freedesktop-era names system packs actually ship).
    /// Consulted for the raw name AND for alias targets, after
    /// both. v0.0.226: generic preview names (trash/firefox) and
    /// the pack_equivalent targets Humanity-era packs lack
    /// (store/maps/podcasts/preview/music/photos/...) gained
    /// alternates verified present in Humanity, so a system pack
    /// re-skins first-party apps instead of falling back to the
    /// custom markhor-* art. Alternates only fire when the primary
    /// name resolves nowhere, so vendored behaviour is unchanged.
    fn icon_alternates(name: &str) -> &'static [&'static str] {
        match name {
            "utilities-terminal" => &["terminal"],
            "terminal" => &["utilities-terminal"],
            "system-file-manager" => &["file-manager"],
            "file-manager" => &["system-file-manager", "org.gnome.Nautilus"],
            "launchpad" => &["view-app-grid"],
            "image-viewer" => &[
                "eog",
                "org.gnome.Loupe",
                "applications-photography",
                "camera-photo",
            ],
            "eog" => &["image-viewer", "org.gnome.Loupe"],
            "trash" => &["user-trash"],
            "user-trash" => &["trash"],
            "firefox" => &["web-browser"],
            "web-browser" => &["firefox"],
            "softwarecenter" => &[
                "system-software-install",
                "application-software",
                "org.gnome.Software",
            ],
            "gnome-maps" => &["applications-geography", "maps"],
            "accessories-podcast" => &["applications-multimedia", "audio-x-generic"],
            "accessories-screenshot" => &[
                "gnome-screenshot",
                "applets-screenshooter",
                "camera-photo",
            ],
            "accessories-document-viewer" => &[
                "applications-viewers",
                "evince",
                "document-viewer",
            ],
            "accessories-text-editor" => &["text-editor"],
            "gnome-todo" => &["evolution-tasks", "tasks"],
            "rhythmbox" => &["music-player", "stock_music-library"],
            "preferences-system-time" => &["clock", "time-admin", "gnome-panel-clock"],
            "pcbcalculator" => &["accessories-calculator", "calculator"],
            "calendar" => &["x-office-calendar"],
            "addressbook" => &["address-book", "x-office-address-book"],
            "multimedia-player" => &["applications-multimedia"],
            _ => &[],
        }
    }

    fn pixmaps_path(&self, file: &str) -> std::path::PathBuf {
        self.roots.pixmaps.join(file)
    }

    /// All candidate files for ONE icon name (no alias applied),
    /// in resolver order, tagged with their origin:
    /// flat vendored pack (+ sibling cross-fill) -> freedesktop
    /// chain (selected pack, Inherits recursively) -> markhor-extra
    /// supplement -> hicolor custom -> pixmaps -> symbolic dirs.
    /// Within a theme, declared directories are already sorted
    /// scalable/largest/context first; extensions svg > png > xpm.
    fn candidate_paths_tagged(
        &self,
        name: &str,
    ) -> Vec<(std::path::PathBuf, IconOrigin)> {
        let mut out: Vec<(std::path::PathBuf, IconOrigin)> = Vec::new();
        let mut seen: std::collections::HashSet<std::path::PathBuf> =
            std::collections::HashSet::new();
        fn push(
            seen: &mut std::collections::HashSet<std::path::PathBuf>,
            out: &mut Vec<(std::path::PathBuf, IconOrigin)>,
            p: std::path::PathBuf,
            origin: IconOrigin,
        ) {
            if seen.insert(p.clone()) {
                out.push((p, origin));
            }
        }
        // Direct path icon (from a .desktop Icon= with a path).
        if name.starts_with('/') {
            push(&mut seen, &mut out, std::path::PathBuf::from(name), IconOrigin::Pixmaps);
            return out;
        }
        if name.ends_with(".png") || name.ends_with(".svg") || name.ends_with(".xpm") {
            for dir in self.flat_dirs_for(&self.theme) {
                push(&mut seen, &mut out, dir.join(name), IconOrigin::Pack);
            }
            if let Some(sibling) = Self::sibling_theme(&self.theme) {
                for dir in self.flat_dirs_for(sibling) {
                    push(&mut seen, &mut out, dir.join(name), IconOrigin::Pack);
                }
            }
            push(&mut seen, &mut out, self.pixmaps_path(name), IconOrigin::Pixmaps);
            return out;
        }
        let exts = ["svg", "png", "xpm"];
        // Flat vendored pack, SVG before PNG across its dirs
        // (the pre-v226 order, preserved exactly), then sibling.
        for theme in std::iter::once(self.theme.as_str())
            .chain(Self::sibling_theme(&self.theme))
        {
            for ext in exts {
                for dir in self.flat_dirs_for(theme) {
                    push(
                        &mut seen,
                        &mut out,
                        dir.join(format!("{name}.{ext}")),
                        IconOrigin::Pack,
                    );
                }
            }
        }
        // Freedesktop chain. Symbolic directories are collected
        // and appended after everything else (unless the caller
        // explicitly asked for a -symbolic name): a monochrome
        // glyph is a fallback, never pack identity.
        let want_symbolic = name.ends_with("-symbolic");
        let mut symbolic: Vec<(std::path::PathBuf, IconOrigin)> = Vec::new();
        let chain_candidates = |hicolor: bool,
                                seen: &mut std::collections::HashSet<std::path::PathBuf>,
                                out: &mut Vec<(std::path::PathBuf, IconOrigin)>,
                                symbolic: &mut Vec<(std::path::PathBuf, IconOrigin)>| {
            for theme in self.chain().iter().filter(|t| t.hicolor == hicolor) {
                for dir in &theme.dirs {
                    let origin = if theme.hicolor {
                        IconOrigin::Custom
                    } else {
                        IconOrigin::Pack
                    };
                    for ext in exts {
                        let p = theme
                            .root
                            .join(&dir.rel)
                            .join(format!("{name}.{ext}"));
                        if dir.symbolic && !want_symbolic {
                            push(seen, symbolic, p, IconOrigin::Symbolic);
                        } else {
                            push(seen, out, p, origin);
                        }
                    }
                }
            }
        };
        chain_candidates(false, &mut seen, &mut out, &mut symbolic);
        // Original Markhor-drawn app icons for brands neither
        // vendored theme ships (assets/icons/markhor-extra): after the
        // selected pack + Inherits, before hicolor custom art.
        for ext in exts {
            for dir in self.flat_dirs_for("markhor-extra") {
                push(
                    &mut seen,
                    &mut out,
                    dir.join(format!("{name}.{ext}")),
                    IconOrigin::Supplement,
                );
            }
        }
        chain_candidates(true, &mut seen, &mut out, &mut symbolic);
        for ext in exts {
            push(
                &mut seen,
                &mut out,
                self.pixmaps_path(&format!("{name}.{ext}")),
                IconOrigin::Pixmaps,
            );
        }
        for (p, origin) in symbolic {
            push(&mut seen, &mut out, p, origin);
        }
        out
    }

    #[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
    fn candidate_paths(&self, name: &str) -> Vec<std::path::PathBuf> {
        self.candidate_paths_tagged(name)
            .into_iter()
            .map(|(p, _)| p)
            .collect()
    }

    /// Load one candidate file into a surface (rasterising SVGs).
    fn load_icon_file(&self, path: &std::path::Path, name: &str) -> Option<ImageSurface> {
        load_icon_file_free(path, &self.theme, name)
    }

    /// Names tried for one icon, in order: the name, its alias,
    /// then cross-pack alternates of both.
    fn name_chain(name: &str) -> Vec<String> {
        // r300fix3: "file" is a legacy Minder name whose
        // only vendored art is a tall WhiteSur page PNG
        // (trim 54x91, absent from MacTahoe) — the owner
        // called it stretched. Redirect to the theme's
        // proper generic document icon FIRST; the legacy
        // art remains only if no theme generic resolves.
        let mut names: Vec<String> = match name {
            "file" => vec!["text-x-generic".to_string()],
            _ => Vec::new(),
        };
        names.push(name.to_string());
        if let Some(alias) = Self::icon_alias(name) {
            if alias != name {
                names.push(alias.to_string());
            }
        }
        let extra: Vec<String> = names
            .iter()
            .flat_map(|n| Self::icon_alternates(n).iter().map(|s| s.to_string()))
            .filter(|a| !names.contains(a))
            .collect();
        names.extend(extra);
        names
    }

    fn resolve(&self, name: &str) -> Option<ImageSurface> {
        // Candidate order already encodes pack > Inherits >
        // supplement > custom > pixmaps and svg > png > xpm
        // within a directory; symbolic-origin candidates are
        // skipped here so a mono glyph never beats colour art
        // (draw_icon consults them as the last resort).
        for cand in Self::name_chain(name) {
            for (p, origin) in self.candidate_paths_tagged(&cand) {
                if origin == IconOrigin::Symbolic || !self.icon_exists(&p) {
                    continue;
                }
                if let Some(s) = self.load_icon_file(&p, &cand) {
                    return Some(s);
                }
            }
        }
        None
    }

    /// Symbolic last resort: `<name>-symbolic` (and alternates'
    /// symbolic forms) plus exact-name files in symbolic dirs.
    fn resolve_symbolic(&self, name: &str) -> Option<ImageSurface> {
        for cand in Self::name_chain(name) {
            if let Some(s) = self.resolve(&format!("{cand}-symbolic")) {
                return Some(s);
            }
            for (p, origin) in self.candidate_paths_tagged(&cand) {
                if origin == IconOrigin::Symbolic && self.icon_exists(&p) {
                    if let Some(s) = self.load_icon_file(&p, &cand) {
                        return Some(s);
                    }
                }
            }
        }
        None
    }

    /// First existing candidate for a name, with its origin —
    /// path existence only, no rasterising. Mirrors resolve()
    /// order; used by the Settings scan gate and audits.
    pub fn resolve_origin(&self, name: &str) -> Option<(std::path::PathBuf, IconOrigin)> {
        for cand in Self::name_chain(name) {
            for (p, origin) in self.candidate_paths_tagged(&cand) {
                if origin != IconOrigin::Symbolic && self.icon_exists(&p) {
                    return Some((p, origin));
                }
            }
        }
        for cand in Self::name_chain(name) {
            for (p, origin) in
                self.candidate_paths_tagged(&format!("{cand}-symbolic"))
            {
                if origin != IconOrigin::Symbolic && self.icon_exists(&p) {
                    return Some((p, IconOrigin::Symbolic));
                }
            }
            for (p, origin) in self.candidate_paths_tagged(&cand) {
                if origin == IconOrigin::Symbolic && self.icon_exists(&p) {
                    return Some((p, IconOrigin::Symbolic));
                }
            }
        }
        None
    }

    /// Origin classification the way draw_icon resolves a
    /// first-party app: a pack equivalent from the pack wins;
    /// otherwise the app's own (custom) art; symbolic last.
    pub fn app_icon_origin(
        &self,
        name: &str,
    ) -> Option<(std::path::PathBuf, IconOrigin)> {
        if let Some(eq) = Self::pack_equivalent(name) {
            if let Some((p, IconOrigin::Pack)) = self.resolve_origin(eq) {
                return Some((p, IconOrigin::Pack));
            }
            if let Some(hit) = self.resolve_origin(name) {
                if hit.1 != IconOrigin::Symbolic {
                    return Some(hit);
                }
            }
            return self.resolve_origin(eq).or_else(|| self.resolve_origin(name));
        }
        self.resolve_origin(name)
    }

    pub fn lookup(&mut self, name: &str) -> Option<&ImageSurface> {
        // R9 bound: long-lived shell processes (Dock /
        // launcher) retained every icon ever resolved;
        // scaled variants were bounded, the base cache
        // was not. Clearing whole is the scaled cache's
        // existing policy.
        if self.cache.len() >= 512 && !self.cache.contains_key(name) {
            self.cache.clear();
            self.trims.clear();
            self.scaled.clear();
        }
        if !self.cache.contains_key(name) {
            if self.decode_failed.get(name)
                .map(|t| t.elapsed() < std::time::Duration::from_secs(30))
                .unwrap_or(false) {
                return None; // cooling down, NOT cached
            }
            match self.resolve(name) {
                Some(s) => {
                    self.decode_failed.remove(name);
                    self.cache.insert(name.to_string(), Some(s));
                }
                None if self.resolve_origin(name).is_some() => {
                    // A candidate file exists but nothing
                    // decoded: transient until proven
                    // otherwise — retry after the cooldown.
                    self.decode_failed
                        .insert(name.to_string(), std::time::Instant::now());
                    return None;
                }
                None => { self.cache.insert(name.to_string(), None); }
            }
        }
        self.cache.get(name).and_then(|o| o.as_ref())
    }

    /// R101: decode a known icon set in parallel before first
    /// paint. The Dock's first frame paid every pinned icon's
    /// SVG rasterise serially inside draw (548 ms debug,
    /// measured dock-perf r101) — the bar appeared late and
    /// the first magnification frames inherited the backlog.
    /// Resolution (candidate order, mac remap) stays on this
    /// thread; only file decode fans out (<=4 workers).
    /// Returns how many icons were decoded into the cache.
    pub fn prewarm(&mut self, names: &[&str]) -> usize {
        let mut jobs: Vec<(String, Vec<(std::path::PathBuf, String)>)> = Vec::new();
        for name in names {
            let key = self.mac_remap(name).unwrap_or(name).to_string();
            if self.cache.contains_key(&key)
                || is_calendar_icon_name(&key)
                || jobs.iter().any(|(k, _)| k == &key)
            {
                continue;
            }
            let mut cands = Vec::new();
            for cand in Self::name_chain(&key) {
                for (p, origin) in self.candidate_paths_tagged(&cand) {
                    if origin != IconOrigin::Symbolic && self.icon_exists(&p) {
                        cands.push((p, cand.clone()));
                    }
                }
            }
            if !cands.is_empty() {
                jobs.push((key, cands));
            }
        }
        if jobs.is_empty() {
            return 0;
        }
        let workers = std::thread::available_parallelism()
            .map(|n| n.get()).unwrap_or(1).clamp(1, 4).min(jobs.len());
        let theme = self.theme.clone();
        let chunk = jobs.len().div_ceil(workers);
        let mut done: Vec<(String, Option<(i32, i32, i32, Vec<u8>, ((f64,f64,f64,f64),(f64,f64,f64,f64)))>)> = Vec::new();
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for part in jobs.chunks(chunk) {
                let theme = &theme;
                handles.push(scope.spawn(move || {
                    part.iter().map(|(key, cands)| {
                        // Cairo surfaces are not Send: decode
                        // here, ship pixels, rebuild on caller.
                        let px = cands.iter()
                            .find_map(|(p, cand)| load_icon_file_free(p, theme, cand))
                            .and_then(|mut surf| {
                                surf.flush();
                                let (w, h, stride) = (surf.width(), surf.height(), surf.stride());
                                surf.data().ok().map(|d| { let t = trim_from_pixels(w, h, stride as usize, &d); (w, h, stride, d.to_vec(), t) })
                            });
                        (key.clone(), px)
                    }).collect::<Vec<_>>()
                }));
            }
            for h in handles {
                if let Ok(v) = h.join() { done.extend(v); }
            }
        });
        let mut n = 0;
        for (key, px) in done {
            // A failed decode is NOT negative-cached here:
            // lookup() owns the cooldown/retry policy.
            if let Some((w, h, stride, data, trim)) = px {
                if let Ok(surf) = ImageSurface::create_for_data(
                    data, cairo::Format::ARgb32, w, h, stride) {
                    n += 1;
                    self.trims.insert(key.clone(), trim);
                    self.cache.insert(key, Some(surf));
                }
            }
        }
        n
    }

    /// Freedesktop main category → the category glyph both vendored
    /// themes ship (v0.0.9, item D). `categories` is the raw
    /// ;-separated Categories= string from the app's .desktop file;
    /// the FIRST recognised main category wins.
    pub fn category_icon(categories: &str) -> Option<&'static str> {
        // v0.0.15: specific additional categories win over the
        // main category, so unknown third-party apps stop
        // collapsing onto a handful of duplicated generic
        // glyphs (every Utility app wore the same bag). Every
        // target was checked against the vendored WhiteSur /
        // MacTahoe sets. Two passes: additional first, then the
        // freedesktop main categories.
        for cat in categories.split(';') {
            let hit = match cat.trim() {
                "TextEditor" => Some("text-editor"),
                "TerminalEmulator" => Some("utilities-terminal"),
                "FileManager" => Some("file-manager"),
                "WebBrowser" => Some("web-browser"),
                "Email" => Some("internet-mail"),
                "InstantMessaging" | "Chat" => Some("applications-internet"),
                "Player" | "Recorder" => Some("multimedia-player"),
                "Viewer" => Some("image-viewer"),
                "Photography" => Some("camera-photo"),
                "Archiving" | "Compression" => Some("applications-office"),
                "PackageManager" => Some("softwarecenter"),
                "Monitor" => Some("utilities-system-monitor"),
                "Accessibility" => Some("preferences-desktop-accessibility"),
                "Calculator" => Some("markhor-calculator"),
                "Calendar" => Some("calendar"),
                "ContactManagement" => Some("markhor-contacts"),
                "Clock" => Some("markhor-clock"),
                "Weather" => Some("markhor-weather"),
                "Maps" => Some("markhor-maps"),
                "Font" => Some("applications-fonts"),
                "Printing" => Some("printer"),
                "Scanning" => Some("scanner"),
                "Bluetooth" => Some("bluetooth"),
                "Dialup" | "HamRadio" => Some("applications-internet"),
                "IDE" | "Debugger" | "GUIDesigner" | "Profiling" => {
                    Some("applications-development")
                }
                "Database" => Some("applications-office"),
                "Presentation" | "Spreadsheet" | "WordProcessor" => {
                    Some("applications-office")
                }
                "Midi" | "Mixer" | "Sequencer" | "Tuner" => {
                    Some("applications-multimedia")
                }
                "TV" | "VideoConference" => Some("camera-video"),
                "ActionGame" | "AdventureGame" | "ArcadeGame" | "BoardGame"
                | "BlocksGame" | "CardGame" | "KidsGame" | "LogicGame"
                | "RolePlaying" | "Shooter" | "Simulation" | "SportsGame"
                | "StrategyGame" => Some("applications-games"),
                "Astronomy" | "Biology" | "Chemistry" | "Geology"
                | "Geoscience" | "Math" | "Physics" | "Robotics" => {
                    Some("applications-education-science")
                }
                "Art" | "Construction" | "Languages" | "Literature"
                | "Music" | "Teaching" => Some("applications-education"),
                "Electronics" | "Engineering" | "DataVisualization" => {
                    Some("applications-engineering")
                }
                _ => None,
            };
            if hit.is_some() {
                return hit;
            }
        }
        for cat in categories.split(';') {
            let hit = match cat.trim() {
                "Game" => Some("applications-games"),
                "Development" => Some("applications-development"),
                "Graphics" => Some("applications-graphics"),
                "Office" => Some("applications-office"),
                "AudioVideo" | "Audio" | "Video" => Some("applications-multimedia"),
                "Network" => Some("applications-internet"),
                "Utility" => Some("applications-utilities"),
                "Settings" => Some("preferences-system"),
                "System" => Some("applications-system"),
                "Education" => Some("applications-education"),
                "Science" => Some("applications-education-science"),
                _ => None,
            };
            if hit.is_some() {
                return hit;
            }
        }
        None
    }

    /// v0.0.212 (owner icon-mapping order): when the
    /// selected icon pack provides an equivalent for a
    /// first-party app, the PACK icon wins — our custom
    /// markhor-* artwork is only the fallback where no pack
    /// equivalent resolves (e.g. Sticky Notes). This is the
    /// per-app mapping table; switching packs re-resolves
    /// every app through it.
    pub fn pack_equivalent(name: &str) -> Option<&'static str> {
        Some(match name {
            "markhor-files" => "file-manager",
            "markhor-settings" => "preferences-system",
            "markhor-terminal" => "terminal",
            "markhor-mail" => "internet-mail",
            "markhor-store" => "softwarecenter",
            "markhor-calendar" => "calendar",
            "markhor-maps" => "gnome-maps",
            "markhor-podcasts" => "accessories-podcast",
            "markhor-screenshot" => "accessories-screenshot",
            // Annotator window class (S13-252): same icon.
            "markhor-screenshot-annotate" => "accessories-screenshot",
            "markhor-preview" => "accessories-document-viewer",
            "markhor-notes" => "accessories-text-editor",
            "markhor-reminders" => "gnome-todo",
            "markhor-voicememos" => "gnome-sound-recorder",
            "markhor-player" => "multimedia-player",
            "markhor-music" => "rhythmbox",
            "markhor-fonts" => "applications-fonts",
            "markhor-clock" => "preferences-system-time",
            "markhor-weather" => "weather-clear",
            "markhor-photos" => "image-viewer",
            "markhor-calculator" => "pcbcalculator",
            "markhor-contacts" => "addressbook",
            // r300fix5 (owner: new app icons must be native
            // icons, native approach): every own app gets a
            // pack equivalent so the whole grid is one native
            // icon set/style/size; custom template art is
            // only the pack-missing fallback.
            "markhor-dictionary" => "accessories-dictionary",
            "markhor-books" => "calibre-gui",
            "markhor-grapher" => "se.sjoerd.Graphs",
            "markhor-chess" => "chess",
            "markhor-freeboard" => "com.github.xournalpp.xournalpp",
            "markhor-photobooth" => "cheese",
            "markhor-disks" => "gnome-disks",
            "markhor-console" => "utilities-terminal",
            "markhor-timevault" => "timeshift",
            "markhor-passwords" => "org.gnome.PasswordSafe",
            "markhor-wallet" => "kwalletmanager",
            "markhor-home" => "home-assistant",
            "markhor-shortcuts" => "preferences-desktop-keyboard",
            "markhor-voyager" => "safari",
            "markhor-activity" => "utilities-system-monitor",
            "markhor-textedit" => "text-editor",
            "markhor-stickies" => "sticky",
            _ => return None,
        })
    }

    /// App-icon resolution with the category step (v0.0.9): the
    /// resolver chain for the icon name itself first (theme SVG →
    /// PNG → alias → cross-theme → system), then — when the app's
    /// own icon does not resolve anywhere — the CATEGORY glyph from
    /// its .desktop Categories=. Generic artwork is the
    /// final resort in draw_icon.
    pub fn lookup_app(&mut self, name: &str, categories: &str) -> Option<&ImageSurface> {
        // Item P6: the mac-style override wins over the app's own
        // icon when the preference is on.
        if let Some(target) = self.mac_remap(name).map(|s| s.to_string()) {
            if self.lookup(&target).is_some() {
                return self.cache.get(&target).and_then(|o| o.as_ref());
            }
        }
        if self.lookup(name).is_some() {
            return self.cache.get(name).and_then(|o| o.as_ref());
        }
        let cat = Self::category_icon(categories)?;
        if self.lookup(cat).is_some() {
            return self.cache.get(cat).and_then(|o| o.as_ref());
        }
        None
    }

    /// draw_icon for applications: category glyph before generic
    /// artwork (see lookup_app).
    pub fn draw_icon_app(&mut self, ctx: &Context, name: &str, label: &str, categories: &str, x: f64, y: f64, size: f64) {
        // Item P6: mac-style override first (preference ON).
        if let Some(target) = self.mac_remap(name).map(|s| s.to_string()) {
            if self.lookup(&target).is_some() {
                self.draw_icon(ctx, &target, label, x, y, size);
                return;
            }
        }
        // Live Calendar: drawn, so it needs no file to resolve.
        if self.wants_dynamic_calendar(name) {
            self.draw_icon(ctx, name, label, x, y, size);
            return;
        }
        if self.lookup(name).is_some() {
            self.draw_icon(ctx, name, label, x, y, size);
            return;
        }
        // WM_CLASS is not an icon name: Settings/Files/notes
        // must resolve to markhor-settings / markhor-files /
        // markhor-notes (round-2 switcher audit: Minder and
        // Settings showed a generic clock tile).
        for variant in [name.to_lowercase(),
                        format!("markhor-{}", name.to_lowercase())] {
            if variant != name && self.lookup(&variant).is_some() {
                self.draw_icon(ctx, &variant, label, x, y, size);
                return;
            }
        }
        if let Some(cat) = Self::category_icon(categories) {
            if self.wants_dynamic_calendar(cat) || self.lookup(cat).is_some() {
                self.draw_icon(ctx, cat, label, x, y, size);
                return;
            }
        }
        self.draw_icon(ctx, name, label, x, y, size);
    }

    /// Draw a cached surface scaled into (x, y, size) with
    /// optical (alpha-trim) normalisation. False when the cache
    /// holds no surface for the key.
    fn draw_cached(
        &mut self,
        ctx: &Context,
        key: &str,
        x: f64,
        y: f64,
        size: f64,
    ) -> bool {
        let Some((iw, ih)) = self
            .cache
            .get(key)
            .and_then(|o| o.as_ref())
            .map(|s| (s.width() as f64, s.height() as f64))
        else {
            return false;
        };
        // Item N2 optical normalisation: icons arrive with
        // different amounts of transparent padding baked in,
        // which made Dock/Markpad rows look uneven (the
        // owner's "dock icons not aligned" report). Scale by
        // the OPAQUE trim box instead of the raw canvas so
        // every icon's visible content occupies the same box,
        // on the same baseline.
        let ((tx, ty, tw, th), (sx, sy, sw, sh)) = self
            .trim_of(key)
            .unwrap_or(((0.0, 0.0, iw, ih), (0.0, 0.0, iw, ih)));
        let (sc, centre_solid) = icon_draw_scale(size, (tw, th), (sw, sh));
        // Translation that centres the chosen box in the slot.
        let (bx, by, bw, bh) = if centre_solid {
            (sx, sy, sw, sh)
        } else {
            (tx, ty, tw, th)
        };
        let ox = (size - bw * sc) / 2.0 - bx * sc;
        // Baseline alignment (r300fix batch1): content
        // BOTTOMS share one line at 96% of the slot (the
        // centred square tile's bottom), instead of
        // centres — a short wide folder and a tall Trash
        // centred vertically read as floating at
        // different heights in the Dock row.
        let oy = size * 0.96 - (by + bh) * sc;
        // v0.1.4: pre-scaled variant cache (integer sizes —
        // the Dock's magnification slots). First visit to a
        // size pays the scale once; every later frame at that
        // size is a 1:1 blit.
        let px = size.round() as i32;
        if px >= 8 && (size - px as f64).abs() < 0.01 {
            let skey = format!("{key}@{px}");
            if !self.scaled.contains_key(&skey) {
                if self.scaled.len() >= 384 { self.scaled.clear(); }
                let variant = new_surface(px, px);
                if let Ok(vctx) = Context::new(&variant) {
                    let surf = self.cache.get(key).and_then(|o| o.as_ref()).unwrap();
                    vctx.translate(ox, oy);
                    vctx.scale(sc, sc);
                    let _ = vctx.set_source_surface(surf, 0.0, 0.0);
                    let _ = vctx.paint();
                }
                variant.flush();
                self.scaled.insert(skey.clone(), variant);
            }
            let variant = &self.scaled[&skey];
            // Integer origin: a fractional blit position makes
            // cairo resample the pre-scaled variant (blur).
            let _ = ctx.set_source_surface(variant, x.round(), y.round());
            let _ = ctx.paint();
            return true;
        }
        let surf = self.cache.get(key).and_then(|o| o.as_ref()).unwrap();
        ctx.save().unwrap();
        ctx.translate(x + ox, y + oy);
        ctx.scale(sc, sc);
        let _ = ctx.set_source_surface(surf, 0.0, 0.0);
        let _ = ctx.paint();
        ctx.restore().unwrap();
        true
    }

    /// Cache key for the symbolic last-resort surface of a name,
    /// resolving and caching it on first use.
    fn symbolic_key(&mut self, name: &str) -> Option<String> {
        let key = format!("\0symbolic:{name}");
        if !self.cache.contains_key(&key) {
            let found = self.resolve_symbolic(name);
            self.cache.insert(key.clone(), found);
        }
        if self.cache.get(&key).and_then(|o| o.as_ref()).is_some() {
            Some(key)
        } else {
            None
        }
    }

    /// Does `name` paint the live Calendar tile under the
    /// selected pack? Bundled mac packs (and their variants)
    /// bake a wrong date, and a pack with no calendar of its
    /// own would fall back to our neutral dots; both draw
    /// live. A third-party pack that ships a calendar keeps
    /// it (v0.0.212 pack-wins). Decided once per theme.
    fn wants_dynamic_calendar(&mut self, name: &str) -> bool {
        if !is_calendar_icon_name(name) {
            return false;
        }
        if let Some(v) = self.dynamic_calendar {
            return v;
        }
        let v = self.theme.starts_with("WhiteSur")
            || self.theme.starts_with("MacTahoe")
            || !matches!(self.resolve_origin("calendar"), Some((_, IconOrigin::Pack)));
        self.dynamic_calendar = Some(v);
        v
    }

    /// The live Calendar tile, rastered once per date + pixel
    /// size into the scaled-variant cache, so a magnification
    /// sweep blits 1:1 exactly like a pack icon and midnight
    /// simply misses the cache under the new date's key.
    fn draw_dynamic_calendar(&mut self, ctx: &Context, x: f64, y: f64, size: f64) {
        let (yy, mm, dd) = calendar_icon_date();
        let px = size.round().max(8.0) as i32;
        let key = format!("\0calendar:{yy:04}-{mm:02}-{dd:02}@{px}");
        if !self.scaled.contains_key(&key) {
            if self.scaled.len() >= 384 { self.scaled.clear(); }
            let variant = new_surface(px, px);
            if let Ok(vctx) = Context::new(&variant) {
                paint_calendar_icon(&vctx, px as f64, (yy, mm, dd));
            }
            variant.flush();
            self.scaled.insert(key.clone(), variant);
        }
        let variant = &self.scaled[&key];
        if (size - px as f64).abs() < 0.01 {
            let _ = ctx.set_source_surface(variant, x, y);
            let _ = ctx.paint();
        } else {
            let _ = ctx.save();
            ctx.translate(x, y);
            ctx.scale(size / px as f64, size / px as f64);
            let _ = ctx.set_source_surface(variant, 0.0, 0.0);
            let _ = ctx.paint();
            let _ = ctx.restore();
        }
    }

    /// Draw an icon scaled into (x, y, size). Resolution order:
    /// live Calendar tile (bundled packs / no pack calendar) ->
    /// pack equivalent (v0.0.212: pack wins over custom art) ->
    /// the name itself -> symbolic glyph -> pack generic
    /// application artwork -> bundled generic artwork, never
    /// a letter tile and never a blank square.
    pub fn draw_icon(&mut self, ctx: &Context, name: &str, _label: &str, x: f64, y: f64, size: f64) {
        if self.wants_dynamic_calendar(name) {
            self.draw_dynamic_calendar(ctx, x, y, size);
            return;
        }
        if let Some(eq) = Self::pack_equivalent(name) {
            if self.lookup(eq).is_some() && self.draw_cached(ctx, eq, x, y, size) {
                return;
            }
        }
        if self.lookup(name).is_some() && self.draw_cached(ctx, name, x, y, size) {
            return;
        }
        // Symbolic last resort (v0.0.226): Adwaita-class packs
        // ship only mono glyphs for many names; that beats a
        // generic artwork but never beats colour/custom art.
        for cand in [Self::pack_equivalent(name), Some(name)]
            .into_iter()
            .flatten()
        {
            if let Some(key) = self.symbolic_key(cand) {
                if self.draw_cached(ctx, &key, x, y, size) {
                    return;
                }
            }
        }
        // No pack icon at all (2026-12-28 real-HW defect:
        // system apps showed a letter tile). Redirect to
        // the THEME's generic for this kind (r300fix3:
        // a missing mimetype/folder icon used to land on
        // application-x-executable's gear or the custom
        // tile — Minder files wore an app glyph), drawn
        // through the same square contain-fit slot. Only
        // when the theme ships no generic at all does the
        // bundled square artwork paint — never a letter,
        // never stretched.
        for generic in fallback_icon_names(name).iter().copied() {
            if generic != name && self.lookup(generic).is_some()
                && self.draw_cached(ctx, generic, x, y, size)
            {
                return;
            }
        }
        draw_generic_app_artwork(ctx, name, x, y, size);
    }

    /// Draw an icon as a solid-colour silhouette (its alpha shape in
    /// `color`). Used for glyph-style UI (Control Hub tiles,
    /// status items) where macOS shows a white glyph on a coloured
    /// disc. Returns false when the icon does not resolve at all.
    pub fn draw_icon_tinted(
        &mut self,
        ctx: &Context,
        name: &str,
        x: f64,
        y: f64,
        size: f64,
        color: Rgba,
    ) -> bool {
        let found = self.lookup(name).map(|s| (s.width() as f64, s.height() as f64));
        let Some((iw, ih)) = found else { return false };
        let surf = self.cache.get(name).and_then(|o| o.as_ref()).unwrap();
        let tmp = new_surface(size.max(1.0) as i32, size.max(1.0) as i32);
        {
            let tctx = Context::new(&tmp).unwrap();
            // Contain, never stretch (non-square glyphs kept
            // their aspect instead of filling the slot).
            let (dx, dy, dw, _dh) = contain_rect(iw, ih, 0.0, 0.0, size, size);
            tctx.translate(dx, dy);
            tctx.scale(dw / iw, dw / iw);
            let _ = tctx.set_source_surface(surf, 0.0, 0.0);
            let _ = tctx.paint();
            // Keep only the glyph's alpha, recoloured.
            tctx.set_operator(cairo::Operator::In);
            set(&tctx, color);
            let _ = tctx.paint();
        }
        tmp.flush();
        ctx.save().unwrap();
        let _ = ctx.set_source_surface(&tmp, x, y);
        let _ = ctx.paint();
        ctx.restore().unwrap();
        true
    }
}

/// UI glyphs from the curated Lucide (ISC) / Bootstrap Icons (MIT)
/// sets vendored under assets/glyphs/ — see THIRD_PARTY.md (v0.0.9,
/// item C). The mac-style themes ship APP icons; where a UI glyph is
/// needed instead (Settings sidebar, toolbars, Control Hub
/// fallback), these draw instead of emoji or hand-drawn substitutes.
/// Both sets draw with `currentColor`: the caller's colour token is
/// substituted into the SVG before rasterising, so glyphs always
/// match the theme. Names are "lucide:<name>" / "bootstrap:<name>".
pub struct GlyphCache {
    cache: std::collections::HashMap<String, Option<ImageSurface>>,
}

impl GlyphCache {
    pub fn new() -> GlyphCache {
        GlyphCache { cache: std::collections::HashMap::new() }
    }

    fn glyph_dirs() -> Vec<std::path::PathBuf> {
        let mut out = vec![std::path::PathBuf::from("/usr/share/markhor/glyphs")];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
                out.push(dir.join("assets/glyphs"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            out.push(cwd.join("assets/glyphs"));
        }
        out
    }

    fn hex_of(color: Rgba) -> String {
        format!(
            "{:02x}{:02x}{:02x}",
            (color.0.clamp(0.0, 1.0) * 255.0) as u8,
            (color.1.clamp(0.0, 1.0) * 255.0) as u8,
            (color.2.clamp(0.0, 1.0) * 255.0) as u8
        )
    }

    fn load(&mut self, name: &str, color: Rgba) -> Option<&ImageSurface> {
        let hex = Self::hex_of(color);
        let key = format!("{}@{}", name, hex);
        if !self.cache.contains_key(&key) {
            let found = Self::rasterize(name, &hex);
            self.cache.insert(key.clone(), found);
        }
        self.cache.get(&key).and_then(|o| o.as_ref())
    }

    fn rasterize(name: &str, hex: &str) -> Option<ImageSurface> {
        let (provider, file) = name.split_once(':')?;
        let mut svg_path = None;
        for dir in Self::glyph_dirs() {
            let p = dir.join(provider).join(format!("{}.svg", file));
            if p.exists() {
                svg_path = Some(p);
                break;
            }
        }
        let svg_path = svg_path?;
        let text = std::fs::read_to_string(&svg_path).ok()?;
        let tinted = text.replace("currentColor", &format!("#{}", hex));
        // In-process first (2026-12-24 perf round): glyphs were
        // one rsvg-convert fork each before first paint.
        if let Some(s) = rasterize_svg_bytes(tinted.as_bytes(), 96) {
            return Some(s);
        }
        // Fallback: rsvg-convert, cached on disk per (glyph, colour).
        let dir = icon_raster_cache_dir("glyphs");
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        let safe: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let svg_tmp = dir.join(format!("{}@{}.svg", safe, hex));
        let png_out = dir.join(format!("{}@{}.png", safe, hex));
        let fresh = match (std::fs::metadata(&png_out), std::fs::metadata(&svg_path)) {
            (Ok(o), Ok(s)) => match (o.modified(), s.modified()) {
                (Ok(om), Ok(sm)) => om >= sm,
                _ => false,
            },
            _ => false,
        };
        if !fresh {
            std::fs::write(&svg_tmp, tinted).ok()?;
            let status = markhor_core::run_command_timeout(
                std::process::Command::new(rsvg_convert_path()?)
                    .args(["-w", "96", "-h", "96"])
                    .arg(&svg_tmp)
                    .args(["-o"])
                    .arg(&png_out),
                markhor_core::COMMAND_TIMEOUT,
            )
            .map(|o| o.status);
            if !matches!(status, Ok(s) if s.success()) {
                return None;
            }
        }
        load_png_surface(&png_out)
    }

    /// Draw a glyph scaled into (x, y, size) in `color`. Returns
    /// false when the glyph is not vendored — callers fall back to
    /// their previous rendering, so a missing glyph never blanks UI.
    pub fn draw(&mut self, ctx: &Context, name: &str, x: f64, y: f64, size: f64, color: Rgba) -> bool {
        let key = format!("{}@{}", name, Self::hex_of(color));
        let found = self.load(name, color).map(|s| (s.width() as f64, s.height() as f64));
        let Some((iw, ih)) = found else { return false };
        let surf = self.cache.get(&key).and_then(|o| o.as_ref()).unwrap();
        ctx.save().unwrap();
        let (dx, dy, dw, _dh) = contain_rect(iw, ih, x, y, size, size);
        ctx.translate(dx, dy);
        ctx.scale(dw / iw, dw / iw);
        let _ = ctx.set_source_surface(surf, 0.0, 0.0);
        // r100fix1: honour the caller's alpha — dim/off
        // status glyphs painted at full strength, so
        // enabled and disabled looked identical.
        let _ = ctx.paint_with_alpha(color.3.clamp(0.0, 1.0));
        ctx.restore().unwrap();
        true
    }
}

/// Theme generic icon names to redirect to when `name`
/// does not resolve in the selected pack, best first
/// (r300fix3, owner: "use default WhiteSur/theme file
/// icon proper redirect, no custom stretched
/// fallbacks"). Classification is by icon-name family:
/// folders to the directory generic, documents/text to
/// text-x-generic, media to their x-generic, archives
/// and packages to the archive/package generic,
/// executables to application-x-executable; anything
/// else is an application and keeps the generic-app
/// chain. Every name is resolved through the normal
/// pack chain, so the user's theme generic wins and
/// the vendored packs fill in behind it. Pure.
pub fn fallback_icon_names(name: &str) -> &'static [&'static str] {
    // Order matters: archive/package names also start
    // with application-x-, media before document.
    if name == "folder" || name.starts_with("folder-")
        || name == "inode-directory" || name.starts_with("inode-")
    {
        return &["inode-directory", "folder", "folder-open"];
    }
    if name.starts_with("image-") || name == "image" {
        return &["image-x-generic", "image", "text-x-generic"];
    }
    if name.starts_with("audio-") || name == "audio" {
        return &["audio-x-generic", "text-x-generic"];
    }
    if name.starts_with("video-") || name == "video" {
        return &["video-x-generic", "text-x-generic"];
    }
    if name.starts_with("font-") {
        return &["font-x-generic", "text-x-generic"];
    }
    if name.contains("archive") || name.contains("compressed")
        || name == "application-x-zip" || name == "application-zip"
        || name == "application-x-tar" || name == "application-x-gzip"
        || name == "application-x-bzip" || name == "package-x-generic"
    {
        return &["application-x-archive", "package-x-generic",
                 "text-x-generic"];
    }
    if name == "application-x-executable"
        || name == "application-x-deb" || name == "application-x-rpm"
        || name == "application-x-msdownload"
        || name == "application-vnd.appimage"
        || name == "application-vnd.snap"
        || name == "application-vnd.flatpak"
        || name == "android-package-archive"
        || name == "application-x-alpm-package"
    {
        return &["application-x-executable", "package-x-generic",
                 "text-x-generic"];
    }
    if name.starts_with("text-") || name == "text" || name == "file"
        || name.starts_with("x-office-")
        || name.starts_with("libreoffice-")
        || name.starts_with("application-")
        || name == "unknown" || name == "document"
    {
        // Documents and every other mimetype name: the
        // theme's generic document page, never the
        // executable gear.
        return &["text-x-generic", "text-plain", "unknown"];
    }
    GENERIC_APP_ICONS
}

/// Pack generic-application icon names, best first. Both
/// vendored packs ship application-x-executable; the rest are
/// the freedesktop/Adwaita equivalents other packs use.
pub const GENERIC_APP_ICONS: &[&str] = &[
    "application-x-executable",
    "applications-other",
    "preferences-other",
    "system-run",
    "application-default-icon",
];

/// Bundled generic application artwork (last resort when no
/// pack icon resolves at all): a rounded tile in a stable
/// per-app hue carrying a simple window glyph — title bar and
/// traffic dots — drawn vectorially so it is crisp at any
/// size. Replaces the old letter tile (2026-12-28: system
/// apps without a pack icon showed a bare letter).
pub fn draw_generic_app_artwork(ctx: &Context, name: &str, x: f64, y: f64, size: f64) {
    let hue = name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let (r, g, b) = hsl_to_rgb(hue as f64 / 360.0, 0.45, 0.52);
    // Tile at pack solid size (82% — pack tiles paint
    // 80% solid), bottom on the shared 96% baseline;
    // at 92% centred it towered over neighbours.
    let tile = size * 0.82;
    let (x, y, size) = (x + (size - tile) / 2.0, y + size * 0.96 - tile, tile);
    fill_rounded(ctx, x, y, size, size, size * 0.22, Rgba(r, g, b, 1.0));
    // Window glyph: white rounded window, title bar, dots.
    let (wx, wy, ww, wh) = (x + size * 0.20, y + size * 0.24, size * 0.60, size * 0.52);
    fill_rounded(ctx, wx, wy, ww, wh, size * 0.07, Rgba(1.0, 1.0, 1.0, 0.94));
    ctx.save().unwrap();
    rounded_rect(ctx, wx, wy, ww, wh, size * 0.07);
    let _ = ctx.clip();
    set(ctx, Rgba(r, g, b, 0.35));
    ctx.rectangle(wx, wy, ww, size * 0.14);
    let _ = ctx.fill();
    ctx.restore().unwrap();
    for i in 0..3 {
        ctx.arc(wx + size * (0.10 + 0.09 * i as f64), wy + size * 0.07,
                (size * 0.028).max(1.0), 0.0, std::f64::consts::TAU);
        set(ctx, Rgba(1.0, 1.0, 1.0, 0.9));
        let _ = ctx.fill();
    }
    // Content lines under the title bar.
    set(ctx, Rgba(r, g, b, 0.55));
    for (i, frac) in [0.42, 0.30].iter().enumerate() {
        let ly = wy + size * (0.24 + 0.13 * i as f64);
        rounded_rect(ctx, wx + size * 0.09, ly, size * frac, (size * 0.05).max(1.5), size * 0.025);
        let _ = ctx.fill();
    }
}

pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h * 6.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r300fix5_single_line_flattens_multiline() {
        // Console coredump photo: explicit newlines must
        // never reach a single-line box (pango height cap
        // does not stop '\n' paragraphs stacking).
        assert_eq!(single_line("dumped core.\nStack trace:\n#0 libc\t#1 main"),
                   "dumped core. Stack trace: #0 libc #1 main");
        assert_eq!(single_line("  \n\nhello\r\n"), "hello");
        assert_eq!(single_line("plain label"), "plain label");
        // Ink of a flattened stack trace in a 24px row box
        // stays one line tall.
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 800, 60).unwrap();
        let ctx = cairo::Context::new(&surf).unwrap();
        let flat = single_line("Process 1 (wmctrl) dumped core.\nStack trace:\n#0 a\n#1 b\n#2 c");
        let (_, h) = text_size(&ctx, "Sans", 12.0, Weight::Normal, &flat);
        assert!(h <= 24.0, "flattened ink height {h} exceeds one row");
    }

        #[test]
    fn r256_search_match_range() {
        assert_eq!(search_match_range("Friday Shopping", "shop"), Some((7, 11)));
        assert_eq!(search_match_range("Friday", "FRI"), Some((0, 3)));
        assert_eq!(search_match_range("Friday", ""), None);
        assert_eq!(search_match_range("Friday", "zzz"), None);
        assert_eq!(search_match_range("Café", "fé"), Some((2, 5)));
    }

    #[test]
    fn r251_draw_text_box_ellipsises_to_box() {
        // Long text in a narrow box must report a width
        // inside the box (ellipsised), never the full
        // unwrapped width hard-clipped at the edge.
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 200, 40).unwrap();
        let ctx = cairo::Context::new(&surf).unwrap();
        let w = draw_text_box(&ctx, 0.0, 20.0, 60.0, "Sans", 13.0,
            Weight::Normal, Rgba::rgb("#000000"),
            "a very long label that cannot fit", false);
        assert!(w <= 60.0, "ellipsised width {w} exceeds box");
        let w2 = draw_text_box(&ctx, 0.0, 20.0, 500.0, "Sans", 13.0,
            Weight::Normal, Rgba::rgb("#000000"), "short", false);
        assert!(w2 < 60.0);
    }

    #[test]
    fn shadow_profile_is_smooth_gaussian_not_black_band() {
        // r300fix batch3: paint the default shadow on white
        // and measure darkness around a card. The old
        // downscale blur measured top edge 8, below edge 44,
        // +4px 26, +8px 14 (hard band, square corners).
        let m = markhor_theme::Metrics::default();
        let (pad, cw, ch) = (80, 300, 90);
        let (w, h) = (cw + pad * 2, ch + pad * 2);
        let mut surf = new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            ctx.set_source_rgb(1.0, 1.0, 1.0);
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            draw_shadow(&ctx, &m, pad as f64, pad as f64, cw as f64, ch as f64, 18.0);
            fill_rounded(&ctx, pad as f64, pad as f64, cw as f64, ch as f64, 18.0,
                Rgba(0.95, 0.95, 0.97, 1.0));
        }
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let dark = |x: i32, y: i32| -> i32 {
            255 - data[y as usize * stride + x as usize * 4 + 2] as i32
        };
        let cx = pad + cw / 2;
        // Below: monotonic smooth falloff, no hard band.
        let below: Vec<i32> = [0, 2, 4, 8, 12, 20, 32]
            .iter().map(|d| dark(cx, pad + ch + d)).collect();
        for pair in below.windows(2) {
            assert!(pair[0] >= pair[1], "below falloff {below:?}");
        }
        assert!(below[0] < 40, "edge darkness {} is a black band", below[0]);
        assert!(below[3] > 2 && below[3] < below[0] / 2 + 4,
            "mid falloff {below:?}");
        assert_eq!(below[6], 0, "shadow must end, {below:?}");
        // Above: present (offset is small), weaker than below.
        let above = dark(cx, pad - 3);
        assert!(above > 0 && above < below[0], "above {above} below {below:?}");
        // Corner diagonal: shadow follows the rounded
        // corner — at the square corner point itself the
        // darkness is far below the edge-centre value, and
        // it falls off smoothly outward (no square block).
        let corner = dark(pad - 2, pad - 2);
        let diag_far = dark(pad - 14, pad - 14);
        assert!(corner < below[0], "corner {corner} vs edge {}", below[0]);
        assert!(diag_far <= corner, "diag {diag_far} corner {corner}");
        // Left/right symmetric at mid-height.
        let (l, r) = (dark(pad - 4, pad + ch / 2), dark(pad + cw + 3, pad + ch / 2));
        assert!((l - r).abs() <= 2, "left {l} right {r}");
    }

    #[test]
    fn shadow_off_means_no_margin() {
        let mut m = markhor_theme::Metrics::default();
        assert!(popup_margin(&m) > 0);
        assert_eq!(popup_margin_live(&m, true), 0);
        m.shadow_radius = 0;
        assert_eq!(popup_margin(&m), 0);
        m.shadow_radius = 16;
        m.shadow_alpha = 0.0;
        assert_eq!(popup_margin(&m), 0);
    }

    #[test]
    fn r136_exif_orientation_parse() {
        // Minimal JPEG: SOI, APP1 Exif (little-endian TIFF,
        // IFD0 with one Orientation=6 entry), SOS.
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
        jpg.extend_from_slice(b"Exif\0\0");
        jpg.extend_from_slice(b"II*\0\x08\0\0\0"); // LE, magic, IFD at 8
        jpg.extend_from_slice(&[0x01, 0x00]); // 1 entry
        jpg.extend_from_slice(&[0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00]);
        jpg.extend_from_slice(&[0, 0, 0, 0]);
        jpg.extend_from_slice(&[0xFF, 0xDA]);
        assert_eq!(exif_orientation(&jpg), Some(6));
        // Big-endian variant, orientation 3.
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
        jpg.extend_from_slice(b"Exif\0\0");
        jpg.extend_from_slice(b"MM\0*\0\0\0\x08");
        jpg.extend_from_slice(&[0x00, 0x01]);
        jpg.extend_from_slice(&[0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x03, 0x00, 0x00]);
        jpg.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(exif_orientation(&jpg), Some(3));
        assert_eq!(exif_orientation(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(exif_orientation(&[0xFF, 0xD8, 0xFF, 0xDA]), None);
        assert_eq!(exif_orientation(&[]), None);
    }

    #[test]
    fn contain_rect_preserves_aspect_never_stretches() {
        // Wide source in a square slot: full width, centred
        // vertically, aspect exactly preserved.
        let (x, y, w, h) = contain_rect(128.0, 64.0, 10.0, 20.0, 48.0, 48.0);
        assert_eq!((x, w, h), (10.0, 48.0, 24.0));
        assert_eq!(y, 20.0 + 12.0);
        assert!((w / h - 2.0).abs() < 1e-9);
        // Tall source: full height, centred horizontally.
        let (x, y, w, h) = contain_rect(32.0, 128.0, 0.0, 0.0, 48.0, 48.0);
        assert_eq!((y, w, h), (0.0, 12.0, 48.0));
        assert_eq!(x, 18.0);
        // Square stays square; degenerate input is safe.
        assert_eq!(contain_rect(64.0, 64.0, 5.0, 5.0, 48.0, 48.0), (5.0, 5.0, 48.0, 48.0));
        assert_eq!(contain_rect(0.0, 64.0, 5.0, 5.0, 48.0, 48.0), (5.0, 5.0, 48.0, 48.0));
        // Content fraction leaves a breathing margin.
        assert!(ICON_CONTENT_FRACTION < 1.0 && ICON_CONTENT_FRACTION > 0.85);
        // r100fix1 solid cap: pack tile (trim 85% of a 128
        // canvas, solid 80%) paints its solid at 80% of
        // slot; full-bleed foreign icon (trim = solid =
        // canvas) is capped to the same.
        let (s_pack, _) = icon_draw_scale(200.0, (118.0, 118.0), (102.0, 102.0));
        assert!((102.0 * s_pack - 160.0).abs() < 2.0, "pack solid {s_pack}");
        let (s_fb, cap_fb) = icon_draw_scale(200.0, (256.0, 256.0), (252.0, 252.0));
        assert!(cap_fb);
        assert!((252.0 * s_fb - 200.0 * ICON_SOLID_FRACTION).abs() < 0.01);
        // r300fix3 contain bound: a wide folder (solid
        // 100x75) and a tall portrait page (70x100) paint
        // their long axis at exactly the 92% contain
        // fraction — never the old 98% that made Minder
        // document/fallback icons tower and read as
        // stretched — while staying optically close to
        // the square tile's 80% solid.
        let (s_wide, _) = icon_draw_scale(200.0, (104.0, 80.0), (100.0, 75.0));
        assert!(100.0 * s_wide > 170.0, "folder width {}", 100.0 * s_wide);
        assert!((104.0 * s_wide - 200.0 * ICON_CONTENT_FRACTION).abs() < 0.01);
        let (s_tall, _) = icon_draw_scale(200.0, (74.0, 104.0), (70.0, 100.0));
        assert!(100.0 * s_tall > 170.0, "page height {}", 100.0 * s_tall);
        assert!((104.0 * s_tall - 200.0 * ICON_CONTENT_FRACTION).abs() < 0.01);
        // Aspect is uniform: short axis scales by the
        // same factor (no per-axis stretch, ever).
        assert!((80.0 * s_wide / (104.0 * s_wide) - 80.0 / 104.0).abs() < 1e-9);
    }

    #[test]
    fn crisp_stroke_geometry_is_integer_aligned_1px() {
        // True outer rect: path at half-pixel, stroke spans
        // exactly the outer 1 px column/row.
        let (px, py, pw, ph, width) = crisp_stroke_geometry(0.0, 0.0, 800.0, 600.0, 1.0);
        assert_eq!((px, py, pw, ph, width), (0.5, 0.5, 799.0, 599.0, 1.0));
        assert_eq!(px - width / 2.0, 0.0);
        assert_eq!(px + pw + width / 2.0, 800.0);
        // Fractional caller geometry snaps to whole pixels;
        // fractional widths round to a whole-pixel line.
        let (px, py, pw, ph, width) = crisp_stroke_geometry(0.4, 0.6, 119.2, 34.8, 1.4);
        assert_eq!(width, 1.0);
        for v in [px - 0.5, py - 0.5, pw, ph] {
            assert_eq!(v.fract(), 0.0, "{v} not integer-aligned");
        }
        // 2 px accent ring spans exactly 2 px.
        let (px, _, pw, _, width) = crisp_stroke_geometry(10.0, 10.0, 100.0, 50.0, 2.0);
        assert_eq!((px - width / 2.0, px + pw + width / 2.0), (10.0, 110.0));
    }

    #[test]
    fn generic_app_artwork_paints_without_letter() {
        // Bundled artwork paints opaque pixels (tile + window
        // glyph) for an unresolvable name — never blank, and
        // the pack generic chain leads with the name both
        // vendored packs ship.
        assert_eq!(GENERIC_APP_ICONS[0], "application-x-executable");
        // r300fix3 redirect classification: file kinds
        // land on the theme generic for their kind,
        // never the executable gear / custom tile;
        // applications keep the generic-app chain.
        assert_eq!(fallback_icon_names("folder-download")[0],
            "inode-directory");
        assert_eq!(fallback_icon_names("inode-directory")[1], "folder");
        assert_eq!(fallback_icon_names("file")[0], "text-x-generic");
        assert_eq!(fallback_icon_names("application-x-deb")[0],
            "application-x-executable");
        assert_eq!(fallback_icon_names("application-x-zip")[0],
            "application-x-archive");
        assert_eq!(fallback_icon_names("application-pdf")[0],
            "text-x-generic");
        assert_eq!(fallback_icon_names("image-x-generic")[0],
            "image-x-generic");
        assert_eq!(fallback_icon_names("some-system-app"),
            GENERIC_APP_ICONS);
        let mut surf = new_surface(64, 64);
        {
            let ctx = Context::new(&surf).unwrap();
            draw_generic_app_artwork(&ctx, "some-system-app", 0.0, 0.0, 64.0);
        }
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let centre_alpha = data[32 * stride + 32 * 4 + 3];
        assert_eq!(centre_alpha, 255, "generic tile centre opaque");
        // Corner stays transparent (rounded tile, inset).
        assert_eq!(data[3], 0);
    }

    #[test]
    fn text_smoothing_maps_to_cairo_options() {
        assert_eq!(cairo_antialias("system"), cairo::Antialias::Default);
        assert_eq!(cairo_antialias("gray"), cairo::Antialias::Gray);
        assert_eq!(cairo_antialias("subpixel"), cairo::Antialias::Subpixel);
        assert_eq!(cairo_antialias("none"), cairo::Antialias::None);
        assert_eq!(cairo_hint_style("system"), cairo::HintStyle::Default);
        assert_eq!(cairo_hint_style("none"), cairo::HintStyle::None);
        assert_eq!(cairo_hint_style("slight"), cairo::HintStyle::Slight);
        assert_eq!(cairo_hint_style("medium"), cairo::HintStyle::Medium);
        assert_eq!(cairo_hint_style("full"), cairo::HintStyle::Full);
        assert_eq!(cairo_subpixel_order("rgb"), cairo::SubpixelOrder::Rgb);
        assert_eq!(cairo_subpixel_order("bgr"), cairo::SubpixelOrder::Bgr);
        assert_eq!(cairo_subpixel_order("vrgb"), cairo::SubpixelOrder::Vrgb);
        assert_eq!(cairo_subpixel_order("vbgr"), cairo::SubpixelOrder::Vbgr);

        // The options really land on a Cairo context (the
        // same context Pango layouts are created from).
        let surf = new_surface(8, 8);
        let ctx = Context::new(&surf).unwrap();
        let mut m = Metrics::default();
        m.text_antialias = "none".into();
        m.text_hinting = "full".into();
        m.text_subpixel_order = "bgr".into();
        apply_text_smoothing(&ctx, &m);
        let fo = ctx.font_options().unwrap();
        assert_eq!(fo.antialias(), cairo::Antialias::None);
        assert_eq!(fo.hint_style(), cairo::HintStyle::Full);
        assert_eq!(fo.subpixel_order(), cairo::SubpixelOrder::Bgr);
    }

    #[test]
    fn scrim_is_black_and_dims_both_modes() {
        // 2026-12-21 grey slab: scrims were colors.text at
        // 0.32, near-white in dark mode. The shared scrim is
        // black, so it dims a dark surface AND a light one.
        assert_eq!((SCRIM.0, SCRIM.1, SCRIM.2), (0.0, 0.0, 0.0));
        assert!((0.2..0.5).contains(&SCRIM.3));
        for bg in [44u8, 252] {
            let mut surf = new_surface(20, 20);
            {
                let ctx = Context::new(&surf).unwrap();
                let v = bg as f64 / 255.0;
                set(&ctx, Rgba(v, v, v, 1.0));
                ctx.rectangle(0.0, 0.0, 20.0, 20.0);
                let _ = ctx.fill();
                paint_scrim(&ctx, 0.0, 0.0, 20.0, 20.0);
            }
            surf.flush();
            let data = surf.data().unwrap();
            let got = data[2] as i32; // BGRA: red channel
            let want = (bg as f64 * (1.0 - SCRIM.3)).round() as i32;
            assert!(got < bg as i32, "scrim must dim bg {bg}, got {got}");
            assert!((got - want).abs() <= 2, "bg {bg}: got {got} want {want}");
        }
    }

    #[test]
    fn rsvg_in_process_renders_or_falls_back_cleanly() {
        // 2026-12-24 perf round: glyph/icon rasterisation must
        // not fork rsvg-convert per item. Where librsvg is
        // present the in-process render must produce real
        // pixels; where it is absent it must return None so
        // the subprocess fallback runs — never panic.
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" fill="#ff0000"/></svg>"##;
        match rasterize_svg_bytes(svg, 96) {
            Some(mut surf) => {
                assert_eq!((surf.width(), surf.height()), (96, 96));
                surf.flush();
                let stride = surf.stride() as usize;
                let data = surf.data().unwrap();
                // Centre pixel BGRA: red rect => B~0 G~0 R~255 A~255.
                let i = 48 * stride + 48 * 4;
                assert!(data[i] < 40 && data[i + 1] < 40, "B/G low: {:?}", &data[i..i + 4]);
                assert!(data[i + 2] > 200 && data[i + 3] > 200, "R/A high: {:?}", &data[i..i + 4]);
            }
            None => {
                // No librsvg on this host: fallback path is the
                // contract. rsvg_convert_path must still answer.
                let _ = rsvg_convert_path();
            }
        }
        // Garbage bytes never panic.
        assert!(rasterize_svg_bytes(b"not svg", 32).is_none());
    }

    #[test]
    fn load_png_surface_handles_16bit_rgba() {
        // Regression: a 16-bit RGBA icon panicked the launcher
        // (destination row overrun) before normalize_to_color8.
        let dir = std::env::temp_dir().join(format!("markhor-render-png16-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("icon16.png");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut enc = png::Encoder::new(file, 4, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Sixteen);
            let mut writer = enc.write_header().unwrap();
            // 4x2 pixels, 8 bytes each (RGBA16), opaque red.
            let mut data = Vec::new();
            for _ in 0..8 {
                data.extend_from_slice(&[0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff]);
            }
            writer.write_image_data(&data).unwrap();
        }
        let surf = load_png_surface(&path).expect("16-bit RGBA PNG must load");
        assert_eq!((surf.width(), surf.height()), (4, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r29_caret_x_is_bidi_aware() {
        let surf = new_surface(400, 60);
        let ctx = Context::new(&surf).unwrap();
        // Latin: caret moves right as the index grows.
        let l0 = caret_x(&ctx, "Sans", 13.0, Weight::Normal, "hello", 0);
        let l5 = caret_x(&ctx, "Sans", 13.0, Weight::Normal, "hello", 5);
        assert!(l5 > l0 + 10.0, "latin {l0} {l5}");
        // Urdu (logical order): index 0 is the visual RIGHT
        // end, the append point is the visual LEFT end —
        // the reverse of prefix-width measurement.
        let urdu = "\u{627}\u{631}\u{62F}\u{648} \u{645}\u{6CC}\u{6BA}";
        let u0 = caret_x(&ctx, "Sans", 13.0, Weight::Normal, urdu, 0);
        let uend = caret_x(&ctx, "Sans", 13.0, Weight::Normal, urdu, urdu.len());
        assert!(u0 > uend + 10.0, "urdu start {u0} end {uend}");
        assert!(uend.abs() < 2.0, "append caret at visual left: {uend}");
    }

    #[test]
    fn r29_nastaleeq_two_line_label_height() {
        // Measured: 12pt Nastaleeq 2-line label = 82px
        // (line-2 ink at 68..83 below origin) vs 46px
        // Latin. A Latin-sized 37px label cell clips the
        // whole second Urdu line (Minder grid, R29 shot).
        let surf = new_surface(200, 200);
        let ctx = Context::new(&surf).unwrap();
        let urdu = "\u{645}\u{6CC}\u{631}\u{6CC} \u{62F}\u{633}\u{62A}\u{627}\u{648}\u{6CC}\u{632}\u{627}\u{62A} 2026.pdf";
        let (h, lines, _) = wrapped_text_height(&ctx, 92.0, "Sans", 12.0, Weight::Normal, urdu, 2);
        assert_eq!(lines, 2);
        assert!(h > 70.0, "nastaleeq 2-line height {h}");
        let (lh, _, _) = wrapped_text_height(&ctx, 92.0, "Sans", 12.0, Weight::Normal, "report-final.txt", 2);
        assert!(lh < h - 20.0, "latin {lh} vs urdu {h}");
    }

    #[test]
    fn list_row_layout_keeps_text_off_bubble_border() {
        // v0.0.31 owner defect: text touching the selection
        // bubble border / uneven centring. The layout must
        // guarantee the token insets with and without an icon.
        let m = markhor_theme::Metrics::default();
        for (has_icon, icon) in [(false, 0.0), (true, 20.0), (true, 16.0)] {
            let l = list_row_layout(&m, 0.0, 100.0, 232.0, m.list_row_height as f64, has_icon, icon);
            assert!(l.text_x - l.bubble_x >= 8.0, "{l:?}");
            assert!(l.text_x - l.bubble_x >= m.selection_padding_x as f64);
            // Right inset reserved via text_max_w.
            assert!(l.bubble_x + l.bubble_w - (l.text_x + l.text_max_w) >= 8.0 - 1e-9);
            // Content keeps row_padding_x from the row edge.
            let content_x = if has_icon { l.icon_x } else { l.text_x };
            assert!(content_x >= m.row_padding_x as f64, "{l:?}");
            // Icon and bubble centred on the row centre.
            assert_eq!(l.center_y, 100.0 + m.list_row_height as f64 / 2.0);
            assert!((l.bubble_y + l.bubble_h / 2.0 - l.center_y).abs() < 1e-9);
            if has_icon {
                assert!((l.icon_y + l.icon_size / 2.0 - l.center_y).abs() < 1e-9);
                assert!(l.text_x >= l.icon_x + l.icon_size);
            }
        }
        // Larger user padding tokens widen the insets, never shrink.
        let mut m2 = m.clone();
        m2.row_padding_x = 18;
        m2.selection_padding_x = 12;
        let l = list_row_layout(&m2, 10.0, 0.0, 300.0, 30.0, false, 0.0);
        assert!(l.text_x - l.bubble_x >= 12.0);
        assert!(l.text_x - 10.0 >= 18.0);
    }

    #[test]
    fn line_height_uses_token_factor() {
        let m = markhor_theme::Metrics::default();
        assert!((line_height(&m, 11.0) - 14.85).abs() < 1e-9);
        assert!((min_list_row_height(&m, m.font_size)
            - (line_height(&m, m.font_size) + 2.0 * m.row_padding_y as f64)).abs() < 1e-9);
        // The default list row fits one default-size line with
        // selection_padding_y clearance around centred ink.
        assert!(m.list_row_height as f64 >= min_list_row_height(&m, m.font_size));
        assert_eq!(text_inset_x(&m), 8.0);
    }

    #[test]
    fn vcenter_origin_centres_ink() {
        // Ink-metric centring: the placed ink box is centred in
        // the row box for ascender/descender mixes alike.
        let surf = new_surface(200, 60);
        let ctx = Context::new(&surf).unwrap();
        for text in ["Settings", "Typography gy", "x"] {
            let (_, ink_y, _, ink_h, _, _, _) =
                text_ink(&ctx, "Inter", 11.0, Weight::Normal, text);
            let oy = vcenter_origin_y(&ctx, "Inter", 11.0, Weight::Normal, text, 10.0, 28.0);
            let ink_center = oy + ink_y + ink_h / 2.0;
            assert!((ink_center - 24.0).abs() < 0.51, "{text}: {ink_center}");
        }
    }

    #[test]
    fn changed_rects_region_limits_repaint() {
        // v0.0.29: identical surfaces present nothing; a change
        // confined to one area yields only that area's blocks
        // (the Markpad veil / Files sidebar case).
        let paint = |rects: &[(f64, f64, f64, f64)]| {
            let surf = new_surface(256, 192);
            {
                let ctx = Context::new(&surf).unwrap();
                set(&ctx, Rgba(1.0, 1.0, 1.0, 1.0));
                ctx.rectangle(0.0, 0.0, 256.0, 192.0);
                let _ = ctx.fill();
                set(&ctx, Rgba(0.0, 0.0, 0.0, 1.0));
                for (x, y, w, h) in rects {
                    ctx.rectangle(*x, *y, *w, *h);
                    let _ = ctx.fill();
                }
            }
            surf
        };
        let mut a = paint(&[(128.0, 64.0, 32.0, 32.0)]);
        let mut b = paint(&[(128.0, 64.0, 32.0, 32.0)]);
        assert!(changed_rects(&mut a, &mut b, 64).is_empty());
        // Move the black square: old + new blocks only, left
        // half (x < 128) untouched.
        let mut c = paint(&[(192.0, 128.0, 32.0, 32.0)]);
        let rects = changed_rects(&mut c, &mut a, 64);
        assert!(!rects.is_empty());
        assert!(rects.iter().all(|r| r.0 >= 128), "{rects:?}");
        let area: i32 = rects.iter().map(|r| r.2 * r.3).sum();
        assert!(area <= 3 * 64 * 64, "area {area} rects {rects:?}");
        // v0.0.30 size change: identical overlap presents only
        // the strips beyond the old size (Moonlight growing by
        // one result row), never the whole surface.
        let solid = |w: i32, h: i32| {
            let surf = new_surface(w, h);
            let ctx = Context::new(&surf).unwrap();
            set(&ctx, Rgba(1.0, 1.0, 1.0, 1.0));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            drop(ctx);
            surf
        };
        let mut tall = solid(256, 240);
        let mut short = solid(256, 192);
        assert_eq!(changed_rects(&mut tall, &mut short, 64), vec![(0, 192, 256, 48)]);
        let mut wide = solid(320, 192);
        let mut narrow = solid(256, 192);
        assert_eq!(changed_rects(&mut wide, &mut narrow, 64), vec![(256, 0, 64, 192)]);
        // Shrinking with identical overlap presents nothing.
        let mut shrunk = solid(256, 144);
        let mut before = solid(256, 192);
        assert!(changed_rects(&mut shrunk, &mut before, 64).is_empty());
    }

    #[test]
    fn remap_data_matches_builtin() {
        // Item P6: the shipped data file and the compiled-in
        // fallback must never drift — a target present in one
        // and missing in the other would make installed and dev
        // runs render different icons.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon-remap.json");
        let text = std::fs::read_to_string(&path).expect("assets/icon-remap.json must exist");
        let v: serde_json::Value = serde_json::from_str(&text).expect("icon-remap.json parses");
        let obj = v.as_object().expect("icon-remap.json is an object");
        let file_map: std::collections::HashMap<String, String> = obj
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, v)| (k.clone(), v.as_str().expect("remap values are strings").to_string()))
            .collect();
        let builtin: std::collections::HashMap<String, String> =
            BUILTIN_REMAP.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(file_map, builtin, "assets/icon-remap.json and BUILTIN_REMAP differ");
        // The owner's two named offenders are covered.
        assert_eq!(builtin.get("htop").map(|s| s.as_str()), Some("utilities-system-monitor"));
        assert_eq!(builtin.get("org.gnome.Software").map(|s| s.as_str()), Some("softwarecenter"));
        // Preference OFF means no override at all.
        let mut c = IconCache::new("WhiteSur");
        assert_eq!(c.mac_remap("htop"), Some("utilities-system-monitor"));
        c.set_mac_remap(false);
        assert_eq!(c.mac_remap("htop"), None);
    }

    #[test]
    fn blur_preserves_size_and_opacity() {
        let src = new_surface(64, 48);
        {
            let ctx = Context::new(&src).unwrap();
            set(&ctx, Rgba(0.2, 0.4, 0.9, 1.0));
            ctx.rectangle(0.0, 0.0, 64.0, 48.0);
            let _ = ctx.fill();
        }
        src.flush();
        let mut out = blur_surface(&src, 64, 48, 16);
        assert_eq!(out.width(), 64);
        assert_eq!(out.height(), 48);
        let stride = out.stride() as usize;
        let data = out.data().unwrap();
        // Centre pixel keeps the (premultiplied) colour, alpha opaque.
        let off = 24 * stride + 32 * 4;
        assert_eq!(data[off + 3], 0xff);
        assert!((data[off + 2] as i32 - (0.2 * 255.0) as i32).abs() <= 2);
    }

    #[test]
    fn crop_surface_copies_region() {
        let src = new_surface(32, 32);
        {
            let ctx = Context::new(&src).unwrap();
            set(&ctx, Rgba(1.0, 0.0, 0.0, 1.0));
            ctx.rectangle(8.0, 8.0, 8.0, 8.0);
            let _ = ctx.fill();
        }
        src.flush();
        let mut out = crop_surface(&src, 8, 8, 8, 8).unwrap();
        assert_eq!((out.width(), out.height()), (8, 8));
        let data = out.data().unwrap();
        assert_eq!(data[3], 0xff); // alpha
        assert!(data[2] > 200); // red channel (BGRA memory order)
    }

    #[test]
    fn hsl_primaries() {
        let (r, g, b) = hsl_to_rgb(0.0, 1.0, 0.5);
        assert!((r - 1.0).abs() < 0.01 && g.abs() < 0.01 && b.abs() < 0.01);
    }

    #[test]
    fn glyph_cache_loads_vendored_lucide() {
        // Skips outside the repo (no assets dir).
        if !std::path::Path::new("assets/glyphs/lucide/wifi.svg").exists() {
            return;
        }
        let mut g = GlyphCache::new();
        let surf = g.load("lucide:wifi", Rgba(1.0, 1.0, 1.0, 1.0)).expect("lucide wifi glyph rasterises");
        assert_eq!(surf.width(), 96);
        let mut g2 = GlyphCache::new();
        assert!(g2.load("bootstrap:gear", Rgba(0.0, 0.0, 0.0, 1.0)).is_some());
        let mut g3 = GlyphCache::new();
        assert!(g3.load("lucide:no-such-glyph-xyz", Rgba(1.0, 1.0, 1.0, 1.0)).is_none());
    }

    #[test]
    fn icon_cache_missing_is_none() {
        let mut c = IconCache::new("WhiteSur");
        assert!(c.lookup("definitely-not-a-real-icon-name-xyz").is_none());
    }

    #[test]
    fn icon_aliases_map_to_shipped_names() {
        // Pure mapping check: every alias target is a bare icon name
        // (no path, no extension) the resolver looks up in the theme
        // directories. v0.0.8: targets verified against the vendored
        // WhiteSur/MacTahoe SVG sets.
        assert_eq!(IconCache::icon_alias("org.xfce.terminal"), Some("utilities-terminal"));
        assert_eq!(IconCache::icon_alias("org.xfce.terminal-settings"), Some("preferences-system"));
        assert_eq!(IconCache::icon_alias("gvim"), Some("vim"));
        assert_eq!(IconCache::icon_alias("display-im6.q16"), Some("image-viewer"));
        assert_eq!(IconCache::icon_alias("org.mozilla.firefox"), Some("firefox"));
        assert_eq!(IconCache::icon_alias("libreoffice-startcenter"), Some("libreoffice"));
        assert_eq!(IconCache::icon_alias("org.gnome.Software"), Some("application-software"));
        // v0.0.16 empty-state + trash-variant fallbacks.
        assert_eq!(IconCache::icon_alias("address-book"), Some("markhor-contacts"));
        assert_eq!(IconCache::icon_alias("multimedia-video-player"), Some("markhor-player"));
        assert_eq!(IconCache::icon_alias("podcasts"), Some("markhor-podcasts"));
        assert_eq!(IconCache::icon_alias("user-trash-dark"), Some("user-trash"));
        // No sensible match: honest fallback, not a wrong icon.
        assert_eq!(IconCache::icon_alias("qemu"), None);
        assert_eq!(IconCache::icon_alias("applications-system-symbolic"), None);
        // Aliases never rewrite absolute paths or unrelated names.
        assert_eq!(IconCache::icon_alias("/usr/share/pixmaps/obconf.png"), None);
        assert_eq!(IconCache::icon_alias("firefox"), None);
    }

    #[test]
    fn icon_coverage_named_third_party_set() {
        // Icon-coverage round (2026-12-11): every Icon= name in the
        // representative third-party set (scripts/icon-audit.py)
        // must resolve to a brand tile in the vendored sets or
        // markhor-extra — never a category glyph or the letter tile.
        // Candidate-path based, so it needs no rsvg-convert.
        if !std::path::Path::new("assets/icons/WhiteSur/firefox.svg").exists() {
            return;
        }
        let c = IconCache::new("WhiteSur");
        let exists = |name: &str| {
            c.candidate_paths(name).iter().any(|p| p.exists())
        };
        // (Icon= name, must-not-be-generic target check via remap/alias)
        let named = [
            "google-chrome", "com.google.Chrome", "chromium",
            "org.chromium.Chromium", "firefox", "org.mozilla.firefox",
            "firefox-esr", "thunderbird", "org.mozilla.thunderbird",
            "whatsapp", "com.rtosta.zapzap", "code",
            "com.visualstudio.code", "codium", "vlc", "org.videolan.VLC",
            "telegram-desktop", "org.telegram.desktop", "spotify",
            "com.spotify.Client", "gimp", "org.gimp.GIMP",
            "libreoffice-startcenter", "libreoffice-writer",
            "libreoffice-calc", "libreoffice-impress", "libreoffice-draw",
            "libreoffice-base", "libreoffice-math",
            "org.libreoffice.LibreOffice.writer", "org.gnome.Nautilus",
            "thunar", "org.gnome.Terminal", "org.xfce.terminal",
            "org.gnome.Settings", "xfce4-settings-manager",
            "org.gnome.Cheese", "org.gnome.Snapshot", "claude",
            "claude-desktop", "discord", "com.discordapp.Discord",
            "slack", "com.slack.Slack", "zoom", "us.zoom.Zoom",
            "obs-studio", "org.obsproject.Studio", "blender",
            "org.blender.Blender", "inkscape", "org.inkscape.Inkscape",
            "krita", "org.kde.krita", "steam", "com.valvesoftware.Steam",
            "signal-desktop", "org.signal.Signal", "element-desktop",
            "im.riot.Riot", "obsidian", "md.obsidian.Obsidian",
            "postman", "com.getpostman.Postman", "docker",
            "com.docker.Docker", "gitkraken", "com.axosoft.GitKraken",
            "user-trash", "user-trash-full", "byobu", "qemu",
        ];
        for name in named {
            // lookup_app order: remap target, own name, alias target.
            let mut targets: Vec<String> = Vec::new();
            if let Some(t) = c.mac_remap(name) {
                assert!(
                    !t.starts_with("applications-"),
                    "{name} remaps to generic glyph {t}"
                );
                targets.push(t.to_string());
            }
            targets.push(name.to_string());
            if let Some(a) = IconCache::icon_alias(name) {
                targets.push(a.to_string());
            }
            assert!(
                targets.iter().any(|t| exists(t)),
                "{name} resolves to nothing (tried {targets:?})"
            );
        }
        // The drawn markhor-extra icons are found through candidate paths.
        for drawn in ["claude-desktop", "byobu", "qemu"] {
            assert!(
                c.candidate_paths(drawn).iter().any(|p| {
                    p.exists()
                        && p.to_string_lossy().contains("assets/icons/markhor-extra/")
                }),
                "{drawn} must resolve from assets/icons/markhor-extra"
            );
        }
        // Zoom's brand tile, not the 32px action glyph.
        assert_eq!(c.mac_remap("zoom"), Some("Zoom"));
        assert_eq!(c.mac_remap("org.signal.Signal"), Some("signal-desktop"));
    }

    #[test]
    fn prewarm_decodes_into_cache_and_skips_unknown() {
        // R101: parallel prewarm lands real surfaces in the
        // cache (lookup then hits), unknown names are not
        // negative-cached by prewarm, repeats are no-ops.
        let mut c = IconCache::new("WhiteSur");
        let n = c.prewarm(&["firefox", "markhor-calculator", "no-such-icon-r101"]);
        assert!(n >= 2, "prewarmed {n}");
        assert!(c.lookup("firefox").is_some());
        assert!(c.lookup("markhor-calculator").is_some());
        assert!(!c.cache.contains_key("no-such-icon-r101"));
        assert_eq!(c.prewarm(&["firefox"]), 0);
    }

    #[test]
    fn icon_candidates_prefer_svg_in_flat_dirs() {
        // candidate_paths serves ONE name (aliases are resolve()'s
        // job): the flat theme dirs come first, SVG before PNG.
        let c = IconCache::new("WhiteSur");
        // v0.0.15: first-party icons resolve from the dev tree's
        // hicolor root (was assets/icons/scalable/apps — never
        // existed, so dev Markpads showed category glyphs).
        let nx = c.candidate_paths("markhor-calculator");
        assert!(
            nx.iter().any(|p| p.to_string_lossy().contains("assets/icons/hicolor/scalable/apps/markhor-calculator.svg") && p.exists()),
            "markhor-calculator must resolve in the dev hicolor tree: {nx:?}"
        );
        let paths = c.candidate_paths("firefox");
        let svg_pos = paths.iter().position(|p| p.ends_with("firefox.svg")).unwrap();
        let png_pos = paths.iter().position(|p| p.ends_with("firefox.png")).unwrap();
        assert!(svg_pos < png_pos, "SVG must be offered before PNG");
        assert!(paths.iter().any(|p| p.to_string_lossy().contains("assets/icons/WhiteSur/firefox.svg")));
    }

    #[test]
    fn icon_category_fallback_maps_and_resolves() {
        // The mapping (pure): freedesktop main categories land on
        // glyphs both vendored themes ship.
        assert_eq!(IconCache::category_icon("Game;"), Some("applications-games"));
        assert_eq!(IconCache::category_icon("Utility;Office;"), Some("applications-utilities"));
        // v0.0.15: the specific additional category wins over the main one.
        assert_eq!(IconCache::category_icon("AudioVideo;Player;"), Some("multimedia-player"));
        assert_eq!(IconCache::category_icon("Utility;TextEditor;"), Some("text-editor"));
        assert_eq!(IconCache::category_icon("Network;WebBrowser;"), Some("web-browser"));
        assert_eq!(IconCache::category_icon("AudioVideo;"), Some("applications-multimedia"));
        assert_eq!(IconCache::category_icon("Settings;"), Some("preferences-system"));
        assert_eq!(IconCache::category_icon(""), None);
        assert_eq!(IconCache::category_icon("SomeRandomCategory;"), None);
        // The resolution (needs the vendored set): a synthetic app
        // whose Icon= is bogus but whose Categories=Game must
        // resolve to the category glyph, NOT fall to the letter tile.
        if !std::path::Path::new("assets/icons/WhiteSur/applications-games.svg").exists() {
            return;
        }
        let mut c = IconCache::new("WhiteSur");
        assert!(c.lookup("definitely-bogus-icon-xyz").is_none());
        let surf = c
            .lookup_app("definitely-bogus-icon-xyz", "Game;")
            .expect("category glyph must resolve for a Game app with a bogus icon");
        assert_eq!(surf.width(), ICON_RASTER_PX as i32);
        // No category → no rescue: the tile stays the last resort.
        let mut c2 = IconCache::new("WhiteSur");
        assert!(c2.lookup_app("definitely-bogus-icon-xyz", "").is_none());
    }

    #[test]
    fn icon_resolve_finds_vendored_svg() {
        // The vendored WhiteSur set ships firefox.svg; resolving from
        // the repo root (dev layout) must find and rasterise it.
        // Skips silently when run outside the repo (no assets dir).
        if !std::path::Path::new("assets/icons/WhiteSur/firefox.svg").exists() {
            return;
        }
        let mut c = IconCache::new("WhiteSur");
        let surf = c.lookup("firefox").expect("firefox icon resolves");
        assert_eq!(surf.width(), ICON_RASTER_PX as i32);
        // The dotted id resolves through the alias map to the same glyph.
        let mut c2 = IconCache::new("WhiteSur");
        assert!(c2.lookup("org.mozilla.firefox").is_some());
        // LibreOffice start center resolves via its alias (v0.0.7 gap).
        let mut c3 = IconCache::new("WhiteSur");
        assert!(c3.lookup("libreoffice-startcenter").is_some());
    }

    /// v0.0.226 fixture: context/size layout + Inherits chain
    /// (with a cycle) + symbolic-only icon + xpm icon + hicolor
    /// custom fallback. This is the layout class that broke
    /// every non-mac pack (audit B); it must not regress.
    #[test]
    fn freedesktop_resolver_fixture_context_size_inherits_symbolic_xpm() {
        let base = std::env::temp_dir().join(format!(
            "nx226-fixture-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let write = |rel: &str, text: &str| {
            let p = base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
        };
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='48'><rect width='48' height='48' fill='#3366cc'/></svg>";
        // Child pack: context/size layout, inherits Parent, and
        // Parent inherits Child back (cycle must terminate).
        write(
            "icons/Child/index.theme",
            "[Icon Theme]\nName=Child\nInherits=Parent,hicolor\nDirectories=apps/48,apps/16,places/64,symbolic/apps\n\n[apps/48]\nSize=48\nContext=Applications\nType=Scalable\nMaxSize=512\n\n[apps/16]\nSize=16\nContext=Applications\nType=Fixed\n\n[places/64]\nSize=64\nContext=Places\nType=Scalable\nMaxSize=512\n\n[symbolic/apps]\nSize=16\nContext=Applications\nType=Scalable\nMaxSize=512\n",
        );
        write("icons/Child/apps/48/terminal.svg", svg);
        write("icons/Child/apps/16/terminal.svg", svg);
        write("icons/Child/places/64/user-trash.svg", svg);
        // Symbolic icon as PNG, not SVG: this test asserts
        // symbolic classification + last-resort decode, and PNG
        // decodes in-process. An SVG here made the test depend
        // on a host rsvg-convert binary (a hard .deb Depends,
        // but not a Cargo dependency): on a sandbox without it
        // resolve_symbolic returned None and the test failed at
        // clean HEAD, while passing wherever the tool happened
        // to be installed. Keep the fixture hermetic.
        {
            let p = base.join("icons/Child/symbolic/apps/web-browser-symbolic.png");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&p).unwrap();
            let mut enc = png::Encoder::new(file, 16, 16);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer
                .write_image_data(&[0x33, 0x66, 0xcc, 0xff].repeat(16 * 16))
                .unwrap();
        }
        // Parent pack: size/context layout.
        write(
            "icons/Parent/index.theme",
            "[Icon Theme]\nName=Parent\nInherits=Child,hicolor\nDirectories=scalable/apps,48x48/apps\n\n[scalable/apps]\nSize=48\nContext=Applications\nType=Scalable\nMaxSize=512\n\n[48x48/apps]\nSize=48\nContext=Applications\nType=Fixed\n",
        );
        write("icons/Parent/scalable/apps/system-file-manager.svg", svg);
        write(
            "icons/Parent/48x48/apps/legacy-app.xpm",
            "/* XPM */\nstatic char *x[] = {\n\"2 2 2 1\",\n\". c None\",\n\"# c #ff0000\",\n\"#.\",\n\".#\"};\n",
        );
        // hicolor custom art + a flat vendored-style pack.
        write(
            "icons/hicolor/index.theme",
            "[Icon Theme]\nName=Hicolor\nHidden=true\nDirectories=scalable/apps\n\n[scalable/apps]\nSize=48\nContext=Applications\nType=Scalable\nMaxSize=512\n",
        );
        write("icons/hicolor/scalable/apps/markhor-stickies.svg", svg);
        write("nxicons/FlatPack/firefox.svg", svg);

        let roots = IconRoots {
            bases: vec![base.join("icons")],
            flat_bases: vec![base.join("nxicons")],
            pixmaps: base.join("pixmaps"),
        };
        let c = IconCache::with_roots("Child", roots.clone());
        // context/size in the selected pack, largest first.
        let (p, o) = c.resolve_origin("terminal").expect("terminal resolves");
        assert_eq!(o, IconOrigin::Pack);
        assert!(p.ends_with("Child/apps/48/terminal.svg"), "{p:?}");
        // Inherits chain into Parent's size/context layout,
        // reached via the file-manager alternate.
        let (p, o) = c.resolve_origin("file-manager").expect("file-manager");
        assert_eq!(o, IconOrigin::Pack);
        assert!(p.ends_with("Parent/scalable/apps/system-file-manager.svg"), "{p:?}");
        // Preview generics through alternates.
        let (p, o) = c.resolve_origin("trash").expect("trash");
        assert_eq!(o, IconOrigin::Pack);
        assert!(p.ends_with("Child/places/64/user-trash.svg"), "{p:?}");
        // Symbolic-only: classified Symbolic, never Pack, and
        // the plain resolver does not return it as colour art.
        let (_, o) = c.resolve_origin("firefox").expect("firefox symbolic");
        assert_eq!(o, IconOrigin::Symbolic);
        assert!(c.resolve("firefox").is_none());
        assert!(c.resolve_symbolic("firefox").is_some());
        // XPM decodes through the chain.
        let (p, o) = c.resolve_origin("legacy-app").expect("xpm resolves");
        assert_eq!(o, IconOrigin::Pack);
        assert!(p.ends_with("legacy-app.xpm"), "{p:?}");
        assert!(c.resolve("legacy-app").is_some());
        // Custom hicolor art is Custom, not Pack (Sticky Notes rule).
        let (_, o) = c.app_icon_origin("markhor-stickies").expect("stickies");
        assert_eq!(o, IconOrigin::Custom);
        // Flat vendored layout still wins for a flat pack.
        let flat = IconCache::with_roots("FlatPack", roots);
        let (p, o) = flat.resolve_origin("firefox").expect("flat firefox");
        assert_eq!(o, IconOrigin::Pack);
        assert!(p.ends_with("nxicons/FlatPack/firefox.svg"), "{p:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn icon_alternates_cover_preview_and_humanity_misses() {
        assert_eq!(IconCache::icon_alternates("trash"), &["user-trash"]);
        assert_eq!(IconCache::icon_alternates("firefox"), &["web-browser"]);
        assert!(IconCache::icon_alternates("softwarecenter")
            .contains(&"system-software-install"));
        assert!(IconCache::icon_alternates("gnome-maps")
            .contains(&"applications-geography"));
        assert!(IconCache::icon_alternates("accessories-podcast")
            .contains(&"applications-multimedia"));
        assert!(IconCache::icon_alternates("accessories-document-viewer")
            .contains(&"applications-viewers"));
        assert!(IconCache::icon_alternates("rhythmbox").contains(&"music-player"));
        assert!(IconCache::icon_alternates("image-viewer")
            .contains(&"applications-photography"));
        assert!(IconCache::icon_alternates("file-manager")
            .contains(&"system-file-manager"));
    }

    /// Live Calendar icon (owner 2026-12-18: Dock showed the
    /// pack's baked "26" on the 18th). Date maths first: the
    /// weekday must be right or the icon lies in a new way.
    #[test]
    fn calendar_icon_date_maths_and_midnight_recheck() {
        assert_eq!(calendar_weekday_abbrev(1970, 1, 1), "Thu");
        assert_eq!(calendar_weekday_abbrev(2000, 1, 1), "Sat");
        assert_eq!(calendar_weekday_abbrev(2024, 2, 29), "Thu");
        assert_eq!(calendar_weekday_abbrev(2026, 12, 18), "Fri");
        assert_eq!(calendar_weekday_abbrev(2026, 12, 31), "Thu");
        assert_eq!(calendar_weekday_abbrev(2027, 1, 1), "Fri");
        for date in [(1970, 1, 1), (2024, 2, 29), (2026, 12, 18), (2099, 12, 31)] {
            assert_eq!(
                calendar_civil_from_days(calendar_days_from_civil(date.0, date.1, date.2)),
                date
            );
        }
        // Proof hook: real dates only.
        assert_eq!(parse_calendar_icon_date("2026-12-18"), Some((2026, 12, 18)));
        assert_eq!(parse_calendar_icon_date("2024-02-29"), Some((2024, 2, 29)));
        for bad in ["2026-02-30", "2025-02-29", "2026-13-01", "2026-12-32", "18-12-2026", "x", ""] {
            assert_eq!(parse_calendar_icon_date(bad), None, "{bad}");
        }
        // Re-read just past midnight, never more than a minute
        // out (clock/TZ changes, DST), never per frame.
        assert_eq!(calendar_recheck_secs(23, 59, 59), 2);
        assert_eq!(calendar_recheck_secs(23, 59, 30), 31);
        assert_eq!(calendar_recheck_secs(23, 58, 0), 60);
        assert_eq!(calendar_recheck_secs(12, 0, 0), 60);
        assert_eq!(calendar_recheck_secs(0, 0, 0), 60);
        // Node version: date for Calendar however it arrives,
        // empty for everything else (no daily repaint storm).
        assert_eq!(dynamic_icon_version("markhor-calendar", "").len(), 10);
        assert_eq!(dynamic_icon_version("calendar", "").len(), 10);
        assert_eq!(dynamic_icon_version("org.gnome.Calendar", "").len(), 10);
        assert_eq!(dynamic_icon_version("some-cal", "Office;Calendar;").len(), 10);
        assert_eq!(dynamic_icon_version("firefox", "Network;WebBrowser;"), "");
        assert_eq!(dynamic_icon_version("markhor-clock", ""), "");
    }

    /// The painted tile really carries the date: two dates
    /// differ, the weekday is red ink in the top band, the day
    /// is dark ink below it, corners stay transparent, and a
    /// one-digit day is not stretched to two-digit width.
    #[test]
    fn calendar_icon_paints_the_real_date() {
        let paint = |date: (i32, u32, u32), px: i32| -> Vec<u8> {
            let mut s = new_surface(px, px);
            {
                let ctx = Context::new(&s).unwrap();
                paint_calendar_icon(&ctx, px as f64, date);
            }
            s.flush();
            let stride = s.stride() as usize;
            let data = s.data().unwrap();
            (0..px as usize)
                .flat_map(|y| data[y * stride..y * stride + px as usize * 4].to_vec())
                .collect()
        };
        // BGRA bytes.
        let count = |d: &[u8], px: i32, y0: i32, y1: i32, f: &dyn Fn(u8, u8, u8, u8) -> bool| {
            let mut n = 0;
            for y in y0..y1 {
                for x in 0..px {
                    let o = (y * px + x) as usize * 4;
                    if f(d[o + 2], d[o + 1], d[o], d[o + 3]) {
                        n += 1;
                    }
                }
            }
            n
        };
        let red = |r: u8, g: u8, b: u8, a: u8| a > 200 && r > 170 && (r as i32 - g as i32) > 80 && (r as i32 - b as i32) > 80;
        let dark = |r: u8, g: u8, b: u8, a: u8| a > 200 && r < 90 && g < 90 && b < 100;
        let fri18 = paint((2026, 12, 18), 96);
        let sat19 = paint((2026, 12, 19), 96);
        let tue1 = paint((2026, 12, 1), 96);
        assert_ne!(fri18, sat19, "adjacent dates must not paint alike");
        assert_ne!(fri18, tue1);
        assert!(count(&fri18, 96, 0, 36, &red) > 60, "red weekday ink");
        assert_eq!(count(&fri18, 96, 44, 96, &red), 0, "no red in the day band");
        assert!(count(&fri18, 96, 36, 84, &dark) > 200, "dark day number");
        assert_eq!(fri18[3], 0, "corner transparent");
        // One digit carries less ink than two at the same height.
        assert!(count(&tue1, 96, 36, 84, &dark) < count(&fri18, 96, 36, 84, &dark));
        // Dock / search sizes still paint both lines.
        for px in [34, 48, 60] {
            let d = paint((2026, 12, 18), px);
            assert!(count(&d, px, 0, px * 2 / 5, &red) > 0, "weekday at {px}px");
            assert!(count(&d, px, px / 3, px, &dark) > 0, "day at {px}px");
        }
    }

    /// Pack policy: bundled mac packs and a pack with no
    /// calendar draw live; an explicitly chosen third-party
    /// pack that ships one keeps its art (v0.0.212).
    #[test]
    fn calendar_icon_pack_policy() {
        let base = std::env::temp_dir().join(format!("markhor-calicon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='48'><rect width='48' height='48' fill='#3366cc'/></svg>";
        for rel in ["nxicons/ThirdParty/calendar.svg", "nxicons/NoCalendar/firefox.svg"] {
            let p = base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, svg).unwrap();
        }
        let roots = IconRoots {
            bases: vec![base.join("icons")],
            flat_bases: vec![base.join("nxicons")],
            pixmaps: base.join("pixmaps"),
        };
        let mut third = IconCache::with_roots("ThirdParty", roots.clone());
        assert!(!third.wants_dynamic_calendar("markhor-calendar"));
        assert!(!third.wants_dynamic_calendar("firefox"));
        let mut none = IconCache::with_roots("NoCalendar", roots.clone());
        assert!(none.wants_dynamic_calendar("markhor-calendar"));
        assert!(none.wants_dynamic_calendar("calendar"));
        for bundled in ["WhiteSur", "WhiteSur-dark", "MacTahoe"] {
            let mut c = IconCache::with_roots(bundled, roots.clone());
            assert!(c.wants_dynamic_calendar("markhor-calendar"), "{bundled}");
        }
        // Switching packs re-decides.
        third.set_theme("WhiteSur");
        assert!(third.wants_dynamic_calendar("markhor-calendar"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
