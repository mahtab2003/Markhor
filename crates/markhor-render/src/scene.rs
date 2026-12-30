// SPDX-License-Identifier: GPL-3.0-or-later
//! Retained-mode scene graph (v0.0.36 perf round): the React /
//! virtual-DOM idea applied to Markhor's cairo surfaces.
//!
//! A surface describes itself every frame as a list of nodes —
//! id, bounds, and a `version` the caller hashes from every
//! state input the node's pixels depend on (text, hover state,
//! theme generation, backdrop identity, …). The scene keeps a
//! cached raster per node plus one composited window surface:
//!
//!   * unchanged version + bounds  -> no repaint, no present;
//!   * changed version / resized   -> repaint that node's
//!     raster only, recomposite its bounds, and
//!     `present_region` exactly the damaged bounds;
//!   * moved (same size + version) -> no repaint; the cached
//!     raster is recomposited at the new bounds and both the
//!     old and new bounds are presented;
//!   * new node                    -> paint + present its bounds;
//!   * removed node                -> its old bounds are damaged
//!     and recomposited from the remaining nodes. CONTRACT: a
//!     background node must cover the vacated area, and if that
//!     background's own pixels depended on the removed node the
//!     caller must bump the background node's version — the
//!     scene cannot know what the background would have drawn
//!     underneath.
//!
//! Nodes composite in spec order (later = on top), so a Dock
//! item node can be a transparent icon raster over a card
//! background node: presenting the item's bounds sends the
//! recomposited card+icon pixels, never the bare transparent
//! raster (a bare PutImage would erase the card underneath).
//!
//! Two entry points, one core:
//!   * [`Scene::frame_specs`] — each spec carries its own paint
//!     closure, the literal React shape;
//!   * [`Scene::frame`] — specs plus one painter callback
//!     dispatched by node id, for surfaces whose nodes share a
//!     `&mut` resource (the icon cache) that several closures
//!     cannot capture at once.
//!
//! [`Scene::frame_to_surface`] is the headless core (paint +
//! damage planning + compositing, no X), so the diffing logic
//! is unit-testable without a display; `frame` adds the
//! `present_region` calls and the optional stats file.
//!
//! Stats: `MARKHOR_SCENE_STATS=<file>` appends one line per presented
//! frame — `unix_ms pid window painted_px presented_px
//! nodes_painted/nodes_total` (window in hex, like
//! MARKHOR_PERF_STATS). The env lookup is cached; zero cost unset.

use cairo::{Context, ImageSurface};
use std::collections::HashMap;

pub type NodeId = u64;

/// A node's rectangle in window coordinates. `x`/`y` may be
/// negative (partially off-window); damage is clipped to the
/// window before presenting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Bounds {
        Bounds { x, y, w: w.max(0), h: h.max(0) }
    }
    pub fn area(&self) -> i64 {
        self.w as i64 * self.h as i64
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    fn right(&self) -> i32 {
        self.x + self.w
    }
    fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn intersects(&self, o: &Bounds) -> bool {
        !self.is_empty()
            && !o.is_empty()
            && self.x < o.right()
            && o.x < self.right()
            && self.y < o.bottom()
            && o.y < self.bottom()
    }
    /// Overlap or edge-adjacency (adjacent rects merge into one
    /// present — one PutImage beats two).
    fn touches(&self, o: &Bounds) -> bool {
        !self.is_empty()
            && !o.is_empty()
            && self.x <= o.right()
            && o.x <= self.right()
            && self.y <= o.bottom()
            && o.y <= self.bottom()
    }
    pub fn union(&self, o: &Bounds) -> Bounds {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Bounds::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    /// Intersection with another bounds (empty when disjoint).
    pub fn intersect(&self, o: &Bounds) -> Bounds {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Bounds::new(
            x,
            y,
            (self.right().min(o.right()) - x).max(0),
            (self.bottom().min(o.bottom()) - y).max(0),
        )
    }
    pub fn clip(&self, win_w: i32, win_h: i32) -> Bounds {
        let x = self.x.max(0);
        let y = self.y.max(0);
        Bounds::new(
            x,
            y,
            (self.right().min(win_w) - x).max(0),
            (self.bottom().min(win_h) - y).max(0),
        )
    }
}

/// One node of a frame description. `version` must change iff
/// the node's pixels would change — hash every input with
/// [`VersionBuilder`], including the theme generation
/// (`LiveTheme::generation`) and anything the backdrop depends
/// on (comp-off state, wallpaper path, window position for
/// wallpaper-region backdrops).
#[derive(Debug, Clone, Copy)]
pub struct NodeSpec {
    pub id: NodeId,
    pub bounds: Bounds,
    pub version: u64,
    /// Compositing opacity (entrance fades). Changing only the
    /// opacity recomposites without repainting the raster.
    pub opacity: f64,
    /// R9: optional window-space clip. A node taller than
    /// its viewport (Settings content) keeps ONE cached
    /// full-height raster and moves it under scroll; the
    /// clip keeps it out of the toolbar/status bands.
    /// Moving bounds/clip recomposites, never repaints.
    pub clip: Option<Bounds>,
}

impl NodeSpec {
    pub fn new(id: NodeId, bounds: Bounds, version: u64) -> NodeSpec {
        NodeSpec { id, bounds, version, opacity: 1.0, clip: None }
    }
    pub fn with_opacity(mut self, opacity: f64) -> NodeSpec {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }
    pub fn with_clip(mut self, clip: Bounds) -> NodeSpec {
        self.clip = Some(clip);
        self
    }
    /// Bounds actually visible in the window.
    fn effective(&self) -> Bounds {
        match self.clip {
            Some(c) => self.bounds.intersect(&c),
            None => self.bounds,
        }
    }
}

/// A node spec carrying its own paint closure (node-local
/// coordinates: (0, 0) is the bounds' top-left).
pub struct PaintSpec<'a> {
    pub id: NodeId,
    pub bounds: Bounds,
    pub version: u64,
    pub opacity: f64,
    pub paint: Box<dyn FnMut(&Context, i32, i32) + 'a>,
}

