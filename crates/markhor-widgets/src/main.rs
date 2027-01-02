// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-widgets — desktop widgets for Markhor: a stack of translucent
//! ARGB cards at the top-right of the desktop, lowered below normal
//! windows. Toggle via IPC ("widgets" socket: show / hide / toggle)
//! or the panel clock menu.
//!
//! Desktop widgets are configurable in
//! ~/.config/markhor/widgets.toml — Settings -> Desktop & Dock
//! writes it, hand-editing works too: `enabled` (default true)
//! is the master switch and `widgets = ["clock", "calendar",
//! "weather", "reminders", "upnext"]` is the selection in stack
//! order (missing = Clock + Calendar, `[]` = none). The model
//! is markhor_core::widgets, shared with Settings; the file is
//! watched and the stack rebuilds live when it changes, so a
//! switch flip shows or hides cards without a relogin. Master
//! off means no card windows at all, and a config change clears
//! any transient IPC hide so the Settings choice is what the
//! user sees. Ecosystem widgets read the SAME stores as their
//! apps: weather reads markhor-weather's last-good cache, reminders
//! reads reminders.json (due today), upnext reads calendar.json
//! (the next event). Dates use a civil-date algorithm (no date
//! library); "today" for store matching comes from `date` so it is
//! the user's local day, like the apps write it.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_theme::LiveTheme;

type Conn = markhor_x11::Conn;

#[derive(Clone, Copy, PartialEq)]
struct Date {
    y: i32,
    m: u32,
    d: u32,
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as i64;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> Date {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Date {
        y: (if m <= 2 { y + 1 } else { y }) as i32,
        m: m as u32,
        d: d as u32,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn today() -> Date {
    // R268: local date, not UTC — the UTC day rolled
    // over at 05:00 PKT, so the widget showed yesterday
    // every morning until 5am.
    match markhor_core::local_time_parts() {
        Some(p) => Date { y: p.y, m: p.m, d: p.d },
        None => civil_from_days(now_ms() / 86400000),
    }
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)) as u32
}

/// 0 = Monday .. 6 = Sunday.
fn weekday(y: i32, m: u32, d: u32) -> usize {
    let days = days_from_civil(y, m, d);
    // 1970-01-01 was a Thursday (=3 when Monday is 0).
    (((days + 3) % 7 + 7) % 7) as usize
}

// R277: month/weekday names come from appkit (private
// copies here spelled the long date with a comma and a
// padded day, unlike Calendar/Clock).
use markhor_appkit::MONTHS;

/// The four formats the widgets ask for, formatted
/// in-process (perf 2026-12-23: was a `date` subprocess per
/// call — the Clock card forked twice per paint and the
/// geometry pass twice more).
fn date_cmd(fmt: &str) -> String {
    let Some(p) = markhor_core::local_time_parts() else { return String::new() };
    match fmt {
        "+%F" => format!("{:04}-{:02}-{:02}", p.y, p.m, p.d),
        "+%H:%M" => format!("{:02}:{:02}", p.h, p.mi),
        "+%-I:%M %p" => {
            let h12 = match p.h % 12 { 0 => 12, h => h };
            format!("{}:{:02} {}", h12, p.mi, if p.h < 12 { "AM" } else { "PM" })
        }
        "+%A, %e %B" => markhor_appkit::fmt_date_long_short(
            &markhor_appkit::Date { y: p.y, m: p.m, d: p.d }),
        _ => String::new(),
    }
}

fn load_json(path: &std::path::Path) -> serde_json::Value {
    // R25: a multi-MB corrupt store was read+parsed on
    // every minute flip. These files are a few KB.
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 4 * 1024 * 1024 {
        return serde_json::Value::Null;
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(serde_json::Value::Null)
}

// --- Widget kinds --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Clock,
    Calendar,
    Weather,
    Reminders,
    UpNext,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Clock => "clock",
            Kind::Calendar => "calendar",
            Kind::Weather => "weather",
            Kind::Reminders => "reminders",
            Kind::UpNext => "upnext",
        }
    }

    fn from_name(name: &str) -> Option<Kind> {
        match name {
            "clock" => Some(Kind::Clock),
            "calendar" => Some(Kind::Calendar),
            "weather" => Some(Kind::Weather),
            "reminders" => Some(Kind::Reminders),
            "upnext" => Some(Kind::UpNext),
            _ => None,
        }
    }
}

/// Cards the config puts on the desktop: the shared model's
/// effective selection (empty while the master switch is off,
/// empty for an explicit `widgets = []` — the old loader here
/// fell back to Clock + Calendar for `[]`, so the widgets
/// could not be turned off at all).
fn effective_kinds(cfg: &markhor_core::widgets::WidgetsConfig) -> Vec<Kind> {
    cfg.effective()
        .iter()
        .filter_map(|name| Kind::from_name(name))
        .collect()
}

fn cfg_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(markhor_core::config_file("widgets.toml")).ok().and_then(|m| m.modified().ok())
}

/// Open reminders due today (or overdue and still open).
fn todays_reminders() -> Vec<(String, String, bool)> {
    // (title, due_time, overdue)
    let v = load_json(&markhor_core::data_dir().join("reminders.json"));
    let today_str = date_cmd("+%F");
    let mut out = Vec::new();
    if let Some(items) = v.get("items").and_then(|i| i.as_array()) {
        for item in items {
            if item.get("done").and_then(|d| d.as_bool()).unwrap_or(false) {
                continue;
            }
            let due_date = item.get("due_date").and_then(|d| d.as_str()).unwrap_or("");
            if due_date.is_empty() || due_date > today_str.as_str() {
                continue;
            }
            out.push((
                item.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                item.get("due_time").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                due_date < today_str.as_str(),
            ));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// The next calendar event at or after now (today first, then the
/// coming days), as (title, when-label).
fn next_event() -> Option<(String, String)> {
    let v = load_json(&markhor_core::data_dir().join("calendar.json"));
    let today_str = date_cmd("+%F");
    let now_time = date_cmd("+%H:%M");
    let mut candidates: Vec<(String, String, String)> = Vec::new(); // (date, start, title)
    if let Some(events) = v.get("events").and_then(|e| e.as_array()) {
        for e in events {
            let date = e.get("date").and_then(|d| d.as_str()).unwrap_or("").to_string();
            let start = e.get("start").and_then(|s| s.as_str()).unwrap_or("00:00").to_string();
            if date < today_str || (date == today_str && start < now_time) {
                continue;
            }
            candidates.push((date, start, e.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string()));
        }
    }
    candidates.sort();
    let (date, start, title) = candidates.into_iter().next()?;
    let when = if date == today_str {
        format!("Today {}", start)
    } else {
        // Tomorrow? Compare via civil math on the parsed date.
        let parts: Vec<i64> = date.split('-').filter_map(|p| p.parse().ok()).collect();
        let label = if parts.len() == 3 {
            let ev_days = days_from_civil(parts[0] as i32, parts[1] as u32, parts[2] as u32);
            let t = today();
            if ev_days == days_from_civil(t.y, t.m, t.d) + 1 {
                "Tomorrow".to_string()
            } else {
                date.clone()
            }
        } else {
            date.clone()
        };
        format!("{} {}", label, start)
    };
    Some((title, when))
}

/// (location, temp, label, icon, fetched_at) from markhor-weather's
/// last-good cache for one configured location name.
fn weather_for(name: &str, lat: f64, lon: f64) -> Option<(String, f64, String, String, i64)> {
    // R25: same slug the Weather app writes (name+lat+lon).
    let slug = markhor_core::weather_cache_slug(name, lat, lon);
    let cache = markhor_core::home_dir().join(format!(".cache/markhor/weather-{}.json", slug));
    let v = load_json(&cache);
    let fetched_at = v.get("fetched_at").and_then(|f| f.as_i64()).unwrap_or(0);
    let cur = &v["data"]["current"];
    let temp = cur["temperature_2m"].as_f64()?;
    let code = cur["weather_code"].as_i64().unwrap_or(0);
    let (label, icon) = wmo(code);
    Some((name.to_string(), temp, label.to_string(), icon.to_string(), fetched_at))
}

/// ALL configured locations with cache data, in configured order
/// (v0.0.9 item 4 — the widget used to show only the first). Falls
/// Empty when nothing is configured.
fn weather_all() -> Vec<(String, f64, String, String, i64)> {
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("weather.toml"));
    let names: Vec<(String, f64, f64)> = cfg
        .get("locations")
        .and_then(|l| l.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|p| Some((
                    p.get("name").and_then(|n| n.as_str())?.to_string(),
                    p.get("lat").and_then(|n| n.as_f64())?,
                    p.get("lon").and_then(|n| n.as_f64())?,
                )))
                .collect()
        })
        .unwrap_or_default();
    // S13-194: the widget follows the Weather app's units
    // (weather.toml fahrenheit); the cache is always
    // Celsius, conversion happens here, once.
    let fahrenheit = cfg.get("fahrenheit")
        .and_then(|v| v.as_bool()).unwrap_or(false);
    // No hard-coded city: unconfigured shows the widget empty state.
    names.iter().filter_map(|(n, lat, lon)| weather_for(n, *lat, *lon))
        .map(|(name, temp, label, icon, at)| {
            (name, convert_temp(temp, fahrenheit), label, icon, at)
        }).collect()
}

/// Celsius cache value in the user's chosen unit (S13-194).
fn convert_temp(celsius: f64, fahrenheit: bool) -> f64 {
    if fahrenheit { celsius * 9.0 / 5.0 + 32.0 } else { celsius }
}

fn wmo(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("Clear sky", "weather-clear"),
        1 => ("Mainly clear", "weather-few-clouds"),
        2 => ("Partly cloudy", "weather-few-clouds"),
        3 => ("Overcast", "weather-clouds"),
        45 | 48 => ("Fog", "weather-fog"),
        51 | 53 | 55 | 61 | 80 => ("Rain showers", "weather-showers"),
        63 | 65 | 81 | 82 => ("Rain", "weather-showers"),
        56 | 57 | 66 | 67 => ("Freezing rain", "weather-freezing-rain"),
        71 | 73 | 75 | 77 | 85 | 86 => ("Snow", "weather-snow"),
        95 | 96 | 99 => ("Thunderstorm", "weather-storm"),
        _ => ("—", "weather-few-clouds"),
    }
}

/// Widget column geometry (v0.0.31): the stack must never
/// reach the Dock. The column is right-aligned (card right
/// edge 22 px from the screen edge) with a fixed 248 px
/// window, so horizontally it cannot wander; the overlap the
/// owner saw (a widened Dock over the Up Next card's left
/// edge on Space 2) happens when a tall stack descends into
/// the Dock's band. So the stack is laid out only in the
/// band above the Dock's top edge (minus a 12 px margin):
/// widgets that would cross it are not created (logged),
/// rather than sliding under/over the Dock. Pure function:
/// returns the y of each widget that fits, in order.
#[cfg(test)]
fn widget_stack_ys(heights: &[i32], top: i32, dock_top: i32) -> Vec<i32> {
    let limit = dock_top - 4;
    // v0.0.31: shrink the inter-widget gap (12 -> 4) before
    // dropping a widget, so a full stack still fits a short
    // screen above the Dock instead of losing Up Next.
    let total: i32 = heights.iter().sum();
    let gaps = (heights.len() as i32 - 1).max(0);
    let gap = if gaps == 0 { 12 } else { ((limit - top - total) / gaps).clamp(4, 12) };
    let mut ys = Vec::new();
    let mut y = top;
    for &h in heights {
        if y + h > limit {
            break;
        }
        ys.push(y);
        y += h + gap;
    }
    ys
}

/// Indices shown when the stack must shrink: drop Weather,
/// then Reminders, Calendar, Clock — Up Next (the next
/// event) is kept longest, it is the actionable widget.
#[cfg(test)]
fn stack_shown(kinds: &[Kind], heights: &[i32], top: i32, dock_top: i32) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..kinds.len()).collect();
    for drop_kind in [Kind::Weather, Kind::Reminders, Kind::Calendar, Kind::Clock, Kind::UpNext] {
        let hs: Vec<i32> = shown.iter().map(|&i| heights[i]).collect();
        if widget_stack_ys(&hs, top, dock_top).len() == shown.len() { break; }
        if let Some(pos) = shown.iter().position(|&i| kinds[i] == drop_kind) { shown.remove(pos); }
    }
    shown
}

/// S9-008: flow the stack into columns (right column
/// first, then leftwards) instead of silently dropping
/// Weather at 1280x720. Returns (index, column, y) for
/// every card that fits in `max_cols` columns; a card
/// taller than the whole band still gets the band top
/// (never vanishes). Pure.
fn stack_layout(heights: &[i32], top: i32, dock_top: i32,
                max_cols: usize) -> Vec<(usize, usize, i32)> {
    let limit = dock_top - 4;
    let mut out = Vec::new();
    let (mut col, mut y) = (0usize, top);
    for (i, &h) in heights.iter().enumerate() {
        if y > top && y + h > limit {
            if col + 1 >= max_cols.max(1) {
                continue;
            }
            col += 1;
            y = top;
        }
        out.push((i, col, y));
        // 12 px gap, squeezed to 4 when the column is tight
        // is handled by column flow; keep the designed gap.
        y += h + 12;
    }
    out
}

/// v0.0.132 Clock widget bound. Audit: the time and
/// date lines were painted unbounded at fixed y
/// (draw_text at 24,16 at font_size*2.6 and 24,62
/// in the 248-wide card), so at larger customised
/// text sizes the date overlapped the time and ran
/// past the card edge (at font_size 17 the time ink
/// spans y 29..75 and the date ink 67..89 — an 8 px
/// overlap, past the comp-on card bottom at 86 —
/// and today's date measures 239 px wide from x=24,
/// ending at 263 past the 242 card edge; the
/// longest date, "Wednesday, 30 September",
/// measures 289, ending at 313; even at font_size
/// 13 it ends at 247). Now both lines ellipsise
/// into the width left after the spacing_xl right
/// margin (max_w=200, ending at 224), the date y
/// derives from the measured time ink bottom plus
/// the spacing_sm gap, and the card grows so the
/// date ink keeps its spacing_md bottom margin.
/// At the default text size every value is the old
/// one (max_w 200 > the 191 longest date, date_y
/// 62, card_h 92), so the ink is unchanged.
/// Inputs are measured ink extents: time_ink_bottom
/// absolute (origin 16 included), date ink top /
/// bottom relative to the date origin. Returns
/// (max_w, date_y, card_h).
fn clock_widget_geometry(
    card_w: i32,
    x: i32,
    spacing_xl: i32,
    spacing_sm: i32,
    spacing_md: i32,
    time_ink_bottom: i32,
    date_ink_top: i32,
    date_ink_bottom: i32,
) -> (i32, i32, u16) {
    let max_w = (card_w - x - spacing_xl).max(1);
    let date_y = 62.max(time_ink_bottom + spacing_sm - date_ink_top);
    let card_h = 92.max(date_y + date_ink_bottom + spacing_md).max(1) as u16;
    (max_w, date_y, card_h)
}

