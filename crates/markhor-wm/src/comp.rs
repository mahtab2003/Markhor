// SPDX-License-Identifier: GPL-3.0-or-later
//! Compositor for markhor-wm (Phase 2): Composite-redirects every root child,
//! damage-tracks every window, and paints the overlay by compositing each
//! viewable window's pixmap in stacking (tree) order with per-depth
//! XRender formats over the desktop background.
//!
//! Phase 2 paints the full overlay whenever any damage arrives (coalesced
//! by the WM event loop). v0.0.5 refines this to damage-region painting
//! with a fresh root pixmap per paint (see scripts/comp-repaint-proof.sh).
//! v0.0.151: paint() composites into an offscreen back buffer and
//! presents the damage region to the overlay with a single SRC
//! composite per rect — the visible overlay never shows the
//! bg-first erase-then-paint intermediates (shadow-only / bare
//! wallpaper frames) that strobed on every movement.

use std::collections::HashMap;
use x11rb::connection::Connection;
use x11rb::protocol::composite::{self, Redirect};
use x11rb::protocol::damage::{self, ReportLevel};
use x11rb::protocol::render::{self, PictOp};
use x11rb::protocol::xfixes::{self, Region};
use x11rb::protocol::xproto::*;

use markhor_x11::Conn;

/// r300fix: bg cache key equality incl. content
/// generation (same picture XID + bumped generation
/// must miss - the one-wallpaper-behind regression).
pub fn bg_cache_hit(
    cached: (u16, u16, u32, Option<render::Picture>, u64),
    want: (u16, u16, u32, Option<render::Picture>, u64),
) -> bool {
    cached == want
}

pub struct Compositor {
    pub overlay: Window,
    overlay_picture: render::Picture,
    damages: HashMap<Window, damage::Damage>,
    damage_owner: HashMap<damage::Damage, Window>,
    /// Damage objects that reported since the last paint; their
    /// regions are extracted (DamageSubtract with a parts region)
    /// during the next paint and become the repaint clip (v0.0.5).
    pending: Vec<damage::Damage>,
    /// Windows whose current bounding box must be repainted at the
    /// next paint even without damage (configure/move events).
    pending_windows: Vec<Window>,
    /// v0.0.53: explicit repaint rects (root coords) for areas a
    /// window VACATED (unmap/destroy/move-shrink). note_window
    /// alone cannot cover these: paint() looks the window up in
    /// the viewable tree, so a closed/unmapped window produced
    /// NO repaint rect and its last frame — shadow margin
    /// included — stayed in the overlay as a stale partial
    /// render until an unrelated full paint.
    pending_rects: Vec<Rectangle>,
    /// Last painted geometry per window (v0.0.53): a move/resize
    /// vacates the old box; paint() diffs against this and
    /// repaints the union, shadow margin included.
    last_geom: HashMap<Window, (i32, i32, u16, u16)>,
    /// When true, the next paint is a full repaint (start, desktop
    /// switch, Mission Deck, theme change).
    full: bool,
    pixmaps: HashMap<Window, (Pixmap, render::Picture, u16, u16, u8)>,
    /// Windows whose pixmap has been named at least once. paint()
    /// re-names every composited window's pixmap on every paint (the
    /// v0.0.3 Xvfb staleness fix), so a re-naming is routine — only
    /// the FIRST naming of a window counts as "fresh" for the frame
    /// redraw / settle logic in the WM. Without this distinction
    /// every damage paint re-named the frame too, re-armed the settle
    /// window and forced a full-screen follow-up paint, so the last
    /// paint after typing was almost always the full screen and the
    /// damage-region path never showed in _MARKHOR_LAST_PAINT_AREA.
    named: std::collections::HashSet<Window>,
    /// Screen-sized wallpaper picture owned by the WM.  The compositor
    /// only borrows it while painting.
    background_picture: Option<render::Picture>,
    /// v0.0.36: cached background pixmap+picture, keyed by
    /// (w, h, bg_pixel, background_picture). The old fresh_bg()
    /// allocated a screen-sized pixmap and copied the whole
    /// wallpaper into it on EVERY paint (every animation frame
    /// comp-on); the wallpaper only changes on theme/resize, so
    /// the copy is done once per key. This is our OWN pixmap,
    /// never the root pixmap (the v0.0.5 black-screen lesson).
    bg_cache: Option<(u16, u16, u32, Option<render::Picture>, u64, Pixmap, render::Picture)>,
    /// r300fix: background CONTENT generation. The
    /// wallpaper crossfade presents each mix into the
    /// SAME pixmap/picture XID, so XID identity is not
    /// content identity: the cache copied the tick-0
    /// mix (~100% old wallpaper) and served it forever
    /// - desktop permanently one wallpaper behind
    /// (owner item 6). Bump on every content change.
    bg_generation: u64,
    /// v0.0.151 back buffer: screen-sized depth-24 pixmap +
    /// picture the scene composites into before the damage
    /// region is presented to the overlay in one SRC per rect.
    /// Recreated only on screen-size change; the clip region
    /// is fully repainted (bg SRC first) on every paint, so
    /// stale pixels outside the clip are never presented.
    back: Option<(u16, u16, Pixmap, render::Picture)>,
    pub damage_count: u64,
    pub dirty: bool,
    /// Drop shadows for framed windows (v0.0.9): the WM fills
    /// `shadow_for` with its frame windows (maximised/fullscreen
    /// excluded) and the token parameters before each paint; the
    /// shadow itself is the same blurred silhouette markhor_render draws
    /// for menus/Dock, cached per (size, radius, alpha, corner).
    pub shadow_for: std::collections::HashSet<Window>,
    pub shadow_radius: i32,
    pub shadow_alpha: f64,
    pub shadow_offset_y: i32,
    pub shadow_corner: f64,
    shadow_cache: HashMap<(u16, u16, i32, i32, i32), (Pixmap, render::Picture)>, // +corner (R116)
    /// Item L: rounded-corner alpha masks. `round_full` holds
    /// frame windows (all four corners rounded); `round_bottom`
    /// holds their client windows (bottom corners only — the top
    /// corners are interior, against the titlebar). Without the
    /// mask, the compositor pasted the windows' square pixmaps
    /// over the rounded frame silhouette and the corners showed
    /// the client's opaque (often black) corner pixels.
    pub round_full: std::collections::HashSet<Window>,
    pub round_bottom: std::collections::HashSet<Window>,
    pub corner_radius: i32,
    mask_cache: HashMap<(u16, u16, bool), (Pixmap, render::Picture)>,
    /// v0.0.18 (D1): cached BOUNDING-shape rectangles per
    /// window (None = unshaped/full rectangle, no clip).
    /// Keyed with the window size; invalidated by the WM on
    /// Configure/Unmap/Destroy (shape changes ride along
    /// with configures in this shell: Dock resize/hide,
    /// frame corner shapes, grips).
    shape_cache: HashMap<Window, (u16, u16, Option<(Pixmap, render::Picture)>)>,
}