impl<'a> PaintSpec<'a> {
    pub fn new<F>(id: NodeId, bounds: Bounds, version: u64, paint: F) -> PaintSpec<'a>
    where
        F: FnMut(&Context, i32, i32) + 'a,
    {
        PaintSpec { id, bounds, version, opacity: 1.0, paint: Box::new(paint) }
    }
}

/// What a frame cost. `presented_px` is the merged, clipped
/// damage area actually sent to the X server (in the headless
/// core: the area that would be sent).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameStats {
    pub nodes_total: usize,
    pub nodes_painted: usize,
    pub painted_px: i64,
    pub presented_px: i64,
    pub damage: Vec<Bounds>,
}

/// FNV-1a version hashing for node versions. Deterministic
/// across processes (unlike `DefaultHasher`), cheap, and good
/// enough for change detection — this is not a security hash.
#[derive(Debug, Clone)]
pub struct VersionBuilder {
    h: u64,
}

impl Default for VersionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl VersionBuilder {
    pub fn new() -> VersionBuilder {
        VersionBuilder { h: 0xcbf2_9ce4_8422_2325 }
    }
    pub fn bytes(&mut self, data: &[u8]) -> &mut Self {
        for &b in data {
            self.h ^= b as u64;
            self.h = self.h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self
    }
    pub fn str(&mut self, s: &str) -> &mut Self {
        self.u64(s.len() as u64);
        self.bytes(s.as_bytes());
        self.bytes(&[0xff])
    }
    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.bytes(&v.to_le_bytes())
    }
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.bytes(&[v as u8])
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.u64(v.to_bits())
    }
    pub fn finish(&self) -> u64 {
        self.h
    }
}

struct Node {
    bounds: Bounds,
    version: u64,
    opacity: f64,
    clip: Option<Bounds>,
    raster: ImageSurface,
}

impl Node {
    fn effective(&self) -> Bounds {
        match self.clip {
            Some(c) => self.bounds.intersect(&c),
            None => self.bounds,
        }
    }
}

/// A retained scene for one window. Not thread-safe; shell
/// components draw on their main thread, like the rest of
/// markhor-render.
pub struct Scene {
    nodes: HashMap<NodeId, Node>,
    order: Vec<NodeId>,
    composite: Option<ImageSurface>,
    size: (i32, i32),
    force_present: bool,
    force_repaint: bool,
    /// Last surface sent via frame_present_changed (entrance
    /// path); diffed against the next entrance frame.
    prev_present: Option<ImageSurface>,
    /// Window the prev_present baseline was presented to. A
    /// different window (popup recreated reusing this Scene)
    /// has none of those pixels, whatever its size.
    prev_window: u32,
    /// Size before the most recent size change, while its
    /// growth-strip expose may still be in flight: apps draw
    /// on ConfigureNotify, so that expose can arrive AFTER
    /// the draw at the new size, when the strip no longer
    /// looks like a growth strip against the new baseline.
    /// Valid until the next frame (a growth burst can carry
    /// right + bottom strips); cleared in
    /// frame_present_changed_finish before re-arming.
    growth_from: Option<(i32, i32)>,
    /// v0.1.4: externally reported damage (Expose rects) for
    /// the next frame — recomposited and presented as exactly
    /// those rects, never the whole window.
    pending_damage: Vec<Bounds>,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    pub fn new() -> Scene {
        Scene {
            nodes: HashMap::new(),
            order: Vec::new(),
            composite: None,
            size: (0, 0),
            force_present: false,
            force_repaint: false,
            prev_present: None,
            prev_window: 0,
            growth_from: None,
            pending_damage: Vec::new(),
        }
    }

    /// The window's pixels were lost (Expose after uncover,
    /// remap): re-present the whole composite next frame
    /// without repainting any node raster.
    pub fn invalidate_present(&mut self) {
        self.force_present = true;
    }

    /// Region-aware expose (v0.0.59): an Expose rect that only
    /// covers strips beyond the last presented size is a
    /// resize-growth strip — X kept the overlap's pixels, and
    /// changed_rects already presents the growth strips, so
    /// the block-diff baseline stays trustworthy. An expose
    /// touching the previously presented area means those
    /// pixels were lost (uncover/remap, comp-off) and forces
    /// a full present, exactly like invalidate_present. Call
    /// for EVERY expose rect in the burst (count > 0 too);
    /// draw on count == 0 as before.
    pub fn note_expose(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let (ref_w, ref_h) = match self.prev_present.as_ref() {
            Some(prev) => (prev.width(), prev.height()),
            None => self.size,
        };
        // Growth strip of the resize just drawn (see
        // growth_from): entirely beyond the old size.
        if let Some((old_w, old_h)) = self.growth_from {
            if x >= old_w || y >= old_h {
                return;
            }
        }
        if ref_w <= 0 || ref_h <= 0
            || (x < ref_w && y < ref_h && x + w > 0 && y + h > 0)
        {
            self.force_present = true;
        }
    }

