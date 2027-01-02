// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.19 shared interaction layer: entrance-motion helper,
//! HoverTracker (hover/pressed state, activation on RELEASE,
//! cursor selection), Tab focus traversal, caret blink.
//!
//! Every duration/geometry value comes from markhor-theme metrics
//! tokens; Reduce Motion collapses every duration to 0, which
//! makes Entrance report progress 1.0 immediately (instant).

use crate::{Conn, Hits};
use markhor_theme::{Metrics, MotionKind};
use std::time::Instant;

/// What a hit region is, for cursor + focus purposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitKind {
    Button,
    TextField,
    /// Vertical divider (ew-resize), horizontal (ns-resize).
    DividerV,
    DividerH,
    /// R260: slider/seek track. These abused DividerV
    /// for want of a kind, so every volume/seek/size
    /// slider wore the ew-resize cursor; macOS keeps
    /// the arrow over sliders.
    Slider,
    Drag,
    Busy,
    Plain,
}

impl HitKind {
    pub fn cursor_name(&self) -> &'static str {
        match self {
            HitKind::TextField => "text", // I-beam
            HitKind::DividerV => "ew-resize",
            HitKind::DividerH => "ns-resize",
            HitKind::Drag => "move",
            HitKind::Busy => "wait",
            _ => "left_ptr",
        }
    }
    /// v0.0.20: cursor logical name from theme tokens
    /// (cursor_* metrics), so cursor choice is config, not code.
    pub fn cursor_token<'a>(&self, m: &'a Metrics) -> &'a str {
        match self {
            HitKind::TextField => &m.cursor_text,
            HitKind::DividerV => &m.cursor_divider_v,
            HitKind::DividerH => &m.cursor_divider_h,
            HitKind::Drag => &m.cursor_drag,
            HitKind::Busy => &m.cursor_busy,
            _ => &m.cursor_default,
        }
    }
    pub fn focusable(&self) -> bool {
        matches!(self, HitKind::Button | HitKind::TextField)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControlState {
    pub hovered: bool,
    pub pressed: bool,
    pub disabled: bool,
    pub focused: bool,
}

/// Entrance animation for a popover/overlay surface. Construct
/// with the surface's MotionKind; poll `progress()` each frame
/// and redraw while `!done()`. Under Reduce Motion the
/// duration is the 150 ms cross-fade (§3.7) with zero travel;
/// duration 0 (animations off) is done at construction.
#[derive(Clone)]
pub struct Entrance {
    start: Instant,
    dur_ms: u64,
    label: &'static str,
    /// Frames actually presented (note_frame) + whether the
    /// settled frame already ran. `active()` stays true until
    /// one draw lands AFTER the duration, so a slide always
    /// ends at exact final geometry and ANIM_DONE carries the
    /// real frame count (v0.1.4 stage 2 proof line).
    frames: std::rc::Rc<std::cell::Cell<u32>>,
    settled: std::rc::Rc<std::cell::Cell<bool>>,
    last: std::rc::Rc<std::cell::Cell<Option<Instant>>>,
}

impl Entrance {
    pub fn new(m: &Metrics, kind: MotionKind) -> Entrance {
        // Phase 6 §3.7: Reduce Motion = 150 ms cross-fade
        // (entrance_ms), travel already zeroed via
        // effective_intensity in offset/travel/scale.
        Entrance::make(m.entrance_ms(kind), kind.label())
    }
    /// v0.0.28: entrance honouring the performance profile —
    /// shortened by remote_motion_scale when reduced.
    pub fn new_perf(m: &Metrics, kind: MotionKind, reduced: bool) -> Entrance {
        // v0.1.4 stage 2 (owner: "add animations to
        // everything again"): full-screen surfaces are NOT
        // instant in the reduced profile any more, and the
        // reduced durations are full length (remote_motion_
        // scale 1.0). Cost control is the frame cap
        // (remote_frame_fps) + changed-block presents over
        // cached rasters, not deleting the motion the owner
        // asked for. Comp-off popovers slide their opaque
        // window instead of fading (see slide_window).
        Entrance::make(m.entrance_ms_perf(kind, reduced), kind.label())
    }
    pub fn with_duration(dur_ms: u64) -> Entrance {
        Entrance::make(dur_ms, "custom")
    }
    /// Named duration token (scaled_ms) with a proof label.
    pub fn named(dur_ms: u64, label: &'static str) -> Entrance {
        Entrance::make(dur_ms, label)
    }
    fn make(dur_ms: u64, label: &'static str) -> Entrance {
        Entrance { start: Instant::now(), dur_ms, label,
            frames: std::rc::Rc::new(std::cell::Cell::new(0)),
            settled: std::rc::Rc::new(std::cell::Cell::new(dur_ms == 0)),
            last: std::rc::Rc::new(std::cell::Cell::new(None)) }
    }
    pub fn label(&self) -> &'static str { self.label }
    /// Restart the clock after an expensive first paint
    /// (full-screen surfaces rasterise icons/tiles on frame
    /// 1; without this the duration is spent before the
    /// second frame and the entrance is 2 frames).
    pub fn restart(&mut self) {
        self.start = Instant::now();
        self.last.set(None);
        if self.dur_ms > 0 { self.settled.set(false); }
    }
    pub fn frames(&self) -> u32 { self.frames.get() }
    /// Still needs frames: running, or finished but the
    /// settled draw has not landed yet.
    pub fn active(&self) -> bool { !self.settled.get() }
    /// Call once per presented frame. On the first frame at
    /// or past the duration, logs ANIM_DONE with the real
    /// frame count and measured wall time, then goes quiet
    /// (no idle redraws).
    pub fn note_frame(&self) {
        if self.dur_ms == 0 || self.settled.get() { return; }
        self.frames.set(self.frames.get() + 1);
        self.last.set(Some(Instant::now()));
        if self.done() {
            self.settled.set(true);
            println!("ANIM_DONE kind={} frames={} dur_ms={} measured_ms={}",
                self.label, self.frames.get(), self.dur_ms,
                self.start.elapsed().as_millis());
        }
    }
    /// Frame pacing: true when the next frame is due (or
    /// the settled frame is owed). Event floods must not
    /// turn one animation into hundreds of presents
    /// (stage-1 Dock lesson).
    pub fn due(&self, interval_ms: u64) -> bool {
        self.done() || self.last.get()
            .map(|t| t.elapsed().as_millis() as u64 >= interval_ms)
            .unwrap_or(true)
    }
    /// Remaining travel (px) for a slide of `px` at intensity
    /// 1.0 (banners/Notice Center slide their own width, not
    /// the popover offset).
    pub fn travel(&self, px: f64, m: &Metrics) -> f64 {
        (1.0 - self.progress()) * px * m.effective_intensity()
    }
    pub fn duration_ms(&self) -> u64 {
        self.dur_ms
    }
    /// Raw 0..1 progress.
    pub fn raw(&self) -> f64 {
        if self.dur_ms == 0 {
            return 1.0;
        }
        (self.start.elapsed().as_millis() as f64 / self.dur_ms as f64).min(1.0)
    }
    /// Ease-out cubic progress — fast start, gentle settle,
    /// the macOS popover curve shape.
    pub fn progress(&self) -> f64 {
        let t = self.raw();
        1.0 - (1.0 - t).powi(3)
    }
    pub fn done(&self) -> bool {
        self.raw() >= 1.0
    }
    /// Alpha multiplier for a fade-in entrance.
    pub fn alpha(&self) -> f64 {
        self.progress()
    }
    /// Remaining slide offset (px) for a slide+fade entrance:
    /// starts `popover_entrance_offset` px away, settles to 0.
    pub fn offset(&self, m: &Metrics) -> f64 {
        // v0.1.4: animation_intensity scales the travel
        // (1.0 = designed, 0 = fade only, 1.5 = bigger).
        (1.0 - self.progress()) * m.popover_entrance_offset as f64 * m.effective_intensity()
    }
    /// Current scale for a scale+fade entrance.
    pub fn scale(&self, m: &Metrics) -> f64 {
        let start = 1.0 - (1.0 - m.popover_entrance_scale) * m.effective_intensity();
        start + (1.0 - start) * self.progress()
    }
}

/// v0.1.4 stage 2 comp-off motion: X11 without a compositor
/// has no alpha, so a fading card renders black — the old
/// code therefore made every popover INSTANT comp-off, which
/// is the owner's XRDP path ("add animations to everything
/// again"). The clean alternative is moving the opaque,
/// shaped window itself: no margins, no stale backdrop, one
/// configure per frame, content rasters untouched. Callers
/// pass final position + remaining offset; the settled frame
/// (offset 0) restores exact geometry.
pub fn slide_window(conn: &Conn, win: u32, x: i32, y: i32) {
    
    use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt};
    let _ = conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y));
}