type Damage = damage::Damage;

/// Exact union area of a set of rectangles (coordinate compression).
/// Rects routinely overlap — a child's damage is reported on its
/// frame parent too, and window boxes contain the damage rects — so
/// summing them over-counts; the union is the area actually painted.
fn union_area(rects: &[Rectangle]) -> u64 {
    if rects.is_empty() {
        return 0;
    }
    let mut xs: Vec<i32> = Vec::new();
    let mut ys: Vec<i32> = Vec::new();
    for r in rects {
        xs.push(r.x as i32);
        xs.push(r.x as i32 + r.width as i32);
        ys.push(r.y as i32);
        ys.push(r.y as i32 + r.height as i32);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let mut area: u64 = 0;
    for xi in 0..xs.len() - 1 {
        for yi in 0..ys.len() - 1 {
            let (x0, x1) = (xs[xi], xs[xi + 1]);
            let (y0, y1) = (ys[yi], ys[yi + 1]);
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let covered = rects.iter().any(|r| {
                let (rx0, ry0) = (r.x as i32, r.y as i32);
                let (rx1, ry1) = (rx0 + r.width as i32, ry0 + r.height as i32);
                rx0 <= x0 && x1 <= rx1 && ry0 <= y0 && y1 <= ry1
            });
            if covered {
                area += (x1 - x0) as u64 * (y1 - y0) as u64;
            }
        }
    }
    area
}

impl Compositor {
    pub fn init(conn: &Conn, screen: usize, root: Window) -> Option<Compositor> {
        // Extension handshake: damage + xfixes + composite must all exist.
        let damage_q = damage::query_version(conn, 1, 1).ok()?.reply().ok()?;
        let _ = xfixes::query_version(conn, 4, 0).ok()?.reply().ok()?;
        let _ = render::query_version(conn, 0, 11).ok()?.reply().ok()?;
        let _ = damage_q;
        composite::redirect_subwindows(conn, root, Redirect::MANUAL).ok()?;
        let overlay = composite::get_overlay_window(conn, root)
            .ok()?
            .reply()
            .ok()?
            .overlay_win;
        // The overlay covers the whole screen; without an empty INPUT
        // shape it swallows every pointer event (clicks were reported
        // to the WM as root presses with child=overlay and never
        // reached any application). NOTE: region None would REMOVE
        // the shape (restoring the full input area) — an explicit
        // empty region is required for pass-through.
        if let Ok(empty) = conn.generate_id() {
            let _ = xfixes::create_region(conn, empty, &[]);
            let _ = xfixes::set_window_shape_region(
                conn,
                overlay,
                x11rb::protocol::shape::SK::INPUT,
                0,
                0,
                empty,
            );
        }
        let format = markhor_x11::find_pict_format(conn, 24, false)?;
        let overlay_picture = conn.generate_id().ok()?;
        render::create_picture(conn, overlay_picture, overlay, format, &render::CreatePictureAux::new()).ok()?;
        let _ = screen;
        markhor_core::log("markhor-wm", &format!("COMPOSITOR_ON overlay={}", overlay));
        Some(Compositor {
            overlay,
            overlay_picture,
            damages: HashMap::new(),
            damage_owner: HashMap::new(),
            pending: Vec::new(),
            pending_windows: Vec::new(),
            pending_rects: Vec::new(),
            last_geom: HashMap::new(),
            full: true,
            pixmaps: HashMap::new(),
            named: std::collections::HashSet::new(),
            background_picture: None,
            bg_cache: None,
            bg_generation: 0,
            back: None,
            shadow_for: std::collections::HashSet::new(),
            // R116: token defaults, not the old preset —
            // any paint before the WM syncs metrics must
            // not resurrect the big black box (28/0.38/10).
            shadow_radius: 14,
            shadow_alpha: 0.18,
            shadow_offset_y: 4,
            shadow_corner: 10.0,
            shadow_cache: HashMap::new(),
            round_full: std::collections::HashSet::new(),
            round_bottom: std::collections::HashSet::new(),
            corner_radius: 10,
            mask_cache: HashMap::new(),
            shape_cache: HashMap::new(),
            damage_count: 0,
            dirty: true,
        })
    }

    pub fn track(&mut self, conn: &Conn, win: Window) {
        if win == self.overlay || self.damages.contains_key(&win) {
            return;
        }
        if let Ok(d) = conn.generate_id() {
            if damage::create(conn, d, win, ReportLevel::NON_EMPTY).is_ok() {
                self.damages.insert(win, d);
                self.damage_owner.insert(d, win);
            }
        }
    }

    pub fn untrack(&mut self, conn: &Conn, win: Window) {
        if let Some(d) = self.damages.remove(&win) {
            let _ = damage::destroy(conn, d);
            self.damage_owner.remove(&d);
            self.pending.retain(|p| *p != d);
        }
        self.named.remove(&win);
        self.invalidate(conn, win);
    }

    /// Record a DamageNotify for region extraction at the next paint.
    pub fn note_damage(&mut self, d: damage::Damage) {
        if !self.pending.contains(&d) {
            self.pending.push(d);
        }
    }

    /// Repaint an explicit root-coords rect at the next paint
    /// (vacated area of an unmapped/destroyed/moved window),
    /// grown by the shadow reach so the semi-transparent shadow
    /// area repaints from what is beneath, not stale pixels.
    pub fn note_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let pad = self.shadow_radius * 2 + self.shadow_offset_y.abs();
        let x0 = (x - pad).max(0);
        let y0 = (y - pad).max(0);
        self.pending_rects.push(Rectangle {
            x: x0 as i16,
            y: y0 as i16,
            width: (w + 2 * pad).max(0) as u16,
            height: (h + 2 * pad).max(0) as u16,
        });
        self.dirty = true;
    }

    /// Repaint this window's whole bounding box at the next paint.
    pub fn note_window(&mut self, win: Window) {
        if !self.pending_windows.contains(&win) {
            self.pending_windows.push(win);
        }
        self.dirty = true;
    }

    pub fn set_background_picture(&mut self, picture: Option<render::Picture>) {
        self.background_picture = picture;
        self.bg_generation = self.bg_generation.wrapping_add(1);
        self.request_full();
    }

    /// Wallpaper pixmap content changed under the same
    /// picture XID (crossfade tick): invalidate the
    /// cached background copy.
    pub fn note_background_content_changed(&mut self) {
        self.bg_generation = self.bg_generation.wrapping_add(1);
        self.request_full();
    }

    /// Ask for a full repaint at the next paint.
    pub fn request_full(&mut self) {
        self.full = true;
        self.dirty = true;
    }

    /// Drop the cached bounding shape for a window (WM calls
    /// this on Configure/Unmap/Destroy).
    pub fn invalidate_shape(&mut self, conn: &Conn, win: Window) {
        if let Some((_, _, Some((pix, pic)))) = self.shape_cache.remove(&win) {
            let _ = render::free_picture(conn, pic);
            let _ = conn.free_pixmap(pix);
        }
    }

    /// Alpha mask picture of a window's BOUNDING shape, or
    /// None when unshaped (full rectangle). Cached; see
    /// shape_cache. A mask picture is used because both
    /// XFixes set_picture_clip_region and Render
    /// set_picture_clip_rectangles on the SOURCE picture are
    /// silently ineffective on this server (verified: a
    /// 10x10 source clip still painted the whole Dock),
    /// while composite masks (item L corner masks) work.
    fn shape_mask(&mut self, conn: &Conn, root: Window, win: Window, w: u16, h: u16) -> Option<render::Picture> {
        if let Some((cw, ch, mask)) = self.shape_cache.get(&win) {
            if *cw == w && *ch == h {
                return mask.map(|(_, pic)| pic);
            }
        }
        self.invalidate_shape(conn, win);
        let rects = x11rb::protocol::shape::get_rectangles(
            conn,
            win,
            x11rb::protocol::shape::SK::BOUNDING,
        )
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.rectangles)
        .filter(|rs| {
            !(rs.len() == 1
                && rs[0].x == 0
                && rs[0].y == 0
                && rs[0].width == w
                && rs[0].height == h)
        });
        let mask = rects.and_then(|rs| {
            // v0.0.58: the mask is axis-aligned white rectangles
            // on transparent — fill it server-side with a GC
            // instead of PutImage-ing the whole surface. A
            // shaped window that resizes (Dock magnification /
            // hide) regenerated this mask at every size, and
            // the full-surface present was charged to the
            // interaction for pixels the server can fill
            // itself. Exact same pixels: opaque white inside
            // the shape rects, transparent (0) outside.
            let pix = conn.generate_id().ok()?;
            conn.create_pixmap(32, pix, root, w, h).ok()?;
            let gc = conn.generate_id().ok()?;
            conn.create_gc(gc, pix, &CreateGCAux::new().foreground(0)).ok()?;
            let _ = conn.poly_fill_rectangle(
                pix,
                gc,
                &[Rectangle { x: 0, y: 0, width: w, height: h }],
            );
            let _ = conn.change_gc(gc, &ChangeGCAux::new().foreground(0xffff_ffff));
            let _ = conn.poly_fill_rectangle(pix, gc, &rs);
            let _ = conn.free_gc(gc);
            let format = markhor_x11::find_pict_format(conn, 32, true)?;
            let pic = conn.generate_id().ok()?;
            render::create_picture(conn, pic, pix, format, &render::CreatePictureAux::new()).ok()?;
            Some((pix, pic))
        });
        self.shape_cache.insert(win, (w, h, mask));
        mask.map(|(_, pic)| pic)
    }

    pub fn invalidate(&mut self, conn: &Conn, win: Window) {
        if let Some((pix, pic, _, _, _)) = self.pixmaps.remove(&win) {
            let _ = render::free_picture(conn, pic);
            let _ = conn.free_pixmap(pix);
        }
    }

    /// Returns (picture, named_for_the_first_time). A cached picture
    /// returns false; so does a routine re-naming after the paint
    /// loop's per-paint invalidate — only the first naming of a
    /// window ever returns true (see `named`).
    fn picture_for(
        &mut self,
        conn: &Conn,
        win: Window,
        w: u16,
        h: u16,
        depth: u8,
    ) -> Option<(render::Picture, bool)> {
        if let Some((_, pic, cw, ch, cd)) = self.pixmaps.get(&win) {
            if *cw == w && *ch == h && *cd == depth {
                return Some((*pic, false));
            }
            self.invalidate(conn, win);
        }
        let pix = conn.generate_id().ok()?;
        if let Err(e) = composite::name_window_pixmap(conn, win, pix) {
            if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                markhor_core::log("markhor-wm", &format!("PIC name_pixmap send err win={:#x}: {:?}", win, e));
            }
            return None;
        }
        // name_window_pixmap is a void request: its X error (e.g.
        // BadPixmap when the window has no backing pixmap yet) arrives
        // asynchronously and the create_picture below then fails. Check
        // the pixmap geometry synchronously to detect that case.
        if conn.get_geometry(pix).ok().and_then(|c| c.reply().ok()).is_none() {
            if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                markhor_core::log("markhor-wm", &format!("PIC name_pixmap bad win={:#x} depth={}", win, depth));
            }
            return None;
        }
        let format = markhor_x11::find_pict_format(conn, depth, depth == 32)?;
        let picture = conn.generate_id().ok()?;
        render::create_picture(conn, picture, pix, format, &render::CreatePictureAux::new()).ok()?;
        self.pixmaps.insert(win, (pix, picture, w, h, depth));
        let is_first = self.named.insert(win);
        Some((picture, is_first))
    }

    /// Background picture for this paint, cached (v0.0.36):
    /// screen-sized pixmap with the wallpaper copied in, rebuilt
    /// only when size/pixel/wallpaper picture changes.
    fn cached_bg(&mut self, conn: &Conn, root: Window, w: u16, h: u16, pixel: u32) -> Option<render::Picture> {
        if let Some((cw, ch, cp, cwp, cgen, _, pic)) = self.bg_cache {
            if bg_cache_hit((cw, ch, cp, cwp, cgen),
                (w, h, pixel, self.background_picture, self.bg_generation)) {
                return Some(pic);
            }
            if let Some((_, _, _, _, _, old_pix, old_pic)) = self.bg_cache.take() {
                let _ = render::free_picture(conn, old_pic);
                let _ = conn.free_pixmap(old_pix);
            }
        }
        let pix = conn.generate_id().ok()?;
        conn.create_pixmap(24, pix, root, w, h).ok()?;
        let format = markhor_x11::find_pict_format(conn, 24, false)?;
        let pic = conn.generate_id().ok()?;
        render::create_picture(conn, pic, pix, format, &render::CreatePictureAux::new()).ok()?;
        if let Some(wallpaper) = self.background_picture {
            let _ = render::composite(conn, PictOp::SRC, wallpaper, 0u32, pic, 0, 0, 0, 0, 0, 0, w, h);
        } else if let Ok(gc) = conn.generate_id() {
            let _ = conn.create_gc(gc, pix, &CreateGCAux::new().foreground(pixel));
            let _ = conn.poly_fill_rectangle(pix, gc, &[Rectangle { x: 0, y: 0, width: w, height: h }]);
            let _ = conn.free_gc(gc);
        }
        self.bg_cache = Some((w, h, pixel, self.background_picture, self.bg_generation, pix, pic));
        Some(pic)
    }

    /// Blurred drop-shadow picture for a window of (w, h), cached
    /// per (size, radius, alpha): silhouette → shared blur → alpha
    /// baked in → depth-32 pixmap. Same construction as
    /// markhor_render::draw_shadow so window shadows match menu/Dock
    /// shadows exactly (one shadow language for the shell, v0.0.9).
    ///
    /// v0.0.58: only the blur's downscaled intermediate is
    /// presented, and the XRender picture transform + bilinear
    /// filter do the upscale server-side at composite time.
    /// blur_surface() is literally downscale-by-radius then
    /// bilinear upscale, so the old path presented a full
    /// (w+4r)x(h+4r) surface (~0.98 Mpx for a 1100x700 window)
    /// whose information content is the (sw/r)x(sh/r)
    /// intermediate (~1.2 kpx) — and a resize drag misses this
    /// cache at EVERY step, so the shadow alone cost tens of
    /// presented Mpx per drag (the comp-on window-resize
    /// presented-Mpx variance: how many steps the drag
    /// processed decided the total). The composite call still
    /// names the full destination size; the transform maps it
    /// onto the small pixmap. Sampling-convention differences
    /// vs cairo's upscale are sub-pixel on a gradient this
    /// soft; the v058 proof samples the shadow band.
    fn shadow_picture(&mut self, conn: &Conn, root: Window, w: u16, h: u16) -> Option<render::Picture> {
        // R116: corner in key — a window_radius theme
        // change served the stale-corner silhouette.
        let key = (w, h, self.shadow_radius, (self.shadow_alpha * 100.0) as i32,
                   (self.shadow_corner * 10.0) as i32);
        if let Some((_, pic)) = self.shadow_cache.get(&key) {
            return Some(*pic);
        }
        if self.shadow_cache.len() > 24 {
            for (_, (pix, pic)) in self.shadow_cache.drain() {
                let _ = render::free_picture(conn, pic);
                let _ = conn.free_pixmap(pix);
            }
        }
        let radius = self.shadow_radius.max(1);
        let pad = radius * 2;
        let sw = w as i32 + pad * 2;
        let sh = h as i32 + pad * 2;
        if sw <= 0 || sh <= 0 || sw > 8192 || sh > 8192 {
            return None;
        }
        let sil = markhor_render::new_surface(sw, sh);
        {
            let ctx = cairo::Context::new(&sil).unwrap();
            markhor_render::fill_rounded(&ctx, pad as f64, pad as f64, w as f64, h as f64, self.shadow_corner, markhor_theme::Rgba(0.0, 0.0, 0.0, 1.0));
        }
        sil.flush();
        // r300fix batch3: real gaussian blur of the
        // silhouette (the downscale-by-radius intermediate
        // was the black-band/square-corner shadow), THEN
        // downscale the blurred result 4x for the presented
        // intermediate — the profile is already smooth, so
        // the transform upscale stays faithful while the
        // presented pixmap stays small. Alpha baked in.
        let blurred = markhor_render::blur_surface_gauss(&sil, radius);
        let dw = (sw / 4).max(1);
        let dh = (sh / 4).max(1);
        let mut fin = markhor_render::new_surface(dw, dh);
        {
            let ctx = cairo::Context::new(&fin).unwrap();
            ctx.scale(dw as f64 / sw as f64, dh as f64 / sh as f64);
            let pat = cairo::SurfacePattern::create(&blurred);
            pat.set_filter(cairo::Filter::Bilinear);
            let _ = ctx.set_source(&pat);
            let _ = ctx.paint_with_alpha(self.shadow_alpha.clamp(0.0, 1.0));
        }
        fin.flush();
        let pix = conn.generate_id().ok()?;
        conn.create_pixmap(32, pix, root, dw as u16, dh as u16).ok()?;
        markhor_render::present(conn, pix, &mut fin, 0, 0);
        let format = markhor_x11::find_pict_format(conn, 32, true)?;
        let pic = conn.generate_id().ok()?;
        render::create_picture(conn, pic, pix, format, &render::CreatePictureAux::new()).ok()?;
        // Destination (full shadow size) -> source (small
        // pixmap) mapping, 16.16 fixed point.
        let fx = ((dw as f64 / sw as f64) * 65536.0).round() as i32;
        let fy = ((dh as f64 / sh as f64) * 65536.0).round() as i32;
        let _ = render::set_picture_transform(
            conn,
            pic,
            render::Transform {
                matrix11: fx,
                matrix12: 0,
                matrix13: 0,
                matrix21: 0,
                matrix22: fy,
                matrix23: 0,
                matrix31: 0,
                matrix32: 0,
                matrix33: 65536,
            },
        );
        let _ = render::set_picture_filter(conn, pic, b"bilinear", &[]);
        self.shadow_cache.insert(key, (pix, pic));
        Some(pic)
    }

    /// Rounded-corner alpha mask for a window of (w, h): white
    /// inside the silhouette, transparent outside; cached per
    /// (size, full-vs-bottom). `full` rounds all four corners;
    /// otherwise only the bottom pair (client windows).
    fn mask_picture(&mut self, conn: &Conn, root: Window, w: u16, h: u16, full: bool) -> Option<render::Picture> {
        let key = (w, h, full);
        if let Some((_, pic)) = self.mask_cache.get(&key) {
            return Some(*pic);
        }
        if self.mask_cache.len() > 24 {
            for (_, (pix, pic)) in self.mask_cache.drain() {
                let _ = render::free_picture(conn, pic);
                let _ = conn.free_pixmap(pix);
            }
        }
        let (wi, hi) = (w as i32, h as i32);
        let r = (self.corner_radius as f64).min(w as f64 / 2.0).min(h as f64 / 2.0).max(0.0);
        let pix = conn.generate_id().ok()?;
        conn.create_pixmap(32, pix, root, w, h).ok()?;
        // Opaque white server-side; only the corner squares
        // carry alpha. 2026-12-19: the corner squares are
        // rendered in ONE small (4r x r) surface — the old code
        // Cairo-filled a whole window-sized surface per cache
        // miss, and an animation/resize misses every step.
        let gc = conn.generate_id().ok()?;
        conn.create_gc(gc, pix, &CreateGCAux::new().foreground(0xffff_ffff)).ok()?;
        let _ = conn.poly_fill_rectangle(pix, gc, &[Rectangle { x: 0, y: 0, width: w, height: h }]);
        let _ = conn.free_gc(gc);
        let cs = (r.ceil() as i32).clamp(0, wi.min(hi));
        if cs > 0 {
            // (dst x, dst y) of each rounded corner square.
            let mut corners: Vec<(i32, i32)> = vec![(0, hi - cs), (wi - cs, hi - cs)];
            if full { corners.push((0, 0)); corners.push((wi - cs, 0)); }
            let mut surf = markhor_render::new_surface(cs * corners.len() as i32, cs);
            {
                let ctx = cairo::Context::new(&surf).unwrap();
                ctx.set_source_rgba(1.0, 1.0, 1.0, 1.0);
                for (i, (cx, cy)) in corners.iter().enumerate() {
                    ctx.save().unwrap();
                    ctx.translate(i as f64 * cs as f64 - *cx as f64, -*cy as f64);
                    ctx.rectangle(*cx as f64, *cy as f64, cs as f64, cs as f64);
                    let _ = ctx.clip();
                    if full {
                        markhor_render::rounded_rect(&ctx, 0.0, 0.0, w as f64, h as f64, r);
                    } else {
                        let (w, h) = (w as f64, h as f64);
                        ctx.move_to(0.0, 0.0);
                        ctx.line_to(w, 0.0);
                        ctx.line_to(w, h - r);
                        ctx.arc(w - r, h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
                        ctx.line_to(r, h);
                        ctx.arc(r, h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
                        ctx.close_path();
                    }
                    let _ = ctx.fill();
                    ctx.restore().unwrap();
                }
            }
            surf.flush();
            for (i, (cx, cy)) in corners.iter().enumerate() {
                markhor_render::present_region(
                    conn, pix, &mut surf, *cx as i16, *cy as i16, i as i32 * cs, 0, cs, cs,
                );
            }
        }
        let format = markhor_x11::find_pict_format(conn, 32, true)?;
        let pic = conn.generate_id().ok()?;
        render::create_picture(conn, pic, pix, format, &render::CreatePictureAux::new()).ok()?;
        self.mask_cache.insert(key, (pix, pic));
        Some(pic)
    }

    /// The back-buffer picture for this paint (v0.0.151),
    /// cached per screen size. None only if the server refuses
    /// the pixmap/picture — paint() then falls back to the
    /// overlay directly rather than not painting at all.
    fn back_picture(&mut self, conn: &Conn, root: Window, w: u16, h: u16) -> Option<render::Picture> {
        if let Some((cw, ch, _, pic)) = self.back {
            if cw == w && ch == h {
                return Some(pic);
            }
            if let Some((_, _, old_pix, old_pic)) = self.back.take() {
                let _ = render::free_picture(conn, old_pic);
                let _ = conn.free_pixmap(old_pix);
            }
        }
        let pix = conn.generate_id().ok()?;
        conn.create_pixmap(24, pix, root, w, h).ok()?;
        let format = markhor_x11::find_pict_format(conn, 24, false)?;
        let pic = conn.generate_id().ok()?;
        render::create_picture(conn, pic, pix, format, &render::CreatePictureAux::new()).ok()?;
        self.back = Some((w, h, pix, pic));
        Some(pic)
    }

    /// Paint the overlay. v0.0.5: damage-REGION painting — the
    /// damaged areas reported since the last paint are extracted with
    /// DamageSubtract (parts region) + XFixes FetchRegion, translated
    /// to root coordinates, and used as the overlay picture's clip
    /// rectangles; only windows intersecting the clip are re-composited
    /// (their pixmaps are still re-named every time — see picture_for
    /// history). A fresh background pixmap is created per paint.
    /// Full repaints happen on request_full(). Returns (fresh windows
    /// — windows whose pixmap was named for the FIRST time in this
    /// paint, for the WM's frame redraw / settle logic — and the
    /// painted area in pixels, as the UNION of the repaint rects).
    /// The union matters: a child and its frame parent both report
    /// the same damaged screen region (XDamage reports a child's
    /// redraw on the parent too), and pending window boxes contain
    /// the damage rects — summing the rects double-counts the overlap
    /// (a typing paint measured 734,632 px for one 802x458 region
    /// reported twice; the union is 367,316).
    pub fn paint(&mut self, conn: &Conn, root: Window, screen_w: u16, screen_h: u16, bg_pixel: u32) -> (Vec<Window>, u64) {
        let mut order: Vec<(Window, i32, i32, u16, u16, u8)> = Vec::new();
        collect_tree(conn, root, 0, 0, self.overlay, &mut order);
        let positions: std::collections::HashMap<Window, (i32, i32)> =
            order.iter().map(|(w, x, y, _, _, _)| (*w, (*x, *y))).collect();
        // v0.0.53: vacated-area damage — any window that moved
        // or resized since the last paint, or vanished from the
        // viewable tree, repaints its OLD box (shadow-grown).
        if !self.full {
            let pad = self.shadow_radius * 2 + self.shadow_offset_y.abs();
            let mut vacated: Vec<Rectangle> = Vec::new();
            for (win, (ox, oy, ow, oh)) in &self.last_geom {
                let now = order.iter().find(|(w, _, _, _, _, _)| w == win);
                let changed = match now {
                    Some((_, x, y, w, h, _)) => (*x, *y, *w, *h) != (*ox, *oy, *ow, *oh),
                    None => true,
                };
                if changed {
                    let x0 = (*ox - pad).max(0);
                    let y0 = (*oy - pad).max(0);
                    vacated.push(Rectangle {
                        x: x0 as i16,
                        y: y0 as i16,
                        width: (*ow as i32 + 2 * pad).max(0) as u16,
                        height: (*oh as i32 + 2 * pad).max(0) as u16,
                    });
                }
            }
            self.pending_rects.extend(vacated);
        }
        self.last_geom = order.iter().map(|(w, x, y, ww, hh, _)| (*w, (*x, *y, *ww, *hh))).collect();

        // Determine the repaint rectangles (root coordinates).
        let mut rects: Vec<Rectangle> = Vec::new();
        if self.full {
            rects.push(Rectangle { x: 0, y: 0, width: screen_w, height: screen_h });
            // A full repaint satisfies every pending window box and
            // damage report: drop them here instead of letting them
            // inflate the first later region-scoped paint (they used
            // to sit unconsumed through the startup settle paints and
            // land on the first typing paint).
            self.pending.clear();
            self.pending_windows.clear();
            self.pending_rects.clear();
            // Clear damage objects BEFORE painting (v0.0.16):
            // content drawn during the paint re-accumulates and
            // is noted by its DamageNotify for the next paint,
            // instead of being erased by an end-of-paint sweep.
            let damages: Vec<Damage> = self.damages.values().copied().collect();
            for d in damages {
                let _ = damage::subtract(conn, d, 0u32 as Region, 0u32 as Region);
            }
        } else {
            rects.extend(std::mem::take(&mut self.pending_rects));
            let pw = std::mem::take(&mut self.pending_windows);
            for win in pw {
                if let Some((_, x, y, w, h, _)) = order.iter().find(|(ow, _, _, _, _, _)| *ow == win) {
                    // Geometry-driven repaint: a shadow-casting
                    // window's box grows by the shadow's reach so
                    // its shadow is repainted with it (v0.0.9).
                    // Content damage rects below stay tight — a
                    // shadow does not change when content does.
                    if self.shadow_for.contains(&win) {
                        let pad = self.shadow_radius * 2 + self.shadow_offset_y.abs();
                        let x0 = (*x - pad).max(0);
                        let y0 = (*y - pad).max(0);
                        let x1 = (*x + *w as i32 + pad).min(screen_w as i32);
                        let y1 = (*y + *h as i32 + pad).min(screen_h as i32);
                        rects.push(Rectangle {
                            x: x0 as i16,
                            y: y0 as i16,
                            width: (x1 - x0).max(0) as u16,
                            height: (y1 - y0).max(0) as u16,
                        });
                    } else {
                        rects.push(Rectangle { x: *x as i16, y: *y as i16, width: *w, height: *h });
                    }
                }
            }
            let pending = std::mem::take(&mut self.pending);
            for d in pending {
                let Some(owner) = self.damage_owner.get(&d).copied() else { continue };
                let Some((ox, oy)) = positions.get(&owner).copied() else { continue };
                // v0.0.18 (D1): XDamage reports are clipped by
                // the window's BOUNDING shape, so the overlay
                // area outside the shape (the Dock's popup
                // margin) never repaints from damage alone —
                // the startup backdrop slab painted there by an
                // early full paint survived every later
                // damage-scoped paint. A shaped window's damage
                // therefore repaints its whole bounding box.
                if let Some((_, _, _, ow, oh, _)) = order.iter().find(|(w2, _, _, _, _, _)| *w2 == owner) {
                    let (ow, oh) = (*ow, *oh);
                    if self.shape_mask(conn, root, owner, ow, oh).is_some() {
                        rects.push(Rectangle { x: ox as i16, y: oy as i16, width: ow, height: oh });
                    }
                }
                let Ok(region) = conn.generate_id() else { continue };
                if xfixes::create_region(conn, region, &[]).is_err() {
                    continue;
                }
                // Subtract with a parts region: the damage region is
                // copied into `region` and cleared on the damage object.
                let _ = damage::subtract(conn, d, 0u32 as Region, region);
                if let Ok(cookie) = xfixes::fetch_region(conn, region) {
                    if let Ok(reply) = cookie.reply() {
                        if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
                            markhor_core::log("markhor-wm", &format!("DMG owner={:#x} damage={} rects={}", owner, d, reply.rectangles.len()));
                        }
                        for r in reply.rectangles {
                            rects.push(Rectangle {
                                x: (r.x as i32 + ox) as i16,
                                y: (r.y as i32 + oy) as i16,
                                width: r.width,
                                height: r.height,
                            });
                        }
                    }
                }
                let _ = xfixes::destroy_region(conn, region);
            }
        }
        if rects.is_empty() {
            // Nothing to repaint; still clear any outstanding damage.
            let damages: Vec<Damage> = self.damages.values().copied().collect();
            for d in damages {
                let _ = damage::subtract(conn, d, 0u32 as Region, 0u32 as Region);
            }
            self.full = false;
            self.dirty = false;
            return (Vec::new(), 0);
        }
        let area: u64 = union_area(&rects);
        if std::env::var("MARKHOR_WM_DEBUG").is_ok() {
            let rs: Vec<String> = rects.iter().map(|r| format!("({},{},{}x{})", r.x, r.y, r.width, r.height)).collect();
            markhor_core::log("markhor-wm", &format!("PAINT area={} full={} rects={}", area, self.full, rs.join(" ")));
        }

        // v0.0.151: composite into the back buffer, NOT the
        // visible overlay. The old bg-first order (SRC
        // wallpaper, then shadows, then windows) erased the
        // scene on the overlay and rebuilt it request by
        // request; capture/RDP sampled the intermediates as
        // shadow-only / bare-wallpaper strobe frames (97
        // one-frame dropouts in the v0.0.141 video, all in
        // movement segments). The damage region reaches the
        // overlay in one SRC composite per rect at the end.
        let back_pic = self.back_picture(conn, root, screen_w, screen_h);
        let dest = back_pic.unwrap_or(self.overlay_picture);

        // Clip the destination picture to the repaint region,
        // clamped to the screen: damage rects routinely extend
        // past the edges (shadow-grown boxes, widgets at
        // y=-32), and a clip list containing negative
        // coordinates is rejected whole by this server,
        // leaving the previous (empty) clip in force — the
        // back buffer then composites nothing but the first
        // paint's wallpaper (proven in the v0.0.151 debug
        // session). Clamped rects are the same region on
        // screen; the present below uses them too.
        let clip_rects: Vec<Rectangle> = rects
            .iter()
            .filter_map(|r| {
                let x0 = (r.x as i32).clamp(0, screen_w as i32);
                let y0 = (r.y as i32).clamp(0, screen_h as i32);
                let x1 = (r.x as i32 + r.width as i32).clamp(0, screen_w as i32);
                let y1 = (r.y as i32 + r.height as i32).clamp(0, screen_h as i32);
                (x1 > x0 && y1 > y0).then(|| Rectangle {
                    x: x0 as i16,
                    y: y0 as i16,
                    width: (x1 - x0) as u16,
                    height: (y1 - y0) as u16,
                })
            })
            .collect();
        let _ = render::set_picture_clip_rectangles(conn, dest, 0, 0, &clip_rects);

        // Cached background picture (v0.0.36).
        if let Some(bg_pic) = self.cached_bg(conn, root, screen_w, screen_h, bg_pixel) {
            let _ = render::composite(
                conn,
                PictOp::SRC,
                bg_pic,
                0u32,
                dest,
                0,
                0,
                0,
                0,
                0,
                0,
                screen_w,
                screen_h,
            );
        }

        let mut fresh: Vec<Window> = Vec::new();
        for (win, x, y, w, h, depth) in order {
            if w == 0 || h == 0 {
                continue;
            }
            // Skip windows that do not intersect the repaint
            // region. v0.0.53: a shadow-casting window's box
            // grows by the shadow reach — damage confined to
            // the shadow-only area (underlying window changed
            // beneath the shadow) must still repaint the shadow
            // blend, or the old blend stays stale.
            let pad = if self.shadow_for.contains(&win) {
                self.shadow_radius * 2 + self.shadow_offset_y.abs()
            } else {
                0
            };
            let intersects = rects.iter().any(|r| {
                let (rx, ry) = (r.x as i32, r.y as i32);
                let (rw, rh) = (r.width as i32, r.height as i32);
                x - pad < rx + rw && rx < x + w as i32 + pad && y - pad < ry + rh && ry < y + h as i32 + pad
            });
            if !intersects {
                continue;
            }
            // Drop shadow under framed windows, painted before the
            // window itself (v0.0.9).
            if self.shadow_for.contains(&win) {
                if let Some(spic) = self.shadow_picture(conn, root, w, h) {
                    let pad = self.shadow_radius * 2;
                    let _ = render::composite(
                        conn,
                        PictOp::OVER,
                        spic,
                        0u32,
                        dest,
                        0,
                        0,
                        0,
                        0,
                        (x - pad) as i16,
                        (y - pad + self.shadow_offset_y) as i16,
                        (w as i32 + pad * 2) as u16,
                        (h as i32 + pad * 2) as u16,
                    );
                }
            }
            // 2026-12-19: cached picture, NOT re-named per paint.
            // The v0.0.3 staleness was pixmap replacement on
            // configure/reparent, and ConfigureNotify/Unmap/
            // Destroy all invalidate explicitly; picture_for
            // also re-names on any size/depth change. Re-naming
            // everything every frame cost a synchronous
            // GetGeometry round trip per window per frame —
            // on the owner's QEMU guest, the frame budget.
            if let Some((pic, is_first)) = self.picture_for(conn, win, w, h, depth) {
                if is_first {
                    fresh.push(win);
                }
                // Item L: framed windows composite through the
                // rounded-corner mask so the corner pixels of the
                // (opaque, square) client pixmap never reach the
                // desktop.
                let mask = if self.round_full.contains(&win) {
                    self.mask_picture(conn, root, w, h, true).unwrap_or(0)
                } else if self.round_bottom.contains(&win) {
                    self.mask_picture(conn, root, w, h, false).unwrap_or(0)
                } else {
                    0
                };
                // v0.0.18 (D1): mask the source by the window's
                // BOUNDING shape. The bare server clips both
                // display and drawing to the shape, so pixels
                // outside it can never be repainted by the
                // client — the Dock's margin outside its
                // bar+halo shape kept the opaque wallpaper
                // backdrop painted during the startup race
                // (before _MARKHOR_COMPOSITOR was published) forever,
                // and this compositor painting the full pixmap
                // showed it as a frosted slab around the Dock
                // whenever a window sat under it or the
                // wallpaper changed (dark switch). A real
                // compositor honours the shape; unshaped windows
                // get their full rectangle as the region, so
                // this is a no-op for them.
                // r300fix batch3 (owner: square/black shadow
                // sticking out behind rounded corners): for
                // framed windows the smooth rounded-corner
                // mask WINS over the bounding-shape mask.
                // The shape rects are a staircase
                // approximation of the corner; using them as
                // the composite mask left square steps (and
                // the shadow silhouette behind them) visible
                // at every corner. The frame's shape IS the
                // rounded rect, so the smooth mask is the
                // same region, anti-aliased. Non-frame shaped
                // windows (Dock, popups) keep the shape mask.
                let mask = if mask != 0 {
                    mask
                } else {
                    self.shape_mask(conn, root, win, w, h).unwrap_or(0)
                };
                let _ = render::composite(
                    conn,
                    PictOp::OVER,
                    pic,
                    mask,
                    dest,
                    0,
                    0,
                    0,
                    0,
                    x as i16,
                    y as i16,
                    w,
                    h,
                );
            }
        }
        // Reset the clip. Damage objects are NOT blanket-cleared
        // here (v0.0.16): the consumed pending damages were
        // already subtracted during region extraction above, and
        // clearing every damage object also erased damage that
        // arrived DURING this paint (a client mid-PutImage-strip
        // sequence) — that strip then never repainted, leaving
        // an exact 96-row black band across Files/Settings and
        // the Dock's stale light slab after a theme switch in
        // the v0.0.16 audit captures. Unconsumed damage stays
        // recorded; its DamageNotify notes it for the next paint.
        // Reset the destination clip to the full screen (an
        // empty rect list is an EMPTY clip on this server,
        // not "no clip" — see the clamp note above).
        let full_rect = [Rectangle { x: 0, y: 0, width: screen_w, height: screen_h }];
        let _ = render::set_picture_clip_rectangles(conn, dest, 0, 0, &full_rect);
        // Present: one SRC composite per damage rect from the
        // back buffer to the visible overlay (v0.0.151). The
        // overlay clip is reset to full-screen first so a
        // stale clip can never crop the present.
        if let Some(back) = back_pic {
            let _ = render::set_picture_clip_rectangles(conn, self.overlay_picture, 0, 0, &full_rect);
            for r in &clip_rects {
                if r.width == 0 || r.height == 0 {
                    continue;
                }
                let _ = render::composite(
                    conn,
                    PictOp::SRC,
                    back,
                    0u32,
                    self.overlay_picture,
                    r.x,
                    r.y,
                    0,
                    0,
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                );
            }
        }

        self.full = false;
        self.dirty = false;
        let _ = conn.flush();
        (fresh, area)
    }


}