/// Measured Clock geometry for the live metrics:
/// (max_w, date_y, card_h, time_w, date_w,
/// time_ink_bottom, date_ink_top_abs,
/// date_ink_bottom_abs).
fn clock_geometry(
    m: &markhor_theme::Metrics,
    time: &str,
    date: &str,
) -> (i32, i32, u16, i32, i32, i32, i32, i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (time_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size * 2.6, markhor_render::Weight::Bold, time,
    );
    let (date_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, date,
    );
    let (_, t_ink_y, _, t_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size * 2.6, markhor_render::Weight::Bold, time,
    );
    let (_, d_ink_y, _, d_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, date,
    );
    let time_ink_bottom = 16 + (t_ink_y + t_ink_h).ceil() as i32;
    let date_ink_top = d_ink_y.floor() as i32;
    let date_ink_bottom = (d_ink_y + d_ink_h).ceil() as i32;
    // Card widens for the measured ink like Calendar
    // (round-6 font_size 20: "Wednesday, 30 December"
    // ellipsised to "Wednesday,..." in the fixed 248).
    let card_w = clock_card_width(
        m.spacing_xl, time_w.ceil() as i32, date_w.ceil() as i32);
    let (max_w, date_y, card_h) = clock_widget_geometry(
        card_w, 24, m.spacing_xl, m.spacing_sm, m.spacing_md,
        time_ink_bottom, date_ink_top, date_ink_bottom,
    );
    (
        max_w, date_y, card_h,
        time_w.ceil() as i32, date_w.ceil() as i32,
        time_ink_bottom, date_y + date_ink_top, date_y + date_ink_bottom,
        card_w,
    )
}

/// Clock card width from measured ink: standing 248,
/// wider when time/date need it, capped 400.
fn clock_card_width(spacing_xl: i32, time_w: i32, date_w: i32) -> i32 {
    CARD_W.max(24 + time_w.max(date_w) + spacing_xl).min(400)
}

/// v0.0.133 Weather widget bound. Audit: the primary
/// temperature and location-name lines were painted
/// unbounded at fixed y (draw_text at 84,22 at
/// font_size*2.3 and 22,82 in the 248-wide card), so a
/// long user-configured location name ran past the
/// card edge and under the condition line at 84,84
/// (the real 18-char "Thiruvananthapuram" measures
/// 147 px even at the default text size, ending at
/// 169 across the condition column, and 230 px at
/// font_size 17, ending at 252 past the 242 comp-on
/// card edge); at font_size 17 the name ink 86..109
/// and condition ink 89..109 also ran past the
/// comp-on card bottom at 98 (even at the default
/// text size the condition ink ends at 100). Now the
/// temperature ellipsises into the width left after
/// the spacing_xl right margin (temp_max_w=140,
/// ending at 224) and the name into its column
/// before the condition line minus the spacing_sm
/// gap (name_max_w=54, ending at 76); the name y
/// derives from the measured temperature ink bottom
/// plus the spacing_sm gap (never above the old 82),
/// the condition line keeps its old +2 offset, and
/// the primary block grows so the lower of the
/// name/condition ink keeps its spacing_md bottom
/// margin (default primary_h=112, font_size 17
/// primary_h=121; extra-location rows shift down
/// with it). At the default text size the ink
/// positions are the old ones exactly; only the
/// card is taller. Inputs are measured ink extents:
/// temp_ink_bottom absolute (origin 22 included),
/// name/sub ink top/bottom relative to their
/// origins. Returns (temp_max_w, name_max_w,
/// sub_max_w, name_y, sub_y, primary_h).
/// v0.0.138: the condition line ellipsises into
/// sub_max_w after the spacing_lg right margin
/// (148, ending at 232 like the extra rows)
/// instead of the fixed 150 box ending at 234,
/// only 8 px from the comp-on card edge — the
/// real "Thunderstorm \u{b7} 12m ago" measures
/// 154 px even at the default text size (233 px
/// at font_size 17), so it always ellipsised
/// against that untokenised edge.
fn weather_widget_geometry(
    card_w: i32,
    spacing_xl: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_md: i32,
    temp_ink_bottom: i32,
    name_ink_top: i32,
    name_ink_bottom: i32,
    sub_ink_bottom: i32,
) -> (i32, i32, i32, i32, i32, u16) {
    let temp_max_w = (card_w - 84 - spacing_xl).max(1);
    let name_max_w = (84 - 22 - spacing_sm).max(1);
    let sub_max_w = (card_w - 84 - spacing_lg).max(1);
    let name_y = 82.max(temp_ink_bottom + spacing_sm - name_ink_top);
    let sub_y = name_y + 2;
    let ink_bottom = (name_y + name_ink_bottom).max(sub_y + sub_ink_bottom);
    let primary_h = 104.max(ink_bottom + spacing_md).max(1) as u16;
    (temp_max_w, name_max_w, sub_max_w, name_y, sub_y, primary_h)
}

/// v0.0.138 Weather widget empty state. Audit: the
/// title/hint lines sat at fixed y 30/56 in the
/// fixed 104 px empty card, the hint ellipsised
/// into a fixed 140 px box at 84,56 — it measures
/// 220 px even at the default text size and
/// 336 px at font_size 17, so the one instruction
/// the empty state exists to give ("Open Weather
/// to load the forecast.") always truncated. Now
/// both lines share max_w after the spacing_lg
/// right margin (148, ending at 232) and the hint
/// WRAPS into it (draw_text_multiline, up to 4
/// lines: 2 at the default text size, 3 at
/// font_size 17) instead of truncating; the hint y
/// derives from the measured title ink bottom
/// plus the spacing_sm gap (never above the old
/// 56) and the card grows so the wrapped hint ink
/// keeps its spacing_md bottom margin (never below
/// the old 104; the default card stays 104, the
/// font_size 17 card grows to 138). Inputs are
/// measured ink extents: title_ink_bottom absolute
/// (origin 30 included), hint ink top/bottom
/// relative to the hint origin. Returns (max_w,
/// hint_y, card_h).
fn weather_empty_widget_geometry(
    card_w: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_md: i32,
    title_ink_bottom: i32,
    hint_ink_top: i32,
    hint_ink_bottom: i32,
) -> (i32, i32, u16) {
    let max_w = (card_w - 84 - spacing_lg).max(1);
    let hint_y = 56.max(title_ink_bottom + spacing_sm - hint_ink_top);
    let card_h = 104.max(hint_y + hint_ink_bottom + spacing_md).max(1) as u16;
    (max_w, hint_y, card_h)
}

/// Measured empty-state geometry for the live
/// metrics: (max_w, hint_y, card_h, title_w,
/// hint_w, hint_lines, hint_truncated,
/// title_ink_bottom, hint_ink_top_abs,
/// hint_ink_bottom_abs).
fn weather_empty_geometry(
    m: &markhor_theme::Metrics,
) -> (i32, i32, u16, i32, i32, i32, bool, i32, i32, i32) {
    const HINT: &str = "Open Weather to load the forecast.";
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (title_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Weather",
    );
    let (hint_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, HINT,
    );
    let (_, t_ink_y, _, t_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Weather",
    );
    let max_w = (248 - 84 - m.spacing_lg).max(1);
    let (_hint_h, hint_lines, hint_truncated, h_ink_top, h_ink_bottom) =
        markhor_render::wrapped_text_geometry(
            &ctx, max_w as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, HINT, 4,
        );
    let title_ink_bottom = 30 + (t_ink_y + t_ink_h).ceil() as i32;
    let hint_ink_top = h_ink_top.floor() as i32;
    let hint_ink_bottom = h_ink_bottom.ceil() as i32;
    let (max_w, hint_y, card_h) = weather_empty_widget_geometry(
        248, m.spacing_lg, m.spacing_sm, m.spacing_md,
        title_ink_bottom, hint_ink_top, hint_ink_bottom,
    );
    (
        max_w, hint_y, card_h,
        title_w.ceil() as i32, hint_w.ceil() as i32,
        hint_lines, hint_truncated, title_ink_bottom,
        hint_y + hint_ink_top, hint_y + hint_ink_bottom,
    )
}

/// The primary location snapshot exactly as drawn:
/// (name, temp, sub-label incl. age, icon).
/// §6.1 staleness shown honestly: minutes, then hours, then
/// days, and past 3 hours the data is labelled stale so a
/// dead weather cache never poses as live.
fn stale_label(age_min: i64) -> String {
    let age_min = age_min.max(0);
    if age_min < 2 {
        "just now".to_string()
    } else if age_min < 60 {
        format!("{}m ago", age_min)
    } else if age_min < 180 {
        format!("{}h ago", age_min / 60)
    } else if age_min < 60 * 24 {
        format!("{}h ago · stale", age_min / 60)
    } else {
        format!("{}d ago · stale", age_min / (60 * 24))
    }
}

fn weather_primary(
    all: &[(String, f64, String, String, i64)],
) -> Option<(String, f64, String, String)> {
    all.first().map(|(name, temp, label, icon, fetched_at)| {
        let age_min = ((now_ms() / 1000 - fetched_at) / 60).max(0);
        let sub = if *fetched_at == 0 {
            format!("{} · stale", label)
        } else {
            format!("{} · {}", label, stale_label(age_min))
        };
        (name.clone(), *temp, sub, icon.clone())
    })
}

/// Measured Weather geometry for the live metrics:
/// (temp_max_w, name_max_w, sub_max_w, name_y,
/// sub_y, primary_h, temp_w, name_w, sub_w,
/// temp_ink_bottom, name_ink_top_abs,
/// name_ink_bottom_abs, sub_ink_bottom_abs). With
/// no cached location the primary height is the
/// empty-state card height (weather_empty_geometry,
/// v0.0.138).
fn weather_geometry(
    m: &markhor_theme::Metrics,
    primary: Option<&(String, f64, String, String)>,
) -> (i32, i32, i32, i32, i32, u16, i32, i32, i32, i32, i32, i32, i32) {
    let Some((name, temp, sub, _icon)) = primary else {
        let (temp_max_w, name_max_w, sub_max_w, name_y, sub_y, _) =
            weather_widget_geometry(248, m.spacing_xl, m.spacing_lg, m.spacing_sm, m.spacing_md, 0, 0, 0, 0);
        let empty_h = weather_empty_geometry(m).2;
        return (temp_max_w, name_max_w, sub_max_w, name_y, sub_y, empty_h, 0, 0, 0, 0, 0, 0, 0);
    };
    let temp_text = format!("{:.0}°", temp);
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (temp_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, &temp_text,
    );
    let (name_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, name,
    );
    let (sub_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, sub,
    );
    let (_, t_ink_y, _, t_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, &temp_text,
    );
    let (_, n_ink_y, _, n_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, name,
    );
    let (_, s_ink_y, _, s_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, sub,
    );
    let temp_ink_bottom = 22 + (t_ink_y + t_ink_h).ceil() as i32;
    let name_ink_top = n_ink_y.floor() as i32;
    let name_ink_bottom = (n_ink_y + n_ink_h).ceil() as i32;
    let sub_ink_bottom = (s_ink_y + s_ink_h).ceil() as i32;
    let (temp_max_w, name_max_w, sub_max_w, name_y, sub_y, primary_h) =
        weather_widget_geometry(
            248, m.spacing_xl, m.spacing_lg, m.spacing_sm, m.spacing_md,
            temp_ink_bottom, name_ink_top, name_ink_bottom, sub_ink_bottom,
        );
    (
        temp_max_w, name_max_w, sub_max_w, name_y, sub_y, primary_h,
        temp_w.ceil() as i32, name_w.ceil() as i32, sub_w.ceil() as i32,
        temp_ink_bottom, name_y + name_ink_top,
        name_y + name_ink_bottom, sub_y + sub_ink_bottom,
    )
}


/// v0.0.134 Weather widget extra-location rows.
/// Audit: the compact rows ellipsised into
/// overlapping boxes (name 48+118=166 across the
/// condition label at 160, label 160+66=226 across
/// the centred temperature box 196..230), so a long
/// extra location name/label ran under its
/// neighbours (the real 18-char "Thiruvananthapuram"
/// measures 146 px even at the default text size
/// and 222 px at font_size 17; "Partly cloudy"
/// measures 81/124 px, already past its 66 box at
/// the default size; the temperature itself
/// measures 38 px at font_size 17, past its 34
/// box). Shrinking the boxes in place would leave
/// the label 28 px. Now each extra row is two
/// lines, macOS-list style: icon + name +
/// temperature on the first line, the condition
/// label full-width under the name. The
/// temperature box widens to its measured width
/// (never below the old 34) against the spacing_lg
/// right margin, the name ellipsises into the width
/// before it minus the spacing_sm gap, the label
/// into the full width after the same right
/// margin, and the label y derives from the lower
/// of the name/temperature ink bottoms plus the
/// spacing_xs gap; row_h grows so the label ink
/// keeps its spacing_sm bottom pad. Inputs are
/// measured ink extents relative to each line's
/// origin (name origin y+2, temperature y+1).
/// Returns (name_max_w, label_max_w, temp_x,
/// temp_max_w, label_y, row_h).
fn weather_extra_row_geometry(
    card_w: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_xs: i32,
    temp_w: i32,
    name_ink_bottom: i32,
    temp_ink_bottom: i32,
    label_ink_top: i32,
    label_ink_bottom: i32,
) -> (i32, i32, i32, i32, i32, u16) {
    let temp_cap = (card_w - spacing_lg - 48 - spacing_sm - 1).max(1);
    let temp_max_w = 34.max(temp_w).min(temp_cap).max(1);
    let temp_x = card_w - spacing_lg - temp_max_w;
    let name_max_w = (temp_x - spacing_sm - 48).max(1);
    let label_max_w = (card_w - spacing_lg - 48).max(1);
    let label_y = (2 + name_ink_bottom).max(1 + temp_ink_bottom) + spacing_xs - label_ink_top;
    let row_h = 30.max(label_y + label_ink_bottom + spacing_sm).max(1) as u16;
    (name_max_w, label_max_w, temp_x, temp_max_w, label_y, row_h)
}