/// Pointer state for one window's hit regions. Feed it motion /
/// press / release with the window's current Hits; it reports
/// hover/pressed state per action, activates ONLY on release
/// over the same enabled region that was pressed (macOS rule),
/// and names the cursor the pointer should wear.
#[derive(Default)]
pub struct HoverTracker {
    pub pointer: Option<(i32, i32)>,
    pressed: Option<String>,
    /// Action currently keyboard-focused (Tab traversal).
    pub focused: Option<String>,
    /// v0.0.20: busy/loading override — while true the cursor
    /// is the busy token everywhere in the window.
    pub busy: bool,
    cursors: Option<markhor_x11::CursorTheme>,
    applied_cursor: String,
    /// r300fix5 perf: cursor tokens cached 1s. theme.metrics()
    /// re-reads + re-parses metrics.toml twice; calling it per
    /// MotionNotify made every new app crawl on hover.
    cursor_metrics: Option<(std::time::Instant, markhor_theme::Metrics)>,
}

impl HoverTracker {
    pub fn new() -> HoverTracker {
        HoverTracker::default()
    }

    /// Pointer moved. Returns true when hover state changed
    /// (caller should redraw).
    pub fn on_motion(&mut self, hits: &Hits, x: i32, y: i32) -> bool {
        let before = self.hovered(hits);
        self.pointer = Some((x, y));
        before != self.hovered(hits) || self.pressed.is_some()
    }
    pub fn on_leave(&mut self) -> bool {
        let had = self.pointer.take().is_some();
        had
    }
    pub fn hovered(&self, hits: &Hits) -> Option<String> {
        self.pointer.and_then(|(x, y)| hits.at(x, y))
    }
    /// Press: record only — NO activation (macOS activates on
    /// release). Returns true if a region took the press.
    pub fn on_press(&mut self, hits: &Hits, x: i32, y: i32) -> bool {
        self.pointer = Some((x, y));
        self.pressed = hits.at(x, y).filter(|a| !hits.is_disabled(a));
        self.pressed.is_some()
    }
    /// Release: activate iff released over the same enabled
    /// region that was pressed. Dragging off cancels.
    pub fn on_release(&mut self, hits: &Hits, x: i32, y: i32) -> Option<String> {
        self.pointer = Some((x, y));
        let pressed = self.pressed.take()?;
        match hits.at(x, y) {
            Some(a) if a == pressed && !hits.is_disabled(&a) => Some(a),
            _ => None,
        }
    }
    pub fn is_pressed(&self, action: &str) -> bool {
        self.pressed.as_deref() == Some(action)
    }
    pub fn state(&self, hits: &Hits, action: &str) -> ControlState {
        ControlState {
            hovered: self.hovered(hits).as_deref() == Some(action),
            pressed: self.is_pressed(action)
                && self.hovered(hits).as_deref() == Some(action),
            disabled: hits.is_disabled(action),
            focused: self.focused.as_deref() == Some(action),
        }
    }
    /// Cursor logical name for the pointer's current region
    /// (I-beam over text fields, resize over dividers, ...).
    pub fn cursor_name(&self, hits: &Hits) -> &'static str {
        if self.busy {
            return "wait";
        }
        match self.pointer {
            Some((x, y)) => hits.kind_at(x, y).cursor_name(),
            None => "left_ptr",
        }
    }
    /// Apply the cursor for the current region to `win` (records
    /// `_MARKHOR_CURSOR`, which proofs assert). No-op when unchanged.
    /// Name comes from the cursor_* theme tokens (live metrics).
    pub fn apply_cursor(&mut self, conn: &Conn, win: u32, hits: &Hits, theme: &markhor_theme::Theme) {
        let stale = self
            .cursor_metrics
            .as_ref()
            .map(|(t, _)| t.elapsed() > std::time::Duration::from_secs(1))
            .unwrap_or(true);
        if stale {
            self.cursor_metrics =
                Some((std::time::Instant::now(), theme.metrics()));
        }
        let m = &self.cursor_metrics.as_ref().unwrap().1;
        let name = if self.busy {
            m.cursor_busy.clone()
        } else {
            match self.pointer {
                Some((x, y)) => hits.kind_at(x, y).cursor_token(&m).to_string(),
                None => m.cursor_default.clone(),
            }
        };
        apply_cursor_name(conn, win, &name, theme, &mut self.cursors, &mut self.applied_cursor);
    }
    /// v0.0.20 Tab traversal + activation as one key step.
    /// detail 23 = Tab (Shift = backwards); Enter/Space activate
    /// the focused non-field control. Returns None when the key
    /// is not a focus key (caller keeps its existing handling,
    /// incl. Escape and text editing in a focused field).
    pub fn focus_key(&mut self, hits: &Hits, detail: u8, state: u16) -> Option<FocusKey> {
        // R5: Alt (8) is a modifier too — Alt+Tab is the
        // window switcher and Alt+Enter an app shortcut;
        // both used to traverse/activate here because only
        // Ctrl/Super were masked out.
        if detail == 23 && state & (4 | 8 | 64) == 0 {
            let action = self.tab(hits, state & 1 != 0)?;
            let kind = hits.kind_of(&action);
            return Some(FocusKey::Moved(action, kind));
        }
        // 36 Return, 104 KP_Enter, 65 Space.
        if (detail == 36 || detail == 104 || detail == 65) && state & (4 | 8 | 64) == 0 {
            if let Some(action) = self.focused.clone() {
                // R5: the focused action must still be ON
                // screen. kind_of() defaults to Plain for a
                // vanished action, so Enter after a page/
                // dialog change activated a control that no
                // longer existed (stale-focus activation).
                if !hits.focus_order().contains(&action) {
                    self.focused = None;
                } else if hits.kind_of(&action) != HitKind::TextField {
                    return Some(FocusKey::Activate(action));
                }
            }
        }
        None
    }
    /// Tab traversal over the focusable, enabled regions in hit
    /// order. Returns the newly focused action.
    pub fn tab(&mut self, hits: &Hits, backwards: bool) -> Option<String> {
        let order = hits.focus_order();
        if order.is_empty() {
            self.focused = None;
            return None;
        }
        let cur = self
            .focused
            .as_ref()
            .and_then(|f| order.iter().position(|a| a == f));
        let next = match cur {
            None => {
                if backwards { order.len() - 1 } else { 0 }
            }
            Some(i) => {
                if backwards {
                    (i + order.len() - 1) % order.len()
                } else {
                    (i + 1) % order.len()
                }
            }
        };
        self.focused = Some(order[next].clone());
        self.focused.clone()
    }
}

