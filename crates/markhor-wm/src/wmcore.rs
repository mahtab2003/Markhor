// SPDX-License-Identifier: GPL-3.0-or-later
//! Pure window-management policy (2026-12-19 QEMU round):
//! size clamping, saved-geometry restore, the adaptive frame
//! governor and switcher stepping. Kept X-free so every rule
//! the owner hit on low-spec hardware is unit-tested.

/// Floor for windows that publish no ICCCM minimum. The old
/// code used 40 px, so first-party apps (which set no hints
/// at all) could be crushed to an unusable sliver.
pub const DEFAULT_MIN_W: u32 = 240;
pub const DEFAULT_MIN_H: u32 = 160;

/// Clamp a requested client size to [hints] ∩ work area.
/// Requests arrive as i64: a resize drag past the opposite
/// edge makes the raw width NEGATIVE, and the old
/// `(nw as u32).clamp(..)` wrapped that to ~4 billion and
/// clamped it to max_w (u32::MAX when no hint) — a
/// screen-swallowing window. The work area is the hard
/// "max box": no normal window is ever larger than it,
/// whatever the client asks for. A hint minimum larger
/// than the work area loses to the work area (the window
/// must fit the screen the user actually has).
pub fn clamp_size(
    req_w: i64,
    req_h: i64,
    min_w: u32,
    min_h: u32,
    max_w: u32,
    max_h: u32,
    work_w: u32,
    work_h: u32, // client height available (work area minus titlebar)
) -> (u32, u32) {
    let one = |req: i64, min: u32, max: u32, work: u32, dflt: u32| -> u32 {
        let work = work.max(1);
        let lo = if min > 1 { min } else { dflt }.min(work);
        let hi = max.min(work).max(lo);
        (req.max(0) as u64).clamp(lo as u64, hi as u64) as u32
    };
    (
        one(req_w, min_w, max_w, work_w, DEFAULT_MIN_W),
        one(req_h, min_h, max_h, work_h, DEFAULT_MIN_H),
    )
}

/// Clamp a (possibly restored) client rect fully inside the
/// work area: size first (hints + max box), then position so
/// the whole frame is reachable. `work` = (x, y, w, h) of the
/// work area, `tb` the titlebar height; client y is tb below
/// the frame top.
pub fn clamp_rect(
    r: (i32, i32, u32, u32),
    min_w: u32,
    min_h: u32,
    max_w: u32,
    max_h: u32,
    work: (i32, i32, u32, u32),
    tb: i32,
) -> (i32, i32, u32, u32) {
    let (w, h) = clamp_size(
        r.2 as i64,
        r.3 as i64,
        min_w,
        min_h,
        max_w,
        max_h,
        work.2,
        work.3.saturating_sub(tb.max(0) as u32).max(1),
    );
    let x = r.0.clamp(work.0, (work.0 + work.2 as i32 - w as i32).max(work.0));
    let top = work.1 + tb;
    let y = r.1.clamp(top, (work.1 + work.3 as i32 - h as i32).max(top));
    (x, y, w, h)
}

/// R168: cascade position for a window that mapped at
/// 0,0 — centred in the work area with a small cascade
/// offset, instead of fixed top-left (60, panel+36)
/// which stranded windows in the corner on ultrawide.
/// Returns client (x, y); clamp_rect still bounds it.
pub fn cascade_pos(work: (i32, i32, u32, u32), w: u32, h: u32,
                   tb: i32, n: i32) -> (i32, i32) {
    let off = (n.rem_euclid(6)) * 28;
    let x = work.0 + ((work.2 as i32 - w as i32) / 2).max(0) + off - 70;
    let y = work.1 + tb
        + ((work.3 as i32 - tb - h as i32) / 3).max(0) + off;
    (x, y)
}

/// R5 tile geometry (left/right/top/bottom): the VISIBLE
/// rect is exactly half the work area — odd widths give the
/// extra pixel to the right/bottom half instead of leaving
/// a 1 px gap at the seam (the old `aw / 2` for both sides
/// plus right-flush x did exactly that at 1023 px). A client
/// whose minimum exceeds the half (Settings 520 in a 512
/// half at 1024x600) keeps its minimum and stays flush with
/// its own edge, overlapping the seam rather than sliding
/// off-screen. CSD extents offset the client so the visible
/// window, not its shadow margin, is flush (maximised_rect
/// rule). Returns the client rect (x, y, w, h); client y is
/// tb below the frame top for framed windows.
pub fn tile_rect(
    work: (i32, i32, u32, u32),
    tb: i32,
    side: &str,
    min_w: u32,
    min_h: u32,
    max_w: u32,
    max_h: u32,
    extents: (i32, i32, i32, i32),
) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = work;
    let tb = tb.max(0);
    let frame_h = ah.saturating_sub(tb as u32).max(1);
    let (el, er, et, eb) = extents;
    // Visible half rect in frame coords (y includes tb).
    let (vx, vy, vw, vh) = match side {
        "right" => (ax + (aw / 2) as i32, ay, aw - aw / 2, ah),
        "top" => (ax, ay, aw, ah / 2),
        "bottom" => (ax, ay + (ah / 2) as i32, aw, ah - ah / 2),
        _ => (ax, ay, aw / 2, ah), // left
    };
    let want_w = vw as i64 + (el + er) as i64;
    let want_h = vh.saturating_sub(tb as u32) as i64 + (et + eb) as i64;
    let (cw, ch) = clamp_size(want_w, want_h, min_w, min_h, max_w, max_h,
        aw, frame_h);
    // Flush with the tile's own outer edge when clamped
    // smaller/larger than the half.
    let vis_w = cw as i32 - el - er;
    let vis_h = ch as i32 - et - eb;
    let x = if side == "right" { ax + aw as i32 - vis_w } else { vx };
    let y = if side == "bottom" { ay + ah as i32 - vis_h } else { vy + tb };
    (x - el, y - et, cw, ch)
}

/// Adaptive frame governor. The compositor decision probe
/// (DRI render node + DRI3) passes on QEMU virtio/qxl, so a
/// 2-core software-rendered guest ran the FULL profile:
/// 60 fps full-screen XRender paints it could never finish,
/// measured 5 presented steps in a 240 ms maximise. The
/// governor instead believes the measured paint time:
/// an EMA of compositor paint duration decides the pace,
/// whether shadows survive motion, and how long animations
/// run. Time-based easing already guarantees an animation
/// ends on schedule; this makes the steps it does take
/// finish cleanly instead of queueing work it cannot do.
#[derive(Clone, Copy, Default)]
pub struct Governor {
    pub paint_ema_ms: f64,
    pub paints: u64,
}

impl Governor {
    pub fn note_paint(&mut self, ms: f64) {
        // Ignore sub-ms no-op paints (empty damage): they say
        // nothing about what a real frame costs.
        if ms < 0.5 {
            return;
        }
        self.paints += 1;
        // R23: the first sample used to BECOME the EMA, so
        // one full-screen wallpaper paint at login marked
        // the machine slow (reduced profile, 33 ms interval,
        // shadows off) until enough paints decayed it.
        // Blend from zero and require a warm-up below.
        self.paint_ema_ms = self.paint_ema_ms * 0.7 + ms * 0.3;
    }
    /// A real frame does not fit the 60 fps budget.
    pub fn slow(&self) -> bool {
        // Warm-up: fewer than 4 real paints is not evidence.
        self.paints >= 4 && self.paint_ema_ms > 14.0
    }
    /// A real frame does not even fit 30 fps.
    #[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
    pub fn very_slow(&self) -> bool {
        self.paints >= 4 && self.paint_ema_ms > 30.0
    }
    /// Frame interval: never ask for frames faster than they
    /// can be painted (that only queues stale work), never
    /// slower than 20 fps while motion runs.
    pub fn interval_ms(&self, base: u64) -> u64 {
        if self.paints < 4 || self.paint_ema_ms == 0.0 {
            return base;
        }
        base.max(self.paint_ema_ms.ceil() as u64).min(33).max(1)
    }
    /// Animation duration under load: shorter, so the user
    /// waits less for a machine that is struggling — but
    /// never instant unless motion is off (0 stays 0).
    #[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
    pub fn duration_ms(&self, base: u64) -> u64 {
        if base == 0 {
            return 0;
        }
        if self.very_slow() {
            (base * 55 / 100).max(90)
        } else if self.slow() {
            (base * 75 / 100).max(110)
        } else {
            base
        }
    }
    /// Shadows are the most expensive software-XRender item
    /// (scaled OVER of a window-sized pixmap per window).
    /// Drop them during motion on a slow machine; they return
    /// on the settled paint.
    pub fn shadows_during_motion(&self) -> bool {
        !self.slow()
    }
}

/// R11: Alt-Tab switcher grid that always fits the screen.
/// The old layout capped columns by width only, so 60 windows
/// on 1024x600 made an 876 px card centred at y=-138 — most
/// tiles off-screen while keyboard selection walked them.
/// Cells shrink (floor 64x60, icon/label scale with them)
/// until the card fits inside a 24 px screen margin.
pub fn switcher_grid(n: usize, screen_w: i32, screen_h: i32) -> (i32, i32, i32) {
    let n = n.max(1) as i32;
    let (mut cell_w, mut cell_h) = (112i32, 104i32);
    loop {
        let max_cols = ((screen_w - 48 - 24) / cell_w).max(1);
        let cols = n.min(max_cols);
        let rows = (n + cols - 1) / cols;
        let card_w = cols * cell_w + 24;
        let card_h = rows * cell_h + 44;
        if (card_w <= screen_w - 48 && card_h <= screen_h - 48)
            || (cell_w <= 64 && cell_h <= 60)
        {
            return (cols, cell_w, cell_h);
        }
        cell_w = (cell_w - 8).max(64);
        cell_h = (cell_h - 8).max(60);
    }
}