/// Measured extra-row geometry for the live metrics
/// and the rows exactly as drawn: (name_max_w,
/// label_max_w, temp_x, temp_max_w, label_y,
/// row_h, widest name_w, widest label_w, widest
/// temp_w, name ink bottom, temp ink bottom, label
/// ink top, label ink bottom) — ink values relative
/// to the row top. With no extra rows the old 30 px
/// row height is reported and nothing is drawn.
fn weather_extra_geometry(
    m: &markhor_theme::Metrics,
    extra: &[(String, f64, String, String)],
) -> (i32, i32, i32, i32, i32, u16, i32, i32, i32, i32, i32, i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (mut name_w, mut label_w, mut temp_w) = (0, 0, 0);
    let (mut n_ink_b, mut t_ink_b) = (0, 0);
    let (mut l_ink_t, mut l_ink_b) = (i32::MAX, 0);
    for (name, temp, label, _icon) in extra {
        let temp_text = format!("{:.0}°", temp);
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, name,
        );
        name_w = name_w.max(w.ceil() as i32);
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, label,
        );
        label_w = label_w.max(w.ceil() as i32);
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &temp_text,
        );
        temp_w = temp_w.max(w.ceil() as i32);
        let (_, iy, _, ih, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, name,
        );
        n_ink_b = n_ink_b.max((iy + ih).ceil() as i32);
        let (_, iy, _, ih, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &temp_text,
        );
        t_ink_b = t_ink_b.max((iy + ih).ceil() as i32);
        let (_, iy, _, ih, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, label,
        );
        l_ink_t = l_ink_t.min(iy.floor() as i32);
        l_ink_b = l_ink_b.max((iy + ih).ceil() as i32);
    }
    if extra.is_empty() {
        l_ink_t = 0;
    }
    let (name_max_w, label_max_w, temp_x, temp_max_w, label_y, row_h) =
        weather_extra_row_geometry(
            248, m.spacing_lg, m.spacing_sm, m.spacing_xs,
            temp_w, n_ink_b, t_ink_b, l_ink_t, l_ink_b,
        );
    (
        name_max_w, label_max_w, temp_x, temp_max_w, label_y, row_h,
        name_w, label_w, temp_w,
        2 + n_ink_b, 1 + t_ink_b, label_y + l_ink_t, label_y + l_ink_b,
    )
}

/// Weather card height: the primary block plus one
/// derived row per extra location, keeping the
/// spacing_md bottom margin under the last row's
/// label ink (the first row starts spacing_sm below
/// the primary block and row_h carries its own
/// spacing_sm bottom pad). No extra rows: the
/// primary block exactly (v0.0.133 geometry).
fn weather_card_h(primary_h: u16, extra_len: usize, row_h: u16, spacing_md: i32) -> u16 {
    if extra_len == 0 {
        primary_h
    } else {
        primary_h + (extra_len as u16) * row_h + spacing_md.max(0) as u16
    }
}

/// v0.0.135 Up Next widget bound. Audit: the card
/// was a fixed 84 px with the header and the when
/// line painted unbounded (draw_text at 20,14 and
/// 20,60 in the 248-wide card; only the title
/// ellipsised, into 208 at 20,36), and the
/// empty-state line unbounded at 20,38. At larger
/// customised text sizes the when ink ran past the
/// comp-on card bottom (at font_size 17 the title
/// ink spans y 40..63 and the when ink 64..82,
/// past the card bottom at 78, with the header ink
/// ending at 34 just above the title ink; even at
/// the default text size the when ink ends at 75,
/// only 3 px above the card bottom), and a long
/// date/time string ran past the card edge. Now
/// header, title, when and empty-state lines all
/// ellipsise into max_w — never wider than the old
/// title box (208, ending at 228) and never closer
/// than the spacing_lg right margin to the card
/// edge — the title y derives from the measured
/// header ink bottom plus the spacing_sm gap
/// (never above the old 36), the when y from the
/// title ink bottom plus the spacing_sm gap
/// (never above the old 60), and the card grows so
/// the when ink keeps its spacing_md bottom
/// margin. At the default text size the ink
/// positions are the old ones exactly; only the
/// card is taller. Inputs are measured ink
/// extents: header_ink_bottom absolute (origin 14
/// included), title/when ink top/bottom relative
/// to their origins. Returns (max_w, title_y,
/// when_y, card_h).
fn upnext_widget_geometry(
    card_w: i32,
    x: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_md: i32,
    header_ink_bottom: i32,
    title_ink_top: i32,
    title_ink_bottom: i32,
    when_ink_top: i32,
    when_ink_bottom: i32,
) -> (i32, i32, i32, u16) {
    let max_w = 208.min(card_w - x - spacing_lg).max(1);
    let title_y = 36.max(header_ink_bottom + spacing_sm - title_ink_top);
    let when_y = 60.max(title_y + title_ink_bottom + spacing_sm - when_ink_top);
    let card_h = 84.max(when_y + when_ink_bottom + spacing_md).max(1) as u16;
    (max_w, title_y, when_y, card_h)
}

/// Empty-state line bound (v0.0.135): its y derives
/// from the header ink bottom plus the spacing_sm
/// gap (never above the old 38) and the card grows
/// so its ink keeps the spacing_md bottom margin
/// (never below the old 84). Returns (empty_y,
/// card_h).
fn upnext_empty_geometry(
    spacing_sm: i32,
    spacing_md: i32,
    header_ink_bottom: i32,
    empty_ink_top: i32,
    empty_ink_bottom: i32,
) -> (i32, u16) {
    let empty_y = 38.max(header_ink_bottom + spacing_sm - empty_ink_top);
    let card_h = 84.max(empty_y + empty_ink_bottom + spacing_md).max(1) as u16;
    (empty_y, card_h)
}

/// Measured Up Next geometry for the live metrics
/// and the event exactly as drawn: (max_w, title_y,
/// when_y, card_h, title_w, when_w,
/// header_ink_bottom, title_ink_top_abs,
/// title_ink_bottom_abs, when_ink_top_abs,
/// when_ink_bottom_abs). With no event, title_y is
/// the empty-state y and the when values are 0.
fn upnext_geometry(
    m: &markhor_theme::Metrics,
    event: Option<&(String, String)>,
) -> (i32, i32, i32, u16, i32, i32, i32, i32, i32, i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (_, h_ink_y, _, h_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, "Up Next",
    );
    let header_ink_bottom = 14 + (h_ink_y + h_ink_h).ceil() as i32;
    let Some((title, when)) = event else {
        let (_, e_ink_y, _, e_ink_h, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "No upcoming events",
        );
        let empty_ink_top = e_ink_y.floor() as i32;
        let empty_ink_bottom = (e_ink_y + e_ink_h).ceil() as i32;
        let (max_w, _, _, _) = upnext_widget_geometry(
            248, 20, m.spacing_lg, m.spacing_sm, m.spacing_md,
            header_ink_bottom, 0, 0, 0, 0,
        );
        let (empty_y, card_h) = upnext_empty_geometry(
            m.spacing_sm, m.spacing_md,
            header_ink_bottom, empty_ink_top, empty_ink_bottom,
        );
        return (
            max_w, empty_y, 0, card_h, 0, 0, header_ink_bottom,
            empty_y + empty_ink_top, empty_y + empty_ink_bottom, 0, 0,
        );
    };
    let (title_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, title,
    );
    let (when_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, when,
    );
    let (_, t_ink_y, _, t_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, title,
    );
    let (_, w_ink_y, _, w_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, when,
    );
    let title_ink_top = t_ink_y.floor() as i32;
    let title_ink_bottom = (t_ink_y + t_ink_h).ceil() as i32;
    let when_ink_top = w_ink_y.floor() as i32;
    let when_ink_bottom = (w_ink_y + w_ink_h).ceil() as i32;
    let (max_w, title_y, when_y, card_h) = upnext_widget_geometry(
        248, 20, m.spacing_lg, m.spacing_sm, m.spacing_md,
        header_ink_bottom, title_ink_top, title_ink_bottom,
        when_ink_top, when_ink_bottom,
    );
    (
        max_w, title_y, when_y, card_h,
        title_w.ceil() as i32, when_w.ceil() as i32,
        header_ink_bottom,
        title_y + title_ink_top, title_y + title_ink_bottom,
        when_y + when_ink_top, when_y + when_ink_bottom,
    )
}

/// The reminder row label exactly as drawn: title
/// plus due time, unless the title alone is long.
fn reminder_label(title: &str, time: &str) -> String {
    if time.is_empty() || title.chars().count() > 18 {
        title.to_string()
    } else {
        format!("{} \u{b7} {}", title, time)
    }
}

/// v0.0.136 Reminders widget bound. Audit: the
/// header and empty-state lines were painted
/// unbounded (draw_text at 20,14 and 20,40 in the
/// 248-wide card), the rows stepped a fixed 22 px
/// and the card was 68 + n*20. At larger customised
/// text sizes the row ink (23 px tall at font_size
/// 17, ink 4..27 relative to the row origin)
/// overlapped the next row's ink by 1 px, the
/// empty-state ink (44..67 at font_size 17) ran
/// past the empty card's comp-on bottom at 62
/// (even at the default text size it ends at 59,
/// only 3 px above the bottom), and a long header
/// ran under the count badge at x=196. Now the
/// header ellipsises into the width before the
/// count column minus the spacing_sm gap
/// (header_max_w=168), the empty-state line into
/// the width after the spacing_lg right margin
/// (empty_max_w=212, ending at 232), and each row
/// label keeps its old 182 box (never closer than
/// the spacing_lg right margin to the card edge);
/// the first content line's y derives from the
/// measured header ink bottom plus the spacing_sm
/// gap (never above the old 40), the row step
/// from the measured row ink height plus the
/// spacing_xs gap (never below the old 22), and
/// the card grows so the last line's ink keeps
/// its spacing_md bottom margin (never below the
/// old 68 + n*20). At the default text size the
/// ink positions and the row card are the old ones
/// exactly; only the empty card is taller. Inputs
/// are measured ink extents: header_ink_bottom
/// absolute (origin 14 included), row/empty ink
/// top/bottom relative to their origins. Returns
/// (header_max_w, empty_max_w, row_max_w,
/// content_y, row_step, card_h).
fn reminders_widget_geometry(
    card_w: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_xs: i32,
    spacing_md: i32,
    n: i32,
    header_ink_bottom: i32,
    row_ink_top: i32,
    row_ink_bottom: i32,
    empty_ink_top: i32,
    empty_ink_bottom: i32,
) -> (i32, i32, i32, i32, i32, u16) {
    let header_max_w = (196 - spacing_sm - 20).min(card_w - 20 - spacing_lg).max(1);
    let empty_max_w = (card_w - 20 - spacing_lg).max(1);
    let row_max_w = 182.min(card_w - 44 - spacing_lg).max(1);
    let content_ink_top = if n == 0 { empty_ink_top } else { row_ink_top };
    let content_y = 40.max(header_ink_bottom + spacing_sm - content_ink_top);
    let row_step = 22.max(row_ink_bottom - row_ink_top + spacing_xs);
    let card_h = if n == 0 {
        68.max(content_y + empty_ink_bottom + spacing_md)
    } else {
        (68 + n * 20).max(content_y + (n - 1) * row_step + row_ink_bottom + spacing_md)
    }
    .max(1) as u16;
    (header_max_w, empty_max_w, row_max_w, content_y, row_step, card_h)
}

/// Measured Reminders geometry for the live metrics
/// and the items exactly as drawn: (header_max_w,
/// empty_max_w, row_max_w, content_y, row_step,
/// card_h, header_w, empty_w, widest row_w,
/// header_ink_bottom, content_ink_top_abs,
/// content_ink_bottom_abs, last_ink_bottom_abs,
/// row_ink_top_rel, row_ink_bottom_rel). With no
/// items the content line is the empty-state line
/// and the row ink values mirror it.
fn reminders_geometry(
    m: &markhor_theme::Metrics,
    items: &[(String, String, bool)],
) -> (i32, i32, i32, i32, i32, u16, i32, i32, i32, i32, i32, i32, i32, i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let (header_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Reminders",
    );
    let (empty_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Nothing due today",
    );
    let (_, h_ink_y, _, h_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Reminders",
    );
    let header_ink_bottom = 14 + (h_ink_y + h_ink_h).ceil() as i32;
    let (_, e_ink_y, _, e_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "Nothing due today",
    );
    let empty_ink_top = e_ink_y.floor() as i32;
    let empty_ink_bottom = (e_ink_y + e_ink_h).ceil() as i32;
    let shown = items.len().min(4);
    let (mut row_w, mut row_ink_top, mut row_ink_bottom) = (0, empty_ink_top, empty_ink_bottom);
    for (title, time, _overdue) in items.iter().take(4) {
        let label = reminder_label(title, time);
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &label,
        );
        row_w = row_w.max(w.ceil() as i32);
    }
    if shown > 0 {
        // Row ink span from the rows alone (the empty
        // line's span only seeds the no-items case).
        let (mut top, mut bottom) = (i32::MAX, 0);
        for (title, time, _overdue) in items.iter().take(4) {
            let label = reminder_label(title, time);
            let (_, iy, _, ih, _, _, _) = markhor_render::text_ink(
                &ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &label,
            );
            top = top.min(iy.floor() as i32);
            bottom = bottom.max((iy + ih).ceil() as i32);
        }
        row_ink_top = top;
        row_ink_bottom = bottom;
    }
    let (header_max_w, empty_max_w, row_max_w, content_y, row_step, card_h) =
        reminders_widget_geometry(
            248, m.spacing_lg, m.spacing_sm, m.spacing_xs, m.spacing_md,
            shown as i32, header_ink_bottom,
            row_ink_top, row_ink_bottom, empty_ink_top, empty_ink_bottom,
        );
    let (content_ink_top, content_ink_bottom, last_ink_bottom) = if shown == 0 {
        (content_y + empty_ink_top, content_y + empty_ink_bottom, content_y + empty_ink_bottom)
    } else {
        (
            content_y + row_ink_top,
            content_y + row_ink_bottom,
            content_y + (shown as i32 - 1) * row_step + row_ink_bottom,
        )
    };
    (
        header_max_w, empty_max_w, row_max_w, content_y, row_step, card_h,
        header_w.ceil() as i32, empty_w.ceil() as i32, row_w,
        header_ink_bottom, content_ink_top, content_ink_bottom, last_ink_bottom,
        row_ink_top, row_ink_bottom,
    )
}