    /// v0.1.4 region damage: an Expose rect (or any lost
    /// pixels) re-presents ONLY that rect next frame. The
    /// Dock's shape changes generate ~8 Exposes per motion
    /// event comp-off; answering each burst with
    /// invalidate_present sent the whole bar (~74k px) every
    /// time — 41-45 MB/s of PutImage and, on a debug/weak
    /// CPU, pointer lag growing to 0.9 s (measured,
    /// scripts/dock-perf.sh). Rects are merged with the
    /// frame's own damage; call for every Expose in a burst.
    pub fn damage_region(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if w > 0 && h > 0 && self.pending_damage.len() < 64 {
            self.pending_damage.push(Bounds::new(x, y, w, h));
        }
    }
    pub fn has_pending_damage(&self) -> bool { !self.pending_damage.is_empty() }

    /// Drop every cached raster: next frame repaints all nodes
    /// and re-presents the whole window. For changes the caller
    /// cannot express in versions (icon theme swap mid-flight,
    /// backdrop source replaced).
    pub fn invalidate_all(&mut self) {
        self.force_repaint = true;
        self.force_present = true;
    }

    /// The composited window surface, once a frame has run.
    pub fn composite(&self) -> Option<&ImageSurface> {
        self.composite.as_ref()
    }

    /// Headless core: diff `specs` against the retained nodes,
    /// repaint only changed rasters (via `painter(id, ctx, w,
    /// h)`, node-local coordinates), recomposite only the
    /// damaged bounds, and report what it cost. Duplicate ids:
    /// the first spec wins, later ones are ignored.
    pub fn frame_to_surface(
        &mut self,
        win_w: i32,
        win_h: i32,
        specs: &[NodeSpec],
        painter: &mut dyn FnMut(NodeId, &Context, i32, i32),
    ) -> FrameStats {
        let win_w = win_w.max(1);
        let win_h = win_h.max(1);
        // Dedup specs, first wins, keep order.
        let mut uniq: Vec<NodeSpec> = Vec::with_capacity(specs.len());
        for s in specs {
            if !uniq.iter().any(|u| u.id == s.id) {
                uniq.push(*s);
            }
        }
        let specs = &uniq[..];

        let size_changed = self.size != (win_w, win_h) || self.composite.is_none();
        let mut damage: Vec<Bounds> = Vec::new();
        let mut to_paint: Vec<NodeId> = Vec::new();

        // Removed nodes damage their old bounds.
        for (id, node) in &self.nodes {
            if !specs.iter().any(|s| s.id == *id) {
                damage.push(node.effective());
            }
        }
        // Z-order change among surviving nodes: recomposite
        // everything they cover (rasters stay cached).
        let old_common: Vec<NodeId> =
            self.order.iter().copied().filter(|id| specs.iter().any(|s| s.id == *id)).collect();
        let new_common: Vec<NodeId> =
            specs.iter().map(|s| s.id).filter(|id| self.nodes.contains_key(id)).collect();
        if old_common != new_common {
            for s in specs {
                damage.push(s.effective());
            }
            for node in self.nodes.values() {
                damage.push(node.effective());
            }
        }

        for s in specs {
            match self.nodes.get(&s.id) {
                None => {
                    to_paint.push(s.id);
                    damage.push(s.effective());
                }
                Some(old) => {
                    let resized = old.bounds.w != s.bounds.w || old.bounds.h != s.bounds.h;
                    if self.force_repaint || resized || old.version != s.version {
                        to_paint.push(s.id);
                    }
                    if old.bounds != s.bounds
                        || old.clip != s.clip
                        || old.version != s.version
                        || old.opacity != s.opacity
                        || self.force_repaint
                    {
                        damage.push(old.effective());
                        damage.push(s.effective());
                    }
                }
            }
        }

        // Repaint changed rasters only.
        let mut painted_px: i64 = 0;
        for s in specs {
            if !to_paint.contains(&s.id) {
                // Refresh retained metadata (move / opacity).
                if let Some(node) = self.nodes.get_mut(&s.id) {
                    node.bounds = s.bounds;
                    node.version = s.version;
                    node.opacity = s.opacity;
                    node.clip = s.clip;
                }
                continue;
            }
            let raster = crate::new_surface(s.bounds.w, s.bounds.h);
            {
                let ctx = Context::new(&raster).expect("node raster context");
                painter(s.id, &ctx, s.bounds.w.max(1), s.bounds.h.max(1));
            }
            painted_px += s.bounds.area();
            self.nodes.insert(
                s.id,
                Node { bounds: s.bounds, version: s.version, opacity: s.opacity, clip: s.clip, raster },
            );
        }
        // Drop removed nodes after damage was recorded above.
        self.nodes.retain(|id, _| specs.iter().any(|s| s.id == *id));
        self.order = specs.iter().map(|s| s.id).collect();

        // Window resize (v0.0.36 finisher fix): the composite is
        // reallocated and fully recomposited locally, but only
        // the newly exposed strips are presented — the rest of
        // the window already shows these pixels (Moonlight
        // resizes on every keystroke as its result count
        // changes; presenting the whole panel each time made
        // the scene version repaint MORE than the dirty-rect
        // code it replaced, 1.92 vs 1.41 Mpx in perf-suite).
        // Changed/removed nodes above already damaged their own
        // bounds. First frame (old size 0x0) exposes everything.
        let mut recomposite_all = false;
        if size_changed {
            let (old_w, old_h) = self.size;
            self.composite = Some(crate::new_surface(win_w, win_h));
            self.size = (win_w, win_h);
            recomposite_all = true;
            if win_w > old_w {
                damage.push(Bounds::new(old_w, 0, win_w - old_w, win_h));
            }
            if win_h > old_h {
                damage.push(Bounds::new(0, old_h, old_w.min(win_w), win_h - old_h));
            }
        }
        if self.force_present {
            damage.push(Bounds::new(0, 0, win_w, win_h));
        }
        damage.append(&mut self.pending_damage);
        self.force_present = false;
        self.force_repaint = false;

        let damage = merge_damage(damage, win_w, win_h);
        let presented_px: i64 = damage.iter().map(|d| d.area()).sum();
        // Recomposite bounds: the presented damage, or the whole
        // window after a resize (the fresh composite starts
        // blank; represent()/Expose must never show holes).
        let recomposite: Vec<Bounds> = if recomposite_all {
            vec![Bounds::new(0, 0, win_w, win_h)]
        } else {
            damage.clone()
        };

        // Recomposite the damaged bounds from cached rasters.
        if !recomposite.is_empty() {
            let composite = self.composite.as_mut().expect("composite exists");
            let ctx = Context::new(&*composite).expect("composite context");
            for d in &recomposite {
                ctx.save().unwrap();
                ctx.rectangle(d.x as f64, d.y as f64, d.w as f64, d.h as f64);
                ctx.clip();
                // Clear to transparent, then stack node rasters
                // in spec (z) order.
                ctx.set_operator(cairo::Operator::Clear);
                let _ = ctx.paint();
                ctx.set_operator(cairo::Operator::Over);
                for id in &self.order {
                    let node = &self.nodes[id];
                    if node.effective().intersects(d) {
                        let _ = ctx.save();
                        if let Some(c) = node.clip {
                            ctx.rectangle(c.x as f64, c.y as f64,
                                c.w as f64, c.h as f64);
                            ctx.clip();
                        }
                        let _ = ctx.set_source_surface(
                            &node.raster,
                            node.bounds.x as f64,
                            node.bounds.y as f64,
                        );
                        if node.opacity < 1.0 {
                            let _ = ctx.paint_with_alpha(node.opacity);
                        } else {
                            let _ = ctx.paint();
                        }
                        let _ = ctx.restore();
                    }
                }
                ctx.restore().unwrap();
            }
            drop(ctx);
            composite.flush();
        }

        FrameStats {
            nodes_total: specs.len(),
            nodes_painted: to_paint.len(),
            painted_px,
            presented_px,
            damage,
        }
    }