/// R270 volume/brightness OSD geometry: card centred
/// horizontally, sitting above the work-area bottom
/// (Dock reserve included in work). Pure.
pub fn osd_rect(work: (i32, i32, u32, u32)) -> (i32, i32, u32, u32) {
    let (ax, ay, aw, ah) = work;
    let (w, h) = (220u32.min(aw), 64u32.min(ah));
    (ax + (aw as i32 - w as i32) / 2, ay + ah as i32 - h as i32 - 16, w, h)
}

/// R270 OSD segmented bar: filled segments of 16
/// (macOS OSD style), pct clamped.
pub fn osd_segments(pct: i32) -> usize {
    ((pct.clamp(0, 100) as usize * 16 + 50) / 100).min(16)
}

/// R266 switcher grid step: Up/Down move a whole row
/// (clamped, no wrap — grid navigation), Home/End jump
/// to first/last. Left/Right/Tab keep wraparound step.
pub fn switch_step_grid(sel: usize, len: usize, cols: i32, delta_rows: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let cols = cols.max(1) as isize;
    let next = sel as isize + delta_rows as isize * cols;
    next.clamp(0, len as isize - 1) as usize
}

/// R266 switcher cell under a point (card-relative),
/// or None outside the grid / past the last window.
pub fn switcher_cell_at(x: i32, y: i32, cols: i32, cell: (i32, i32), len: usize) -> Option<usize> {
    let (cw, ch) = cell;
    if x < 12 || y < 12 || cw <= 0 || ch <= 0 {
        return None;
    }
    let col = (x - 12) / cw;
    let row = (y - 12) / ch;
    if col >= cols.max(1) {
        return None;
    }
    let idx = (row * cols.max(1) + col) as usize;
    if idx < len { Some(idx) } else { None }
}

/// Switcher selection step with wraparound.
pub fn switch_step(sel: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if forward {
        (sel + 1) % len
    } else {
        (sel + len - 1) % len
    }
}

/// 2026-12-28 real-HW defect: window animations came from a
/// corner / screen centre, not the app's Dock icon. The Dock
/// publishes resting icon RECTS (_MARKHOR_DOCK_ICON_RECTS,
/// "key\tx\ty\tw\th" lines); these pure helpers parse and
/// resolve them. Identity matching is normalised the same
/// way the Dock groups windows, with a browser-family
/// fallback so a PWA window animates from its browser's icon.
pub type IconRect = (i32, i32, i32, i32);

pub fn parse_dock_icon_rects(text: &str) -> Vec<(String, IconRect)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(k), Some(xs), Some(ys), Some(ws), Some(hs)) =
            (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
        else { continue };
        if k.is_empty() {
            continue;
        }
        if let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
            xs.trim().parse::<i32>(),
            ys.trim().parse::<i32>(),
            ws.trim().parse::<i32>(),
            hs.trim().parse::<i32>(),
        ) {
            if w > 0 && h > 0 {
                out.push((k.to_string(), (x, y, w, h)));
            }
        }
    }
    out
}

/// Centres payload ("key\tx\ty", older Dock) -> rects of
/// `size` px around each centre, so a WM/Dock version skew
/// still animates from the icon, never a corner.
pub fn parse_dock_icon_centres(text: &str, size: i32) -> Vec<(String, IconRect)> {
    let size = size.max(1);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(k), Some(xs), Some(ys)) = (parts.next(), parts.next(), parts.next())
        else { continue };
        if k.is_empty() {
            continue;
        }
        if let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>()) {
            out.push((k.to_string(), (x - size / 2, y - size / 2, size, size)));
        }
    }
    out
}

fn identity_tokens(s: &str) -> Vec<String> {
    let mut toks: Vec<String> = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if toks.len() >= 3
        && matches!(toks[0].as_str(), "org" | "com" | "io" | "net" | "dev" | "app")
    {
        return vec![toks.pop().unwrap()];
    }
    toks
}

fn norm_identity(s: &str) -> String {
    identity_tokens(s).concat()
}

fn browser_family(s: &str) -> Option<&'static str> {
    let toks = identity_tokens(s);
    let joined = toks.concat();
    if (joined.starts_with("crx") && joined.len() > 8)
        || (toks.first().map(|t| t.as_str()) == Some("chrome")
            && toks.iter().any(|t| t == "default" || t == "profile"))
    {
        return Some("chromium");
    }
    if joined.starts_with("ffpwa") {
        return Some("firefox");
    }
    for t in &toks {
        match t.as_str() {
            "firefox" | "librewolf" | "waterfox" | "floorp" | "zen" => {
                return Some("firefox")
            }
            "chromium" | "chrome" | "brave" | "edge" | "vivaldi" | "opera"
            | "arc" | "thorium" => return Some("chromium"),
            _ => {}
        }
    }
    match joined.as_str() {
        "googlechromestable" | "chromiumbrowser" | "bravebrowser"
        | "microsoftedgestable" | "vivaldistable" => Some("chromium"),
        "firefoxesr" | "mozillafirefox" => Some("firefox"),
        _ => None,
    }
}

/// Resolve a window's Dock icon rect: exact normalised
/// identity (class, then instance) first, then any rect of
/// the same browser family (PWA -> browser icon). None when
/// the Dock has no tile for the app.
pub fn dock_rect_for_identity(
    rects: &[(String, IconRect)],
    instance: &str,
    class: &str,
) -> Option<IconRect> {
    for want in [class, instance] {
        let want = norm_identity(want);
        if want.is_empty() {
            continue;
        }
        if let Some((_, r)) = rects.iter().find(|(k, _)| norm_identity(k) == want) {
            return Some(*r);
        }
    }
    let fam = browser_family(class).or_else(|| browser_family(instance))?;
    rects
        .iter()
        .find(|(k, _)| browser_family(k) == Some(fam))
        .map(|(_, r)| *r)
}

/// Fallback animation origin when the Dock has no icon for
/// the app: a rect centred in the Dock bar itself (bottom
/// centre of the screen, icon-sized) — never a screen
/// corner and never the bare bottom edge.
#[cfg_attr(not(test), allow(dead_code))] // bottom-edge wrapper, exercised by unit tests
pub fn fallback_dock_rect(
    screen_w: i32,
    screen_h: i32,
    icon: i32,
    padding: i32,
    dot_row: i32,
    bottom_margin: i32,
) -> IconRect {
    fallback_dock_rect_edge("bottom", screen_w, screen_h, icon, padding, dot_row, bottom_margin)
}

/// R11: the fallback origin must sit in the Dock bar on the
/// edge the user actually put it (dock.toml position =
/// bottom|left|right|top, Xfce-grade customisation). The old
/// bottom-centre-only fallback sent minimise/open animations
/// to the bottom edge for left/right/top Docks — the same
/// "animation from the wrong place" defect class as the
/// corner origin, one customisation step later.
pub fn fallback_dock_rect_edge(
    edge: &str,
    screen_w: i32,
    screen_h: i32,
    icon: i32,
    padding: i32,
    dot_row: i32,
    margin: i32,
) -> IconRect {
    let icon = icon.max(1);
    let pad = padding.max(0);
    let thickness = icon + 2 * pad + dot_row.max(0);
    let margin = margin.max(0);
    match edge {
        "left" => (margin + pad, (screen_h - icon) / 2, icon, icon),
        "right" => (screen_w - margin - thickness + pad, (screen_h - icon) / 2, icon, icon),
        "top" => ((screen_w - icon) / 2, margin + pad, icon, icon),
        _ => ((screen_w - icon) / 2,
              screen_h - margin - thickness + pad, icon, icon),
    }
}

/// R11: resolve a modal-transient chain iteratively with a
/// visited set. `child_of(w)` returns w's topmost modal
/// dialog, if any. The old recursive focus() redirect looped
/// forever (stack overflow = WM death) on a modal cycle —
/// two windows each WM_TRANSIENT_FOR the other, both modal,
/// which a buggy/hostile client can declare freely since
/// transient_for is client-supplied. A cycle resolves to the
/// first repeated window instead of recursing.
/// R151 ICCCM focus delivery. WM_HINTS input=False means
/// the client does not want keyboard focus set on it:
/// with WM_TAKE_FOCUS it takes focus itself (to a
/// subwindow), without it the window is raise-only and
/// keys must stay where they were. Forcing
/// set_input_focus on such windows (some Java/palette
/// apps) breaks their internal focus model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusDelivery { SetFocus, TakeFocusMsg, RaiseOnly }

pub fn focus_delivery(input_hint: bool, take_focus: bool) -> FocusDelivery {
    if input_hint { FocusDelivery::SetFocus }
    else if take_focus { FocusDelivery::TakeFocusMsg }
    else { FocusDelivery::RaiseOnly }
}

/// Parse WM_HINTS input flag: flags bit 0 (InputHint)
/// gates the second 32-bit field. Absent/short property
/// or flag clear = input wanted (the common case).
pub fn wm_hints_input(vals: &[u32]) -> bool {
    if vals.len() < 2 || vals[0] & 1 == 0 { return true; }
    vals[1] != 0
}

/// R152 restore-geometry stack. Maximise/tile and
/// fullscreen each remember the rect they replaced, in
/// SEPARATE slots: one shared slot meant maximise ->
/// fullscreen -> exit fullscreen -> unmaximise restored
/// nothing (fullscreen overwrote the pre-maximise rect,
/// exit consumed it) and the window stayed maximised-
/// sized with maximised=false.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RestoreStack {
    /// Pre-maximise / pre-tile normal rect.
    pub normal: Option<(i32, i32, u32, u32)>,
    /// Rect fullscreen replaced (may be the maximised rect).
    pub pre_fs: Option<(i32, i32, u32, u32)>,
}

impl RestoreStack {
    pub fn enter_normal_state(&mut self, cur: (i32, i32, u32, u32)) {
        if self.normal.is_none() { self.normal = Some(cur); }
    }
    pub fn exit_normal_state(&mut self) -> Option<(i32, i32, u32, u32)> {
        self.normal.take()
    }
    pub fn enter_fullscreen(&mut self, cur: (i32, i32, u32, u32)) {
        self.pre_fs = Some(cur);
    }
    pub fn exit_fullscreen(&mut self) -> Option<(i32, i32, u32, u32)> {
        self.pre_fs.take()
    }
}