/// v0.0.137 Calendar widget bound. Audit: the
/// card was a fixed 232 px with the month header
/// painted unbounded at 20,14 (font_size+1) and
/// the weekday/day labels ellipsised into fixed
/// 28 px boxes on a 31 px column step with a
/// fixed 26 px day-row step and a fixed today
/// circle (centre y+9, radius 12). At larger
/// customised text sizes the weekday labels clip
/// (at font_size 17, small_font_size 15, "Mo"
/// measures 30 px and "We" 31 px, past the 28
/// box) and the today circle drifts off the day
/// ink (ink 5..20 relative to the row origin,
/// centre 12.5, so the old centre at +9 sat
/// 3.5 px high; even at the default text size
/// the ink centre is 8, 1 px above the old +9).
/// Now the header ellipsises into the width
/// after the spacing_lg right margin
/// (header_max_w=212, ending at 232); the column
/// box widens to the widest measured weekday/day
/// label (never below the old 28) and the column
/// step is the box plus the spacing_xs gap,
/// capped so the 7-column grid stays inside the
/// spacing_lg side margins (default box 28 step
/// 31, the old grid exactly; font_size 17 box 31
/// step 30, grid ending at 227, centred ink
/// still separated); the weekday row y derives
/// from the measured header ink bottom plus the
/// spacing_sm gap (never above the old 42), the
/// first day row from the weekday ink bottom
/// plus the spacing_sm gap (never above the old
/// 66), the day-row step from the measured day
/// ink height plus the spacing_xs gap (never
/// below the old 26), the today circle centres
/// on today's measured day ink (the one default
/// change: centre 13.5,8 in its box instead of
/// the old 14,9) with a radius from the ink
/// height plus the spacing_xs pad (never below
/// the old 12), and the card grows so the last
/// row's ink/circle keeps its spacing_md bottom
/// margin (never below the old 232; a 6-row
/// month at font_size 17 grows to 233). Inputs
/// are measured extents: header_ink_bottom
/// absolute (origin 14 included), weekday/day
/// ink top/bottom relative to their origins,
/// today_w/today_ink_x/today_ink_w and
/// today_ink_top/today_ink_bottom for today's
/// day label (the circle centres on today's own
/// ink, not the all-days span). Returns (header_max_w, grid_x,
/// col_box, col_step, weekday_y, days_y,
/// row_step, circle_cx_x10, circle_cy_x10,
/// circle_r, card_h); circle centre is relative
/// to today's column box / day-row origin.
#[allow(clippy::too_many_arguments)]
fn calendar_widget_geometry(
    card_w: i32,
    spacing_lg: i32,
    spacing_sm: i32,
    spacing_xs: i32,
    spacing_md: i32,
    rows: i32,
    header_ink_bottom: i32,
    weekday_w: i32,
    day_w: i32,
    weekday_ink_top: i32,
    weekday_ink_bottom: i32,
    day_ink_top: i32,
    day_ink_bottom: i32,
    today_w: i32,
    today_ink_x: i32,
    today_ink_w: i32,
    today_ink_top: i32,
    today_ink_bottom: i32,
) -> (i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, u16) {
    let header_max_w = (card_w - 20 - spacing_lg).max(1);
    let grid_x = spacing_lg + spacing_xs;
    let avail = (card_w - 2 * (spacing_lg + spacing_xs)).max(1);
    let col_box = 30.max(weekday_w).max(day_w).min(avail).max(1);
    let col_step = (col_box + spacing_xs).min((avail - col_box) / 6).max(1);
    let weekday_y = 44.max(header_ink_bottom + spacing_md - weekday_ink_top);
    let days_y = 70.max(weekday_y + weekday_ink_bottom + spacing_md - day_ink_top);
    let day_ink_h = day_ink_bottom - day_ink_top;
    let row_step = 28.max(day_ink_h + spacing_sm);
    // Centre on today's ink: the label is centred
    // in its column box, so its ink centre sits at
    // (box - label_w)/2 + ink_x + ink_w/2.
    let circle_cx_x10 = (col_box - today_w) * 5 + today_ink_x * 10 + today_ink_w * 5;
    let circle_cy_x10 = (today_ink_top + today_ink_bottom) * 5;
    let circle_r = 12.max((today_ink_bottom - today_ink_top + 1) / 2 + spacing_xs);
    let last_y = days_y + (rows - 1).max(0) * row_step;
    let last_ink_bottom = last_y + day_ink_bottom;
    let last_circle_bottom = last_y + (circle_cy_x10 + 9) / 10 + circle_r;
    // Round-1: the 240 floor left ~26px of empty
    // card under a 5-row month (screenshot 01);
    // height now follows the last row + margin.
    let card_h = (last_ink_bottom + spacing_md)
        .max(last_circle_bottom + spacing_md)
        .max(1) as u16;
    (
        header_max_w, grid_x, col_box, col_step, weekday_y, days_y,
        row_step, circle_cx_x10, circle_cy_x10, circle_r, card_h,
    )
}

/// Standing card width; the Calendar card grows past
/// it at large text sizes (S0-010, calendar_card_width).
const CARD_W: i32 = 248;

/// S0-010: Calendar card width from the measured ink.
/// The fixed 248 card cannot hold 7 columns at 20 pt
/// text (small_font_size 18: widest weekday 37, widest
/// day 30, header "December 2026" 217): the column box
/// widened to 37 but the step capped at 28, so weekday
/// labels overlapped their neighbours by 9 px and the
/// header ellipsised. The card now widens so the step
/// holds the widest ink plus the spacing_xs gap inside the
/// spacing_lg+spacing_xs side margins, and the header
/// fits after its 20 px inset + spacing_lg right
/// margin. Never below the standing 248; capped at
/// 400 so a huge spacing token cannot eat the screen
/// (past the cap the step caps as before).
fn calendar_card_width(
    spacing_lg: i32, spacing_xs: i32,
    header_w: i32, weekday_w: i32, day_w: i32,
) -> i32 {
    let ink_w = weekday_w.max(day_w);
    let col_box = 30.max(ink_w);
    // Step must hold the widest ink plus its gap:
    // (avail - col_box)/6 >= ink_w + spacing_xs.
    let grid_need = 2 * (spacing_lg + spacing_xs)
        + col_box + 6 * (ink_w + spacing_xs);
    let header_need = 20 + header_w + spacing_lg;
    CARD_W.max(grid_need).max(header_need).min(400)
}

/// Measured Calendar geometry for the live metrics
/// and the current month exactly as drawn:
/// (header_max_w, grid_x, col_box, col_step,
/// weekday_y, days_y, row_step, circle_cx_x10,
/// circle_cy_x10, circle_r, card_h, header_w,
/// weekday_w, day_w, header_ink_bottom,
/// weekday_ink_top_abs, weekday_ink_bottom_abs,
/// day_ink_top_abs, day_ink_bottom_abs,
/// last_ink_bottom_abs, rows, card_w).
fn calendar_geometry(
    m: &markhor_theme::Metrics,
    today: &Date,
) -> (i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, u16, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32) {
    let surf = markhor_render::new_surface(4, 4);
    let ctx = cairo::Context::new(&surf).unwrap();
    let header = format!("{} {}", MONTHS[(today.m - 1) as usize], today.y);
    let (header_w, _) = markhor_render::text_size(
        &ctx, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, &header,
    );
    let (_, h_ink_y, _, h_ink_h, _, _, _) = markhor_render::text_ink(
        &ctx, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, &header,
    );
    let header_ink_bottom = 14 + (h_ink_y + h_ink_h).ceil() as i32;
    let (mut weekday_w, mut wd_ink_top, mut wd_ink_bottom) = (0, i32::MAX, 0);
    for d in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, d,
        );
        weekday_w = weekday_w.max(w.ceil() as i32);
        let (_, iy, _, ih, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, d,
        );
        wd_ink_top = wd_ink_top.min(iy.floor() as i32);
        wd_ink_bottom = wd_ink_bottom.max((iy + ih).ceil() as i32);
    }
    let dim = days_in_month(today.y, today.m);
    let (mut day_w, mut day_ink_top, mut day_ink_bottom) = (0, i32::MAX, 0);
    let (mut today_w, mut today_ink_x, mut today_ink_w) = (0, 0, 0);
    let (mut today_ink_top, mut today_ink_bottom) = (0, 0);
    for day in 1..=dim {
        let label = day.to_string();
        let (w, _) = markhor_render::text_size(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &label,
        );
        day_w = day_w.max(w.ceil() as i32);
        let (ix, iy, iw, ih, _, _, _) = markhor_render::text_ink(
            &ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &label,
        );
        day_ink_top = day_ink_top.min(iy.floor() as i32);
        day_ink_bottom = day_ink_bottom.max((iy + ih).ceil() as i32);
        if day == today.d {
            today_w = w.ceil() as i32;
            today_ink_x = ix.floor() as i32;
            today_ink_w = iw.ceil() as i32;
            today_ink_top = iy.floor() as i32;
            today_ink_bottom = (iy + ih).ceil() as i32;
        }
    }
    let rows = ((weekday(today.y, today.m, 1) as i32 + dim as i32 + 6) / 7).max(1);
    // S0-010: width from the measured ink (248 at the
    // default text size, wider at 20 pt).
    let card_w = calendar_card_width(
        m.spacing_lg, m.spacing_xs,
        header_w.ceil() as i32, weekday_w, day_w,
    );
    let (header_max_w, grid_x, col_box, col_step, weekday_y, days_y,
         row_step, circle_cx_x10, circle_cy_x10, circle_r, card_h) =
        calendar_widget_geometry(
            card_w, m.spacing_lg, m.spacing_sm, m.spacing_xs, m.spacing_md,
            rows, header_ink_bottom, weekday_w, day_w,
            wd_ink_top, wd_ink_bottom, day_ink_top, day_ink_bottom,
            today_w, today_ink_x, today_ink_w,
            today_ink_top, today_ink_bottom,
        );
    let last_ink_bottom = days_y + (rows - 1) * row_step + day_ink_bottom;
    (
        header_max_w, grid_x, col_box, col_step, weekday_y, days_y,
        row_step, circle_cx_x10, circle_cy_x10, circle_r, card_h,
        header_w.ceil() as i32, weekday_w, day_w, header_ink_bottom,
        weekday_y + wd_ink_top, weekday_y + wd_ink_bottom,
        days_y + day_ink_top, days_y + day_ink_bottom,
        last_ink_bottom, rows, card_w,
    )
}

/// Card width per kind: the standing 248, except the
/// Calendar at large text sizes (S0-010). The stack is
/// right-aligned, so a wider card extends left and
/// every card's right edge stays put.
fn kind_width(kind: Kind, m: &markhor_theme::Metrics) -> i32 {
    match kind {
        Kind::Calendar => calendar_geometry(m, &today()).21,
        Kind::Clock => clock_geometry(
            m,
            &date_cmd(markhor_core::clock_date_fmt()),
            &date_cmd("+%A, %e %B"),
        ).8,
        _ => CARD_W,
    }
}

/// Small-screen card scale (round-3 audit): the fixed
/// 248 px card is 31% of an 800 px-wide screen and
/// crowds the desktop. Cards scale down so the widest
/// card is at most 27% of the screen width (216 px at
/// 800, unchanged at >=920); painters keep drawing at
/// logical size under a ctx scale in present_card.
fn widget_scale(screen_w: i32, widest_card: i32) -> f64 {
    let budget = (screen_w.max(0) * 27) / 100;
    if widest_card <= budget || widest_card <= 0 {
        1.0
    } else {
        (budget as f64 / widest_card as f64).clamp(0.6, 1.0)
    }
}

fn scaled(v: i32, scale: f64) -> i32 {
    ((v as f64 * scale).round() as i32).max(1)
}

fn kind_height(kind: Kind, m: &markhor_theme::Metrics) -> u16 {
    match kind {
        Kind::Clock => {
            clock_geometry(m, &date_cmd(markhor_core::clock_date_fmt()), &date_cmd("+%A, %e %B")).2
        }
        // v0.0.137: card height derives from the
        // measured header/weekday/day ink
        // (calendar_geometry); never below the old
        // fixed 232.
        Kind::Calendar => calendar_geometry(m, &today()).10,
        Kind::Weather => {
            // One big row for the first location + a compact row
            // per additional cached location (max 4 rows total).
            // v0.0.133: the primary block height derives from
            // the measured name/condition ink (weather_geometry).
            let all = weather_all();
            let primary = weather_primary(&all);
            let extra: Vec<(String, f64, String, String)> = all
                .iter()
                .skip(1)
                .take(3)
                .map(|(n, temp, label, icon, _)| (n.clone(), *temp, label.clone(), icon.clone()))
                .collect();
            // v0.0.134: extra rows are two-line with a
            // measured row height (weather_extra_geometry).
            let row_h = weather_extra_geometry(m, &extra).5;
            weather_card_h(weather_geometry(m, primary.as_ref()).5, extra.len(), row_h, m.spacing_md)
        }
        // v0.0.135: card height derives from the
        // measured header/title/when ink
        // (upnext_geometry).
        Kind::UpNext => upnext_geometry(m, next_event().as_ref()).3,
        // v0.0.136: card height derives from the
        // measured header/row/empty ink
        // (reminders_geometry); never below the old
        // 68 + n*20 (v0.0.18: 62 clipped the
        // empty-state line at the card's bottom edge).
        Kind::Reminders => reminders_geometry(m, &todays_reminders()).5,
    }
}

// --- Widget stack ----------------------------------------------------------------

struct Widgets {
    conn: Conn,
    screen: usize,
    root: Window,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    visible: bool,
    last_minute: i64,
    /// Last widgets.toml model applied (master switch +
    /// selection); `kinds` is its effective card list.
    cfg: markhor_core::widgets::WidgetsConfig,
    kinds: Vec<Kind>,
    wins: Vec<(Kind, Window, u16, i32)>, // kind, window, card_h, card_w
    cfg_stamp: Option<std::time::SystemTime>,
    last_upnext: String,
    /// v0.0.132: last Clock geometry logged
    /// (CLOCK_WIDGET, once per distinct geometry).
    last_clock_geo: String,
    /// v0.0.133: last Weather geometry logged
    /// (WEATHER_WIDGET, once per distinct geometry).
    last_weather_geo: String,
    /// v0.0.135: last Up Next geometry logged
    /// (UPNEXT_WIDGET, once per distinct geometry).
    last_upnext_geo: String,
    /// v0.0.136: last Reminders geometry logged
    /// (REMINDERS_WIDGET, once per distinct geometry).
    last_reminders_geo: String,
    /// v0.0.137: last Calendar geometry logged
    /// (CALENDAR_WIDGET, once per distinct geometry).
    last_calendar_geo: String,
    last_size: (u16, u16),
    /// Retained-mode scene per widget window (v0.0.36).
    scenes: std::collections::HashMap<Window, markhor_render::scene::Scene>,
    /// v0.1.4 stage 2: resting window positions + slide-in
    /// entrance (startup, Settings change, show). Move-only.
    positions: Vec<(Window, i32, i32)>,
    entrance: Option<markhor_appkit::Entrance>,
    animate_next: bool,
}

impl Widgets {
    /// v0.0.16: the LIVE popup margin (0 comp-off). Widgets used
    /// the full margin unconditionally: comp-off, each window's
    /// opaque wallpaper backdrop overlapped the widget below by
    /// ~50 px and occluded its header (the calendar-widget clip).
    fn mg(&self) -> i32 {
        markhor_render::popup_margin_live(&self.theme.metrics, markhor_x11::comp_off(&self.conn, self.root))
    }

    /// v0.0.18 (D2): window width clamped to the screen's
    /// right edge. Card x is sw-264 (card right sw-22), so
    /// card + full popup margin extended 52 px past the edge
    /// at mg=68: that off-screen margin could not be
    /// repainted or verified, and after an appearance switch
    /// the stale margin read as the widget being clipped at
    /// the right edge. The card and its visible shadow
    /// (<=20 px) fit inside the clamped width; the left/top
    /// margins are unchanged.
    fn win_w(&self, mg: i32, card_w: i32) -> i32 {
        // Card right edge is sw-16 (S0-010: a wider
        // Calendar card extends left from there).
        (card_w + 2 * mg).min(card_w + mg + 16).max(1)
    }