    /// Entrance/animation frame (v0.0.38): run the headless
    /// core (rasters stay cached, composite stays current) but
    /// present via changed-block diff against the last
    /// entrance frame instead of node-bounds damage. During a
    /// fade every node's opacity changes, so bounds damage is
    /// the whole card every frame; the block diff sends only
    /// blocks whose pixels actually moved (measured: real
    /// Control Hub comp-on entrance blocks << card bounds).
    /// The first settled frame() after the animation then
    /// damages nothing (specs already current), and settled
    /// interactions present changed nodes only. A pending
    /// invalidate_present (show/uncover) forces a full first
    /// present, as the window's pixels are gone.
    pub fn frame_present_changed(
        &mut self,
        conn: &markhor_x11::Conn,
        window: u32,
        win_w: i32,
        win_h: i32,
        specs: &[NodeSpec],
        painter: &mut dyn FnMut(NodeId, &Context, i32, i32),
        block: i32,
    ) -> FrameStats {
        self.frame_present_changed_begin();
        let mut stats = self.frame_to_surface(win_w, win_h, specs, painter);
        self.frame_present_changed_finish(conn, window, win_w, win_h, block, &mut stats);
        stats
    }

    /// Two-phase form of [`Scene::frame_present_changed`] for
    /// callers whose painter needs `&mut` access to the struct
    /// that also owns the X connection (markhor-files, v0.0.39):
    /// call `begin`, then [`Scene::frame_to_surface`] with the
    /// painter, then `finish` with the connection. Identical
    /// pixels and stats to the one-call form.
    pub fn frame_present_changed_begin(&mut self) {
        if self.force_present {
            self.prev_present = None;
        }
    }

    pub fn frame_present_changed_finish(
        &mut self,
        conn: &markhor_x11::Conn,
        window: u32,
        win_w: i32,
        win_h: i32,
        block: i32,
        stats: &mut FrameStats,
    ) {
        // v0.0.59: the baseline survives a pure resize —
        // changed_rects diffs the overlap (X kept those pixels
        // in the same window) and presents the growth strips.
        // The v0.0.53 blanket size-change drop made every
        // resize step of every app a full-window present. What
        // actually invalidates the baseline is a different
        // window (recreated popup reusing this Scene: none of
        // the baseline pixels are on it) or lost pixels, which
        // callers report via invalidate_present / note_expose
        // (expose touching the presented area) before begin.
        if self.prev_window != 0 && self.prev_window != window {
            self.prev_present = None;
        }
        self.prev_window = window;
        self.growth_from = None;
        if let Some(prev) = self.prev_present.as_ref() {
            if prev.width() != win_w.max(1) || prev.height() != win_h.max(1) {
                self.growth_from = Some((prev.width(), prev.height()));
            }
        }
        if let Some(composite) = self.composite.as_ref() {
            // present_changed consumes its surface; clone the
            // composite (one copy per animation frame).
            let copy = crate::new_surface(win_w.max(1), win_h.max(1));
            {
                let ctx = Context::new(&copy).expect("composite clone context");
                let _ = ctx.set_source_surface(composite, 0.0, 0.0);
                let _ = ctx.paint();
            }
            stats.presented_px =
                crate::present_changed(conn, window, copy, &mut self.prev_present, block);
            stats.damage = Vec::new();
        }
        write_stats(window, stats);
    }