pub fn modal_chain_target<F: Fn(u32) -> Option<u32>>(start: u32, child_of: F) -> u32 {
    let mut seen: Vec<u32> = vec![start];
    let mut cur = start;
    while let Some(next) = child_of(cur) {
        if next == cur || seen.contains(&next) {
            return cur;
        }
        seen.push(next);
        cur = next;
    }
    cur
}

/// One interpolation step between frame rects at eased
/// progress `e` (0..=1), integer-rounded so every animation
/// frame lands on whole pixels (fractional geometry is what
/// made borders shimmer/pixelate mid-animation).
pub fn lerp_rect(
    from: (i32, i32, u32, u32),
    to: (i32, i32, u32, u32),
    e: f64,
) -> (i32, i32, u32, u32) {
    let e = e.clamp(0.0, 1.0);
    let li = |f: i32, t: i32| f + ((t - f) as f64 * e).round() as i32;
    let lu = |f: u32, t: u32| {
        (f as f64 + (t as f64 - f as f64) * e).round().max(1.0) as u32
    };
    (li(from.0, to.0), li(from.1, to.1), lu(from.2, to.2), lu(from.3, to.3))
}

/// Mac-like geometry-animation duration (2026-12-29 owner
/// round): minimise/restore/maximise/fullscreen/open run
/// 300–450 ms. The token defaults (window 240 ms, minimise
/// 340 ms) and the reduced/governor shortening used to land
/// maximise at ~130–240 ms — a jump, not an animation — on
/// exactly the slow/remote machines where each presented
/// frame is precious. A longer, frame-paced run presents
/// MORE steps there, not fewer. 0 stays 0: Reduce Motion /
/// animations-off is instant, always.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn mac_anim_duration_ms(base: u64) -> u64 {
    if base == 0 {
        0
    } else {
        base.clamp(300, 450)
    }
}

/// Ease-out cubic for geometry animations: fast departure,
/// gentle settle into the Dock icon / maximised rect (the
/// macOS feel). Endpoints exact, monotonic on [0,1].
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn anim_ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// One animation frame rect at progress `t` (0..=1).
/// Non-genie: every component lerps on the same ease-out, so
/// maximise grows smoothly to the maximised rect, minimise
/// shrinks into the Dock icon rect, and restore is the exact
/// reverse. Genie (Magic Lamp approximation): width/x funnel
/// on a smoothstep while the height squash is delayed to the
/// last 65%, bottom-anchored. Both shapes hit `from` at t=0
/// and `to` at t=1 EXACTLY (no final snap), and every
/// component moves monotonically toward its target, on whole
/// pixels (fractional geometry pixelates borders).
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn anim_rect(
    from: (i32, i32, u32, u32),
    to: (i32, i32, u32, u32),
    t: f64,
    genie: bool,
) -> (i32, i32, u32, u32) {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 {
        return from;
    }
    if t == 1.0 {
        return to;
    }
    if !genie {
        return lerp_rect(from, to, anim_ease(t));
    }
    let ss = |u: f64| u * u * (3.0 - 2.0 * u);
    let ew = ss(t);
    let eh = ss(((t - 0.35) / 0.65).clamp(0.0, 1.0));
    let w = (from.2 as f64 + (to.2 as f64 - from.2 as f64) * ew).round().max(1.0) as u32;
    let h = (from.3 as f64 + (to.3 as f64 - from.3 as f64) * eh).round().max(1.0) as u32;
    let x = from.0 + ((to.0 - from.0) as f64 * ew).round() as i32;
    let bottom_from = from.1 + from.3 as i32;
    let bottom_to = to.1 + to.3 as i32;
    let bottom = bottom_from + ((bottom_to - bottom_from) as f64 * eh).round() as i32;
    (x, bottom - h as i32, w, h)
}

/// Foreign screen-locker identity (2026-12-29: a light-locker
/// window stranded on login, non-closable). Matched on
/// normalised WM_CLASS class/instance so "Light-locker",
/// "light_locker" and "org.xfce.ScreenSaver" style variants
/// all count; a settings UI ("light-locker-settings") does
/// not. Markhor has its own lock; a foreign locker's window
/// is dismissed, never framed/focused/task-listed.
pub fn is_foreign_locker_identity(class: &str, instance: &str) -> bool {
    const LOCKERS: &[&str] = &[
        "lightlocker",
        "xfce4screensaver",
        "gnomescreensaver",
        "xscreensaver",
        "matescreensaver",
        "cinnamonscreensaver",
        "kscreenlocker",
        "screensaver",
        "i3lock",
        "slock",
        "swaylock",
    ];
    for raw in [class, instance] {
        let norm: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if norm.ends_with("settings") {
            continue;
        }
        // Exact, or reverse-DNS tail (org.xfce.xfce4screensaver).
        if LOCKERS.iter().any(|l| norm == *l || norm.ends_with(l)) {
            return true;
        }
    }
    false
}

/// Background window types: splash/utility/toolbar palettes
/// and anything asking to skip the taskbar. These must not
/// steal focus on map and must not appear in the Dock/task
/// list (2026-12-29 background non-closable windows); they
/// stay framed and closable, and a user click still focuses
/// them. Pure over the type flags the WM read from X.
/// r100fix1 (owner: indicator windows — ibus, KDE Connect —
/// appear as separate small windows on login, can't close,
/// only minimise): tray/indicator-only identity. These apps
/// belong in the menu-bar tray (panel SNI host), never as
/// task windows: the WM classifies their framed windows
/// background + starts them hidden (iconic); a tray Activate
/// / _NET_ACTIVE_WINDOW restores them, and their close
/// button hides instead of sending a WM_DELETE they ignore.
/// Settings/setup UIs of the same families stay real windows.
pub fn is_indicator_identity(class: &str, instance: &str, role: &str) -> bool {
    let role_norm = norm_identity(role);
    if matches!(role_norm.as_str(),
        "tray" | "indicator" | "applet" | "statusicon" | "systray")
    {
        return true;
    }
    for raw in [class, instance] {
        let toks = identity_tokens(raw);
        if toks.is_empty() { continue; }
        let joined = toks.concat();
        if joined.ends_with("setup") || joined.ends_with("settings")
            || joined.ends_with("preferences") || joined.ends_with("manager")
        {
            continue;
        }
        const TOKENS: &[&str] = &[
            "ibus", "fcitx", "fcitx5", "indicator", "ayatana",
            "appindicator", "kdeconnect", "blueman", "pasystray",
            "systray", "statusicon", "udiskie", "solaar",
            // R115: tray families the Dock already hid but
            // the WM still framed as task windows.
            "tray", "caffeine", "redshift", "gammastep", "openrgb",
        ];
        if toks.iter().any(|t| TOKENS.contains(&t.as_str())) {
            return true;
        }
        // Glued daemon names: ibus-ui-gtk3, nm-applet,
        // kdeconnect-indicator, xfce4-...-plugin panels.
        const PREFIXES: &[&str] = &[
            "ibus", "fcitx", "indicator", "ayatana", "kdeconnect",
            "nmapplet", "networkmanagerapplet",
        ];
        if PREFIXES.iter().any(|p| joined.starts_with(p)) {
            return true;
        }
        if joined == "nmapplet" || joined.ends_with("applet")
            && (joined.starts_with("nm") || joined.starts_with("blueman")
                || joined.starts_with("pasystray"))
        {
            return true;
        }
    }
    false
}

/// R115: an XEmbed tray icon window carries
/// _KDE_NET_WM_SYSTEM_TRAY_WINDOW_FOR naming its owner.
/// Without an XEmbed tray host such windows mapped as tiny
/// framed task windows. Presence of the property (any
/// value) is tray-only identity, whatever the class says.
/// Pure over the property-presence flag the WM read.
pub fn is_tray_embed_window(has_tray_for_property: bool) -> bool {
    has_tray_for_property
}

/// r100fix1 (owner: fullscreen apps override the top
/// panel): fullscreen fills the monitor BELOW the menu
/// bar (and inside a side panel), never over it. Bottom
/// strut (Dock reserve) is not subtracted — the Dock
/// overlays/auto-hides as designed. Pure.
pub fn fullscreen_rect(
    mon: (i32, i32, i32, i32),
    insets: (i32, i32, i32), // left, right, top (panel edges)
) -> (i32, i32, u32, u32) {
    let (x, y, w, h) = mon;
    let (l, r, t) = (insets.0.max(0), insets.1.max(0), insets.2.max(0));
    (
        x + l,
        y + t,
        (w - l - r).max(1) as u32,
        (h - t).max(1) as u32,
    )
}

pub fn is_background_window(
    splash: bool,
    utility: bool,
    toolbar: bool,
    skip_taskbar: bool,
) -> bool {
    splash || utility || toolbar || skip_taskbar
}

/// r300fix2 (owner item 9, Mochi): is this BOUNDING shape a
/// silhouette (a desktop pet clipped to its own outline inside
/// a mostly-transparent canvas) rather than a window rectangle
/// with rounded corners / a GTK shadow margin? A silhouette
/// must not get the rectangular frame drop shadow or the
/// rounded-corner mask — the rect shadow around the pet's
/// transparent canvas was the black shadow box. Rounded/CSD
/// windows keep >80% of their rect; a pet keeps far less.
/// Rects are (x, y, w, h); overlaps only inflate the area, so
/// the test stays conservative (never strips a real window's
/// shadow on overlapping shape rects).
pub fn silhouette_shape(rects: &[(i32, i32, u32, u32)], w: u32, h: u32) -> bool {
    if w == 0 || h == 0 || rects.is_empty() {
        return false;
    }
    if rects.len() == 1 && rects[0] == (0, 0, w, h) {
        return false; // unshaped full rectangle
    }
    let area: u64 = rects.iter().map(|r| r.2 as u64 * r.3 as u64).sum();
    area * 5 < w as u64 * h as u64 * 4 // < 80% of the rect
}