    /// Top edge of the Dock's band, from the same metrics the
    /// Dock lays out with (icon + 2*padding + dot row, bottom
    /// margin); a user-resized Dock icon lives in dock.toml.
    fn dock_top(&self) -> i32 {
        let (_, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        let m = &self.theme.metrics;
        let dock_icon = markhor_core::read_toml_json(&markhor_core::config_file("dock.toml"))
            .get("icon_size")
            .and_then(|i| i.as_i64())
            .map(|i| i as i32)
            .unwrap_or(m.dock_icon_size)
            .clamp(m.dock_min_icon, m.dock_max_icon);
        sh as i32 - (dock_icon + m.dock_padding * 2 + m.dock_dot_row_height) - m.dock_bottom_margin
    }

    fn start_entrance(&mut self) {
        let dur = self.theme.metrics.motion_ms(markhor_theme::MotionKind::Banner);
        self.entrance = (dur > 0 && !self.positions.is_empty())
            .then(|| markhor_appkit::Entrance::named(dur, "widgets"));
        self.entrance_tick();
    }

    fn entrance_tick(&mut self) -> bool {
        let Some(e) = self.entrance.clone() else { return false };
        if !e.due(self.theme.metrics.frame_interval_ms(false)) { return true; }
        e.note_frame();
        // Slide in from the right edge (card width x intensity).
        let travel = self.wins.iter().map(|(_, _, _, w)| *w).max().unwrap_or(CARD_W) + 16;
        let off = e.travel(travel as f64, &self.theme.metrics).round() as i32;
        for (win, x, y) in &self.positions {
            markhor_appkit::slide_window(&self.conn, *win, x + off, *y);
        }
        let _ = self.conn.flush();
        if !e.active() { self.entrance = None; return false; }
        true
    }

    fn rebuild(&mut self) {
        self.scenes.clear();
        self.positions.clear();
        for (_, win, _, _) in self.wins.drain(..) {
            let _ = self.conn.destroy_window(win);
        }
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        // Right-aligned stack: card right edge sw-16,
        // a wider Calendar card extends left (S0-010).
        let right = sw as i32 - 16;
        let logical: Vec<i32> = self.kinds.iter().map(|&k| kind_width(k, &self.theme.metrics)).collect();
        let scale = widget_scale(sw as i32,
            logical.iter().max().copied().unwrap_or(CARD_W));
        let widths: Vec<i32> = logical.iter().map(|&w| scaled(w, scale)).collect();
        let pitch = widths.iter().max().copied().unwrap_or(CARD_W) + 16;
        // Item K1: each widget window is its card + the popup
        // margin; (x, y) track the CARD position, the window sits
        // one margin up-left so the card lands unchanged.
        let mg = self.mg();
        // v0.0.31: keep the stack out of the Dock's band.
        let dock_top = self.dock_top();
        let heights: Vec<i32> = self.kinds.iter().map(|&k| scaled(kind_height(k, &self.theme.metrics) as i32, scale)).collect();
        // S9-008: columns that fit the screen width,
        // never a silent drop at 720p.
        let max_cols = ((sw as i32 - 16) / pitch).clamp(1, 3) as usize;
        let layout = stack_layout(&heights, 36, dock_top, max_cols);
        if layout.len() < self.kinds.len() {
            println!(
                "WIDGETS_CLAMPED shown={} of {} dock_top={} cols={}",
                layout.len(), self.kinds.len(), dock_top, max_cols
            );
            markhor_core::log("markhor-widgets", "WIDGETS_CLAMPED no column left");
        } else if layout.iter().any(|(_, c, _)| *c > 0) {
            println!("WIDGETS_COLUMNS shown={} cols={}",
                layout.len(),
                layout.iter().map(|(_, c, _)| c + 1).max().unwrap_or(1));
        }
        for &(i, col, y) in &layout {
            let kind = self.kinds[i];
            let h = scaled(kind_height(kind, &self.theme.metrics) as i32, scale) as u16;
            let card_w = widths[i];
            let cx = right - card_w - col as i32 * pitch;
            let win = make_widget_window(&self.conn, self.screen, self.root, cx - mg, y - mg, self.win_w(mg, card_w) as u16, (h as i32 + 2 * mg) as u16, &format!("markhor-widget-{}", kind.name()));
            if self.visible {
                let _ = self.conn.map_window(win);
                stack_on_desktop(&self.conn, self.root, win);
            }
            self.wins.push((kind, win, h, card_w));
            self.positions.push((win, cx - mg, y - mg));
        }
        let _ = self.conn.flush();
        self.draw_all();
        if self.visible && (self.animate_next
            || self.entrance.as_ref().map(|e| e.active()).unwrap_or(false)) {
            self.start_entrance();
        }
        self.animate_next = false;
        println!(
            "WIDGETS_SET widgets={} enabled={} selected={} windows={}",
            self.kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join(","),
            self.cfg.enabled,
            self.cfg.selected.join(","),
            self.wins.len()
        );
        markhor_core::log("markhor-widgets", "WIDGETS_SET");
    }

    fn layout_signature(&self) -> Vec<(Kind, u16, i32)> {
        // Only the widgets that fit above the Dock (rebuild
        // clamps the same way), or the minute tick would see a
        // permanent mismatch and rebuild every minute.
        let dock_top = self.dock_top();
        let (sw, _) = markhor_x11::screen_size(&self.conn, self.screen);
        let logical: Vec<i32> = self.kinds.iter().map(|&k| kind_width(k, &self.theme.metrics)).collect();
        let scale = widget_scale(sw as i32,
            logical.iter().max().copied().unwrap_or(CARD_W));
        let widths: Vec<i32> = logical.iter().map(|&w| scaled(w, scale)).collect();
        let pitch = widths.iter().max().copied().unwrap_or(CARD_W) + 16;
        let max_cols = ((sw as i32 - 16) / pitch).clamp(1, 3) as usize;
        let heights: Vec<i32> = self.kinds.iter().map(|&k| scaled(kind_height(k, &self.theme.metrics) as i32, scale)).collect();
        stack_layout(&heights, 36, dock_top, max_cols).iter().map(|&(i, _, _)| (self.kinds[i], heights[i] as u16, widths[i])).collect()
    }

    fn card(ctx: &cairo::Context, card_w: i32, h: u16, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, mg: i32, backdrop: bool) {
        // r300fix batch3 (owner: widget translucency ~zero +
        // black shadow box): the card is the FULL layout
        // size in both profiles (the old comp-on 6px inset
        // shrank the card inside its own layout, so content
        // margins were asymmetric and the shadow silhouette
        // did not match the card the layout reserved), the
        // fill alpha is the real widget translucency token
        // (default 0.72, wallpaper shows through; comp-off
        // opaque + shaped, graceful), and a hairline border
        // + top highlight carry the glass edge so text stays
        // readable over busy wallpaper.
        if mg > 0 {
            markhor_render::draw_shadow(ctx, &m, 0.0, 0.0, card_w as f64, h as f64, m.widget_radius);
        }
        // Comp-off with a wallpaper backdrop painted
        // under the card, the same alpha reads as real
        // translucency (owner's RDP/comp-off desktop);
        // without a backdrop it stays opaque shaped.
        let alpha = m.widget_card_alpha(mg == 0 && !backdrop);
        markhor_render::fill_rounded(ctx, 0.0, 0.0, card_w as f64, h as f64, m.widget_radius, t.colors.c(&t.colors.surface).with_alpha(alpha));
        markhor_render::stroke_rounded(ctx, 0.5, 0.5, (card_w - 1) as f64, (h - 1) as f64, m.widget_radius, t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
        if mg > 0 {
            markhor_render::stroke_rounded(ctx, 1.5, 1.5, (card_w - 3) as f64, (h - 3) as f64, (m.widget_radius - 1.0).max(0.0),
                markhor_theme::Rgba(1.0, 1.0, 1.0, if t.mode == "light" { 0.35 } else { 0.10 }), 1.0);
        }
    }

    /// Retained-mode card present (v0.0.36): each widget window
    /// owns a one-node scene; `data_version` hashes everything
    /// the card's content depends on, and the common inputs
    /// (theme generation, comp-off backdrop identity + window
    /// position, margin, size) are hashed here. The minute tick
    /// therefore repaints/presents only cards whose data
    /// actually changed — an unchanged calendar/weather card
    /// costs zero paint and zero present.
    fn present_card(
        &mut self,
        win: Window,
        card_w: i32,
        card_h: u16,
        data_version: u64,
        content: &mut dyn FnMut(&mut markhor_render::IconCache, &cairo::Context, &markhor_theme::Metrics, &markhor_theme::Theme),
    ) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let mg = self.mg();
        // Logical card size in, scaled window out (see
        // widget_scale). Scale derives from the widest
        // selected card so the stack scales uniformly,
        // matching rebuild/layout_signature exactly.
        let (sw0, _) = markhor_x11::screen_size(&self.conn, self.screen);
        let widest = self.kinds.iter()
            .map(|&k| kind_width(k, &m)).max().unwrap_or(CARD_W);
        let scale = widget_scale(sw0 as i32, widest);
        let win_w = self.win_w(mg, scaled(card_w, scale));
        let win_h = scaled(card_h as i32, scale) + 2 * mg;
        let comp_off = markhor_x11::comp_off(&self.conn, self.root);
        // v0.0.53: shaped opaque card comp-off, no backdrop.
        if mg == 0 {
            markhor_render::shape_window_rounded(&self.conn, win, 0, 0, win_w, win_h, m.widget_radius);
        }
        // r300fix batch3: comp-off translucency via the
        // wallpaper-region backdrop (Dock/panel pattern).
        let (backdrop_path, geo_xy): (Option<std::path::PathBuf>, (i32, i32)) =
            if mg == 0 {
                let geo = self.conn.get_geometry(win).ok()
                    .and_then(|c| c.reply().ok())
                    .map(|g| (g.x as i32, g.y as i32)).unwrap_or((0, 0));
                (markhor_theme::desktop_wallpaper_path(&t), geo)
            } else {
                (None, (0, 0))
            };
        let version = {
            let mut v = VersionBuilder::new();
            v.u64(self.theme.generation)
                .u64(data_version)
                .bool(comp_off)
                .i32(mg)
                .i32(win_w)
                .i32(win_h)
                .i64((scale * 1000.0) as i64)
                .i32(geo_xy.0)
                .i32(geo_xy.1)
                .str(&t.icon_theme)
                .str(backdrop_path.as_deref().and_then(|p| p.to_str()).unwrap_or(""));
            v.finish()
        };
        let specs = [NodeSpec::new(1, Bounds::new(0, 0, win_w, win_h), version)];
        let icons = &mut self.icons;
        let conn = &self.conn;
        let (sw, sh) = markhor_x11::screen_size(conn, self.screen);
        let scene = self.scenes.entry(win).or_default();
        scene.frame(conn, win, win_w, win_h, &specs, &mut |_id, ctx, _w, _h| {
            if let Some(p) = &backdrop_path {
                markhor_render::paint_wallpaper_region(ctx, p, sw as i32, sh as i32, geo_xy.0, geo_xy.1, win_w, win_h);
            }
            ctx.translate(mg as f64, mg as f64);
            if scale < 1.0 {
                ctx.scale(scale, scale);
            }
            Self::card(ctx, card_w, card_h, &m, &t, mg, backdrop_path.is_some());
            content(icons, ctx, &m, &t);
        });
    }


    fn invalidate_present_all(&mut self) {
        for scene in self.scenes.values_mut() {
            scene.invalidate_present();
        }
    }

    fn draw_clock(&mut self, win: Window) {
        use markhor_render::scene::VersionBuilder;
        let time = date_cmd(markhor_core::clock_date_fmt()); // S14-243
        let date = date_cmd("+%A, %e %B");
        let m = self.theme.metrics.clone();
        let (max_w, date_y, card_h, time_w, date_w, t_ink_b, d_ink_t, d_ink_b, card_w) =
            clock_geometry(&m, &time, &date);
        let log = format!(
            "time_w={} date_w={} max_w={} date_y={} card_w={} card_h={} time_ink_bottom={} date_ink_top={} date_ink_bottom={} font_size_x10={}",
            time_w, date_w, max_w, date_y, card_w, card_h, t_ink_b, d_ink_t, d_ink_b,
            (m.font_size * 10.0).round() as i32
        );
        if log != self.last_clock_geo {
            self.last_clock_geo = log.clone();
            println!("CLOCK_WIDGET {}", log);
        }
        let version = VersionBuilder::new().str(&time).str(&date).finish();
        self.present_card(win, card_w, card_h, version, &mut |_icons, ctx, m, t| {
            // v0.0.132: both lines ellipsise into max_w
            // (was unbounded draw_text); the date y
            // derives from the time ink bottom.
            markhor_render::draw_text_box(ctx, 24.0, 16.0, max_w as f64, &m.font_family, m.font_size * 2.6, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &time, false);
            markhor_render::draw_text_box(ctx, 24.0, date_y as f64, max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &date, false);
        });
    }

    fn draw_calendar(&mut self, win: Window) {
        use markhor_render::scene::VersionBuilder;
        let today = today();
        let version = VersionBuilder::new().i32(today.y).u64(today.m as u64).u64(today.d as u64).finish();
        let m = self.theme.metrics.clone();
        let (header_max_w, grid_x, col_box, col_step, weekday_y, days_y,
             row_step, circle_cx_x10, circle_cy_x10, circle_r, card_h,
             header_w, weekday_w, day_w, h_ink_b, wd_ink_t, wd_ink_b,
             day_ink_t, day_ink_b, last_ink_b, rows, card_w) =
            calendar_geometry(&m, &today);
        let log = format!(
            "header_w={} weekday_w={} day_w={} header_max_w={} grid_x={} col_box={} col_step={} weekday_y={} days_y={} row_step={} circle_cx_x10={} circle_cy_x10={} circle_r={} card_w={} card_h={} rows={} header_ink_bottom={} weekday_ink_top={} weekday_ink_bottom={} day_ink_top={} day_ink_bottom={} last_ink_bottom={} font_size_x10={}",
            header_w, weekday_w, day_w, header_max_w, grid_x, col_box,
            col_step, weekday_y, days_y, row_step, circle_cx_x10,
            circle_cy_x10, circle_r, card_w, card_h, rows, h_ink_b, wd_ink_t,
            wd_ink_b, day_ink_t, day_ink_b, last_ink_b,
            (m.font_size * 10.0).round() as i32
        );
        if log != self.last_calendar_geo {
            self.last_calendar_geo = log.clone();
            println!("CALENDAR_WIDGET {}", log);
        }
        self.present_card(win, card_w, card_h, version, &mut |_icons, ctx, m, t| {
            // v0.0.137: the header ellipsises into
            // header_max_w (was unbounded draw_text)
            // and the grid columns/rows derive from
            // the measured weekday/day ink above;
            // the today circle centres on the day ink.
            markhor_render::draw_text_box(ctx, 20.0, 14.0, header_max_w as f64, &m.font_family, m.font_size + 1.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &format!("{} {}", MONTHS[(today.m - 1) as usize], today.y), false);
            let days = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
            for (i, d) in days.iter().enumerate() {
                markhor_render::draw_text_box(ctx, (grid_x + i as i32 * col_step) as f64, weekday_y as f64, col_box as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), d, true);
            }
            let first_wd = weekday(today.y, today.m, 1);
            let dim = days_in_month(today.y, today.m);
            let mut x = first_wd;
            let mut y = days_y as f64;
            // 2026-12-21: today circle is a filled pair
            // (raw accent + on_accent gave a black numeral
            // on the dark-mode blue).
            let (today_fill, today_ink) = t.colors.accent_pair();
            for day in 1..=dim {
                if day == today.d {
                    ctx.new_path();
                    ctx.arc((grid_x + x as i32 * col_step) as f64 + circle_cx_x10 as f64 / 10.0, y + circle_cy_x10 as f64 / 10.0, circle_r as f64, 0.0, std::f64::consts::TAU);
                    markhor_render::set(ctx, today_fill);
                    let _ = ctx.fill();
                }
                let col = if day == today.d {
                    today_ink
                } else if markhor_appkit::is_weekend_col(x as i32) {
                    t.colors.c(&t.colors.text_secondary)
                } else {
                    t.colors.c(&t.colors.text)
                };
                markhor_render::draw_text_box(ctx, (grid_x + x as i32 * col_step) as f64, y, col_box as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, col, &day.to_string(), true);
                x += 1;
                if x == 7 {
                    x = 0;
                    y += row_step as f64;
                }
            }
        });
    }

