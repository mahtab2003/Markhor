// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-clock — Clock for Markhor (v0.0.8 ecosystem): World Clock,
//! Alarms, Stopwatch, Timer in the macOS Clock layout.
//!
//! Cities and alarms persist in ~/.config/markhor/clock.toml. City
//! times come from the system tz database via `date` with TZ set
//! (the same source every other program uses). Alarms fire real
//! notifications through org.freedesktop.Notifications once per
//! day (fired_date is persisted); `--check` runs one alarm check
//! headlessly for the proof scripts.

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{decode_key, edit_line, fmt_date, fmt_time, heading, parse_time, HitKind, HoverTracker, Hits, Key};
use markhor_theme::{LiveTheme, Metrics, Theme};

#[derive(Clone)]
struct City {
    name: String,
    tz: String,
}

#[derive(Clone)]
struct ExtraTimer {
    label: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    total: std::time::Duration,
    deadline: std::time::Instant,
}

impl ExtraTimer {
    fn left(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(std::time::Instant::now())
    }
}

/// Remaining-time label for a timer row. Pure for tests.
fn timer_left_label(left: std::time::Duration) -> String {
    let secs = left.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

#[derive(Clone)]
struct Alarm {
    id: String,
    time: (u32, u32),
    label: String,
    enabled: bool,
    fired_date: String,
    repeat: Vec<u32>, // 0=Mon..6=Sun; empty = every day
    sound: String,
    snooze_until: i64, // unix secs, 0 = none
}
const SOUNDS: &[&str] = &["Default", "Bell", "Chime", "None"];
/// Stopwatch lap lines from cumulative lap marks: each
/// line shows the lap's own split time and the running
/// total; with 2+ laps the fastest/slowest splits are
/// marked (macOS Clock behaviour). Pure for tests.
fn lap_lines(laps: &[std::time::Duration]) -> Vec<String> {
    let fmt = |d: std::time::Duration| {
        let ms = d.as_millis();
        format!("{}:{:02}.{:02}", ms / 60000, (ms / 1000) % 60, (ms / 10) % 100)
    };
    let splits: Vec<std::time::Duration> = laps.iter().enumerate()
        .map(|(i, lap)| if i == 0 { *lap } else { lap.saturating_sub(laps[i - 1]) })
        .collect();
    let (fast, slow) = if splits.len() >= 2 {
        let f = splits.iter().enumerate().min_by_key(|(_, d)| *d).map(|(i, _)| i);
        let sl = splits.iter().enumerate().max_by_key(|(_, d)| *d).map(|(i, _)| i);
        if splits.iter().min() == splits.iter().max() { (None, None) } else { (f, sl) }
    } else {
        (None, None)
    };
    laps.iter().enumerate().map(|(i, lap)| {
        let mark = if Some(i) == fast {
            " \u{00b7} fastest"
        } else if Some(i) == slow {
            " \u{00b7} slowest"
        } else {
            ""
        };
        format!("Lap {} \u{2014} {} (total {}){}", i + 1, fmt(splits[i]), fmt(*lap), mark)
    }).collect()
}

fn play_sound(name: &str) {
    if name == "None" { return; }
    // Real system sound files only; absent file = notification only.
    let cands = ["/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga",
        "/usr/share/sounds/freedesktop/stereo/bell.oga",
        "/usr/share/sounds/freedesktop/stereo/complete.oga",
        "/usr/share/sounds/alsa/Front_Center.wav"];
    let idx = match name { "Bell" => 1, "Chime" => 2, _ => 0 };
    for f in cands.iter().skip(idx).chain(cands.iter()) {
        if std::path::Path::new(f).exists() {
            for player in ["paplay", "pw-play", "aplay"] {
                if std::process::Command::new(player).arg(f).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok() { return; }
            }
            return;
        }
    }
}
fn zone_list() -> Vec<String> {
    // Recursive: America/Argentina/Buenos_Aires,
    // America/Indiana/Indianapolis etc. were missing from
    // the city picker entirely (one level only).
    fn walk(dir: &std::path::Path, prefix: &str, out: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                match e.file_type() {
                    Ok(t) if t.is_dir() => {
                        walk(&e.path(), &format!("{}/{}", prefix, name), out)
                    }
                    Ok(t) if t.is_file() => out.push(format!("{}/{}", prefix, name)),
                    _ => {}
                }
            }
        }
    }
    let mut out = Vec::new();
    for cont in ["Africa","America","Asia","Atlantic","Australia","Europe","Indian","Pacific"] {
        walk(
            &std::path::Path::new("/usr/share/zoneinfo").join(cont),
            cont,
            &mut out,
        );
    }
    out.sort();
    out.dedup();
    out
}

fn config_path() -> std::path::PathBuf {
    markhor_core::config_file("clock.toml")
}

fn load_state() -> (Vec<City>, Vec<Alarm>, u64) {
    let v = markhor_core::read_toml_json(&config_path());
    let mut cities = Vec::new();
    if let Some(arr) = v.get("cities").and_then(|c| c.as_array()) {
        for c in arr {
            if let (Some(n), Some(z)) = (c.get("name").and_then(|x| x.as_str()), c.get("tz").and_then(|x| x.as_str())) {
                // A bogus stored zone silently rendered as
                // UTC in `date`; only zone-shaped names load.
                if !z.is_empty()
                    && z.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
                    && !z.contains("..")
                {
                    cities.push(City { name: n.to_string(), tz: z.to_string() });
                }
            }
        }
    }
    if cities.is_empty() {
        cities = vec![
            City { name: "London".into(), tz: "Europe/London".into() },
            City { name: "New York".into(), tz: "America/New_York".into() },
            City { name: "Dubai".into(), tz: "Asia/Dubai".into() },
            City { name: "Tokyo".into(), tz: "Asia/Tokyo".into() },
        ];
    }
    let mut alarms = Vec::new();
    if let Some(arr) = v.get("alarms").and_then(|c| c.as_array()) {
        for a in arr {
            let time = a.get("time").and_then(|x| x.as_str()).and_then(parse_time).unwrap_or((7, 0));
            alarms.push(Alarm {
                id: a.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                time,
                label: a.get("label").and_then(|x| x.as_str()).unwrap_or("Alarm").to_string(),
                enabled: a.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true),
                fired_date: a.get("fired_date").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                repeat: {
                    // Sanitize: values >6 (or wrapping through
                    // `as u32`) displayed as a weekday via %7
                    // but never fired.
                    let mut days: Vec<u32> = a
                        .get("repeat")
                        .and_then(|x| x.as_array())
                        .map(|r| {
                            r.iter()
                                .filter_map(|d| d.as_u64())
                                .filter(|d| *d <= 6)
                                .map(|d| d as u32)
                                .collect()
                        })
                        .unwrap_or_default();
                    days.sort();
                    days.dedup();
                    days
                },
                sound: a.get("sound").and_then(|x| x.as_str()).unwrap_or("Default").to_string(),
                snooze_until: a.get("snooze_until").and_then(|x| x.as_i64()).unwrap_or(0),
            });
        }
    }
    // Cap at 7 days (round-6): u64::MAX seconds made
    // Instant arithmetic overflow downstream.
    let timer_secs = v.get("timer_secs").and_then(|x| x.as_u64())
        .unwrap_or(600).min(7 * 24 * 3600);
    (cities, alarms, timer_secs)
}

fn save_state(cities: &[City], alarms: &[Alarm], timer_secs: u64) {
    let v = serde_json::json!({
        "cities": cities.iter().map(|c| serde_json::json!({"name": c.name, "tz": c.tz})).collect::<Vec<_>>(),
        "alarms": alarms.iter().map(|a| serde_json::json!({
            "id": a.id, "time": fmt_time(a.time.0, a.time.1), "label": a.label,
            "enabled": a.enabled, "fired_date": a.fired_date,
            "repeat": a.repeat, "sound": a.sound, "snooze_until": a.snooze_until,
        })).collect::<Vec<_>>(),
        "timer_secs": timer_secs,
    });
    let _ = markhor_core::write_toml_json(&config_path(), &v);
}

/// (HH:MM:SS, weekday) in a tz-database zone, via `date`.
fn time_in(tz: &str) -> Option<(u32, u32, u32, String)> {
    let out = std::process::Command::new("date")
        .arg("+%H %M %S %A")
        .env("TZ", tz)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() == 4 {
        Some((p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?, p[3].to_string()))
    } else {
        None
    }
}

/// Zone UTC offset in seconds via one `date +%z`.
fn tz_offset(tz: &str) -> Option<i64> {
    let out = std::process::Command::new("date")
        .arg("+%z").env("TZ", tz).output().ok()?;
    parse_offset(String::from_utf8_lossy(&out.stdout).trim())
}

fn parse_offset(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 5 || !(b[0] == b'+' || b[0] == b'-') { return None; }
    let h: i64 = s[1..3].parse().ok()?;
    let m: i64 = s[3..5].parse().ok()?;
    if h > 14 || m > 59 { return None; }
    let v = h * 3600 + m * 60;
    Some(if b[0] == b'-' { -v } else { v })
}

/// (h, m, s, weekday) for unix+offset. 1970-01-01 = Thursday
/// (Monday-first index 3).
fn time_from_offset(unix: i64, off: i64) -> (u32, u32, u32, String) {
    let local = unix + off;
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let wd = (days + 3).rem_euclid(7) as usize;
    ((sod / 3600) as u32, ((sod % 3600) / 60) as u32,
     (sod % 60) as u32, markhor_appkit::WEEKDAYS[wd].to_string())
}

/// S14-243: an alarm time as shown/edited — the chosen
/// 12/24-hour format (panel.toml clock_24h via core).
/// Storage stays canonical 24-hour HH:MM (fmt_time), so
/// flipping the setting never rewrites clock.toml.
fn alarm_time_text(h: u32, mi: u32) -> String {
    markhor_core::fmt_clock(h, mi, None)
}

/// Parse an edited alarm time in either format:
/// "19:30", "7:30 PM", "7:30pm", "12:00 AM". A bare
/// hour is 24-hour (the old editor's meaning), so an
/// existing habit never silently shifts by 12 hours.
fn parse_alarm_time(s: &str) -> Option<(u32, u32)> {
    let t = s.trim().to_ascii_uppercase();
    let (body, pm) = if let Some(b) = t.strip_suffix("PM") {
        (b.trim_end(), Some(true))
    } else if let Some(b) = t.strip_suffix("AM") {
        (b.trim_end(), Some(false))
    } else {
        (t.as_str(), None)
    };
    let (h, mi) = parse_time(body)?;
    match pm {
        None => Some((h, mi)),
        Some(pm) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            Some((match (h, pm) {
                (12, false) => 0,
                (12, true) => 12,
                (h, true) => h + 12,
                (h, false) => h,
            }, mi))
        }
    }
}

/// R139: an alarm is due in its minute and for a
/// 60-minute grace after it (machine asleep / check
/// ran late) — before, missing the exact minute meant
/// no alarm that day. Pure for tests.
fn alarm_due(a: &Alarm, now_h: u32, now_mi: u32, today: &str, wd: u32) -> bool {
    alarm_due_day(a, now_h, now_mi, today, "", wd).is_some()
}

/// R193: grace across midnight. A 23:30 alarm checked at
/// 00:15 next day (machine asleep) had negative diff and
/// never fired; repeat weekday was also today's, not the
/// alarm day's. Returns the date to stamp fired_date
/// (yesterday for the wrapped case, so tomorrow's wrap
/// is not blocked). Pure.
fn alarm_due_day<'a>(a: &Alarm, now_h: u32, now_mi: u32,
                     today: &'a str, yesterday: &'a str, wd: u32)
    -> Option<&'a str>
{
    if !a.enabled {
        return None;
    }
    let alarm_min = (a.time.0 * 60 + a.time.1) as i64;
    let now_min = (now_h * 60 + now_mi) as i64;
    let repeat_ok = |d: u32| a.repeat.is_empty() || a.repeat.contains(&d);
    if (0..=60).contains(&(now_min - alarm_min))
        && a.fired_date != today && repeat_ok(wd) {
        return Some(today);
    }
    if !yesterday.is_empty()
        && (0..=60).contains(&(now_min + 1440 - alarm_min))
        && a.fired_date != yesterday && a.fired_date != today
        && repeat_ok((wd + 6) % 7) {
        return Some(yesterday);
    }
    None
}

/// fired_date to store on create/edit: an alarm set for
/// a time already past today must not fire at once
/// inside the grace window; it starts tomorrow.
fn initial_fired_date(time: (u32, u32)) -> String {
    let now = markhor_appkit::now_local();
    if (time.0 * 60 + time.1) <= (now.h * 60 + now.mi) {
        fmt_date(&now.date)
    } else {
        String::new()
    }
}

/// Fire any alarm due (with grace). Returns how many fired.
fn fire_due_alarms(alarms: &mut Vec<Alarm>) -> usize {
    let now = markhor_appkit::now_local();
    let today = fmt_date(&now.date);
    let mut fired = 0;
    let wd = markhor_appkit::weekday(now.date.y, now.date.m, now.date.d) as u32;
    for a in alarms.iter_mut() {
        // A snooze must not resurrect a disabled alarm.
        let snoozed_due = a.enabled
            && a.snooze_until > 0
            && markhor_appkit::now_unix() >= a.snooze_until;
        let yesterday = fmt_date(&markhor_appkit::civil_from_days(
            markhor_appkit::days_from_civil(now.date.y, now.date.m, now.date.d) - 1));
        let due_day = alarm_due_day(a, now.h, now.mi, &today, &yesterday, wd);
        if due_day.is_some() || snoozed_due {
            if markhor_appkit::notify("markhor-clock", &a.label, &format!("Alarm — {} (Snooze/Dismiss in Clock)", alarm_time_text(a.time.0, a.time.1)), "preferences-system-time") {
                play_sound(&a.sound.clone());
                a.fired_date = due_day.unwrap_or(&today).to_string();
                a.snooze_until = 0;
                fired += 1;
            }
        }
    }
    fired
}

fn draw_analog(ctx: &cairo::Context, cx: f64, cy: f64, r: f64, h: u32, mi: u32, s: u32, t: &markhor_theme::Theme) {
    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, t.colors.c(&t.colors.surface));
    let _ = ctx.fill();
    ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, t.colors.c(&t.colors.border));
    ctx.set_line_width(1.0);
    let _ = ctx.stroke();
    for i in 0..12 {
        let a = (i as f64) * std::f64::consts::TAU / 12.0;
        let inner = if i % 3 == 0 { r - 7.0 } else { r - 4.0 };
        ctx.move_to(cx + inner * a.sin(), cy - inner * a.cos());
        ctx.line_to(cx + (r - 2.0) * a.sin(), cy - (r - 2.0) * a.cos());
        markhor_render::set(ctx, t.colors.c(&t.colors.text_secondary));
        ctx.set_line_width(1.2);
        let _ = ctx.stroke();
    }
    let hand = |angle: f64, len: f64, width: f64, col: markhor_theme::Rgba| {
        ctx.move_to(cx, cy);
        ctx.line_to(cx + len * angle.sin(), cy - len * angle.cos());
        markhor_render::set(ctx, col);
        ctx.set_line_width(width);
        let _ = ctx.stroke();
    };
    let text_col = t.colors.c(&t.colors.text);
    hand(((h % 12) as f64 + mi as f64 / 60.0) * std::f64::consts::TAU / 12.0, r * 0.52, 3.0, text_col);
    hand((mi as f64 + s as f64 / 60.0) * std::f64::consts::TAU / 60.0, r * 0.78, 2.0, text_col);
    hand(s as f64 * std::f64::consts::TAU / 60.0, r * 0.85, 1.0, markhor_theme::Rgba::rgb("#ff9f0a"));
}

/// v0.0.19: shared control states, read against the PREVIOUS
/// frame's complete hit list (the current one is still being
/// built while drawing).
#[allow(clippy::too_many_arguments)]
fn btn_dis(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, disabled: bool, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    st.disabled = disabled;
    markhor_appkit::button_state(ctx, hits, x, y, w, label, active, action, st, m, t);
}
#[allow(clippy::too_many_arguments)]
fn btn(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, m: &Metrics, t: &Theme) {
    btn_dis(tr, prev, hits, ctx, x, y, w, label, active, action, false, m, t);
}
/// v0.0.142: btn with a caller-chosen label inset
/// token (compact day row; sizing and ellipsising
/// agree via day_row_geometry).
#[allow(clippy::too_many_arguments)]
fn btn_inset(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, m: &Metrics, t: &Theme, inset: i32) {
    let st = tr.state(prev, action);
    markhor_appkit::button_state_inset(ctx, hits, x, y, w, label, active, action, st, m, t, inset);
}
#[allow(clippy::too_many_arguments)]
fn field(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, text: &str, cursor: usize, focused: bool, placeholder: &str, action: &str, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    let focused = focused || st.focused;
    st.focused = focused;
    markhor_appkit::text_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, st, m, t);
}
fn tint(c: markhor_theme::Rgba, ink: markhor_theme::Rgba, a: f64) -> markhor_theme::Rgba {
    markhor_theme::Rgba(c.0 + (ink.0 - c.0) * a, c.1 + (ink.1 - c.1) * a, c.2 + (ink.2 - c.2) * a, c.3)
}