/// Hung-client policy (round-4 audit): after a close
/// request, a client that advertised _NET_WM_PING but
/// never ponged within the threshold is not responding —
/// offer Force Quit instead of the old silent geometry
/// restore loop. A pong means the app is alive and
/// refused (save prompt): never offer to kill it on the
/// ping path. Clients without ping support get the
/// dialog only on a second close attempt shortly after a
/// refused one (`close_refused_recently`), and even then
/// killing requires an explicit Force Quit click.
pub fn hung_dialog_due(elapsed_ms: u64, ping_advertised: bool, ponged: bool, threshold_ms: u64) -> bool {
    ping_advertised && !ponged && elapsed_ms >= threshold_ms
}

pub fn close_refused_recently(since_refused_ms: Option<u64>) -> bool {
    matches!(since_refused_ms, Some(ms) if ms <= 20_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silhouette_shape_pet_vs_window() {
        // Unshaped / empty: not a silhouette.
        assert!(!silhouette_shape(&[(0, 0, 210, 210)], 210, 210));
        assert!(!silhouette_shape(&[], 210, 210));
        // Pet in a 210x210 canvas: body+bubble strips ~30%.
        assert!(silhouette_shape(
            &[(60, 40, 90, 20), (45, 60, 120, 90), (70, 150, 70, 30)],
            210, 210));
        // Rounded-corner / GTK shadow-margin window: ~95% kept.
        assert!(!silhouette_shape(&[(12, 12, 776, 576)], 800, 600));
        assert!(!silhouette_shape(
            &[(10, 0, 780, 600), (0, 10, 800, 580)], 800, 600));
    }

    #[test]
    fn indicator_identities_are_tray_only() {
        assert!(is_indicator_identity("Ibus-ui-gtk3", "ibus-ui-gtk3", ""));
        assert!(is_indicator_identity("kdeconnect-indicator", "kdeconnect-indicator", ""));
        assert!(is_indicator_identity("org.kde.kdeconnect", "kdeconnect", ""));
        assert!(is_indicator_identity("Indicator-sound", "indicator-sound", ""));
        assert!(is_indicator_identity("Nm-applet", "nm-applet", ""));
        assert!(is_indicator_identity("Blueman-applet", "blueman-applet", ""));
        assert!(is_indicator_identity("Anything", "anything", "tray"));
        // Settings/manager UIs and real apps stay windows.
        assert!(!is_indicator_identity("Ibus-setup", "ibus-setup", ""));
        assert!(!is_indicator_identity("Blueman-manager", "blueman-manager", ""));
        assert!(!is_indicator_identity("Firefox", "firefox", ""));
        assert!(!is_indicator_identity("Google-chrome", "google-chrome", ""));
        // R115 tray families + XEmbed property.
        assert!(is_indicator_identity("Caffeine", "caffeine", ""));
        assert!(is_indicator_identity("Redshift-gtk", "redshift-gtk", ""));
        assert!(is_tray_embed_window(true));
        assert!(!is_tray_embed_window(false));
    }

    #[test]
    fn fullscreen_stays_below_panel() {
        // 1920x1080, 28px top panel: fills below it.
        assert_eq!(fullscreen_rect((0, 0, 1920, 1080), (0, 0, 28)),
                   (0, 28, 1920, 1052));
        // Side panel + top panel.
        assert_eq!(fullscreen_rect((0, 0, 1920, 1080), (64, 0, 28)),
                   (64, 28, 1856, 1052));
        // No panel: whole monitor.
        assert_eq!(fullscreen_rect((1920, 0, 1280, 800), (0, 0, 0)),
                   (1920, 0, 1280, 800));
    }

    #[test]
    fn dock_icon_rect_parsing_and_identity_resolution() {
        let rects = parse_dock_icon_rects(
            "firefox\t100\t900\t54\t54\nFirefox\t100\t900\t54\t54\n             org.mozilla.firefox\t100\t900\t54\t54\n             google-chrome\t200\t900\t54\t54\nbad\tx\ty\t0\t0\n\n");
        assert_eq!(rects.len(), 4);
        // Exact class, normalised desktop id, instance.
        assert_eq!(dock_rect_for_identity(&rects, "firefox", "Firefox"),
                   Some((100, 900, 54, 54)));
        assert_eq!(dock_rect_for_identity(&rects, "navigator", "org.mozilla.firefox"),
                   Some((100, 900, 54, 54)));
        // PWA window -> its browser's icon rect.
        assert_eq!(
            dock_rect_for_identity(&rects, "crx_abcdefghijklmnop",
                                   "chrome-abcdefghijklmnop-Default"),
            Some((200, 900, 54, 54)));
        // Unknown app: None (caller uses the Dock-centre fallback).
        assert_eq!(dock_rect_for_identity(&rects, "gimp", "Gimp"), None);
        // Centres payload still resolves to an icon rect.
        let centres = parse_dock_icon_centres("gimp\t127\t927\n", 54);
        assert_eq!(dock_rect_for_identity(&centres, "gimp", "Gimp"),
                   Some((100, 900, 54, 54)));
    }

    #[test]
    fn fallback_origin_is_dock_centre_never_corner() {
        // 1920x1080, icon 54, padding 8, dot row 10, margin 6:
        // rect centred horizontally, inside the Dock bar.
        let (x, y, w, h) = fallback_dock_rect(1920, 1080, 54, 8, 10, 6);
        assert_eq!((w, h), (54, 54));
        assert_eq!(x + w / 2, 960);
        assert!(y > 1080 - 100 && y + h <= 1080 - 6, "y={y}");
        assert!(x > 0 && y > 0, "never a corner");
    }

    #[test]
    fn lerp_rect_integer_frames_and_endpoints() {
        let from = (100, 900, 54, 54);
        let to = (200, 100, 800, 600);
        assert_eq!(lerp_rect(from, to, 0.0), from);
        assert_eq!(lerp_rect(from, to, 1.0), to);
        let mid = lerp_rect(from, to, 0.5);
        assert_eq!(mid, (150, 500, 427, 327));
        // Out-of-range progress clamps.
        assert_eq!(lerp_rect(from, to, 2.0), to);
        assert_eq!(lerp_rect(from, to, -1.0), from);
    }

    #[test]
    fn anim_duration_mac_range_reduce_motion_instant() {
        assert_eq!(mac_anim_duration_ms(0), 0, "Reduce Motion stays instant");
        assert_eq!(mac_anim_duration_ms(240), 300, "window token floored");
        assert_eq!(mac_anim_duration_ms(132), 300, "governor-shortened floored");
        assert_eq!(mac_anim_duration_ms(340), 340, "minimise token unchanged");
        assert_eq!(mac_anim_duration_ms(900), 450, "capped");
    }

    #[test]
    fn anim_rect_endpoints_monotonic_maximise_minimise_restore() {
        // Maximise: window rect -> maximised (work-area) rect.
        let win = (200, 150, 700, 480);
        let max = (0, 28, 1920, 1000);
        // Minimise: window -> its Dock icon rect; restore reverse.
        let icon = (900, 1010, 54, 54);
        for (from, to, genie) in [
            (win, max, false),
            (max, win, false),   // un-maximise
            (win, icon, false),  // minimise (scale)
            (icon, win, false),  // restore
            (win, (900, 1058, 54, 6), true),  // minimise (genie slit)
            ((900, 1058, 54, 6), win, true),  // restore (genie)
        ] {
            assert_eq!(anim_rect(from, to, 0.0, genie), from, "t=0 exact");
            assert_eq!(anim_rect(from, to, 1.0, genie), to, "t=1 exact, no snap");
            assert_eq!(anim_rect(from, to, -1.0, genie), from);
            assert_eq!(anim_rect(from, to, 2.0, genie), to);
            // Every component monotonic toward its target.
            let mut prev = from;
            for i in 1..=20 {
                let r = anim_rect(from, to, i as f64 / 20.0, genie);
                let mono = |p: i64, c: i64, target: i64| {
                    if target >= p { c >= p && c <= target.max(p) } else { c <= p && c >= target.min(p) }
                };
                assert!(mono(prev.0 as i64, r.0 as i64, to.0 as i64), "x {prev:?}->{r:?}->{to:?}");
                assert!(mono(prev.2 as i64, r.2 as i64, to.2 as i64), "w {prev:?}->{r:?}->{to:?}");
                assert!(mono(prev.3 as i64, r.3 as i64, to.3 as i64), "h {prev:?}->{r:?}->{to:?}");
                if !genie {
                    assert!(mono(prev.1 as i64, r.1 as i64, to.1 as i64), "y {prev:?}->{r:?}->{to:?}");
                }
                prev = r;
            }
            assert_eq!(prev, to);
        }
        // Ease-out: ahead of linear early, exact endpoints,
        // monotonic — the settle is gentle, not a jump.
        assert_eq!(anim_ease(0.0), 0.0);
        assert_eq!(anim_ease(1.0), 1.0);
        assert!(anim_ease(0.25) > 0.25 && anim_ease(0.5) > 0.5);
        let mut last = 0.0;
        for i in 0..=20 {
            let e = anim_ease(i as f64 / 20.0);
            assert!(e >= last && (0.0..=1.0).contains(&e));
            last = e;
        }
    }

    #[test]
    fn foreign_locker_and_background_classification() {
        assert!(is_foreign_locker_identity("Light-locker", "light-locker"));
        assert!(is_foreign_locker_identity("Xfce4-screensaver", ""));
        assert!(is_foreign_locker_identity("org.xfce.ScreenSaver", "xfce4-screensaver"));
        assert!(is_foreign_locker_identity("", "xscreensaver"));
        assert!(!is_foreign_locker_identity("Light-locker-settings", "light-locker-settings"));
        assert!(!is_foreign_locker_identity("Firefox", "firefox"));
        assert!(!is_foreign_locker_identity("markhor-lock", "markhor-lock"));
        assert!(is_background_window(true, false, false, false), "splash");
        assert!(is_background_window(false, true, false, false), "utility");
        assert!(is_background_window(false, false, true, false), "toolbar");
        assert!(is_background_window(false, false, false, true), "skip-taskbar");
        assert!(!is_background_window(false, false, false, false), "normal window");
    }

    #[test]
    fn negative_drag_never_wraps_to_huge() {
        // The QEMU bug: drag the west edge past the east edge.
        assert_eq!(clamp_size(-300, -50, 1, 1, u32::MAX, u32::MAX, 1280, 664), (240, 160));
    }

    #[test]
    fn hints_and_max_box_both_bind() {
        // Hint minimum wins over the default floor.
        assert_eq!(clamp_size(100, 100, 420, 300, u32::MAX, u32::MAX, 1280, 664), (420, 300));
        // Hint maximum binds below the work area.
        assert_eq!(clamp_size(2000, 2000, 1, 1, 800, 500, 1280, 664), (800, 500));
        // No hints: the work area is the max box.
        assert_eq!(clamp_size(9999, 9999, 1, 1, u32::MAX, u32::MAX, 1280, 664), (1280, 664));
        // A minimum larger than the screen still fits the screen.
        assert_eq!(clamp_size(2000, 2000, 1600, 900, u32::MAX, u32::MAX, 1280, 664), (1280, 664));
    }

    #[test]
    fn restored_rect_clamps_to_current_screen() {
        // Saved on a big monitor, restored on 1280x720
        // (work area y=28 h=692, titlebar 28).
        let r = clamp_rect((1800, 900, 1400, 800), 1, 1, u32::MAX, u32::MAX, (0, 28, 1280, 692), 28);
        assert_eq!(r, (0, 56, 1280, 664));
        // Ordinary saved rect survives untouched.
        let r = clamp_rect((200, 150, 700, 480), 420, 300, u32::MAX, u32::MAX, (0, 28, 1280, 692), 28);
        assert_eq!(r, (200, 150, 700, 480));
        // Partly off the right/bottom edge is pulled back in.
        let r = clamp_rect((1100, 600, 700, 480), 1, 1, u32::MAX, u32::MAX, (0, 28, 1280, 692), 28);
        assert_eq!(r, (580, 240, 700, 480));
    }

    #[test]
    fn governor_degrades_by_measured_paint() {
        // R23 warm-up: one huge first paint must not mark
        // the machine slow.
        let mut warm = Governor::default();
        warm.note_paint(90.0);
        assert!(!warm.slow() && !warm.very_slow());
        assert_eq!(warm.interval_ms(16), 16);
        assert!(warm.shadows_during_motion());
        let mut g = Governor::default();
        assert_eq!(g.interval_ms(16), 16);
        assert_eq!(g.duration_ms(240), 240);
        assert!(g.shadows_during_motion());
        for _ in 0..20 {
            g.note_paint(22.0);
        }
        assert!(g.slow() && !g.very_slow());
        assert_eq!(g.interval_ms(16), 22);
        assert_eq!(g.duration_ms(240), 180);
        assert!(!g.shadows_during_motion());
        for _ in 0..30 {
            g.note_paint(60.0);
        }
        assert!(g.very_slow());
        assert_eq!(g.interval_ms(16), 33, "never below 30 fps (2026-12-30)");
        assert_eq!(g.duration_ms(240), 132);
        assert_eq!(g.duration_ms(0), 0, "motion off stays off");
        // No-op paints must not whitewash a slow machine.
        let ema = g.paint_ema_ms;
        g.note_paint(0.1);
        assert_eq!(g.paint_ema_ms, ema);
    }

    #[test]
    fn switcher_wraps_both_ways() {
        assert_eq!(switch_step(0, 3, true), 1);
        assert_eq!(switch_step(2, 3, true), 0);
        assert_eq!(switch_step(0, 3, false), 2);
        assert_eq!(switch_step(0, 0, true), 0);
    }
}

// --- Mac-resemblance batch 3 ---------------------------------------------

/// What the green traffic light does (macOS semantics):
/// plain click = full screen, Option(Alt)+click = zoom
/// (maximise/restore). In full screen, either exits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GreenAction {
    Fullscreen(bool),
    Zoom(bool),
}