    fn draw_weather(&mut self, win: Window, h: u16) {
        use markhor_render::scene::VersionBuilder;
        let all = weather_all();
        // Snapshot exactly what will be drawn (incl. the age
        // label) so the version changes iff the pixels would.
        let primary = weather_primary(&all);
        let extra: Vec<(String, f64, String, String)> = all
            .iter()
            .skip(1)
            .take(3)
            .map(|(n, temp, label, icon, _)| (n.clone(), *temp, label.clone(), icon.clone()))
            .collect();
        let version = {
            let mut v = VersionBuilder::new();
            match &primary {
                Some((name, temp, sub, icon)) => {
                    v.bool(true).str(name).f64(*temp).str(sub).str(icon);
                }
                None => {
                    v.bool(false);
                }
            }
            for (n, temp, label, icon) in &extra {
                v.str(n).f64(*temp).str(label).str(icon);
            }
            v.finish()
        };
        let m = self.theme.metrics.clone();
        let (temp_max_w, name_max_w, sub_max_w, name_y, sub_y, primary_h,
             temp_w, name_w, sub_w, t_ink_b, n_ink_t, n_ink_b, s_ink_b) =
            weather_geometry(&m, primary.as_ref());
        // v0.0.138: empty-state geometry (wrapped
        // hint, grown card) for the no-cache draw.
        let (e_max_w, e_hint_y, e_card_h, e_title_w, e_hint_w, e_hint_lines,
             e_hint_truncated, e_title_ink_b, e_hint_ink_t, e_hint_ink_b) =
            weather_empty_geometry(&m);
        let (x_name_max_w, x_label_max_w, x_temp_x, x_temp_max_w, x_label_y, x_row_h,
             x_name_w, x_label_w, x_temp_w, x_n_ink_b, x_t_ink_b, x_l_ink_t, x_l_ink_b) =
            weather_extra_geometry(&m, &extra);
        let card_h = weather_card_h(primary_h, extra.len(), x_row_h, m.spacing_md);
        if primary.is_some() {
            let log = format!(
                "empty=0 temp_w={} name_w={} sub_w={} temp_max_w={} name_max_w={} sub_max_w={} name_y={} sub_y={} primary_h={} card_h={} temp_ink_bottom={} name_ink_top={} name_ink_bottom={} sub_ink_bottom={} extra_rows={} extra_name_w={} extra_label_w={} extra_temp_w={} extra_name_max_w={} extra_label_max_w={} extra_temp_x={} extra_temp_max_w={} extra_label_y={} extra_row_h={} extra_name_ink_bottom={} extra_temp_ink_bottom={} extra_label_ink_top={} extra_label_ink_bottom={} font_size_x10={}",
                temp_w, name_w, sub_w, temp_max_w, name_max_w, sub_max_w, name_y, sub_y, primary_h,
                card_h, t_ink_b, n_ink_t, n_ink_b, s_ink_b,
                extra.len(), x_name_w, x_label_w, x_temp_w, x_name_max_w,
                x_label_max_w, x_temp_x, x_temp_max_w, x_label_y, x_row_h,
                x_n_ink_b, x_t_ink_b, x_l_ink_t, x_l_ink_b,
                (m.font_size * 10.0).round() as i32
            );
            if log != self.last_weather_geo {
                self.last_weather_geo = log.clone();
                println!("WEATHER_WIDGET {}", log);
            }
        } else {
            let log = format!(
                "empty=1 title_w={} hint_w={} max_w={} hint_y={} hint_lines={} hint_truncated={} card_h={} title_ink_bottom={} hint_ink_top={} hint_ink_bottom={} font_size_x10={}",
                e_title_w, e_hint_w, e_max_w, e_hint_y, e_hint_lines,
                e_hint_truncated as i32, e_card_h, e_title_ink_b,
                e_hint_ink_t, e_hint_ink_b,
                (m.font_size * 10.0).round() as i32
            );
            if log != self.last_weather_geo {
                self.last_weather_geo = log.clone();
                println!("WEATHER_WIDGET {}", log);
            }
        }
        let _ = h;
        self.present_card(win, CARD_W, card_h, version, &mut |icons, ctx, m, t| {
            match &primary {
                Some((name, temp, sub, icon)) => {
                    icons.draw_icon(ctx, icon, "", 20.0, 20.0, 52.0);
                    // v0.0.133: both lines ellipsise into their
                    // measured bounds (was unbounded draw_text);
                    // the name y derives from the temp ink.
                    // v0.0.138: the condition line ellipsises
                    // into sub_max_w (was the fixed 150 box).
                    markhor_render::draw_text_box(ctx, 84.0, 22.0, temp_max_w as f64, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &format!("{:.0}°", temp), false);
                    markhor_render::draw_text_box(ctx, 22.0, name_y as f64, name_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), name, false);
                    markhor_render::draw_text_box(ctx, 84.0, sub_y as f64, sub_max_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), sub, false);
                    // Additional configured locations (v0.0.9
                    // item 4): compact rows under the primary.
                    for (i, (n2, temp2, label2, icon2)) in extra.iter().enumerate() {
                        // v0.0.134: two-line rows — name +
                        // temperature on the first line, the
                        // condition label full-width under the
                        // name (was overlapping boxes 48+118 /
                        // 160+66 / 196..230 on one line).
                        let ry = (primary_h as i32 + m.spacing_sm) as f64
                            + i as f64 * x_row_h as f64;
                        icons.draw_icon(ctx, icon2, "", 22.0, ry, 18.0);
                        markhor_render::draw_text_box(ctx, 48.0, ry + 2.0, x_name_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), n2, false);
                        markhor_render::draw_text_box(ctx, x_temp_x as f64, ry + 1.0, x_temp_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &format!("{:.0}°", temp2), true);
                        markhor_render::draw_text_box(ctx, 48.0, ry + x_label_y as f64, x_label_max_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), label2, false);
                    }
                }
                None => {
                    icons.draw_icon(ctx, "weather-few-clouds", "", 20.0, 20.0, 52.0);
                    // v0.0.138: the hint wraps into max_w
                    // (was ellipsised into the fixed 140
                    // box, truncating at every text size);
                    // hint_y/card_h derive from the
                    // measured title/wrapped-hint ink.
                    markhor_render::draw_text_box(ctx, 84.0, 30.0, e_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Weather", false);
                    markhor_render::draw_text_multiline(ctx, 84.0, e_hint_y as f64, e_max_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Open Weather to load the forecast.", 4, false);
                }
            }
        });
    }

    fn draw_reminders(&mut self, win: Window) {
        use markhor_render::scene::VersionBuilder;
        let items = todays_reminders();
        let version = {
            let mut v = VersionBuilder::new();
            v.u64(items.len() as u64);
            for (title, time, overdue) in &items {
                v.str(title).str(time).bool(*overdue);
            }
            v.finish()
        };
        let m = self.theme.metrics.clone();
        let (header_max_w, empty_max_w, row_max_w, content_y, row_step, card_h,
             header_w, empty_w, row_w, h_ink_b, c_ink_t, c_ink_b, last_ink_b,
             row_ink_top, row_ink_bottom) =
            reminders_geometry(&m, &items);
        let circle_dy = (row_ink_top + row_ink_bottom) as f64 / 2.0;
        let log = format!(
            "rows={} header_w={} empty_w={} row_w={} header_max_w={} empty_max_w={} row_max_w={} content_y={} row_step={} card_h={} header_ink_bottom={} content_ink_top={} content_ink_bottom={} last_ink_bottom={} circle_dy_x10={} font_size_x10={}",
            items.len().min(4), header_w, empty_w, row_w,
            header_max_w, empty_max_w, row_max_w, content_y, row_step, card_h,
            h_ink_b, c_ink_t, c_ink_b, last_ink_b,
            (circle_dy * 10.0).round() as i32,
            (m.font_size * 10.0).round() as i32
        );
        if log != self.last_reminders_geo {
            self.last_reminders_geo = log.clone();
            println!("REMINDERS_WIDGET {}", log);
        }
        self.present_card(win, CARD_W, card_h, version, &mut |_icons, ctx, m, t| {
            // v0.0.136: header and empty-state lines
            // ellipsise into their measured bounds
            // (were unbounded draw_text); the content
            // y and row step derive from the measured
            // ink above, and the checkbox centres on
            // the row ink.
            markhor_render::draw_text_box(ctx, 20.0, 14.0, header_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Reminders", false);
            if !items.is_empty() {
                markhor_render::draw_text_box(ctx, 196.0, 15.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.accent), &items.len().to_string(), true);
            }
            if items.is_empty() {
                markhor_render::draw_text_box(ctx, 20.0, content_y as f64, empty_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Nothing due today", false);
            }
            for (i, (title, time, overdue)) in items.iter().take(4).enumerate() {
                let y = content_y as f64 + i as f64 * row_step as f64;
                // Open checkbox circle (red ring when overdue).
                ctx.new_path();
                ctx.arc(29.0, y + circle_dy, 6.5, 0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, if *overdue { markhor_theme::Rgba::rgb("#ff3b30") } else { t.colors.c(&t.colors.text_secondary) });
                ctx.set_line_width(1.4);
                let _ = ctx.stroke();
                let label = reminder_label(title, time);
                markhor_render::draw_text_box(ctx, 44.0, y, row_max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, if *overdue { markhor_theme::Rgba::rgb("#ff3b30") } else { t.colors.c(&t.colors.text) }, &label, false);
            }
        });
    }

    fn draw_upnext(&mut self, win: Window) {
        use markhor_render::scene::VersionBuilder;
        let event = next_event();
        match &event {
            Some((title, when)) => {
                let marker = format!("{}|{}", title, when);
                if marker != self.last_upnext {
                    self.last_upnext = marker;
                    println!("WIDGET_UPNEXT title={} when={}", title, when);
                }
            }
            None => {
                if !self.last_upnext.is_empty() {
                    self.last_upnext = String::new();
                    println!("WIDGET_UPNEXT none");
                }
            }
        }
        let version = {
            let mut v = VersionBuilder::new();
            match &event {
                Some((title, when)) => {
                    v.bool(true).str(title).str(when);
                }
                None => {
                    v.bool(false);
                }
            }
            v.finish()
        };
        let m = self.theme.metrics.clone();
        let (max_w, title_y, when_y, card_h, title_w, when_w,
             h_ink_b, t_ink_t, t_ink_b, w_ink_t, w_ink_b) =
            upnext_geometry(&m, event.as_ref());
        if event.is_some() {
            let log = format!(
                "title_w={} when_w={} max_w={} title_y={} when_y={} card_h={} header_ink_bottom={} title_ink_top={} title_ink_bottom={} when_ink_top={} when_ink_bottom={} font_size_x10={}",
                title_w, when_w, max_w, title_y, when_y, card_h,
                h_ink_b, t_ink_t, t_ink_b, w_ink_t, w_ink_b,
                (m.font_size * 10.0).round() as i32
            );
            if log != self.last_upnext_geo {
                self.last_upnext_geo = log.clone();
                println!("UPNEXT_WIDGET {}", log);
            }
        }
        self.present_card(win, CARD_W, card_h, version, &mut |_icons, ctx, m, t| {
            // v0.0.135: every line ellipsises into
            // max_w (header/when/empty-state were
            // unbounded draw_text); the title/when y
            // derive from the measured ink above.
            markhor_render::draw_text_box(ctx, 20.0, 14.0, max_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "UP NEXT", false);
            match &event {
                Some((title, when)) => {
                    markhor_render::draw_text_box(ctx, 20.0, title_y as f64, max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, false);
                    markhor_render::draw_text_box(ctx, 20.0, when_y as f64, max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.accent), when, false);
                }
                None => {
                    markhor_render::draw_text_box(ctx, 20.0, title_y as f64, max_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No upcoming events", false);
                }
            }
        });
    }

    fn draw_all(&mut self) {
        if !self.visible {
            return;
        }
        let wins = self.wins.clone();
        for (kind, win, _h, _) in wins {
            match kind {
                Kind::Clock => self.draw_clock(win),
                Kind::Calendar => self.draw_calendar(win),
                // Logical height: wins stores the scaled
                // height, present_card scales again.
                Kind::Weather => self.draw_weather(win,
                    kind_height(Kind::Weather, &self.theme.metrics.clone())),
                Kind::Reminders => self.draw_reminders(win),
                Kind::UpNext => self.draw_upnext(win),
            }
        }
    }

    fn set_visible(&mut self, on: bool) {
        self.visible = on;
        for (_, win, _, _) in &self.wins {
            if on {
                let _ = self.conn.map_window(*win);
                stack_on_desktop(&self.conn, self.root, *win);
            } else {
                let _ = self.conn.unmap_window(*win);
            }
        }
        if on {
            self.invalidate_present_all();
        }
        self.draw_all();
        if on { self.start_entrance(); } else { self.entrance = None; }
        let _ = self.conn.flush();
    }
}

fn make_widget_window(conn: &Conn, screen: usize, root: Window, x: i32, y: i32, w: u16, h: u16, name: &str) -> Window {
    let (visual, colormap) = markhor_x11::argb_visual(conn, screen).expect("ARGB visual");
    let win = markhor_x11::create_argb_window(
        conn,
        screen,
        root,
        x as i16,
        y as i16,
        w,
        h,
        visual,
        colormap,
        EventMask::EXPOSURE,
        true,
    )
    .expect("widget window");
    markhor_x11::set_str_property(conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), name);
    let atoms = markhor_x11::Atoms::load(conn).expect("atoms");
    use x11rb::wrapper::ConnectionExt as _;
    let _ = conn.change_property32(
        x11rb::protocol::xproto::PropMode::REPLACE,
        win,
        atoms.net_wm_window_type,
        x11rb::protocol::xproto::AtomEnum::ATOM,
        &[atoms.net_wm_window_type_desktop],
    );
    win
}

