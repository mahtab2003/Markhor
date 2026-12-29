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
        self.paint_ema_ms = if self.paint_ema_ms == 0.0 {
            ms
        } else {
            self.paint_ema_ms * 0.7 + ms * 0.3
        };
    }
    /// A real frame does not fit the 60 fps budget.
    pub fn slow(&self) -> bool {
        self.paint_ema_ms > 14.0
    }
    /// A real frame does not even fit 30 fps.
    pub fn very_slow(&self) -> bool {
        self.paint_ema_ms > 30.0
    }
    /// Frame interval: never ask for frames faster than they
    /// can be painted (that only queues stale work), never
    /// slower than 20 fps while motion runs.
    pub fn interval_ms(&self, base: u64) -> u64 {
        if self.paint_ema_ms == 0.0 {
            return base;
        }
        base.max(self.paint_ema_ms.ceil() as u64).min(50).max(1)
    }
    /// Animation duration under load: shorter, so the user
    /// waits less for a machine that is struggling — but
    /// never instant unless motion is off (0 stays 0).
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
pub fn fallback_dock_rect(
    screen_w: i32,
    screen_h: i32,
    icon: i32,
    padding: i32,
    dot_row: i32,
    bottom_margin: i32,
) -> IconRect {
    let icon = icon.max(1);
    let height = icon + 2 * padding.max(0) + dot_row.max(0);
    let x = (screen_w - icon) / 2;
    let y = screen_h - bottom_margin.max(0) - height + padding.max(0);
    (x, y, icon, icon)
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
pub fn is_background_window(
    splash: bool,
    utility: bool,
    toolbar: bool,
    skip_taskbar: bool,
) -> bool {
    splash || utility || toolbar || skip_taskbar
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(g.interval_ms(16), 50, "never below 20 fps");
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

/// One window as Stage Manager grouping sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct StageWindow {
    pub id: u32,
    pub class: String,
    pub desktop: u32,
    pub minimised: bool,
    pub above: bool,
}

/// Group window ids by app class (first-seen order), the
/// Stage Manager group model: one group per app.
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
    windows
        .iter()
        .filter(|w| {
            w.id != focused
                && w.class != f.class
                && w.desktop == f.desktop
                && !w.minimised
                && !w.above
        })
        .map(|w| w.id)
        .collect()
}

#[cfg(test)]
mod stage_tests {
    use super::*;

    fn w(id: u32, class: &str) -> StageWindow {
        StageWindow { id, class: class.into(), desktop: 0, minimised: false, above: false }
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
        assert!(!drag_top_maximise(31, 28, 2));
        assert!(drag_top_maximise(0, 28, 2));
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
    }
}