pub fn green_action(alt: bool, maximised: bool, fullscreen: bool) -> GreenAction {
    if fullscreen {
        GreenAction::Fullscreen(false)
    } else if alt {
        GreenAction::Zoom(!maximised)
    } else {
        GreenAction::Fullscreen(true)
    }
}

/// Drag-to-top maximise: a titlebar drag released with the
/// pointer at (or above) the work-area top edge maximises.
/// `slack` px of tolerance below the edge still counts.
pub fn drag_top_maximise(root_y: i32, work_top: i32, slack: i32) -> bool {
    root_y <= work_top + slack.max(0)
}

/// R265 drag-to-edge tiling zone: pointer pushed to a
/// work-area edge during a titlebar drag. Top maximises
/// (existing behaviour), left/right tile to that half
/// (macOS Sequoia drag-to-edge). Corners read as top
/// first — maximise wins the corner, as on macOS.
pub fn drag_tile_zone(root_x: i32, root_y: i32, work: (i32, i32, u32, u32)) -> Option<&'static str> {
    let (ax, ay, aw, _ah) = work;
    if drag_top_maximise(root_y, ay, 2) {
        Some("maximise")
    } else if root_x <= ax + 2 {
        Some("left")
    } else if root_x >= ax + aw as i32 - 3 {
        Some("right")
    } else {
        None
    }
}

/// R265 tiling preview rect: the tile/maximise target
/// inset by `inset` so the preview reads as a target,
/// not the window itself. Pure.
pub fn tile_preview_rect(target: (i32, i32, u32, u32), inset: i32) -> (i32, i32, u32, u32) {
    let (x, y, w, h) = target;
    let i = inset.max(0);
    (x + i, y + i,
     w.saturating_sub((2 * i) as u32).max(1),
     h.saturating_sub((2 * i) as u32).max(1))
}

/// One window as Stage Manager grouping sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct StageWindow {
    pub id: u32,
    pub class: String,
    pub desktop: u32,
    pub minimised: bool,
    pub above: bool,
    /// R24: fullscreen / background palette / modal /
    /// transient — never stage-hidden, and focusing one
    /// never takes the stage (a file dialog hid every
    /// other app; focusing a normal window minimised a
    /// fullscreen video in another app).
    pub exempt: bool,
}

/// Group window ids by app class (first-seen order), the
/// Stage Manager group model: one group per app.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn stage_groups(windows: &[StageWindow]) -> Vec<(String, Vec<u32>)> {
    let mut groups: Vec<(String, Vec<u32>)> = Vec::new();
    for w in windows {
        match groups.iter_mut().find(|(c, _)| *c == w.class) {
            Some((_, ids)) => ids.push(w.id),
            None => groups.push((w.class.clone(), vec![w.id])),
        }
    }
    groups
}

/// Windows Stage Manager hides when `focused` takes the stage:
/// other apps' visible windows on the same desktop. The
/// focused app's own windows, other desktops, already
/// minimised and always-on-top overlays stay.
pub fn stage_hide_set(windows: &[StageWindow], focused: u32) -> Vec<u32> {
    let Some(f) = windows.iter().find(|w| w.id == focused) else {
        return Vec::new();
    };
    if f.exempt {
        return Vec::new();
    }
    windows
        .iter()
        .filter(|w| {
            w.id != focused
                // Empty class is not an app identity: two
                // classless windows are not one group.
                && (f.class.is_empty() || w.class != f.class)
                && w.desktop == f.desktop
                && !w.minimised
                && !w.above
                && !w.exempt
        })
        .map(|w| w.id)
        .collect()
}

#[cfg(test)]
mod stage_tests {
    use super::*;

    fn w(id: u32, class: &str) -> StageWindow {
        StageWindow { id, class: class.into(), desktop: 0, minimised: false, above: false, exempt: false }
    }

    #[test]
    fn green_button_mac_semantics() {
        assert_eq!(green_action(false, false, false), GreenAction::Fullscreen(true));
        assert_eq!(green_action(true, false, false), GreenAction::Zoom(true));
        assert_eq!(green_action(true, true, false), GreenAction::Zoom(false));
        assert_eq!(green_action(false, false, true), GreenAction::Fullscreen(false));
        assert_eq!(green_action(true, false, true), GreenAction::Fullscreen(false));
    }

    #[test]
    fn drag_to_top_edge() {
        assert!(drag_top_maximise(28, 28, 2));
        assert!(drag_top_maximise(30, 28, 2));
        assert_eq!(drag_tile_zone(640, 28, (0, 28, 1280, 744)), Some("maximise"));
        assert_eq!(drag_tile_zone(1, 400, (0, 28, 1280, 744)), Some("left"));
        assert_eq!(drag_tile_zone(1279, 400, (0, 28, 1280, 744)), Some("right"));
        assert_eq!(drag_tile_zone(640, 400, (0, 28, 1280, 744)), None);
        assert_eq!(tile_preview_rect((0, 28, 640, 744), 8), (8, 36, 624, 728));
        assert!(!drag_top_maximise(31, 28, 2));
        assert!(drag_top_maximise(0, 28, 2));
    }

    #[test]
    fn hung_client_policy() {
        assert!(hung_dialog_due(5_000, true, false, 5_000));
        assert!(hung_dialog_due(9_000, true, false, 5_000));
        assert!(!hung_dialog_due(4_999, true, false, 5_000), "still within grace");
        assert!(!hung_dialog_due(9_000, true, true, 5_000), "pong = alive, save prompt");
        assert!(!hung_dialog_due(9_000, false, false, 5_000), "no ping protocol, no verdict");
        assert!(close_refused_recently(Some(0)));
        assert!(close_refused_recently(Some(20_000)));
        assert!(!close_refused_recently(Some(20_001)));
        assert!(!close_refused_recently(None));
    }

