// SPDX-License-Identifier: GPL-3.0-or-later
//! r100fix1 (owner: dropdown/picker options instead of
//! plain fields for dates/times in ALL applications):
//! one shared mac-style date picker + time picker modal
//! for Contacts (birthday), Calendar (event dates/times),
//! Reminders (due date/time) and Clock (alarm time).
//! Free text stays only where the value is truly free.
//!
//! Host contract mirrors OpenPanel: paint over the host
//! window, forward press/key while open, act on Outcome.
//! Geometry is one pure function shared by paint and
//! press. The typed field remains beside the picker
//! button in each host (keyboard entry still works);
//! the picker is the primary, discoverable path.

use crate::{Hits, Key, Metrics, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerOutcome {
    Date(i32, u32, u32),
    Time(u32, u32),
    Clear,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Date,
    Time,
}

pub struct Picker {
    kind: Kind,
    title: String,
    /// Date: shown month. Time: chosen hour/minute.
    year: i32,
    month: u32,
    selected: Option<(i32, u32, u32)>,
    hour: u32,
    minute: u32,
    allow_clear: bool,
}

type Rect = (i32, i32, i32, i32);

fn in_rect(r: Rect, x: i32, y: i32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

struct Geom {
    card: Rect,
    prev: Rect,
    next: Rect,
    prev_year: Rect,
    next_year: Rect,
    grid: Rect,
    clear: Rect,
    cancel: Rect,
    done: Rect,
    hour_up: Rect,
    hour_down: Rect,
    min_up: Rect,
    min_down: Rect,
}

const CELL: i32 = 40;

fn geometry(win_w: i32, win_h: i32, m: &Metrics, kind: Kind) -> Geom {
    let pad = m.card_padding.max(12);
    let (card_w, card_h) = match kind {
        Kind::Date => (7 * CELL + 2 * pad, 6 * CELL + 150),
        Kind::Time => (320, 240),
    };
    let card_w = card_w.min(win_w.max(200));
    let card_h = card_h.min(win_h.max(200));
    let cx = ((win_w - card_w) / 2).max(0);
    let cy = ((win_h - card_h) / 2).max(0);
    let btn_h = m.button_height.max(24);
    let footer_y = cy + card_h - pad - btn_h;
    let grid = (cx + pad, cy + pad + 64, 7 * CELL, 6 * CELL);
    Geom {
        card: (cx, cy, card_w, card_h),
        prev: (cx + pad, cy + pad + 28, 36, 28),
        prev_year: (cx + pad + 40, cy + pad + 28, 44, 28),
        next_year: (cx + card_w - pad - 84, cy + pad + 28, 44, 28),
        next: (cx + card_w - pad - 36, cy + pad + 28, 36, 28),
        grid,
        clear: (cx + pad, footer_y, crate::DIALOG_BUTTON_MIN_W, btn_h),
        cancel: (cx + card_w - pad - 2 * crate::DIALOG_BUTTON_MIN_W - m.spacing_sm.max(0), footer_y, crate::DIALOG_BUTTON_MIN_W, btn_h),
        done: (cx + card_w - pad - crate::DIALOG_BUTTON_MIN_W, footer_y, crate::DIALOG_BUTTON_MIN_W, btn_h),
        hour_up: (cx + card_w / 2 - 92, cy + 84, 64, 30),
        hour_down: (cx + card_w / 2 - 92, cy + 150, 64, 30),
        min_up: (cx + card_w / 2 + 28, cy + 84, 64, 30),
        min_down: (cx + card_w / 2 + 28, cy + 150, 64, 30),
    }
}

impl Picker {
    pub fn date(title: &str, initial: Option<(i32, u32, u32)>,
                allow_clear: bool) -> Picker {
        let now = crate::now_local();
        let (y, mo) = initial
            .map(|(y, m, _)| (y, m))
            .unwrap_or((now.date.y, now.date.m));
        Picker {
            kind: Kind::Date,
            title: title.to_string(),
            year: y,
            month: mo.clamp(1, 12),
            selected: initial,
            hour: 9,
            minute: 0,
            allow_clear,
        }
    }

    pub fn time(title: &str, hour: u32, minute: u32) -> Picker {
        Picker {
            kind: Kind::Time,
            title: title.to_string(),
            year: 2000,
            month: 1,
            selected: None,
            hour: hour.min(23),
            minute: minute.min(59),
            allow_clear: false,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// State fingerprint for retained-scene hosts: month/
    /// year stepping and selection must repaint.
    pub fn fingerprint(&self) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.title.hash(&mut h);
        (self.kind as u8).hash(&mut h);
        self.year.hash(&mut h);
        self.month.hash(&mut h);
        self.selected.hash(&mut h);
        self.hour.hash(&mut h);
        self.minute.hash(&mut h);
        h.finish()
    }

    fn step_month(&mut self, delta: i32) {
        let total = self.year * 12 + (self.month as i32 - 1) + delta;
        self.year = total.div_euclid(12);
        self.month = (total.rem_euclid(12) + 1) as u32;
    }

    pub fn press(&mut self, x: i32, y: i32, win_w: i32, win_h: i32,
                 m: &Metrics) -> Option<PickerOutcome> {
        let g = geometry(win_w, win_h, m, self.kind);
        if !in_rect(g.card, x, y) {
            return Some(PickerOutcome::Cancelled);
        }
        if in_rect(g.cancel, x, y) {
            return Some(PickerOutcome::Cancelled);
        }
        if self.allow_clear && in_rect(g.clear, x, y) {
            return Some(PickerOutcome::Clear);
        }
        match self.kind {
            Kind::Date => {
                if in_rect(g.prev, x, y) {
                    self.step_month(-1);
                    return None;
                }
                if in_rect(g.next, x, y) {
                    self.step_month(1);
                    return None;
                }
                if in_rect(g.prev_year, x, y) {
                    self.year -= 1;
                    return None;
                }
                if in_rect(g.next_year, x, y) {
                    self.year += 1;
                    return None;
                }
                if in_rect(g.done, x, y) {
                    return self.selected
                        .map(|(y, mo, d)| PickerOutcome::Date(y, mo, d))
                        .or(Some(PickerOutcome::Cancelled));
                }
                if in_rect(g.grid, x, y) {
                    let col = (x - g.grid.0) / CELL;
                    let row = (y - g.grid.1) / CELL;
                    let first = crate::weekday(self.year, self.month, 1)
                        as i32;
                    let day = row * 7 + col - first + 1;
                    let dim = crate::days_in_month(self.year, self.month)
                        as i32;
                    if (1..=dim).contains(&day) {
                        self.selected =
                            Some((self.year, self.month, day as u32));
                        return Some(PickerOutcome::Date(
                            self.year, self.month, day as u32));
                    }
                }
                None
            }
            Kind::Time => {
                if in_rect(g.hour_up, x, y) {
                    self.hour = (self.hour + 1) % 24;
                } else if in_rect(g.hour_down, x, y) {
                    self.hour = (self.hour + 23) % 24;
                } else if in_rect(g.min_up, x, y) {
                    self.minute = (self.minute + 5) % 60;
                } else if in_rect(g.min_down, x, y) {
                    self.minute = (self.minute + 55) % 60;
                } else if in_rect(g.done, x, y) {
                    return Some(PickerOutcome::Time(
                        self.hour, self.minute));
                }
                None
            }
        }
    }

    pub fn key(&mut self, key: &Key) -> Option<PickerOutcome> {
        match key {
            Key::Escape => Some(PickerOutcome::Cancelled),
            Key::Enter => match self.kind {
                Kind::Date => self.selected
                    .map(|(y, mo, d)| PickerOutcome::Date(y, mo, d)),
                Kind::Time => Some(PickerOutcome::Time(
                    self.hour, self.minute)),
            },
            Key::Left if self.kind == Kind::Date => {
                self.step_month(-1);
                None
            }
            Key::Right if self.kind == Kind::Date => {
                self.step_month(1);
                None
            }
            Key::Up if self.kind == Kind::Time => {
                self.hour = (self.hour + 1) % 24;
                None
            }
            Key::Down if self.kind == Kind::Time => {
                self.hour = (self.hour + 23) % 24;
                None
            }
            _ => None,
        }
    }

    pub fn paint(&self, ctx: &cairo::Context, win_w: i32, win_h: i32,
                 m: &Metrics, t: &Theme) {
        let g = geometry(win_w, win_h, m, self.kind);
        markhor_render::paint_scrim(ctx, 0.0, 0.0,
                                    win_w as f64, win_h as f64);
        markhor_render::fill_rounded(
            ctx, g.card.0 as f64, g.card.1 as f64,
            g.card.2 as f64, g.card.3 as f64, m.card_radius,
            t.colors.c(&t.colors.surface)
                .with_alpha(m.popup_card_alpha(false)));
        markhor_render::stroke_rounded(
            ctx, g.card.0 as f64, g.card.1 as f64,
            g.card.2 as f64, g.card.3 as f64, m.card_radius,
            t.colors.c(&t.colors.border), 1.0);
        let pad = m.card_padding.max(12);
        markhor_render::draw_text_box(
            ctx, (g.card.0 + pad) as f64, (g.card.1 + pad) as f64,
            (g.card.2 - 2 * pad) as f64, &m.font_family,
            m.heading_font_size, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text), &self.title, false);
        let mut hits = Hits::default();
        if self.allow_clear {
            crate::button(ctx, &mut hits, g.clear.0, g.clear.1,
                          g.clear.2, "Clear", false, "picker:clear",
                          m, t);
        }
        crate::button(ctx, &mut hits, g.cancel.0, g.cancel.1,
                      g.cancel.2, "Cancel", false, "picker:cancel",
                      m, t);
        crate::button(ctx, &mut hits, g.done.0, g.done.1, g.done.2,
                      "Done", true, "picker:done", m, t);
        match self.kind {
            Kind::Date => self.paint_date(ctx, &g, m, t),
            Kind::Time => self.paint_time(ctx, &g, m, t),
        }
    }

    fn paint_date(&self, ctx: &cairo::Context, g: &Geom,
                  m: &Metrics, t: &Theme) {
        let mut hits = Hits::default();
        crate::button(ctx, &mut hits, g.prev.0, g.prev.1, g.prev.2,
                      "\u{2039}", false, "picker:prev", m, t);
        crate::button(ctx, &mut hits, g.prev_year.0, g.prev_year.1,
                      g.prev_year.2, "\u{ab}", false,
                      "picker:prev-year", m, t);
        crate::button(ctx, &mut hits, g.next_year.0, g.next_year.1,
                      g.next_year.2, "\u{bb}", false,
                      "picker:next-year", m, t);
        crate::button(ctx, &mut hits, g.next.0, g.next.1, g.next.2,
                      "\u{203a}", false, "picker:next", m, t);
        let heading = format!("{} {}",
            crate::MONTHS[(self.month - 1) as usize], self.year);
        markhor_render::draw_text_box_vcenter(
            ctx, g.card.0 as f64, g.prev.1 as f64,
            g.card.2 as f64, g.prev.3 as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &heading, true);
        for (i, wd) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
            .iter().enumerate()
        {
            markhor_render::draw_text_box_vcenter(
                ctx, (g.grid.0 + i as i32 * CELL) as f64,
                (g.grid.1 - 22) as f64, CELL as f64, 20.0,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary), wd, true);
        }
        let first = crate::weekday(self.year, self.month, 1) as i32;
        let dim = crate::days_in_month(self.year, self.month) as i32;
        let today = crate::now_local().date;
        for day in 1..=dim {
            let idx = first + day - 1;
            let (cx, cy) = (g.grid.0 + (idx % 7) * CELL,
                            g.grid.1 + (idx / 7) * CELL);
            let selected = self.selected
                == Some((self.year, self.month, day as u32));
            let is_today = today.y == self.year
                && today.m == self.month && today.d == day as u32;
            if selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    ctx, (cx + 3) as f64, (cy + 3) as f64,
                    (CELL - 6) as f64, (CELL - 6) as f64,
                    (CELL / 2 - 3) as f64, fill);
            } else if is_today {
                markhor_render::stroke_rounded(
                    ctx, (cx + 3) as f64, (cy + 3) as f64,
                    (CELL - 6) as f64, (CELL - 6) as f64,
                    (CELL / 2 - 3) as f64,
                    t.colors.c(&t.colors.accent), 1.5);
            }
            let ink = if selected {
                t.colors.accent_pair().1
            } else {
                t.colors.c(&t.colors.text)
            };
            markhor_render::draw_text_box_vcenter(
                ctx, cx as f64, cy as f64, CELL as f64, CELL as f64,
                &m.font_family, m.font_size,
                if selected || is_today {
                    markhor_render::Weight::Semibold
                } else {
                    markhor_render::Weight::Normal
                },
                ink, &day.to_string(), true);
        }
    }

    fn paint_time(&self, ctx: &cairo::Context, g: &Geom,
                  m: &Metrics, t: &Theme) {
        let mut hits = Hits::default();
        for (r, label) in [
            (g.hour_up, "+"), (g.hour_down, "\u{2212}"),
            (g.min_up, "+5"), (g.min_down, "\u{2212}5"),
        ] {
            crate::button(ctx, &mut hits, r.0, r.1, r.2, label,
                          false, "picker:step", m, t);
        }
        let label = format!("{:02}:{:02}", self.hour, self.minute);
        markhor_render::draw_text_box_vcenter(
            ctx, g.card.0 as f64, (g.hour_up.1 + 30) as f64,
            g.card.2 as f64, 36.0, &m.font_family,
            m.title_font_size, markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text), &label, true);
        markhor_render::draw_text_box_vcenter(
            ctx, g.card.0 as f64, (g.hour_down.1 + 36) as f64,
            g.card.2 as f64, 20.0, &m.font_family,
            m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            "Hour and minute steppers; Done applies", true);
    }

    /// Geometry log line for proofs (real click points).
    pub fn log_line(&self, win_w: i32, win_h: i32, m: &Metrics)
        -> String
    {
        let g = geometry(win_w, win_h, m, self.kind);
        format!(
            "PICKER kind={} title={:?} card={},{},{},{} \
             done_xy={},{} cancel_xy={},{} grid_xy={},{} \
             hour_up_xy={},{} min_up_xy={},{}",
            match self.kind { Kind::Date => "date", Kind::Time => "time" },
            self.title, g.card.0, g.card.1, g.card.2, g.card.3,
            g.done.0 + g.done.2 / 2, g.done.1 + g.done.3 / 2,
            g.cancel.0 + g.cancel.2 / 2, g.cancel.1 + g.cancel.3 / 2,
            g.grid.0 + CELL / 2, g.grid.1 + CELL / 2,
            g.hour_up.0 + g.hour_up.2 / 2,
            g.hour_up.1 + g.hour_up.3 / 2,
            g.min_up.0 + g.min_up.2 / 2,
            g.min_up.1 + g.min_up.3 / 2,
        )
    }
}