fn collect_tree(
    conn: &Conn,
    parent: Window,
    ox: i32,
    oy: i32,
    overlay: Window,
    out: &mut Vec<(Window, i32, i32, u16, u16, u8)>,
) {
    let children = match conn.query_tree(parent).ok().and_then(|c| c.reply().ok()) {
        Some(r) => r.children,
        None => return,
    };
    // 2026-12-19: BATCHED. This ran a synchronous GetGeometry
    // AND GetWindowAttributes round trip per window, serially,
    // on every compositor paint — dozens of round trips before
    // a pixel moved. Send every request first, then read the
    // replies (one pipeline, same data, same order).
    let pending: Vec<_> = children.iter().filter(|c| **c != overlay).map(|c| {
        (*c, conn.get_geometry(*c), conn.get_window_attributes(*c))
    }).collect();
    for (child, geo, attrs) in pending {
        let (Ok(geo), Ok(attrs)) = (geo, attrs) else { continue };
        let (Ok(geo), Ok(attrs)) = (geo.reply(), attrs.reply()) else { continue };
        let ax = ox + geo.x as i32;
        let ay = oy + geo.y as i32;
        if attrs.map_state == MapState::VIEWABLE {
            out.push((child, ax, ay, geo.width, geo.height, geo.depth));
        }
        collect_tree(conn, child, ax, ay, overlay, out);
    }
}

#[cfg(test)]
mod tests {
    use super::bg_cache_hit;

    #[test]
    fn bg_cache_generation_bump_misses() {
        // r300fix regression: same picture XID, content
        // changed (crossfade tick) => must miss.
        let cached = (1920, 1080, 0, Some(42), 7);
        assert!(bg_cache_hit(cached, cached));
        assert!(!bg_cache_hit(cached, (1920, 1080, 0, Some(42), 8)));
        assert!(!bg_cache_hit(cached, (1920, 1080, 0, Some(43), 7)));
    }
}
