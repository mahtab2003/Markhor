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

#[cfg(test)]
mod tests {
    use super::*;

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