    #[test]
    fn fallback_origin_follows_dock_edge() {
        // 1920x1080, icon 54, padding 8, dot row 10, margin 6.
        let b = fallback_dock_rect_edge("bottom", 1920, 1080, 54, 8, 10, 6);
        assert_eq!(b, fallback_dock_rect(1920, 1080, 54, 8, 10, 6));
        let l = fallback_dock_rect_edge("left", 1920, 1080, 54, 8, 10, 6);
        assert_eq!(l.0, 14);
        assert_eq!(l.1 + l.3 / 2, 540, "centred vertically in the left bar");
        let r = fallback_dock_rect_edge("right", 1920, 1080, 54, 8, 10, 6);
        assert_eq!(r.0 + r.2, 1920 - 6 - 10 - 8, "inside the right bar");
        assert_eq!(r.1 + r.3 / 2, 540);
        let t = fallback_dock_rect_edge("top", 1920, 1080, 54, 8, 10, 6);
        assert_eq!(t.1, 14);
        assert_eq!(t.0 + t.2 / 2, 960);
        // Unknown edge = bottom (dock.toml default), never a corner.
        assert_eq!(fallback_dock_rect_edge("diagonal", 1920, 1080, 54, 8, 10, 6), b);
    }

    #[test]
    fn switcher_grid_always_fits_screen() {
        for (n, sw, sh) in [(1, 1920, 1080), (8, 1024, 600), (30, 1024, 600),
                            (60, 1024, 600), (60, 1920, 1080), (16, 800, 480)] {
            let (cols, cw, ch) = switcher_grid(n, sw, sh);
            let rows = (n as i32 + cols - 1) / cols;
            assert!(cols * cw + 24 <= sw - 48, "n={n} {sw}x{sh} card_w={}", cols * cw + 24);
            assert!(rows * ch + 44 <= sh - 48, "n={n} {sw}x{sh} card_h={}", rows * ch + 44);
            assert!(cw >= 64 && ch >= 60);
        }
        // Ordinary counts keep the full-size cell.
        assert_eq!(switcher_grid(6, 1920, 1080), (6, 112, 104));
        assert_eq!(osd_rect((0, 28, 1280, 744)), (530, 692, 220, 64));
        assert_eq!(osd_segments(0), 0);
        assert_eq!(osd_segments(50), 8);
        assert_eq!(osd_segments(100), 16);
        assert_eq!(osd_segments(140), 16);
        assert_eq!(switch_step_grid(1, 10, 4, 1), 5);
        assert_eq!(switch_step_grid(9, 10, 4, 1), 9);
        assert_eq!(switch_step_grid(1, 10, 4, -1), 0);
        assert_eq!(switcher_cell_at(12 + 112 + 5, 12 + 104 + 5, 4, (112, 104), 10), Some(5));
        assert_eq!(switcher_cell_at(5, 50, 4, (112, 104), 10), None);
        assert_eq!(switcher_cell_at(12 + 3 * 112, 12 + 2 * 104, 4, (112, 104), 10), None);
    }

    #[test]
    fn modal_chain_cycle_terminates() {
        // A -> B -> C: lands on C.
        let child = |w: u32| match w { 1 => Some(2), 2 => Some(3), _ => None };
        assert_eq!(modal_chain_target(1, child), 3);
        // Cycle A <-> B: terminates on B, no recursion.
        let cyc = |w: u32| match w { 1 => Some(2), 2 => Some(1), _ => None };
        assert_eq!(modal_chain_target(1, cyc), 2);
        // Self-transient and no dialog: stays.
        assert_eq!(modal_chain_target(7, |w| Some(w)), 7);
        assert_eq!(modal_chain_target(7, |_| None), 7);
    }

    #[test]
    fn stage_grouping_and_hide_set() {
        let wins = vec![w(1, "Files"), w(2, "Files"), w(3, "Notes"), w(4, "Notes")];
        assert_eq!(
            stage_groups(&wins),
            vec![("Files".to_string(), vec![1, 2]), ("Notes".to_string(), vec![3, 4])]
        );
        assert_eq!(stage_hide_set(&wins, 1), vec![3, 4]);
        assert_eq!(stage_hide_set(&wins, 3), vec![1, 2]);
        assert!(stage_hide_set(&wins, 99).is_empty());
        // Minimised / above / other-desktop windows stay.
        let mut wins2 = wins.clone();
        wins2[2].minimised = true;
        wins2[3].above = true;
        assert!(stage_hide_set(&wins2, 1).is_empty());
        wins2[3].above = false;
        wins2[3].desktop = 1;
        assert!(stage_hide_set(&wins2, 1).is_empty());
        // R24: exempt windows stay; exempt focus hides
        // nothing; classless windows are not one group.
        let mut wins3 = vec![w(1, "Files"), w(2, "Video"), w(3, ""), w(4, "")];
        wins3[1].exempt = true;
        assert_eq!(stage_hide_set(&wins3, 1), vec![3, 4]);
        assert!(stage_hide_set(&wins3, 2).is_empty());
        assert_eq!(stage_hide_set(&wins3, 3), vec![1, 4]);
    }
}

// ── Redesign Phase 3 (§3.4/§3.7/§6.1 shell spec) ──────────

/// Easing families named by §3.7. One implementation, used
/// by every geometry animation so minimise/maximise/open
/// cannot drift into different feels per call site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    OutCubic,
    InCubic,
    InOutCubic,
}

pub fn ease(e: Ease, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match e {
        Ease::OutCubic => 1.0 - (1.0 - t).powi(3),
        Ease::InCubic => t * t * t,
        Ease::InOutCubic => {
            if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
        }
    }
}

/// §3.7 duration + easing for one geometry animation kind.
/// `token_ms` is the user's Motion token already scaled by
/// animation_scale / reduced profile; `token_default_ms` is
/// that token's shipped default, so a user who set motion
/// 2x slower gets every spec duration 2x, and token 0
/// (Reduce Motion / animations off) stays instant — never
/// a spec duration smuggled past the user's setting.
/// Spec bases: open 200 ease-out, minimise genie 500 /
/// scale 350 ease-in-out, restore 450 / 320 ease-out,
/// maximise 350 ease-in-out, full-screen 450 ease-in-out.
pub fn spec_motion_ms(kind: &str, genie: bool, token_ms: u64, token_default_ms: u64) -> (u64, Ease) {
    let (base, e) = match kind {
        // 2026-12-30: open 200 ms at the 2-3 presented
        // frames a weak box manages read as NO animation;
        // 280 ms ease-out is the macOS window-open feel
        // and survives a 30 fps cap with visible travel.
        "open" => (280, Ease::OutCubic),
        "close" => (170, Ease::InCubic),
        "minimise" if genie => (500, Ease::InOutCubic),
        "minimise" => (350, Ease::InOutCubic),
        "restore" if genie => (450, Ease::OutCubic),
        "restore" => (320, Ease::OutCubic),
        "fullscreen" => (450, Ease::InOutCubic),
        // maximise / zoom / tile and anything else geometric.
        _ => (350, Ease::InOutCubic),
    };
    if token_ms == 0 || token_default_ms == 0 {
        return (0, e);
    }
    let scaled = (base as f64 * token_ms as f64 / token_default_ms as f64).round() as u64;
    (scaled.max(1), e)
}

/// Close-animation target: shrink toward the centre to
/// 82% (macOS close is a quick centre zoom-out, not a
/// trip to the Dock). Pure.
pub fn close_target_rect(from: (i32, i32, u32, u32)) -> (i32, i32, u32, u32) {
    let w = ((from.2 as f64 * 0.82).round() as u32).max(1);
    let h = ((from.3 as f64 * 0.82).round() as u32).max(1);
    (from.0 + (from.2 as i32 - w as i32) / 2,
     from.1 + (from.3 as i32 - h as i32) / 2, w, h)
}

/// Client offset inside an animating frame (2026-12-30
/// owner (18): CSD headerbar controls "stretch, come
/// from top toward bottom"). The client is frozen at
/// full size and clipped by the frame; anchored at the
/// top-left the headerbar revealed first and content
/// poured downward. Centre-anchoring reveals the
/// window centre-out (macOS zoom), controls at natural
/// size throughout. Minimise anchors bottom-centre so
/// the window pours into its Dock icon. Returns the
/// client (x, y) inside the frame; y includes titlebar.
pub fn anim_client_offset(
    frame: (u32, u32), client: (u32, u32), tb: i32, minimise: bool,
) -> (i32, i32) {
    let x = (frame.0 as i32 - client.0 as i32) / 2;
    let inner_h = frame.1 as i32 - tb;
    let y = if minimise {
        tb + inner_h - client.1 as i32
    } else {
        tb + (inner_h - client.1 as i32) / 2
    };
    (x, y)
}

/// anim_rect with an explicit easing family. Genie keeps its
/// funnel shape (width smoothstep, delayed height squash,
/// bottom-anchored) but the master progress runs through
/// `e` first, so genie is ease-in-out per §3.7 instead of
/// the old ease-out-for-everything.
pub fn anim_rect_eased(
    from: (i32, i32, u32, u32),
    to: (i32, i32, u32, u32),
    t: f64,
    genie: bool,
    e: Ease,
) -> (i32, i32, u32, u32) {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 {
        return from;
    }
    if t == 1.0 {
        return to;
    }
    let p = ease(e, t);
    if !genie {
        return lerp_rect(from, to, p);
    }
    let ss = |u: f64| u * u * (3.0 - 2.0 * u);
    let ew = ss(p);
    let eh = ss(((p - 0.35) / 0.65).clamp(0.0, 1.0));
    let w = (from.2 as f64 + (to.2 as f64 - from.2 as f64) * ew).round().max(1.0) as u32;
    let h = (from.3 as f64 + (to.3 as f64 - from.3 as f64) * eh).round().max(1.0) as u32;
    let x = from.0 + ((to.0 - from.0) as f64 * ew).round() as i32;
    let bottom_from = from.1 + from.3 as i32;
    let bottom_to = to.1 + to.3 as i32;
    let bottom = bottom_from + ((bottom_to - bottom_from) as f64 * eh).round() as i32;
    (x, bottom - h as i32, w, h)
}

/// One horizontal strip of a Magic Lamp (genie) snapshot
/// warp: source rows [src_y0, src_y1) as fractions of the
/// snapshot height, painted into dst rect (screen coords).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GenieStrip {
    pub src_y0: f64,
    pub src_y1: f64,
    pub dst: (f64, f64, f64, f64),
}