/// 0.1.1 (widgets hidden on the real server): stack a
/// widget just ABOVE the WM's markhor-desktop window, not
/// at the very bottom. StackMode::BELOW with no sibling put
/// widgets under the full-screen desktop drop window —
/// invisible comp-off (the desktop paints the wallpaper),
/// only visible comp-on where the desktop is transparent,
/// which is why local proofs missed it.
fn stack_on_desktop(conn: &Conn, root: Window, win: Window) {
    let mut desktop = None;
    for _ in 0..40 {
        desktop = conn.intern_atom(false, b"_MARKHOR_DESKTOP_WINDOW").ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| markhor_x11::get_cardinals(conn, root, r.atom).first().copied())
            .filter(|w| *w != 0 && *w != win);
        if desktop.is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let aux = match desktop {
        Some(d) => ConfigureWindowAux::new().sibling(d).stack_mode(StackMode::ABOVE),
        None => ConfigureWindowAux::new().stack_mode(StackMode::BELOW),
    };
    let _ = conn.configure_window(win, &aux);
}

fn main() {
    // v0.0.19 idle-PSS pass: return startup-transient heap pages
    // (icon/font decoding arenas) to the OS once settled, as
    // markhor-wm already does. One-shot; malloc_trim is thread-safe.
    markhor_render::spawn_heap_trim();
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-widgets", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    markhor_x11::wait_comp_decision(&conn, root); // 0.1.1 depth pick
    conn.flush().unwrap();

    let queue: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // Wake pipe (perf 2026-12-23): show/hide IPC cuts the
    // 200 ms idle wait short.
    let wake_pipe = markhor_x11::WakePipe::new();
    {
        let q = queue.clone();
        let waker = wake_pipe.as_ref().map(|p| p.waker());
        markhor_ipc::serve_background("widgets", move |req| {
            let cmd = req.get("cmd").and_then(|c| c.as_str()).unwrap_or("").to_string();
            q.lock().unwrap().push(cmd);
            if let Some(w) = waker { w.wake(); }
            serde_json::json!({"ok": true})
        });
    }

    let theme = LiveTheme::new();
    let cfg = markhor_core::widgets::WidgetsConfig::load();
    let kinds = effective_kinds(&cfg);
    let mut widgets = Widgets {
        conn,
        screen,
        root,
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        theme,
        visible: true,
        last_minute: -1,
        cfg,
        kinds,
        wins: Vec::new(),
        cfg_stamp: cfg_mtime(),
        last_upnext: String::new(),
        last_clock_geo: String::new(),
        last_weather_geo: String::new(),
        last_upnext_geo: String::new(),
        last_reminders_geo: String::new(),
        last_calendar_geo: String::new(),
        last_size: (0, 0),
        scenes: std::collections::HashMap::new(), positions: Vec::new(), entrance: None, animate_next: true,
    };
    widgets.rebuild();
    println!("WIDGETS_READY");
    markhor_core::log("markhor-widgets", "WIDGETS_READY");
    // Item I5: redraw when markhor-wm's _MARKHOR_COMP_OFF flag flips
    // (it can be published after our first draw at startup).
    // v0.0.18: seed opposite so the first loop pass always
    // rebuilds once — a flip between rebuild() and this read
    // was otherwise never observed, leaving comp-off margin
    // geometry (or a stale backdrop) in a comp-on session.
    let mut last_comp_off = !markhor_x11::comp_off(&widgets.conn, widgets.root);

    loop {
        {
            let co = markhor_x11::comp_off(&widgets.conn, widgets.root);
            if co != last_comp_off {
                last_comp_off = co;
                if widgets.visible {
                    // Margin (hence window geometry) flips with
                    // the compositor: rebuild, not just redraw.
                    widgets.rebuild();
                }
            }
        }
        let cmds: Vec<String> = {
            let mut q = queue.lock().unwrap();
            q.drain(..).collect()
        };
        for cmd in cmds {
            match cmd.as_str() {
                "show" => widgets.set_visible(true),
                "hide" => widgets.set_visible(false),
                "toggle" => {
                    let v = !widgets.visible;
                    widgets.set_visible(v);
                }
                _ => {}
            }
        }
        // Live-reload when widgets.toml changes (Settings
        // switches, Theme Editor chips, a hand edit): checked
        // every loop pass, so cards appear or disappear within
        // a poll interval, no relogin. The whole model is
        // compared, not just the card list, and a real change
        // clears any transient IPC hide — the persistent
        // Settings choice wins, or switching widgets back on
        // after an IPC hide would appear to do nothing.
        let stamp = cfg_mtime();
        if stamp != widgets.cfg_stamp {
            widgets.cfg_stamp = stamp;
            let new_cfg = markhor_core::widgets::WidgetsConfig::load();
            if new_cfg != widgets.cfg {
                widgets.cfg = new_cfg;
                widgets.kinds = effective_kinds(&widgets.cfg);
                widgets.visible = true;
                widgets.animate_next = true;
                widgets.rebuild();
            }
        }
        if widgets.theme.poll() {
            widgets.icons.set_theme(&widgets.theme.theme.icon_theme.clone());
            // v0.0.132: a text-size change can grow the
            // Clock card; rebuild so window geometry
            // follows, else just repaint.
            let current: Vec<(Kind, u16, i32)> = widgets.wins.iter().map(|(k, _, h, w)| (*k, *h, *w)).collect();
            if widgets.visible && current != widgets.layout_signature() {
                widgets.rebuild();
            } else {
                widgets.draw_all();
            }
        }
        // Live RANDR resize (v0.0.9 item A): widgets hug the right
        // edge — rebuild at the new size so they follow it.
        {
            let cur = markhor_x11::screen_size(&widgets.conn, widgets.screen);
            if widgets.last_size == (0, 0) {
                widgets.last_size = cur;
            } else if cur != widgets.last_size {
                widgets.last_size = cur;
                if widgets.visible {
                    widgets.rebuild();
                }
                widgets.draw_all();
                println!("WIDGETS_RESIZED {}x{}", cur.0, cur.1);
                markhor_core::log("markhor-widgets", &format!("WIDGETS_RESIZED {}x{}", cur.0, cur.1));
            }
        }
        // Redraw when the minute flips (clock, weather age,
        // reminders/up-next freshness); rebuild first if a data
        // widget's height changed (reminder count).
        let minute = now_ms() / 60000;
        if minute != widgets.last_minute {
            widgets.last_minute = minute;
            let current: Vec<(Kind, u16, i32)> = widgets.wins.iter().map(|(k, _, h, w)| (*k, *h, *w)).collect();
            if widgets.visible && current != widgets.layout_signature() {
                widgets.rebuild();
            } else {
                widgets.draw_all();
            }
        }
        let animating = widgets.entrance_tick();
        let event = match widgets.conn.poll_for_event() {
            Ok(Some(e)) => e,
            Ok(None) => {
                let wait = if animating { widgets.theme.metrics.frame_interval_ms(false) } else { 200 };
                let extra: &[i32] = match &wake_pipe {
                    Some(p) => &[p.read_fd()],
                    None => &[],
                };
                markhor_x11::wait_readable_fds(&widgets.conn, extra, wait);
                if let Some(p) = &wake_pipe { p.drain(); }
                continue;
            }
            Err(_) => break,
        };
        if let Event::Expose(e) = event {
            if e.count == 0 {
                widgets.invalidate_present_all();
                widgets.draw_all();
            }
        }
        let _ = widgets.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        // 1970-01-01 = day 0, a Thursday.
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(weekday(1970, 1, 1), 3);
        // 2026-12-08 is a Tuesday (=1 when Monday is 0).
        let d = civil_from_days(days_from_civil(2026, 12, 8));
        assert_eq!((d.y, d.m, d.d), (2026, 12, 8));
        assert_eq!(weekday(2026, 12, 8), 1);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2024, 2), 29);
    }

    #[test]
    fn stack_never_reaches_dock() {
        // 1080p, default Dock: everything fits.
        let all = [104, 232, 118, 80, 96];
        assert_eq!(widget_stack_ys(&all, 44, 1000).len(), 5);
        // Short screen: trailing widgets are dropped, and no
        // shown widget's bottom crosses dock_top - 12.
        let ys = widget_stack_ys(&all, 44, 680);
        assert!(ys.len() < 5);
        for (y, h) in ys.iter().zip(all.iter()) {
            assert!(y + h <= 680 - 4, "y={y} h={h}");
        }
        // Exact fit is allowed; 1 px over is not.
        assert_eq!(widget_stack_ys(&[100], 44, 44 + 100 + 4).len(), 1);
        assert_eq!(widget_stack_ys(&[100], 44, 44 + 100 + 3).len(), 0);
    }

    #[test]
    fn clock_widget_bound_geometry() {
        // Default text size (measured ink: time ink
        // bottom 53, date ink 4..18): the old geometry
        // exactly — max_w 200 (24 + 200 = 224, inside
        // the 242 comp-on card edge; the 191 longest
        // date fits), date_y 62, card_h 92.
        assert_eq!(
            clock_widget_geometry(248, 24, 24, 8, 12, 53, 4, 18),
            (200, 62, 92)
        );
        // font_size 17 (time ink bottom 75, date ink
        // 5..27): date pushed below the time ink plus
        // the spacing_sm gap (75 + 8 - 5 = 78, date ink
        // top 83, no overlap) and the card grows to
        // keep the spacing_md bottom margin
        // (78 + 27 + 12 = 117; date ink bottom 105,
        // 6 px above the comp-on card bottom 111).
        assert_eq!(
            clock_widget_geometry(248, 24, 24, 8, 12, 75, 5, 27),
            (200, 78, 117)
        );
        // Larger spacing tokens shrink the box and
        // push the date/card out symmetrically.
        assert_eq!(
            clock_widget_geometry(248, 24, 40, 16, 20, 75, 5, 27),
            (184, 86, 133)
        );
        // Degenerate narrow card clamps max_w to 1.
        assert_eq!(
            clock_widget_geometry(40, 24, 24, 8, 12, 53, 4, 18).0,
            1
        );
    }

    #[test]
    fn weather_widget_bound_geometry() {
        // Default text size (measured ink: temp ink
        // bottom 55, name ink 3..18, condition ink
        // bottom 16): temp ellipsises into 140 from
        // x=84 (ending at 224, inside the 242 comp-on
        // card edge), the name into its 54 column
        // before the condition line (22 + 54 = 76,
        // spacing_sm clear of x=84), the condition
        // line into 148 after the spacing_lg right
        // margin (84 + 148 = 232; v0.0.138, was the
        // fixed 150 box ending at 234), ink positions
        // the old ones (name_y 82, sub_y 84), and the
        // primary block grows to keep the spacing_md
        // bottom margin (ink bottom 100 + 12 = 112;
        // the old 104 left the condition ink 2 px past
        // the comp-on card bottom at 98).
        assert_eq!(
            weather_widget_geometry(248, 24, 16, 8, 12, 55, 3, 18, 16),
            (140, 54, 148, 82, 84, 112)
        );
        // font_size 17 (temp ink bottom 73, name ink
        // 4..27, condition ink bottom 24): name_y
        // stays 82 (73 + 8 - 4 = 77 < 82, no overlap
        // with the temp ink), primary grows to
        // 109 + 12 = 121 (name ink bottom 109, 6 px
        // above the comp-on card bottom 115).
        assert_eq!(
            weather_widget_geometry(248, 24, 16, 8, 12, 73, 4, 27, 24),
            (140, 54, 148, 82, 84, 121)
        );
        // A taller temperature line pushes the name
        // (and the condition line with it) below the
        // temp ink plus the spacing_sm gap.
        assert_eq!(
            weather_widget_geometry(248, 24, 16, 8, 12, 95, 4, 27, 24),
            (140, 54, 148, 99, 101, 138)
        );
        // Larger spacing tokens shrink all boxes and
        // grow the primary block symmetrically.
        assert_eq!(
            weather_widget_geometry(248, 40, 32, 16, 20, 73, 4, 27, 24),
            (124, 46, 132, 85, 87, 132)
        );
        // Degenerate narrow card / huge gap clamp the
        // boxes to 1.
        assert_eq!(
            weather_widget_geometry(100, 24, 16, 8, 12, 55, 3, 18, 16).0,
            1
        );
        assert_eq!(
            weather_widget_geometry(248, 24, 16, 80, 12, 55, 3, 18, 16).1,
            1
        );
    }

    #[test]
    fn weather_empty_widget_bound_geometry() {
        // Default text size (measured: title ink
        // bottom 45, wrapped hint ink 3..31 over 2
        // lines): both lines share max_w 148 after
        // the spacing_lg right margin (84 + 148 =
        // 232, inside the 242 comp-on card edge),
        // hint_y stays the old 56 (45 + 8 - 3 = 50),
        // and the card stays the old 104 with the
        // wrapped hint ink ending at 87, clear of
        // the comp-on card bottom at 98 — the hint
        // now reads in full instead of truncating
        // in the fixed 140 box.
        assert_eq!(
            weather_empty_widget_geometry(248, 16, 8, 12, 45, 3, 31),
            (148, 56, 104)
        );
        // font_size 17 (title ink bottom 52, wrapped
        // hint ink 5..70 over 3 lines): hint_y stays
        // 56 (52 + 8 - 5 = 55, hint ink top 61,
        // spacing_sm below the title ink) and the
        // card grows to keep the spacing_md bottom
        // margin (56 + 70 + 12 = 138; hint ink bottom
        // 126, 6 px above the comp-on card bottom
        // at 132).
        assert_eq!(
            weather_empty_widget_geometry(248, 16, 8, 12, 52, 5, 70),
            (148, 56, 138)
        );
        // A taller title line pushes the hint below
        // the title ink plus the spacing_sm gap.
        assert_eq!(
            weather_empty_widget_geometry(248, 16, 8, 12, 70, 5, 70),
            (148, 73, 155)
        );
        // Larger spacing tokens shrink the box and
        // grow the card symmetrically.
        assert_eq!(
            weather_empty_widget_geometry(248, 32, 16, 20, 52, 5, 70),
            (132, 63, 153)
        );
        // Degenerate narrow card clamps max_w to 1.
        assert_eq!(
            weather_empty_widget_geometry(100, 16, 8, 12, 45, 3, 31).0,
            1
        );
    }

    #[test]
    fn weather_extra_row_bound_geometry() {
        // Default text size (measured: extra temp
        // 25 px, name ink bottom 18, temp ink bottom
        // 15, label ink 3..16): the temperature box
        // keeps the old 34 against the spacing_lg
        // right margin (temp_x 198, ending at 232,
        // inside the 242 comp-on card edge), the name
        // ellipsises into 142 before it (48 + 142 =
        // 190, spacing_sm clear of 198; the 146
        // Thiruvananthapuram just ellipsises), the
        // label into the full 184 under the name (the
        // 81 Partly cloudy fits, was ellipsised into
        // 66 across the temperature), label_y 21
        // (ink top 24, spacing_xs below the name ink
        // bottom 20), row_h 45.
        assert_eq!(
            weather_extra_row_geometry(248, 16, 8, 4, 25, 18, 15, 3, 16),
            (142, 184, 198, 34, 21, 45)
        );
        // font_size 17 (extra temp 38 px, name ink
        // bottom 27, temp ink bottom 22, label ink
        // 5..24): the temperature box widens to its
        // measured 38 (temp_x 194, ending at 232; was
        // ellipsised into 34), the name into 138 (the
        // 222 Thiruvananthapuram ellipsises clear of
        // the temperature), the label into 184 (the
        // 124 Partly cloudy fits), label_y 28 (ink
        // top 33, spacing_xs below the name ink
        // bottom 29), row_h 60.
        assert_eq!(
            weather_extra_row_geometry(248, 16, 8, 4, 38, 27, 22, 5, 24),
            (138, 184, 194, 38, 28, 60)
        );
        // Larger spacing tokens shrink the boxes and
        // push the label/row out symmetrically.
        assert_eq!(
            weather_extra_row_geometry(248, 32, 16, 8, 38, 27, 22, 5, 24),
            (114, 168, 178, 38, 32, 72)
        );
        // Degenerate narrow card clamps every box to
        // at least 1 and never lets the temperature
        // box swallow the name column whole.
        let g = weather_extra_row_geometry(80, 16, 8, 4, 38, 27, 22, 5, 24);
        assert!(g.0 >= 1 && g.1 >= 1 && g.3 >= 1, "{g:?}");
        // Card height: no extra rows is the primary
        // block exactly; extra rows add row_h each
        // plus the spacing_md bottom margin.
        assert_eq!(weather_card_h(112, 0, 45, 12), 112);
        assert_eq!(weather_card_h(112, 1, 45, 12), 169);
        assert_eq!(weather_card_h(121, 3, 60, 12), 313);
    }


    #[test]
    fn upnext_widget_bound_geometry() {
        // Default text size (measured ink: header ink
        // bottom 27, title ink 3..18, when ink
        // 3..15): max_w keeps the old title box (208
        // from x=20, ending at 228, inside the 242
        // comp-on card edge), ink positions the old
        // ones (title_y 36, when_y 60), and the card
        // grows to keep the spacing_md bottom margin
        // (when ink bottom 75 + 12 = 87; the old 84
        // left the when ink 3 px above the comp-on
        // card bottom at 78).
        assert_eq!(
            upnext_widget_geometry(248, 20, 16, 8, 12, 27, 3, 18, 3, 15),
            (208, 36, 60, 87)
        );
        // font_size 17 (header ink bottom 34, title
        // ink 4..27, when ink 4..22): the title is
        // pushed below the header ink plus the
        // spacing_sm gap (34 + 8 - 4 = 38, title ink
        // top 42) and the when below the title ink
        // plus the gap (38 + 27 + 8 - 4 = 69, when
        // ink top 73), and the card grows to keep
        // the spacing_md bottom margin (69 + 22 + 12
        // = 103; when ink bottom 91, 6 px above the
        // comp-on card bottom 97 — was ink 64..82
        // past the old card bottom at 78).
        assert_eq!(
            upnext_widget_geometry(248, 20, 16, 8, 12, 34, 4, 27, 4, 22),
            (208, 38, 69, 103)
        );
        // Larger spacing tokens shrink the box
        // against the spacing_lg right margin and
        // push the lines/card out symmetrically.
        assert_eq!(
            upnext_widget_geometry(248, 20, 40, 16, 20, 34, 4, 27, 4, 22),
            (188, 46, 85, 127)
        );
        // Degenerate narrow card clamps max_w to 1.
        assert_eq!(
            upnext_widget_geometry(30, 20, 16, 8, 12, 27, 3, 18, 3, 15).0,
            1
        );
        // Empty state: with the measured header ink
        // bottoms (27 default, 34 at font_size 17)
        // and same-size line ink, the old y and card
        // already keep the gaps, so both stay; a
        // taller header pushes the line below its
        // ink plus the spacing_sm gap and grows the
        // card to keep the bottom margin.
        assert_eq!(upnext_empty_geometry(8, 12, 27, 4, 18), (38, 84));
        assert_eq!(upnext_empty_geometry(8, 12, 34, 5, 27), (38, 84));
        assert_eq!(upnext_empty_geometry(8, 12, 60, 5, 27), (63, 102));
    }

    #[test]
    fn reminders_widget_bound_geometry() {
        // Default text size (measured ink: header ink
        // bottom 29, row/empty ink 3..19): the header
        // ellipsises into 168 before the count column
        // (20 + 168 = 188, spacing_sm clear of x=196),
        // the empty-state line into 212 (ending at
        // 232, inside the 242 comp-on card edge), row
        // labels keep their old 182 box (ending at
        // 226); ink positions the old ones (content_y
        // 40, row_step 22), the row card the old
        // 68 + n*20, and only the empty card grows to
        // keep the spacing_md bottom margin (empty ink
        // bottom 59 + 12 = 71; the old 68 left it 3 px
        // above the comp-on card bottom at 62).
        assert_eq!(
            reminders_widget_geometry(248, 16, 8, 4, 12, 0, 29, 3, 19, 3, 19),
            (168, 212, 182, 40, 22, 71)
        );
        assert_eq!(
            reminders_widget_geometry(248, 16, 8, 4, 12, 4, 29, 3, 19, 3, 19),
            (168, 212, 182, 40, 22, 148)
        );
        // font_size 17 (header ink bottom 36, row/
        // empty ink 4..27, 23 px tall): the content
        // line keeps y=40 (header ink bottom + the
        // spacing_sm gap lands exactly on the content
        // ink top 44), the row step grows to the ink
        // height plus the spacing_xs gap (27; the old
        // fixed 22 overlapped the next row's ink by
        // 1 px), the 4-row card grows to keep the
        // spacing_md bottom margin (last ink bottom
        // 148 + 12 = 160, 6 px above the comp-on card
        // bottom 154), and the empty card to 79
        // (empty ink bottom 67 + 12; was 44..67 past
        // the old card bottom at 62).
        assert_eq!(
            reminders_widget_geometry(248, 16, 8, 4, 12, 0, 36, 4, 27, 4, 27),
            (168, 212, 182, 40, 27, 79)
        );
        assert_eq!(
            reminders_widget_geometry(248, 16, 8, 4, 12, 4, 36, 4, 27, 4, 27),
            (168, 212, 182, 40, 27, 160)
        );
        // A taller header pushes the content line
        // below its ink plus the spacing_sm gap.
        assert_eq!(
            reminders_widget_geometry(248, 16, 8, 4, 12, 1, 60, 4, 27, 4, 27),
            (168, 212, 182, 64, 27, 103)
        );
        // Larger spacing tokens shrink the boxes
        // against the spacing_lg right margin and
        // push the step/card out symmetrically.
        assert_eq!(
            reminders_widget_geometry(248, 40, 16, 8, 20, 4, 36, 4, 27, 4, 27),
            (160, 188, 164, 48, 31, 188)
        );
        // Degenerate narrow card clamps every box to
        // at least 1.
        let g = reminders_widget_geometry(60, 16, 8, 4, 12, 4, 36, 4, 27, 4, 27);
        assert!(g.0 >= 1 && g.1 >= 1 && g.2 >= 1, "{g:?}");
    }

    #[test]
    fn calendar_widget_bound_geometry() {
        // Default text size, December 2026 (header
        // ink bottom 30, widest weekday 21, widest
        // day 17, weekday ink 3..13, day ink 2..13, today "14"
        // 14 wide with ink 0..13, 5 rows): v0.0.153
        // card padding (grid x=20, box 30 on a 29
        // step, weekday y=44, days y=70, row step
        // 28, card 240), the header bounded to 212
        // after the spacing_lg right margin, and
        // the today circle centred on the day ink.
        assert_eq!(
            calendar_widget_geometry(248, 16, 8, 4, 12, 5, 30, 21, 17, 3, 13, 2, 13, 14, 0, 13, 3, 13),
            (212, 20, 30, 29, 44, 70, 28, 145, 80, 12, 214)
        );
        // font_size 17 (header ink bottom 38,
        // widest weekday "We" 31 and day 25, ink
        // 5..20, today "14" 21 wide ink 0..20): the
        // column box widens to 31 so no weekday
        // label clips (the old 28 box clipped "Mo"
        // at 30 and "We" at 31), the step caps at
        // 30 so the grid ends at 227 inside the
        // spacing_lg margins, the circle centres on
        // the ink at (15,12.5) instead of drifting
        // 3.5 px high, and the 5-row card stays 232.
        assert_eq!(
            calendar_widget_geometry(248, 16, 8, 4, 12, 5, 38, 31, 25, 5, 20, 5, 20, 21, 0, 20, 5, 20),
            (212, 20, 31, 29, 45, 72, 28, 150, 125, 12, 221)
        );
        // A 6-row month at font_size 17 grows the
        // card so the last row's circle keeps its
        // spacing_md bottom margin (circle bottom
        // 221 + 12 = 233; the old fixed card put it
        // 5 px above the comp-on bottom at 226).
        assert_eq!(
            calendar_widget_geometry(248, 16, 8, 4, 12, 6, 38, 31, 25, 5, 20, 5, 20, 21, 0, 20, 5, 20).10,
            249
        );
        // A taller header pushes the weekday row
        // below its ink plus the spacing_sm gap,
        // and the day rows below the weekday ink.
        let g = calendar_widget_geometry(248, 16, 8, 4, 12, 5, 60, 21, 16, 3, 13, 3, 13, 14, 0, 13, 3, 13);
        assert_eq!((g.4, g.5), (69, 91));
        // Larger spacing tokens shrink the header
        // bound/grid against the spacing_lg margins
        // and grow the circle pad and card margin.
        assert_eq!(
            calendar_widget_geometry(248, 40, 16, 8, 20, 5, 38, 31, 25, 5, 20, 5, 20, 21, 0, 20, 5, 20),
            (188, 48, 31, 20, 53, 88, 31, 150, 125, 16, 261)
        );
        // Degenerate narrow card clamps every box
        // and step to at least 1.
        let g = calendar_widget_geometry(60, 16, 8, 4, 12, 5, 38, 31, 25, 5, 20, 5, 20, 21, 0, 20, 5, 20);
        assert!(g.0 >= 1 && g.2 >= 1 && g.3 >= 1, "{g:?}");
        // S0-010, 20 pt text (measured live: header
        // "December 2026" 217 wide, ink bottom 42;
        // widest weekday 37 ink 6..24, widest day 30
        // ink 5..24, today 30 wide ink 6..24): the
        // card widens to 323 so the step (41) holds
        // the 37 box plus its gap — in the fixed 248
        // card the step capped at 28 and weekday
        // labels overlapped by 9 px — the header
        // fits its 287 bound, and the grid ends at
        // 303, the spacing_lg+spacing_xs right margin.
        assert_eq!(calendar_card_width(16, 4, 217, 37, 30), 323);
        assert_eq!(calendar_card_width(16, 4, 120, 21, 17), 248);
        // Round-6 clock card: standing width at default
        // ink, widens for a 20pt date line.
        assert_eq!(clock_card_width(24, 150, 170), 248);
        assert_eq!(clock_card_width(24, 200, 300), 348);
        assert_eq!(clock_card_width(24, 900, 900), 400);
        // Small screens: card <= 27% of width.
        assert_eq!(widget_scale(1280, 248), 1.0);
        assert_eq!(widget_scale(920, 248), 1.0);
        let s800 = widget_scale(800, 248);
        assert!(scaled(248, s800) <= 216, "800px card {}",
            scaled(248, s800));
        assert!(widget_scale(640, 248) >= 0.6);
        assert_eq!(scaled(248, 1.0), 248);
        assert_eq!(
            calendar_widget_geometry(323, 16, 8, 4, 12, 5, 42, 37, 30, 6, 24, 5, 24, 30, 0, 30, 6, 24),
            (287, 20, 37, 41, 48, 79, 28, 185, 150, 13, 231)
        );
        let g = calendar_widget_geometry(323, 16, 8, 4, 12, 6, 42, 37, 30, 6, 24, 5, 24, 30, 0, 30, 6, 24);
        assert!(g.3 >= g.2 + 4 && g.1 + 6 * g.3 + g.2 <= 323 - 20, "{g:?}");
        assert!(g.10 >= 79 + 5 * 28 + 24 + 12, "6-row card holds last row: {g:?}");
    }

    #[test]
    fn kind_names_roundtrip() {
        // Every name the shared config model can select maps
        // to a card here (a widget added to one side only
        // fails this, not the user's desktop).
        for (name, _) in markhor_core::widgets::KINDS {
            assert_eq!(Kind::from_name(name).map(|k| k.name()), Some(name));
        }
        assert_eq!(Kind::from_name("bogus"), None);
    }

    #[test]
    fn master_off_and_empty_selection_make_no_cards() {
        use markhor_core::widgets::WidgetsConfig;
        let on = WidgetsConfig::from_value(&serde_json::json!({
            "enabled": true, "widgets": ["clock", "weather"]
        }));
        assert_eq!(effective_kinds(&on), [Kind::Clock, Kind::Weather]);
        // Master off: no windows, selection kept for the
        // switch back on.
        let off = WidgetsConfig::from_value(&serde_json::json!({
            "enabled": false, "widgets": ["clock", "weather"]
        }));
        assert!(effective_kinds(&off).is_empty());
        assert_eq!(off.selected, ["clock", "weather"]);
        // Explicit empty selection stays empty (was Clock +
        // Calendar before the Settings switches).
        let none = WidgetsConfig::from_value(&serde_json::json!({"widgets": []}));
        assert!(effective_kinds(&none).is_empty());
        // Missing file keeps the historical default stack.
        let fresh = WidgetsConfig::from_value(&serde_json::json!({}));
        assert_eq!(effective_kinds(&fresh), [Kind::Clock, Kind::Calendar]);
        // The empty stack lays out without panicking.
        assert!(stack_shown(&[], &[], 36, 1000).is_empty());
        assert!(widget_stack_ys(&[], 36, 1000).is_empty());
    }
    #[test]
    fn all_five_fit_720p_in_columns() {
        // Audit heights class at 1280x720, dock_top ~632.
        let h = [92, 232, 120, 108, 96];
        let l = stack_layout(&h, 36, 632, 3);
        assert_eq!(l.len(), 5, "{:?}", l);
        assert!(l.iter().all(|(i, _, y)| y + h[*i] <= 628));
        assert!(l.iter().any(|(_, c, _)| *c == 1));
        // One column on a tall screen stays one column.
        assert!(stack_layout(&h, 36, 1400, 3).iter().all(|(_, c, _)| *c == 0));
    }
    #[test]
    fn weather_units_follow_the_app() {
        assert_eq!(convert_temp(20.0, false), 20.0);
        assert_eq!(convert_temp(20.0, true), 68.0);
        assert_eq!(convert_temp(-40.0, true), -40.0);
    }

    #[test]
    fn stale_label_units_and_stale_mark() {
        assert_eq!(stale_label(0), "just now");
        assert_eq!(stale_label(45), "45m ago");
        assert_eq!(stale_label(120), "2h ago");
        assert_eq!(stale_label(600), "10h ago · stale");
        assert_eq!(stale_label(60 * 24 * 3), "3d ago · stale");
        assert_eq!(stale_label(-5), "just now");
    }
}