/// Outcome of HoverTracker::focus_key (v0.0.20).
#[derive(Debug, Clone, PartialEq)]
pub enum FocusKey {
    /// Tab moved focus; caller focuses the field (kind TextField,
    /// via its act("field:…")) or blurs text editing, then redraws.
    Moved(String, HitKind),
    /// Enter/Space on the focused control; caller dispatches it.
    Activate(String),
}

/// S14-139/140/171: identity of one applied cursor — logical
/// name AND cursor theme AND size. The old guard compared the
/// name alone, so a live theme/size change in Settings was a
/// no-op in every running app (same "left_ptr", old pixels)
/// and the cached CursorTheme was never invalidated either.
/// `applied` is caller-owned scratch (HoverTracker/Settings/
/// Files), so the composite key rides in it; nothing reads it
/// back except this comparison.
pub fn cursor_apply_key(name: &str, cursor_theme: &str, cursor_size: i32) -> String {
    format!("{name}\0{cursor_theme}\0{}", cursor_size.max(1))
}

/// Apply a named cursor to `win`, caching the theme and the last
/// applied (name, theme, size) (records `_MARKHOR_CURSOR` via
/// CursorTheme::apply). Shared by HoverTracker and the own-Hit
/// apps (Settings/Files). A theme/size change re-applies the
/// SAME logical name live and reloads the cached theme.
pub fn apply_cursor_name(
    conn: &Conn,
    win: u32,
    name: &str,
    theme: &markhor_theme::Theme,
    cache: &mut Option<markhor_x11::CursorTheme>,
    applied: &mut String,
) {
    let key = cursor_apply_key(name, &theme.cursor_theme, theme.cursor_size);
    if std::env::var_os("MARKHOR_CURSOR_DEBUG").is_some() {
        eprintln!("CURSOR_APPLY win={win} name={name} theme={} size={} applied={applied:?}",
            theme.cursor_theme, theme.cursor_size);
    }
    if key == *applied {
        return;
    }
    *applied = key;
    if cache.as_ref().map(|c| c.name.as_str()) != Some(theme.cursor_theme.as_str()) {
        *cache = Some(markhor_x11::CursorTheme::load(&theme.cursor_theme));
    }
    let cursors = cache.as_mut().expect("cursor cache just loaded");
    if let Ok(atoms) = markhor_x11::Atoms::load(conn) {
        cursors.apply(conn, win, name, theme.cursor_size.max(1) as u32, &atoms);
    }
}