/// Magic Lamp strip geometry (r300fix batch3, owner:
/// animations none work as preview shows). The Settings
/// preview draws a funnel: the window top stays wide
/// while the bottom narrows into the Dock icon. The old
/// animation interpolated the FRAME rect with the client
/// frozen inside — content was cropped, never warped, so
/// scale/slide/genie all read as the same crop. The
/// snapshot warp paints `n` horizontal strips; strip i
/// (0 = top) narrows toward the icon width with a delay
/// that grows toward the top, and its x converges on the
/// icon centre the same way, while the whole shape's
/// bottom travels to the icon and the height squashes
/// late. At t=0 strips tile `from` exactly; at t=1 every
/// strip sits inside `to`. Pure; preview == this math.
pub fn genie_strips(
    from: (i32, i32, u32, u32),
    to: (i32, i32, u32, u32),
    t: f64,
    n: usize,
) -> Vec<GenieStrip> {
    let t = t.clamp(0.0, 1.0);
    let n = n.max(1);
    let ss = |u: f64| {
        let u = u.clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };
    // Height squash delayed (window pours, then collapses).
    let eh = ss((t - 0.30) / 0.70);
    let h = from.3 as f64 + (to.3 as f64 - from.3 as f64) * eh;
    let bottom_from = from.1 as f64 + from.3 as f64;
    let bottom_to = to.1 as f64 + to.3 as f64;
    let bottom = bottom_from + (bottom_to - bottom_from) * ss(t);
    let top = bottom - h;
    let from_cx = from.0 as f64 + from.2 as f64 / 2.0;
    let to_cx = to.0 as f64 + to.2 as f64 / 2.0;
    (0..n)
        .map(|i| {
            let f0 = i as f64 / n as f64;
            let f1 = (i + 1) as f64 / n as f64;
            let fm = (f0 + f1) / 2.0;
            // Bottom strips (fm -> 1) narrow first; the top
            // holds its width longest — the funnel.
            let delay = (1.0 - fm) * 0.55;
            let e = ss((t - delay) / (1.0 - delay).max(0.01));
            let w = from.2 as f64 + (to.2 as f64 - from.2 as f64) * e;
            let cx = from_cx + (to_cx - from_cx) * e;
            GenieStrip {
                src_y0: f0,
                src_y1: f1,
                dst: (cx - w / 2.0, top + f0 * h, w.max(1.0), (h / n as f64).max(0.5)),
            }
        })
        .collect()
}

/// Slide effect rect (r300fix batch3): the window keeps
/// its exact size and TRANSLATES toward the Dock edge
/// until it has sunk past it — the preview's same-size
/// outlines offset downward. The old rect interpolation
/// squashed the height to a 6px slit (a crop, not a
/// slide). `to` is the slit rect at the Dock edge; the
/// travel ends with the window's leading edge at the
/// slit's far side. Pure.
pub fn slide_rect(
    from: (i32, i32, u32, u32),
    to: (i32, i32, u32, u32),
    t: f64,
    edge: &str,
) -> (i32, i32, u32, u32) {
    let t = t.clamp(0.0, 1.0);
    let p = t * t * (3.0 - 2.0 * t);
    let lerp = |a: i32, b: i32| a + ((b - a) as f64 * p).round() as i32;
    match edge {
        "left" => (lerp(from.0, to.0 + to.2 as i32 - from.2 as i32), from.1, from.2, from.3),
        "right" => (lerp(from.0, to.0), from.1, from.2, from.3),
        "top" => (from.0, lerp(from.1, to.1), from.2, from.3),
        _ => (from.0, lerp(from.1, to.1 + to.3 as i32 - from.3 as i32), from.2, from.3),
    }
}

/// §3.4 traffic-light cluster geometry, one source for paint
/// and hit-testing: diameter 12, gap 8, group inset 20 from
/// the left edge at spec defaults (tokens may override, the
/// arithmetic may not fork). Returns centres (cx, cy) for
/// close/minimise/full-screen, vertically centred in the
/// titlebar. Inactive windows paint all three grey — that
/// is a colour choice at the call site, geometry identical.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn traffic_centres(diameter: i32, gap: i32, inset: i32, titlebar_h: i32) -> [(f64, f64); 3] {
    let d = diameter.max(1) as f64;
    let cy = titlebar_h.max(1) as f64 / 2.0;
    let first = inset.max(0) as f64 + d / 2.0;
    let step = d + gap.max(0) as f64;
    [(first, cy), (first + step, cy), (first + 2.0 * step, cy)]
}

/// Which traffic light (0 close, 1 minimise, 2 full-screen)
/// a titlebar point hits, with the §3.4 hit area grown to
/// the full gap pitch so adjacent lights never leave dead
/// pixels between them. None outside the cluster band.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn traffic_hit(
    x: i32,
    y: i32,
    diameter: i32,
    gap: i32,
    inset: i32,
    titlebar_h: i32,
) -> Option<usize> {
    if y < 0 || y >= titlebar_h.max(1) {
        return None;
    }
    let pitch = (diameter.max(1) + gap.max(0)) as f64;
    let rel = x as f64 - inset.max(0) as f64 + gap.max(0) as f64 / 2.0;
    if rel < 0.0 {
        return None;
    }
    let idx = (rel / pitch).floor() as usize;
    if idx < 3 && rel < 3.0 * pitch - gap.max(0) as f64 / 2.0 {
        Some(idx)
    } else {
        None
    }
}

/// §3.5/§6.1 Mission Deck thumbnail layout: aspect-true
/// thumbnails (never stretched), 24 px gaps, a 96 px space
/// strip reserved at the top, 24 px page margins (spacing
/// scale). Pure over window sizes so the deck paint and its
/// hit-testing share one layout. Returns one rect per input
/// window, in input order, rows centred as a block.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
pub fn mission_deck_layout(
    sizes: &[(u32, u32)],
    screen_w: i32,
    screen_h: i32,
) -> Vec<(i32, i32, i32, i32)> {
    const GAP: i32 = 24;
    const MARGIN: i32 = 24;
    const STRIP: i32 = 96;
    if sizes.is_empty() || screen_w <= 2 * MARGIN || screen_h <= STRIP + 2 * MARGIN {
        return Vec::new();
    }
    let avail_w = screen_w - 2 * MARGIN;
    let avail_h = screen_h - STRIP - 2 * MARGIN;
    let n = sizes.len() as i32;
    // Column count: near-square grid, widened on wide screens.
    let mut cols = (n as f64).sqrt().ceil() as i32;
    if screen_w > screen_h && n > 2 {
        cols = (cols + 1).min(n);
    }
    cols = cols.max(1);
    let rows = (n + cols - 1) / cols;
    let cell_w = ((avail_w - GAP * (cols - 1)) / cols).max(1);
    let cell_h = ((avail_h - GAP * (rows - 1)) / rows).max(1);
    let grid_w = cols * cell_w + GAP * (cols - 1);
    let grid_h = rows * cell_h + GAP * (rows - 1);
    let ox = (screen_w - grid_w) / 2;
    let oy = STRIP + MARGIN + ((avail_h - grid_h) / 2).max(0);
    sizes
        .iter()
        .enumerate()
        .map(|(i, &(w, h))| {
            let (col, row) = (i as i32 % cols, i as i32 / cols);
            let cx = ox + col * (cell_w + GAP);
            let cy = oy + row * (cell_h + GAP);
            // Contain-fit inside the cell: aspect preserved.
            let scale = (cell_w as f64 / w.max(1) as f64)
                .min(cell_h as f64 / h.max(1) as f64)
                .min(1.0);
            let tw = ((w as f64 * scale).round() as i32).max(1);
            let th = ((h as f64 * scale).round() as i32).max(1);
            (cx + (cell_w - tw) / 2, cy + (cell_h - th) / 2, tw, th)
        })
        .collect()
}

#[cfg(test)]
mod phase3_tests {
    use super::*;

    #[test]
    fn spec_motion_table_and_user_scale() {
        // At token defaults the §3.7 table holds exactly.
        assert_eq!(spec_motion_ms("open", false, 240, 240), (280, Ease::OutCubic));
        assert_eq!(spec_motion_ms("minimise", true, 340, 340), (500, Ease::InOutCubic));
        assert_eq!(spec_motion_ms("minimise", false, 340, 340), (350, Ease::InOutCubic));
        assert_eq!(spec_motion_ms("restore", true, 340, 340), (450, Ease::OutCubic));
        assert_eq!(spec_motion_ms("restore", false, 340, 340), (320, Ease::OutCubic));
        assert_eq!(spec_motion_ms("maximise", false, 240, 240), (350, Ease::InOutCubic));
        assert_eq!(spec_motion_ms("fullscreen", false, 240, 240), (450, Ease::InOutCubic));
        // User motion scale multiplies; zero stays instant.
        assert_eq!(spec_motion_ms("minimise", true, 680, 340).0, 1000);
        assert_eq!(spec_motion_ms("minimise", true, 0, 340).0, 0);
        assert_eq!(spec_motion_ms("open", false, 120, 240).0, 140);
    }

    #[test]
    fn eases_endpoints_and_symmetry() {
        for e in [Ease::OutCubic, Ease::InCubic, Ease::InOutCubic] {
            assert_eq!(ease(e, 0.0), 0.0);
            assert_eq!(ease(e, 1.0), 1.0);
            assert_eq!(ease(e, -1.0), 0.0);
            assert_eq!(ease(e, 2.0), 1.0);
        }
        assert!((ease(Ease::InOutCubic, 0.5) - 0.5).abs() < 1e-9);
        // Ease-in-out maximise: slow start AND slow settle,
        // unlike ease-out which is already >80% at midpoint.
        assert!(ease(Ease::InOutCubic, 0.25) < 0.1);
        assert!(ease(Ease::OutCubic, 0.5) > 0.8);
    }