/// Parse a strict YYYY-MM-DD date (picker initial value
/// from a typed field). Pure.
pub fn parse_iso_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let mo: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&mo) {
        return None;
    }
    if d < 1 || d > crate::days_in_month(y, mo) {
        return None;
    }
    Some((y, mo, d))
}

/// Parse HH:MM (24h). Pure.
pub fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let (h, mi) = s.trim().split_once(':')?;
    let h: u32 = h.parse().ok()?;
    let mi: u32 = mi.parse().ok()?;
    if h > 23 || mi > 59 {
        return None;
    }
    Some((h, mi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_date_press_selects_day_and_steps_month() {
        let m = Metrics::default();
        let mut p = Picker::date("Birthday", Some((2026, 12, 31)), true);
        let g = geometry(980, 620, &m, Kind::Date);
        // Next month, then pick the 15th.
        assert_eq!(p.press(g.next.0 + 5, g.next.1 + 5, 980, 620, &m),
                   None);
        assert_eq!((p.year, p.month), (2027, 1));
        let first = crate::weekday(2027, 1, 1) as i32;
        let idx = first + 14;
        let (x, y) = (g.grid.0 + (idx % 7) * CELL + 5,
                      g.grid.1 + (idx / 7) * CELL + 5);
        assert_eq!(p.press(x, y, 980, 620, &m),
                   Some(PickerOutcome::Date(2027, 1, 15)));
        assert_eq!(p.press(g.clear.0 + 5, g.clear.1 + 5, 980, 620, &m),
                   Some(PickerOutcome::Clear));
        assert_eq!(p.press(2, 2, 980, 620, &m),
                   Some(PickerOutcome::Cancelled));
    }

    #[test]
    fn picker_time_steps_and_parsers() {
        let m = Metrics::default();
        let mut p = Picker::time("Alarm", 7, 30);
        let g = geometry(980, 620, &m, Kind::Time);
        assert_eq!(p.press(g.hour_up.0 + 5, g.hour_up.1 + 5,
                           980, 620, &m), None);
        assert_eq!(p.press(g.min_up.0 + 5, g.min_up.1 + 5,
                           980, 620, &m), None);
        assert_eq!(p.press(g.done.0 + 5, g.done.1 + 5, 980, 620, &m),
                   Some(PickerOutcome::Time(8, 35)));
        assert_eq!(parse_iso_date("2026-02-29"), None);
        assert_eq!(parse_iso_date("2024-02-29"), Some((2024, 2, 29)));
        assert_eq!(parse_hhmm("23:59"), Some((23, 59)));
        assert_eq!(parse_hhmm("24:00"), None);
    }
}