    /// Present one frame to an X window: the headless core plus
    /// a `present_region` per merged damage rect (nothing at
    /// all when the frame is unchanged).
    pub fn frame(
        &mut self,
        conn: &markhor_x11::Conn,
        window: u32,
        win_w: i32,
        win_h: i32,
        specs: &[NodeSpec],
        painter: &mut dyn FnMut(NodeId, &Context, i32, i32),
    ) -> FrameStats {
        let stats = self.frame_to_surface(win_w, win_h, specs, painter);
        self.frame_finish(conn, window, &stats);
        stats
    }

    /// Present phase of [`Scene::frame`] split out (v0.0.43)
    /// for callers whose painter needs `&mut` access to the
    /// struct that also owns the X connection: run
    /// [`Scene::frame_to_surface`] with the painter, then
    /// this with the connection. Identical pixels and stats
    /// to the one-call form.
    pub fn frame_finish(&mut self, conn: &markhor_x11::Conn, window: u32, stats: &FrameStats) {
        if let Some(composite) = self.composite.as_mut() {
            for d in &stats.damage {
                crate::present_region(conn, window, composite, d.x as i16, d.y as i16, d.x, d.y, d.w, d.h);
            }
        }
        write_stats(window, stats);
    }

    /// [`Scene::frame`] with the present clipped to `regions`
    /// (v0.0.41, WM frame windows): the composite is the whole
    /// frame, but comp-off only the titlebar strip, the bottom
    /// corner strip and the 1 px side perimeter are visible —
    /// the client covers the middle, and presenting it was the
    /// v0.0.28 stutter cost. Damage is intersected with each
    /// region (regions must be disjoint) and only those pieces
    /// are presented; `presented_px` counts the pieces. With a
    /// single full-window region this is exactly `frame`.
    #[allow(clippy::too_many_arguments)]
    pub fn frame_clipped(
        &mut self,
        conn: &markhor_x11::Conn,
        window: u32,
        win_w: i32,
        win_h: i32,
        specs: &[NodeSpec],
        painter: &mut dyn FnMut(NodeId, &Context, i32, i32),
        regions: &[Bounds],
    ) -> FrameStats {
        let mut stats = self.frame_to_surface(win_w, win_h, specs, painter);
        let mut pieces: Vec<Bounds> = Vec::new();
        for d in &stats.damage {
            for r in regions {
                let piece = d.intersect(r);
                if !piece.is_empty() {
                    pieces.push(piece);
                }
            }
        }
        if let Some(composite) = self.composite.as_mut() {
            for d in &pieces {
                crate::present_region(conn, window, composite, d.x as i16, d.y as i16, d.x, d.y, d.w, d.h);
            }
        }
        stats.presented_px = pieces.iter().map(|d| d.area()).sum();
        stats.damage = pieces;
        write_stats(window, &stats);
        stats
    }

    /// [`Scene::frame`] with per-node paint closures.
    pub fn frame_specs(
        &mut self,
        conn: &markhor_x11::Conn,
        window: u32,
        win_w: i32,
        win_h: i32,
        mut specs: Vec<PaintSpec<'_>>,
    ) -> FrameStats {
        let plain: Vec<NodeSpec> = specs
            .iter()
            .map(|s| NodeSpec { id: s.id, bounds: s.bounds, version: s.version, opacity: s.opacity, clip: None })
            .collect();
        self.frame(conn, window, win_w, win_h, &plain, &mut |id, ctx, w, h| {
            if let Some(s) = specs.iter_mut().find(|s| s.id == id) {
                (s.paint)(ctx, w, h);
            }
        })
    }

    /// Re-present the whole composite now (Expose path when no
    /// new frame description is at hand). Returns presented px.
    pub fn represent(&mut self, conn: &markhor_x11::Conn, window: u32) -> i64 {
        let (w, h) = self.size;
        if let Some(composite) = self.composite.as_mut() {
            crate::present(conn, window, composite, 0, 0);
            w as i64 * h as i64
        } else {
            0
        }
    }
}