struct Clock {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    prev_hits: Hits,
    tracker: HoverTracker,
    picker: Option<markhor_appkit::Picker>,
    last_caret_draw: std::time::Instant,
    tab: u8, // 0 world, 1 alarms, 2 stopwatch, 3 timer
    cities: Vec<City>,
    alarms: Vec<Alarm>,
    f_city: String,
    f_city_c: usize,
    f_alarm_time: String,
    f_alarm_time_c: usize,
    f_alarm_label: String,
    f_alarm_label_c: usize,
    focus: u8,
    status: String,
    editing_alarm: Option<usize>,
    form_repeat: Vec<u32>,
    form_sound: String,
    ringing: Option<usize>,
    // Stopwatch.
    sw_start: Option<std::time::Instant>,
    sw_elapsed: std::time::Duration,
    sw_laps: Vec<std::time::Duration>,
    // Timer.
    /// Phase 4 (§6.2 Timers): additional concurrent timers
    /// beyond the main one, each with its own deadline.
    extra_timers: Vec<ExtraTimer>,
    timer_total: std::time::Duration,
    timer_left: std::time::Duration,
    timer_start: Option<std::time::Instant>,
    f_timer_min: String,
    f_timer_min_c: usize,
    last_second: i64,
    // Item I1: context menu + clipboard (alarm / city rows).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    // v0.0.81: Alarms list scrollbar (row units).
    alarm_scroll: i32,
    alarm_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_alarm_scroll: std::time::Instant,
    // v0.0.82: World Clock city list scrollbar (row units).
    city_scroll: i32,
    city_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_city_scroll: std::time::Instant,
    // v0.0.83: Stopwatch lap list scrollbar (row units).
    lap_scroll: i32,
    lap_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_lap_scroll: std::time::Instant,
    // v0.0.91: Add-city zone suggestions scrollbar (row units).
    suggest_scroll: i32,
    suggest_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_suggest_scroll: std::time::Instant,
    menu_alarm: Option<usize>,
    menu_city: Option<usize>,
    // v0.0.113 last logged alarm label geometries.
    alarm_label_log: Vec<String>,
    // v0.0.114 last logged city label geometries.
    city_label_log: Vec<String>,
    // v0.0.115 last logged ringing label geometries.
    ringing_label_log: Vec<String>,
    // v0.0.127 last logged status line geometries.
    status_log: Vec<String>,
    // v0.0.139 last logged World Clock hero geometries.
    hero_log: Vec<String>,
    // v0.0.140 last logged Add-city label geometries.
    add_city_log: Vec<String>,
    // v0.0.141 last logged city-line / New-alarm
    // heading geometries.
    city_lines_log: Vec<String>,
    new_alarm_log: Vec<String>,
    // v0.0.142 last logged tab / day-row geometries.
    tabs_log: Vec<String>,
    day_row_log: Vec<String>,
    // v0.0.143 last logged Timer row geometries.
    timer_log: Vec<String>,
    // v0.0.144 last logged Stopwatch / empty-Alarms
    // geometries; sw_lap_top is the lap list top the
    // last Stopwatch paint derived (scrollbar/wheel
    // hit-tests read it, painting writes it).
    stopwatch_log: Vec<String>,
    no_alarms_log: Vec<String>,
    sw_lap_top: i32,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    tz_cache: std::collections::HashMap<String, (i64, i64)>, // tz -> (fetched_unix, offset_secs)
}

/// v0.0.81 Alarms list scrollbar. Audit: alarms were
/// painted from y=116 at a 46 px pitch and truncated at
/// the fold — 6 rows reachable in the default 720x560
/// window, every later alarm's toggle/remove/edit
/// unreachable by any means (no offset, no wheel, no
/// thumb), unlike macOS. The list now genuinely scrolls
/// in row units with the shared appkit scrollbar math,
/// one geometry helper shared by painting and the press
/// hit-test, mirroring the Store sidebars (v0.0.79/80).
const ALARM_TOP: i32 = 116;
fn alarm_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }
fn alarm_row_h(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height - m.spacing_xs }

fn alarm_visible_rows(h: i32, m: &Metrics) -> i32 {
    // Painted rows: y = 116, 162, ... while the next row
    // top stays <= h-170 (the old draw loop's break).
    ((h - 170 - ALARM_TOP).max(0) / alarm_pitch(&m) + 1).max(1)
}