    #[test]
    fn genie_strips_funnel_like_preview() {
        // r300fix batch3: preview == reality contract.
        let from = (200, 100, 800, 600);
        let to = (590, 740, 60, 6); // slit at Dock icon
        // t=0 tiles the window exactly.
        let s0 = genie_strips(from, to, 0.0, 24);
        assert_eq!(s0.len(), 24);
        for st in &s0 {
            assert!((st.dst.0 - 200.0).abs() < 0.01, "{st:?}");
            assert!((st.dst.2 - 800.0).abs() < 0.01, "{st:?}");
        }
        assert!((s0[0].dst.1 - 100.0).abs() < 0.01);
        assert!((s0[23].dst.1 + s0[23].dst.3 - 700.0).abs() < 0.01);
        // Mid: funnel — top strip wider than bottom strip,
        // widths monotonic top->bottom, bottom travelled
        // toward the icon, height not yet collapsed.
        let sm = genie_strips(from, to, 0.55, 24);
        assert!(sm[0].dst.2 > sm[23].dst.2 + 100.0,
            "top {} bottom {}", sm[0].dst.2, sm[23].dst.2);
        for pair in sm.windows(2) {
            assert!(pair[0].dst.2 >= pair[1].dst.2 - 0.01);
        }
        let mid_bottom = sm[23].dst.1 + sm[23].dst.3;
        assert!(mid_bottom > 700.0 && mid_bottom < 746.0, "{mid_bottom}");
        // t=1: every strip inside the slit.
        let s1 = genie_strips(from, to, 1.0, 24);
        for st in &s1 {
            assert!(st.dst.2 <= 60.01, "{st:?}");
            assert!(st.dst.0 >= 589.0 && st.dst.0 + st.dst.2 <= 651.0, "{st:?}");
        }
        // Restore direction (from slit to window) widens.
        let sr = genie_strips(to, from, 0.55, 24);
        assert!(sr[23].dst.2 > sr[0].dst.2, "restore funnel");
    }

    #[test]
    fn slide_rect_keeps_size_and_translates() {
        let from = (200, 100, 800, 600);
        let slit = (200, 740, 800, 6);
        assert_eq!(slide_rect(from, slit, 0.0, "bottom"), from);
        let mid = slide_rect(from, slit, 0.5, "bottom");
        assert_eq!((mid.2, mid.3), (800, 600), "slide never squashes");
        assert!(mid.1 > 100 && mid.1 < 146, "{mid:?}");
        let end = slide_rect(from, slit, 1.0, "bottom");
        assert_eq!(end.1 + end.3 as i32, 746, "bottom reaches icon bottom");
        assert_eq!(slide_rect(from, (0, 100, 6, 600), 1.0, "left").0, -794);
        assert_eq!(slide_rect(from, (1274, 100, 6, 600), 1.0, "right").0, 1274);
        assert_eq!(slide_rect(from, (200, 28, 800, 6), 1.0, "top").1, 28);
    }

    #[test]
    fn anim_rect_eased_endpoints_monotonic() {
        let from = (100, 100, 800, 600);
        let to = (0, 28, 1920, 1000);
        for genie in [false, true] {
            assert_eq!(anim_rect_eased(from, to, 0.0, genie, Ease::InOutCubic), from);
            assert_eq!(anim_rect_eased(from, to, 1.0, genie, Ease::InOutCubic), to);
            let mut prev_w = from.2;
            for i in 1..20 {
                let r = anim_rect_eased(from, to, i as f64 / 20.0, genie, Ease::InOutCubic);
                assert!(r.2 >= prev_w, "width monotonic genie={genie}");
                prev_w = r.2;
            }
        }
        // Midpoint of an ease-in-out maximise is the true
        // geometric midpoint (interpolation, not a jump).
        let mid = anim_rect_eased(from, to, 0.5, false, Ease::InOutCubic);
        assert!((mid.2 as i32 - 1360).abs() <= 1);
    }

    #[test]
    fn traffic_cluster_spec_geometry() {
        let c = traffic_centres(12, 8, 20, 28);
        assert_eq!(c, [(26.0, 14.0), (46.0, 14.0), (66.0, 14.0)]);
        assert_eq!(traffic_hit(26, 14, 12, 8, 20, 28), Some(0));
        assert_eq!(traffic_hit(46, 14, 12, 8, 20, 28), Some(1));
        assert_eq!(traffic_hit(66, 14, 12, 8, 20, 28), Some(2));
        // Gap pixels belong to the nearer light, no dead zone.
        assert_eq!(traffic_hit(35, 14, 12, 8, 20, 28), Some(0));
        assert_eq!(traffic_hit(37, 14, 12, 8, 20, 28), Some(1));
        assert_eq!(traffic_hit(10, 14, 12, 8, 20, 28), None);
        assert_eq!(traffic_hit(90, 14, 12, 8, 20, 28), None);
        assert_eq!(traffic_hit(26, 28, 12, 8, 20, 28), None);
    }

    #[test]
    fn mission_deck_aspect_true_gap24_strip96() {
        let sizes = vec![(1600, 900), (800, 1200), (1024, 768), (1920, 1080)];
        let rects = mission_deck_layout(&sizes, 1920, 1080);
        assert_eq!(rects.len(), 4);
        for (r, &(w, h)) in rects.iter().zip(&sizes) {
            assert!(r.1 >= 96, "below the 96px space strip: {r:?}");
            assert!(r.0 >= 24 && r.0 + r.2 <= 1920 - 24);
            let want = w as f64 / h as f64;
            let got = r.2 as f64 / r.3 as f64;
            assert!((want - got).abs() < 0.02, "aspect kept {r:?}");
        }
        // No overlaps.
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (rects[i], rects[j]);
                assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1);
            }
        }
        assert!(mission_deck_layout(&[], 1920, 1080).is_empty());
        // A single window is never upscaled past its real size.
        let one = mission_deck_layout(&[(400, 300)], 1920, 1080);
        assert_eq!((one[0].2, one[0].3), (400, 300));
    }
    #[test]
    fn tile_rect_halves_flush_no_seam_gap() {
        // 1024x600, panel 28 -> work (0,28,1024,572), tb 28.
        let work = (0, 28, 1024, 572);
        let l = tile_rect(work, 28, "left", 520, 400, u32::MAX, u32::MAX, (0,0,0,0));
        let r = tile_rect(work, 28, "right", 520, 400, u32::MAX, u32::MAX, (0,0,0,0));
        // Min 520 > half 512: kept, flush with own edge.
        assert_eq!(l, (0, 56, 520, 544));
        assert_eq!(r, (504, 56, 520, 544));
        assert_eq!(r.0 + r.2 as i32, 1024);
        // Odd width: no 1px seam gap, halves sum to work.
        let work = (0, 28, 1023, 571);
        let l = tile_rect(work, 28, "left", 240, 160, u32::MAX, u32::MAX, (0,0,0,0));
        let r = tile_rect(work, 28, "right", 240, 160, u32::MAX, u32::MAX, (0,0,0,0));
        assert_eq!(l.2 + r.2, 1023);
        assert_eq!(l.0 + l.2 as i32, r.0);
        // Top/bottom halves meet at the seam, fill height.
        let t = tile_rect(work, 28, "top", 240, 160, u32::MAX, u32::MAX, (0,0,0,0));
        let b = tile_rect(work, 28, "bottom", 240, 160, u32::MAX, u32::MAX, (0,0,0,0));
        assert_eq!(t.1, 56);
        assert_eq!(t.1 + t.3 as i32, 28 + 571 / 2);
        assert_eq!(b.1, 28 + 571 / 2 + 28);
        assert_eq!(b.1 + b.3 as i32, 28 + 571);
        // CSD: visible rect flush, shadow margin outside it.
        let c = tile_rect((0, 28, 1024, 572), 0, "right", 240, 160,
                          u32::MAX, u32::MAX, (12, 12, 12, 12));
        assert_eq!(c.0 + 12 + (c.2 as i32 - 24), 1024);
        assert_eq!(c.1 + 12, 28);
    }

    #[test]
    fn focus_delivery_honours_input_hint() {
        assert_eq!(focus_delivery(true, false), FocusDelivery::SetFocus);
        assert_eq!(focus_delivery(true, true), FocusDelivery::SetFocus);
        assert_eq!(focus_delivery(false, true), FocusDelivery::TakeFocusMsg);
        assert_eq!(focus_delivery(false, false), FocusDelivery::RaiseOnly);
        assert!(wm_hints_input(&[]));
        assert!(wm_hints_input(&[0, 0])); // flag clear: field meaningless
        assert!(wm_hints_input(&[1, 1]));
        assert!(!wm_hints_input(&[1, 0]));
    }

    #[test]
    fn restore_stack_max_fs_sequence() {
        let normal = (100, 100, 800, 600);
        let maxed = (0, 28, 1280, 772);
        let mut r = RestoreStack::default();
        r.enter_normal_state(normal);          // maximise
        r.enter_fullscreen(maxed);             // fullscreen from maximised
        assert_eq!(r.exit_fullscreen(), Some(maxed));
        assert_eq!(r.exit_normal_state(), Some(normal)); // unmaximise still works
        // Fullscreen from normal, then maximise is refused
        // by the caller; stack stays consistent either way.
        let mut r = RestoreStack::default();
        r.enter_fullscreen(normal);
        assert_eq!(r.exit_fullscreen(), Some(normal));
        assert_eq!(r.exit_normal_state(), None);
    }

    #[test]
    fn cascade_centres_on_ultrawide() {
        // 2560x1080 work area, 920x640 window: near centre,
        // not the old fixed (60, 61) corner.
        let (x, y) = cascade_pos((0, 25, 2560, 1055), 920, 640, 28, 0);
        assert!((700..900).contains(&x), "x={x}");
        assert!((100..300).contains(&y), "y={y}");
        // Window bigger than work area: origin-ish, clamp
        // rect handles the rest.
        let (x, y) = cascade_pos((0, 25, 800, 455), 920, 640, 28, 0);
        assert!(x <= 0 && y >= 53);
    }
}