/// Clip to the window, drop empties, merge overlapping or
/// edge-adjacent rects until stable, then coalesce NEARBY
/// disjoint rects (v0.0.38): comp-on, every disjoint present
/// is a separate PutImage + damage report the compositor
/// wakes for, so when a pair's bounding union costs at most
/// 25% more pixels than the pair itself, one bounding
/// present is the cheaper frame (fewer requests, one damage
/// region) for a bounded pixel premium. Only SMALL rects
/// coalesce (each <= 128x128): for large rects (Moonlight
/// rows, panel slices) the pixel premium outweighs one saved
/// request — measured spotlight-type comp-on +5% Mpx when
/// rows merged. Far-apart rects
/// (union >> sum) stay disjoint — presenting the gap would
/// waste more than the extra request costs. Damage
/// correctness is unaffected: the union is a superset of
/// both rects and the composite already holds final pixels
/// everywhere inside it.
fn merge_damage(rects: Vec<Bounds>, win_w: i32, win_h: i32) -> Vec<Bounds> {
    let mut out: Vec<Bounds> = Vec::new();
    for r in rects {
        let r = r.clip(win_w, win_h);
        if r.is_empty() {
            continue;
        }
        let mut cur = r;
        let mut i = 0;
        while i < out.len() {
            if cur.touches(&out[i]) {
                cur = cur.union(&out[i]);
                out.remove(i);
                i = 0;
            } else {
                i += 1;
            }
        }
        out.push(cur);
    }
    // Near-merge pass: repeatedly coalesce the pair with the
    // smallest pixel overhead while it stays within +25%.
    loop {
        let mut best: Option<(i64, usize, usize)> = None;
        for i in 0..out.len() {
            for j in (i + 1)..out.len() {
                let union = out[i].union(&out[j]);
                let sum = out[i].area() + out[j].area();
                let overhead = union.area() - sum;
                if overhead * 4 <= sum
                    && out[i].area() <= 128 * 128
                    && out[j].area() <= 128 * 128
                    && best.map(|(b, _, _)| overhead < b).unwrap_or(true)
                {
                    best = Some((overhead, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { break };
        let merged = out[i].union(&out[j]);
        out.remove(j);
        out[i] = merged;
    }
    out
}

fn write_stats(window: u32, stats: &FrameStats) {
    use std::sync::OnceLock;
    static STATS: OnceLock<Option<String>> = OnceLock::new();
    if let Some(path) = STATS.get_or_init(|| std::env::var("MARKHOR_SCENE_STATS").ok()) {
        use std::io::Write;
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let line = format!(
                "{} {} {:#x} {} {} {}/{}\n",
                ms,
                std::process::id(),
                window,
                stats.painted_px,
                stats.presented_px,
                stats.nodes_painted,
                stats.nodes_total
            );
            let _ = f.write_all(line.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_region_presents_only_that_rect() {
        let mut scene = Scene::new();
        let specs = [spec(1, 0, 0, 200, 100, 1)];
        let mut painted = Vec::new();
        run(&mut scene, &specs, &mut painted);
        // Settled: nothing presented.
        let st = run(&mut scene, &specs, &mut painted);
        assert_eq!(st.presented_px, 0);
        // An Expose rect re-presents exactly that rect, not
        // the whole window (v0.1.4 Dock expose storm).
        scene.damage_region(10, 20, 30, 5);
        scene.damage_region(150, 0, 10, 10);
        let st = run(&mut scene, &specs, &mut painted);
        assert_eq!(st.presented_px, 30 * 5 + 10 * 10);
        assert_eq!(run(&mut scene, &specs, &mut painted).presented_px, 0);
    }

    #[test]
    fn clipped_node_moves_without_repaint_or_leak() {
        // R9 Settings scroll: a full-height raster moves
        // under a viewport clip; moving must not repaint
        // and must never paint outside the clip.
        let mut scene = Scene::new();
        let mut painted = Vec::new();
        let clip = Bounds::new(0, 20, 200, 60);
        let specs = [spec(1, 0, 20, 200, 200, 1).with_clip(clip)];
        run(&mut scene, &specs, &mut painted);
        assert_eq!(painted, vec![1]);
        // Above/below the clip stays transparent.
        assert_eq!(pixel(&mut scene, 10, 10)[3], 0);
        assert_eq!(pixel(&mut scene, 10, 90)[3], 0);
        assert_eq!(pixel(&mut scene, 10, 40)[3], 255);
        painted.clear();
        let specs = [spec(1, 0, -30, 200, 200, 1).with_clip(clip)];
        let st = run(&mut scene, &specs, &mut painted);
        assert!(painted.is_empty(), "scroll move repainted: {:?}", painted);
        assert!(st.presented_px <= 200 * 60);
        assert_eq!(pixel(&mut scene, 10, 10)[3], 0);
        assert_eq!(pixel(&mut scene, 10, 40)[3], 255);
    }

    fn spec(id: u64, x: i32, y: i32, w: i32, h: i32, version: u64) -> NodeSpec {
        NodeSpec::new(id, Bounds::new(x, y, w, h), version)
    }

    /// Painter that fills the node with a colour derived from
    /// the paint count, recording which ids were painted.
    fn run(
        scene: &mut Scene,
        specs: &[NodeSpec],
        painted: &mut Vec<NodeId>,
    ) -> FrameStats {
        scene.frame_to_surface(200, 100, specs, &mut |id, ctx, w, h| {
            painted.push(id);
            ctx.set_source_rgba((id % 10) as f64 / 10.0, 0.5, 0.5, 1.0);
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
        })
    }

    fn pixel(scene: &mut Scene, x: i32, y: i32) -> [u8; 4] {
        let surf = scene.composite.as_mut().unwrap();
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let o = y as usize * stride + x as usize * 4;
        [data[o], data[o + 1], data[o + 2], data[o + 3]]
    }

    #[test]
    fn unchanged_frame_paints_and_presents_nothing() {
        let mut scene = Scene::new();
        let specs = [spec(1, 0, 0, 200, 100, 7), spec(2, 10, 10, 50, 20, 3)];
        let mut painted = Vec::new();
        let first = run(&mut scene, &specs, &mut painted);
        assert_eq!(first.nodes_total, 2);
        assert_eq!(first.nodes_painted, 2);
        assert_eq!(first.painted_px, 200 * 100 + 50 * 20);
        // First frame presents the whole window (merged).
        assert_eq!(first.presented_px, 200 * 100);

        painted.clear();
        let second = run(&mut scene, &specs, &mut painted);
        assert!(painted.is_empty(), "unchanged nodes repainted: {painted:?}");
        assert_eq!(second.nodes_painted, 0);
        assert_eq!(second.painted_px, 0);
        assert_eq!(second.presented_px, 0);
        assert!(second.damage.is_empty());
    }

    #[test]
    fn one_version_change_repaints_only_that_node() {
        let mut scene = Scene::new();
        let mut specs = vec![
            spec(1, 0, 0, 200, 100, 1),
            spec(2, 10, 10, 50, 20, 1),
            spec(3, 100, 10, 50, 20, 1),
        ];
        let mut painted = Vec::new();
        run(&mut scene, &specs, &mut painted);
        painted.clear();
        specs[1].version = 2; // e.g. the clock ticked
        let stats = run(&mut scene, &specs, &mut painted);
        assert_eq!(painted, vec![2]);
        assert_eq!(stats.nodes_painted, 1);
        assert_eq!(stats.painted_px, 50 * 20);
        assert_eq!(stats.presented_px, 50 * 20);
        assert_eq!(stats.damage, vec![Bounds::new(10, 10, 50, 20)]);
    }

    #[test]
    fn bounds_change_repaints_resize_but_not_move() {
        let mut scene = Scene::new();
        let mut specs = vec![spec(1, 0, 0, 200, 100, 1), spec(2, 10, 10, 50, 20, 1)];
        let mut painted = Vec::new();
        run(&mut scene, &specs, &mut painted);

        // Move only: raster reused, old+new bounds presented.
        painted.clear();
        specs[1].bounds = Bounds::new(30, 10, 50, 20);
        let stats = run(&mut scene, &specs, &mut painted);
        assert!(painted.is_empty(), "move repainted: {painted:?}");
        assert_eq!(stats.presented_px, 70 * 20); // merged 10..80
        // Vacated area shows the background node again.
        assert_eq!(pixel(&mut scene, 15, 15)[3], 255);

        // Resize: repaint at the new size.
        painted.clear();
        specs[1].bounds = Bounds::new(30, 10, 60, 20);
        let stats = run(&mut scene, &specs, &mut painted);
        assert_eq!(painted, vec![2]);
        assert_eq!(stats.painted_px, 60 * 20);
    }

    #[test]
    fn removed_and_new_nodes_damage_their_bounds() {
        let mut scene = Scene::new();
        let mut painted = Vec::new();
        run(&mut scene, &[spec(1, 0, 0, 200, 100, 1), spec(2, 10, 10, 50, 20, 1)], &mut painted);
        painted.clear();
        // Node 2 removed: no repaint, its bounds recomposited
        // from the background and presented.
        let stats = run(&mut scene, &[spec(1, 0, 0, 200, 100, 1)], &mut painted);
        assert!(painted.is_empty());
        assert_eq!(stats.presented_px, 50 * 20);
        assert_eq!(stats.nodes_total, 1);
        // Node 3 appears elsewhere.
        let stats = run(
            &mut scene,
            &[spec(1, 0, 0, 200, 100, 1), spec(3, 100, 50, 40, 10, 9)],
            &mut painted,
        );
        assert_eq!(painted, vec![3]);
        assert_eq!(stats.presented_px, 40 * 10);
    }

    #[test]
    fn opacity_change_recomposites_without_repaint() {
        let mut scene = Scene::new();
        let mut painted = Vec::new();
        let mut s = spec(1, 0, 0, 100, 50, 1).with_opacity(0.5);
        run(&mut scene, &[s], &mut painted);
        painted.clear();
        s.opacity = 1.0;
        let stats = run(&mut scene, &[s], &mut painted);
        assert!(painted.is_empty());
        assert_eq!(stats.presented_px, 100 * 50);
    }

    #[test]
    fn invalidate_present_represents_without_repaint() {
        let mut scene = Scene::new();
        let specs = [spec(1, 0, 0, 200, 100, 1)];
        let mut painted = Vec::new();
        run(&mut scene, &specs, &mut painted);
        painted.clear();
        scene.invalidate_present();
        let stats = run(&mut scene, &specs, &mut painted);
        assert!(painted.is_empty());
        assert_eq!(stats.presented_px, 200 * 100);
        // And invalidate_all repaints too.
        scene.invalidate_all();
        let stats = run(&mut scene, &specs, &mut painted);
        assert_eq!(painted, vec![1]);
        assert_eq!(stats.presented_px, 200 * 100);
    }

    #[test]
    fn note_expose_growth_strip_keeps_baseline_overlap_forces() {
        let mut scene = Scene::new();
        // Baseline presented at 200x100.
        scene.prev_present = Some(crate::new_surface(200, 100));
        scene.size = (200, 100);
        // Resize-growth strips (right / bottom) keep it.
        scene.note_expose(200, 0, 40, 120);
        assert!(!scene.force_present);
        scene.note_expose(0, 100, 200, 20);
        assert!(!scene.force_present);
        // An expose touching the presented area (uncover)
        // forces a full present.
        scene.note_expose(50, 50, 80, 40);
        assert!(scene.force_present);
        // Growth strip arriving after the draw at the new
        // size (ConfigureNotify drawn first): kept, one-shot.
        let mut grown = Scene::new();
        grown.prev_present = Some(crate::new_surface(240, 100));
        grown.size = (240, 100);
        grown.growth_from = Some((200, 100));
        grown.note_expose(200, 0, 40, 100);
        assert!(!grown.force_present);
        // Bottom strip of the same burst also kept.
        grown.note_expose(0, 100, 200, 20);
        assert!(!grown.force_present);
        // No baseline at all: force.
        let mut fresh = Scene::new();
        fresh.note_expose(0, 0, 10, 10);
        assert!(fresh.force_present);
    }

    #[test]
    fn window_resize_presents_only_exposed_strips() {
        let mut scene = Scene::new();
        let specs = [spec(1, 0, 0, 100, 50, 1)];
        let mut painted = Vec::new();
        run(&mut scene, &specs, &mut painted);
        painted.clear();
        // Grow 200x100 -> 300x100: only the new right strip is
        // presented; unchanged nodes are not repainted, and the
        // composite is still whole (Expose/represent safety).
        let stats = scene.frame_to_surface(300, 100, &specs, &mut |id, _, _, _| {
            painted.push(id)
        });
        assert!(painted.is_empty());
        assert_eq!(stats.presented_px, 100 * 100);
        assert_eq!(pixel(&mut scene, 50, 25)[3], 255);
        // Shrink back: nothing newly exposed, nothing presented.
        let stats = scene.frame_to_surface(200, 100, &specs, &mut |id, _, _, _| {
            painted.push(id)
        });
        assert!(painted.is_empty());
        assert_eq!(stats.presented_px, 0);
        assert_eq!(pixel(&mut scene, 50, 25)[3], 255);
    }

    #[test]
    fn damage_clips_to_window() {
        let mut scene = Scene::new();
        let mut painted = Vec::new();
        let stats = run(&mut scene, &[spec(1, 190, 90, 50, 50, 1)], &mut painted);
        assert_eq!(stats.presented_px, 200 * 100); // first frame: full
        painted.clear();
        let stats = run(&mut scene, &[spec(1, 190, 90, 50, 50, 2)], &mut painted);
        assert_eq!(stats.damage, vec![Bounds::new(190, 90, 10, 10)]);
        assert_eq!(stats.presented_px, 100);
    }

    #[test]
    fn nearby_disjoint_damage_coalesces_far_damage_does_not() {
        // Two 50x20 rects 4px apart: union 104x20=2080 vs sum
        // 2000 (+4%) — one bounding present (v0.0.38).
        let merged = merge_damage(
            vec![Bounds::new(0, 0, 50, 20), Bounds::new(54, 0, 50, 20)],
            200,
            100,
        );
        assert_eq!(merged, vec![Bounds::new(0, 0, 104, 20)]);
        // Same rects 90px apart: union would present 190x20
        // for 2000px of damage (+90%) — stay disjoint.
        let apart = merge_damage(
            vec![Bounds::new(0, 0, 50, 20), Bounds::new(140, 0, 50, 20)],
            200,
            100,
        );
        assert_eq!(apart.len(), 2);
        assert_eq!(apart.iter().map(|d| d.area()).sum::<i64>(), 2000);
        // Large rects never coalesce, even 4px apart
        // (Moonlight-row shape): the premium is real pixels.
        let large = merge_damage(
            vec![Bounds::new(0, 0, 680, 52), Bounds::new(0, 56, 680, 52)],
            800,
            200,
        );
        assert_eq!(large.len(), 2);
    }

    #[test]
    fn intersect_clips_damage_to_visible_strips() {
        // Frame-window shape (v0.0.41): full-frame damage
        // clipped to titlebar + bottom strips presents only
        // the strips, never the client-covered middle.
        let full = Bounds::new(0, 0, 800, 628);
        let strips = [Bounds::new(0, 0, 800, 29), Bounds::new(0, 615, 800, 13)];
        let pieces: Vec<Bounds> = strips.iter().map(|r| full.intersect(r)).collect();
        assert_eq!(pieces.iter().map(|d| d.area()).sum::<i64>(), 800 * 42);
        assert!(Bounds::new(0, 100, 10, 10).intersect(&strips[0]).is_empty());
        assert_eq!(
            Bounds::new(700, 0, 200, 29).intersect(&strips[0]),
            Bounds::new(700, 0, 100, 29)
        );
    }

    #[test]
    fn shadow_margin_damage_covers_old_and_new_bounds() {
        // v0.0.53 owner defect class: a popover's shadow node
        // spans the full window (card + margin); when the card
        // moves/removes, damage must cover the UNION of old and
        // new bounds INCLUDING the translucent margin, and the
        // recomposite must clear vacated margin pixels instead
        // of retaining the previous frame's shadow.
        let mut scene = Scene::new();
        let paint = &mut |id: u64, ctx: &Context, w: i32, h: i32| {
            let (r, g, b) = if id == 1 { (0.2, 0.2, 0.8) } else { (0.9, 0.9, 0.9) };
            ctx.set_source_rgba(r, g, b, if id == 1 { 0.4 } else { 1.0 });
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
        };
        // Shadow node full window, card inset by the margin.
        let specs = vec![spec(1, 0, 0, 200, 160, 1), spec(2, 40, 40, 120, 80, 1)];
        let stats = scene.frame_to_surface(200, 160, &specs, paint);
        assert_eq!(stats.presented_px, 200 * 160);
        // Card removed: its bounds damage, margin recomposites
        // from the shadow node alone (no stale card pixels).
        let specs = vec![spec(1, 0, 0, 200, 160, 1)];
        let stats = scene.frame_to_surface(200, 160, &specs, paint);
        assert!(stats.damage.iter().any(|d| d.intersects(&Bounds::new(40, 40, 120, 80))));
        let centre = pixel(&mut scene, 100, 80);
        // BGRA premultiplied: shadow blue at 0.4 alpha, not the
        // opaque near-white card that was there before.
        assert!(centre[3] < 200 && centre[0] > centre[2], "vacated card area must show shadow node, got {:?}", centre);
        // Shadow node itself removed (popover closed in-scene):
        // full-window damage, composite fully cleared.
        let stats = scene.frame_to_surface(200, 160, &[], paint);
        assert_eq!(stats.presented_px, 200 * 160);
        assert_eq!(pixel(&mut scene, 100, 80), [0, 0, 0, 0]);
        assert_eq!(pixel(&mut scene, 5, 5), [0, 0, 0, 0]);
    }

    #[test]
    fn version_builder_distinguishes_inputs() {
        let a = VersionBuilder::new().str("clock").str("21:37").finish();
        let b = VersionBuilder::new().str("clock").str("21:38").finish();
        let c = VersionBuilder::new().str("clock21:37").finish();
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, VersionBuilder::new().str("clock").str("21:37").finish());
        assert_ne!(
            VersionBuilder::new().i32(1).i32(23).finish(),
            VersionBuilder::new().i32(12).i32(3).finish()
        );
    }
}