/// Caret visibility for a focused text field: blinks with the
/// caret_blink_ms half-period token; 0 = steady. `now_ms` is a
/// monotonic millisecond clock (proofs pass synthetic values).
pub fn caret_visible(m: &Metrics, now_ms: u64) -> bool {
    if m.caret_blink_ms == 0 {
        return true;
    }
    (now_ms / m.caret_blink_ms) % 2 == 0
}

pub fn monotonic_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits() -> Hits {
        let mut h = Hits::default();
        h.push(0, 0, 80, 26, "ok");
        h.push_kind(100, 0, 160, 28, "name", HitKind::TextField);
        h.push_disabled(0, 40, 80, 26, "greyed");
        h
    }

    #[test]
    fn activation_on_release_not_press() {
        let h = hits();
        let mut tr = HoverTracker::new();
        assert!(tr.on_press(&h, 10, 10));
        assert!(tr.is_pressed("ok"));
        // Drag off and release: cancelled, no activation.
        assert_eq!(tr.on_release(&h, 400, 400), None);
        // Press + release on the same region: activates.
        assert!(tr.on_press(&h, 10, 10));
        assert_eq!(tr.on_release(&h, 20, 10).as_deref(), Some("ok"));
        // Disabled region never presses or activates.
        assert!(!tr.on_press(&h, 10, 50));
        assert_eq!(tr.on_release(&h, 10, 50), None);
        assert!(tr.state(&h, "greyed").disabled);
    }

    #[test]
    fn hover_and_cursor_kinds() {
        let h = hits();
        let mut tr = HoverTracker::new();
        tr.on_motion(&h, 10, 10);
        assert!(tr.state(&h, "ok").hovered);
        assert_eq!(tr.cursor_name(&h), "left_ptr");
        tr.on_motion(&h, 120, 10);
        assert_eq!(tr.cursor_name(&h), "text"); // I-beam
        assert!(!tr.state(&h, "ok").hovered);
    }

    #[test]
    fn cursor_key_changes_with_theme_and_size() {
        // S14-139/140/171: same logical name must re-apply
        // when only the theme or only the size changes.
        let base = cursor_apply_key("left_ptr", "WhiteSur", 24);
        assert_eq!(base, cursor_apply_key("left_ptr", "WhiteSur", 24));
        assert_ne!(base, cursor_apply_key("left_ptr", "Adwaita", 24));
        assert_ne!(base, cursor_apply_key("left_ptr", "WhiteSur", 28));
        assert_ne!(base, cursor_apply_key("text", "WhiteSur", 24));
    }

    #[test]
    fn tab_traversal_skips_disabled() {
        let h = hits();
        let mut tr = HoverTracker::new();
        assert_eq!(tr.tab(&h, false).as_deref(), Some("ok"));
        assert_eq!(tr.tab(&h, false).as_deref(), Some("name"));
        assert_eq!(tr.tab(&h, false).as_deref(), Some("ok")); // wraps, skips greyed
        assert_eq!(tr.tab(&h, true).as_deref(), Some("name"));
    }

    #[test]
    fn focus_key_tab_and_activate() {
        let h = hits();
        let mut tr = HoverTracker::new();
        // Enter with nothing focused is not a focus key.
        assert_eq!(tr.focus_key(&h, 36, 0), None);
        assert_eq!(
            tr.focus_key(&h, 23, 0),
            Some(FocusKey::Moved("ok".into(), HitKind::Button))
        );
        assert_eq!(tr.focus_key(&h, 36, 0), Some(FocusKey::Activate("ok".into())));
        assert_eq!(tr.focus_key(&h, 65, 0), Some(FocusKey::Activate("ok".into())));
        // Tab to the field: Enter/Space belong to text editing.
        assert_eq!(
            tr.focus_key(&h, 23, 0),
            Some(FocusKey::Moved("name".into(), HitKind::TextField))
        );
        assert_eq!(tr.focus_key(&h, 36, 0), None);
        assert_eq!(tr.focus_key(&h, 65, 0), None);
        // Shift+Tab goes backwards; Ctrl+Tab is not traversal.
        assert_eq!(
            tr.focus_key(&h, 23, 1),
            Some(FocusKey::Moved("ok".into(), HitKind::Button))
        );
        assert_eq!(tr.focus_key(&h, 23, 4), None);
        // R5: Alt+Tab / Alt+Enter are not traversal/activation,
        // KP_Enter activates, and a stale focused action (gone
        // from the hit list after a page change) never fires.
        assert_eq!(tr.focus_key(&h, 23, 8), None);
        assert_eq!(tr.focused.as_deref(), Some("ok"));
        assert_eq!(tr.focus_key(&h, 36, 8), None);
        assert_eq!(tr.focus_key(&h, 104, 0), Some(FocusKey::Activate("ok".into())));
        tr.focused = Some("vanished".into());
        assert_eq!(tr.focus_key(&h, 36, 0), None);
        assert_eq!(tr.focused, None);
        // Busy override wins the cursor everywhere.
        tr.busy = true;
        tr.on_motion(&h, 120, 10);
        assert_eq!(tr.cursor_name(&h), "wait");
        let m = Metrics::default();
        assert_eq!(HitKind::DividerV.cursor_token(&m), "ew-resize");
        assert_eq!(HitKind::Slider.cursor_token(&m), m.cursor_default.as_str());
        assert_eq!(HitKind::Slider.cursor_name(), "left_ptr");
        assert_eq!(HitKind::Drag.cursor_token(&m), "move");
        assert_eq!(HitKind::Busy.cursor_token(&m), "wait");
    }

    #[test]
    fn entrance_reduce_motion_crossfades() {
        // Phase 6 §3.7: Reduce Motion replaces travel with
        // a 150 ms cross-fade (was instant); offset/travel/
        // scale stay at their settled values throughout.
        let mut m = Metrics::default();
        let e = Entrance::new(&m, MotionKind::Menu);
        assert_eq!(e.duration_ms(), 160);
        assert!(!e.done() || e.progress() >= 0.0);
        m.reduce_motion = true;
        let e = Entrance::new(&m, MotionKind::Moonlight);
        assert_eq!(e.duration_ms(), 150);
        assert_eq!(e.offset(&m), 0.0);
        assert_eq!(e.travel(100.0, &m), 0.0);
        assert_eq!(e.scale(&m), 1.0);
        // Animations-off is still instant, no fade.
        m.animations_enabled = false;
        let e = Entrance::new(&m, MotionKind::Moonlight);
        assert_eq!(e.duration_ms(), 0);
        assert!(e.done());
        assert_eq!(e.progress(), 1.0);
    }

    #[test]
    fn entrance_reduced_profile_keeps_full_motion() {
        // comp-off/XRDP must animate too (v0.1.4 stage 2)
        // at FULL duration (r100fix1 owner: animations not
        // as intended — the 0.65x shortening made them
        // read as broken; the frame cap controls cost);
        // off/reduce stay instant; slow speed lengthens.
        let mut m = Metrics::default();
        for k in [MotionKind::Menu, MotionKind::Markpad,
                  MotionKind::MissionDeck, MotionKind::Window,
                  MotionKind::Workspace, MotionKind::Page] {
            assert_eq!(Entrance::new_perf(&m, k, true).duration_ms(),
                       m.motion_ms_perf(k, true), "{k:?}");
            assert!(m.motion_ms_perf(k, true) > 0);
            assert_eq!(m.motion_ms_perf(k, true), m.motion_ms(k));
        }
        m.animation_scale = 2.0; // half speed
        assert_eq!(Entrance::new_perf(&m, MotionKind::Menu, true).duration_ms(), 320);
        m.animation_scale = 1.0;
        m.animations_enabled = false;
        let e = Entrance::new_perf(&m, MotionKind::Markpad, true);
        assert_eq!(e.duration_ms(), 0);
        assert!(!e.active());
        // Frame accounting: active until settled draw.
        m.animations_enabled = true;
        let e = Entrance::named(1, "test");
        std::thread::sleep(std::time::Duration::from_millis(3));
        assert!(e.active());
        e.note_frame();
        assert!(!e.active());
        assert_eq!(e.frames(), 1);
        // Intensity scales travel, not duration.
        let e = Entrance::named(10_000, "test");
        m.animation_intensity = 0.5;
        let lo = e.travel(100.0, &m);
        m.animation_intensity = 1.5;
        assert!(e.travel(100.0, &m) > lo * 2.5);
    }

    #[test]
    fn caret_blink_token() {
        let m = Metrics::default();
        assert!(caret_visible(&m, 0));
        assert!(!caret_visible(&m, m.caret_blink_ms));
        assert!(caret_visible(&m, m.caret_blink_ms * 2));
        let mut steady = Metrics::default();
        steady.caret_blink_ms = 0;
        assert!(caret_visible(&steady, 999_999));
    }
}