struct AlarmScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn alarm_scrollbar(w: i32, h: i32, total: usize, off: i32, m: &Metrics) -> Option<AlarmScrollbar> {
    let visible = alarm_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * alarm_pitch(&m) + alarm_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        ALARM_TOP, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (the remove button ends at w-36); the press is
    // checked before the row/toggle/remove hits.
    Some(AlarmScrollbar {
        track_x: w - 14, track_y: ALARM_TOP, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.113 Alarm row label bound. Audit: draw_alarms
/// painted the "label \u{00b7} days \u{00b7} sound" line unbounded via
/// draw_text_vcenter at x=110, with the toggle pill at
/// w-130, so a long user alarm label ran under the pill
/// and past the window edge. Now the line ellipsises
/// into the width left after the spacing_lg margin
/// before the pill (max_w=464 at the default 720-wide
/// window, ending 16 before the pill), ink still
/// vertically centred and left-aligned, so it never
/// crosses the pill at any label length and a short
/// label paints exactly as before.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn alarm_label_max_w(w: i32, margin: i32) -> f64 {
    alarm_row_geometry(w, margin, 8, 0.0).1
}

/// v0.0.140 Alarm row time bound. Audit: draw_alarms
/// painted the alarm time unbounded via draw_text at
/// x=24 in font_size*1.7 bold, with the label line at
/// fixed x=110, so at font_size 17 the time measures
/// 99 px and ends at 123, under the label. Now the
/// label x derives from the measured time width plus
/// the spacing_sm gap (never left of the old 110, so
/// the default text size paints exactly as before:
/// time ends at 87, label_x=110, max_w=464) and the
/// label box shrinks to keep the spacing_lg margin
/// before the toggle pill (font_size 17: label_x=131,
/// max_w=443, ending at 574). The time itself
/// ellipsises into the width before the label, so it
/// can never cross it. Returns (label_x, label_max_w).
fn alarm_row_geometry(w: i32, margin: i32, gap: i32, time_w: f64) -> (i32, f64) {
    let label_x = 110.max((24.0 + time_w).ceil() as i32 + gap);
    let label_max = ((w - 130) as f64 - label_x as f64 - margin as f64).max(0.0);
    (label_x, label_max)
}

/// v0.0.114 World Clock city label bound. Audit:
/// draw_world painted the city name and the
/// "tz · Day/Night" line unbounded via
/// draw_text_vcenter at x=84, with the time box at
/// w-190, so a long user city name (add-city accepts
/// any zone string `date` parses, and the name is
/// derived from it) ran under the time and past the
/// window edge. Now both lines ellipsise into the
/// width left after the spacing_lg margin before
/// the time box (max_w=430 at the default 720-wide
/// window, ending 16 before the time), ink still
/// vertically centred and left-aligned, so they
/// never cross the time at any name length and a
/// short name paints exactly as before.
fn city_label_max_w(w: i32, margin: i32) -> f64 {
    ((w - 190) as f64 - 84.0 - margin as f64).max(0.0)
}

/// v0.0.115 Alarm ringing label bound. Audit:
/// draw_alarms painted the "Alarm ringing: {label}"
/// line unbounded via draw_text at x=24, with the
/// Snooze button at x=300, so a long user alarm
/// label ran under the Snooze/Dismiss buttons and
/// past the window edge. Now the line ellipsises
/// into the width left after the spacing_lg margin
/// before the Snooze button (max_w=260 at default
/// tokens, ending 16 before the button), ink at the
/// same top-left origin as before, so it never
/// crosses the buttons at any label length and a
/// short label paints exactly as before.
fn ringing_label_max_w(margin: i32) -> f64 {
    (300.0 - 24.0 - margin as f64).max(0.0)
}

/// v0.0.127 Status line bound. Audit: draw_body
/// painted the status line unbounded via draw_text
/// at (24, h - 24), and "Timer set to {mins}
/// minutes" takes user-typed minutes, so a long
/// entry ran past the window edge at narrow
/// widths. Now the line ellipsises into the width
/// left after the spacing_lg right margin (max_w=
/// 680 at the default 720-wide window, ending 16
/// before the right edge), ink at the same origin,
/// so a line that fits paints exactly as before.
fn status_max_w(w: i32, margin: i32) -> f64 {
    (w as f64 - 24.0 - margin as f64).max(0.0)
}

/// v0.0.139 World Clock hero bound. Audit: draw_world
/// painted the "Local Time" title, the big local time
/// and the weekday/date line unbounded via draw_text
/// at x=176 with fixed y 96/118/156, so at larger
/// customised text sizes the date ink (161..183 at
/// font_size 17) overlapped the time ink (130..169),
/// and the longest date ("Wednesday 30 September",
/// 283 px at font_size 17, 187 px even at the default
/// text size) ran past the edge at narrow widths.
/// Now all three lines ellipsise into the width left
/// after the spacing_lg right margin (max_w=528 at
/// the default 720-wide window, ending 16 before the
/// right edge), the time y derives from the measured
/// title ink bottom plus the spacing_sm gap (never
/// above the old 118) and the date y from the
/// measured time ink bottom plus the spacing_sm gap
/// (never above the old 156), so the lines never
/// overlap and a line that fits paints exactly as
/// before (default time_y=118, date_y=156; font_size
/// 17 date_y=172, date ink 177..199, clear of the
/// city rows at CITY_TOP=248). Ink arguments are
/// relative to each line's layout origin. Returns
/// (max_w, time_y, date_y).
fn hero_geometry(
    w: i32,
    margin: i32,
    gap: i32,
    title_ink_bottom: i32,
    time_ink_top: i32,
    time_ink_bottom: i32,
    date_ink_top: i32,
) -> (f64, i32, i32) {
    let max_w = (w as f64 - 176.0 - margin as f64).max(0.0);
    let time_y = 118.max(96 + title_ink_bottom + gap - time_ink_top);
    let date_y = 156.max(time_y + time_ink_bottom + gap - date_ink_top);
    (max_w, time_y, date_y)
}

/// v0.0.140 Add-city label bound. Audit: draw_world
/// painted the "Add city (IANA zone, e.g.
/// Asia/Karachi)" label unbounded via draw_text at
/// (24, h-76), with the field at h-54, so at
/// font_size 17 its ink bottom (rel 31) overlapped
/// the field and its 405 px width ran past narrow
/// edges. Now the label ellipsises into the width
/// left after the spacing_lg right margin (max_w=680
/// at the default 720-wide window, ending at 704) and
/// its y derives from the measured ink bottom plus
/// the spacing_xs gap above the field (never below
/// the old h-76; default ink bottom rel 20 sat only
/// 2 px above the field, so label_y=h-78 with ink
/// bottom h-58; font_size 17 label_y=h-89, ink
/// bottom h-58, clear of the field at h-54 and of the
/// first suggestion row ending at h-84 (ink top h-82)). Ink argument
/// is relative to the label's layout origin. Returns
/// (max_w, label_y, field_y).
fn add_city_geometry(
    w: i32,
    h: i32,
    margin: i32,
    gap: i32,
    ink_bottom: i32,
) -> (f64, i32, i32) {
    let max_w = (w as f64 - 24.0 - margin as f64).max(0.0);
    let field_y = h - 54;
    let label_y = (h - 76).min(field_y - gap - ink_bottom);
    (max_w, label_y, field_y)
}

/// v0.0.141 City-row line separation. Audit:
/// draw_world centred the city name ink in a fixed
/// 22 px box at the row top and the "tz \u{00b7} Day/Night"
/// ink in a fixed 19 px box at y+21, so at larger
/// customised text sizes the two ink boxes overlapped
/// (visible in the v0.0.140 World Clock screenshots:
/// the name ink ran into the tz line). Now the tz box
/// drops so its ink clears the name ink bottom by the
/// spacing_xs gap, and if that would push the tz ink
/// past y+46 (the 48 px pitch less 2), both boxes
/// rise together by the excess (the city-row scene
/// node reaches 4 px above the row so the risen
/// name ink is not clipped). Measured at font_size
/// 17: name ink 18 px (24 with a descender, e.g.
/// Tokyo), tz ink 20 px; the old boxes left a 0.5 px
/// gap, and Tokyo's name ink overlapped the tz ink
/// by 2.5 px. At the default text size the measured
/// ink already clears by more than the gap, so both
/// boxes keep their old positions exactly. Ink
/// heights are the measured pixel-extent heights.
/// Returns (name_box_y, tz_box_y).
fn city_lines_geometry(y: i32, gap: i32, name_ink_h: f64, tz_ink_h: f64) -> (i32, i32) {
    let name_bottom = y as f64 + (22.0 - name_ink_h) / 2.0 + name_ink_h;
    let tz_top = (y + 21) as f64 + (19.0 - tz_ink_h) / 2.0;
    let shift = (name_bottom + gap as f64 - tz_top).ceil().max(0.0) as i32;
    let tz_bottom = tz_top + shift as f64 + tz_ink_h;
    let rise = (tz_bottom - (y + 46) as f64).ceil().max(0.0) as i32;
    (y - rise, y + 21 + shift - rise)
}

/// v0.0.141 "New alarm" heading bound. Audit:
/// draw_alarms painted the heading unbounded via
/// draw_text at (24, h-128), with the time/label
/// fields at h-104, so at font_size 17 its ink
/// bottom overlapped the fields (visible in the
/// v0.0.140 Alarms screenshots). Now the heading
/// ellipsises into the width left after the
/// spacing_lg right margin (max_w=680 at the default
/// 720-wide window, ending at 704) and its y derives
/// from the measured ink bottom plus the spacing_xs
/// gap above the fields (never below the old h-128),
/// the same pattern as the v0.0.140 Add-city label.
/// Ink argument is relative to the heading's layout
/// origin. Returns (max_w, heading_y, field_y).
fn new_alarm_geometry(
    w: i32,
    h: i32,
    margin: i32,
    gap: i32,
    ink_bottom: i32,
) -> (f64, i32, i32) {
    let max_w = (w as f64 - 24.0 - margin as f64).max(0.0);
    let field_y = h - 104;
    let heading_y = (h - 128).min(field_y - gap - ink_bottom);
    (max_w, heading_y, field_y)
}

/// v0.0.142 Segmented tab width. Audit: draw_body
/// painted the four tabs in fixed 118 px buttons, so
/// at larger customised text sizes the labels
/// ellipsised inside the row_padding_x inset
/// ("World ...", "Stopwa..." at font_size 17,
/// visible in the v0.0.141 screenshots). Now the
/// equal tab width derives from the widest measured
/// label plus the row_padding_x inset on both sides
/// (never narrower than the old 118, so the default
/// text size paints exactly as before), capped so
/// the row keeps the spacing_lg right margin at
/// narrow widths (labels ellipsise only when the
/// window genuinely has no room). Returns tab_w.
fn tab_width(w: i32, margin: i32, widest_label_w: f64, pad: i32) -> i32 {
    // R71: segmented control fills the content width
    // (was label-sized, leaving ~160px dead space at
    // the right of the row); the cap still bounds it
    // inside the right margin at narrow widths.
    let _needed = 118.max(widest_label_w.ceil() as i32 + 2 * pad.max(0));
    ((w - 24 - margin - 18) / 4).max(0)
}

/// v0.0.142 Alarm day-row geometry. Audit:
/// draw_alarms painted the seven day buttons in
/// fixed 46 px buttons on a 52 px pitch with the
/// Sound button fixed at x=396 w=110, so the labels
/// never fitted: even at the default text size the
/// widest day label measures 31 px against the
/// 26 px inside the insets and "Sound: Default"
/// 102 px against 90 px, and at font_size 17 every
/// day label ellipsised to "..." and the Sound
/// label truncated ("Sound...", visible in the
/// v0.0.141 Alarms screenshots). Now the day width
/// derives from the
/// widest measured day label plus the compact
/// selection_padding_x inset on both sides (the
/// v0.0.85 Calculator compact-row token; the
/// row_padding_x inset on seven buttons left no
/// room for the Sound label at font_size 17),
/// never narrower than the old 46, the pitch keeps
/// a spacing_xs gap, the Sound button follows the
/// row after a spacing_sm gap and widens to its
/// measured label plus row_padding_x insets (never
/// narrower than the old 110; at the default text
/// size the row is 47/51/385/122, ending at 507,
/// at font_size 17 65/69/511/179 ending at 690).
/// Caps keep the whole row inside the
/// spacing_lg right margin at narrow widths: the day
/// width caps first (reserving the old 110 for
/// Sound), then the Sound width caps at the margin,
/// so labels ellipsise only when the window
/// genuinely has no room. Returns
/// (day_w, pitch, sound_x, sound_w).
#[allow(clippy::too_many_arguments)]
fn day_row_geometry(
    w: i32,
    margin: i32,
    widest_day_w: f64,
    sound_label_w: f64,
    day_pad: i32,
    sound_pad: i32,
    gap: i32,
    sound_gap: i32,
) -> (i32, i32, i32, i32) {
    let needed_day = 46.max(widest_day_w.ceil() as i32 + 2 * day_pad.max(0));
    let cap_day = ((w - margin - 24 - sound_gap - 6 * gap - 110) / 7).max(0);
    let day_w = needed_day.min(cap_day);
    let pitch = day_w + gap;
    let sound_x = 24 + 6 * pitch + day_w + sound_gap;
    let needed_sound = 110.max(sound_label_w.ceil() as i32 + 2 * sound_pad.max(0));
    let sound_w = needed_sound.min((w - margin - sound_x).max(0));
    (day_w, pitch, sound_x, sound_w)
}

/// v0.0.143 Timer row geometry. Audit: draw_sw_timer
/// painted the "Minutes" label unbounded at x=24
/// with its field fixed at x=90 and the Set/Start/
/// Reset buttons fixed at x=172/290/408 w=110, and
/// the six preset buttons in fixed 78 px buttons on
/// an 86 px pitch, so at font_size 17 the label ran
/// under the field and the widest preset label
/// ("60 min") ellipsised inside the row_padding_x
/// insets. Now the field x derives from the
/// measured label plus the spacing_sm gap (never
/// left of the old 90, so the default text size
/// paints exactly as before), the three buttons
/// follow after spacing_sm gaps (never left of
/// their old x), and the equal preset width derives
/// from the widest measured preset label plus
/// row_padding_x insets (never narrower than 78)
/// on a spacing_sm pitch gap. Caps keep both rows
/// inside the spacing_lg right margin at narrow
/// widths: the preset width caps first, the three
/// control buttons shrink equally, and the field x
/// caps so the field itself stays inside the
/// margin (the label then ellipsises into the room
/// before the field). Returns (field_x, set_x,
/// start_x, reset_x, btn_w, preset_w, preset_pitch).
#[allow(clippy::too_many_arguments)]
fn timer_geometry(
    w: i32,
    margin: i32,
    minutes_label_w: f64,
    widest_preset_w: f64,
    pad: i32,
    gap: i32,
) -> (i32, i32, i32, i32, i32, i32, i32) {
    let gap = gap.max(0);
    let needed_field = 90.max(24 + minutes_label_w.ceil() as i32 + gap);
    let cap_field = (w - margin - 70 - 3 * gap).max(24);
    let field_x = needed_field.min(cap_field);
    let set_x = 172.max(field_x + 70 + gap);
    let btn_w = 110.min(((w - margin - set_x - 2 * gap) / 3).max(0));
    let start_x = set_x + btn_w + gap;
    let reset_x = start_x + btn_w + gap;
    let needed_preset = 78.max(widest_preset_w.ceil() as i32 + 2 * pad.max(0));
    let cap_preset = ((w - 24 - margin - 5 * gap) / 6).max(0);
    let preset_w = needed_preset.min(cap_preset);
    (field_x, set_x, start_x, reset_x, btn_w, preset_w, preset_w + gap)
}

/// v0.0.143 Timer control-row y. Audit: the big
/// countdown was painted at y=130 at font_size*4
/// with the control row fixed at y=218 and presets
/// at y=268, so at font_size 17 the countdown ink
/// ran under the Set/Start/Reset buttons (visible
/// in the first v0.0.143 captures). Now the control
/// row drops so it clears the measured ink bottom
/// by the spacing_sm gap (never above the old
/// 218, so the default text size paints exactly
/// as before) and the preset row follows 50 px
/// below it. Returns (control_y, preset_y).
fn timer_row_ys(big_ink_bottom: i32, gap: i32) -> (i32, i32) {
    let control_y = 218.max(big_ink_bottom + gap.max(0));
    (control_y, control_y + 50)
}

/// v0.0.144 Stopwatch geometry. Audit: draw_sw_timer
/// painted the big elapsed at y=130 at font_size*4
/// with the Start/Lap/Reset row fixed at y=220
/// (x=24/142/260 w=110) and the lap lines unbounded
/// via draw_text from y=270, so at font_size 17 the
/// elapsed ink ran under the buttons (the same
/// measured ink as the v0.0.143 Timer countdown)
/// and a long lap line ran past narrow edges, as
/// did the fixed button row itself (ending at 370
/// in a 320-wide window). Now the control row drops
/// so it clears the measured ink bottom by the
/// spacing_sm gap (never above the old 220, so the
/// default text size paints exactly as before), the
/// lap list top follows 50 px below it (never above
/// the old LAP_TOP=270; the lap scrollbar/visible-
/// rows math takes the derived top), the three
/// buttons shrink equally to keep the spacing_lg
/// right margin at narrow widths, and each lap line
/// ellipsises into the width left after that margin
/// (lap_max_w=680 at the default 720-wide window).
/// Returns (control_y, lap_top, btn_w, lap_max_w).
fn stopwatch_geometry(
    w: i32,
    margin: i32,
    gap: i32,
    big_ink_bottom: i32,
) -> (i32, i32, i32, f64) {
    let gap = gap.max(0);
    let control_y = 220.max(big_ink_bottom + gap);
    let lap_top = LAP_TOP.max(control_y + 50);
    let btn_w = 110.min(((w - margin - 24 - 2 * gap) / 3).max(0));
    let lap_max_w = (w as f64 - 24.0 - margin as f64).max(0.0);
    (control_y, lap_top, btn_w, lap_max_w)
}

/// v0.0.144 Empty-Alarms line bound. Audit:
/// draw_alarms painted "No alarms \u{2014} add one
/// below." unbounded via draw_text at x=24, so at
/// larger customised text sizes / narrow widths it
/// ran past the window edge. Now it ellipsises into
/// the width left after the spacing_lg right margin
/// (max_w=680 at the default 720-wide window, ending
/// 16 before the right edge), ink at the same
/// origin, so a line that fits paints exactly as
/// before.
fn no_alarms_max_w(w: i32, margin: i32) -> f64 {
    (w as f64 - 24.0 - margin as f64).max(0.0)
}

/// v0.0.82 World Clock city list scrollbar. Audit: cities
/// were painted from y=248 at a 48 px pitch and truncated
/// at the fold — 5 rows reachable in the default 720x560
/// window, every later city's remove/context-menu
/// unreachable by any means (no offset, no wheel, no
/// thumb), unlike macOS. The list now genuinely scrolls
/// in row units with the shared appkit scrollbar math,
/// one geometry helper shared by painting and the press
/// hit-test, mirroring the Alarms list (v0.0.81).
const CITY_TOP: i32 = 248;
fn city_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }
fn city_row_h(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height - m.spacing_xs }

fn city_visible_rows(h: i32, m: &Metrics) -> i32 {
    // R77: rows that fit WHOLE above the Add-city label
    // (label_y ~ h-76, keep spacing above it). The old
    // formula counted a row whose bottom ran under the
    // label at small heights (800x600: card sized for 4,
    // Dubai half-clipped by the label).
    ((h - 92 - CITY_TOP).max(0) / city_pitch(&m)).max(1)
}

struct CityScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn city_scrollbar(w: i32, h: i32, total: usize, off: i32, m: &Metrics) -> Option<CityScrollbar> {
    let visible = city_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * city_pitch(&m) + city_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        CITY_TOP, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (the remove button ends at w-22); the press is
    // checked before the row/remove hits.
    Some(CityScrollbar {
        track_x: w - 14, track_y: CITY_TOP, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.83 Stopwatch lap list scrollbar. Audit: laps
/// were painted newest-first from y=270 at a 24 px pitch
/// and truncated at the fold — 11 rows reachable in the
/// default 720x560 window, every older lap unreachable
/// by any means (no offset, no wheel, no thumb), unlike
/// macOS. The list now genuinely scrolls in row units
/// with the shared appkit scrollbar math, one geometry
/// helper shared by painting and the press hit-test,
/// mirroring the Alarms / World Clock lists
/// (v0.0.81/82). A new lap resets the offset to the top
/// so the newest lap is always the one shown first.
const LAP_TOP: i32 = 270;
fn lap_pitch(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }
fn lap_row_h(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height - m.spacing_xs }

fn lap_visible_rows(h: i32, lap_top: i32, m: &Metrics) -> i32 {
    // Painted rows: y = lap_top, lap_top+24, ... while
    // the next row top stays <= h-40 (the old draw
    // loop's break; lap_top is LAP_TOP at the default
    // text size, lower at larger sizes per v0.0.144).
    ((h - 40 - lap_top).max(0) / lap_pitch(&m) + 1).max(1)
}

struct LapScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn lap_scrollbar(w: i32, h: i32, total: usize, off: i32, lap_top: i32, m: &Metrics) -> Option<LapScrollbar> {
    let visible = lap_visible_rows(h, lap_top, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * lap_pitch(&m) + lap_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        lap_top, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (lap text ends well left of it); the press is
    // checked before the control hits.
    Some(LapScrollbar {
        track_x: w - 14, track_y: lap_top, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.91 Add-city zone suggestions scrollbar. Audit:
/// suggestions were `.take(4)` from the tz database, so a
/// broad query (e.g. "europe/b" matches 8 zones, "asia"
/// 88) silently hid every match past the 4th with no way
/// to reach it, unlike macOS. The same 4-row viewport now
/// genuinely scrolls in row units with the shared appkit
/// scrollbar math, one geometry helper shared by painting
/// and the press hit-test, mirroring the city list
/// (v0.0.82). Layout is identical when every match fits
/// (no thumb). Rows keep their absolute zone in the pick
/// action, so a scrolled suggestion adds the right city;
/// a query change resets the offset.
const SUGGEST_VISIBLE: i32 = 4;
fn suggest_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height }
fn suggest_row_h(m: &markhor_theme::Metrics) -> i32 { m.list_row_height - m.spacing_xs }
const SUGGEST_X: i32 = 24;
const SUGGEST_W: i32 = 280;

fn suggest_hits(query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.len() < 2 {
        return Vec::new();
    }
    zone_list().into_iter().filter(|z| z.to_lowercase().contains(&q)).collect()
}

fn suggest_max_off(total: usize) -> i32 {
    (total as i32 - SUGGEST_VISIBLE).max(0)
}

/// Top of the suggestion viewport: the first match paints
/// nearest the field (fy-34, fy = h-76) and later matches
/// stack upward at suggest_pitch(&m), so the top slot is
/// fy-34-(visible-1)*pitch = h-200.
fn suggest_track_y(h: i32, m: &Metrics) -> i32 {
    h - 76 - 34 - (SUGGEST_VISIBLE - 1) * suggest_pitch(&m)
}

struct SuggestScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn suggest_scrollbar(h: i32, total: usize, off: i32, m: &Metrics) -> Option<SuggestScrollbar> {
    let max_off = suggest_max_off(total);
    if max_off <= 0 {
        return None;
    }
    let track_y = suggest_track_y(h, m);
    let track_h = (SUGGEST_VISIBLE - 1) * suggest_pitch(&m) + suggest_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, SUGGEST_VISIBLE, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // suggestion buttons (they end at x=304; the Add button
    // below starts at x=312 but under the field, clear of
    // the track); the press is checked before the
    // city-row/remove hits underneath.
    Some(SuggestScrollbar {
        track_x: SUGGEST_X + SUGGEST_W + 4, track_y, track_h,
        thumb_y, thumb_h, max_off, page: SUGGEST_VISIBLE,
    })
}

impl Clock {
    fn alarm_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.alarm_sb_drag.is_some()
                    || self.last_alarm_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.81 Alarms scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the Alarms tab, checked before the
    /// row/toggle/remove hits.
    fn alarm_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.tab != 1 {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.alarm_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = alarm_scrollbar(self.w, self.h, self.alarms.len(), self.alarm_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_alarm_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.alarm_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CLOCK_ALARM_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.alarm_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.alarm_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.alarm_scroll = next;
            println!("CLOCK_ALARM_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.81: paint the Alarms thumb, only while shown
    /// per scrollbar_visibility.
    fn paint_alarm_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        if self.alarm_scrollbar_shown(m) {
            if let Some(sb) = alarm_scrollbar(self.w, self.h, self.alarms.len(), self.alarm_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn city_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.city_sb_drag.is_some()
                    || self.last_city_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.82 World Clock scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the World Clock tab, checked before the
    /// row/remove hits.
    fn city_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.tab != 0 {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.city_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = city_scrollbar(self.w, self.h, self.cities.len(), self.city_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_city_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.city_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CLOCK_CITY_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.city_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.city_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.city_scroll = next;
            println!("CLOCK_CITY_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.82: paint the World Clock thumb, only while
    /// shown per scrollbar_visibility.
    fn paint_city_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        if self.city_scrollbar_shown(m) {
            if let Some(sb) = city_scrollbar(self.w, self.h, self.cities.len(), self.city_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn lap_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.lap_sb_drag.is_some()
                    || self.last_lap_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.83 Stopwatch scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the Stopwatch tab, checked before the
    /// control hits.
    fn lap_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.tab != 2 {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.lap_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = lap_scrollbar(self.w, self.h, self.sw_laps.len(), self.lap_scroll, self.sw_lap_top, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_lap_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.lap_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CLOCK_LAP_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.lap_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.lap_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.lap_scroll = next;
            println!("CLOCK_LAP_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.83: paint the Stopwatch thumb, only while
    /// shown per scrollbar_visibility.
    fn paint_lap_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        if self.lap_scrollbar_shown(m) {
            if let Some(sb) = lap_scrollbar(self.w, self.h, self.sw_laps.len(), self.lap_scroll, self.sw_lap_top, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn suggest_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.suggest_sb_drag.is_some()
                    || self.last_suggest_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn clamp_suggest_scroll(&mut self) {
        let total = suggest_hits(&self.f_city).len();
        self.suggest_scroll = self.suggest_scroll.clamp(0, suggest_max_off(total));
    }

    /// v0.0.91 suggestions scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the World Clock tab with suggestions
    /// open, checked before the row/remove hits.
    fn suggest_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.tab != 0 {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.suggest_scrollbar_shown(&m) {
            return false;
        }
        let total = suggest_hits(&self.f_city).len();
        let Some(sb) = suggest_scrollbar(self.h, total, self.suggest_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_suggest_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.suggest_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CLOCK_SUGGEST_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.suggest_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.suggest_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.suggest_scroll = next;
            println!("CLOCK_SUGGEST_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.91: paint the suggestions thumb, only while
    /// shown per scrollbar_visibility.
    fn paint_suggest_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme, total: usize) {
        if self.suggest_scrollbar_shown(m) {
            if let Some(sb) = suggest_scrollbar(self.h, total, self.suggest_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    /// v0.0.43: retained-scene draw. Nodes: backdrop /
    /// segmented tabs / per-tab content regions (World:
    /// hero analog, hero text, one text node + one analog
    /// node per city row, add-city form; Alarms: rows,
    /// form; Stopwatch/Timer: display, controls). A
    /// per-second tick repaints the hero + city analog
    /// nodes only; stopwatch sub-second ticks repaint the
    /// display node only; typing repaints the form node;
    /// an unchanged frame paints/presents 0.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        self.prev_hits = self.hits.clone();
        // S14-243: the 12/24-hour choice is a version
        // input everywhere — flipping Settings > Date &
        // Time repaints hero/city/alarm times live.
        let h24 = markhor_core::clock_24h();
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id).bool(h24);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, w, 56.min(h));
            let ctl = self.ctl_fp(b);
            let tab = self.tab;
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(tab as u64);
            }));
        }
        // Caret phase only matters while a text field is
        // focused; hashing it unconditionally repainted the
        // form node on every blink phase change.
        let caret = self.focus != 0
            && markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        match self.tab {
            0 => {
                let now = markhor_appkit::now_local();
                {
                    let b = Bounds::new(24, 80, 136, 136);
                    let ctl = self.ctl_fp(b);
                    specs.push(base(10, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl).u64(now.h as u64).u64(now.mi as u64).u64(now.s as u64);
                    }));
                }
                {
                    // v0.0.139: hero node reaches CITY_TOP
                    // (was height 110, ending at y=190, which
                    // clipped the date ink 177..199 at
                    // font_size 17 once date_y derived from
                    // the measured time ink).
                    let b = Bounds::new(168, 80, (w - 168).max(0), CITY_TOP - 80);
                    let ctl = self.ctl_fp(b);
                    specs.push(base(11, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl).u64(now.h as u64).u64(now.mi as u64).u64(now.s as u64)
                            .i64(now.date.y as i64).u64(now.date.m as u64).u64(now.date.d as u64);
                    }));
                }
                // v0.0.82: clamp here (and in draw_world) so
                // a removal or resize cannot strand the
                // offset past the end.
                let city_max = (self.cities.len() as i32 - city_visible_rows(h, &m)).max(0);
                self.city_scroll = self.city_scroll.clamp(0, city_max);
                let city_scroll = self.city_scroll;
                let city_sb_shown = self.city_scrollbar_shown(&m);
                let city_total = self.cities.len();
                // v0.0.91: clamp here (and in draw_world)
                // so a resize or a shorter match list cannot
                // strand the offset past the end. The
                // suggestion overlay paints into the city
                // row rasters it overlaps, so row versions
                // carry the query/offset/total and the
                // window height: a scroll, a cleared query
                // or a resize must not leave a stale
                // suggestion ghost on a row.
                self.clamp_suggest_scroll();
                let suggest_scroll = self.suggest_scroll;
                let suggest_sb_shown = self.suggest_scrollbar_shown(&m);
                let suggest_total = suggest_hits(&self.f_city).len();
                let suggest_query = self.f_city.clone();
                let mut y = CITY_TOP;
                for (i, c) in self.cities.clone().iter().enumerate().skip(city_scroll as usize) {
                    if y > h - 110 { break; }
                    let time = self.time_in_cached(&c.tz);
                    {
                        // v0.0.141: node reaches 4 px
                        // above the row so name ink
                        // risen by city_lines_geometry
                        // at large text sizes is not
                        // clipped at the row top.
                        let b = Bounds::new(0, y - 4, w, 52);
                        let ctl = self.ctl_fp(b);
                        let (name, tz) = (c.name.clone(), c.tz.clone());
                        let hm = time.as_ref().map(|x| (x.0, x.1));
                        let suggest_query = suggest_query.clone();
                        specs.push(base(100 + i as u64 * 2, b, &move |v: &mut VersionBuilder| {
                            v.u64(ctl).str(&name).str(&tz)
                                .i64(city_scroll as i64).bool(city_sb_shown)
                                .u64(city_total as u64)
                                .i64(h as i64).str(&suggest_query)
                                .i64(suggest_scroll as i64).bool(suggest_sb_shown)
                                .u64(suggest_total as u64);
                            match hm {
                                Some((ch, cm)) => { v.u64(ch as u64).u64(cm as u64); }
                                None => { v.i64(-1); }
                            }
                        }));
                    }
                    {
                        let b = Bounds::new(33, y - 1, 38, 38);
                        let ctl = self.ctl_fp(Bounds::new(0, y, w, 48));
                        let secs = time.as_ref().map(|x| (x.0, x.1, x.2));
                        specs.push(base(101 + i as u64 * 2, b, &move |v: &mut VersionBuilder| {
                            v.u64(ctl).i64(city_scroll as i64);
                            match secs {
                                Some((ch, cm, cs)) => {
                                    v.u64(ch as u64).u64(cm as u64).u64(cs as u64);
                                }
                                None => { v.i64(-1); }
                            }
                        }));
                    }
                    y += m.form_row_height;
                }
                let suggest = self.f_city.trim().len() >= 2;
                let fh = if suggest { 210 } else { 90 };
                let b = Bounds::new(0, (h - fh).max(0), w, fh.min(h));
                let ctl = self.ctl_fp(b);
                let (f_city, f_city_c, focus, status) =
                    (self.f_city.clone(), self.f_city_c, self.focus, self.status.clone());
                // Expanded (suggestions) form overlaps city
                // rows: hash the second so its raster never
                // shows stale row pixels underneath.
                let sec = if suggest { markhor_appkit::now_unix() } else { 0 };
                specs.push(base(20, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).str(&f_city).u64(f_city_c as u64)
                        .u64(focus as u64).str(&status).bool(caret).i64(sec)
                        .i64(city_scroll as i64).bool(city_sb_shown)
                        .u64(city_total as u64)
                        .i64(suggest_scroll as i64).bool(suggest_sb_shown)
                        .u64(suggest_total as u64);
                }));
            }
            1 => {
                {
                    let b = Bounds::new(0, 56, w, (h - 56 - 140).max(0));
                    let ctl = self.ctl_fp(b);
                    let alarms: Vec<String> = self.alarms.iter().map(|a| format!(
                        "{}|{}|{}|{:?}|{}|{}", a.id, fmt_time(a.time.0, a.time.1),
                        a.label, a.repeat, a.sound, a.enabled)).collect();
                    let ringing = self.ringing;
                    let alarm_scroll = self.alarm_scroll;
                    let alarm_sb_shown = self.alarm_scrollbar_shown(&m);
                    specs.push(base(30, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl);
                        for a in &alarms { v.str(a); }
                        v.i64(ringing.map(|i| i as i64).unwrap_or(-1));
                        v.i64(alarm_scroll as i64).bool(alarm_sb_shown);
                    }));
                }
                {
                    let b = Bounds::new(0, (h - 140).max(0), w, 140.min(h));
                    let ctl = self.ctl_fp(b);
                    let form = (self.f_alarm_time.clone(), self.f_alarm_time_c,
                        self.f_alarm_label.clone(), self.f_alarm_label_c, self.focus,
                        self.editing_alarm, self.form_repeat.clone(),
                        self.form_sound.clone(), self.status.clone());
                    specs.push(base(31, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl).str(&form.0).u64(form.1 as u64).str(&form.2)
                            .u64(form.3 as u64).u64(form.4 as u64)
                            .i64(form.5.map(|i| i as i64).unwrap_or(-1));
                        for d in &form.6 { v.u64(*d as u64); }
                        v.str(&form.7).str(&form.8).bool(caret);
                    }));
                }
            }
            _ => {
                let is_sw = self.tab == 2;
                {
                    let b = Bounds::new(0, 56, w, 162);
                    let ctl = self.ctl_fp(b);
                    let shown = if is_sw {
                        let elapsed = self.sw_elapsed
                            + self.sw_start.map(|s| s.elapsed()).unwrap_or_default();
                        format!("sw:{}", elapsed.as_millis() / 10)
                    } else {
                        let left = if let Some(s) = self.timer_start {
                            self.timer_left.saturating_sub(s.elapsed())
                        } else { self.timer_left };
                        format!("timer:{}", left.as_secs())
                    };
                    specs.push(base(40, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl).bool(is_sw).str(&shown);
                    }));
                }
                {
                    let b = Bounds::new(0, 218, w, (h - 218).max(0));
                    let ctl = self.ctl_fp(b);
                    // v0.0.83: clamp here (and in
                    // draw_sw_timer) so a reset or resize
                    // cannot strand the offset past the end.
                    let lap_max = (self.sw_laps.len() as i32 - lap_visible_rows(h, self.sw_lap_top, &self.theme.metrics)).max(0);
                    self.lap_scroll = self.lap_scroll.clamp(0, lap_max);
                    let lap_scroll = self.lap_scroll;
                    let lap_sb_shown = self.lap_scrollbar_shown(&m);
                    let lap_total = self.sw_laps.len();
                    let laps: Vec<u128> = self.sw_laps.iter().map(|l| l.as_millis()).collect();
                    let extra: Vec<u64> = self.extra_timers.iter().map(|t| t.left().as_secs()).collect();
                    let ctl_state = (self.sw_start.is_some(), self.sw_elapsed.as_millis(),
                        self.timer_start.is_some(), self.timer_total.as_secs(),
                        self.timer_left.is_zero(), self.f_timer_min.clone(),
                        self.f_timer_min_c, self.focus, self.status.clone());
                    // 2026-12-20 audit S13-122: Stopwatch and
                    // Timer SHARE nodes 40/41, and 41's version
                    // never named the tab -- switching to Timer
                    // while the stopwatch ran kept the stale
                    // Stop/Lap/Reset + laps raster painted over
                    // the timer controls. The tab is in both.
                    specs.push(base(41, b, &move |v: &mut VersionBuilder| {
                        v.u64(ctl).bool(is_sw).bool(ctl_state.0).u64(ctl_state.1 as u64)
                            .bool(ctl_state.2).u64(ctl_state.3).bool(ctl_state.4)
                            .str(&ctl_state.5).u64(ctl_state.6 as u64)
                            .u64(ctl_state.7 as u64).str(&ctl_state.8).bool(caret)
                            .i64(lap_scroll as i64).bool(lap_sb_shown)
                            .u64(lap_total as u64);
                        for l in &laps { v.u64(*l as u64); }
                        for e in &extra { v.u64(*e); }
                    }));
                }
            }
        }
        if let Some(picker) = &self.picker {
            let b = Bounds::new(0, 0, w, h);
            let fp = picker.fingerprint();
            specs.push(base(50, b, &move |v: &mut VersionBuilder| {
                v.u64(fp);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present (display+history on equals).
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, bounds[&id], &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
    }

    /// Paint one scene node: run the original full-body
    /// painter clipped to the node's bounds (the v0.0.40
    /// Settings band pattern). The first node painted in a
    /// frame captures the hit list the body rebuilds; later
    /// nodes discard theirs. An unchanged frame paints no
    /// node and keeps the previous hits. Named delta: text
    /// grayscale AA on transparent retained rasters.
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, b: markhor_render::scene::Bounds, m: &Metrics, t: &Theme) {
        if id == 1 {
            markhor_render::set(ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
            let _ = ctx.fill();
            return;
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        let saved = std::mem::take(&mut self.hits);
        self.draw_body(ctx.clone(), m.clone(), t.clone());
        if self.hits_painted {
            self.hits = saved;
        } else {
            self.hits_painted = true;
        }
        ctx.restore().unwrap();
    }

    /// v0.0.43 scene: fingerprint of control states (hover /
    /// pressed / focused / disabled) for hit regions from the
    /// previous frame intersecting `b`, so a hover change
    /// repaints only the node(s) containing that control.
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.prev_hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.prev_hits, action);
                // Only pointer/keyboard states hash: the
                // hit list itself grows/shrinks with
                // content (a new history row) and disabled
                // flags lag one frame behind the state
                // change that caused them; both are already
                // covered by the node's own fingerprint.
                if st.hovered || st.pressed || st.focused {
                    v.str(action).bool(st.hovered).bool(st.pressed).bool(st.focused).bool(st.disabled);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: Metrics, t: Theme) {
        let (w, h) = (self.w, self.h);
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Segmented tabs. v0.0.142: equal width
            // derives from the widest measured label
            // (was fixed 118; "World Clock"/"Stopwatch"
            // ellipsised at larger text sizes).
            let tabs = ["World Clock", "Alarms", "Stopwatch", "Timer"];
            let widest_tab = tabs.iter().map(|label| {
                markhor_render::text_size(&ctx, &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, label).0
            }).fold(0.0f64, f64::max);
            let tw = tab_width(w, m.spacing_lg, widest_tab, m.row_padding_x);
            let tabs_log = format!("font_size_x10={} widest_w={} tab_w={} x=24 w={} row_end={}",
                (m.font_size * 10.0).round() as i32, widest_tab.round() as i32,
                tw, w, 24 + 3 * (tw + 6) + tw);
            if !self.tabs_log.contains(&tabs_log) {
                println!("CLOCK_TABS {}", tabs_log);
                self.tabs_log.push(tabs_log);
            }
            for (i, label) in tabs.iter().enumerate() {
                let x = 24 + i as i32 * (tw + 6);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, x, 16, tw, label, self.tab == i as u8, &format!("tab:{}", i), &m, &t);
            }
            match self.tab {
                0 => self.draw_world(&ctx, &m, &t),
                1 => self.draw_alarms(&ctx, &m, &t),
                _ => self.draw_sw_timer(&ctx, &m, &t),
            }
            if !self.status.is_empty() {
                // v0.0.127: boxed status line (was
                // unbounded draw_text; a long timer
                // minutes entry ran past the edge).
                let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &self.status);
                let status_max = status_max_w(w, m.spacing_lg);
                let status_log = format!("line_w={} max_w={} x=24 w={} chars={}",
                    line_w.round() as i32, status_max.round() as i32, w,
                    self.status.chars().count());
                if !self.status_log.contains(&status_log) {
                    println!("CLOCK_STATUS {}", status_log);
                    self.status_log.push(status_log);
                }
                markhor_render::draw_text_box(&ctx, 24.0, (h - 24) as f64, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            }
            if let Some(picker) = &self.picker {
                picker.paint(&ctx, w, h, &m, &t);
            }
        }
    }

    /// R22: measured 28 successful `date` execs in 3 s
    /// (7 cities x per-second cache expiry) for as long as
    /// Clock stayed open. Cache the zone OFFSET instead
    /// (one `date +%z` per city per hour — DST transitions
    /// are picked up within the hour) and derive h/m/s +
    /// weekday in-process from unix time.
    fn time_in_cached(&mut self, tz: &str) -> Option<(u32, u32, u32, String)> {
        let now = markhor_appkit::now_unix();
        let fresh = self.tz_cache.get(tz)
            .filter(|(fetched, _)| now - fetched < 3600)
            .map(|(_, off)| *off);
        let off = match fresh {
            Some(o) => o,
            None => {
                let o = tz_offset(tz)?;
                self.tz_cache.insert(tz.to_string(), (now, o));
                o
            }
        };
        Some(time_from_offset(now, off))
    }

    fn draw_world(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let w = self.w;
        let now = markhor_appkit::now_local();
        // Local hero with analog face. (No hero card: the
        // retained hero node repaints its own background
        // square over a card — proven in screenshot.)
        draw_analog(ctx, 92.0, 148.0, 62.0, now.h, now.mi, now.s, t);
        // v0.0.139: boxed hero lines (were unbounded
        // draw_text at fixed y; the date ink overlapped
        // the time ink at larger text sizes and the
        // longest date ran past narrow edges).
        let hero_time = markhor_core::fmt_clock(now.h, now.mi, Some(now.s)); // S14-243
        let hero_date = format!("{} {} {}", markhor_appkit::WEEKDAYS[markhor_appkit::weekday(now.date.y, now.date.m, now.date.d)], now.date.d, markhor_appkit::MONTHS[(now.date.m - 1) as usize]);
        let (title_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Semibold, "Local Time");
        let (time_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, &hero_time);
        let (date_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &hero_date);
        let (_, title_ink_y, _, title_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Semibold, "Local Time");
        let (_, time_ink_y, _, time_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, &hero_time);
        let (_, date_ink_y, _, date_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &hero_date);
        let title_ink_bottom = (title_ink_y + title_ink_h).ceil() as i32;
        let time_ink_top = time_ink_y.floor() as i32;
        let time_ink_bottom = (time_ink_y + time_ink_h).ceil() as i32;
        let date_ink_top = date_ink_y.floor() as i32;
        let date_ink_bottom = (date_ink_y + date_ink_h).ceil() as i32;
        let (hero_max, time_y, date_y) = hero_geometry(
            w, m.spacing_lg, m.spacing_sm,
            title_ink_bottom, time_ink_top, time_ink_bottom, date_ink_top,
        );
        // The time string changes every second; dedupe
        // on the geometry, not the measured widths.
        let hero_key = format!("font_size_x10={} max_w={} x=176 w={} title_y=96 time_y={} date_y={} title_ink_bottom={} time_ink_top={} time_ink_bottom={} date_ink_top={} date_ink_bottom={}",
            (m.font_size * 10.0).round() as i32, hero_max.round() as i32, w,
            time_y, date_y, 96 + title_ink_bottom,
            time_y + time_ink_top, time_y + time_ink_bottom,
            date_y + date_ink_top, date_y + date_ink_bottom);
        if !self.hero_log.contains(&hero_key) {
            println!("CLOCK_HERO {} title_w={} time_w={} date_w={}",
                hero_key, title_w.round() as i32,
                time_w.round() as i32, date_w.round() as i32);
            self.hero_log.push(hero_key);
        }
        markhor_render::draw_text_box(ctx, 176.0, 96.0, hero_max, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Local Time", false);
        markhor_render::draw_text_box(ctx, 176.0, time_y as f64, hero_max, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &hero_time, false);
        markhor_render::draw_text_box(ctx, 176.0, date_y as f64, hero_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &hero_date, false);
        // City rows. v0.0.82: clamp here too so a removal
        // or resize cannot strand the offset past the end.
        let city_max = (self.cities.len() as i32 - city_visible_rows(self.h, &self.theme.metrics)).max(0);
        self.city_scroll = self.city_scroll.clamp(0, city_max);
        let mut y = CITY_TOP;
        if !self.cities.is_empty() {
            let visible = (self.cities.len() - self.city_scroll as usize).min(city_visible_rows(self.h, m) as usize) as i32;
            let card_h = visible * city_pitch(m) + 12;
            markhor_render::fill_rounded(ctx, 16.0, (CITY_TOP - 8) as f64, (w - 32) as f64, card_h as f64, 16.0, t.colors.c(&t.colors.surface));
        }
        for (i, c) in self.cities.clone().iter().enumerate().skip(self.city_scroll as usize) {
            if i > self.city_scroll as usize {
                markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.45));
                ctx.rectangle(84.0, (y - 4) as f64, (w - 116) as f64, 1.0);
                let _ = ctx.fill();
            }
            if self.tracker.state(&self.prev_hits, &format!("cityrow:{}", i)).hovered {
                markhor_render::fill_rounded(ctx, 16.0, y as f64, (w - 32) as f64, 44.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
            }
            self.hits.push_kind(16, y, w - 32, 48, &format!("cityrow:{}", i), HitKind::Plain);
            let tz = c.tz.clone();
            if let Some((ch, cm, cs, _)) = self.time_in_cached(&tz) {
                draw_analog(ctx, 52.0, (y + 18) as f64, 17.0, ch, cm, cs, t);
                // v0.0.114: boxed city lines (were unbounded
                // draw_text_vcenter; a long name/tz ran
                // under the time box at w-190 and past
                // the edge).
                let dn = if (6..18).contains(&ch) { "Day" } else { "Night" };
                let tz_line = format!("{} \u{00b7} {}", markhor_core::names::timezone_friendly(&c.tz), dn);
                let (name_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &c.name);
                let (tz_w, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &tz_line);
                let label_max = city_label_max_w(w, m.spacing_lg);
                let label_log = format!("name_w={} tz_w={} max_w={} x=84 w={} time_x={} name_chars={} tz_chars={}",
                    name_w.round() as i32, tz_w.round() as i32, label_max.round() as i32,
                    w, w - 190, c.name.chars().count(), tz_line.chars().count());
                if !self.city_label_log.contains(&label_log) {
                    println!("CLOCK_CITY_LABEL {}", label_log);
                    self.city_label_log.push(label_log);
                }
                // v0.0.141: line separation from the
                // measured ink (was fixed boxes at y
                // and y+21; the name ink overlapped
                // the tz ink at font_size 17).
                let (_, _, _, name_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &c.name);
                let (_, _, _, tz_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &tz_line);
                let (name_box_y, tz_box_y) = city_lines_geometry(y, m.spacing_xs, name_ink_h, tz_ink_h);
                let name_ink_top = name_box_y as f64 + (22.0 - name_ink_h) / 2.0;
                let tz_ink_top = tz_box_y as f64 + (19.0 - tz_ink_h) / 2.0;
                let lines_log = format!("font_size_x10={} y={} name_box_y={} tz_box_y={} name_ink_top_x10={} name_ink_bottom_x10={} tz_ink_top_x10={} tz_ink_bottom_x10={}",
                    (m.font_size * 10.0).round() as i32, y, name_box_y, tz_box_y,
                    (name_ink_top * 10.0).round() as i32,
                    ((name_ink_top + name_ink_h) * 10.0).round() as i32,
                    (tz_ink_top * 10.0).round() as i32,
                    ((tz_ink_top + tz_ink_h) * 10.0).round() as i32);
                if !self.city_lines_log.contains(&lines_log) {
                    println!("CLOCK_CITY_LINES {}", lines_log);
                    self.city_lines_log.push(lines_log);
                }
                markhor_render::draw_text_box_vcenter(ctx, 84.0, name_box_y as f64, label_max, 22.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &c.name, false);
                markhor_render::draw_text_box_vcenter(ctx, 84.0, tz_box_y as f64, label_max, 19.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &tz_line, false);
                markhor_render::draw_text_box_vcenter(ctx, (w - 190) as f64, y as f64, 140.0, 40.0, &m.font_family, m.font_size + 4.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &markhor_core::fmt_clock(ch, cm, None), false);
                let rm = self.tracker.state(&self.prev_hits, &format!("city:remove:{}", i));
                if rm.hovered || rm.pressed {
                    markhor_render::fill_rounded(ctx, (w - 56) as f64, y as f64, 34.0, 34.0, m.selection_radius, markhor_appkit::hover_wash(rm, &t).unwrap_or_else(|| t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)));
                }
                if rm.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r((w - 56) as f64, y as f64, 34.0, 34.0, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(ctx, rx, ry, rw, rh, rr, &m, &t); }
                markhor_render::draw_text_box_vcenter(ctx, (w - 52) as f64, y as f64, 26.0, 40.0, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
                self.hits.push(w - 56, y, 34, 34, &format!("city:remove:{}", i));
            }
            y += city_pitch(m); // was form_row_height: rows overlapped at large text
            if y + city_pitch(m) > self.h - 92 {
                break;
            }
        }
        // Add city. v0.0.140: boxed label (was unbounded
        // draw_text at h-76; at larger text sizes its
        // ink overlapped the field at h-54 and its width
        // ran past narrow edges).
        let fy = self.h - 76;
        let add_label = "Add city — type a city or region";
        let (add_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, add_label);
        let (_, add_ink_y, _, add_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, add_label);
        let add_ink_top = add_ink_y.floor() as i32;
        let add_ink_bottom = (add_ink_y + add_ink_h).ceil() as i32;
        let (add_max, label_y, field_y) = add_city_geometry(
            w, self.h, m.spacing_lg, m.spacing_xs, add_ink_bottom,
        );
        let add_log = format!("font_size_x10={} label_w={} max_w={} x=24 w={} h={} label_y={} field_y={} ink_top={} ink_bottom={}",
            (m.font_size * 10.0).round() as i32, add_w.round() as i32,
            add_max.round() as i32, w, self.h, label_y, field_y,
            label_y + add_ink_top, label_y + add_ink_bottom);
        if !self.add_city_log.contains(&add_log) {
            println!("CLOCK_ADD_CITY {}", add_log);
            self.add_city_log.push(add_log);
        }
        markhor_render::draw_text_box(ctx, 24.0, label_y as f64, add_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), add_label, false);
        field(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24, field_y, 280, &self.f_city, self.f_city_c, self.focus == 1, "City name", "field:city", m, t);
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 312, field_y, 80, "Add", false, "city:add", m, t);
        // Zone search suggestions (system tz database).
        // v0.0.91: scroll in row units past the 4-row
        // viewport (was .take(4)); clamp here too so a
        // resize or shorter list cannot strand the offset.
        // The pick action carries the absolute zone, so a
        // scrolled suggestion adds the correct city.
        let hits = suggest_hits(&self.f_city);
        self.suggest_scroll = self.suggest_scroll.clamp(0, suggest_max_off(hits.len()));
        for (slot, z) in hits.iter().skip(self.suggest_scroll as usize)
            .take(SUGGEST_VISIBLE as usize).enumerate() {
            let sy = fy - 34 - slot as i32 * suggest_pitch(&m);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, SUGGEST_X, sy, SUGGEST_W, &markhor_core::names::timezone_friendly(z), false, &format!("city:pick:{}", z), m, t);
        }
        self.paint_suggest_scrollbar(ctx, m, t, hits.len());
        self.paint_city_scrollbar(ctx, m, t);
    }

    fn draw_alarms(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        heading(ctx, 24, 64, m, t, "Alarms");
        // v0.0.81: clamp here too so a removal or resize
        // cannot strand the offset past the end.
        let alarm_max = (self.alarms.len() as i32 - alarm_visible_rows(h, &m)).max(0);
        self.alarm_scroll = self.alarm_scroll.clamp(0, alarm_max);
        let mut y = ALARM_TOP;
        if self.alarms.is_empty() {
            // v0.0.144: boxed empty line (was unbounded
            // draw_text; ran past narrow edges at
            // larger text sizes).
            let empty_line = "No alarms \u{2014} add one below.";
            let (line_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, empty_line);
            let empty_max = no_alarms_max_w(w, m.spacing_lg);
            let empty_log = format!("font_size_x10={} line_w={} max_w={} x=24 w={}",
                (m.font_size * 10.0).round() as i32, line_w.round() as i32,
                empty_max.round() as i32, w);
            if !self.no_alarms_log.contains(&empty_log) {
                println!("CLOCK_NO_ALARMS {}", empty_log);
                self.no_alarms_log.push(empty_log);
            }
            markhor_render::draw_text_box(ctx, 24.0, y as f64, empty_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), empty_line, false);
            y += m.list_row_height;
        }
        for (i, a) in self.alarms.iter().enumerate().skip(self.alarm_scroll as usize) {
            if self.tracker.state(&self.prev_hits, &format!("alarmrow:{}", i)).hovered {
                markhor_render::fill_rounded(ctx, 16.0, y as f64, (w - 32) as f64, 42.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
            }
            self.hits.push_kind(16, y, w - 32, 46, &format!("alarmrow:{}", i), HitKind::Plain);
            // v0.0.140: label x derives from the measured
            // time width (was fixed x=110; at font_size 17
            // the 99 px time ended at 128 under the
            // label). The time ellipsises before the label.
            let time_line = alarm_time_text(a.time.0, a.time.1); // S14-243
            let (time_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size * 1.7, markhor_render::Weight::Bold, &time_line);
            let (label_x, label_max) = alarm_row_geometry(w, m.spacing_lg, m.spacing_sm, time_w);
            markhor_render::draw_text_box(ctx, 24.0, y as f64, (label_x - 24 - m.spacing_sm).max(0) as f64, &m.font_family, m.font_size * 1.7, markhor_render::Weight::Bold, if a.enabled { t.colors.c(&t.colors.text) } else { t.colors.c(&t.colors.text_secondary) }, &time_line, false);
            let days = if a.repeat.is_empty() { "Every day".to_string() } else { a.repeat.iter().map(|d| ["Mon","Tue","Wed","Thu","Fri","Sat","Sun"][*d as usize % 7]).collect::<Vec<_>>().join(" ") };
            // v0.0.113: boxed label line (was unbounded
            // draw_text_vcenter; a long label ran under
            // the toggle pill at w-130 and past the edge).
            let alarm_line = format!("{} \u{00b7} {} \u{00b7} {}", a.label, days, a.sound);
            let (line_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &alarm_line);
            let label_log = format!("font_size_x10={} time_w={} line_w={} max_w={} x={} w={} pill_x={} chars={}",
                (m.font_size * 10.0).round() as i32, time_w.round() as i32,
                line_w.round() as i32, label_max.round() as i32, label_x, w,
                w - 130, alarm_line.chars().count());
            if !self.alarm_label_log.contains(&label_log) {
                println!("CLOCK_ALARM_LABEL {}", label_log);
                self.alarm_label_log.push(label_log);
            }
            markhor_render::draw_text_box_vcenter(ctx, label_x as f64, (y + 2) as f64, label_max, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &alarm_line, false);
            // Toggle pill.
            let tx = w - 130;
            let tg = self.tracker.state(&self.prev_hits, &format!("alarm:toggle:{}", i));
            let mut pill = if a.enabled { markhor_theme::Rgba::rgb("#30d158") } else { t.colors.c(&t.colors.border) };
            if tg.pressed { pill = tint(pill, t.colors.c(&t.colors.text), m.pressed_tint_alpha); }
            else if tg.hovered { pill = tint(pill, t.colors.c(&t.colors.text), m.hover_tint_alpha); }
            // Pill radius is half its height by construction.
            markhor_render::fill_rounded(ctx, tx as f64, (y + 2) as f64, 46.0, 24.0, 24.0 / 2.0, pill);
            if tg.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r(tx as f64, y as f64, 46.0, 28.0, 28.0 / 2.0, &m); markhor_appkit::stroke_focus_ring(ctx, rx, ry, rw, rh, rr, &m, &t); }
            let knob_x = if a.enabled { tx + 24 } else { tx + 2 };
            ctx.arc((knob_x + 10) as f64, (y + 14) as f64, 10.0, 0.0, std::f64::consts::TAU);
            markhor_render::set(ctx, markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0));
            let _ = ctx.fill();
            self.hits.push(tx, y, 46, 28, &format!("alarm:toggle:{}", i));
            let rm = self.tracker.state(&self.prev_hits, &format!("alarm:remove:{}", i));
            if rm.hovered || rm.pressed {
                markhor_render::fill_rounded(ctx, (w - 70) as f64, y as f64, 34.0, 30.0, m.selection_radius, markhor_appkit::hover_wash(rm, &t).unwrap_or_else(|| t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)));
            }
            if rm.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r((w - 70) as f64, y as f64, 34.0, 30.0, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(ctx, rx, ry, rw, rh, rr, &m, &t); }
            markhor_render::draw_text_box_vcenter(ctx, (w - 66) as f64, (y + 2) as f64, 26.0, 34.0, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
            self.hits.push(w - 70, y, 34, 30, &format!("alarm:remove:{}", i));
            y += m.two_line_row_height;
            if y > h - 170 {
                break;
            }
        }
        self.paint_alarm_scrollbar(ctx, m, t);
        let fy = h - 128;
        markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
        ctx.rectangle(24.0, (fy - 8) as f64, (w - 48) as f64, 1.0);
        let _ = ctx.fill();
        // v0.0.141: boxed heading (was unbounded
        // draw_text at h-128; at larger text sizes
        // its ink overlapped the fields at h-104).
        let (head_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "New alarm");
        let (_, head_ink_y, _, head_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "New alarm");
        let head_ink_top = head_ink_y.floor() as i32;
        let head_ink_bottom = (head_ink_y + head_ink_h).ceil() as i32;
        let (head_max, heading_y, field_y) = new_alarm_geometry(
            w, h, m.spacing_lg, m.spacing_xs, head_ink_bottom,
        );
        let head_log = format!("font_size_x10={} heading_w={} max_w={} x=24 w={} h={} heading_y={} field_y={} ink_top={} ink_bottom={}",
            (m.font_size * 10.0).round() as i32, head_w.round() as i32,
            head_max.round() as i32, w, h, heading_y, field_y,
            heading_y + head_ink_top, heading_y + head_ink_bottom);
        if !self.new_alarm_log.contains(&head_log) {
            println!("CLOCK_NEW_ALARM {}", head_log);
            self.new_alarm_log.push(head_log);
        }
        markhor_render::draw_text_box(ctx, 24.0, heading_y as f64, head_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "New alarm", false);
        // S14-243: placeholder + field width follow the
        // format ("7:30 PM" is wider than "07:30"); the
        // label field takes the slack, Add stays at 370.
        let time_hint = alarm_time_text(7, 30);
        let time_field_w = if markhor_core::clock_24h() { 90 } else { 118 };
        let label_x = 24 + time_field_w + 36 + m.spacing_sm;
        field(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24, fy + 24, time_field_w, &self.f_alarm_time, self.f_alarm_time_c, self.focus == 2, &time_hint, "field:atime", m, t);
        // r100fix1: time picker beside the alarm field.
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx,
            24 + time_field_w + m.spacing_xs, fy + 24, 32,
            "\u{25be}", false, "pick:atime", m, t);
        field(&self.tracker, &self.prev_hits, &mut self.hits, ctx, label_x, fy + 24, (370 - m.spacing_sm - label_x).max(60), &self.f_alarm_label, self.f_alarm_label_c, self.focus == 3, "Label", "field:alabel", m, t);
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 370, fy + 24, 90, if self.editing_alarm.is_some() { "Update" } else { "Add" }, true, "alarm:add", m, t);
        // v0.0.142: day/Sound widths derive from the
        // measured labels (was fixed 46/52/396/110;
        // every day label ellipsised to "..." and
        // "Sound: Default" truncated at larger text
        // sizes).
        let day_labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let widest_day = day_labels.iter().map(|label| {
            markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, label).0
        }).fold(0.0f64, f64::max);
        let sound_label = format!("Sound: {}", self.form_sound);
        let (sound_label_w, _) = markhor_render::text_size(ctx, &m.font_family,
            m.font_size, markhor_render::Weight::Normal, &sound_label);
        let (day_w, pitch, sound_x, sound_w) = day_row_geometry(
            w, m.spacing_lg, widest_day, sound_label_w,
            m.selection_padding_x, m.row_padding_x,
            m.spacing_xs, m.spacing_sm);
        let day_log = format!("font_size_x10={} widest_day_w={} day_w={} pitch={} sound_label_w={} sound_x={} sound_w={} x=24 w={} row_end={}",
            (m.font_size * 10.0).round() as i32, widest_day.round() as i32,
            day_w, pitch, sound_label_w.round() as i32, sound_x, sound_w,
            w, sound_x + sound_w);
        if !self.day_row_log.contains(&day_log) {
            println!("CLOCK_DAY_ROW {}", day_log);
            self.day_row_log.push(day_log);
        }
        for d in 0..7u32 {
            btn_inset(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24 + d as i32 * pitch, fy + 60, day_w, day_labels[d as usize], self.form_repeat.contains(&d), &format!("alarm:day:{}", d), m, t, m.selection_padding_x);
        }
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, sound_x, fy + 60, sound_w, &sound_label, false, "alarm:sound", m, t);
        if let Some(i) = self.ringing {
            if let Some(a) = self.alarms.get(i) {
                // v0.0.115: boxed ringing line (was
                // unbounded draw_text; a long label ran
                // under the Snooze button at x=300 and
                // past the edge).
                let ringing_line = format!("Alarm ringing: {}", a.label);
                let (line_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &ringing_line);
                let label_max = ringing_label_max_w(m.spacing_lg);
                let label_log = format!("line_w={} max_w={} x=24 snooze_x=300 chars={}",
                    line_w.round() as i32, label_max.round() as i32,
                    ringing_line.chars().count());
                if !self.ringing_label_log.contains(&label_log) {
                    println!("CLOCK_RINGING_LABEL {}", label_log);
                    self.ringing_label_log.push(label_log);
                }
                markhor_render::draw_text_box(ctx, 24.0, 92.0, label_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.accent), &ringing_line, false);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 300, 84, 110, "Snooze 9m", true, "alarm:snooze", m, t);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 418, 84, 110, "Dismiss", false, "alarm:dismiss", m, t);
            }
        }
    }

    fn draw_sw_timer(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        if self.tab == 2 {
            heading(ctx, 24, 64, m, t, "Stopwatch");
            let elapsed = self.sw_elapsed + self.sw_start.map(|s| s.elapsed()).unwrap_or_default();
            let cs = elapsed.as_millis();
            let big_time = format!("{}:{:02}.{:02}", cs / 60000, (cs / 1000) % 60, (cs / 10) % 100);
            // v0.0.144: control row / lap top derive
            // from the measured elapsed ink and the lap
            // lines are boxed (was the fixed y=220
            // button row under the ink at larger text
            // sizes and unbounded lap draw_text).
            let (big_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size * 4.0, markhor_render::Weight::Bold, &big_time);
            let (_, big_ink_y, _, big_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size * 4.0, markhor_render::Weight::Bold, &big_time);
            let big_ink_bottom = 130 + (big_ink_y + big_ink_h).ceil() as i32;
            let (control_y, lap_top, btn_w, lap_max_w) =
                stopwatch_geometry(w, m.spacing_lg, m.spacing_sm, big_ink_bottom);
            self.sw_lap_top = lap_top;
            let lap_lines: Vec<String> = lap_lines(&self.sw_laps);
            let widest_lap = lap_lines.iter().map(|line| {
                markhor_render::text_size(ctx, &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, line).0
            }).fold(0.0f64, f64::max);
            let sw_log = format!("font_size_x10={} big_w={} big_max_w={} big_ink_bottom={} control_y={} lap_top={} btn_w={} start_x=24 lap_x={} reset_x={} control_end={} widest_lap_w={} lap_max_w={} laps={} x=24 w={}",
                (m.font_size * 10.0).round() as i32, big_w.round() as i32,
                (w - 48).max(0), big_ink_bottom, control_y, lap_top, btn_w,
                24 + btn_w + m.spacing_sm, 24 + 2 * (btn_w + m.spacing_sm),
                24 + 2 * (btn_w + m.spacing_sm) + btn_w,
                widest_lap.round() as i32, lap_max_w.round() as i32,
                self.sw_laps.len(), w);
            if !self.stopwatch_log.contains(&sw_log) {
                println!("CLOCK_STOPWATCH {}", sw_log);
                self.stopwatch_log.push(sw_log);
            }
            markhor_render::draw_text_box(ctx, 24.0, 130.0, (w - 48) as f64, &m.font_family, m.font_size * 4.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &big_time, true);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24, control_y, btn_w, if self.sw_start.is_some() { "Stop" } else { "Start" }, true, "sw:toggle", m, t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24 + btn_w + m.spacing_sm, control_y, btn_w, "Lap", false, "sw:lap", self.sw_start.is_none(), m, t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24 + 2 * (btn_w + m.spacing_sm), control_y, btn_w, "Reset", false, "sw:reset", self.sw_start.is_none() && self.sw_elapsed.is_zero() && self.sw_laps.is_empty(), m, t);
            // v0.0.83: clamp here too so a reset or resize
            // cannot strand the offset past the end.
            let lap_max = (self.sw_laps.len() as i32 - lap_visible_rows(h, lap_top, &m)).max(0);
            self.lap_scroll = self.lap_scroll.clamp(0, lap_max);
            let mut y = lap_top;
            for line in lap_lines.iter().rev().skip(self.lap_scroll as usize) {
                markhor_render::draw_text_box(ctx, 24.0, y as f64, lap_max_w, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), line, false);
                y += lap_pitch(&m);
                if y > h - 40 {
                    break;
                }
            }
            self.paint_lap_scrollbar(ctx, m, t);
        } else {
            heading(ctx, 24, 64, m, t, "Timer");
            let left = if let Some(s) = self.timer_start {
                self.timer_left.saturating_sub(s.elapsed())
            } else {
                self.timer_left
            };
            let secs = left.as_secs();
            let big_time = format!("{}:{:02}", secs / 60, secs % 60);
            let (_, big_ink_y, _, big_ink_h, _, _, _) = markhor_render::text_ink(ctx, &m.font_family, m.font_size * 4.0, markhor_render::Weight::Bold, &big_time);
            let big_ink_bottom = 130 + (big_ink_y + big_ink_h).ceil() as i32;
            let (control_y, preset_y) = timer_row_ys(big_ink_bottom, m.spacing_sm);
            markhor_render::draw_text_box(ctx, 24.0, 130.0, (w - 48) as f64, &m.font_family, m.font_size * 4.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &big_time, true);
            // v0.0.143: field/buttons/presets derive
            // from the measured labels (was "Minutes"
            // unbounded under the fixed x=90 field and
            // fixed 78 px presets ellipsising
            // "60 min" at larger text sizes).
            let (minutes_w, _) = markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal, "Minutes");
            let presets = [1u64, 5, 10, 15, 30, 60];
            let widest_preset = presets.iter().map(|mins| {
                markhor_render::text_size(ctx, &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, &format!("{} min", mins)).0
            }).fold(0.0f64, f64::max);
            let (field_x, set_x, start_x, reset_x, btn_w, preset_w, preset_pitch) =
                timer_geometry(w, m.spacing_lg, minutes_w, widest_preset,
                    m.row_padding_x, m.spacing_sm);
            let label_max = (field_x - 24 - m.spacing_sm).max(0);
            let timer_log = format!("font_size_x10={} minutes_w={} label_max={} field_x={} set_x={} start_x={} reset_x={} btn_w={} widest_preset_w={} preset_w={} preset_pitch={} x=24 w={} control_end={} preset_end={} big_ink_bottom={} control_y={} preset_y={}",
                (m.font_size * 10.0).round() as i32, minutes_w.round() as i32,
                label_max, field_x, set_x, start_x, reset_x, btn_w,
                widest_preset.round() as i32, preset_w, preset_pitch, w,
                reset_x + btn_w, 24 + 5 * preset_pitch + preset_w,
                big_ink_bottom, control_y, preset_y);
            if !self.timer_log.contains(&timer_log) {
                println!("CLOCK_TIMER {}", timer_log);
                self.timer_log.push(timer_log);
            }
            markhor_render::draw_text_box(ctx, 24.0, (control_y + 6) as f64, label_max as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Minutes", false);
            field(&self.tracker, &self.prev_hits, &mut self.hits, ctx, field_x, control_y, 70, &self.f_timer_min, self.f_timer_min_c, self.focus == 4, "10", "field:tmin", m, t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, set_x, control_y, btn_w, "Set", false, "timer:set", m, t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, start_x, control_y, btn_w, if self.timer_start.is_some() { "Pause" } else { "Start" }, true, "timer:toggle", self.timer_start.is_none() && self.timer_left.is_zero(), m, t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, reset_x, control_y, btn_w, "Reset", false, "timer:reset", m, t);
            for (i, mins) in presets.iter().enumerate() {
                btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24 + i as i32 * preset_pitch, preset_y, preset_w, &format!("{} min", mins), self.timer_total.as_secs() == mins * 60, &format!("timer:preset:{}", mins), m, t);
            }
            // Phase 4: ring-style progress bar for the main
            // timer + concurrent extra timers (§6.2 Timers).
            let mut ey = preset_y + m.button_height + m.spacing_md;
            if !self.timer_total.is_zero() {
                let frac = (left.as_secs_f64() / self.timer_total.as_secs_f64()).clamp(0.0, 1.0);
                let bw = (w - 48).max(0);
                markhor_render::fill_rounded(ctx, 24.0, ey as f64, bw as f64, 6.0, 3.0, t.colors.c(&t.colors.border).with_alpha(0.6));
                markhor_render::fill_rounded(ctx, 24.0, ey as f64, bw as f64 * frac, 6.0, 3.0, t.colors.c(&t.colors.accent));
                ey += 6 + m.spacing_md;
            }
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, 24, ey, btn_w + 40, "Add Timer", false, "timer:add", m, t);
            ey += m.button_height + m.spacing_sm;
            for (i, et) in self.extra_timers.iter().enumerate() {
                if ey + 28 > h - 16 {
                    break;
                }
                markhor_render::draw_text_box(ctx, 24.0, ey as f64, (w - 160).max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{} — {} left", et.label, timer_left_label(et.left())), false);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, w - 124, ey - 4, 100, "Cancel", false, &format!("timer:cancel:{}", i), m, t);
                ey += 32;
            }
        }
    }

    // ---- Item I1: alarm / city context menus ----

    fn open_alarm_menu(&mut self, i: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let Some(a) = self.alarms.get(i) else { return };
        let enabled = a.enabled;
        self.menu_alarm = Some(i);
        self.menu_city = None;
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Edit", "ctx:alarm-edit"),
                MenuItem::new(if enabled { "Disable" } else { "Enable" }, "ctx:alarm-toggle"),
                MenuItem::separator(),
                MenuItem::new("Delete", "ctx:alarm-delete"),
            ],
        );
        println!("CLOCK_MENU kind=alarm idx={}", i);
    }

    fn open_city_menu(&mut self, i: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        if i >= self.cities.len() {
            return;
        }
        self.menu_city = Some(i);
        self.menu_alarm = None;
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Copy Time", "ctx:city-copy"),
                MenuItem::separator(),
                MenuItem::new("Remove City", "ctx:city-remove"),
            ],
        );
        println!("CLOCK_MENU kind=city idx={}", i);
    }

    fn clock_menu_action(&mut self, action: &str) {
        match action {
            "ctx:alarm-edit" => {
                if let Some(i) = self.menu_alarm {
                    self.act(&format!("alarmrow:{}", i));
                }
            }
            "ctx:alarm-toggle" => {
                if let Some(i) = self.menu_alarm {
                    self.act(&format!("alarm:toggle:{}", i));
                }
            }
            "ctx:alarm-delete" => {
                if let Some(i) = self.menu_alarm {
                    self.act(&format!("alarm:remove:{}", i));
                }
            }
            "ctx:city-copy" => {
                if let Some(i) = self.menu_city {
                    if let Some(c) = self.cities.get(i).cloned() {
                        if let Some((h, mi, _, _)) = time_in(&c.tz) {
                            let text = format!("{} {}", c.name, alarm_time_text(h, mi)); // S14-243
                            self.clip.set_text(&self.conn, &text);
                            println!("CLOCK_COPY kind=time value={}", text);
                            self.status = "Time copied".into();
                        }
                    }
                }
            }
            "ctx:city-remove" => {
                if let Some(i) = self.menu_city {
                    self.act(&format!("city:remove:{}", i));
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn act(&mut self, action: &str) {
        if action == "pick:atime" {
            let (hh, mi) = parse_alarm_time(self.f_alarm_time.trim())
                .unwrap_or((7, 30));
            let picker = markhor_appkit::Picker::time("Alarm time", hh, mi);
            println!("CLOCK_PICKER {}",
                picker.log_line(self.w, self.h, &self.theme.metrics));
            self.picker = Some(picker);
            self.draw();
            return;
        }
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-clock".into()]);
            return;
        }
        if let Some(i) = action.strip_prefix("tab:") {
            self.tab = i.parse().unwrap_or(0);
        } else if let Some(i) = action.strip_prefix("city:remove:") {
            if let Ok(i) = i.parse::<usize>() {
                if i < self.cities.len() {
                    self.cities.remove(i);
                    println!("CLOCK_CITY_REMOVE idx={}", i);
                    save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                }
            }
        } else if let Some(i) = action.strip_prefix("alarm:toggle:") {
            if let Ok(i) = i.parse::<usize>() {
                if let Some(a) = self.alarms.get_mut(i) {
                    a.enabled = !a.enabled;
                    println!("CLOCK_ALARM_TOGGLE idx={} enabled={}", i, a.enabled);
                    save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                }
            }
        } else if let Some(i) = action.strip_prefix("alarm:remove:") {
            if let Ok(i) = i.parse::<usize>() {
                if i < self.alarms.len() {
                    self.alarms.remove(i);
                    save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                }
            }
        } else if let Some(i) = action.strip_prefix("alarmrow:") {
            // Left-click (or the context menu's Edit) loads the
            // alarm into the form; Add then saves it back.
            if let Ok(i) = i.parse::<usize>() {
                if let Some(a) = self.alarms.get(i).cloned() {
                    self.f_alarm_time = alarm_time_text(a.time.0, a.time.1); // S14-243: edit in the chosen format
                    self.f_alarm_time_c = self.f_alarm_time.len();
                    self.f_alarm_label = a.label.clone();
                    self.f_alarm_label_c = self.f_alarm_label.len();
                    self.form_repeat = a.repeat.clone();
                    self.form_sound = a.sound.clone();
                    self.editing_alarm = Some(i);
                    self.focus = 2;
                    self.tracker.focused = Some("field:atime".into());
                    self.status = "Editing alarm — press Add to save".into();
                }
            }
        } else if let Some(z) = action.strip_prefix("city:pick:") {
            self.f_city = z.to_string(); self.f_city_c = self.f_city.len();
            self.act("city:add"); return;
        } else if let Some(d) = action.strip_prefix("alarm:day:") {
            if let Ok(d) = d.parse::<u32>() {
                if let Some(pos) = self.form_repeat.iter().position(|x| *x == d) { self.form_repeat.remove(pos); } else { self.form_repeat.push(d); self.form_repeat.sort(); }
                println!("CLOCK_DAY repeat={:?}", self.form_repeat);
            }
        } else if let Some(i) = action.strip_prefix("timer:cancel:") {
            if let Ok(i) = i.parse::<usize>() {
                if i < self.extra_timers.len() {
                    let et = self.extra_timers.remove(i);
                    self.status = format!("{} cancelled", et.label);
                    println!("CLOCK_TIMER_CANCEL label={}", et.label);
                }
            }
        } else if let Some(mins) = action.strip_prefix("timer:preset:") {
            if let Ok(mins) = mins.parse::<u64>() {
                self.timer_total = std::time::Duration::from_secs(mins * 60);
                self.timer_left = self.timer_total; self.timer_start = None;
                self.f_timer_min = mins.to_string(); self.f_timer_min_c = self.f_timer_min.len();
                save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                self.status = format!("Timer set to {} minutes", mins);
                println!("CLOCK_TIMER_PRESET mins={}", mins);
            }
        } else if action.strip_prefix("cityrow:").is_some() {
            // Left-click on a city row is a no-op; the row's
            // actions (Copy Time, Remove City) live in its
            // context menu.
        } else {
            match action {
                "field:city" => { self.focus = 1; self.tracker.focused = Some(action.into()); }
                "field:atime" => { self.focus = 2; self.tracker.focused = Some(action.into()); }
                "field:alabel" => { self.focus = 3; self.tracker.focused = Some(action.into()); }
                "field:tmin" => { self.focus = 4; self.tracker.focused = Some(action.into()); }
                "city:add" => {
                    let tz = self.f_city.trim().to_string();
                    if !tz.is_empty() && time_in(&tz).is_some() {
                        let name = tz.rsplit('/').next().unwrap_or(&tz).replace('_', " ");
                        self.cities.push(City { name, tz: tz.clone() });
                        save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                        self.f_city.clear();
                        self.f_city_c = 0;
                        self.suggest_scroll = 0;
                        self.status = "City added".into();
                        println!("CLOCK_CITY_ADD tz={}", tz);
                    } else {
                        self.status = "Unknown time zone".into();
                    }
                }
                "alarm:add" => match parse_alarm_time(self.f_alarm_time.trim()) {
                    Some(time) => {
                        let label = if self.f_alarm_label.trim().is_empty() { "Alarm".into() } else { self.f_alarm_label.trim().to_string() };
                        if let Some(i) = self.editing_alarm.take() {
                            if let Some(a) = self.alarms.get_mut(i) {
                                a.time = time;
                                a.label = label;
                                a.repeat = self.form_repeat.clone();
                                a.sound = self.form_sound.clone();
                                a.fired_date = initial_fired_date(time);
                            }
                            save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                            self.status = "Alarm updated".into();
                        } else {
                            let id = format!("al-{}", markhor_appkit::now_unix());
                            self.alarms.push(Alarm {
                                id,
                                time,
                                label,
                                enabled: true,
                                fired_date: initial_fired_date(time),
                                repeat: self.form_repeat.clone(),
                                sound: self.form_sound.clone(),
                                snooze_until: 0,
                            });
                            println!("CLOCK_ALARM_ADD time={} repeat={:?} sound={}", fmt_time(time.0, time.1), self.form_repeat, self.form_sound);
                            save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                            self.status = "Alarm added".into();
                        }
                    }
                    None => self.status = format!("Alarm time must look like {}", alarm_time_text(7, 30)),
                },
                "alarm:sound" => {
                    let i = SOUNDS.iter().position(|s| *s == self.form_sound).unwrap_or(0);
                    self.form_sound = SOUNDS[(i + 1) % SOUNDS.len()].to_string();
                }
                "alarm:snooze" => {
                    if let Some(i) = self.ringing.take() {
                        if let Some(a) = self.alarms.get_mut(i) { a.snooze_until = markhor_appkit::now_unix() + 540; }
                        save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                        self.status = "Snoozed for 9 minutes".into();
                    }
                }
                "alarm:dismiss" => { self.ringing = None; self.status = "Alarm dismissed".into(); }
                "copy-time" => { if let Some(c) = self.cities.first().cloned() { if let Some((h, mi, _, _)) = time_in(&c.tz) { let text = format!("{} {}", c.name, alarm_time_text(h, mi)); self.clip.set_text(&self.conn, &text); self.status = "Time copied".into(); } } }
                "sw:toggle" => {
                    if let Some(s) = self.sw_start.take() {
                        self.sw_elapsed += s.elapsed();
                    } else {
                        self.sw_start = Some(std::time::Instant::now());
                    }
                    println!("CLOCK_SW_TOGGLE running={}", self.sw_start.is_some());
                }
                "sw:lap" => {
                    let elapsed = self.sw_elapsed + self.sw_start.map(|s| s.elapsed()).unwrap_or_default();
                    self.sw_laps.push(elapsed);
                    // Newest lap is painted first: back to
                    // the top so it is the one shown.
                    self.lap_scroll = 0;
                    println!("CLOCK_SW_LAP count={}", self.sw_laps.len());
                }
                "sw:reset" => {
                    self.sw_start = None;
                    self.sw_elapsed = std::time::Duration::ZERO;
                    self.sw_laps.clear();
                    self.lap_scroll = 0;
                    println!("CLOCK_SW_RESET");
                }
                "timer:set" => {
                    if let Ok(mins) = self.f_timer_min.trim().parse::<u64>() {
                        self.timer_total = std::time::Duration::from_secs(mins * 60);
                        self.timer_left = self.timer_total;
                        self.timer_start = None;
                        save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                        self.status = format!("Timer set to {} minutes", mins);
                    } else {
                        self.status = "Enter minutes as a number".into();
                    }
                }
                "timer:toggle" => {
                    if let Some(s) = self.timer_start.take() {
                        self.timer_left = self.timer_left.saturating_sub(s.elapsed());
                    } else if !self.timer_left.is_zero() {
                        self.timer_start = Some(std::time::Instant::now());
                    }
                }
                "timer:reset" => {
                    self.timer_start = None;
                    self.timer_left = self.timer_total;
                }
                "timer:add" => {
                    let mins = self
                        .f_timer_min
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|m| *m > 0)
                        .unwrap_or(self.timer_total.as_secs() / 60);
                    if mins == 0 {
                        self.status = "Enter minutes, then Add Timer".into();
                    } else {
                        let label = format!("Timer {} ({} min)", self.extra_timers.len() + 2, mins);
                        self.extra_timers.push(ExtraTimer {
                            label: label.clone(),
                            total: std::time::Duration::from_secs(mins * 60),
                            deadline: std::time::Instant::now()
                                + std::time::Duration::from_secs(mins * 60),
                        });
                        self.status = format!("{} started", label);
                        println!("CLOCK_TIMER_ADD label={} mins={}", label, mins);
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    fn picker_outcome(&mut self,
                      outcome: Option<markhor_appkit::PickerOutcome>) {
        use markhor_appkit::PickerOutcome as O;
        match outcome {
            Some(O::Time(hh, mi)) => {
                self.picker = None;
                self.f_alarm_time = alarm_time_text(hh, mi);
                self.f_alarm_time_c = self.f_alarm_time.len();
                println!("CLOCK_PICKED {:02}:{:02}", hh, mi);
            }
            Some(_) => self.picker = None,
            None => {}
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        if self.picker.is_some() {
            if let Some(key) = decode_key(detail, state) {
                let outcome = self.picker.as_mut()
                    .and_then(|p| p.key(&key));
                self.picker_outcome(outcome);
            }
            return;
        }
        if state & (64 | 4) != 0 {
            match decode_key(detail, 0) {
                Some(Key::Char('1')) => self.act("tab:0"),
                Some(Key::Char('2')) => self.act("tab:1"),
                Some(Key::Char('3')) => self.act("tab:2"),
                Some(Key::Char('4')) => self.act("tab:3"),
                Some(Key::Char('c')) => self.act("copy-time"),
                _ => {}
            }
            return;
        }
        if detail == 23 {
            if let Some(action) = self.tracker.tab(&self.hits, state & 1 != 0) {
                self.focus = match action.as_str() {
                    "field:city" => 1,
                    "field:atime" => 2,
                    "field:alabel" => 3,
                    "field:tmin" => 4,
                    _ => 0,
                };
            }
            self.draw();
            return;
        }
        let Some(key) = decode_key(detail, state) else { return };
        if key == Key::Escape {
            self.focus = 0;
            self.tracker.focused = None;
            self.draw();
            return;
        }
        if matches!(key, Key::Enter | Key::Char(' ')) {
            if let Some(action) = self.tracker.focused.clone() {
                if !action.starts_with("field:") {
                    self.act(&action);
                    return;
                }
            }
        }
        if key == Key::Enter {
            match self.focus {
                1 => self.act("city:add"),
                2 | 3 => self.act("alarm:add"),
                4 => self.act("timer:set"),
                _ => {}
            }
            return;
        }
        let changed = match self.focus {
            1 => edit_line(&mut self.f_city, &mut self.f_city_c, &key),
            2 => edit_line(&mut self.f_alarm_time, &mut self.f_alarm_time_c, &key),
            3 => edit_line(&mut self.f_alarm_label, &mut self.f_alarm_label_c, &key),
            4 => edit_line(&mut self.f_timer_min, &mut self.f_timer_min_c, &key),
            _ => false,
        };
        if changed {
            // v0.0.91: a new query starts at the first
            // matches again.
            if self.focus == 1 && self.suggest_scroll != 0 {
                println!("CLOCK_SUGGEST_RESET offset={}", self.suggest_scroll);
                self.suggest_scroll = 0;
            }
            self.draw();
        }
    }

    fn tick(&mut self) {
        // Alarm check (once per second).
        let now_s = markhor_appkit::now_unix();
        if now_s != self.last_second {
            self.last_second = now_s;
            let fired = fire_due_alarms(&mut self.alarms);
            if fired > 0 {
                save_state(&self.cities, &self.alarms, self.timer_total.as_secs());
                self.status = "Alarm fired".into();
                self.ringing = self.alarms.iter().position(|a| a.enabled);
                self.tab = 1;
            }
            // Extra timers expiry (Phase 4).
            let mut i = 0;
            while i < self.extra_timers.len() {
                if self.extra_timers[i].left().is_zero() {
                    let et = self.extra_timers.remove(i);
                    markhor_appkit::notify(
                        "markhor-clock",
                        &et.label,
                        "Time's up",
                        "preferences-system-time",
                    );
                    self.status = format!("{} — time's up", et.label);
                    println!("CLOCK_TIMER_DONE label={}", et.label);
                } else {
                    i += 1;
                }
            }
            // Timer expiry.
            if let Some(s) = self.timer_start {
                if s.elapsed() >= self.timer_left {
                    self.timer_start = None;
                    self.timer_left = std::time::Duration::ZERO;
                    markhor_appkit::notify("markhor-clock", "Timer", "Time's up", "preferences-system-time");
                    self.status = "Time's up".into();
                }
            }
            self.draw();
        } else if self.tab == 2 && self.sw_start.is_some() {
            self.draw(); // stopwatch needs sub-second refresh
        }
    }
}


/// 2026-12-20 audit S13-122: at 520x380 (and 640x420) with
/// the largest text this window clipped and overlapped its
/// own controls. The minimum is now a size the layout is
/// actually engineered and screenshot-tested for, and it
/// GROWS with the user's text size -- 20 pt text in a
/// window sized for 11 pt cannot be made honest by
/// ellipsising every label. The WM clamps resize/restore
/// to these hints (and a screen smaller than the minimum
/// still wins, wmcore::clamp_size); a live text-size
/// change re-publishes them and grows the window.
fn window_min() -> (i32, i32) {
    let f = markhor_theme::Theme::load().metrics().font_size;
    let t = ((f - 11.0) / 9.0).clamp(0.0, 1.0);
    let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
    (mix(480, 780), mix(420, 560))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::capped(mw, mh, 1120, 880)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--check") {
        let (cities, mut alarms, timer_secs) = load_state();
        let fired = fire_due_alarms(&mut alarms);
        if fired > 0 {
            save_state(&cities, &alarms, timer_secs);
        }
        println!("CLOCK_CHECK fired={}", fired);
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-clock", "Clock", "MARKHOR_CLOCK_GEOMETRY", (180, 90, 680, 540), window_size());
    let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY
            | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW));
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (cities, alarms, timer_secs) = load_state();
    let alarm_default = alarm_time_text(7, 30); // S14-243
    let mut app = Clock {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        prev_hits: Hits::default(),
        picker: None,
        tracker: HoverTracker::new(),
        last_caret_draw: std::time::Instant::now(),
        tab: 0,
        cities,
        alarms,
        f_city: String::new(),
        f_city_c: 0,
        f_alarm_time_c: alarm_default.len(),
        f_alarm_time: alarm_default,
        f_alarm_label: String::new(),
        f_alarm_label_c: 0,
        focus: 0,
        status: String::new(),
        sw_start: None,
        sw_elapsed: std::time::Duration::ZERO,
        sw_laps: Vec::new(),
        extra_timers: Vec::new(),
        timer_total: std::time::Duration::from_secs(timer_secs),
        timer_left: std::time::Duration::from_secs(timer_secs),
        timer_start: None,
        f_timer_min: (timer_secs / 60).to_string(),
        f_timer_min_c: (timer_secs / 60).to_string().len(),
        last_second: 0,
        menu,
        clip,
        alarm_scroll: 0,
        alarm_sb_drag: None,
        last_alarm_scroll: std::time::Instant::now(),
        city_scroll: 0,
        city_sb_drag: None,
        last_city_scroll: std::time::Instant::now(),
        lap_scroll: 0,
        lap_sb_drag: None,
        last_lap_scroll: std::time::Instant::now(),
        suggest_scroll: 0,
        suggest_sb_drag: None,
        last_suggest_scroll: std::time::Instant::now(),
        menu_alarm: None,
        menu_city: None,
        alarm_label_log: Vec::new(),
        city_label_log: Vec::new(),
        ringing_label_log: Vec::new(),
        status_log: Vec::new(),
        hero_log: Vec::new(),
        add_city_log: Vec::new(),
        city_lines_log: Vec::new(),
        new_alarm_log: Vec::new(),
        tabs_log: Vec::new(),
        day_row_log: Vec::new(),
        timer_log: Vec::new(),
        stopwatch_log: Vec::new(),
        no_alarms_log: Vec::new(),
        sw_lap_top: LAP_TOP,
        editing_alarm: None,
        form_repeat: Vec::new(),
        form_sound: "Default".into(),
        ringing: None,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        tz_cache: std::collections::HashMap::new(),
    };
    app.draw();
        // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Add Alarm".into(), "alarm:add".into()), ("Add City".into(), "city:add".into())]),
        ("Edit".into(), vec![("Copy Local Time".into(), "copy-time".into())]),
        ("View".into(), vec![("World Clock".into(), "tab:0".into()), ("Alarms".into(), "tab:1".into()), ("Stopwatch".into(), "tab:2".into()), ("Timer".into(), "tab:3".into())]),
        ("Help".into(), vec![("About Clock".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
println!("CLOCK_READY cities={} alarms={}", app.cities.len(), app.alarms.len());
    markhor_core::log("markhor-clock", "CLOCK_READY");
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        app.tick();
        // Caret blink: redraw at most every caret_blink_ms/2
        // while a field is focused (poll loop sleeps 20 ms).
        let blink = app.theme.metrics.caret_blink_ms;
        if app.focus != 0 && blink > 0 && app.last_caret_draw.elapsed() >= std::time::Duration::from_millis((blink / 2).max(1)) {
            app.last_caret_draw = std::time::Instant::now();
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.clock_menu_action(&a);
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        // Item N5: panel global-menu activation.
        if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
            app.act(&action);
            let _ = app.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == app.win {
                    app.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        app.draw();
                    }
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == app.win {
                    // v0.0.59: NW bit-gravity means a shrink sends no
                    // expose; redraw on the size change itself (the
                    // block diff presents only what moved).
                    let resized = app.w != e.width as i32 || app.h != e.height as i32;
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    if resized {
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.81: wheel over the Alarms list
                    // only (tabs/form scroll nothing),
                    // 3 rows/notch, clamped at both ends.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let track_h = (alarm_visible_rows(app.h, &app.theme.metrics) - 1) * alarm_pitch(&app.theme.metrics) + alarm_row_h(&app.theme.metrics);
                    if app.tab == 1 && x >= 16 && y >= ALARM_TOP && y < ALARM_TOP + track_h {
                        let max_off = (app.alarms.len() as i32 - alarm_visible_rows(app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.alarm_scroll = (app.alarm_scroll + delta).clamp(0, max_off);
                        app.last_alarm_scroll = std::time::Instant::now();
                        println!("CLOCK_ALARM_SCROLL offset={} max={}", app.alarm_scroll, max_off);
                        app.draw();
                    }
                    // v0.0.91: wheel over the Add-city
                    // suggestions (buttons + thumb gutter)
                    // scrolls suggestions only, never the
                    // city list underneath, 3 rows/notch,
                    // clamped at both ends.
                    let suggest_total = if app.tab == 0 {
                        suggest_hits(&app.f_city).len()
                    } else { 0 };
                    let suggest_track_h = (SUGGEST_VISIBLE - 1) * suggest_pitch(&app.theme.metrics) + suggest_row_h(&app.theme.metrics);
                    let over_suggest = app.tab == 0 && suggest_total > 0
                        && x >= SUGGEST_X && x < SUGGEST_X + SUGGEST_W + 14
                        && y >= suggest_track_y(app.h, &app.theme.metrics)
                        && y < suggest_track_y(app.h, &app.theme.metrics) + suggest_track_h;
                    if over_suggest {
                        let max_off = suggest_max_off(suggest_total);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.suggest_scroll = (app.suggest_scroll + delta).clamp(0, max_off);
                        app.last_suggest_scroll = std::time::Instant::now();
                        println!("CLOCK_SUGGEST_SCROLL offset={} max={}", app.suggest_scroll, max_off);
                        app.draw();
                    }
                    // v0.0.82: wheel over the World Clock
                    // city list only (tabs/form scroll
                    // nothing), 3 rows/notch, clamped at
                    // both ends.
                    let city_track_h = (city_visible_rows(app.h, &app.theme.metrics) - 1) * city_pitch(&app.theme.metrics) + city_row_h(&app.theme.metrics);
                    if app.tab == 0 && !over_suggest && x >= 16 && y >= CITY_TOP && y < CITY_TOP + city_track_h {
                        let max_off = (app.cities.len() as i32 - city_visible_rows(app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.city_scroll = (app.city_scroll + delta).clamp(0, max_off);
                        app.last_city_scroll = std::time::Instant::now();
                        println!("CLOCK_CITY_SCROLL offset={} max={}", app.city_scroll, max_off);
                        app.draw();
                    }
                    // v0.0.83: wheel over the Stopwatch lap
                    // list only (tabs/controls scroll
                    // nothing), 3 rows/notch, clamped at
                    // both ends.
                    let lap_track_h = (lap_visible_rows(app.h, app.sw_lap_top, &app.theme.metrics) - 1) * lap_pitch(&app.theme.metrics) + lap_row_h(&app.theme.metrics);
                    if app.tab == 2 && x >= 16 && y >= app.sw_lap_top && y < app.sw_lap_top + lap_track_h {
                        let max_off = (app.sw_laps.len() as i32 - lap_visible_rows(app.h, app.sw_lap_top, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.lap_scroll = (app.lap_scroll + delta).clamp(0, max_off);
                        app.last_lap_scroll = std::time::Instant::now();
                        println!("CLOCK_LAP_SCROLL offset={} max={}", app.lap_scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 1 && app.picker.is_some() {
                    let outcome = {
                        let m = app.theme.metrics.clone();
                        app.picker.as_mut().and_then(|p| {
                            p.press(e.event_x as i32, e.event_y as i32,
                                    app.w, app.h, &m)
                        })
                    };
                    app.picker_outcome(outcome);
                } else if e.detail == 1
                    && (app.suggest_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.alarm_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.city_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.lap_scrollbar_press(e.event_x as i32, e.event_y as i32)) {
                    // v0.0.81/82/83/91: scrollbar gutter before row hits.
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(i) = action.strip_prefix("alarmrow:").or_else(|| action.strip_prefix("alarm:toggle:")).or_else(|| action.strip_prefix("alarm:remove:")) {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_alarm_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(i) = action.strip_prefix("cityrow:").or_else(|| action.strip_prefix("city:remove:")) {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_city_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    app.tracker.pointer = Some((x, y));
                    match app.hits.at(x, y) {
                        // List-row selection stays on press.
                        Some(action) if action.starts_with("alarmrow:") || action.starts_with("cityrow:") => {
                            app.act(&action);
                        }
                        Some(action) => {
                            if !action.starts_with("field:") { app.tracker.focused = None; }
                            if app.tracker.on_press(&app.hits, x, y) { app.draw(); }
                        }
                        None => {}
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.alarm_sb_drag.is_some() {
                    // v0.0.81: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.alarm_sb_drag.take().unwrap();
                    app.last_alarm_scroll = std::time::Instant::now();
                    println!("CLOCK_ALARM_SB_DRAG_END offset={} max={}", app.alarm_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.city_sb_drag.is_some() {
                    // v0.0.82: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.city_sb_drag.take().unwrap();
                    app.last_city_scroll = std::time::Instant::now();
                    println!("CLOCK_CITY_SB_DRAG_END offset={} max={}", app.city_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.suggest_sb_drag.is_some() {
                    // v0.0.91: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.suggest_sb_drag.take().unwrap();
                    app.last_suggest_scroll = std::time::Instant::now();
                    println!("CLOCK_SUGGEST_SB_DRAG_END offset={} max={}", app.suggest_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.lap_sb_drag.is_some() {
                    // v0.0.83: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.lap_sb_drag.take().unwrap();
                    app.last_lap_scroll = std::time::Instant::now();
                    println!("CLOCK_LAP_SB_DRAG_END offset={} max={}", app.lap_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 {
                    if let Some(action) = app.tracker.on_release(&app.hits, e.event_x as i32, e.event_y as i32) {
                        println!("CONTROL_ACTIVATE app=clock action={}", action);
                        app.act(&action);
                    } else {
                        app.draw();
                    }
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.81: Alarms thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.alarm_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_alarm_scroll = std::time::Instant::now();
                    if next != app.alarm_scroll {
                        app.alarm_scroll = next;
                        println!("CLOCK_ALARM_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.82: World Clock thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.city_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_city_scroll = std::time::Instant::now();
                    if next != app.city_scroll {
                        app.city_scroll = next;
                        println!("CLOCK_CITY_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.91: suggestions thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.suggest_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_suggest_scroll = std::time::Instant::now();
                    if next != app.suggest_scroll {
                        app.suggest_scroll = next;
                        println!("CLOCK_SUGGEST_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.83: Stopwatch thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.lap_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_lap_scroll = std::time::Instant::now();
                    if next != app.lap_scroll {
                        app.lap_scroll = next;
                        println!("CLOCK_LAP_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                let changed = app.tracker.on_motion(&app.hits, e.event_x as i32, e.event_y as i32);
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                if changed { app.draw(); }
            }
            Event::LeaveNotify(e) => {
                if e.event == app.win && app.tracker.on_leave() { app.draw(); }
            }
            Event::KeyPress(e) => app.key(e.detail, u16::from(e.state)),
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r139_alarm_grace_window() {
        let mk = |repeat: Vec<u32>| Alarm {
            id: "a".into(), time: (7, 30), label: "Alarm".into(), enabled: true,
            fired_date: String::new(), repeat, sound: "Default".into(), snooze_until: 0,
        };
        assert!(alarm_due(&mk(vec![]), 7, 30, "2027-01-01", 4), "exact minute");
        assert!(alarm_due(&mk(vec![]), 8, 15, "2027-01-01", 4), "45 min late still fires");
        assert!(!alarm_due(&mk(vec![]), 8, 31, "2027-01-01", 4), "past grace");
        assert!(!alarm_due(&mk(vec![]), 7, 29, "2027-01-01", 4), "not yet");
        assert!(!alarm_due(&mk(vec![0]), 7, 30, "2027-01-01", 4), "wrong weekday");
        let mut fired = mk(vec![]);
        fired.fired_date = "2027-01-01".into();
        assert!(!alarm_due(&fired, 7, 45, "2027-01-01", 4), "already fired today");
        // R193 midnight grace: 23:30 alarm, checked 00:15
        // next day (wd 5 = today, alarm day wd 4).
        let mut late = mk(vec![4]);
        late.time = (23, 30);
        assert_eq!(alarm_due_day(&late, 0, 15, "2027-01-02", "2027-01-01", 5),
                   Some("2027-01-01"));
        assert_eq!(alarm_due_day(&late, 0, 31, "2027-01-02", "2027-01-01", 5),
                   None, "past wrapped grace");
        late.fired_date = "2027-01-01".into();
        assert_eq!(alarm_due_day(&late, 0, 15, "2027-01-02", "2027-01-01", 5),
                   None, "already fired for that day");
    }

    #[test]
    fn tz_offset_math() {
        assert_eq!(parse_offset("+0500"), Some(5 * 3600));
        assert_eq!(parse_offset("-0530"), Some(-(5 * 3600 + 1800)));
        assert_eq!(parse_offset("garbage"), None);
        assert_eq!(parse_offset("+1560"), None);
        // 2026-12-30 00:00 UTC = Wednesday.
        let (h, mi, s, wd) = time_from_offset(1_798_588_800, 5 * 3600);
        assert_eq!((h, mi, s, wd.as_str()), (5, 0, 0, "Wednesday"));
        let (h, _, _, wd) = time_from_offset(1_798_588_800, -5 * 3600);
        assert_eq!((h, wd.as_str()), (19, "Tuesday"));
    }

    #[test]
    fn alarm_editor_parses_both_clock_formats() {
        // S14-243: 12-hour editor text, 24-hour store.
        assert_eq!(parse_alarm_time("7:30 PM"), Some((19, 30)));
        assert_eq!(parse_alarm_time("7:30pm"), Some((19, 30)));
        assert_eq!(parse_alarm_time("12:00 AM"), Some((0, 0)));
        assert_eq!(parse_alarm_time("12:00 PM"), Some((12, 0)));
        assert_eq!(parse_alarm_time("12:30 am"), Some((0, 30)));
        // Bare times keep their old 24-hour meaning.
        assert_eq!(parse_alarm_time("19:30"), Some((19, 30)));
        assert_eq!(parse_alarm_time("07:30"), Some((7, 30)));
        assert_eq!(parse_alarm_time("0:05"), Some((0, 5)));
        // Nonsense stays nonsense.
        assert_eq!(parse_alarm_time("19:30 PM"), None);
        assert_eq!(parse_alarm_time("0:30 AM"), None);
        assert_eq!(parse_alarm_time("7:60 PM"), None);
        assert_eq!(parse_alarm_time(""), None);
        // Round trip through the display format core
        // provides for each setting.
        for h24 in [true, false] {
            let text = markhor_core::fmt_clock_as(19, 30, None, h24);
            assert_eq!(parse_alarm_time(&text), Some((19, 30)), "{text}");
        }
    }

    #[test]
    fn alarm_scrollbar_geometry_and_drag_math() {
        // Default 720x560 window: 6 visible rows, track
        // x=706 y=116 h=272, page = 6 rows. 20 alarms ->
        // max offset 14, thumb 272*6/20 = 81 px.
        assert_eq!(alarm_visible_rows(560, &markhor_theme::Metrics::default()), 6);
        assert!(alarm_scrollbar(720, 560, 6, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(alarm_scrollbar(720, 560, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = alarm_scrollbar(720, 560, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (706, 116, 272));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (116, 81, 14, 6));
        // Grab at thumb centre (grab=40): no jump, half
        // travel (+95) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(156, 40, 116, 272, 81, 14), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(251, 40, 116, 272, 81, 14), 7);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(347, 40, 116, 272, 81, 14), 14);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 40, 116, 272, 81, 14), 14);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 40, 116, 272, 81, 14), 0);
        let end = alarm_scrollbar(720, 560, 20, 14, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 116 + 272);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(380, 116, 272, 0, 14, 6, false), 6);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(124, 116, 272, 7, 14, 6, false), 1);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(252, 116, 272, 0, 14, 6, true), 7);
    }

    #[test]
    fn alarm_label_bound_geometry() {
        // Default 720-wide window, spacing_lg=16: label
        // at x=110 ellipsises into 464, ending at 574,
        // 16 before the toggle pill at w-130=590.
        assert_eq!(alarm_label_max_w(720, 16), 464.0);
        assert_eq!(110.0 + alarm_label_max_w(720, 16), 574.0);
        // Narrower window shrinks the box with the pill;
        // degenerate widths clamp at zero, never negative.
        assert_eq!(alarm_label_max_w(560, 16), 304.0);
        assert_eq!(alarm_label_max_w(200, 16), 0.0);
    }

    #[test]
    fn city_label_bound_geometry() {
        // Default 720-wide window, spacing_lg=16: city
        // lines at x=84 ellipsise into 430, ending at
        // 514, 16 before the time box at w-190=530.
        assert_eq!(city_label_max_w(720, 16), 430.0);
        assert_eq!(84.0 + city_label_max_w(720, 16), 514.0);
        // Narrower window shrinks the box with the time;
        // degenerate widths clamp at zero, never negative.
        assert_eq!(city_label_max_w(560, 16), 270.0);
        assert_eq!(city_label_max_w(200, 16), 0.0);
    }

    #[test]
    fn ringing_label_bound_geometry() {
        // spacing_lg=16: ringing line at x=24
        // ellipsises into 260, ending at 284, 16
        // before the Snooze button at x=300.
        assert_eq!(ringing_label_max_w(16), 260.0);
        assert_eq!(24.0 + ringing_label_max_w(16), 284.0);
        // Degenerate margins clamp at zero, never
        // negative.
        assert_eq!(ringing_label_max_w(276), 0.0);
        assert_eq!(ringing_label_max_w(999), 0.0);
    }

    #[test]
    fn status_bound_geometry() {
        // Default 720-wide window, spacing_lg=16:
        // status at x=24 ellipsises into 680, ending
        // at 704, 16 before the right edge.
        assert_eq!(status_max_w(720, 16), 680.0);
        assert_eq!(24.0 + status_max_w(720, 16), 704.0);
        // Narrow window shrinks the box with the
        // edge; degenerate widths clamp at zero,
        // never negative.
        assert_eq!(status_max_w(260, 16), 220.0);
        assert_eq!(24.0 + status_max_w(260, 16), 244.0);
        assert_eq!(status_max_w(40, 16), 0.0);
        assert_eq!(status_max_w(20, 16), 0.0);
    }

    #[test]
    fn hero_bound_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // spacing_sm=8, measured ink at the default
        // text size (title bottom rel 17, time ink
        // rel 7..33, date ink top rel 4): hero lines
        // at x=176 ellipsise into 528, ending at 704,
        // 16 before the right edge, and the old fixed
        // y positions are kept exactly.
        assert_eq!(hero_geometry(720, 16, 8, 17, 7, 33, 4), (528.0, 118, 156));
        assert_eq!(176.0 + hero_geometry(720, 16, 8, 17, 7, 33, 4).0, 704.0);
        // font_size 17 measured ink (title bottom rel
        // 25, time ink rel 12..51, date ink top rel
        // 5): the date drops to y=172 so its ink
        // (177..199) clears the time ink bottom (169)
        // by the spacing_sm gap instead of overlapping
        // it (old ink 161..183 over 130..169).
        assert_eq!(hero_geometry(720, 16, 8, 25, 12, 51, 5), (528.0, 118, 172));
        // Narrow window shrinks the box with the edge;
        // degenerate widths clamp at zero, never
        // negative, and the y derivation still holds.
        assert_eq!(hero_geometry(320, 16, 8, 25, 12, 51, 5), (128.0, 118, 172));
        assert_eq!(hero_geometry(192, 16, 8, 17, 7, 33, 4).0, 0.0);
        assert_eq!(hero_geometry(100, 16, 8, 17, 7, 33, 4).0, 0.0);
    }

    #[test]
    fn add_city_bound_geometry() {
        // Default 720x560 window, spacing_lg=16,
        // spacing_xs=4, measured ink bottom rel 20 at
        // the default text size: label at x=24
        // ellipsises into 680, ending at 704, and rises
        // 2 px to y=482 so its ink bottom (502) keeps
        // the spacing_xs gap above the field at 506
        // (old ink bottom 504, only 2 px clear).
        assert_eq!(add_city_geometry(720, 560, 16, 4, 20), (680.0, 482, 506));
        assert_eq!(24.0 + add_city_geometry(720, 560, 16, 4, 20).0, 704.0);
        // font_size 17 measured ink bottom rel 31: the
        // label rises to y=471 so its ink bottom (502)
        // clears the field at 506 by the spacing_xs
        // gap instead of overlapping it (old ink bottom
        // 515 over the field top 506).
        assert_eq!(add_city_geometry(720, 560, 16, 4, 31), (680.0, 471, 506));
        // Narrow window shrinks the box with the edge;
        // degenerate widths clamp at zero, never
        // negative, and the y derivation still holds.
        assert_eq!(add_city_geometry(320, 560, 16, 4, 31), (280.0, 471, 506));
        assert_eq!(add_city_geometry(40, 560, 16, 4, 20).0, 0.0);
        assert_eq!(add_city_geometry(20, 560, 16, 4, 20).0, 0.0);
    }

    #[test]
    fn alarm_row_bound_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // spacing_sm=8, measured time width 63 at the
        // default text size: label stays at the old
        // x=110 with max_w=464, ending at 574, 16
        // before the toggle pill at w-130=590.
        assert_eq!(alarm_row_geometry(720, 16, 8, 63.0), (110, 464.0));
        // font_size 17 measured time width 99 (ending
        // at 123, under the old label x): the label
        // shifts to x=131 and its box shrinks to 443,
        // still ending at 574 before the pill.
        assert_eq!(alarm_row_geometry(720, 16, 8, 99.0), (131, 443.0));
        assert_eq!(131.0 + alarm_row_geometry(720, 16, 8, 99.0).1, 574.0);
        // Narrow window shrinks the box with the pill;
        // degenerate widths clamp at zero, never
        // negative, and the label shift still holds.
        assert_eq!(alarm_row_geometry(320, 16, 8, 99.0), (131, 43.0));
        assert_eq!(alarm_row_geometry(200, 16, 8, 99.0).1, 0.0);
    }

    #[test]
    fn city_lines_bound_geometry() {
        // Default text size, measured ink (London:
        // name 11 px, tz 13 px; Tokyo name 14 px with
        // descender): the old fixed boxes already
        // clear by more than spacing_xs=4, kept exact.
        assert_eq!(city_lines_geometry(248, 4, 11.0, 13.0), (248, 269));
        assert_eq!(city_lines_geometry(248, 4, 14.0, 13.0), (248, 269));
        // font_size 17 measured ink (name 18 px, tz
        // 20 px): old boxes left a 0.5 px gap (name
        // ink 250..268, tz ink 268.5..288.5); the tz
        // box drops 4 px so its ink (272.5..292.5)
        // clears by the spacing_xs gap inside the
        // 48 px pitch.
        assert_eq!(city_lines_geometry(248, 4, 18.0, 20.0), (248, 273));
        // font_size 17 descender name (Tokyo, 24 px
        // ink): old name ink 247..271 overlapped the
        // tz ink top at 268.5; both boxes rise 2 px
        // (name ink 245..269, tz ink 273.5..293.5).
        assert_eq!(city_lines_geometry(248, 4, 24.0, 20.0), (246, 274));
    }

    #[test]
    fn new_alarm_bound_geometry() {
        // Default 720x560 window, spacing_lg=16,
        // spacing_xs=4, measured ink bottom rel 16 at
        // the default text size: heading at x=24
        // ellipsises into 680, ending at 704, and
        // keeps the old y=h-128 (ink 437..448, clear
        // of the fields at 456).
        assert_eq!(new_alarm_geometry(720, 560, 16, 4, 16), (680.0, 432, 456));
        assert_eq!(24.0 + new_alarm_geometry(720, 560, 16, 4, 16).0, 704.0);
        // font_size 17 measured ink bottom rel 25:
        // the heading rises to y=427 so its ink
        // bottom (452) clears the fields at 456 by
        // the spacing_xs gap instead of overlapping
        // them (old ink bottom 457).
        assert_eq!(new_alarm_geometry(720, 560, 16, 4, 25), (680.0, 427, 456));
        // Narrow window shrinks the box with the edge;
        // degenerate widths clamp at zero, never
        // negative, and the y derivation still holds.
        assert_eq!(new_alarm_geometry(320, 560, 16, 4, 25), (280.0, 427, 456));
        assert_eq!(new_alarm_geometry(40, 560, 16, 4, 16).0, 0.0);
        assert_eq!(new_alarm_geometry(20, 560, 16, 4, 16).0, 0.0);
    }

    #[test]
    fn tab_width_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // row_padding_x=10: a widest label that fits
        // the old 118 px tab keeps it exactly.
        assert_eq!(tab_width(720, 16, 82.0, 10), 165);
        assert_eq!(tab_width(720, 16, 98.0, 10), 165);
        // Larger text size: the tab widens to the
        // measured label plus both insets so the
        // label no longer ellipsises, and the row
        // still ends inside the right margin.
        assert_eq!(tab_width(720, 16, 127.0, 10), 165);
        assert_eq!(24 + 3 * (165 + 6) + 165, 702);
        // Narrow window caps the equal width so the
        // row keeps the spacing_lg right margin
        // (24 + 4*65 + 18 = 302 <= 320-16); degenerate
        // widths clamp at zero, never negative.
        assert_eq!(tab_width(320, 16, 127.0, 10), 65);
        assert_eq!(tab_width(58, 16, 127.0, 10), 0);
        assert_eq!(tab_width(20, 16, 127.0, 10), 0);
    }

    #[test]
    fn day_row_bound_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // selection_padding_x=8, row_padding_x=10,
        // spacing_xs=4, spacing_sm=8, measured
        // default labels (widest day 31, "Sound:
        // Default" 102 — neither fitted the old
        // fixed 46/110): the row widens to fit both,
        // ending at 507.
        assert_eq!(day_row_geometry(720, 16, 31.0, 102.0, 8, 10, 4, 8),
            (47, 51, 385, 122));
        // Labels that fit the old widths keep them
        // (never narrower than 46/110).
        assert_eq!(day_row_geometry(720, 16, 20.0, 74.0, 8, 10, 4, 8).0, 46);
        assert_eq!(day_row_geometry(720, 16, 20.0, 74.0, 8, 10, 4, 8).3, 110);
        // font_size 17 measured labels (widest day
        // 49, Sound 159): day buttons widen to the
        // measured label plus both compact insets,
        // Sound follows and widens likewise, row
        // ends at 690 inside the right margin.
        assert_eq!(day_row_geometry(720, 16, 49.0, 159.0, 8, 10, 4, 8),
            (65, 69, 511, 179));
        assert_eq!(511 + 179, 690);
        // Narrow window caps the day width first
        // (reserving the old 110 for Sound), then the
        // Sound width at the margin: the row ends
        // exactly at w-spacing_lg.
        assert_eq!(day_row_geometry(320, 16, 49.0, 159.0, 8, 10, 4, 8),
            (19, 23, 189, 115));
        assert_eq!(189 + 115, 320 - 16);
        // Degenerate widths clamp at zero widths,
        // never negative (at w=100 the day width
        // caps to 0 and Sound keeps only the 28 px
        // left before the margin).
        let (day_w, _, _, sound_w) =
            day_row_geometry(100, 16, 49.0, 159.0, 8, 10, 4, 8);
        assert_eq!((day_w, sound_w), (0, 28));
    }

#[test]
    fn timer_bound_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // row_padding_x=10, spacing_sm=8: labels that
        // fit the old geometry keep it exactly (field
        // x=90, buttons 172/290/408 w=110, presets
        // 78 on an 86 pitch ending at 532).
        assert_eq!(timer_geometry(720, 16, 55.0, 47.0, 10, 8),
            (90, 172, 290, 408, 110, 78, 86));
        // font_size 17 measured labels ("Minutes"
        // 87, widest preset "60 min" 73): the field
        // moves right of the label plus the
        // spacing_sm gap, the buttons follow, and the
        // presets widen to the widest label plus both
        // insets; both rows end inside the margin.
        let (field_x, set_x, start_x, reset_x, btn_w, preset_w, pitch) =
            timer_geometry(720, 16, 87.0, 73.0, 10, 8);
        assert_eq!((field_x, set_x, start_x, reset_x, btn_w), (119, 197, 315, 433, 110));
        assert_eq!((preset_w, pitch), (93, 101));
        assert!(reset_x + btn_w <= 720 - 16);
        assert!(24 + 5 * pitch + preset_w <= 720 - 16);
        // Narrow window caps both rows inside the
        // spacing_lg right margin: presets cap to 40
        // ending at 304, control buttons shrink
        // equally ending at 303.
        assert_eq!(timer_geometry(320, 16, 87.0, 73.0, 10, 8),
            (119, 197, 235, 273, 30, 40, 48));
        // Degenerate widths clamp at zero widths,
        // never negative, and the field x caps so
        // the field stays inside the margin.
        let (field_x, _, _, _, btn_w, preset_w, _) =
            timer_geometry(100, 16, 87.0, 73.0, 10, 8);
        assert_eq!((btn_w, preset_w), (0, 3));
        assert_eq!(field_x, 24);
        // Control row: ink that clears the old row
        // keeps y=218/268 exactly; ink running under
        // it drops the row by the spacing_sm gap.
        assert_eq!(timer_row_ys(180, 8), (218, 268));
        assert_eq!(timer_row_ys(235, 8), (243, 293));
    }

    #[test]
    fn city_scrollbar_geometry_and_drag_math() {
        // Default 720x560 window: 5 visible rows, track
        // x=706 y=248 h=226 (two-line pitch 46), page = 5
        // rows. 20 cities -> max offset 15, thumb 56 px.
        assert_eq!(city_visible_rows(560, &markhor_theme::Metrics::default()), 4);
        assert_eq!(city_visible_rows(520, &markhor_theme::Metrics::default()), 3);
        assert!(city_scrollbar(720, 560, 4, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(city_scrollbar(720, 560, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = city_scrollbar(720, 560, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (706, 248, 180));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (248, 36, 16, 4));
        // Grab at thumb centre (grab=29): no jump, half
        // travel (+88) lands near half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(277, 29, 248, 226, 56, 15), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(356, 29, 248, 226, 56, 15), 7);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(447, 29, 248, 226, 56, 15), 15);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 29, 248, 226, 56, 15), 15);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 29, 248, 226, 56, 15), 0);
        let end = city_scrollbar(720, 560, 20, 16, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 248 + 180);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(466, 248, 226, 2, 15, 5, false), 7);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(256, 248, 226, 7, 15, 5, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(361, 248, 226, 0, 15, 5, true), 7);
    }

    #[test]
    fn stopwatch_bound_geometry() {
        // Default 720-wide window, spacing_lg=16,
        // spacing_sm=8: ink that clears the old row
        // keeps control y=220, lap top 270 and the
        // 110 px buttons (ending at 370) exactly, and
        // lap lines box into 680.
        assert_eq!(stopwatch_geometry(720, 16, 8, 194),
            (220, 270, 110, 680.0));
        // font_size 17 measured ink bottom 228: the
        // control row drops by the spacing_sm gap and
        // the lap top follows 50 px below it; fewer
        // lap rows fit above the fold.
        assert_eq!(stopwatch_geometry(720, 16, 8, 228),
            (236, 286, 110, 680.0));
        assert_eq!(lap_visible_rows(560, 286, &markhor_theme::Metrics::default()), 10);
        // Narrow 320: buttons shrink equally inside
        // the spacing_lg margin (88 px, ending at
        // 304) and lap lines box into 280.
        let (control_y, lap_top, btn_w, lap_max_w) =
            stopwatch_geometry(320, 16, 8, 228);
        assert_eq!((control_y, lap_top, btn_w), (236, 286, 88));
        assert_eq!(lap_max_w, 280.0);
        assert!(24 + 2 * (btn_w + 8) + btn_w <= 320 - 16);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(stopwatch_geometry(40, 16, 8, 228).2, 0);
        assert_eq!(stopwatch_geometry(40, 16, 8, 228).3, 0.0);
        // Empty-Alarms line boxes inside the margin.
        assert_eq!(no_alarms_max_w(720, 16), 680.0);
        assert_eq!(no_alarms_max_w(320, 16), 280.0);
        assert_eq!(no_alarms_max_w(40, 16), 0.0);
    }

    #[test]
    fn lap_scrollbar_geometry_and_drag_math() {
        // Default 720x560 window: 11 visible rows, track
        // x=706 y=270 h=260, page = 11 rows. 30 laps ->
        // max offset 19, thumb 260*11/30 = 95 px.
        assert_eq!(lap_visible_rows(560, LAP_TOP, &markhor_theme::Metrics::default()), 11);
        assert!(lap_scrollbar(720, 560, 11, 0, LAP_TOP, &markhor_theme::Metrics::default()).is_none());
        assert!(lap_scrollbar(720, 560, 0, 0, LAP_TOP, &markhor_theme::Metrics::default()).is_none());
        let sb = lap_scrollbar(720, 560, 30, 0, LAP_TOP, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (706, 270, 260));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (270, 95, 19, 11));
        // Grab at thumb centre (grab=47): no jump, ~half
        // travel (+87) lands at offset 10, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(317, 47, 270, 260, 95, 19), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(404, 47, 270, 260, 95, 19), 10);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(482, 47, 270, 260, 95, 19), 19);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 47, 270, 260, 95, 19), 19);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 47, 270, 260, 95, 19), 0);
        let end = lap_scrollbar(720, 560, 30, 19, LAP_TOP, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 270 + 260);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(522, 270, 260, 10, 19, 11, false), 19);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(278, 270, 260, 19, 19, 11, false), 8);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(400, 270, 260, 0, 19, 11, true), 9);
    }

    #[test]
    fn suggest_scrollbar_geometry_and_drag_math() {
        // Default 720x560 window: 4 visible rows stacking
        // up from the Add-city field, track x=308 y=360
        // h=116, page = 4 rows. 8 matches ("europe/b") ->
        // max offset 4, thumb 116*4/8 = 58 px.
        assert_eq!(suggest_track_y(560, &markhor_theme::Metrics::default()), 360);
        assert!(suggest_scrollbar(560, 4, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(suggest_scrollbar(560, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = suggest_scrollbar(560, 8, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (308, 360, 116));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (360, 58, 4, 4));
        // Grab at thumb centre (grab=29): no jump, half
        // travel (+29) lands at offset 2, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(389, 29, 360, 116, 58, 4), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(418, 29, 360, 116, 58, 4), 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(447, 29, 360, 116, 58, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 29, 360, 116, 58, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 29, 360, 116, 58, 4), 0);
        let end = suggest_scrollbar(560, 8, 4, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 360 + 116);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(465, 360, 116, 2, 4, 4, false), 4);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(365, 360, 116, 4, 4, 4, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(418, 360, 116, 0, 4, 4, true), 2);
        // Taller window moves the track with the field.
        assert_eq!(suggest_track_y(640, &markhor_theme::Metrics::default()), 440);
    }

    #[test]
    fn lap_splits_and_marks() {
        use std::time::Duration;
        assert!(lap_lines(&[]).is_empty());
        let one = lap_lines(&[Duration::from_millis(65_430)]);
        assert_eq!(one, vec!["Lap 1 \u{2014} 1:05.43 (total 1:05.43)"]);
        let lines = lap_lines(&[
            Duration::from_millis(60_000),
            Duration::from_millis(115_000),
            Duration::from_millis(190_000),
        ]);
        assert_eq!(lines[0], "Lap 1 \u{2014} 1:00.00 (total 1:00.00)");
        assert_eq!(lines[1], "Lap 2 \u{2014} 0:55.00 (total 1:55.00) \u{00b7} fastest");
        assert_eq!(lines[2], "Lap 3 \u{2014} 1:15.00 (total 3:10.00) \u{00b7} slowest");
        // Equal splits: no marks.
        let eq = lap_lines(&[Duration::from_secs(10), Duration::from_secs(20)]);
        assert!(eq.iter().all(|l| !l.contains("fastest") && !l.contains("slowest")));
    }

    #[test]
    fn extra_timer_labels() {
        assert_eq!(timer_left_label(std::time::Duration::from_secs(65)), "1:05");
        assert_eq!(timer_left_label(std::time::Duration::from_secs(3600)), "1:00:00");
        assert_eq!(timer_left_label(std::time::Duration::ZERO), "0:00");
        let et = ExtraTimer {
            label: "Timer 2".into(),
            total: std::time::Duration::from_secs(60),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(60),
        };
        assert!(et.left().as_secs() >= 59);
    }
}
